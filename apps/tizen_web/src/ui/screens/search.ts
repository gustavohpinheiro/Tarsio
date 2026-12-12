/** Busca com teclado de tela (D-pad) e resultados em tempo real; teclado físico também funciona. */

import type { LogicalKey } from '../../input/keys';
import { isDigit } from '../../input/keys';
import type { Item } from '../../types';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { VirtualView } from '../virtual';
import { activateItem } from './home';

const LETTERS = 'abcdefghijklmnopqrstuvwxyz0123456789'.split('');
const COLS = 9;
const KIND_LABEL: Record<string, string> = { live: 'nav.live', vod: 'nav.movies', series: 'nav.series', episode: 'nav.series' };

type KeyDef = { label: string; action: 'char' | 'space' | 'back' | 'clear'; ch?: string; wide?: boolean };

const KEYS: KeyDef[] = [
  ...LETTERS.map((c) => ({ label: c, action: 'char' as const, ch: c })),
  { label: 'space', action: 'space', wide: true },
  { label: '⌫', action: 'back', wide: true },
  { label: 'clear', action: 'clear', wide: true },
];

/** Chave da consulta: igual => não vale reexecutar a busca (mesmo texto e mesmo catálogo). */
export function searchKey(q: string, counts: { live: number; vod: number; series: number }): string {
  return `${q.trim().replace(/\s+/g, ' ')}|${counts.live}|${counts.vod}|${counts.series}`;
}

/** Espera (ms) após a última tecla antes de buscar: evita enfileirar buscas a cada letra. */
export const SEARCH_DEBOUNCE_MS = 180;

export class SearchScreen extends MainScreen {
  private lastKey: string | null = null;
  private q = '';
  private zone2: 'kbd' | 'results' = 'kbd';
  private kIdx = 0;
  private keyEls: HTMLElement[] = [];
  private box: HTMLElement;
  private info: HTMLElement;
  private view: VirtualView<Item>;
  private results: Item[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(ctx: Ctx) {
    super(ctx, 'search');
    this.box = h('div', { class: 'search-box' });
    this.info = h('div', { class: 'muted', style: { margin: '14px 4px', fontSize: '24px' } });
    const kbd = h('div', { class: 'kbd' });
    KEYS.forEach((k) => {
      const label = k.action === 'space' ? tr('search.space') : k.action === 'clear' ? tr('search.clear') : k.label;
      const el = h('div', { class: 'key focusable' + (k.wide ? ' wide' : ''), text: label });
      this.keyEls.push(el);
      kbd.appendChild(el);
    });
    this.view = new VirtualView<Item>({
      rowH: 70,
      viewportH: 780,
      render: (el, it) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!it) return;
        el.appendChild(h('span', { class: 'num', text: it.n ? String(it.n) : '' }));
        el.appendChild(h('span', { class: 'name ell', text: it.name }));
        el.appendChild(h('span', { class: 'sub', text: tr(KIND_LABEL[it.kind] ?? 'nav.live') }));
      },
    });
    const left = h('div', { style: { width: '740px' } }, this.box, kbd, this.info);
    const right = h('div', { class: 'col', style: { flex: '1', marginLeft: '36px', height: '800px' } }, this.view.el);
    this.content.appendChild(h('div', { class: 'cols' }, left, right));
    this.paintKbd();
    this.update();
  }

  private paintKbd(): void {
    this.keyEls.forEach((el, i) => el.classList.toggle('focus', this.zone === 'content' && this.zone2 === 'kbd' && i === this.kIdx));
    this.view.setActive(this.zone === 'content' && this.zone2 === 'results');
  }

  protected zoneChanged(): void {
    this.paintKbd();
  }

  refresh(): void {
    this.runSearch();
  }

  private update(): void {
    clear(this.box);
    this.box.appendChild(h('span', { text: this.q || '' }));
    if (!this.q) this.box.appendChild(h('span', { class: 'muted', text: tr('search.placeholder') }));
    if (this.timer) clearTimeout(this.timer);
    this.timer = setTimeout(() => this.runSearch(), SEARCH_DEBOUNCE_MS);
  }

  private runSearch(): void {
    const key = searchKey(this.q, this.ctx.snap().counts);
    if (key === this.lastKey) return; // consulta e catálogo iguais: nada a refazer
    this.lastKey = key;
    this.results = this.q.trim() ? this.ctx.core.search(this.q, 80) : [];
    this.view.setData(this.results.length, (i) => this.results[i]);
    this.view.setFocus(0);
    this.info.textContent = this.q.trim() ? (this.results.length ? tr('search.results', this.results.length) : tr('search.empty')) : '';
    this.view.setActive(this.zone === 'content' && this.zone2 === 'results');
  }

  /** Digitação pelo teclado físico (letras) vinda da App. */
  typeChar(ch: string): boolean {
    if (this.zone !== 'content') return false;
    this.q += ch.toLowerCase();
    this.update();
    return true;
  }

  private press(k: KeyDef): void {
    if (k.action === 'char') this.q += k.ch;
    else if (k.action === 'space' && this.q && !this.q.endsWith(' ')) this.q += ' ';
    else if (k.action === 'back') this.q = this.q.slice(0, -1);
    else if (k.action === 'clear') this.q = '';
    this.update();
  }

  protected contentKey(k: LogicalKey): boolean {
    if (this.zone2 === 'results') {
      const v = this.view;
      if (k === 'up') {
        if (v.focusIndex <= 0) {
          this.zone2 = 'kbd';
          this.paintKbd();
        } else v.setFocus(v.focusIndex - 1);
        return true;
      }
      if (k === 'down') {
        v.setFocus(v.focusIndex + 1);
        return true;
      }
      if (k === 'left') {
        this.zone2 = 'kbd';
        this.paintKbd();
        return true;
      }
      if (k === 'ok') {
        const it = this.results[v.focusIndex];
        if (it) activateItem(this.ctx, it);
        return true;
      }
      return false;
    }
    if (isDigit(k)) {
      this.q += k;
      this.update();
      return true;
    }
    if (k === 'play_pause') {
      this.press(KEYS[LETTERS.length]);
      return true;
    }
    const n = KEYS.length;
    const rowsOf = (i: number) => (i < LETTERS.length ? Math.floor(i / COLS) : 4);
    switch (k) {
      case 'left':
        if (this.kIdx >= LETTERS.length) {
          if (this.kIdx === LETTERS.length) return false;
          this.kIdx -= 1;
        } else if (this.kIdx % COLS === 0) return false;
        else this.kIdx -= 1;
        break;
      case 'right':
        if (this.kIdx >= LETTERS.length) {
          if (this.kIdx < n - 1) this.kIdx += 1;
          else if (this.results.length) this.zone2 = 'results';
        } else if (this.kIdx % COLS === COLS - 1 || this.kIdx + 1 >= LETTERS.length) {
          if (this.results.length) this.zone2 = 'results';
        } else this.kIdx += 1;
        break;
      case 'up':
        if (this.kIdx >= LETTERS.length) this.kIdx = Math.min(LETTERS.length - 1, 27 + (this.kIdx - LETTERS.length) * 3);
        else if (rowsOf(this.kIdx) > 0) this.kIdx -= COLS;
        break;
      case 'down':
        if (this.kIdx < LETTERS.length) {
          const nxt = this.kIdx + COLS;
          this.kIdx = nxt < LETTERS.length ? nxt : LETTERS.length + Math.min(2, Math.floor((this.kIdx % COLS) / 3));
        }
        break;
      case 'ok':
        this.press(KEYS[this.kIdx]);
        return true;
      case 'blue':
        if (this.results.length) this.zone2 = 'results';
        break;
      default:
        return false;
    }
    this.paintKbd();
    return true;
  }
}
