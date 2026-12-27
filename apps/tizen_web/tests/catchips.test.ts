// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CategoryChipStrip, estimateChipWidth, orderChipCategories, type ChipCategory } from '../src/ui/catchips';

class FakeEl {
  tagName: string;
  className = '';
  private _text = '';
  title = '';
  type = '';
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  children: FakeEl[] = [];
  parent: FakeEl | null = null;
  clientWidth = 412;
  scrollLeft = 0;
  listeners = new Map<string, ((e?: unknown) => void)[]>();

  constructor(tagName = 'div') {
    this.tagName = tagName.toUpperCase();
  }
  get textContent(): string {
    return this.children.length > 0 ? this.children.map((c) => c.textContent).join('') : this._text;
  }
  set textContent(v: string) {
    this._text = v;
  }
  get firstElementChild(): FakeEl | null { return this.children[0] ?? null; }
  appendChild(ch: FakeEl): FakeEl {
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
  setAttribute(k: string, v: string): void { this.attributes[k] = v; }
  getAttribute(k: string): string | null { return this.attributes[k] ?? null; }
  addEventListener(type: string, fn: (e?: unknown) => void): void {
    const list = this.listeners.get(type) ?? [];
    list.push(fn);
    this.listeners.set(type, list);
  }
  click(): void {
    for (const fn of this.listeners.get('click') ?? []) fn({ stopPropagation() {} });
  }
  querySelectorAll(sel: string): FakeEl[] {
    const cls = sel.startsWith('.') ? sel.slice(1) : '';
    const out: FakeEl[] = [];
    const walk = (n: FakeEl) => {
      for (const c of n.children) {
        if (!cls || c.className.split(/\s+/).includes(cls)) out.push(c);
        walk(c);
      }
    };
    walk(this);
    return out;
  }
}

function stubDom() {
  let created = 0;
  vi.stubGlobal('document', {
    createElement: (tag: string) => {
      created++;
      return new FakeEl(tag);
    },
  });
  return () => created;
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
    const totalCreated = stubDom();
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
});
