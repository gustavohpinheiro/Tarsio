// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Core } from '../src/core/engine';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import type { Ctx } from '../src/ui/ctx';
import type { EngineApi } from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface FakeNode {
  tagName: string;
  children: FakeNode[];
  parentNode: FakeNode | null;
  style: Record<string, string>;
  dataset: Record<string, string>;
  textContent: string;
  innerHTML: string;
  className: string;
  classList: {
    add(...c: string[]): void;
    remove(...c: string[]): void;
    toggle(c: string, force?: boolean): void;
    contains(c: string): boolean;
  };
  appendChild(child: any): any;
  insertBefore(child: any, ref: any): any;
  removeChild(child: any): any;
  remove(): void;
  setAttribute(k: string, v: string): void;
  getAttribute(k: string): string | null;
  removeAttribute(k: string): void;
  addEventListener(): void;
  removeEventListener(): void;
  querySelectorAll(sel?: string): any[];
  querySelector(sel?: string): any;
  getElementsByTagName(tag: string): any[];
  getBoundingClientRect(): { width: number; height: number; top: number; left: number };
  scrollIntoView(): void;
  focus(): void;
  blur(): void;
}

function collectText(node: any): string {
  if (!node) return '';
  if (typeof node.nodeValue === 'string') return node.nodeValue;
  const own = typeof node.ownText === 'string' ? node.ownText : '';
  const html = typeof node.innerHTML === 'string' ? node.innerHTML : '';
  const childText = Array.isArray(node.children) ? node.children.map(collectText).join(' ') : '';
  return [own, html, childText].filter(Boolean).join(' ');
}

function createDomHarness() {
  const mutationSnapshots: string[] = [];
  const addedMutations: string[] = [];
  let rootObserved: FakeNode | null = null;
  let observing = false;

  const isConnectedToRoot = (n: FakeNode | null): boolean => {
    let cur = n;
    while (cur) {
      if (cur === rootObserved) return true;
      cur = cur.parentNode;
    }
    return false;
  };

  const recordIfObserved = (target: FakeNode, addedText?: string) => {
    if (!observing || !rootObserved) return;
    if (isConnectedToRoot(target)) {
      mutationSnapshots.push(collectText(rootObserved));
      if (addedText) addedMutations.push(addedText);
    }
  };

  const makeEl = (tag = 'div'): FakeNode => {
    const classes = new Set<string>();
    const children: FakeNode[] = [];
    const attrs: Record<string, string> = {};
    const style: Record<string, string> = {};
    let ownText = '';
    let html = '';

    const el: any = {
      tagName: tag.toUpperCase(),
      children,
      parentNode: null as FakeNode | null,
      style,
      dataset: {},
      value: '',
      clientWidth: 1600,
      clientHeight: 900,
      scrollTop: 0,
      get firstChild() { return children[0] ?? null; },
      get firstElementChild() { return children[0] ?? null; },
      get ownText() { return ownText; },
      get textContent() { return collectText(el); },
      set textContent(v: string) {
        children.length = 0;
        html = '';
        ownText = String(v ?? '');
        recordIfObserved(el, ownText);
      },
      get innerHTML() { return html; },
      set innerHTML(v: string) {
        children.length = 0;
        ownText = '';
        html = String(v ?? '');
        recordIfObserved(el, html);
      },
      get className() { return Array.from(classes).join(' '); },
      set className(v: string) {
        classes.clear();
        for (const c of String(v ?? '').split(/\s+/)) if (c) classes.add(c);
      },
      classList: {
        add: (...c: string[]) => c.forEach((x) => classes.add(x)),
        remove: (...c: string[]) => c.forEach((x) => classes.delete(x)),
        toggle: (c: string, force?: boolean) => {
          if (force === undefined) {
            if (classes.has(c)) classes.delete(c);
            else classes.add(c);
          } else if (force) classes.add(c);
          else classes.delete(c);
        },
        contains: (c: string) => classes.has(c),
      },
      appendChild(child: any) {
        if (!child) return child;
        if (child.__frag) {
          for (const c of child.children) el.appendChild(c);
          return child;
        }
        if (child.parentNode) child.parentNode.removeChild(child);
        child.parentNode = el;
        children.push(child);
        recordIfObserved(el, collectText(child));
        return child;
      },
      insertBefore(child: any, ref: any) {
        if (!child) return child;
        if (child.parentNode) child.parentNode.removeChild(child);
        child.parentNode = el;
        const idx = ref ? children.indexOf(ref) : -1;
        if (idx >= 0) children.splice(idx, 0, child);
        else children.push(child);
        recordIfObserved(el, collectText(child));
        return child;
      },
      removeChild(child: any) {
        const idx = children.indexOf(child);
        if (idx >= 0) children.splice(idx, 1);
        if (child) child.parentNode = null;
        recordIfObserved(el);
        return child;
      },
      remove() {
        if (el.parentNode) el.parentNode.removeChild(el);
      },
      setAttribute(k: string, v: string) { attrs[k] = String(v); },
      getAttribute(k: string) { return attrs[k] ?? null; },
      removeAttribute(k: string) { delete attrs[k]; },
      addEventListener() {},
      removeEventListener() {},
      querySelectorAll(sel?: string) {
        if (!sel || !sel.startsWith('.')) return [];
        const cls = sel.slice(1);
        const out: FakeNode[] = [];
        const walk = (n: FakeNode) => {
          for (const c of n.children) {
            if (c.classList?.contains(cls)) out.push(c);
            if (Array.isArray(c.children)) walk(c);
          }
        };
        walk(el);
        return out;
      },
      querySelector(sel?: string) { return el.querySelectorAll(sel)[0] ?? null; },
      getElementsByTagName(t: string) {
        const out: FakeNode[] = [];
        const targetTag = t.toUpperCase();
        const walk = (n: FakeNode) => {
          for (const c of n.children) {
            if (c.tagName === targetTag || t === '*') out.push(c);
            if (Array.isArray(c.children)) walk(c);
          }
        };
        walk(el);
        return out;
      },
      getBoundingClientRect() { return { width: 1200, height: 600, top: 0, left: 0 }; },
      scrollIntoView() {},
      focus() {},
      blur() {},
    };
    return el;
  };

  const ui = makeEl('div');
  const stage = makeEl('div');
  stage.appendChild(ui);
  rootObserved = ui;

  const doc = {
    documentElement: makeEl('html'),
    body: makeEl('body'),
    createElement: (tag: string) => makeEl(tag),
    createTextNode: (t: string) => ({ nodeValue: String(t), parentNode: null as FakeNode | null }),
    createDocumentFragment: () => ({ __frag: true, children: [] as any[], appendChild(c: any) { this.children.push(c); return c; } }),
    getElementById: (id: string) => (id === 'ui' ? ui : id === 'stage' ? stage : null),
    querySelectorAll: (sel?: string) => ui.querySelectorAll(sel),
    querySelector: (sel?: string) => ui.querySelector(sel),
  };

  return {
    doc,
    ui,
    startObserving() {
      mutationSnapshots.length = 0;
      addedMutations.length = 0;
      observing = true;
    },
    stopObserving() {
      observing = false;
    },
    snapshots() {
      return [...mutationSnapshots];
    },
    addedTexts() {
      return [...addedMutations];
    },
  };
}

function makeCtx(core: Core, store: Store, resume: ResumeStore, overrides: Partial<Ctx> = {}): Ctx {
  let rev = 1;
  return {
    core,
    store,
    net: {} as Ctx['net'],
    loader: { recentNews: async () => [] } as unknown as Ctx['loader'],
    playback: {} as Ctx['playback'],
    modal: { choose: () => {}, confirm: () => {}, pin: () => {}, form: () => {} } as unknown as Ctx['modal'],
    resume,
    imdb: {} as Ctx['imdb'],
    tmdb: {} as Ctx['tmdb'],
    epg: {} as Ctx['epg'],
    snap: () => core.snapshot(),
    dispatch: (a) => core.dispatch(a),
    go: () => {},
    toast: () => {},
    prefs: () => ({}) as ReturnType<Ctx['prefs']>,
    savePrefs: () => {},
    audioPrefs: () => ({ normalization: 'off', equalizer: 'flat', gainDb: 0 }),
    setAudio: () => {},
    nowSec: () => 1_700_000_000,
    persistUser: () => { rev++; },
    unlockPin: (pin) => core.raw.unlock(pin),
    selectProfile: () => {},
    openDetail: () => {},
    playCatchup: () => {},
    playItem: () => {},
    pressBack: () => {},
    isLight: () => false,
    refresh: () => {},
    stateRevision: () => rev + resume.recommendationRevision(),
    isLoading: () => false,
    isBootLoading: () => false,
    ...overrides,
  };
}

async function flushUi(ticks = 10): Promise<void> {
  for (let i = 0; i < ticks; i++) {
    await new Promise<void>((r) => setTimeout(r, 0));
  }
}

describe.skipIf(!available)('troca para perfil infantil não vaza recomendações do perfil adulto', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it('nunca exibe títulos adultos no DOM ao trocar de perfil adulto para infantil (observando mutações)', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => EngineApi };
    const raw = new Engine();
    const core = new Core(raw, () => '');
    core.dispatch({
      type: 'add_source',
      source: { id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test', username: 'u', secret_ref: null, user_agent: null, refresh_hours: 24 },
    });
    raw.load_xtream(
      's',
      'http://tv.test',
      'u',
      'p',
      'vod',
      JSON.stringify([
        { category_id: '1', category_name: 'Ação Adulta' },
        { category_id: '2', category_name: 'Infantil' },
      ]),
      JSON.stringify([
        { stream_id: 1, name: 'Filme Adulto Visto', category_id: '1' },
        { stream_id: 2, name: 'Recomendado Adulto Proibido', category_id: '1' },
        { stream_id: 3, name: 'Desenho Infantil Seguro', category_id: '2' },
      ]),
    );
    const nowSec = Math.floor(Date.now() / 1000);
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => nowSec);
    resume.setProfile('default');
    resume.save({ id: 's:1', kind: 'vod', name: 'Filme Adulto Visto' }, 100, 100);
    raw.set_progress('s:1', 100, 100, nowSec);

    const kidsCat = core.categories('vod').find((c) => c.name === 'Infantil');
    expect(kidsCat).toBeDefined();
    raw.add_profile('kids', 'Criança');
    raw.configure_child('kids', true, '');
    raw.set_child_grant('kids', 's', 'vod', kidsCat!.id, true, '');

    const ctx = makeCtx(core, store, resume, { nowSec: () => nowSec });
    const { HomeScreen } = await import('../src/ui/screens/home');
    const { tr } = await import('../src/ui/strings');

    // 1. Perfil adulto carrega recomendações no cache em memória
    const adultHome = new HomeScreen(ctx);
    let childHome: InstanceType<typeof HomeScreen> | undefined;
    try {
      dom.ui.appendChild(adultHome.el);
      await flushUi(15);
      expect(collectText(dom.ui)).toContain(tr('recommend.title'));
      expect(collectText(dom.ui)).toContain('Recomendado Adulto Proibido');

      // 2. Troca para o perfil infantil e observa TODAS as mutações no DOM
      adultHome.onHide();
      adultHome.el.remove();
      raw.select_profile_with_pin('kids', '');
      resume.setProfile('kids');

      dom.startObserving();
      childHome = new HomeScreen(ctx);
      dom.ui.appendChild(childHome.el);
      await flushUi(15);
      dom.stopObserving();

      const leakedSnapshot = dom.snapshots().find(
        (txt) => txt.includes('Recomendado Adulto Proibido') || txt.includes('Filme Adulto Visto'),
      );
      expect(leakedSnapshot).toBeUndefined();
      expect(collectText(dom.ui)).toContain('Desenho Infantil Seguro');
    } finally {
      adultHome.onHide();
      childHome?.onHide();
    }
  }, 90_000);

  it('guarda de regressão: troca na mesma instância (sem recommendation_revision) e descarta cálculo assíncrono em andamento', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let activeProfile = 'adult';
    let stepCalls = 0;
    let finishCalls = 0;
    let fakeNow = 100;
    vi.spyOn(performance, 'now').mockImplementation(() => fakeNow);
    let releaseStep!: () => void;
    const stepStarted = new Promise<void>((resolve) => {
      releaseStep = resolve;
    });
    const persistedRecs: string[] = [];
    const adultRecItem = { id: 'r-adult', kind: 'vod' as const, name: 'Recomendado Adulto Assíncrono', cat: '1' };
    const adultItem = { id: 'm-adult', kind: 'vod' as const, name: 'Thriller Adulto Cacheado', cat: '1' };
    const childItem = { id: 'm-child', kind: 'vod' as const, name: 'Aventura Infantil', cat: '2' };

    const raw = {
      profiles: () =>
        JSON.stringify({
          active: activeProfile,
          profiles: [
            { id: 'adult', name: 'Adulto', child: false, has_pin: false },
            { id: 'kids', name: 'Criança', child: true, has_pin: false },
          ],
        }),
      t: (k: string) => k,
      anonymous: () => false,
      can_access_resume: () => true,
      toggle_favorite: () => false,
      recommendations_begin: () => activeProfile === 'adult',
      recommendations_total: () => (activeProfile === 'adult' ? 10 : 0),
      recommendations_step: (offset: number) => {
        stepCalls++;
        fakeNow += 15;
        if (stepCalls === 1) releaseStep();
        return offset + 5;
      },
      recommendations_finish: () => {
        finishCalls++;
        return JSON.stringify([adultRecItem]);
      },
      cache_recommendations_set: (ids: string) => {
        persistedRecs.push(`${activeProfile}:${ids}`);
        return true;
      },
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'home',
        return_screen: 'home',
        onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR',
          light_mode: false,
          show_logos: true,
          show_preview: false,
          epg_shift_hours: 0,
          buffer_ms: 2500,
          audio_passthrough: false,
          onboarding_completed: true,
          logos: true,
          preview: false,
          animations: true,
          allowed_cleartext_hosts: [],
        },
        notice: null,
        entry: null,
        session: null,
        sessions: 0,
        last_channel: null,
        now_ms: 0,
        counts: { live: 0, vod: 1, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: false,
        unlocked: false,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 1, items: [activeProfile === 'adult' ? adultItem : childItem] });

    const ctx = makeCtx(core, store, resume);
    const { HomeScreen } = await import('../src/ui/screens/home');

    const screen = new HomeScreen(ctx);
    try {
      dom.ui.appendChild(screen.el);
      // Aguarda o cálculo assíncrono do perfil adulto entrar no meio do laço (`recommendations_step`)
      await stepStarted;
      expect(stepCalls).toBe(1);

      // Troca para infantil antes de o cálculo adulto terminar (sem `recommendation_revision` no bridge)
      activeProfile = 'kids';
      resume.setProfile('kids');
      dom.startObserving();
      screen.refresh();
      expect(collectText(dom.ui)).not.toContain('Thriller Adulto Cacheado');
      expect(collectText(dom.ui)).not.toContain('Recomendado Adulto Assíncrono');
      await flushUi(15);
      // Também aguarda o timer do hero (focusDetailDelay) para garantir que o destaque não traz título adulto
      await new Promise<void>((r) => setTimeout(r, 250));
      dom.stopObserving();

      expect(
        dom.addedTexts().find((t) => t.includes('Thriller Adulto Cacheado') || t.includes('Recomendado Adulto Assíncrono')),
      ).toBeUndefined();
      expect(finishCalls).toBe(0);
      expect(persistedRecs.some((p) => p.includes('r-adult'))).toBe(false);
      expect(collectText(dom.ui)).toContain('Aventura Infantil');
      expect(collectText(dom.ui)).not.toContain('Thriller Adulto Cacheado');
      expect(collectText(dom.ui)).not.toContain('Recomendado Adulto Assíncrono');
    } finally {
      screen.onHide();
      vi.restoreAllMocks();
    }
  });

  it('novidades (news) na Home descarta itens e busca assíncrona do perfil anterior ao trocar para infantil', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let activeProfile = 'adult';
    let resolveNews!: (items: any[]) => void;
    let newsCall = 0;
    const raw = {
      profiles: () =>
        JSON.stringify({
          active: activeProfile,
          profiles: [
            { id: 'adult', name: 'Adulto', child: false, has_pin: false },
            { id: 'kids', name: 'Criança', child: true, has_pin: false },
          ],
        }),
      t: (k: string) => k,
      anonymous: () => false,
      can_access_resume: () => true,
      toggle_favorite: () => false,
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'home',
        return_screen: 'home',
        onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false,
          epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true,
          logos: true, preview: false, animations: true, allowed_cleartext_hosts: [],
        },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 1, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 1, items: [{ id: 'c1', kind: 'vod', name: 'Desenho Geral' }] });

    const ctx = makeCtx(core, store, resume, {
      loader: {
        recentNews: () => {
          newsCall++;
          if (newsCall === 1) {
            return new Promise((r) => { resolveNews = r; });
          }
          return Promise.resolve([{ id: 'nc1', kind: 'vod', name: 'Novidade Infantil' }]);
        },
      } as unknown as Ctx['loader'],
    });
    const { HomeScreen } = await import('../src/ui/screens/home');

    const screen = new HomeScreen(ctx);
    try {
      dom.ui.appendChild(screen.el);
      await flushUi(5);

      // Troca para o perfil infantil com mesmas contagens enquanto `recentNews` do adulto ainda está pendente
      activeProfile = 'kids';
      resume.setProfile('kids');
      dom.startObserving();
      screen.refresh();
      // Resolve a chamada antiga (adulta) depois da troca
      resolveNews([{ id: 'na1', kind: 'vod', name: 'Novidade Adulta Secreta' }]);
      await flushUi(10);
      dom.stopObserving();

      expect(dom.snapshots().find((t) => t.includes('Novidade Adulta Secreta'))).toBeUndefined();
      expect(collectText(dom.ui)).toContain('Novidade Infantil');
    } finally {
      screen.onHide();
    }
  });

  it('mantém foco em recommended#5 quando recommendation_revision muda no mesmo perfil e reduz chamadas a profiles()', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let recRev = '1';
    let profileCalls = 0;
    const recs = Array.from({ length: 8 }, (_, i) => ({ id: `r${i}`, kind: 'vod' as const, name: `Rec ${i}` }));
    const updatedRecs = Array.from({ length: 8 }, (_, i) => ({ id: `r${i}`, kind: 'vod' as const, name: `Rec ${i}` }));

    const raw = {
      profiles: () => {
        profileCalls++;
        return JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: false }] });
      },
      t: (k: string) => k,
      anonymous: () => false,
      access_revision: () => 1,
      recommendation_revision: () => recRev,
      can_access_resume: () => true,
      toggle_favorite: () => false,
      recommendations_begin: () => true,
      recommendations_total: () => 1,
      recommendations_step: () => 1,
      recommendations_finish: () => JSON.stringify(recRev === '1' ? recs : updatedRecs),
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'home', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false,
          epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true,
          logos: true, preview: false, animations: true, allowed_cleartext_hosts: [],
        },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 8, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 1, items: [{ id: 'm0', kind: 'vod', name: 'Filme 0' }] });

    const ctx = makeCtx(core, store, resume);
    const { HomeScreen } = await import('../src/ui/screens/home');
    const screen = new HomeScreen(ctx);
    try {
      dom.ui.appendChild(screen.el);
      await flushUi(10);

      // Foca recommended#5
      (screen as unknown as { focusRail(ri: number, i: number, scroll: boolean): void }).focusRail(0, 5, true);
      const before = screen as unknown as { r: number; rails: { id: string; view: { focusIndex: number } }[] };
      expect(before.rails[before.r].id).toBe('recommended');
      expect(before.rails[before.r].view.focusIndex).toBe(5);

      // Mesma conta, apenas recommendation_revision muda
      recRev = '2';
      profileCalls = 0;
      screen.refresh();
      const mid = screen as unknown as { r: number; rails: { id: string; view: { focusIndex: number } }[] };
      expect(mid.rails[mid.r].id).toBe('recommended');
      expect(mid.rails[mid.r].view.focusIndex).toBe(5);

      await flushUi(10);
      const after = screen as unknown as { r: number; rails: { id: string; view: { focusIndex: number } }[] };
      expect(after.rails[after.r].id).toBe('recommended');
      expect(after.rails[after.r].view.focusIndex).toBe(5);
      expect(profileCalls).toBeLessThanOrEqual(8);
    } finally {
      screen.onHide();
    }
  });
});

describe('isolamento de caches por perfil em Busca, Filmes e Séries', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it('Busca invalida lastRenderKey quando o perfil muda mesmo com contagens e stateRevision iguais', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let activeProfile = 'adult';
    const raw = {
      profiles: () => JSON.stringify({ active: activeProfile, profiles: [] }),
      access_revision: () => (activeProfile === 'adult' ? 1 : 2),
      anonymous: () => false,
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'search', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [], settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 5, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.search = () =>
      activeProfile === 'adult'
        ? [{ id: 'a1', kind: 'vod', name: 'Filme Adulto Busca' }]
        : [{ id: 'k1', kind: 'vod', name: 'Filme Infantil Busca' }];

    const ctx = makeCtx(core, store, resume, { stateRevision: () => 1 });
    const { SearchScreen } = await import('../src/ui/screens/search');
    const screen = new SearchScreen(ctx);
    try {
      dom.ui.appendChild(screen.el);
      (screen as unknown as { field: { setValue(v: string): void } }).field.setValue('filme');
      expect(collectText(dom.ui)).toContain('Filme Adulto Busca');

      activeProfile = 'kids';
      resume.setProfile('kids');
      screen.refresh();

      expect(collectText(dom.ui)).not.toContain('Filme Adulto Busca');
      expect(collectText(dom.ui)).toContain('Filme Infantil Busca');
    } finally {
      screen.onHide();
    }
  });

  it.each(['vod', 'series'] as const)('Catálogo (%s) limpa grade e caches de imediato na troca de perfil mesmo com contagens iguais', async (kind) => {
    vi.useFakeTimers();
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
    vi.stubGlobal('window', {
      innerWidth: 1920,
      innerHeight: 1080,
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener() {},
      removeEventListener() {},
    });

    let activeProfile = 'adult';
    const raw = {
      profiles: () => JSON.stringify({ active: activeProfile, profiles: [] }),
      access_revision: () => (activeProfile === 'adult' ? 1 : 2),
      anonymous: () => false,
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: kind === 'vod' ? 'movies' : 'series',
        return_screen: 'home',
        onboarding: { step: '', title: '', body: '', last: false },
        sources: [],
        settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 2, series: 2, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.categories = () =>
      activeProfile === 'adult'
        ? [{ id: 'cat-adult', name: 'Adultos', count: 1, locked: false }]
        : [{ id: 'cat-kids', name: 'Infantil', count: 1, locked: false }];
    core.page = (_k, cat) => {
      if (activeProfile === 'adult') {
        return { total: 1, items: [{ id: 'ad1', kind, name: 'Título Adulto Catálogo', cat: 'cat-adult' }] };
      }
      if (cat && cat !== 'cat-kids') return { total: 0, items: [] };
      return { total: 1, items: [{ id: 'kd1', kind, name: 'Título Infantil Catálogo', cat: 'cat-kids' }] };
    };
    core.search = () =>
      activeProfile === 'adult'
        ? [{ id: 'ad1', kind, name: 'Título Adulto Catálogo', cat: 'cat-adult' }]
        : [{ id: 'kd1', kind, name: 'Título Infantil Catálogo', cat: 'cat-kids' }];

    const ctx = makeCtx(core, store, resume, { stateRevision: () => 1 });
    const { CatalogScreen } = await import('../src/ui/screens/catalog');
    const screen = new CatalogScreen(ctx, kind);
    try {
      dom.ui.appendChild(screen.el);
      await vi.advanceTimersByTimeAsync(20);
      expect(collectText(dom.ui)).toContain('Título Adulto Catálogo');

      // Troca para perfil infantil com stateRevision e counts inalterados
      activeProfile = 'kids';
      resume.setProfile('kids');
      dom.startObserving();
      screen.refresh();
      // Mesmo ANTES do setTimeout(0) de selectCategory, nenhum título adulto pode restar no DOM
      expect(collectText(dom.ui)).not.toContain('Título Adulto Catálogo');

      await vi.advanceTimersByTimeAsync(20);
      dom.stopObserving();

      expect(dom.snapshots().find((t) => t.includes('Título Adulto Catálogo'))).toBeUndefined();
      expect(collectText(dom.ui)).toContain('Título Infantil Catálogo');
    } finally {
      screen.onHide();
    }
  });

  it('Catálogo mantém foco no item 23 após refresh no mesmo perfil (ex.: favorito)', async () => {
    vi.useFakeTimers();
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
    vi.stubGlobal('window', {
      innerWidth: 1920,
      innerHeight: 1080,
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener() {},
      removeEventListener() {},
    });

    const items = Array.from({ length: 30 }, (_, i) => ({ id: `m${i}`, kind: 'vod' as const, name: `Filme ${i}`, cat: 'c1' }));
    let rev = 1;
    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [] }),
      access_revision: () => 1,
      anonymous: () => false,
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'movies', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [], settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: items.length, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.categories = () => [{ id: 'c1', name: 'Filmes', count: items.length, locked: false }];
    core.page = (_k, _c, o, l) => ({ total: items.length, items: items.slice(o, o + l) });

    const ctx = makeCtx(core, store, resume, { stateRevision: () => rev });
    const { CatalogScreen } = await import('../src/ui/screens/catalog');
    const screen = new CatalogScreen(ctx, 'vod');
    try {
      dom.ui.appendChild(screen.el);
      await vi.advanceTimersByTimeAsync(20);
      const grid = (screen as unknown as { grid: { setFocus(i: number): void; focusIndex: number } }).grid;
      grid.setFocus(23);
      expect(grid.focusIndex).toBe(23);

      rev++;
      screen.refresh();
      await vi.advanceTimersByTimeAsync(20);
      expect(grid.focusIndex).toBe(23);
    } finally {
      screen.onHide();
    }
  });

  it('App.mount remove tela anterior imediatamente sem slide de 220 ms quando o perfil muda', async () => {
    vi.useFakeTimers();
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('location', { origin: 'http://localhost', protocol: 'http:', hostname: 'localhost' });
    vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0' });
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
    vi.stubGlobal('window', {
      innerWidth: 1920,
      innerHeight: 1080,
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener() {},
      removeEventListener() {},
    });

    let activeProfile = 'adult';
    const raw = {
      profiles: () => JSON.stringify({ active: activeProfile, profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: false }, { id: 'kids', name: 'Criança', child: true, has_pin: false }] }),
      access_revision: () => (activeProfile === 'adult' ? 1 : 2),
      anonymous: () => false,
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    const snap = {
      screen: 'movies',
      return_screen: 'home',
      onboarding: { step: '', title: '', body: '', last: false },
      sources: [],
      settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
      notice: null,
      entry: null,
      session: null,
      sessions: 0,
      last_channel: null,
      now_ms: 0,
      counts: { live: 1, vod: 1, series: 0, epg_channels: 0, epg_matched: 0 },
      has_pin: false,
      unlocked: false,
    } as ReturnType<Core['snapshot']>;
    core.snapshot = () => snap;
    core.categories = () => [{ id: 'c1', name: 'Cat', count: 1, locked: false }];
    core.page = (kind) => ({
      total: 1,
      items: [{ id: `${activeProfile}-${kind}`, kind, name: activeProfile === 'adult' ? 'Filme Adulto Slide' : 'Desenho Infantil Slide', cat: 'c1' }],
    });

    const { App } = await import('../src/ui/app');
    const app = Object.assign(Object.create(App.prototype), {
      ...makeCtx(core, store, resume),
      ui: dom.ui,
      screen: null,
      screenKey: '',
      suspended: null,
      overlay: null,
      playback: { stopPreview: () => {} },
    });

    try {
      app.mount('movies', snap);
      await vi.advanceTimersByTimeAsync(20);
      expect(collectText(dom.ui)).toContain('Filme Adulto Slide');

      // Troca para perfil infantil: tela anterior deve sair de imediato (sem ficar 220 ms no DOM)
      activeProfile = 'kids';
      resume.setProfile('kids');
      dom.startObserving();
      app.mount('movies', snap);
      await vi.advanceTimersByTimeAsync(20);
      dom.stopObserving();

      expect(dom.ui.children).toHaveLength(1);
      expect(dom.ui.children[0].classList.contains('navigation-exit')).toBe(false);
      expect(collectText(dom.ui)).not.toContain('Filme Adulto Slide');
      expect(collectText(dom.ui)).toContain('Desenho Infantil Slide');
      // Nenhuma mutação após a inserção da nova tela pode manter as duas telas juntas
      const afterChildInsert = dom.snapshots().filter((t) => t.includes('Desenho Infantil Slide'));
      expect(afterChildInsert.some((t) => t.includes('Filme Adulto Slide'))).toBe(false);

      // Navegação no mesmo perfil continua fazendo slide normal
      app.mount('series', snap);
      expect(dom.ui.children.some((c) => c.classList.contains('navigation-exit'))).toBe(true);
      await vi.advanceTimersByTimeAsync(250);
      expect(dom.ui.children).toHaveLength(1);
    } finally {
      app.screen?.onHide?.();
    }
  });

  it('App.mount preserva tela, foco 23 e filtros ao voltar do player após PIN certo, PIN errado e modo anônimo no mesmo perfil', async () => {
    vi.useFakeTimers();
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('location', { origin: 'http://localhost', protocol: 'http:', hostname: 'localhost' });
    vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0' });
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
    vi.stubGlobal('window', {
      innerWidth: 1920,
      innerHeight: 1080,
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener() {},
      removeEventListener() {},
    });

    let accessRev = 1;
    let anon = false;
    const items = Array.from({ length: 30 }, (_, i) => ({ id: `m${i}`, kind: 'vod' as const, name: `Item ${i}`, cat: 'c2' }));
    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: false }] }),
      access_revision: () => accessRev,
      anonymous: () => anon,
      unlock: (pin: string) => {
        accessRev++;
        return pin === '1234';
      },
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    const snap = {
      screen: 'movies',
      return_screen: 'home',
      onboarding: { step: '', title: '', body: '', last: false },
      sources: [],
      settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
      notice: null,
      entry: null,
      session: null,
      sessions: 0,
      last_channel: null,
      now_ms: 0,
      counts: { live: 0, vod: items.length, series: 0, epg_channels: 0, epg_matched: 0 },
      has_pin: true,
      unlocked: false,
    } as ReturnType<Core['snapshot']>;
    core.snapshot = () => snap;
    core.categories = () => [
      { id: 'c1', name: 'Cat 1', count: 0, locked: false },
      { id: 'c2', name: 'Cat 2', count: items.length, locked: false },
    ];
    core.page = (_k, cat, o, l) => {
      const list = !cat || cat === 'c2' ? items : [];
      return { total: list.length, items: list.slice(o, o + l) };
    };
    core.pageSorted = (_k, cat, o, l) => {
      const list = !cat || cat === 'c2' ? items : [];
      return { total: list.length, items: list.slice(o, o + l) };
    };
    core.search = () => items;

    const { App } = await import('../src/ui/app');
    const dummyPlayer = {
      el: dom.doc.createElement('div'),
      onShow: () => {},
      onHide: () => {},
      onKey: () => false,
    };
    const fakeOverlay = { el: dom.doc.createElement('div'), onKey: () => false, onHide: () => {} };
    const app = Object.assign(Object.create(App.prototype), {
      ...makeCtx(core, store, resume),
      ui: dom.ui,
      screen: null,
      screenKey: '',
      suspended: null,
      overlay: null,
      playerScreen: dummyPlayer,
      playback: { stopPreview: () => {} },
    });

    try {
      app.mount('movies', snap);
      await vi.advanceTimersByTimeAsync(20);
      const catScreen = app.screen as unknown as {
        selectCategory(id: string): void;
        field: { setValue(v: string, silent?: boolean): void; value(): string };
        flipScope(): void;
        flipSort(): void;
        flipFilter(): void;
        grid: { setFocus(i: number): void; focusIndex: number };
        catId: string;
        allCats: boolean;
        sort: string;
        filter: string;
      };
      catScreen.selectCategory('c2');
      catScreen.field.setValue('Item', true);
      catScreen.flipScope();
      catScreen.flipSort();
      catScreen.flipFilter();
      catScreen.grid.setFocus(23);
      expect(catScreen.grid.focusIndex).toBe(23);

      // Acerta o PIN ANTES de entrar no player e volta do player
      app.overlay = fakeOverlay;
      app.screenKey = 'movies';
      expect(raw.unlock('1234')).toBe(true);
      app.mount('player', snap);
      app.mount('movies', snap);
      expect(app.screen === catScreen).toBe(true);
      expect(catScreen.grid.focusIndex).toBe(23);
      expect(catScreen.catId).toBe('c2');
      expect(catScreen.field.value()).toBe('Item');
      expect(catScreen.allCats).toBe(true);
      expect(catScreen.sort).toBe('rating');
      expect(catScreen.filter).toBe('unwatched');

      // Entra no player, acerta o PIN durante a reprodução e volta do player
      app.screenKey = 'movies';
      app.mount('player', snap);
      expect(raw.unlock('1234')).toBe(true);
      app.mount('movies', snap);
      expect(app.screen === catScreen).toBe(true);
      expect(catScreen.grid.focusIndex).toBe(23);
      expect(catScreen.catId).toBe('c2');
      expect(catScreen.field.value()).toBe('Item');
      expect(catScreen.allCats).toBe(true);
      expect(catScreen.sort).toBe('rating');
      expect(catScreen.filter).toBe('unwatched');

      // Volta ao player, erra o PIN (elevando access_revision como o núcleo real) e volta do player
      const revBeforeWrong = accessRev;
      app.screenKey = 'movies';
      app.mount('player', snap);
      expect(raw.unlock('0000')).toBe(false);
      expect(accessRev).toBeGreaterThan(revBeforeWrong);
      app.mount('movies', snap);
      expect(app.screen === catScreen).toBe(true);
      expect(catScreen.grid.focusIndex).toBe(23);

      // Volta ao player, alterna modo anônimo e volta do player
      app.screenKey = 'movies';
      app.mount('player', snap);
      anon = true;
      accessRev++;
      app.mount('movies', snap);
      expect(app.screen === catScreen).toBe(true);
      expect(catScreen.grid.focusIndex).toBe(23);
      expect(catScreen.catId).toBe('c2');
      expect(catScreen.field.value()).toBe('Item');
      expect(catScreen.allCats).toBe(true);
      expect(catScreen.sort).toBe('rating');
      expect(catScreen.filter).toBe('unwatched');
    } finally {
      app.screen?.onHide?.();
    }
  });

  it('LiveScreen limpa o texto de busca em memória (lastPlayedFocus) ao trocar de perfil', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let activeProfile = 'adult';
    const raw = {
      profiles: () => JSON.stringify({ active: activeProfile, profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: false }, { id: 'kids', name: 'Criança', child: true, has_pin: false }] }),
      access_revision: () => (activeProfile === 'adult' ? 1 : 2),
      anonymous: () => false,
      set_live_context: () => {},
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'live', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [], settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 1, vod: 0, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.categories = () => [{ id: 'c1', name: 'Canais', count: 1, locked: false }];
    core.page = () => ({ total: 1, items: [{ id: 'ch-shared', kind: 'live', name: 'Canal Teste', n: 1, cat: 'c1' }] });
    core.search = () => [{ id: 'ch-shared', kind: 'live', name: 'Canal Teste', n: 1, cat: 'c1' }];
    core.nowNext = () => ({});

    const ctx = makeCtx(core, store, resume, {
      playback: { currentId: 'ch-shared', state: 'idle', stopPreview: () => {}, onChange: () => () => {} } as unknown as Ctx['playback'],
    });
    const { LiveScreen } = await import('../src/ui/screens/live');

    const adultLive = new LiveScreen(ctx);
    try {
      (adultLive as unknown as { field: { setValue(v: string, silent?: boolean): void } }).field.setValue('adulto', true);
      (adultLive as unknown as { playFocused(): void }).playFocused();
    } finally {
      adultLive.onHide();
    }

    activeProfile = 'kids';
    resume.setProfile('kids');
    const childLive = new LiveScreen(ctx);
    try {
      expect((childLive as unknown as { field: { value(): string } }).field.value()).toBe('');
    } finally {
      childLive.onHide();
    }
  });

  it('LiveScreen preserva busca e escopo ao desbloquear, bloqueia sem reabrir PIN no refresh e mantém lastPlayedFocus no mesmo perfil', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let accessRev = 1;
    let anon = false;
    let catLocked = true;
    let epgMatched = 1;
    let pinPrompts = 0;
    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: true }] }),
      access_revision: () => accessRev,
      anonymous: () => anon,
      unlock: (pin: string) => {
        if (pin === '1234') {
          catLocked = false;
          accessRev++;
          return true;
        }
        return false;
      },
      set_live_context: () => {},
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'live', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [], settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 2, vod: 0, series: 0, epg_channels: 2, epg_matched: epgMatched },
        has_pin: true, unlocked: !catLocked,
      });
    core.categories = () => [
      { id: 'c1', name: 'Abertos', count: 1, locked: false },
      { id: 'locked', name: 'Restritos', count: 1, locked: catLocked },
    ];
    core.page = (_k, cat, o, l) => {
      if (cat === 'locked' && catLocked) return { total: 0, items: [], locked: true };
      const all = cat === 'locked'
        ? [{ id: 'ch-locked', kind: 'live' as const, name: 'Canal Restrito', n: 2, cat: 'locked' }]
        : cat === 'c1'
          ? [{ id: 'ch-open', kind: 'live' as const, name: 'Canal Aberto', n: 1, cat: 'c1' }]
          : [
              { id: 'ch-open', kind: 'live' as const, name: 'Canal Aberto', n: 1, cat: 'c1' },
              ...(catLocked ? [] : [{ id: 'ch-locked', kind: 'live' as const, name: 'Canal Restrito', n: 2, cat: 'locked' }]),
            ];
      return { total: all.length, items: all.slice(o, o + l) };
    };
    core.search = (q) => {
      const pool = [
        { id: 'ch-open', kind: 'live' as const, name: 'Canal Aberto', n: 1, cat: 'c1' },
        ...(catLocked ? [] : [{ id: 'ch-locked', kind: 'live' as const, name: 'Canal Restrito', n: 2, cat: 'locked' }]),
      ];
      return pool.filter((it) => it.name.toLowerCase().includes(q.toLowerCase()));
    };
    core.nowNext = () => ({});

    const pinState: { submit?: (pin: string) => string | void } = {};
    const ctx = makeCtx(core, store, resume, {
      playback: { currentId: 'ch-open', state: 'idle', stopPreview: () => {}, onChange: () => () => {} } as unknown as Ctx['playback'],
      modal: {
        choose: () => {},
        confirm: () => {},
        pin: (_title: string, onSubmit: (pin: string) => string | void) => {
          pinPrompts++;
          pinState.submit = onSubmit;
        },
        form: () => {},
      } as unknown as Ctx['modal'],
    });
    const { LiveScreen } = await import('../src/ui/screens/live');
    const live = new LiveScreen(ctx);
    const view = live as unknown as {
      selectCategory(id: string): void;
      field: { setValue(v: string, silent?: boolean): void; value(): string };
      flipScope(): void;
      playFocused(): void;
      allCats: boolean;
      chView: { itemCount: number; focusIndex: number };
    };

    try {
      view.selectCategory('c1');
      view.field.setValue('Canal', true);
      view.flipScope();
      expect(view.allCats).toBe(true);
      view.playFocused();

      // Abre categoria protegida, erra o PIN e dispara múltiplos refresh(): PIN não pode reabrir
      view.selectCategory('locked');
      expect(pinPrompts).toBe(1);
      expect(pinState.submit?.('0000')).toBeTruthy();
      epgMatched++;
      live.refresh();
      accessRev++;
      live.refresh();
      expect(pinPrompts).toBe(1);

      // Acerta o PIN e refresca: busca e escopo permanecem preservados no mesmo perfil
      expect(pinState.submit?.('1234')).toBeUndefined();
      live.refresh();
      expect(view.field.value()).toBe('Canal');
      expect(view.allCats).toBe(true);
      expect(collectText(live.el)).toContain('Canal Restrito');

      // Recriar LiveScreen após modo anônimo no mesmo perfil ainda preserva lastPlayedFocus
      anon = true;
      accessRev++;
      const sameProfileLive = new LiveScreen(ctx);
      try {
        const sameView = sameProfileLive as unknown as typeof view;
        expect(sameView.field.value()).toBe('Canal');
        expect(sameView.allCats).toBe(true);
      } finally {
        sameProfileLive.onHide();
      }

      // Novo bloqueio no mesmo perfil remove canais restritos da grade/DOM via refresh sem abrir PIN
      catLocked = true;
      accessRev++;
      live.refresh();
      expect(pinPrompts).toBe(1);
      expect(view.chView.itemCount).toBe(0);
      expect(collectText(live.el)).not.toContain('Canal Restrito');
    } finally {
      live.onHide();
    }
  });

  it('CatalogScreen mantém foco 23 no modo anônimo e oculta categoria bloqueada no refresh sem reabrir PIN', async () => {
    vi.useFakeTimers();
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('location', { origin: 'http://localhost', protocol: 'http:', hostname: 'localhost' });
    vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0' });
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
    vi.stubGlobal('window', {
      innerWidth: 1920,
      innerHeight: 1080,
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener() {},
      removeEventListener() {},
    });

    let accessRev = 1;
    let anon = false;
    let catLocked = true;
    let pinPrompts = 0;
    const pinState: { submit?: (pin: string) => string | void } = {};
    const openItems = Array.from({ length: 30 }, (_, i) => ({ id: `m${i}`, kind: 'vod' as const, name: `Filme ${i}`, cat: 'c2' }));
    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: true }] }),
      access_revision: () => accessRev,
      anonymous: () => anon,
      unlock: (pin: string) => {
        if (pin === '1234') {
          catLocked = false;
          accessRev++;
          return true;
        }
        return false;
      },
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'movies', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [], settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: openItems.length + 1, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: true, unlocked: !catLocked,
      });
    core.categories = () => [
      { id: 'c2', name: 'Cat Aberta', count: openItems.length, locked: false },
      { id: 'locked', name: 'Cat Restrita', count: 1, locked: catLocked },
    ];
    core.page = (_k, cat, o, l) => {
      if (cat === 'locked' && catLocked) return { total: 0, items: [], locked: true };
      const list = cat === 'locked'
        ? [{ id: 'sec1', kind: 'vod' as const, name: 'Filme Restrito Catalogo', cat: 'locked' }]
        : openItems;
      return { total: list.length, items: list.slice(o, o + l) };
    };
    core.search = () => openItems;

    const ctx = makeCtx(core, store, resume, {
      modal: {
        choose: () => {},
        confirm: () => {},
        pin: (_title: string, onSubmit: (pin: string) => string | void) => {
          pinPrompts++;
          pinState.submit = onSubmit;
        },
        form: () => {},
      } as unknown as Ctx['modal'],
    });
    const { CatalogScreen } = await import('../src/ui/screens/catalog');
    const catalog = new CatalogScreen(ctx, 'vod');
    const view = catalog as unknown as {
      selectCategory(id: string): void;
      grid: { setFocus(i: number): void; focusIndex: number; itemCount: number };
    };

    try {
      await vi.advanceTimersByTimeAsync(20);
      view.selectCategory('c2');
      view.grid.setFocus(23);
      expect(view.grid.focusIndex).toBe(23);

      // Alternar modo anônimo no mesmo perfil reconstrói conteúdo sem perder foco 23
      anon = true;
      accessRev++;
      catalog.refresh();
      await vi.advanceTimersByTimeAsync(20);
      expect(view.grid.focusIndex).toBe(23);

      // Seleciona categoria bloqueada, erra PIN e recebe refresh(): PIN não reabre
      view.selectCategory('locked');
      expect(pinPrompts).toBe(1);
      expect(pinState.submit?.('0000')).toBeTruthy();
      accessRev++;
      catalog.refresh();
      await vi.advanceTimersByTimeAsync(20);
      expect(pinPrompts).toBe(1);

      // Acerta PIN e desbloqueia, depois re-bloqueia: refresh() limpa itens sem pedir PIN
      expect(pinState.submit?.('1234')).toBeUndefined();
      await vi.advanceTimersByTimeAsync(20);
      expect(collectText(catalog.el)).toContain('Filme Restrito Catalogo');

      catLocked = true;
      accessRev++;
      catalog.refresh();
      await vi.advanceTimersByTimeAsync(20);
      expect(pinPrompts).toBe(1);
      expect(view.grid.itemCount).toBe(0);
      expect(collectText(catalog.el)).not.toContain('Filme Restrito Catalogo');
    } finally {
      catalog.onHide();
    }
  });

  it('HomeScreen preserva recommended#5 quando modo anônimo ou access_revision muda no mesmo perfil', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let anon = false;
    let accessRev = 1;
    const recs = Array.from({ length: 8 }, (_, i) => ({ id: `r${i}`, kind: 'vod' as const, name: `Rec ${i}` }));
    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: true }] }),
      t: (k: string) => k,
      anonymous: () => anon,
      access_revision: () => accessRev,
      can_access_resume: () => true,
      toggle_favorite: () => false,
      recommendations_begin: () => true,
      recommendations_total: () => 1,
      recommendations_step: () => 1,
      recommendations_finish: () => JSON.stringify(recs),
      item: (id: string) => {
        const found = recs.find((it) => it.id === id);
        return found ? JSON.stringify(found) : '';
      },
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'home', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false,
          epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true,
          logos: true, preview: false, animations: true, allowed_cleartext_hosts: [],
        },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 8, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: true, unlocked: !anon,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 1, items: [{ id: 'm0', kind: 'vod', name: 'Filme 0' }] });

    const ctx = makeCtx(core, store, resume);
    const { HomeScreen } = await import('../src/ui/screens/home');
    const screen = new HomeScreen(ctx);
    try {
      dom.ui.appendChild(screen.el);
      await flushUi(10);

      (screen as unknown as { focusRail(ri: number, i: number, scroll: boolean): void }).focusRail(0, 5, true);
      const before = screen as unknown as { r: number; rails: { id: string; view: { focusIndex: number } }[] };
      expect(before.rails[before.r].id).toBe('recommended');
      expect(before.rails[before.r].view.focusIndex).toBe(5);

      // Modo anônimo e access_revision no mesmo perfil não podem zerar o trilho nem perder recommended#5
      anon = true;
      accessRev++;
      screen.refresh();
      const mid = screen as unknown as { r: number; rails: { id: string; view: { focusIndex: number } }[] };
      expect(mid.rails[mid.r].id).toBe('recommended');
      expect(mid.rails[mid.r].view.focusIndex).toBe(5);

      await flushUi(10);
      const after = screen as unknown as { r: number; rails: { id: string; view: { focusIndex: number } }[] };
      expect(after.rails[after.r].id).toBe('recommended');
      expect(after.rails[after.r].view.focusIndex).toBe(5);
    } finally {
      screen.onHide();
    }
  });

  it('SearchScreen preserva o foco quando modo anônimo muda no mesmo perfil e reavalia resultados bloqueados', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let anon = false;
    let accessRev = 1;
    let activeProfile = 'adult';
    const items = Array.from({ length: 8 }, (_, i) => ({ id: `s${i}`, kind: 'vod' as const, name: `Busca Item ${i}` }));
    const raw = {
      profiles: () => JSON.stringify({ active: activeProfile, profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: true }, { id: 'kids', name: 'Criança', child: true, has_pin: false }] }),
      access_revision: () => accessRev,
      anonymous: () => anon,
    } as unknown as EngineApi;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'search', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [], settings: { language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false, epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true, logos: true, preview: false, animations: true, allowed_cleartext_hosts: [] },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 8, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: true, unlocked: !anon,
      });
    core.search = () => (anon ? items.slice(0, 7) : items);

    const ctx = makeCtx(core, store, resume);
    const { SearchScreen } = await import('../src/ui/screens/search');
    const screen = new SearchScreen(ctx);
    const view = screen as unknown as {
      field: { setValue(v: string): void };
      view: { setFocus(i: number): void; focusIndex: number; itemCount: number };
    };
    try {
      view.field.setValue('Busca Item');
      view.view.setFocus(5);
      expect(view.view.focusIndex).toBe(5);

      anon = true;
      accessRev++;
      screen.refresh();
      expect(view.view.itemCount).toBe(7);
      expect(view.view.focusIndex).toBe(5);

      // Troca real de perfil zera o foco da busca
      activeProfile = 'kids';
      resume.setProfile('kids');
      screen.refresh();
      expect(view.view.focusIndex).toBe(0);
    } finally {
      screen.onHide();
    }
  });

  it('HomeScreen remove títulos de categoria bloqueada em recomendados e novidades no mesmo redesenho e mantém foco no mesmo item', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });
    let providerCalls = 0;
    vi.stubGlobal('fetch', () => {
      providerCalls++;
      return Promise.reject(new Error('network forbidden'));
    });

    let accessRev = 1;
    let catLocked = false;
    const allRecs = [
      { id: 'r0', kind: 'vod' as const, name: 'Rec Bloqueado 0', cat: 'adult' },
      ...Array.from({ length: 6 }, (_, i) => ({ id: `r${i + 1}`, kind: 'vod' as const, name: `Rec Aberto ${i + 1}`, cat: 'open' })),
    ];
    const allNews = [
      { id: 'n0', kind: 'vod' as const, name: 'Nova Bloqueada', cat: 'adult' },
      { id: 'n1', kind: 'vod' as const, name: 'Nova Aberta', cat: 'open' },
    ];
    const isVisible = (it: { cat: string }) => !catLocked || it.cat !== 'adult';

    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: true }] }),
      t: (k: string) => k,
      anonymous: () => false,
      access_revision: () => accessRev,
      can_access_resume: () => true,
      toggle_favorite: () => false,
      recommendations_begin: () => true,
      recommendations_total: () => 1,
      recommendations_step: () => 1,
      recommendations_finish: () => JSON.stringify(allRecs.filter(isVisible)),
      item: (id: string) => {
        const found = [...allRecs, ...allNews].find((it) => it.id === id);
        return found && isVisible(found) ? JSON.stringify(found) : '';
      },
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => {
      providerCalls++;
      return '';
    });
    core.snapshot = () =>
      ({
        screen: 'home', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false,
          epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true,
          logos: true, preview: false, animations: true, allowed_cleartext_hosts: [],
        },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: allRecs.length, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: true, unlocked: !catLocked,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 1, items: [{ id: 'm0', kind: 'vod', name: 'Filme Aberto' }] });

    const ctx = makeCtx(core, store, resume, {
      loader: {
        recentNews: async () => allNews.filter(isVisible),
      } as unknown as Ctx['loader'],
    });
    const { HomeScreen } = await import('../src/ui/screens/home');
    const screen = new HomeScreen(ctx);
    const view = screen as unknown as {
      r: number;
      rails: { id: string; items: { card: { id: string } }[]; view: { focusIndex: number } }[];
      focusRail(ri: number, i: number, scroll: boolean): void;
    };

    try {
      dom.ui.appendChild(screen.el);
      await flushUi(12);

      // Foca r3 (índice 3 em recommended, após o cartão r0 que será bloqueado)
      const recIdx = view.rails.findIndex((r) => r.id === 'recommended');
      expect(recIdx).toBeGreaterThanOrEqual(0);
      view.focusRail(recIdx, 3, true);
      expect(view.rails[view.r].items[view.rails[view.r].view.focusIndex].card.id).toBe('r3');
      expect(collectText(screen.el)).toContain('Rec Bloqueado 0');
      expect(collectText(screen.el)).toContain('Nova Bloqueada');

      // Bloqueia categoria com a Home montada: títulos somem no mesmo redesenho e foco segue em r3
      catLocked = true;
      accessRev++;
      dom.startObserving();
      screen.refresh();
      dom.stopObserving();

      expect(collectText(screen.el)).not.toContain('Rec Bloqueado 0');
      expect(collectText(screen.el)).not.toContain('Nova Bloqueada');
      expect(dom.addedTexts().some((t) => t.includes('Rec Bloqueado 0') || t.includes('Nova Bloqueada'))).toBe(false);
      expect(collectText(screen.el)).toContain('Rec Aberto 3');
      expect(collectText(screen.el)).toContain('Nova Aberta');
      expect(view.rails[view.r].id).toBe('recommended');
      expect(view.rails[view.r].view.focusIndex).toBe(2);
      expect(view.rails[view.r].items[view.rails[view.r].view.focusIndex].card.id).toBe('r3');
      expect(providerCalls).toBe(0);

      // Desbloquear no mesmo perfil não esvazia a faixa enquanto recalcula
      catLocked = false;
      accessRev++;
      screen.refresh();
      const recDuringUnlock = view.rails.find((r) => r.id === 'recommended');
      expect(recDuringUnlock?.items.length).toBeGreaterThan(0);
      expect(view.rails[view.r].items[view.rails[view.r].view.focusIndex].card.id).toBe('r3');
      await flushUi(12);
      expect(providerCalls).toBe(0);
    } finally {
      screen.onHide();
    }
  });

  it('HomeScreen move o foco para o cartão mais próximo quando o item focado sai e faz fallback se a linha esvaziar', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let accessRev = 1;
    let lockAdult = false;
    let lockOpen = false;
    const allRecs = [
      { id: 'r0', kind: 'vod' as const, name: 'Bloq 0', cat: 'adult' },
      { id: 'r1', kind: 'vod' as const, name: 'Bloq 1', cat: 'adult' },
      { id: 'r2', kind: 'vod' as const, name: 'Aberto 2', cat: 'open' },
      { id: 'r3', kind: 'vod' as const, name: 'Aberto 3', cat: 'open' },
    ];
    const isVisible = (it: { cat: string }) => (it.cat === 'adult' ? !lockAdult : !lockOpen);

    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: true }] }),
      t: (k: string) => k,
      anonymous: () => false,
      access_revision: () => accessRev,
      can_access_resume: () => true,
      toggle_favorite: () => false,
      recommendations_begin: () => true,
      recommendations_total: () => 1,
      recommendations_step: () => 1,
      recommendations_finish: () => JSON.stringify(allRecs.filter(isVisible)),
      item: (id: string) => {
        const found = allRecs.find((it) => it.id === id);
        return found && isVisible(found) ? JSON.stringify(found) : '';
      },
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 1_700_000_000);
    resume.setProfile('adult');
    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'home', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false,
          epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true,
          logos: true, preview: false, animations: true, allowed_cleartext_hosts: [],
        },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: allRecs.length, series: 0, epg_channels: 0, epg_matched: 0 },
        has_pin: true, unlocked: !lockAdult,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 1, items: [{ id: 'm0', kind: 'vod', name: 'Filme Fallback' }] });

    const ctx = makeCtx(core, store, resume);
    const { HomeScreen } = await import('../src/ui/screens/home');
    const screen = new HomeScreen(ctx);
    const view = screen as unknown as {
      r: number;
      rails: { id: string; items: { card: { id: string } }[]; view: { focusIndex: number } }[];
      focusRail(ri: number, i: number, scroll: boolean): void;
    };

    try {
      dom.ui.appendChild(screen.el);
      await flushUi(10);

      // Foca r1 (Bloq 1, índice 1) e bloqueia a categoria adulta: r0 e r1 saem, vizinho mais próximo é r2
      view.focusRail(0, 1, true);
      expect(view.rails[view.r].items[view.rails[view.r].view.focusIndex].card.id).toBe('r1');

      lockAdult = true;
      accessRev++;
      screen.refresh();
      expect(view.rails[view.r].id).toBe('recommended');
      expect(view.rails[view.r].view.focusIndex).toBe(0);
      expect(view.rails[view.r].items[0].card.id).toBe('r2');

      // Bloqueia o restante da linha: row esvazia e cai para a faixa de filmes
      lockOpen = true;
      accessRev++;
      screen.refresh();
      expect(view.rails[view.r].id).toBe('movies');
      expect(view.rails[view.r].view.focusIndex).toBe(0);
    } finally {
      screen.onHide();
    }
  });

  it('HomeScreen preserva o foco em S1E5 quando S1E5 e S1E3 da mesma série estão em Continuar assistindo', async () => {
    const dom = createDomHarness();
    vi.stubGlobal('document', dom.doc);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });

    let now = 1_700_000_000;
    let accessRev = 1;
    const played: Array<{ id: string; mode?: string }> = [];
    const seriesItem = { id: 'ser1', kind: 'series' as const, name: 'Série Compartilhada' };
    const raw = {
      profiles: () => JSON.stringify({ active: 'adult', profiles: [{ id: 'adult', name: 'Adulto', child: false, has_pin: false }] }),
      t: (k: string) => k,
      anonymous: () => false,
      access_revision: () => accessRev,
      can_access_resume: () => true,
      toggle_favorite: () => false,
      item: (id: string) => (id === 'ser1' ? JSON.stringify(seriesItem) : ''),
    } as unknown as EngineApi;

    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => now++);
    resume.setProfile('adult');
    // S1E3 salvo antes, S1E5 salvo depois -> Continuar assistindo lista [S1E5, S1E3], ambos com card.id === 'ser1'
    resume.save({ id: 'ep:ser1:3', kind: 'episode', name: 'Ep 3', seriesId: 'ser1', series: 'Série Compartilhada', season: 1, number: 3 }, 120, 1200);
    resume.save({ id: 'ep:ser1:5', kind: 'episode', name: 'Ep 5', seriesId: 'ser1', series: 'Série Compartilhada', season: 1, number: 5 }, 240, 1200);

    const core = new Core(raw, () => '');
    core.snapshot = () =>
      ({
        screen: 'home', return_screen: 'home', onboarding: { step: '', title: '', body: '', last: false },
        sources: [{ id: 's', name: 'TV', kind: 'xtream', url: 'http://tv.test' }],
        settings: {
          language: 'pt-BR', light_mode: false, show_logos: true, show_preview: false,
          epg_shift_hours: 0, buffer_ms: 2500, audio_passthrough: false, onboarding_completed: true,
          logos: true, preview: false, animations: true, allowed_cleartext_hosts: [],
        },
        notice: null, entry: null, session: null, sessions: 0, last_channel: null, now_ms: 0,
        counts: { live: 0, vod: 0, series: 1, epg_channels: 0, epg_matched: 0 },
        has_pin: false, unlocked: false,
      });
    core.favorites = () => [];
    core.page = () => ({ total: 0, items: [] });

    const ctx = makeCtx(core, store, resume, {
      playItem: (id, mode) => { played.push({ id, mode }); },
    });
    const { HomeScreen } = await import('../src/ui/screens/home');
    const screen = new HomeScreen(ctx);
    const view = screen as unknown as {
      r: number;
      rails: { id: string; items: { card: { id: string }; entry?: { id: string } }[]; view: { focusIndex: number } }[];
      focusRail(ri: number, i: number, scroll: boolean): void;
      onKey(k: string): boolean;
    };

    try {
      dom.ui.appendChild(screen.el);
      await flushUi(10);

      const contIdx = view.rails.findIndex((r) => r.id === 'continue');
      expect(contIdx).toBeGreaterThanOrEqual(0);
      expect(view.rails[contIdx].items.map((it) => it.entry?.id)).toEqual(['ep:ser1:5', 'ep:ser1:3']);
      view.focusRail(contIdx, 0, true);
      expect(view.rails[view.r].view.focusIndex).toBe(0);

      // Redesenha no mesmo perfil: o foco deve continuar em S1E5 (índice 0) e OK deve tocar S1E5
      accessRev++;
      screen.refresh();
      expect(view.rails[view.r].id).toBe('continue');
      expect(view.rails[view.r].view.focusIndex).toBe(0);
      expect(view.rails[view.r].items[view.rails[view.r].view.focusIndex].entry?.id).toBe('ep:ser1:5');

      expect(view.onKey('ok')).toBe(true);
      expect(played).toEqual([{ id: 'ep:ser1:5', mode: 'resume' }]);
    } finally {
      screen.onHide();
    }
  });
});
