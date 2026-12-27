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
    expect(css).toMatch(/html\.mobile-portrait\s+\.vview\.active\s*~\s*\.cat-strip\s+\.cat-chip\.current\s*\{[^}]*border-color:\s*#fff/);
    expect(css).toMatch(/html\.mobile-portrait\s+body\.theme-light\s+\.vview\.active\s*~\s*\.cat-strip\s+\.cat-chip\.current\s*\{[^}]*border-color:\s*var\(--focus-ring\)/);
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
});
