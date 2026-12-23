// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** O erro de preenchimento aparece no campo, não no topo da página. */

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { addTvDevice, emptyDrawer, fetchDrawerHistory, saveDrawerPayload, createAccountFromPanel, type WasmCore } from '../src/api';
import { setLang, t } from '../src/i18n';
import { render, setWasmForTest, state } from '../src/main';
import { clearFieldErrors, offerUndo, resetSession, UNDO_MS, type Page } from '../src/state';
import { MockEl } from './fake-dom';
import { summaryOf, syncedAgo } from '../src/views/tvs';
import { setConfirmForTest } from '../src/ui';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');

afterEach(() => {
  vi.useRealTimers();
  setConfirmForTest(null);
  setWasmForTest(null);
  resetSession();
  state.banner = null;
  vi.unstubAllGlobals();
});

async function open() {
  vi.stubGlobal('fetch', makeRelayBackend().fetchMock);
  const root = new MockEl('div');
  const focused: string[] = [];
  vi.stubGlobal('document', {
    documentElement: { lang: 'pt' },
    getElementById: (id: string) => {
      if (id === 'app') return root;
      const found = root.findAll((e) => e.attrs.id === id)[0];
      return found ? Object.assign(found, { focus: () => focused.push(id) }) : null;
    },
    createElement: (tag: string) => new MockEl(tag),
    createTextNode: (text: string) => ({ textContent: text }),
  });
  setLang('pt');
  const wasm: WasmCore = new Engine();
  setWasmForTest(wasm);
  const { session } = await createAccountFromPanel(wasm, 'https://relay.invalid', 'ana', 'estrela verde ponte lago');
  await addTvDevice(wasm, session, 'Sala');
  state.session = session;
  const submit = async (page: Page) => {
    state.page = page;
    clearFieldErrors();
    await render();
    for (const fn of root.findAll((e) => e.tagName === 'FORM')[0].listeners.submit) (fn as (e: unknown) => void)({ preventDefault() {} });
    await new Promise((r) => setTimeout(r, 30));
    await render();
  };
  const invalidIds = () => root.findAll((e) => e.attrs['aria-invalid'] === 'true').map((e) => e.attrs.id);
  return { root, focused, submit, invalidIds };
}

describe('Erros de preenchimento', () => {
  it('marks the first field to fix and focuses it, with no banner', async () => {
    const ctx = await open();
    const cases: [Page, Record<string, string>, string, string][] = [
      ['lists', {}, 'f-list-name', 'list.need_name'],
      ['lists', { 'list.name': 'Casa', 'list.url': 'exemplo' }, 'f-list-url', 'list.bad_url'],
      ['profiles', {}, 'f-profile-name', 'profile.need_name'],
      ['account', { 'acc.pw': 'curta' }, 'f-acc-pw', 'auth.weak'],
    ];
    for (const [page, form, id, message] of cases) {
      state.form = { ...form };
      ctx.focused.length = 0;
      await ctx.submit(page);
      expect(ctx.focused, message).toContain(id);
      expect(state.banner).toBeNull();
    }
    state.form = {};
    state.page = 'profiles';
    clearFieldErrors();
    await render();
    for (const fn of ctx.root.findAll((e) => e.tagName === 'FORM')[0].listeners.submit) (fn as (e: unknown) => void)({ preventDefault() {} });
    await render();
    expect(ctx.invalidIds()).toEqual(['f-profile-name']);
    expect(ctx.root.findAll((e) => e.textContent === t('profile.need_name'))).toHaveLength(1);
  });
});

describe('Atualizar que falha', () => {
  it('says what stays saved and offers to try again', async () => {
    const ctx = await open();
    state.page = 'tvs';
    await render();
    const relay = globalThis.fetch;
    vi.stubGlobal('fetch', async () => new Response('{}', { status: 500 }));
    const click = (id: string) => ctx.root.findAll((e) => e.attrs.id === id)[0].click();
    click('refresh');
    await new Promise((r) => setTimeout(r, 60));
    expect(state.banner?.text).toBe(t('tv.refresh_failed'));
    vi.stubGlobal('fetch', relay);
    click('banner-action');
    await new Promise((r) => setTimeout(r, 200));
    expect(state.banner?.text).toBe(t('common.updated'));
  });
});

describe('Sincronização da TV', () => {
  it('says how long ago the TV last synced, in the panel language', () => {
    setLang('pt');
    expect(syncedAgo(1000, 1000 + 2 * 86400 + 60)).toBe('Sincronizada há 2 dias');
    setLang('en');
    expect(syncedAgo(1000, 1000 + 3 * 3600)).toBe('Synced 3 hours ago');
  });
});

describe('Entrando', () => {
  it('shows progress inside the button, with no floating pill over it', async () => {
    const ctx = await open();
    state.session = null;
    state.busy = t('auth.working_signin');
    await render();
    const submit = ctx.root.findAll((e) => e.attrs.id === 'auth-submit')[0];
    expect(submit.findAll((e) => e.textContent === t('auth.working_signin'))).toHaveLength(1);
    expect(ctx.root.findAll((e) => e.className === 'working')).toHaveLength(0);
    state.busy = null;
  });
});

describe('Desfazer favorito', () => {
  it('offers to undo for eight seconds and puts the favourite back where it was', async () => {
    const ctx = await open();
    const session = state.session!;
    const id = session.index.devices[0].id;
    const fav = (n: string) => ({ source_id: 's', kind: 'live', id: n, name: n });
    const draft = emptyDrawer(id, 'Sala', 1);
    draft.profiles = [{ id: 'p', name: 'Lena', child: false, favorites: [fav('a'), fav('b'), fav('c')] }];
    await saveDrawerPayload(new Engine(), session, id, draft);
    state.page = 'profiles';
    state.selectedTvId = id;
    await render();
    const names = () => session.drawers[id].payload!.profiles[0].favorites.map((f) => f.id);
    const click = (target: string) => ctx.root.findAll((e) => e.attrs.id === target)[0].click();
    click('unfav-p-b');
    await new Promise((r) => setTimeout(r, 200));
    expect(names()).toEqual(['a', 'c']);
    expect(state.banner?.text).toBe(t('profile.fav_removed', 'b'));
    click('banner-action');
    await new Promise((r) => setTimeout(r, 200));
    expect(names()).toEqual(['a', 'b', 'c']);
    vi.useFakeTimers({ toFake: ['setTimeout'] });
    offerUndo('x', 'y', () => undefined);
    vi.advanceTimersByTime(UNDO_MS);
    expect(state.banner).toBeNull();
    vi.useRealTimers();
  });
});

describe('Versões anteriores', () => {
  it('shows what is in the chosen version before restoring, reading only that one', async () => {
    const ctx = await open();
    const session = state.session!;
    const id = session.index.devices[0].id;
    const wasm = new Engine();
    const draft = emptyDrawer(id, 'Sala', 1);
    draft.config.sources = [{ id: 's', name: 'A', kind: 'm3u_url', url: 'https://a.invalid/l.m3u' } as never];
    await saveDrawerPayload(wasm, session, id, draft);
    const next = JSON.parse(JSON.stringify(session.drawers[id].payload));
    next.config.sources = [];
    await saveDrawerPayload(wasm, session, id, next);
    state.selectedTvId = id;
    state.history = { items: await fetchDrawerHistory(session, id), loading: false };
    state.page = 'history';
    await render();
    const relay = globalThis.fetch;
    const reads: string[] = [];
    vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
      if (/history\/\d+$/.test(String(url))) reads.push(String(url));
      return relay(url, init);
    });
    let body = '';
    setConfirmForTest(async (opts) => {
      body = opts.body;
      return false;
    });
    ctx.root.findAll((e) => /^restore-/.test(e.attrs.id || ''))[0].click();
    await new Promise((r) => setTimeout(r, 200));
    setConfirmForTest(null);
    expect(reads).toHaveLength(1);
    expect(body).toContain(t('history.has', summaryOf(draft)));
    expect(body).toContain(t('history.now', summaryOf(session.drawers[id].payload)));
  });
});

describe('Código de recuperação', () => {
  it('offers copy and file, and says why Continue is off', async () => {
    const ctx = await open();
    state.pendingRecovery = { code: 'ABCD-EFGH', session: state.session!, remember: false };
    state.session = null;
    await render();
    const byId = (id: string) => ctx.root.findAll((e) => e.attrs.id === id);
    expect(byId('rec-copy')).toHaveLength(1);
    expect(byId('rec-download')).toHaveLength(1);
    expect(byId('rec-continue')[0].disabled).toBe(true);
    expect(byId('rec-need-ack')[0].textContent).toBe(t('recovery.need_ack'));
    state.form['rec.ack'] = '1';
    await render();
    expect(byId('rec-need-ack')[0].attrs.hidden).toBe('');
    state.pendingRecovery = null;
  });
});

describe('Cartão de TV', () => {
  it('keeps the two main actions in view, the rest under More, and suggests the first playlist', async () => {
    const ctx = await open();
    state.page = 'tvs';
    await render();
    const more = ctx.root.findAll((e) => /\btv-more\b/.test(e.attrs.class || e.className))[0];
    expect(more.tagName).toBe('DETAILS');
    expect(more.findAll((e) => /^(history|remove)-/.test(e.attrs.id || ''))).toHaveLength(2);
    const lists = ctx.root.findAll((e) => /^lists-/.test(e.attrs.id || ''))[0];
    expect(lists.findAll((e) => e.textContent === t('list.add'))).toHaveLength(1);
  });
});

describe('Uma TV só', () => {
  it('names the TV instead of offering a choice', async () => {
    const ctx = await open();
    state.page = 'lists';
    await render();
    expect(ctx.root.findAll((e) => e.textContent === t('tv.single', 'Sala'))).toHaveLength(1);
    expect(ctx.root.findAll((e) => /^pick-/.test(e.attrs.id || ''))).toHaveLength(0);
  });
});

const pause = (ms = 200) => new Promise((r) => setTimeout(r, ms));
const fav = (n: string) => ({ source_id: 's', kind: 'live', id: n, name: n });

async function profiles() {
  const ctx = await open();
  const session = state.session!;
  const id = session.index.devices[0].id;
  const draft = emptyDrawer(id, 'Sala', 1);
  draft.profiles = [{ id: 'p', name: 'Lena', child: false, favorites: [fav('a'), fav('b'), fav('c')] }];
  await saveDrawerPayload(new Engine(), session, id, draft);
  state.page = 'profiles';
  state.selectedTvId = id;
  await render();
  const names = () => session.drawers[id].payload!.profiles[0].favorites.map((f) => f.id);
  const click = (target: string, event?: { detail: number }) => {
    for (const fn of ctx.root.findAll((e) => e.attrs.id === target)[0].listeners.click) (fn as (e?: unknown) => void)(event);
  };
  return { ...ctx, session, id, names, click };
}

/** O próximo envio ao servidor falha com o status dado; o resto segue normal. */
function failWrites(status: number) {
  const relay = globalThis.fetch;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) =>
    init?.method && init.method !== 'GET' ? new Response('{}', { status }) : relay(url, init));
  return () => vi.stubGlobal('fetch', relay);
}

describe('Desfazer que falha', () => {
  it.each([500, 409])('offers it again after a %s, from the current content', async (status) => {
    const ctx = await profiles();
    ctx.click('unfav-p-b');
    await pause();
    const restore = failWrites(status);
    ctx.click('banner-action');
    await pause(400);
    restore();
    expect(ctx.names()).toEqual(['a', 'c']);
    expect(state.banner?.kind).toBe('err');
    expect(state.banner?.action?.label).toBe(t('del.undo'));
    ctx.click('banner-action');
    await pause(400);
    expect(ctx.names()).toEqual(['a', 'b', 'c']);
  });

  it('does not offer it once the person is on another screen', async () => {
    const ctx = await profiles();
    ctx.click('unfav-p-b');
    await pause();
    failWrites(500);
    ctx.click('banner-action');
    state.page = 'tvs';
    await pause(400);
    expect(state.banner?.action).toBeUndefined();
  });
});

describe('Desfazer pelo teclado', () => {
  it('moves focus to the action and keeps it while it has focus or the pointer', async () => {
    const ctx = await profiles();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    offerUndo('x', 'y', () => undefined);
    state.banner!.hold!('focus', true);
    vi.advanceTimersByTime(UNDO_MS * 3);
    expect(state.banner).not.toBeNull();
    state.banner!.hold!('pointer', true);
    state.banner!.hold!('focus', false);
    vi.advanceTimersByTime(UNDO_MS * 3);
    expect(state.banner).not.toBeNull();
    state.banner!.hold!('pointer', false);
    vi.advanceTimersByTime(UNDO_MS);
    expect(state.banner).toBeNull();
    vi.useRealTimers();
    ctx.focused.length = 0;
    ctx.click('unfav-p-b', { detail: 0 });
    await pause();
    expect(ctx.focused).toContain('banner-action');
  });
});

describe('Confirmação depois de sair', () => {
  it('sends nothing when the session ended while the question was open', async () => {
    const ctx = await open();
    const session = state.session!;
    const id = session.index.devices[0].id;
    const wasm = new Engine();
    const draft = emptyDrawer(id, 'Sala', 1);
    await saveDrawerPayload(wasm, session, id, draft);
    await saveDrawerPayload(wasm, session, id, JSON.parse(JSON.stringify(session.drawers[id].payload)));
    const history = await fetchDrawerHistory(session, id);
    const relay = globalThis.fetch;
    const writes: string[] = [];
    vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
      if (init?.method && init.method !== 'GET') writes.push(String(url));
      return relay(url, init);
    });
    setConfirmForTest(async () => {
      resetSession();
      return true;
    });
    const questions: [Page, RegExp][] = [['history', /^restore-/], ['tvs', /^remove-/]];
    for (const [page, id_] of questions) {
      state.session = session;
      state.selectedTvId = id;
      state.history = { items: history, loading: false };
      state.page = page;
      await render();
      ctx.root.findAll((e) => id_.test(e.attrs.id || ''))[0].click();
      await pause();
      expect(writes, page).toEqual([]);
    }
    setConfirmForTest(null);
  });
});

describe('Copiar o código de recuperação', () => {
  it('says so when the browser cannot copy', async () => {
    const ctx = await open();
    state.pendingRecovery = { code: 'ABCD-EFGH', session: state.session!, remember: false };
    state.session = null;
    await render();
    vi.stubGlobal('navigator', {});
    ctx.root.findAll((e) => e.attrs.id === 'rec-copy')[0].click();
    await pause(30);
    expect(state.banner).toEqual({ kind: 'err', text: t('recovery.copy_failed') });
    vi.stubGlobal('navigator', { clipboard: { writeText: async () => undefined } });
    ctx.root.findAll((e) => e.attrs.id === 'rec-copy')[0].click();
    await pause(30);
    expect(state.banner?.text).toBe(t('recovery.copied'));
    state.pendingRecovery = null;
  });
});
