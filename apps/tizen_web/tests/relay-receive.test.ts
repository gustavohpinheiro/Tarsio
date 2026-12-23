// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { App } from '../src/ui/app';

type Receiver = { receiveRelay(value: unknown): Promise<void> };
const receive = (App.prototype as unknown as Receiver).receiveRelay;
function host(child: boolean, reject = false) {
  const dispatch = vi.fn((_action?: { source: { id: string } }) => { if (reject) throw Error('rejected'); return []; });
  const save = vi.fn(), upload = vi.fn();
  const app = {
    core: { raw: { profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child }] }) }, snapshot: () => ({ screen: 'home', sources: [] }), dispatch },
    modal: { open: false }, store: { load: () => ({}), save }, loader: { storeUpload: upload }, exec: { execute: vi.fn() }, toast: vi.fn(), refresh: vi.fn(),
  };
  return { app, dispatch, save, upload };
}
describe('incoming relay sources', () => {
  it('rejects a child profile before dispatch or persistence', async () => {
    vi.stubGlobal('crypto', webcrypto);
    const h = host(true);
    await receive.call(h.app, { type: 'source', kind: 'xtream', url: 'https://example.test', username: 'u', password: 'p' });
    expect(h.dispatch).not.toHaveBeenCalled(); expect(h.save).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });
  it('does not store credentials when the core rejects the source', async () => {
    vi.stubGlobal('crypto', webcrypto);
    const h = host(false, true);
    await receive.call(h.app, { type: 'source', kind: 'xtream', url: 'https://example.test', username: 'u', password: 'p' });
    expect(h.dispatch).toHaveBeenCalledOnce(); expect(h.save).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });
  it('stores the password only after the source is accepted', async () => {
    vi.stubGlobal('crypto', webcrypto);
    const h = host(false); const order: string[] = []; let id = '';
    h.app.core.dispatch = vi.fn(action => { id = action!.source.id; order.push('accepted'); return []; });
    h.app.core.snapshot = () => ({ screen: 'home', sources: [{ id }] }) as never;
    h.app.store.save = vi.fn(() => { order.push('saved'); });
    await receive.call(h.app, { type: 'source', kind: 'xtream', url: 'https://example.test', username: 'u', password: 'p' });
    expect(order).toEqual(['accepted', 'saved']);
    vi.unstubAllGlobals();
  });
  it('validates before dispatch and does not upload malformed input', async () => {
    vi.stubGlobal('crypto', webcrypto);
    const h = host(false);
    await receive.call(h.app, { type: 'source', kind: 'm3u', value: 'not a playlist' });
    expect(h.dispatch).not.toHaveBeenCalled(); expect(h.upload).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });
  it('does not enable M3U file upload on Tizen', async () => {
    vi.stubGlobal('crypto', webcrypto); vi.stubGlobal('window', { tizen: {} });
    const h = host(false);
    await receive.call(h.app, { type: 'source', kind: 'm3u', value: '#EXTM3U\n#EXTINF:-1,Test' });
    expect(h.dispatch).not.toHaveBeenCalled(); expect(h.upload).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });
});

describe('incoming relay keys and text', () => {
  class FakeInput { type = 'text'; isConnected = true; offsetParent: unknown = {}; value = ''; events: string[] = []; dispatchEvent(e: { type: string }) { this.events.push(e.type); return true; } }
  class FakeTextArea extends FakeInput {}
  type Remote = ReturnType<typeof host>['app'] & { route: ReturnType<typeof vi.fn>; relay: { reply: ReturnType<typeof vi.fn>; confirm: ReturnType<typeof vi.fn> }; typeRemote: unknown; screen: unknown };
  function remote(child: boolean, active: unknown, screen: unknown = null): Remote {
    vi.stubGlobal('HTMLInputElement', FakeInput); vi.stubGlobal('HTMLTextAreaElement', FakeTextArea);
    vi.stubGlobal('Event', class { constructor(public type: string) {} });
    vi.stubGlobal('document', { activeElement: active });
    const app = host(child).app as Remote;
    app.route = vi.fn(); app.relay = { reply: vi.fn(), confirm: vi.fn() };
    app.typeRemote = (App.prototype as unknown as Record<string, unknown>).typeRemote; app.screen = screen;
    return app;
  }
  const acks = (app: Remote) => app.relay.reply.mock.calls.map(c => c[0]);

  it('routes every phone control key, also for a child profile outside settings', async () => {
    for (const child of [false, true]) {
      const app = remote(child, null);
      for (const key of ['up', 'down', 'left', 'right', 'ok', 'back', 'play_pause', 'ff', 'rw', 'ch_up', 'ch_down']) await receive.call(app, { type: 'key', key });
      expect(app.route.mock.calls.map(c => c[0])).toEqual(['up', 'down', 'left', 'right', 'ok', 'back', 'play_pause', 'ff', 'rw', 'ch_up', 'ch_down']);
      expect(app.relay.reply).not.toHaveBeenCalled();
    }
  });
  it('ignores unknown keys, including logical keys the phone page does not offer', async () => {
    const app = remote(false, null);
    for (const key of ['exit', 'red', 'volume_up', 'menu', 7, null]) await receive.call(app, { type: 'key', key });
    expect(app.route).not.toHaveBeenCalled();
  });
  it('replaces the text of the focused field and confirms', async () => {
    const field = new FakeInput(); field.value = 'antigo';
    const app = remote(false, field);
    await receive.call(app, { type: 'text', text: 'novo texto' });
    expect(field.value).toBe('novo texto'); expect(field.events).toEqual(['input']);
    expect(acks(app)).toEqual([{ type: 'ack', of: 'text', ok: true }]);
  });
  it('appends to the search screen when no field is being edited, and reports when there is nowhere to type', async () => {
    const typeChar = vi.fn(() => true);
    const app = remote(false, null, { typeChar });
    await receive.call(app, { type: 'text', text: 'filme' });
    expect(typeChar).toHaveBeenCalledWith('filme');
    expect(acks(app)).toEqual([{ type: 'ack', of: 'text', ok: true }]);
    const none = remote(false, null, {});
    await receive.call(none, { type: 'text', text: 'filme' });
    expect(acks(none)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);
    const empty = remote(false, null, { typeChar });
    await receive.call(empty, { type: 'text', text: '' });
    expect(acks(empty)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);
  });
  it('rejects invalid text, types into a focused modal field for adults and ignores screen typeChar over a modal', async () => {
    const field = new FakeInput(); field.value = 'x';
    const app = remote(false, field);
    await receive.call(app, { type: 'text', text: 'a'.repeat(5000) });
    expect(field.value).toBe('x');
    expect(acks(app)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'invalid' }]);
    const typeChar = vi.fn(() => true);
    const modal = remote(false, null, { typeChar }); modal.modal.open = true;
    await receive.call(modal, { type: 'text', text: 'abc' });
    expect(typeChar).not.toHaveBeenCalled();
    expect(acks(modal)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);
    const modalField = new FakeInput();
    const modalFocused = remote(false, modalField, { typeChar }); modalFocused.modal.open = true;
    await receive.call(modalFocused, { type: 'text', text: 'abc' });
    expect(modalField.value).toBe('abc');
    expect(typeChar).not.toHaveBeenCalled();
    expect(acks(modalFocused)).toEqual([{ type: 'ack', of: 'text', ok: true }]);
  });
  it('ignores non-editable, hidden or disconnected inputs and recovers from DOM errors with nofield', async () => {
    const file = new FakeInput(); file.type = 'file'; file.value = 'keep';
    const appFile = remote(false, file);
    await receive.call(appFile, { type: 'text', text: 'abc' });
    expect(file.value).toBe('keep');
    expect(acks(appFile)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);

    const hidden = new FakeInput(); hidden.offsetParent = null; hidden.value = 'keep';
    const appHidden = remote(false, hidden);
    await receive.call(appHidden, { type: 'text', text: 'abc' });
    expect(hidden.value).toBe('keep');
    expect(acks(appHidden)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);

    const detached = new FakeInput(); detached.isConnected = false; detached.value = 'keep';
    const appDetached = remote(false, detached);
    await receive.call(appDetached, { type: 'text', text: 'abc' });
    expect(detached.value).toBe('keep');
    expect(acks(appDetached)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);

    const broken = new FakeInput();
    broken.dispatchEvent = () => { throw new Error('boom'); };
    const appBroken = remote(false, broken);
    await receive.call(appBroken, { type: 'text', text: 'abc' });
    expect(acks(appBroken)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'nofield' }]);
  });
  it('refuses text and sources for a child profile with a blocked acknowledgement and no side effect', async () => {
    const field = new FakeInput(); field.value = 'x';
    const typeChar = vi.fn(() => true);
    const app = remote(true, field, { typeChar });
    await receive.call(app, { type: 'text', text: 'abc' });
    await receive.call(app, { type: 'source', kind: 'xtream', url: 'https://example.test', username: 'u', password: 'p' });
    expect(field.value).toBe('x'); expect(typeChar).not.toHaveBeenCalled();
    expect(acks(app)).toEqual([{ type: 'ack', of: 'text', ok: false, reason: 'blocked' }, { type: 'ack', of: 'source', ok: false, reason: 'blocked' }]);
  });
  it('blocks control keys of a child profile on the settings screen', async () => {
    const app = remote(true, null);
    app.core.snapshot = () => ({ screen: 'settings', sources: [] }) as never;
    await receive.call(app, { type: 'key', key: 'ok' });
    expect(app.route).not.toHaveBeenCalled();
  });
  it('acknowledges the outcome of a source', async () => {
    vi.stubGlobal('crypto', webcrypto);
    const app = remote(false, null);
    await receive.call(app, { type: 'source', kind: 'm3u', value: 'not a playlist' });
    let id = '';
    app.core.dispatch = vi.fn(action => { id = (action as { source: { id: string } }).source.id; return []; });
    app.core.snapshot = () => ({ screen: 'home', sources: [{ id }] }) as never;
    await receive.call(app, { type: 'source', kind: 'm3u', value: 'https://example.test/lista.m3u' });
    const rejecting = remote(false, null);
    rejecting.core.dispatch = vi.fn(() => { throw Error('rejected'); });
    await receive.call(rejecting, { type: 'source', kind: 'm3u', value: 'https://example.test/lista.m3u' });
    expect(acks(app)).toEqual([{ type: 'ack', of: 'source', ok: false, reason: 'invalid' }, { type: 'ack', of: 'source', ok: true }]);
    expect(acks(rejecting)).toEqual([{ type: 'ack', of: 'source', ok: false, reason: 'rejected' }]);
    vi.unstubAllGlobals();
  });
});
