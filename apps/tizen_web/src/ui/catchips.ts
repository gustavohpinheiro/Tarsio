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
const MIN_CHIP_W = 76;
const MAX_CHIP_W = 240;
const CHIP_CHROME_W = 30;
const META_GAP_W = 4;

/** Largura média maior para ideogramas, kana, hangul, formas largas e emojis (ex.: 🔒). */
function isWideCodePoint(cp: number): boolean {
  return (
    (cp >= 0x1100 && cp <= 0x11ff) ||
    (cp >= 0x2600 && cp <= 0x27bf) ||
    (cp >= 0x2e80 && cp <= 0x9fff) ||
    (cp >= 0xac00 && cp <= 0xd7af) ||
    (cp >= 0xf900 && cp <= 0xfaff) ||
    (cp >= 0xfe30 && cp <= 0xfe6f) ||
    (cp >= 0xff01 && cp <= 0xff60) ||
    (cp >= 0xffe0 && cp <= 0xffe6) ||
    cp >= 0x1f000
  );
}

function measureTextWidth(s: string, narrowW: number): number {
  let w = 0;
  for (const ch of s) {
    const cp = ch.codePointAt(0) ?? 0;
    w += isWideCodePoint(cp) ? 15 : narrowW;
  }
  return w;
}

function chipMetaText(c: ChipCategory): string {
  if (c.locked) return ' 🔒';
  if (c.count !== undefined) return ` (${c.count})`;
  return '';
}

function chipText(c: ChipCategory): string {
  return c.name + chipMetaText(c);
}

/** Estima a largura do chip dando peso real a caracteres CJK/emoji e reservando espaço para a contagem. */
export function estimateChipWidth(c: ChipCategory): number {
  const meta = chipMetaText(c);
  const nameW = measureTextWidth(c.name, 8.5);
  const metaW = meta ? META_GAP_W + measureTextWidth(meta.trimStart(), 7.5) : 0;
  return Math.max(MIN_CHIP_W, Math.min(MAX_CHIP_W, Math.ceil(CHIP_CHROME_W + nameW + metaW)));
}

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

export class CategoryChipStrip {
  readonly el: HTMLElement;
  private readonly track: HTMLElement;
  private cats: ChipCategory[] = [];
  private offsets: number[] = [];
  private widths: number[] = [];
  private totalWidth = 0;
  private selectedId = '';
  private focusedId: string | null = null;
  private lastWidth = 0;
  private rendered = new Map<number, HTMLElement>();
  private pool: HTMLElement[] = [];
  private labels = new WeakMap<HTMLElement, { name: HTMLElement; meta: HTMLElement }>();

  constructor(private readonly onPick: (index: number, cat: ChipCategory) => void) {
    this.el = document.createElement('div');
    this.el.className = 'cat-strip';
    this.el.setAttribute('role', 'tablist');
    this.track = document.createElement('div');
    this.track.className = 'cat-strip-track';
    this.el.appendChild(this.track);
    this.el.addEventListener('scroll', () => this.renderWindow(), { passive: true });
    if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.handleResize()).observe(this.el);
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
    if (ensureVisible) this.scrollToId(this.focusedId ?? this.selectedId);
    this.renderWindow();
  }

  /**
   * Espelha o foco de teclado da lista de categorias na faixa em pé e rola para o chip
   * focado; ao sair (`null`), limpa o anel e volta à categoria atualmente aberta.
   */
  setFocused(id: string | null, ensureVisible = true): void {
    const wasFocused = this.focusedId !== null;
    this.focusedId = id;
    if (ensureVisible) {
      if (id !== null) this.scrollToId(id);
      else if (wasFocused) this.scrollToId(this.selectedId);
    }
    this.renderWindow();
  }

  refresh(): void {
    this.scrollToId(this.focusedId ?? this.selectedId);
    this.renderWindow();
  }

  private handleResize(): void {
    const w = this.el.clientWidth;
    if (w > 0 && this.lastWidth === 0) this.scrollToId(this.focusedId ?? this.selectedId);
    this.lastWidth = w;
    this.renderWindow();
  }

  private viewportWidth(): number {
    return this.el.clientWidth || FALLBACK_VIEWPORT_W;
  }

  private scrollToId(id: string): void {
    if (this.el.clientWidth <= 0) return;
    const idx = this.cats.findIndex((c) => c.id === id);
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
    const nameEl = document.createElement('span');
    nameEl.className = 'cat-chip-name';
    const metaEl = document.createElement('span');
    metaEl.className = 'cat-chip-meta';
    btn.appendChild(nameEl);
    btn.appendChild(metaEl);
    this.labels.set(btn, { name: nameEl, meta: metaEl });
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
      const foc = this.focusedId !== null && c.id === this.focusedId;
      btn.className = 'chip cat-chip focusable' + (cur ? ' current' : '') + (foc ? ' focus' : '');
      const labels = this.labels.get(btn);
      if (labels) {
        labels.name.textContent = c.name;
        labels.meta.textContent = chipMetaText(c);
      } else {
        btn.textContent = chipText(c);
      }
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

/**
 * Navegação na coluna/faixa de categorias: em retrato (`portrait`), esquerda/direita também
 * percorrem os chips (na borda esquerda sai para o menu) sem alterar TV ou computador.
 */
export function handleCategoryKey(
  k: string,
  view: { focusIndex: number; setFocus(i: number): void },
  portrait: boolean,
  onPick: () => void,
  onSync: () => void,
): boolean {
  switch (k) {
    case 'up':
      view.setFocus(view.focusIndex - 1);
      onSync();
      return true;
    case 'down':
      view.setFocus(view.focusIndex + 1);
      onSync();
      return true;
    case 'left':
      if (!portrait || view.focusIndex <= 0) return false;
      view.setFocus(view.focusIndex - 1);
      onSync();
      return true;
    case 'right':
      if (portrait) {
        view.setFocus(view.focusIndex + 1);
        onSync();
        return true;
      }
      onPick();
      return true;
    case 'ok':
      onPick();
      return true;
    default:
      return false;
  }
}
