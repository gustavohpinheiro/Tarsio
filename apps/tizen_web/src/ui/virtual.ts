// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Virtualização: só os itens visíveis (mais uma folga) existem no DOM, mesmo com 100k+ itens.
 * A matemática é pura (testável sem navegador); `VirtualView` apenas a aplica ao DOM.
 */

import { dragScroll } from './drag';
import { isFluidUi, isMobileUi, isTouchUi } from './touch';
import { images, releaseImages } from './img';
import { profile } from './perfstate';
import { fmtNumber, tr } from './strings';

/** Fileiras além da janela cujas capas a pré-carga pede. */
const PREFETCH_ROWS = 2;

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

export const MIN_POS_COUNT = 30;

export interface ScrollBarMetrics {
  visible: boolean;
  thumbH: number;
  thumbY: number;
  progress: number;
}

/** Calcula altura e posição proporcionais do indicador vertical sem depender do DOM. */
export function computeScrollBar(
  scrollTop: number,
  viewportH: number,
  rowH: number,
  count: number,
  cols = 1,
): ScrollBarMetrics {
  if (count <= 0 || rowH <= 0 || viewportH <= 0) {
    return { visible: false, thumbH: 0, thumbY: 0, progress: 0 };
  }
  const c = Math.max(1, cols);
  const totalRows = Math.ceil(count / c);
  const totalH = totalRows * rowH;
  if (totalH <= viewportH) {
    return { visible: false, thumbH: viewportH, thumbY: 0, progress: 0 };
  }
  const thumbH = Math.max(28, Math.min(viewportH, Math.round(viewportH * (viewportH / totalH))));
  const maxScroll = totalH - viewportH;
  const progress = maxScroll > 0 ? Math.max(0, Math.min(1, scrollTop / maxScroll)) : 0;
  const maxTrack = Math.max(0, viewportH - thumbH);
  const thumbY = Math.round(progress * maxTrack);
  return { visible: true, thumbH, thumbY, progress };
}

export interface PageInfo {
  item: number;
  total: number;
  page: number;
  pages: number;
}

/** Posição do item focado e página equivalente (1 página = linhas visíveis). */
export function computePageInfo(focusIndex: number, count: number, cols: number, viewportH: number, rowH: number): PageInfo {
  if (count <= 0) return { item: 0, total: 0, page: 0, pages: 0 };
  const c = Math.max(1, cols);
  const rowsPerPage = Math.max(1, Math.floor(viewportH / Math.max(1, rowH)));
  const perPage = rowsPerPage * c;
  const idx = Math.max(0, Math.min(count - 1, focusIndex < 0 ? 0 : focusIndex));
  return {
    item: idx + 1,
    total: count,
    page: Math.floor(idx / perPage) + 1,
    pages: Math.max(1, Math.ceil(count / perPage)),
  };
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
  private cursors = new Map<number, string>();
  total = 0;
  fetches = 0;

  constructor(
    private readonly fetchPage: (offset: number, limit: number, cursor?: string) => { total: number; items: T[]; next?: string | null },
    readonly size = profile().pageSize,
    private readonly maxPages = profile().maxPages,
  ) {}

  reset(): void {
    this.pages.clear();
    this.cursors.clear();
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
      const cursor = p > 0 ? this.cursors.get(p) : undefined;
      const r = this.fetchPage(p * this.size, this.size, cursor);
      this.total = r.total;
      if (r.next) this.cursors.set(p + 1, r.next);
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

/** Medidas no computador, onde a vista acompanha o tamanho do contêiner. */
export interface DesktopFit {
  /** Altura da linha de uma lista. */
  rowH?: number;
  /** Largura mínima da célula de uma grade de capas. */
  cellMinW?: number;
}

/** Margem entre capas e altura da legenda, no computador. */
export const DESKTOP_CELL_GAP = 16;
export const DESKTOP_CAPTION_H = 52;
/** No celular: três capas em pé e linhas altas o bastante para o dedo. */
export const MOBILE_CELL_MIN_W = 112;
export const MOBILE_ROW_H = 48;

/** Colunas e célula (capa 2:3) de uma grade para a largura disponível. */
export function fitGrid(width: number, cellMinW: number): { cols: number; cellW: number; rowH: number } {
  const cols = Math.max(1, Math.floor(width / cellMinW));
  const cellW = Math.max(1, Math.floor(width / cols));
  return { cols, cellW, rowH: Math.round((cellW - DESKTOP_CELL_GAP) * 1.5) + DESKTOP_CAPTION_H + DESKTOP_CELL_GAP };
}

export interface VirtualOptions<T> {
  desktop?: DesktopFit;
  rowH: number;
  /** Colunas (1 = lista). */
  cols?: number;
  cellW?: number;
  viewportH: number;
  overscan?: number;
  render: (el: HTMLElement, item: T | undefined, index: number) => void;
  cellClass?: string;
  /** Ponteiro: o mouse entrou no item `i` (o foco deve ir para ele, sem rolar). */
  onHover?: (i: number) => void;
  /** Ponteiro: clique (equivale a OK) no item `i`. */
  onPick?: (i: number) => void;
  /** Redesenha o item que perde e o que ganha o foco (Modo leve: imagem só no item focado). */
  focusRerender?: boolean | (() => boolean);
  /** Mostra indicador discreto "Item X de Y" ao mover foco em listas grandes (>= 30 itens). */
  showPosition?: boolean;
  /** URL da capa de um item: com ela a vista pré-carrega, em baixa prioridade e quando ocioso, as capas da próxima fileira. */
  prefetchUrl?: (item: T) => string | null | undefined;
}

/**
 * Vista virtualizada (lista ou grade) com foco por índice. Só as células visíveis existem no DOM
 * e elas são recicladas (sem criar/destruir nós ao rolar). Mover o foco dentro da janela atual só
 * troca a classe de duas células, sem reflow.
 */
export class VirtualView<T> {
  readonly el: HTMLElement;
  private inner: HTMLElement;
  private bar: HTMLElement;
  private thumb: HTMLElement;
  private posEl: HTMLElement;
  private posTimer: ReturnType<typeof setTimeout> | undefined;
  private posShowTimer: ReturnType<typeof setTimeout> | undefined;
  private focusTimer: ReturnType<typeof setTimeout> | undefined;
  private renderedFocuses = new Set<number>();
  private drawTimer: ReturnType<typeof setTimeout> | undefined;
  private drawGeneration = 0;
  private lastThumbH = -1;
  private lastThumbY = -1;
  private rows = new Map<number, HTMLElement>();
  private pool: HTMLElement[] = [];
  private scrollTop = 0;
  private count = 0;
  private focus = -1;
  private from = -1;
  private to = -1;
  private firstRow = -1;
  private tf = '';
  private lastHover = -1;
  private get: (i: number) => T | undefined = () => undefined;
  private cols: number;
  private rowH: number;
  private cellW: number;
  private viewportH: number;
  private readonly fluid: boolean;
  private wheelTarget: number | null = null;
  /** Quantidade de elementos criados no total (diagnóstico/testes). */
  created = 0;

  constructor(private readonly o: VirtualOptions<T>) {
    this.cols = o.cols ?? 1;
    this.rowH = o.rowH;
    this.cellW = o.cellW ?? 200;
    this.viewportH = o.viewportH;
    this.fluid = isFluidUi();
    this.el = document.createElement('div');
    this.el.className = 'vview';
    if (this.fluid) {
      this.el.className = 'vview vfit';
      if (this.cols > 1) ({ cols: this.cols, cellW: this.cellW, rowH: this.rowH } = fitGrid(1200, this.cellMinW()));
      // no celular a linha inteira é o alvo do dedo
      else this.rowH = isMobileUi() ? Math.max(MOBILE_ROW_H, o.desktop?.rowH ?? 0) : o.desktop?.rowH ?? 40;
    } else this.el.style.height = `${o.viewportH}px`;
    this.inner = document.createElement('div');
    this.inner.className = 'vview-inner';
    this.el.appendChild(this.inner);
    this.bar = document.createElement('div');
    this.bar.className = 'vview-bar';
    this.bar.style.display = 'none';
    this.thumb = document.createElement('div');
    this.thumb.className = 'vview-thumb';
    this.bar.appendChild(this.thumb);
    this.el.appendChild(this.bar);
    this.posEl = document.createElement('div');
    this.posEl.className = 'vview-pos';
    this.el.appendChild(this.posEl);
    if (o.onHover) {
      this.inner.addEventListener('mouseover', (e) => {
        const i = this.indexOf(e.target as Node);
        if (i >= 0 && i !== this.lastHover) {
          this.lastHover = i;
          o.onHover?.(i);
        }
      });
    }
    if (o.onPick) {
      this.inner.addEventListener('click', (e) => {
        const i = this.indexOf(e.target as Node);
        if (i >= 0) o.onPick?.(i);
      });
    }
    this.el.addEventListener(
      'wheel',
      (e) => {
        const dy = (e as WheelEvent).deltaY;
        if (!dy || this.maxScroll() <= 0) return;
        e.preventDefault();
        if (this.fluid) { this.glide(dy); return; }
        const steps = Math.max(1, Math.min(4, Math.round(Math.abs(dy) / 100)));
        this.scrollBy((dy > 0 ? 1 : -1) * steps * this.rowH);
      },
      { passive: false },
    );
    if (isTouchUi()) {
      dragScroll(this.el, 'y', { move: (delta) => { this.wheelTarget = null; return this.scrollBy(delta); } });
    }
    if (this.fluid) {
      this.dragBar();
      if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.refit()).observe(this.el);
    }
  }

  get columns(): number {
    return this.cols;
  }

  /** Largura da célula e altura da linha em uso (no computador, seguem o contêiner). */
  get cellWidth(): number {
    return this.cellW;
  }

  get rowHeight(): number {
    return this.rowH;
  }

  private cellMinW(): number {
    return isMobileUi() ? MOBILE_CELL_MIN_W : this.o.desktop?.cellMinW ?? 170;
  }

  private refit(): void {
    const width = this.el.clientWidth;
    const height = this.el.clientHeight;
    if (!width || !height) return;
    let changed = false;
    if ((this.o.cols ?? 1) > 1) {
      const fit = fitGrid(width - 14, this.cellMinW());
      if (fit.cols !== this.cols || fit.cellW !== this.cellW) {
        ({ cols: this.cols, cellW: this.cellW, rowH: this.rowH } = fit);
        changed = true;
      }
    }
    if (height !== this.viewportH) {
      this.viewportH = height;
      changed = true;
    }
    if (!changed) return;
    this.scrollTop = Math.min(this.scrollTop, this.maxScroll());
    this.rows.forEach((el) => this.release(el));
    this.rows.clear();
    this.pool = [];
    this.updateBarSize();
    this.redraw();
  }

  /** Roda do mouse no computador: desliza até o destino em vez de saltar linhas. */
  private glide(delta: number): void {
    const running = this.wheelTarget !== null;
    this.wheelTarget = Math.min(this.maxScroll(), Math.max(0, (this.wheelTarget ?? this.scrollTop) + delta));
    if (running) return;
    const step = () => {
      if (this.wheelTarget === null) return;
      const left = this.wheelTarget - this.scrollTop;
      const done = Math.abs(left) < 1;
      this.scrollTop = done ? this.wheelTarget : this.scrollTop + left * 0.3;
      this.draw();
      if (done) this.wheelTarget = null;
      else requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  }

  private dragBar(): void {
    const move = (e: PointerEvent) => {
      const box = this.bar.getBoundingClientRect();
      const thumb = Math.max(0, this.lastThumbH);
      const ratio = (e.clientY - box.top - thumb / 2) / Math.max(1, box.height - thumb);
      this.wheelTarget = null;
      this.scrollTop = Math.max(0, Math.min(1, ratio)) * this.maxScroll();
      this.draw();
    };
    this.bar.addEventListener('pointerdown', (e) => {
      this.bar.setPointerCapture(e.pointerId);
      this.bar.addEventListener('pointermove', move);
      move(e);
    });
    this.bar.addEventListener('lostpointercapture', () => this.bar.removeEventListener('pointermove', move));
  }

  /** Índice do item que contém o nó (ou -1). */
  indexOf(node: Node | null): number {
    let n: Node | null = node;
    while (n && n.parentNode !== this.inner) n = n.parentNode;
    if (!n) return -1;
    const v = (n as HTMLElement).getAttribute('data-i');
    return v === null ? -1 : Number(v);
  }

  private maxScroll(): number {
    return Math.max(0, Math.ceil(this.count / this.cols) * this.rowH - this.viewportH);
  }

  /** Rolagem livre (roda do mouse): não mexe no foco. */
  scrollBy(px: number): boolean {
    const s = Math.min(this.maxScroll(), Math.max(0, this.scrollTop + px));
    if (s === this.scrollTop) return false;
    this.scrollTop = s;
    this.draw();
    return true;
  }

  setData(count: number, get: (i: number) => T | undefined): void {
    this.count = count;
    this.get = get;
    this.focus = Math.min(this.focus, count - 1);
    this.lastHover = -1;
    this.scrollTop = 0;
    this.wheelTarget = null;
    this.updateBarSize();
    if (count <= 0) this.hidePos();
    this.redraw();
  }

  /** Redesenha as células visíveis (p.ex. após mudar `fav` ou `agora`). */
  refreshVisible(): void {
    this.redraw();
  }

  private redraw(): void {
    if (this.drawTimer) clearTimeout(this.drawTimer);
    this.drawTimer = undefined;
    this.drawGeneration++;
    if (this.focusTimer) clearTimeout(this.focusTimer);
    this.focusTimer = undefined;
    this.rows.forEach((el) => this.release(el));
    this.rows.clear();
    this.from = this.to = this.firstRow = -1;
    this.renderedFocuses.clear();
    this.draw();
  }

  private release(el: HTMLElement): void {
    const id = el.getAttribute('data-i');
    if (id !== null) this.renderedFocuses.delete(Number(id));
    releaseImages(el);
    el.remove();
    if (this.pool.length < 80) this.pool.push(el);
  }

  get focusIndex(): number {
    return this.focus;
  }

  get itemCount(): number {
    return this.count;
  }

  /** Foca o item; `scroll=false` (mouse) não rola para ele. */
  setFocus(i: number, scroll = true): void {
    if (this.count === 0) {
      this.focus = -1;
      return;
    }
    i = Math.max(0, Math.min(this.count - 1, i));
    const prev = this.focus;
    this.focus = i;
    if (scroll) {
      const row = Math.floor(i / this.cols);
      const nrows = Math.ceil(this.count / this.cols);
      this.scrollTop = scrollForRow(row, this.scrollTop, this.viewportH, this.rowH, nrows);
    }
    this.draw();
    const rerenderFocus = typeof this.o.focusRerender === 'function' ? this.o.focusRerender() : this.o.focusRerender;
    if (prev !== i && this.focusTimer) { clearTimeout(this.focusTimer); this.focusTimer = undefined; }
    if (rerenderFocus && prev !== i) {
      this.focusTimer = setTimeout(() => {
        this.focusTimer = undefined;
        for (const old of this.renderedFocuses) if (old !== this.focus) this.rerender(old);
        this.rerender(this.focus);
        this.paintFocus(this.focus);
      }, profile().focusDetailDelay);
    }
    if (prev !== i) this.paintFocus(prev);
    this.paintFocus(i);
    if (this.o.showPosition && this.el.classList.contains('active') && this.count >= MIN_POS_COUNT && prev >= 0 && prev !== i) {
      if (this.posShowTimer) clearTimeout(this.posShowTimer);
      this.posShowTimer = setTimeout(() => { this.posShowTimer = undefined; this.showPos(); }, profile().focusDetailDelay);
    }
  }

  private updateBarSize(): void {
    const m = computeScrollBar(this.scrollTop, this.viewportH, this.rowH, this.count, this.cols);
    this.bar.style.display = m.visible ? '' : 'none';
    if (m.visible && m.thumbH !== this.lastThumbH) {
      this.lastThumbH = m.thumbH;
      this.thumb.style.height = `${m.thumbH}px`;
    }
    if (m.visible && m.thumbY !== this.lastThumbY) {
      this.lastThumbY = m.thumbY;
      this.thumb.style.transform = `translateY(${m.thumbY}px)`;
    }
  }

  private updateBarPos(): void {
    const m = computeScrollBar(this.scrollTop, this.viewportH, this.rowH, this.count, this.cols);
    if (!m.visible) return;
    if (m.thumbY !== this.lastThumbY) {
      this.lastThumbY = m.thumbY;
      this.thumb.style.transform = `translateY(${m.thumbY}px)`;
    }
  }

  private showPos(): void {
    if (this.count <= 0 || this.focus < 0) return;
    this.posEl.textContent = tr('list.pos', fmtNumber(this.focus + 1), fmtNumber(this.count));
    this.posEl.classList.add('visible');
    if (this.posTimer) clearTimeout(this.posTimer);
    this.posTimer = setTimeout(() => {
      this.posEl.classList.remove('visible');
    }, 1500);
  }

  private hidePos(): void {
    if (this.posShowTimer) clearTimeout(this.posShowTimer);
    this.posShowTimer = undefined;
    if (this.posTimer) clearTimeout(this.posTimer);
    this.posEl.classList.remove('visible');
  }

  /** Reexecuta `render` na célula visível do item `i` (se houver). */
  rerender(i: number): void {
    const el = this.rows.get(i);
    if (!el) return;
    releaseImages(el);
    el.className = this.o.cellClass ?? 'vcell';
    this.o.render(el, this.get(i), i);
    if (i === this.focus) this.renderedFocuses.add(i); else this.renderedFocuses.delete(i);
    this.paintFocus(i);
  }

  clearFocusVisual(): void {
    const el = this.rows.get(this.focus);
    if (el) el.classList.remove('focus');
  }

  showFocusVisual(): void {
    const el = this.rows.get(this.focus);
    if (el) el.classList.add('focus');
  }

  private paintFocus(i: number): void {
    const el = this.rows.get(i);
    if (el) el.classList.toggle('focus', i === this.focus && this.el.classList.contains('active'));
  }

  /** Quantos elementos estão no DOM agora. */
  domCount(): number {
    return this.rows.size;
  }

  private place(el: HTMLElement, i: number, firstRow: number): void {
    const r = Math.floor(i / this.cols) - firstRow;
    const x = this.cols > 1 ? (i % this.cols) * (this.cellW) : 0;
    el.style.transform = `translate(${x}px, ${r * this.rowH}px)`;
  }

  private mountCell(i: number, firstRow: number, parent: HTMLElement | DocumentFragment = this.inner): void {
    if (i < this.from || i >= this.to || this.rows.has(i)) return;
    let el = this.pool.pop();
    if (!el) {
      el = document.createElement('div');
      el.style.position = 'absolute';
      el.style.top = '0';
      el.style.height = `${this.rowH}px`;
      if (this.cols > 1) { el.style.left = '0'; el.style.width = `${this.cellW}px`; }
      else { el.style.left = '0'; el.style.right = '0'; }
      this.created++;
    }
    el.className = this.o.cellClass ?? 'vcell';
    el.setAttribute('data-i', String(i));
    this.o.render(el, this.get(i), i);
    this.place(el, i, firstRow);
    parent.appendChild(el);
    this.rows.set(i, el);
    if (i === this.focus) this.renderedFocuses.add(i);
    if (i === this.focus && this.el.classList.contains('active')) el.classList.add('focus');
  }

  private draw(): void {
    const nrows = Math.ceil(this.count / this.cols);
    const w = computeWindow(this.scrollTop, this.viewportH, this.rowH, nrows, this.o.overscan ?? 1);
    const { from, to } = itemRange(w, this.cols, this.count);
    const tf = `translateY(${-(this.scrollTop - w.firstRow * this.rowH)}px)`;
    if (tf !== this.tf) { this.tf = tf; this.inner.style.transform = tf; }
    this.updateBarPos();
    if (from === this.from && to === this.to && w.firstRow === this.firstRow) {
      if (this.focus >= from && this.focus < to) this.mountCell(this.focus, w.firstRow);
      return;
    }
    const initial = this.from < 0;
    const rebase = w.firstRow !== this.firstRow;
    this.from = from;
    this.to = to;
    this.firstRow = w.firstRow;
    this.schedulePrefetch(to);
    if (this.drawTimer) clearTimeout(this.drawTimer);
    this.drawTimer = undefined;
    const generation = ++this.drawGeneration;
    this.rows.forEach((el, i) => {
      if (i < from || i >= to) { this.release(el); this.rows.delete(i); }
      else if (rebase) this.place(el, i, w.firstRow);
    });
    // no computador as células entram de uma vez: rolando rápido não sobram buracos
    if (initial || this.fluid) {
      const fragment = document.createDocumentFragment();
      for (let i = from; i < to; i++) this.mountCell(i, w.firstRow, fragment);
      this.inner.appendChild(fragment);
      return;
    }
    // O foco precisa existir já neste quadro; as demais células entram em pequenas tarefas.
    if (this.focus >= from && this.focus < to) this.mountCell(this.focus, w.firstRow);
    let next = from;
    const append = () => {
      if (generation !== this.drawGeneration) return;
      while (next < to && this.rows.has(next)) next++;
      if (next < to) this.mountCell(next++, w.firstRow);
      if (next < to) this.drawTimer = setTimeout(append, 4);
      else this.drawTimer = undefined;
    };
    this.drawTimer = setTimeout(append, 20);
  }

  private prefetchTimer: ReturnType<typeof setTimeout> | undefined;

  /** Depois que a rolagem assenta, pede ao agendador as capas da próxima fileira (e da seguinte). */
  private schedulePrefetch(to: number): void {
    if (!this.o.prefetchUrl) return;
    if (this.prefetchTimer) clearTimeout(this.prefetchTimer);
    this.prefetchTimer = setTimeout(() => {
      this.prefetchTimer = undefined;
      // A tela foi trocada (elemento removido) durante a espera: não pré-carrega capas de uma vista que já saiu.
      if (!this.el.isConnected) return;
      const urls: (string | null | undefined)[] = [];
      const end = Math.min(this.count, to + this.cols * PREFETCH_ROWS);
      for (let i = to; i < end; i++) {
        const item = this.get(i);
        if (item !== undefined) urls.push(this.o.prefetchUrl!(item));
      }
      if (urls.length) images.prefetch(urls);
    }, 400);
  }

  /** Cancela temporizadores pendentes (pré-carga de capas, desenho em pequenas tarefas e foco). */
  dispose(): void {
    if (this.prefetchTimer) clearTimeout(this.prefetchTimer);
    this.prefetchTimer = undefined;
    if (this.drawTimer) clearTimeout(this.drawTimer);
    this.drawTimer = undefined;
    this.drawGeneration++;
    if (this.focusTimer) clearTimeout(this.focusTimer);
    this.focusTimer = undefined;
  }

  /** Marca a vista como ativa (foco visível) ou inativa. */
  setActive(active: boolean): void {
    this.el.classList.toggle('active', active);
    this.bar.classList.toggle('active', active);
    if (!active) this.hidePos();
    this.draw();
    this.paintFocus(this.focus);
  }
}
