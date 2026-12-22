// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';

function makeEl(tag = 'div'): any {
  const classes = new Set<string>();
  const children: any[] = [];
  const style: Record<string, string> = {};
  const attrs: Record<string, string> = {};
  let text = '';
  let html = '';
  const el: any = {
    tagName: tag.toUpperCase(),
    children,
    style,
    dataset: {},
    value: '',
    isConnected: true,
    clientHeight: 600,
    scrollTop: 0,
    parentNode: null as any,
    get textContent() { return text; },
    set textContent(v: string) { text = String(v); },
    get innerHTML() { return html; },
    set innerHTML(v: string) { html = String(v); children.length = 0; },
    get firstElementChild() { return children[0] ?? null; },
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
      if (child && child.__frag) {
        for (const c of child.children) {
          c.parentNode = el;
          children.push(c);
        }
        return child;
      }
      if (child) child.parentNode = el;
      children.push(child);
      return child;
    },
    removeChild(child: any) {
      const i = children.indexOf(child);
      if (i >= 0) children.splice(i, 1);
      if (child) child.parentNode = null;
      return child;
    },
    remove() {
      if (el.parentNode) el.parentNode.removeChild(el);
    },
    setAttribute(k: string, v: string) { attrs[k] = String(v); },
    getAttribute(k: string) { return attrs[k] ?? null; },
    addEventListener() {},
    removeEventListener() {},
    focus() {},
    blur() {},
    select() {},
    querySelectorAll() { return []; },
    querySelector() { return null; },
    getElementsByTagName() { return []; },
    getBoundingClientRect() { return { width: 1200, height: 600, top: 0, left: 0 }; },
  };
  return el;
}

describe('CatalogScreen redesenha ao ficar versions_ready sem recriar DOM montado', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it('quando versions_ready vira true, refresh atualiza a grade no mesmo elemento montado', async () => {
    vi.useFakeTimers();
    const doc = {
      body: makeEl('body'),
      createElement: (tag: string) => makeEl(tag),
      createTextNode: (t: string) => ({ textContent: String(t) }),
      createDocumentFragment: () => ({ __frag: true, children: [] as any[], appendChild(c: any) { this.children.push(c); return c; } }),
    };
    vi.stubGlobal('document', doc);
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
    vi.stubGlobal('window', {
      innerWidth: 1920,
      innerHeight: 1080,
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener() {},
      removeEventListener() {},
    });

    const { CatalogScreen } = await import('../src/ui/screens/catalog');
    let ready = false;
    let total = 2;
    const pageCalls: boolean[] = [];
    const ctx: any = {
      snap: () => ({
        screen: 'movies',
        versions_ready: ready,
        counts: { live: 0, vod: total, series: 0 },
        has_pin: false,
        unlocked: true,
        active_source: 'a',
        sources: [],
        settings: { language: 'pt', epg_hours: 12 },
        profile: { id: 'default', name: 'Padrão', child: false },
        audio_tracks: [],
        subtitle_tracks: [],
      }),
      stateRevision: () => 'rev1',
      isLight: () => false,
      route: () => 'movies',
      go: () => {},
      pressBack: () => {},
      core: {
        raw: { profiles: () => '{"active":"default","profiles":[{"id":"default","name":"Padrão","has_pin":false}]}' },
        categories: () => [{ id: 'F', name: 'Filmes', count: total, locked: false }],
        page: (_k: string, _c: string, _o: number, l: number) => {
          pageCalls.push(ready);
          const items = ready
            ? [{ id: 'a1', kind: 'vod', name: 'Arvore (2020) HD' }]
            : [
                { id: 'a1', kind: 'vod', name: 'Arvore (2020) HD' },
                { id: 'b1', kind: 'vod', name: 'Arvore (2020) DUB' },
              ];
          return { total: items.length, items: items.slice(0, l) };
        },
        pageSorted: () => ({ total: 0, items: [] }),
        favorites: () => [],
      },
      resume: {
        isWatched: () => false,
        objectEntry: () => undefined,
        watchedCount: () => 0,
      },
      history: {},
      modal: { pin: () => {}, choose: () => {}, confirm: () => {} },
      toast: () => {},
      navigate: () => {},
      dispatch: () => {},
    };

    const screen = new CatalogScreen(ctx, 'vod');
    const mountedEl = screen.el;
    const mountedGrid = (screen as any).grid.el;
    await vi.advanceTimersByTimeAsync(50);
    expect(pageCalls.filter((x) => !x).length).toBeGreaterThan(0);

    // Enquanto `versions_ready` não muda, refresh() é no-op
    const beforeNoop = pageCalls.length;
    screen.refresh();
    await vi.advanceTimersByTimeAsync(50);
    expect(pageCalls.length).toBe(beforeNoop);

    // Quando o índice fica pronto em segundo plano: redesenha mantendo os mesmos elementos DOM
    ready = true;
    total = 1;
    screen.refresh();
    await vi.advanceTimersByTimeAsync(50);
    expect(screen.el).toBe(mountedEl);
    expect((screen as any).grid.el).toBe(mountedGrid);
    expect(pageCalls.some((x) => x)).toBe(true);
    expect((screen as any).grid.itemCount).toBe(1);
    screen.onHide();
  });
});
