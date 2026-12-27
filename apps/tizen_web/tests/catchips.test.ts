// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CategoryChipStrip, estimateChipWidth, orderChipCategories, type ChipCategory } from '../src/ui/catchips';

class FakeEl {
  tagName: string;
  className = '';
  id = '';
  private _text = '';
  private _html = '';
  title = '';
  type = '';
  value = '';
  placeholder = '';
  autocomplete = '';
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  children: FakeEl[] = [];
  parent: FakeEl | null = null;
  clientWidth = 412;
  clientHeight = 400;
  scrollLeft = 0;
  listeners = new Map<string, ((e?: unknown) => void)[]>();
  classList = {
    contains: (c: string) => this.className.split(/\s+/).includes(c),
    add: (...cs: string[]) => {
      const set = new Set(this.className.split(/\s+/).filter(Boolean));
      for (const c of cs) set.add(c);
      this.className = Array.from(set).join(' ');
    },
    remove: (...cs: string[]) => {
      const set = new Set(this.className.split(/\s+/).filter(Boolean));
      for (const c of cs) set.delete(c);
      this.className = Array.from(set).join(' ');
    },
    toggle: (c: string, force?: boolean) => {
      const has = this.classList.contains(c);
      const next = force === undefined ? !has : force;
      if (next) this.classList.add(c);
      else this.classList.remove(c);
      return next;
    },
  };

  constructor(tagName = 'div') {
    this.tagName = tagName.toUpperCase();
  }
  get parentNode(): FakeEl | null { return this.parent; }
  get parentElement(): FakeEl | null { return this.parent; }
  get firstChild(): FakeEl | null { return this.children[0] ?? null; }
  get firstElementChild(): FakeEl | null { return this.children[0] ?? null; }
  get isConnected(): boolean { return true; }
  get textContent(): string {
    return this.children.length > 0 ? this.children.map((c) => c.textContent).join('') : this._text;
  }
  set textContent(v: string) {
    this.children = [];
    this._text = v;
  }
  get innerHTML(): string { return this._html; }
  set innerHTML(v: string) { this._html = v; }
  appendChild(ch: FakeEl): FakeEl {
    if (ch.tagName === '#FRAGMENT') {
      for (const item of [...ch.children]) this.appendChild(item);
      ch.children = [];
      return ch;
    }
    if (ch.parent) ch.parent.removeChild(ch);
    ch.parent = this;
    this.children.push(ch);
    return ch;
  }
  removeChild(ch: FakeEl): FakeEl {
    const idx = this.children.indexOf(ch);
    if (idx >= 0) this.children.splice(idx, 1);
    ch.parent = null;
    return ch;
  }
  remove(): void {
    if (this.parent) this.parent.removeChild(this);
  }
  setAttribute(k: string, v: string): void { this.attributes[k] = v; }
  getAttribute(k: string): string | null { return this.attributes[k] ?? null; }
  removeAttribute(k: string): void { delete this.attributes[k]; }
  focus(): void {}
  blur(): void {}
  getBoundingClientRect(): { left: number; top: number; width: number; height: number } {
    return { left: 0, top: 0, width: this.clientWidth, height: this.clientHeight };
  }
  addEventListener(type: string, fn: (e?: unknown) => void): void {
    const list = this.listeners.get(type) ?? [];
    list.push(fn);
    this.listeners.set(type, list);
  }
  click(): void {
    for (const fn of this.listeners.get('click') ?? []) fn({ stopPropagation() {} });
  }
  querySelectorAll(sel: string): FakeEl[] {
    const parts = sel.trim().split(/\s+/);
    const matchesSimple = (el: FakeEl, tok: string): boolean => {
      if (tok.startsWith('.')) return el.classList.contains(tok.slice(1));
      const attr = /^\[([^=\]]+)(?:="([^"]*)")?\]$/.exec(tok);
      if (attr) return attr[2] !== undefined ? el.getAttribute(attr[1]!) === attr[2] : el.getAttribute(attr[1]!) !== null;
      return true;
    };
    const out: FakeEl[] = [];
    const walk = (n: FakeEl) => {
      for (const c of n.children) {
        if (matchesSimple(c, parts[parts.length - 1]!)) out.push(c);
        walk(c);
      }
    };
    walk(this);
    return out;
  }
  querySelector(sel: string): FakeEl | null {
    return this.querySelectorAll(sel)[0] ?? null;
  }
  getElementsByTagName(tag: string): FakeEl[] {
    const t = tag.toUpperCase();
    const out: FakeEl[] = [];
    const walk = (n: FakeEl) => {
      for (const c of n.children) {
        if (c.tagName === t) out.push(c);
        walk(c);
      }
    };
    walk(this);
    return out;
  }
}

function stubDom(portrait = true) {
  let created = 0;
  const root = new FakeEl('html');
  if (portrait) root.classList.add('mobile-portrait');
  vi.stubGlobal('document', {
    documentElement: root,
    createElement: (tag: string) => {
      created++;
      return new FakeEl(tag);
    },
    createDocumentFragment: () => new FakeEl('#FRAGMENT'),
    createTextNode: (t: string) => {
      const n = new FakeEl('#TEXT');
      n.textContent = t;
      return n;
    },
  });
  return { count: () => created, root };
}

afterEach(() => vi.unstubAllGlobals());

describe('CategoryChipStrip (retrato mobile)', () => {
  it('mantém Favoritos logo após Tudo', () => {
    const raw: ChipCategory[] = [
      { id: 'c1', name: 'Esportes', count: 12 },
      { id: '__fav', name: 'Favoritos' },
      { id: '', name: 'Tudo' },
      { id: 'c2', name: 'Filmes', count: 40 },
    ];
    expect(orderChipCategories(raw).map((c) => c.id)).toEqual(['', '__fav', 'c1', 'c2']);
  });

  it('não cria milhares de nós DOM com 3.000 categorias e mantém a atual visível e destacada', () => {
    const { count: totalCreated } = stubDom();
    const picked: string[] = [];
    const cats: ChipCategory[] = [
      { id: '', name: 'Tudo' },
      { id: '__fav', name: 'Favoritos' },
      ...Array.from({ length: 3000 }, (_, i) => ({ id: `cat-${i}`, name: `Categoria ${i}`, count: i + 1 })),
    ];
    const strip = new CategoryChipStrip((_i, c) => picked.push(c.id));
    strip.setData(cats);
    strip.setSelected('cat-2500', true);

    const rendered = strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[];
    expect(totalCreated()).toBeLessThan(40);
    expect(rendered.length).toBeLessThan(30);

    const active = rendered.find((el: FakeEl) => el.dataset.catId === 'cat-2500');
    expect(active).toBeTruthy();
    expect(active!.className.split(/\s+/)).toContain('current');
    // Chip ativo foi rolado para dentro da faixa visível de 412 px
    const left = parseInt(active!.style.left, 10);
    expect(left).toBeGreaterThanOrEqual(strip.el.scrollLeft - 8);
    expect(left).toBeLessThanOrEqual(strip.el.scrollLeft + 412);

    // Clicar em outro chip visível dispara onPick
    rendered[0]!.click();
    expect(picked.length).toBe(1);
  });

  it('CSS substitui a caixa alta de categorias apenas em html.mobile-portrait por faixa de 44 px, centralizada e com foco espelhado', () => {
    const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
    expect(css).toMatch(/\.cat-strip\s*\{\s*display:\s*none;\s*\}/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-strip\s*\{[^}]*height:\s*44px/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-chip\s*\{[^}]*height:\s*44px[^}]*justify-content:\s*center/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-chip-name\s*\{[^}]*text-overflow:\s*ellipsis/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-chip-meta\s*\{[^}]*flex:\s*none/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-chip\.current\s*\{[^}]*color:\s*#05100f/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-chip\.focus\s*\{[^}]*border-color:\s*var\(--accent\)/);
    expect(css).toMatch(/html\.mobile-portrait\s+body\.theme-light\s+\.cat-chip\.focus\s*\{[^}]*border-color:\s*var\(--focus-ring\)/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.cat-chip\.current\.focus\s*\{[^}]*border-color:\s*#fff/);
    expect(css).toMatch(/html\.mobile-portrait\s+body\.theme-light\s+\.cat-chip\.current\.focus\s*\{[^}]*border-color:\s*var\(--focus-ring\)/);
    expect(css).toMatch(/html\.mobile-portrait\s+body\.theme-light\.anonymous\s+\.cat-chip\.current\.focus\s*\{[^}]*border-color:\s*var\(--text\)/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.screen-live\s+\.col:first-child/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.screen-movies\s+\.cols\s*>\s*\.col:first-child/);
    expect(css).toMatch(/html\.mobile-portrait\s+\.screen-series\s+\.cols\s*>\s*\.col:first-child/);
  });

  it('rola até o chip atual quando a largura da faixa muda de 0 (deitado) para >0 (em pé)', () => {
    stubDom();
    let resizeCb: (() => void) | undefined;
    vi.stubGlobal('ResizeObserver', class {
      constructor(cb: () => void) { resizeCb = cb; }
      observe(): void {}
    });
    const cats: ChipCategory[] = [
      { id: '', name: 'Tudo' },
      { id: '__fav', name: 'Favoritos' },
      ...Array.from({ length: 400 }, (_, i) => ({ id: `cat-${i}`, name: `Categoria ${i}`, count: i + 1 })),
    ];
    const strip = new CategoryChipStrip(() => {});
    const stripEl = strip.el as unknown as FakeEl;
    stripEl.clientWidth = 0;
    resizeCb?.();
    strip.setData(cats);
    strip.setSelected('cat-350', true);
    expect(strip.el.scrollLeft).toBe(0);

    stripEl.clientWidth = 412;
    resizeCb?.();
    const rendered = strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[];
    const active = rendered.find((el) => el.dataset.catId === 'cat-350');
    expect(active).toBeTruthy();
    const left = parseInt(active!.style.left, 10);
    expect(left).toBeGreaterThanOrEqual(strip.el.scrollLeft - 8);
    expect(left).toBeLessThanOrEqual(strip.el.scrollLeft + 412);
  });

  it('estimateChipWidth dá largura real a caracteres largos e trunca o nome sem perder a contagem', () => {
    stubDom();
    const cjk: ChipCategory = { id: 'zh', name: '体育电影频道', count: 120 };
    const latin: ChipCategory = { id: 'la', name: 'ABCDEF', count: 120 };
    expect(estimateChipWidth(cjk)).toBeGreaterThan(estimateChipWidth(latin) + 25);

    const longCjk: ChipCategory = { id: 'long', name: '非常非常长的中国电影电视剧体育分类频道名称合集', count: 987 };
    const strip = new CategoryChipStrip(() => {});
    strip.setData([longCjk]);
    const chip = strip.el.querySelectorAll('.cat-chip')[0]!;
    const nameEl = chip.querySelectorAll('.cat-chip-name')[0]!;
    const metaEl = chip.querySelectorAll('.cat-chip-meta')[0]!;
    expect(nameEl.textContent).toBe(longCjk.name);
    expect(metaEl.textContent).toBe(' (987)');
  });

  it('setFocused move o anel .focus e rola a faixa até o chip focado; ao sair volta ao chip atual', () => {
    stubDom();
    const cats: ChipCategory[] = [
      { id: '', name: 'Tudo' },
      { id: '__fav', name: 'Favoritos' },
      ...Array.from({ length: 400 }, (_, i) => ({ id: `cat-${i}`, name: `Categoria ${i}`, count: i + 1 })),
    ];
    const strip = new CategoryChipStrip(() => {});
    strip.setData(cats);
    strip.setSelected('cat-0', true);
    expect(strip.el.scrollLeft).toBe(0);

    strip.setFocused('cat-300');
    let rendered = strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[];
    const focused = rendered.find((el) => el.dataset.catId === 'cat-300');
    expect(focused).toBeTruthy();
    expect(focused!.className.split(/\s+/)).toContain('focus');
    expect(focused!.className.split(/\s+/)).not.toContain('current');
    expect(strip.el.scrollLeft).toBeGreaterThan(0);

    strip.setFocused(null);
    rendered = strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[];
    expect(rendered.some((el) => el.className.split(/\s+/).includes('focus'))).toBe(false);
    const current = rendered.find((el) => el.dataset.catId === 'cat-0');
    expect(current).toBeTruthy();
    expect(current!.className.split(/\s+/)).toContain('current');
    const curLeft = parseInt(current!.style.left, 10);
    expect(curLeft).toBeGreaterThanOrEqual(strip.el.scrollLeft - 8);
    expect(curLeft).toBeLessThanOrEqual(strip.el.scrollLeft + 412);
  });

  it('LiveScreen e CatalogScreen movem anel, rolagem e foco por up/down/left/right em retrato e mantêm TV/desktop intactos', async () => {
    let portrait = true;
    vi.stubGlobal('document', {
      documentElement: { classList: { contains: (c: string) => c === 'mobile-portrait' && portrait } },
      createElement: (tag: string) => new FakeEl(tag),
    });
    const { LiveScreen } = await import('../src/ui/screens/live');
    const { CatalogScreen } = await import('../src/ui/screens/catalog');
    const cats: ChipCategory[] = [
      { id: '', name: 'Tudo' },
      { id: '__fav', name: 'Favoritos' },
      ...Array.from({ length: 40 }, (_, i) => ({ id: `cat-${i}`, name: `Categoria ${i}` })),
    ];

    for (const Proto of [LiveScreen.prototype, CatalogScreen.prototype]) {
      portrait = true;
      const strip = new CategoryChipStrip(() => {});
      strip.setData(cats);
      strip.setSelected('cat-0', true);
      let pickedId = '';
      let leftCatsArea = false;
      const screen = Object.create(Proto) as Record<string, unknown>;
      Object.assign(screen, {
        cats,
        catId: 'cat-0',
        zone: 'content',
        sub: 'cats',
        catChips: strip,
        catView: {
          focusIndex: 2,
          itemCount: cats.length,
          setActive() {},
          setFocus(i: number) {
            (this as { focusIndex: number }).focusIndex = Math.max(0, Math.min(cats.length - 1, i));
          },
        },
        chView: { setActive() {}, focusIndex: 0 },
        grid: { setActive() {} },
        field: { el: { classList: { toggle() {} } }, setFocused() {} },
        toggle: { classList: { toggle() {} } },
        sortChip: { classList: { toggle() {} } },
        filterChip: { classList: { toggle() {} } },
        epgPickBtn: { classList: { toggle() {} } },
        markPreviewed() {},
        pickCategory() {
          const v = screen.catView as { focusIndex: number };
          pickedId = cats[v.focusIndex]!.id;
          leftCatsArea = true;
        },
      });
      (screen as { paintFocus?: () => void }).paintFocus?.();

      // Em retrato, down e right movem foco entre chips sem fechar a área de categorias
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('down')).toBe(true);
      expect((screen.catView as { focusIndex: number }).focusIndex).toBe(3);
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('right')).toBe(true);
      expect((screen.catView as { focusIndex: number }).focusIndex).toBe(4);
      expect(leftCatsArea).toBe(false);
      let focusedChip = (strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.className.split(/\s+/).includes('focus'));
      expect(focusedChip?.dataset.catId).toBe('cat-2');

      // Em retrato, left volta entre chips enquanto focusIndex > 0, e ao chegar em 0 deixa sair ao menu
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('left')).toBe(true);
      expect((screen.catView as { focusIndex: number }).focusIndex).toBe(3);
      focusedChip = (strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.className.split(/\s+/).includes('focus'));
      expect(focusedChip?.dataset.catId).toBe('cat-1');

      // OK escolhe a categoria que está com o anel visível
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('ok')).toBe(true);
      expect(pickedId).toBe('cat-1');

      // Na borda esquerda (focusIndex === 0) em retrato, left devolve false para abrir o menu
      (screen.catView as { focusIndex: number }).focusIndex = 0;
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('left')).toBe(false);
      screen.zone = 'menu';
      (screen as { paintFocus?: () => void }).paintFocus?.();
      expect((strip.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).some((el) => el.className.split(/\s+/).includes('focus'))).toBe(false);
      screen.zone = 'content';
      (screen as { paintFocus?: () => void }).paintFocus?.();

      // Fora de retrato (TV/desktop), left sai direto mesmo no meio da lista e right confirma a categoria
      portrait = false;
      (screen.catView as { focusIndex: number }).focusIndex = 5;
      pickedId = '';
      leftCatsArea = false;
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('left')).toBe(false);
      expect((screen as { contentKey: (k: string) => boolean }).contentKey('right')).toBe(true);
      expect(pickedId).toBe('cat-3');
    }
  });

  it('LiveScreen: tocar em Favoritos vazio ou em categoria bloqueada sincroniza o anel imediatamente (inclusive após PIN certo)', async () => {
    stubDom(true);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });
    const { LiveScreen } = await import('../src/ui/screens/live');

    let unlocked = false;
    let accessRev = 1;
    let liveCount = 2;
    let pinSubmit: ((pin: string) => string | void) | undefined;
    let lastLiveCat = '';
    const catList = () => {
      const base = [
        { id: 'c1', name: 'Aberto', count: 2, locked: false },
        { id: 'c-lock', name: 'Adulto', count: 2, locked: !unlocked },
      ];
      return unlocked ? [{ id: 'c0', name: 'Novo', count: 1, locked: false }, ...base] : base;
    };

    let screen!: InstanceType<typeof LiveScreen>;
    const ctx = {
      core: {
        raw: {
          profiles: () => JSON.stringify({ active: 'p1', profiles: [{ id: 'p1', name: 'Um', has_pin: true }] }),
          access_revision: () => accessRev,
          anonymous: () => false,
          set_live_context: () => {},
        },
        categories: () => catList(),
        page: (_k: string, cat: string) => {
          if (cat === '__fav') return { total: 0, items: [], locked: false };
          if (cat === 'c-lock') {
            return unlocked
              ? { total: 1, items: [{ id: 'ch-pin', kind: 'live', name: 'Canal PIN', n: 9, cat }], locked: false }
              : { total: 0, items: [], locked: true };
          }
          return { total: 1, items: [{ id: 'ch-1', kind: 'live', name: 'Canal 1', n: 1, cat }], locked: false };
        },
        search: () => [],
        nowNext: () => ({}),
      },
      snap: () => ({
        screen: 'live',
        counts: { live: liveCount, vod: 0, series: 0, epg_matched: 0 },
        settings: { logos: false, preview: false },
        versions_ready: true,
      }),
      resume: {
        lastLiveCategory: () => lastLiveCat,
        setLastLiveCategory: (id: string) => { lastLiveCat = id; },
      },
      playback: { currentId: null, state: 'idle', stopPreview: () => {}, onChange: () => () => {} },
      isLight: () => false,
      stateRevision: () => accessRev,
      nowSec: () => 0,
      toast: () => {},
      unlockPin: (pin: string) => {
        if (pin !== '1234') return false;
        unlocked = true;
        accessRev++;
        liveCount++;
        return true;
      },
      refresh: () => screen.refresh(),
      modal: {
        pin: (_title: string, cb: (pin: string) => string | void) => { pinSubmit = cb; },
      },
    } as unknown as import('../src/ui/ctx').Ctx;

    screen = new LiveScreen(ctx);
    try {
      const s = screen as unknown as {
        catView: { focusIndex: number };
        catChips: CategoryChipStrip;
        cats: { id: string }[];
        sub: string;
        contentKey(k: string): boolean;
      };
      screen.onShow();
      // Move para c1 na faixa de categorias
      expect(s.contentKey('left')).toBe(true);
      expect(s.contentKey('down')).toBe(true);
      expect(s.contentKey('down')).toBe(true);
      expect(s.cats[s.catView.focusIndex]?.id).toBe('c1');

      // 1) Toca no chip Favoritos vazio (__fav): anel deve sair de c1 para __fav
      const favBtn = (s.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.dataset.catId === '__fav')!;
      favBtn.click();
      expect(s.sub).toBe('cats');
      expect(s.cats[s.catView.focusIndex]?.id).toBe('__fav');
      const favRing = (s.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.classList.contains('focus'));
      expect(favRing?.dataset.catId).toBe('__fav');

      // Volta o foco para c1 antes do toque na categoria bloqueada
      expect(s.contentKey('down')).toBe(true);
      expect(s.cats[s.catView.focusIndex]?.id).toBe('c1');

      // 2) Toca em categoria bloqueada (c-lock): anel deve ir imediatamente para c-lock e acompanhar após PIN certo
      const lockBtn = (s.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.dataset.catId === 'c-lock')!;
      lockBtn.click();
      expect(pinSubmit).toBeTruthy();
      expect(s.sub).toBe('cats');
      expect(s.cats[s.catView.focusIndex]?.id).toBe('c-lock');
      let lockRing = (s.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.classList.contains('focus'));
      expect(lockRing?.dataset.catId).toBe('c-lock');

      // Digita o PIN correto: c0 é inserida antes de c-lock durante refresh(), e anel + OK devem continuar em c-lock
      pinSubmit!('1234');
      expect(s.cats[s.catView.focusIndex]?.id).toBe('c-lock');
      lockRing = (s.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.classList.contains('focus'));
      expect(lockRing?.dataset.catId).toBe('c-lock');
    } finally {
      screen.onHide();
    }
  });

  it('LiveScreen e CatalogScreen mantêm o foco por id e ressincronizam o anel quando refresh() insere categoria antes da focada (mesmo fora de retrato)', async () => {
    stubDom(false);
    vi.stubGlobal('window', { setTimeout, clearTimeout, addEventListener() {}, removeEventListener() {} });
    const { LiveScreen } = await import('../src/ui/screens/live');
    const { CatalogScreen } = await import('../src/ui/screens/catalog');

    let inserted = false;
    let accessRev = 1;
    let itemCount = 2;
    const catList = () => {
      const base = [
        { id: 'c1', name: 'Acao', count: 2, locked: false },
        { id: 'c2', name: 'Comedia', count: 2, locked: false },
      ];
      return inserted ? [{ id: 'c0', name: 'Lancamentos', count: 2, locked: false }, ...base] : base;
    };
    const ctx = {
      core: {
        raw: {
          profiles: () => JSON.stringify({ active: 'p1', profiles: [{ id: 'p1', name: 'Um', has_pin: false }] }),
          access_revision: () => accessRev,
          anonymous: () => false,
          set_live_context: () => {},
        },
        categories: () => catList(),
        page: (_k: string, cat: string) => ({ total: 1, items: [{ id: `item-${cat}`, kind: _k, name: `Item ${cat}`, n: 1, cat }], locked: false }),
        pageSorted: (_k: string, cat: string) => ({ total: 1, items: [{ id: `item-${cat}`, kind: _k, name: `Item ${cat}`, n: 1, cat }], locked: false }),
        search: () => [],
        nowNext: () => ({}),
      },
      snap: () => ({
        screen: 'live',
        counts: { live: itemCount, vod: itemCount, series: itemCount, epg_matched: 0 },
        settings: { logos: false, preview: false },
        versions_ready: true,
      }),
      resume: {
        lastLiveCategory: () => '',
        setLastLiveCategory: () => {},
        entry: () => undefined,
        objectEntry: () => undefined,
        isWatched: () => false,
        watchedCount: () => 0,
        seriesTotal: () => 0,
      },
      playback: { currentId: null, state: 'idle', stopPreview: () => {}, onChange: () => () => {} },
      isLight: () => false,
      stateRevision: () => accessRev,
      nowSec: () => 0,
      toast: () => {},
      unlockPin: () => true,
      refresh: () => {},
      modal: { pin: () => {} },
    } as unknown as import('../src/ui/ctx').Ctx;

    // LiveScreen
    inserted = false;
    const live = new LiveScreen(ctx);
    try {
      const ls = live as unknown as {
        catView: { focusIndex: number };
        catChips: CategoryChipStrip;
        cats: { id: string }[];
        catId: string;
        contentKey(k: string): boolean;
      };
      live.onShow();
      // Entra em categorias e move o foco para c2 (categoria selecionada continua '')
      expect(ls.contentKey('left')).toBe(true);
      expect(ls.contentKey('down')).toBe(true);
      expect(ls.contentKey('down')).toBe(true);
      expect(ls.contentKey('down')).toBe(true);
      expect(ls.cats[ls.catView.focusIndex]?.id).toBe('c2');

      inserted = true;
      itemCount = 3;
      accessRev++;
      live.refresh();

      expect(ls.cats[ls.catView.focusIndex]?.id).toBe('c2');
      const liveRing = (ls.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.classList.contains('focus'));
      expect(liveRing?.dataset.catId).toBe('c2');
      expect(ls.contentKey('ok')).toBe(true);
      expect(ls.catId).toBe('c2');
    } finally {
      live.onHide();
    }

    // CatalogScreen
    inserted = false;
    const cat = new CatalogScreen(ctx, 'vod');
    try {
      const cs = cat as unknown as {
        catView: { focusIndex: number };
        catChips: CategoryChipStrip;
        cats: { id: string }[];
        catId: string;
        contentKey(k: string): boolean;
      };
      await new Promise((r) => setTimeout(r, 10));
      cat.onShow();
      // Entra em categorias (grid vazio ou coluna) -> left -> move para c2
      cs.contentKey('left');
      cs.contentKey('down');
      cs.contentKey('down');
      cs.contentKey('down');
      expect(cs.cats[cs.catView.focusIndex]?.id).toBe('c2');

      inserted = true;
      itemCount = 4;
      accessRev++;
      cat.refresh();

      expect(cs.cats[cs.catView.focusIndex]?.id).toBe('c2');
      const catRing = (cs.catChips.el.querySelectorAll('.cat-chip') as unknown as FakeEl[]).find((el) => el.classList.contains('focus'));
      expect(catRing?.dataset.catId).toBe('c2');
      expect(cs.contentKey('ok')).toBe(true);
      expect(cs.catId).toBe('c2');
    } finally {
      cat.onHide();
    }
  });
});
