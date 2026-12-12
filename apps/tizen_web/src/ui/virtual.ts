/**
 * Virtualização: só os itens visíveis (mais uma folga) existem no DOM, mesmo com 100k+ itens.
 * A matemática é pura (testável sem navegador); `VirtualView` apenas a aplica ao DOM.
 */


export interface Window {
  /** Primeira linha a renderizar. */
  firstRow: number;
  /** Última linha (exclusiva). */
  endRow: number;
  rows: number;
}

/** Linhas visíveis para um deslocamento vertical, com `overscan` linhas de folga. */
export function computeWindow(
  scrollTop: number,
  viewportH: number,
  rowH: number,
  rows: number,
  overscan = 2,
): Window {
  if (rows <= 0 || rowH <= 0) return { firstRow: 0, endRow: 0, rows: Math.max(0, rows) };
  const first = Math.max(0, Math.floor(scrollTop / rowH) - overscan);
  const end = Math.min(rows, Math.ceil((scrollTop + viewportH) / rowH) + overscan);
  return { firstRow: Math.min(first, rows), endRow: Math.max(Math.min(first, rows), end), rows };
}

/** Menor deslocamento que torna a linha inteira visível (mantendo `margin` linhas de contexto). */
export function scrollForRow(
  row: number,
  scrollTop: number,
  viewportH: number,
  rowH: number,
  rows: number,
  margin = 1,
): number {
  const maxScroll = Math.max(0, rows * rowH - viewportH);
  const top = (row - margin) * rowH;
  const bottom = (row + 1 + margin) * rowH - viewportH;
  let s = scrollTop;
  if (top < s) s = top;
  else if (bottom > s) s = bottom;
  return Math.min(maxScroll, Math.max(0, s));
}

/** Índices de item (inclusive/exclusivo) cobertos por uma janela de linhas em grade com `cols` colunas. */
export function itemRange(w: Window, cols: number, count: number): { from: number; to: number } {
  return { from: w.firstRow * cols, to: Math.min(count, w.endRow * cols) };
}

/** Movimento de foco em grade; devolve o novo índice ou `null` se bateu na borda. */
export function moveInGrid(index: number, dir: 'up' | 'down' | 'left' | 'right', cols: number, count: number): number | null {
  if (count <= 0) return null;
  const c = Math.max(1, cols);
  switch (dir) {
    case 'left':
      return index % c === 0 ? null : index - 1;
    case 'right':
      return index % c === c - 1 || index + 1 >= count ? null : index + 1;
    case 'up':
      return index - c < 0 ? null : index - c;
    case 'down': {
      const n = index + c;
      if (n < count) return n;
      // última linha incompleta: vai ao último item se ainda houver linha abaixo
      const lastRow = Math.floor((count - 1) / c);
      return Math.floor(index / c) < lastRow ? count - 1 : null;
    }
  }
}

/** Cache de páginas do núcleo: busca blocos de `size` itens sob demanda e guarda os `maxPages` mais recentes. */
export class PageCache<T> {
  private pages = new Map<number, T[]>();
  total = 0;
  fetches = 0;

  constructor(
    private readonly fetchPage: (offset: number, limit: number) => { total: number; items: T[] },
    readonly size = 100,
    private readonly maxPages = 12,
  ) {}

  reset(): void {
    this.pages.clear();
    this.total = this.fetchPage(0, 1).total;
  }

  get(index: number): T | undefined {
    if (index < 0 || index >= this.total) return undefined;
    const p = Math.floor(index / this.size);
    let page = this.pages.get(p);
    if (page) {
      // marca como recente
      this.pages.delete(p);
      this.pages.set(p, page);
    } else {
      this.fetches++;
      const r = this.fetchPage(p * this.size, this.size);
      this.total = r.total;
      page = r.items;
      this.pages.set(p, page);
      while (this.pages.size > this.maxPages) {
        const oldest = this.pages.keys().next().value as number;
        this.pages.delete(oldest);
      }
    }
    return page[index - p * this.size];
  }

  cachedPages(): number {
    return this.pages.size;
  }
}

export interface VirtualOptions<T> {
  rowH: number;
  /** Colunas (1 = lista). */
  cols?: number;
  cellW?: number;
  viewportH: number;
  overscan?: number;
  render: (el: HTMLElement, item: T | undefined, index: number) => void;
  cellClass?: string;
}

/** Vista virtualizada (lista ou grade) com foco por índice. */
export class VirtualView<T> {
  readonly el: HTMLElement;
  private inner: HTMLElement;
  private rows = new Map<number, HTMLElement>();
  private scrollTop = 0;
  private count = 0;
  private focus = -1;
  private get: (i: number) => T | undefined = () => undefined;
  private readonly cols: number;
  /** Quantidade de elementos criados no total (diagnóstico/testes). */
  created = 0;

  constructor(private readonly o: VirtualOptions<T>) {
    this.cols = o.cols ?? 1;
    this.el = document.createElement('div');
    this.el.className = 'vview';
    this.el.style.height = `${o.viewportH}px`;
    this.inner = document.createElement('div');
    this.inner.className = 'vview-inner';
    this.el.appendChild(this.inner);
  }

  setData(count: number, get: (i: number) => T | undefined): void {
    this.count = count;
    this.get = get;
    this.focus = Math.min(this.focus, count - 1);
    this.clear();
    this.scrollTop = 0;
    this.draw();
  }

  /** Redesenha as células visíveis (p.ex. após mudar `fav` ou `agora`). */
  refreshVisible(): void {
    this.clear();
    this.draw();
  }

  private clear() {
    this.rows.forEach((el) => el.remove());
    this.rows.clear();
  }

  get focusIndex(): number {
    return this.focus;
  }

  get itemCount(): number {
    return this.count;
  }

  setFocus(i: number): void {
    if (this.count === 0) {
      this.focus = -1;
      return;
    }
    i = Math.max(0, Math.min(this.count - 1, i));
    this.focus = i;
    const row = Math.floor(i / this.cols);
    const nrows = Math.ceil(this.count / this.cols);
    this.scrollTop = scrollForRow(row, this.scrollTop, this.o.viewportH, this.o.rowH, nrows);
    this.draw();
  }

  clearFocusVisual(): void {
    this.rows.forEach((el) => el.classList.remove('focus'));
  }

  showFocusVisual(): void {
    const el = this.rows.get(this.focus);
    if (el) el.classList.add('focus');
  }

  /** Quantos elementos estão no DOM agora. */
  domCount(): number {
    return this.rows.size;
  }

  private draw(): void {
    const nrows = Math.ceil(this.count / this.cols);
    const w = computeWindow(this.scrollTop, this.o.viewportH, this.o.rowH, nrows, this.o.overscan ?? 2);
    const { from, to } = itemRange(w, this.cols, this.count);
    const base = w.firstRow * this.o.rowH;
    this.inner.style.transform = `translateY(${-(this.scrollTop - base)}px)`;
    for (const [i, el] of this.rows) {
      if (i < from || i >= to) {
        el.remove();
        this.rows.delete(i);
      }
    }
    for (let i = from; i < to; i++) {
      let el = this.rows.get(i);
      if (!el) {
        el = document.createElement('div');
        el.className = this.o.cellClass ?? 'vcell';
        el.style.position = 'absolute';
        el.style.height = `${this.o.rowH}px`;
        if (this.cols > 1) el.style.width = `${this.o.cellW ?? 200}px`;
        else {
          el.style.left = '0';
          el.style.right = '0';
        }
        this.o.render(el, this.get(i), i);
        this.inner.appendChild(el);
        this.rows.set(i, el);
        this.created++;
      }
      const r = Math.floor(i / this.cols) - w.firstRow;
      el.style.top = `${r * this.o.rowH}px`;
      if (this.cols > 1) el.style.left = `${(i % this.cols) * (this.o.cellW ?? 200)}px`;
      el.classList.toggle('focus', i === this.focus && this.el.classList.contains('active'));
    }
  }

  /** Marca a vista como ativa (foco visível) ou inativa. */
  setActive(active: boolean): void {
    this.el.classList.toggle('active', active);
    this.draw();
  }
}
