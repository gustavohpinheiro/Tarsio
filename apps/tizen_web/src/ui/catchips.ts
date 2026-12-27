// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Faixa horizontal virtualizada de categorias (apenas celular/tablet em pé): substitui a coluna
 * alta de categorias para abrir espaço vertical sem criar milhares de nós DOM em listas grandes.
 */

export interface ChipCategory {
  id: string;
  name: string;
  count?: number;
  locked?: boolean;
}

const CHIP_GAP = 6;
const OVERSCAN_PX = 200;
const FALLBACK_VIEWPORT_W = 412;

/** Garante "Tudo" em primeiro e "Favoritos" logo depois, preservando a ordem das demais. */
export function orderChipCategories(cats: readonly ChipCategory[]): ChipCategory[] {
  let all: ChipCategory | undefined;
  let fav: ChipCategory | undefined;
  const rest: ChipCategory[] = [];
  for (const c of cats) {
    if (c.id === '' && !all) all = c;
    else if (c.id === '__fav' && !fav) fav = c;
    else rest.push(c);
  }
  const ordered: ChipCategory[] = [];
  if (all) ordered.push(all);
  if (fav) ordered.push(fav);
  ordered.push(...rest);
  return ordered;
}

function chipText(c: ChipCategory): string {
  if (c.locked) return `${c.name} 🔒`;
  if (c.count !== undefined) return `${c.name} (${c.count})`;
  return c.name;
}

function estimateChipWidth(c: ChipCategory): number {
  const len = chipText(c).length;
  return Math.max(76, Math.min(240, 28 + len * 8));
}

export class CategoryChipStrip {
  readonly el: HTMLElement;
  private readonly track: HTMLElement;
  private cats: ChipCategory[] = [];
  private offsets: number[] = [];
  private widths: number[] = [];
  private totalWidth = 0;
  private selectedId = '';
  private rendered = new Map<number, HTMLElement>();
  private pool: HTMLElement[] = [];

  constructor(private readonly onPick: (index: number, cat: ChipCategory) => void) {
    this.el = document.createElement('div');
    this.el.className = 'cat-strip';
    this.el.setAttribute('role', 'tablist');
    this.track = document.createElement('div');
    this.track.className = 'cat-strip-track';
    this.el.appendChild(this.track);
    this.el.addEventListener('scroll', () => this.renderWindow(), { passive: true });
    if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.renderWindow()).observe(this.el);
  }

  setData(cats: readonly ChipCategory[]): void {
    this.cats = orderChipCategories(cats);
    this.offsets = new Array(this.cats.length);
    this.widths = new Array(this.cats.length);
    let x = 0;
    for (let i = 0; i < this.cats.length; i++) {
      const w = estimateChipWidth(this.cats[i]!);
      this.offsets[i] = x;
      this.widths[i] = w;
      x += w + CHIP_GAP;
    }
    this.totalWidth = Math.max(0, x - CHIP_GAP);
    this.track.style.width = `${this.totalWidth}px`;
    this.clearRendered();
    this.renderWindow();
  }

  setSelected(id: string, ensureVisible = true): void {
    this.selectedId = id;
    if (ensureVisible) this.scrollToSelected();
    this.renderWindow();
  }

  refresh(): void {
    this.scrollToSelected();
    this.renderWindow();
  }

  private viewportWidth(): number {
    return this.el.clientWidth || FALLBACK_VIEWPORT_W;
  }

  private scrollToSelected(): void {
    const idx = this.cats.findIndex((c) => c.id === this.selectedId);
    if (idx < 0) return;
    const viewW = this.viewportWidth();
    const start = this.offsets[idx]!;
    const end = start + this.widths[idx]!;
    const cur = this.el.scrollLeft;
    if (start < cur) this.el.scrollLeft = Math.max(0, start - 8);
    else if (end > cur + viewW) this.el.scrollLeft = Math.max(0, end - viewW + 8);
  }

  private lowerBound(x: number): number {
    let lo = 0;
    let hi = this.cats.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (this.offsets[mid]! + this.widths[mid]! <= x) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  private acquire(): HTMLElement {
    const cached = this.pool.pop();
    if (cached) return cached;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      const idx = Number(btn.dataset.i);
      const cat = this.cats[idx];
      if (cat) this.onPick(idx, cat);
    });
    return btn;
  }

  private release(el: HTMLElement): void {
    if (el.parentElement) el.parentElement.removeChild(el);
    else if (this.track.removeChild) {
      try { this.track.removeChild(el); } catch { /* fora do DOM */ }
    }
    this.pool.push(el);
  }

  private clearRendered(): void {
    this.rendered.forEach((el) => this.release(el));
    this.rendered.clear();
  }

  private renderWindow(): void {
    const n = this.cats.length;
    if (n === 0) {
      this.clearRendered();
      return;
    }
    const scroll = this.el.scrollLeft;
    const viewW = this.viewportWidth();
    const fromX = Math.max(0, scroll - OVERSCAN_PX);
    const toX = scroll + viewW + OVERSCAN_PX;
    const start = this.lowerBound(fromX);
    let end = start;
    while (end < n && this.offsets[end]! < toX) end++;

    this.rendered.forEach((el, idx) => {
      if (idx < start || idx >= end) {
        this.release(el);
        this.rendered.delete(idx);
      }
    });

    for (let i = start; i < end; i++) {
      let btn = this.rendered.get(i);
      if (!btn) {
        btn = this.acquire();
        this.track.appendChild(btn);
        this.rendered.set(i, btn);
      }
      const c = this.cats[i]!;
      const cur = c.id === this.selectedId;
      btn.className = 'chip cat-chip focusable' + (cur ? ' current' : '');
      btn.textContent = chipText(c);
      btn.title = c.name;
      btn.dataset.i = String(i);
      btn.dataset.catId = c.id;
      btn.setAttribute('role', 'tab');
      btn.setAttribute('aria-selected', cur ? 'true' : 'false');
      btn.style.left = `${this.offsets[i]!}px`;
      btn.style.width = `${this.widths[i]!}px`;
    }
  }
}
