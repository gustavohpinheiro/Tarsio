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
