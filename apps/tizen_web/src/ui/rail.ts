/**
 * Faixa horizontal virtualizada (Início): só os cartões visíveis existem no DOM; ao mover o foco a
 * faixa desliza por `transform` (sem reflow). Células reaproveitadas.
 */

import { releaseImages } from './img';

export interface RailOptions<T> {
  cardW: number;
  cardH: number;
  gap: number;
  viewportW: number;
  render: (el: HTMLElement, item: T, index: number) => void;
  onHover?: (i: number) => void;
  onPick?: (i: number) => void;
}

export class HRail<T> {
  readonly el: HTMLElement;
  private track: HTMLElement;
  private items: T[] = [];
  private cells = new Map<number, HTMLElement>();
  private pool: HTMLElement[] = [];
  private focus = -1;
  private scrollX = 0;
  private active = false;
  private lastHover = -1;
  private from = -1;
  private to = -1;

  constructor(private readonly o: RailOptions<T>) {
    this.el = document.createElement('div');
    this.el.className = 'hrail';
    this.el.style.height = `${o.cardH + 24}px`;
    this.el.style.width = `${o.viewportW}px`;
    this.track = document.createElement('div');
    this.track.className = 'hrail-track';
    this.el.appendChild(this.track);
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
        e.preventDefault();
        this.scrollBy(((e as WheelEvent).deltaY > 0 ? 1 : -1) * this.step());
      },
      { passive: false },
    );
  }

  private step(): number {
    return this.o.cardW + this.o.gap;
  }

  private maxScroll(): number {
    return Math.max(0, this.items.length * this.step() - this.o.gap - this.o.viewportW);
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
      else if (right > this.scrollX + this.o.viewportW) this.scrollX = right - this.o.viewportW;
      this.scrollX = Math.max(0, Math.min(this.maxScroll(), this.scrollX));
    }
    this.draw();
    if (prev !== this.focus) this.paintOne(prev);
    this.paintOne(this.focus);
  }

  scrollBy(px: number): void {
    const s = Math.max(0, Math.min(this.maxScroll(), this.scrollX + px));
    if (s === this.scrollX) return;
    this.scrollX = s;
    this.draw();
  }

  setActive(on: boolean): void {
    this.active = on;
    this.paintOne(this.focus);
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
    this.track.style.transform = `translateX(${-this.scrollX}px)`;
    const from = Math.max(0, Math.floor(this.scrollX / step) - 1);
    const to = Math.min(this.items.length, Math.ceil((this.scrollX + this.o.viewportW) / step) + 1);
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
        c.style.width = `${this.o.cardW}px`;
        c.style.height = `${this.o.cardH}px`;
      }
      c.className = 'rcard focusable';
      c.setAttribute('data-i', String(i));
      c.style.left = `${i * step}px`;
      this.o.render(c, this.items[i], i);
      this.track.appendChild(c);
      this.cells.set(i, c);
      if (this.active && i === this.focus) c.classList.add('focus');
    }
  }
}
