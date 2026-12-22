// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Sair, trocar a senha e apagar a conta acabam com a sessão guardada, também em outras abas. */

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createAccountFromPanel, signInPanel, type WasmCore } from '../src/api';
import { setLang, t } from '../src/i18n';
import { followSignOut, render, restoreRemembered, setWasmForTest, state } from '../src/main';
import { rememberSession, setRememberStoreForTest, type RememberRecord } from '../src/remember';
import { resetSession, run } from '../src/state';
import { setConfirmForTest } from '../src/ui';
import { MockEl } from './fake-dom';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const RELAY = 'https://relay.invalid';

afterEach(() => {
  setRememberStoreForTest(null);
  setConfirmForTest(null);
  setWasmForTest(null);
  resetSession();
  state.banner = null;
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

const settle = () => new Promise((r) => setTimeout(r, 60));

async function signedIn() {
  const srv = makeRelayBackend();
  vi.stubGlobal('fetch', srv.fetchMock);
  const root = new MockEl('div');
  vi.stubGlobal('document', {
    documentElement: { lang: 'pt' },
    getElementById: (id: string) => (id === 'app' ? root : null),
    createElement: (tag: string) => new MockEl(tag),
    createTextNode: (text: string) => ({ textContent: text }),
  });
  let record: RememberRecord | undefined;
  const store = {
    get: async () => record,
    put: async (next: RememberRecord) => void (record = next),
    clear: async () => void (record = undefined),
  };
  setRememberStoreForTest(store);
  setLang('pt');
  const wasm: WasmCore = new Engine();
  setWasmForTest(wasm);
  const { session } = await createAccountFromPanel(wasm, RELAY, 'ana', 'estrela verde ponte lago');
  await rememberSession(session);
  state.session = session;
  state.rememberSupported = true;
  await render();
  const click = (id: string) => root.findAll((e) => e.attrs.id === id)[0].click();
  const texts = () => root.findAll(() => true).map((e) => e.textContent);
  return { srv, root, store, session, click, texts, record: () => record };
}

describe('Sair', () => {
  it('erases the remembered session with the Sign out button', async () => {
    const ctx = await signedIn();
    expect(ctx.record()).toBeDefined();
    ctx.click('signout');
    await settle();
    expect(state.session).toBeNull();
    expect(ctx.record()).toBeUndefined();
  });

  it('says so when the record cannot be erased', async () => {
    const ctx = await signedIn();
    setRememberStoreForTest({ ...ctx.store, clear: () => Promise.reject(new Error('quota')) });
    ctx.click('signout');
    await settle();
    expect(state.session).toBeNull();
    expect(ctx.texts()).toContain(t('auth.forget_failed'));
  });

  it('erases it when the password changes', async () => {
    const ctx = await signedIn();
    state.page = 'account';
    state.form = { 'acc.pw': 'montanha vento livro rio', 'acc.pw2': 'montanha vento livro rio' };
    await render();
    const form = ctx.root.findAll((e) => e.tagName === 'FORM')[0];
    for (const fn of form.listeners.submit) (fn as (e: unknown) => void)({ preventDefault() {} });
    await vi.waitFor(() => expect(state.banner?.text).toBe(t('account.pw_changed')), { timeout: 20000 });
    expect(ctx.record()).toBeUndefined();
  });

  it('says the password changed, and what is left, when the record cannot be erased', async () => {
    const ctx = await signedIn();
    setRememberStoreForTest({ ...ctx.store, clear: () => Promise.reject(new Error('quota')) });
    state.page = 'account';
    state.form = { 'acc.pw': 'montanha vento livro rio', 'acc.pw2': 'montanha vento livro rio' };
    await render();
    const form = ctx.root.findAll((e) => e.tagName === 'FORM')[0];
    for (const fn of form.listeners.submit) (fn as (e: unknown) => void)({ preventDefault() {} });
    await vi.waitFor(() => expect(state.banner?.text).toBe(t('account.pw_changed_forget_failed')), { timeout: 20000 });
    expect(state.form).toEqual({});
    await expect(signInPanel(new Engine(), RELAY, 'ana', 'montanha vento livro rio')).resolves.toMatchObject({ username: 'ana' });
  });

  it('erases it when the account is deleted', async () => {
    const ctx = await signedIn();
    setConfirmForTest(async () => true);
    state.page = 'account';
    await render();
    ctx.click('delete-account');
    await vi.waitFor(() => expect(state.session).toBeNull());
    await settle();
    expect(ctx.record()).toBeUndefined();
    expect(state.banner?.text).toBe(t('account.deleted'));
  });

  it('ends for good when pressed in the middle of an action', async () => {
    const ctx = await signedIn();
    let finish: () => void = () => undefined;
    const pending = run('x', async (alive) => {
      await new Promise<void>((resolve) => (finish = resolve));
      if (alive()) state.session = ctx.session;
      return 'ok';
    });
    ctx.click('signout');
    await settle();
    finish();
    await pending;
    expect(state.session).toBeNull();
    expect(state.banner).toBeNull();
    expect(state.busy).toBeNull();
  });

  it('follows a sign out from another tab', async () => {
    await signedIn();
    followSignOut();
    const other = new BroadcastChannel('tarsio-painel');
    other.postMessage('signout');
    await vi.waitFor(() => expect(state.session).toBeNull());
    other.close();
  });

  it('reopens with the box unchecked and keeps the record when the network fails', async () => {
    const ctx = await signedIn();
    vi.stubEnv('VITE_RELAY_URL', RELAY);
    state.session = null;
    state.remember = false;
    vi.stubGlobal('fetch', vi.fn(async () => Promise.reject(new TypeError('Failed to fetch'))));
    await restoreRemembered();
    expect(state.session).toBeNull();
    expect(state.remember).toBe(false);
    expect(state.banner?.text).toBe(t('err.offline'));
    expect(ctx.record()).toBeDefined();
  });
});
