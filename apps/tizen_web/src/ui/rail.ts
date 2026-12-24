// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Faixa horizontal virtualizada (Início): só os cartões visíveis existem no DOM; ao mover o foco a
 * faixa desliza por `transform` (sem reflow). Células reaproveitadas.
 */

import { isDesktopUi } from './desktopmode';
import { dragScroll } from './drag';
import { isFluidUi, isTouchUi } from './touch';
import { releaseImages } from './img';
import { profile } from './perfstate';

export interface RailOptions<T> {
  cardW: number;
  cardH: number;
  gap: number;
  viewportW: number;
  render: (el: HTMLElement, item: T, index: number) => void;
  onHover?: (i: number) => void;
  onPick?: (i: number) => void;
}

export interface RailIndicator {
  visible: boolean;
  thumbW: number;
  thumbX: number;
  progress: number;
}

/** Calcula largura e deslocamento do indicador fino abaixo de uma fileira horizontal. */
export function computeRailIndicator(
  scrollX: number,
  cardW: number,
  gap: number,
  viewportW: number,
  count: number,
): RailIndicator {
  if (count <= 0 || viewportW <= 0 || cardW <= 0) {
    return { visible: false, thumbW: 0, thumbX: 0, progress: 0 };
  }
  const step = cardW + gap;
  const contentW = count * step - gap;
  if (contentW <= viewportW) {
    return { visible: false, thumbW: viewportW, thumbX: 0, progress: 0 };
  }
  const maxScroll = contentW - viewportW;
  const thumbW = Math.max(36, Math.min(viewportW, Math.round(viewportW * (viewportW / contentW))));
  const progress = maxScroll > 0 ? Math.max(0, Math.min(1, scrollX / maxScroll)) : 0;
  const thumbX = Math.round(progress * Math.max(0, viewportW - thumbW));
  return { visible: true, thumbW, thumbX, progress };
}

export class HRail<T> {
  readonly el: HTMLElement;
  private track: HTMLElement;
  private bar: HTMLElement;
  private thumb: HTMLElement;
  private lastThumbW = -1;
  private lastThumbX = -1;
  private items: T[] = [];
  private cells = new Map<number, HTMLElement>();
  private pool: HTMLElement[] = [];
  private focus = -1;
  private scrollX = 0;
  private trackTransform = '';
  private active = false;
  private lastHover = -1;
  private from = -1;
  private to = -1;
  private viewportW: number;
  private arrows: HTMLElement[] = [];

  constructor(private readonly o: RailOptions<T>) {
    this.el = document.createElement('div');
    this.el.className = 'hrail';
    this.el.style.height = `${o.cardH + 28}px`;
    this.viewportW = o.viewportW;
    if (!isFluidUi()) this.el.style.width = `${o.viewportW}px`;
    this.track = document.createElement('div');
    this.track.className = 'hrail-track';
    this.el.appendChild(this.track);
    this.bar = document.createElement('div');
    this.bar.className = 'hrail-bar';
    this.bar.style.display = 'none';
    this.thumb = document.createElement('div');
    this.thumb.className = 'hrail-thumb';
    this.bar.appendChild(this.thumb);
    this.el.appendChild(this.bar);
    this.track.addEventListener('mouseover', (e) => {
      const i = this.indexOf(e.target as Node);
      if (i >= 0 && i !== this.lastHover) {
        this.lastHover = i;
        o.onHover?.(i);
      }
    });
    this.track.addEventListener('click', (e) => {
      const i = this.indexOf(e.target as Node);
      if (i >= 0) o.onPick?.(i);
    });
    this.el.addEventListener(
      'wheel',
      (e) => {
        if (this.maxScroll() <= 0) return;
        const { deltaX, deltaY, shiftKey } = e as WheelEvent;
        // no computador a roda rola a página; a fileira anda com Shift ou com a rolagem horizontal
        if (isDesktopUi() && !shiftKey && Math.abs(deltaY) >= Math.abs(deltaX)) return;
        e.preventDefault();
        this.scrollBy(((deltaY || deltaX) > 0 ? 1 : -1) * this.step());
      },
      { passive: false },
    );
    if (isTouchUi()) dragScroll(this.el, 'x', { move: (delta) => this.scrollBy(delta) });
    if (isDesktopUi()) this.addArrows();
    if (isFluidUi()) this.followWidth();
  }

  private addArrows(): void {
    this.arrows = [-1, 1].map((dir) => {
      const arrow = document.createElement('button');
      arrow.type = 'button';
      arrow.className = dir < 0 ? 'hrail-arrow prev' : 'hrail-arrow next';
      arrow.tabIndex = -1;
      arrow.addEventListener('click', (e) => {
        e.stopPropagation();
        this.scrollBy(dir * Math.max(this.step(), this.viewportW - this.step()));
      });
      this.el.appendChild(arrow);
      return arrow;
    });
  }

  private followWidth(): void {
    if (typeof ResizeObserver === 'undefined') return;
    new ResizeObserver(() => {
      const width = this.el.clientWidth;
      if (!width || width === this.viewportW) return;
      this.viewportW = width;
      this.scrollX = Math.min(this.scrollX, this.maxScroll());
      this.from = this.to = -1;
      this.updateBarSize();
      this.draw();
    }).observe(this.el);
  }

  private paintArrows(): void {
    if (!this.arrows.length) return;
    this.arrows[0].style.display = this.scrollX > 0 ? '' : 'none';
    this.arrows[1].style.display = this.scrollX < this.maxScroll() - 1 ? '' : 'none';
  }

  private step(): number {
    return this.o.cardW + this.o.gap;
  }

  private maxScroll(): number {
    return Math.max(0, this.items.length * this.step() - this.o.gap - this.viewportW);
  }

  indexOf(node: Node | null): number {
    let n: Node | null = node;
    while (n && n.parentNode !== this.track) n = n.parentNode;
    if (!n) return -1;
    const v = (n as HTMLElement).getAttribute('data-i');
    return v === null ? -1 : Number(v);
  }

  get length(): number {
    return this.items.length;
  }

  get focusIndex(): number {
    return this.focus;
  }

  setItems(items: T[]): void {
    this.items = items;
    this.cells.forEach((c) => this.release(c));
    this.cells.clear();
    this.from = this.to = -1;
    this.lastHover = -1;
    this.focus = Math.min(this.focus, items.length - 1);
    this.scrollX = Math.min(this.scrollX, this.maxScroll());
    this.updateBarSize();
    this.draw();
  }

  private release(c: HTMLElement): void {
    releaseImages(c);
    c.remove();
    if (this.pool.length < 30) this.pool.push(c);
  }

  setFocus(i: number, scroll = true): void {
    if (this.items.length === 0) {
      this.focus = -1;
      return;
    }
    const prev = this.focus;
    this.focus = Math.max(0, Math.min(this.items.length - 1, i));
    if (scroll) {
      const left = this.focus * this.step();
      const right = left + this.o.cardW;
      if (left < this.scrollX) this.scrollX = left;
      else if (right > this.scrollX + this.viewportW) this.scrollX = right - this.viewportW;
      this.scrollX = Math.max(0, Math.min(this.maxScroll(), this.scrollX));
    }
    this.draw();
    if (prev !== this.focus) this.paintOne(prev);
    this.paintOne(this.focus);
  }

  scrollBy(px: number): boolean {
    const s = Math.max(0, Math.min(this.maxScroll(), this.scrollX + px));
    if (s === this.scrollX) return false;
    this.scrollX = s;
    this.draw();
    return true;
  }

  setActive(on: boolean): void {
    this.active = on;
    this.bar.classList.toggle('active', on);
    this.paintOne(this.focus);
  }

  private updateBarSize(): void {
    const m = computeRailIndicator(this.scrollX, this.o.cardW, this.o.gap, this.viewportW, this.items.length);
    this.bar.style.display = m.visible ? '' : 'none';
    if (m.visible && m.thumbW !== this.lastThumbW) {
      this.lastThumbW = m.thumbW;
      this.thumb.style.width = `${m.thumbW}px`;
    }
    if (m.visible && m.thumbX !== this.lastThumbX) {
      this.lastThumbX = m.thumbX;
      this.thumb.style.transform = `translateX(${m.thumbX}px)`;
    }
  }

  private updateBarPos(): void {
    const m = computeRailIndicator(this.scrollX, this.o.cardW, this.o.gap, this.viewportW, this.items.length);
    if (!m.visible) return;
    if (m.thumbX !== this.lastThumbX) {
      this.lastThumbX = m.thumbX;
      this.thumb.style.transform = `translateX(${m.thumbX}px)`;
    }
  }

  private paintOne(i: number): void {
    const c = this.cells.get(i);
    if (c) c.classList.toggle('focus', this.active && i === this.focus);
  }

  /** Quantos cartões estão no DOM. */
  domCount(): number {
    return this.cells.size;
  }

  private draw(): void {
    const step = this.step();
    const transform = `translateX(${-this.scrollX}px)`;
    if (transform !== this.trackTransform) { this.trackTransform = transform; this.track.style.transform = transform; }
    this.updateBarPos();
    this.paintArrows();
    const overscan = profile().light ? 0 : 1;
    const from = Math.max(0, Math.floor(this.scrollX / step) - overscan);
    const to = Math.min(this.items.length, Math.ceil((this.scrollX + this.viewportW) / step) + overscan);
    if (from === this.from && to === this.to) return;
    this.from = from;
    this.to = to;
    this.cells.forEach((c, i) => {
      if (i < from || i >= to) {
        this.release(c);
        this.cells.delete(i);
      }
    });
    for (let i = from; i < to; i++) {
      if (this.cells.has(i)) continue;
      let c = this.pool.pop();
      if (!c) {
        c = document.createElement('div');
        c.style.position = 'absolute';
        c.style.top = '8px';
        c.style.left = '0';
        c.style.width = `${this.o.cardW}px`;
        c.style.height = `${this.o.cardH}px`;
      }
      c.className = 'rcard focusable';
      c.setAttribute('data-i', String(i));
      c.style.transform = `translateX(${i * step}px)`;
      this.o.render(c, this.items[i], i);
      this.track.appendChild(c);
      this.cells.set(i, c);
      if (this.active && i === this.focus) c.classList.add('focus');
    }
  }
}
