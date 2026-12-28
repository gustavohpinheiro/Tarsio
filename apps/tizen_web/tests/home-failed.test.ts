// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { Core } from '../src/core/engine';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import { setLang, tr } from '../src/ui/strings';
import { HomeScreen } from '../src/ui/screens/home';
import { OnboardingScreen } from '../src/ui/screens/onboarding';
import { SettingsScreen } from '../src/ui/screens/settings';
import { App } from '../src/ui/app';
import type { Ctx } from '../src/ui/ctx';
import type { EngineApi } from '../src/types';

vi.mock('qrcode', () => ({ default: { toDataURL: async () => 'data:qr' } }));

const { Engine: WasmEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const activeHomes: HomeScreen[] = [];

class El {
  tagName = 'DIV';
  className = '';
  textContent = '';
  innerHTML = '';
  style: Record<string, string> = {};
  attributes: Record<string, string> = {};
  children: El[] = [];
  parentElement: El | null = null;
  listeners: Record<string, ((e?: unknown) => void)[]> = {};
  classList = {
    contains: (c: string) => this.className.split(/\s+/).includes(c),
    toggle: (c: string, f?: boolean) => {
      const has = this.classList.contains(c);
      if (f === undefined ? !has : f && !has) this.className = (this.className + ' ' + c).trim();
      else if (f === false && has) this.className = this.className.split(/\s+/).filter(x => x !== c).join(' ');
    },
    add: (...cs: string[]) => cs.forEach(c => this.classList.toggle(c, true)),
    remove: (...cs: string[]) => cs.forEach(c => this.classList.toggle(c, false)),
  };
  get firstChild(): El | null { return this.children[0] ?? null; }
  appendChild(c: El) { c.parentElement = this; this.children.push(c); return c; }
  insertBefore(c: El, ref: El | null) {
    c.parentElement = this;
    const i = ref ? this.children.indexOf(ref) : -1;
    if (i >= 0) this.children.splice(i, 0, c);
    else this.children.push(c);
    return c;
  }
  removeChild(c: El) { this.children = this.children.filter(x => x !== c); c.parentElement = null; return c; }
  remove() { this.parentElement?.removeChild(this); }
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  addEventListener(ev: string, fn: (e?: unknown) => void) { (this.listeners[ev] ??= []).push(fn); }
  click() { for (const fn of this.listeners.click ?? []) fn({ target: this, stopPropagation() {} }); }
  querySelector(sel: string): El | null {
    const cls = sel.replace(/^\./, '');
    return this.all().find(n => n !== this && n.classList.contains(cls)) ?? null;
  }
  getBoundingClientRect() { return { left: 0, top: 0, width: 100, height: 44 }; }
  all(): El[] { return [this as El].concat(...this.children.map(c => c.all())); }
}

function makeCtx(over: { loading?: boolean; authPending?: boolean; child?: boolean } = {}) {
  const engine = new WasmEngine() as EngineApi;
  if (over.authPending) {
    const origProfiles = engine.profiles.bind(engine);
    engine.profiles = () => {
      const p = JSON.parse(origProfiles());
      p.auth_pending = true;
      return JSON.stringify(p);
    };
    engine.sensitive_allowed = () => false;
  }
  const core = new Core(engine, () => '');
  const store = new Store(new MemoryKV());
  const dispatched: Record<string, unknown>[] = [];
  const editSource = vi.fn();
  const toast = vi.fn();
  let home: HomeScreen | null = null;
  const ctx = {
    core,
    store,
    net: { dev: false },
    modal: { open: false, choose: vi.fn(), confirm: vi.fn(), closeAll: vi.fn(), pin: vi.fn() },
    resume: new ResumeStore(store, () => 1000),
    prefs: () => ({}),
    snap: () => core.snapshot(),
    dispatch: (a: Record<string, unknown>) => {
      dispatched.push(a);
      core.dispatch(a);
      home?.refresh();
    },
    go: vi.fn(),
    toast,
    savePrefs: vi.fn(),
    audioPrefs: () => ({}),
    setAudio: vi.fn(),
    nowSec: () => 1000,
    persistUser: vi.fn(),
    openDetail: vi.fn(),
    playCatchup: vi.fn(),
    playItem: vi.fn(),
    pressBack: vi.fn(),
    isLight: () => false,
    refresh: () => home?.refresh(),
    stateRevision: () => 1,
    isLoading: () => !!over.loading,
    isBootLoading: () => false,
    editSource,
  } as unknown as Ctx;
  return {
    engine,
    core,
    store,
    dispatched,
    editSource,
    toast,
    ctx,
    attachHome: (h: HomeScreen) => { home = h; activeHomes.push(h); },
  };
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  vi.stubGlobal('document', {
    documentElement: { classList: { contains: () => false } },
    body: { classList: { toggle() {}, add() {}, remove() {} } },
    createElement: (tag: string) => Object.assign(new El(), { tagName: tag.toUpperCase() }),
    createTextNode: (t: string) => Object.assign(new El(), { textContent: t }),
    getElementById: () => null,
    querySelectorAll: () => [],
  });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  setLang('pt-BR');
});

afterEach(() => {
  while (activeHomes.length) activeHomes.pop()!.onHide();
  vi.runOnlyPendingTimers();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('Início com fonte inicial falhada (caminho real)', () => {
  it('após reinício via reducer (SourcesLoaded -> Home) mostra nome da lista, motivo e ações sem expor endereço ou senha', () => {
    const t = makeCtx();
    t.store.save('secrets', { 'src:x1': 'SenhaSuperSecreta123' });
    t.store.save('source_errors', { x1: 'auth' });
    t.core.dispatch({
      type: 'sources_loaded',
      sources: [{
        id: 'x1',
        name: 'Minha Xtream',
        kind: 'xtream',
        url: 'http://privado.exemplo.invalid:8080',
        username: 'usuario_secreto',
        secret_ref: 'src:x1',
        user_agent: null,
        refresh_hours: 24,
      }],
    });
    expect(t.core.snapshot().screen).toBe('home');

    const home = new HomeScreen(t.ctx);
    t.attachHome(home);
    home.onShow();

    const root = home.el as unknown as El;
    const failed = root.querySelector('.home-failed-empty');
    expect(failed).not.toBeNull();
    const texts = failed!.all().map(n => n.textContent);
    expect(texts).toContain('Minha Xtream');
    expect(texts).toContain(tr('diagnosis.auth'));
    const allJoined = texts.join(' ');
    expect(allJoined).not.toContain('privado.exemplo.invalid');
    expect(allJoined).not.toContain('SenhaSuperSecreta123');
    expect(allJoined).not.toContain('usuario_secreto');

    const btns = failed!.all().filter(n => n.classList.contains('btn'));
    expect(btns.map(b => b.textContent)).toEqual([tr('first.retry'), tr('first.edit_playlist')]);
    expect(btns[0].classList.contains('focus')).toBe(true);

    // Navegação por controle remoto e toque
    expect(home.onKey('right')).toBe(true);
    expect(btns[1].classList.contains('focus')).toBe(true);
    expect(home.onKey('ok')).toBe(true);
    expect(t.editSource).toHaveBeenCalledWith('x1');

    expect(home.onKey('left')).toBe(true);
    expect(btns[0].classList.contains('focus')).toBe(true);
    btns[0].click();
    expect(t.dispatched).toContainEqual({ type: 'refresh_source', id: 'x1' });
    expect(t.store.load<Record<string, string>>('source_errors', {})['x1']).toBe('auth');
    expect((home.el as unknown as El).querySelector('.home-failed-empty')).not.toBeNull();

    // Mesmo se `download` começar e depois for cancelado/adiado (`idle`) antes de um resultado, o motivo permanece na Home
    const app = Object.create(App.prototype) as any;
    app.core = t.core;
    app.store = t.store;
    app.backgroundStages = { begin: vi.fn(), end: vi.fn() };
    app.stagePercent = { next: () => undefined, end: vi.fn() };
    app.refresh = () => home.refresh();
    app.screen = home;
    app.onStatus({ phase: 'download', sourceId: 'x1', message: '' });
    app.onStatus({ phase: 'idle', sourceId: 'x1', message: '' });
    const afterCancel = (home.el as unknown as El).querySelector('.home-failed-empty');
    expect(afterCancel).not.toBeNull();
    expect(afterCancel!.all().map(n => n.textContent)).toContain(tr('diagnosis.auth'));
  });

  it('cobre falha após Continuar em segundo plano / Pular e some quando o conteúdo chega', () => {
    const t = makeCtx();
    // Entrada real de primeira abertura -> adiciona fonte -> Continuar em segundo plano -> Home
    const onb = new OnboardingScreen(t.ctx, vi.fn(), undefined, vi.fn());
    t.core.dispatch({
      type: 'add_source',
      source: { id: 's1', name: 'Lista Principal', kind: 'm3u_url', url: 'http://exemplo.invalid/l.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 },
    });
    onb.refresh();
    expect(onb.onKey('ok')).toBe(true); // Continuar em segundo plano
    expect(t.core.snapshot().screen).toBe('home');

    const home = new HomeScreen(t.ctx);
    t.attachHome(home);
    home.onShow();
    // Sem erro ainda: mostra apenas estado vazio normal / dica
    expect((home.el as unknown as El).querySelector('.home-failed-empty')).toBeNull();

    // Carga falha depois em segundo plano
    t.store.save('source_errors', { s1: 'removed' });
    home.refresh();
    const failed = (home.el as unknown as El).querySelector('.home-failed-empty');
    expect(failed).not.toBeNull();
    expect(failed!.all().map(n => n.textContent)).toContain('Lista Principal');
    expect(failed!.all().map(n => n.textContent)).toContain(tr('diagnosis.removed'));

    // Assim que o conteúdo chega, substitui o aviso de erro pelas faixas normais
    t.engine.load_m3u_packed('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="Canais",Canal Um\nhttp://exemplo.invalid/1.ts\n'), null);
    t.store.save('fetched', { s1: 1000 });
    t.store.save('source_errors', {});
    home.refresh();
    expect((home.el as unknown as El).querySelector('.home-failed-empty')).toBeNull();
  });

  it('respeita lista desligada, auth_pending, perfil infantil e PIN em perfil adulto', () => {
    // 1. Lista desligada (oculta): não aparece na Home
    const disabled = makeCtx();
    disabled.core.dispatch({
      type: 'sources_loaded',
      sources: [{ id: 's1', name: 'Oculta', kind: 'm3u_url', url: 'http://x.invalid/a.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 }],
    });
    disabled.engine.set_source_enabled('s1', false);
    disabled.store.save('source_errors', { s1: 'removed' });
    const homeDis = new HomeScreen(disabled.ctx);
    disabled.attachHome(homeDis);
    expect((homeDis.el as unknown as El).querySelector('.home-failed-empty')).toBeNull();

    // 2. auth_pending = true: não expõe lista nem ações antes de liberar PIN
    const pending = makeCtx({ authPending: true });
    pending.core.dispatch({
      type: 'sources_loaded',
      sources: [{ id: 's1', name: 'Secreta', kind: 'm3u_url', url: 'http://x.invalid/a.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 }],
    });
    pending.store.save('source_errors', { s1: 'removed' });
    const homePend = new HomeScreen(pending.ctx);
    pending.attachHome(homePend);
    expect((homePend.el as unknown as El).querySelector('.home-failed-empty')).toBeNull();

    // 3. Perfil infantil: não expõe edição de fontes
    const child = makeCtx();
    child.core.dispatch({
      type: 'sources_loaded',
      sources: [{ id: 's1', name: 'Adulto', kind: 'm3u_url', url: 'http://x.invalid/a.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 }],
    });
    child.engine.add_profile('kids', 'Criança');
    child.engine.set_pin('1234', 'salt-1');
    child.engine.configure_child('kids', true, '1234');
    child.engine.select_profile('kids');
    child.store.save('source_errors', { s1: 'removed' });
    const homeChild = new HomeScreen(child.ctx);
    child.attachHome(homeChild);
    expect((homeChild.el as unknown as El).querySelector('.home-failed-empty')).toBeNull();

    // A locked profile still has to pass the existing access checks.
    const locked = makeCtx();
    locked.core.dispatch({
      type: 'sources_loaded',
      sources: [
        { id: 's1', name: 'ComConteudoBloqueado', kind: 'm3u_url', url: 'http://x.invalid/1.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 },
        { id: 's2', name: 'OutraFalha', kind: 'm3u_url', url: 'http://x.invalid/2.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 },
      ],
    });
    locked.engine.set_pin('1234', 'salt-2');
    locked.engine.load_m3u_packed('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="Restrito",Canal X\nhttp://x.invalid/x.ts\n'), null);
    const cats = locked.core.categories('live');
    if (cats.length) locked.engine.set_category_locked(cats[0].id, true);
    locked.engine.lock_now();
    locked.store.save('source_errors', { s2: 'removed' });
    const homeLocked = new HomeScreen(locked.ctx);
    locked.attachHome(homeLocked);
    expect((homeLocked.el as unknown as El).querySelector('.home-failed-empty')).toBeNull();

    // 5. Perfil adulto com PIN pendente: clicar em Editar lista via App pede PIN antes de abrir o formulário
    const pinApp = Object.create(App.prototype) as any;
    const modalPin = vi.fn();
    pinApp.core = pending.core;
    pinApp.modal = { pin: modalPin };
    pinApp.toast = vi.fn();
    pinApp.editSource('s1');
    expect(modalPin).toHaveBeenCalledTimes(1);

    // 6. Perfil infantil bloqueado: clicar em Editar lista via App avisa que exige PIN adulto
    const childApp = Object.create(App.prototype) as any;
    childApp.core = child.core;
    childApp.modal = { pin: vi.fn() };
    childApp.toast = vi.fn();
    childApp.editSource('s1');
    expect(childApp.toast).toHaveBeenCalledWith(tr('profile.child_pin_required'));
    expect(childApp.modal.pin).not.toHaveBeenCalled();
  });

  it('keeps the failure after backing out of Edit and while a saved edit awaits its result', async () => {
    const t = makeCtx();
    const source = { id: 'test', name: 'Playlist', kind: 'm3u_url', url: 'https://example.invalid/playlist.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 };
    t.store.save('sources', [source]);
    t.store.save('source_errors', { test: 'auth' });
    t.core.dispatch({ type: 'sources_loaded', sources: [source] });
    const form = vi.fn();
    t.ctx.modal.form = form;
    const app = Object.assign(Object.create(App.prototype), t.ctx) as any;
    delete app.editSource;
    t.ctx.editSource = (id) => app.editSource(id);
    const home = new HomeScreen(t.ctx);
    t.attachHome(home);
    home.onShow();
    expect(home.onKey('right')).toBe(true);
    expect(home.onKey('ok')).toBe(true);
    expect(form).toHaveBeenCalledTimes(1);
    // Closing the form without submitting returns to Home.
    home.refresh();
    expect((home.el as unknown as El).querySelector('.home-failed-empty')?.all().map(n => n.textContent)).toContain(tr('diagnosis.auth'));
    expect(t.dispatched).toEqual([]);
    expect(home.onKey('ok')).toBe(true);
    form.mock.calls[1][3]({ name: source.name, url: source.url, hours: '24' });
    await Promise.resolve();
    expect(t.dispatched).toContainEqual({ type: 'add_source', source });
    expect(t.store.load('source_errors', {})).toEqual({ test: 'auth' });
  });

  it('shows loading for only the playlist being retried and updates its reason on completion', () => {
    const t = makeCtx();
    const source = { id: 'test', name: 'Playlist', kind: 'm3u_url', url: 'https://example.invalid/playlist.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 };
    t.core.dispatch({ type: 'sources_loaded', sources: [source, { ...source, id: 'other', name: 'Other playlist' }] });
    t.store.save('source_errors', { test: 'auth', other: 'auth' });
    let busy = false;
    const app = Object.assign(Object.create(App.prototype), t.ctx, {
      exec: { isLoading: (id: string) => busy && id === 'test' },
      backgroundStages: { begin: vi.fn(), end: vi.fn() },
      stagePercent: { next: () => undefined, end: vi.fn() },
      altOffers: { ok: vi.fn() },
      offerAltServer: vi.fn(),
    }) as any;
    const settings = new SettingsScreen(app, 'sources') as any;
    app.refresh = () => settings.refresh();
    const row = (name = 'Playlist') => settings.rows.find((r: { label: string }) => r.label === name);
    expect(row().hint).toContain(tr('diagnosis.auth'));
    busy = true;
    app.onStatus({ phase: 'download', sourceId: 'test', message: '' });
    settings.refresh();
    expect(row().value).toContain(tr('loading.source', source.name));
    expect(row().hint).not.toContain(tr('diagnosis.auth'));
    expect(row('Other playlist').hint).toContain(tr('diagnosis.auth'));
    app.onStatus({ phase: 'error', sourceId: 'test', message: 'removed' });
    expect(row().value).toContain(tr('loading.source', source.name));
    expect(row().hint).not.toContain(tr('diagnosis.removed'));
    busy = false;
    settings.refresh();
    expect(row().hint).toContain(tr('diagnosis.removed'));
    expect(row().hint).not.toContain(tr('diagnosis.auth'));
    app.onStatus({ phase: 'done', sourceId: 'test', message: '' });
    expect(row().hint).not.toContain(tr('diagnosis.removed'));
    expect(row().value).not.toContain(tr('loading.source', source.name));
  });

  it('no casco fino (Android/desktop), lista com tudo oculto ou bloqueado cujo refresh falha não exibe falha de carga nem revela conteúdo oculto', () => {
    const t = makeCtx();
    t.core.dispatch({
      type: 'sources_loaded',
      sources: [{ id: 's1', name: 'TudoOculto', kind: 'm3u_url', url: 'http://x.invalid/a.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 }],
    });
    // Simula WebView fino Android/desktop: `source_counts` filtra ocultas/bloqueadas (retorna 0),
    // enquanto `source_catalog_count` distingue catálogo guardado (> 0) de ausente (0).
    let rawCatalog = 5;
    t.engine.source_counts = () => JSON.stringify({ live: 0, vod: 0, series: 0 });
    t.engine.source_catalog_count = () => rawCatalog;
    t.store.save('source_errors', { s1: 'provider_down' });

    const home = new HomeScreen(t.ctx);
    t.attachHome(home);
    home.onShow();
    const root = home.el as unknown as El;
    expect(root.querySelector('.home-failed-empty')).toBeNull();
    const plainTexts = root.all().map(n => n.textContent).join(' ');
    expect(plainTexts).not.toContain(tr('first.import_failed'));
    expect(plainTexts).not.toContain('TudoOculto');
    expect(plainTexts).toContain(tr('home.hint'));

    // Quando o catálogo realmente está ausente (`source_catalog_count === 0`), exibe o aviso de falha
    rawCatalog = 0;
    t.store.save('source_errors', { s1: 'removed' });
    home.refresh();
    expect(root.querySelector('.home-failed-empty')).not.toBeNull();
  });

  it('offers Retry and Edit for a failed playlist when another playlist has only hidden items', () => {
    const t = makeCtx();
    const failed = { id: 'failed', name: 'Failed playlist', kind: 'm3u_url', url: 'https://example.invalid/playlist.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 };
    const hidden = { ...failed, id: 'hidden', name: 'Hidden playlist' };
    t.core.dispatch({ type: 'sources_loaded', sources: [failed, hidden] });
    t.engine.source_catalog_count = (id) => id === hidden.id ? 5 : 0;
    t.store.save('source_errors', { failed: 'removed', hidden: 'auth' });
    const home = new HomeScreen(t.ctx);
    t.attachHome(home);
    home.onShow();
    const state = (home.el as unknown as El).querySelector('.home-failed-empty');
    const texts = state?.all().map(n => n.textContent);
    expect(texts).toContain(failed.name);
    expect(texts).toContain(tr('diagnosis.removed'));
    expect(texts).not.toContain(hidden.name);
    expect(home.onKey('ok')).toBe(true);
    expect(t.dispatched).toContainEqual({ type: 'refresh_source', id: failed.id });
    expect(home.onKey('right')).toBe(true);
    expect(home.onKey('ok')).toBe(true);
    expect(t.editSource).toHaveBeenCalledWith(failed.id);
  });
});
