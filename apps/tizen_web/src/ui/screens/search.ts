// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Busca global: campo <input> real no topo (o teclado físico digita direto; na TV, OK abre o IME),
 * teclado de tela como alternativa e resultados em grade de pôsteres. Busca com espera (debounce).
 */

import type { LogicalKey } from '../../input/keys';
import { usesSystemKeyboard } from '../../core/platform';
import { cancelDictation, dictate, voiceSupported } from '../../input/dictation';
import { withVoiceNotice } from '../voice-notice';
import { subscribeBootStages } from '../../core/boot-metrics';
import type { Item } from '../../types';
import { cardOfItem, fillCard, sizePosterCell, type CardData } from '../cards';
import { profileAccessKey, type Ctx } from '../ctx';
import { h } from '../dom';
import { emptyState } from '../empty';
import { loadingIndicator } from '../loading';
import type { ModalBase } from '../modal';
import { SearchField } from '../searchfield';
import { MainScreen } from '../shell';
import { getLang, tr } from '../strings';
import { moveInGrid, VirtualView } from '../virtual';
import { toggleWatched, watchToggleClick } from '../watched';
import { activateItem } from './home';

const LETTERS = 'abcdefghijklmnopqrstuvwxyz0123456789'.split('');
const KBD_COLS = 9;
const COLS = 6;
const CELL_W = 250;
const CELL_H = 424;

/** Chave da consulta: igual => não vale reexecutar a busca (mesmo texto e mesmo catálogo). */
export function searchKey(q: string, counts: { live: number; vod: number; series: number }): string {
  return `${q.trim().replace(/\s+/g, ' ')}|${counts.live}|${counts.vod}|${counts.series}`;
}

/** Espera (ms) após a última tecla antes de buscar: evita enfileirar buscas a cada letra. */
export const SEARCH_DEBOUNCE_MS = 180;

type Zone2 = 'field' | 'kbd' | 'mic' | 'results';

/** A busca mistura canais, filmes e séries: a legenda diz o que é cada um. */
export function searchCard(it: Item, card: CardData): CardData {
  const kind = tr(it.kind === 'live' ? 'kind.live' : it.kind === 'vod' ? 'kind.vod' : 'kind.series');
  return { ...card, sub: card.sub ? `${kind} · ${card.sub}` : kind };
}

export class SearchScreen extends MainScreen {
  private lastProfileKey: string | null = null;
  private lastQueryKey: string | null = null;
  private lastRenderKey: string | null = null;
  private zone2: Zone2 = 'field';
  private field: SearchField;
  private kbdBtn: HTMLElement;
  private micBtn: HTMLElement | null = null;
  private info: HTMLElement;
  private view: VirtualView<Item>;
  private results: Item[] = [];
  private unsubscribeLoading: (() => void) | undefined;
  private loadingNotice: HTMLElement;
  private empty: HTMLElement | null = null;

  constructor(ctx: Ctx) {
    super(ctx, 'search');
    this.field = new SearchField(
      tr('search.placeholder'),
      () => this.runSearch(),
      ctx.isLight() ? 320 : SEARCH_DEBOUNCE_MS,
      () => {
        this.enterContent();
        this.setZone2('field', false);
      },
      () => { this.info.textContent = ''; this.info.appendChild(loadingIndicator(tr('search.searching'), true)); },
    );
    this.kbdBtn = h('span', { class: 'chip focusable osk-open', text: '⌨ ' + tr('search.kbd') });
    this.kbdBtn.addEventListener('mouseenter', () => {
      this.enterContent();
      this.setZone2('kbd');
    });
    this.kbdBtn.addEventListener('click', () => this.openKeyboard());
    // microfone: só onde o casco tem reconhecedor (Android); na Samsung o microfone vem do teclado do sistema
    if (voiceSupported()) {
      const mic = h('span', { class: 'chip focusable', text: tr('voice.speak') });
      mic.addEventListener('mouseenter', () => {
        this.enterContent();
        this.setZone2('mic');
      });
      mic.addEventListener('click', () => this.speak());
      this.micBtn = mic;
    }
    this.info = h('div', { class: 'muted bar-count', text: tr('search.type_hint') });
    this.loadingNotice = h('div', { class: 'muted', text: tr('search.loading_catalog') });
    this.unsubscribeLoading = subscribeBootStages(stages => {
      this.loadingNotice.style.display = stages.some(s => s.id === 'catalog' && s.status === 'running') ? '' : 'none';
    });
    this.view = new VirtualView<Item>({
      prefetchUrl: it => it.kind === 'live' ? null : it.cover || it.logo,
      rowH: CELL_H,
      cellW: CELL_W,
      cols: COLS,
      viewportH: 848,
      cellClass: 'poster focusable',
      showPosition: true,
      render: (el, it, i) => {
        const size = sizePosterCell(el, this.view);
        if (!it) {
          el.textContent = '';
          return;
        }
        fillCard(el, searchCard(it, cardOfItem(it, this.ctx.resume)), size);
      },
      onHover: (i) => {
        this.enterContent();
        this.setZone2('results');
        this.view.setFocus(i, false);
      },
      onPick: (i) => {
        this.setZone2('results');
        this.view.setFocus(i, false);
        this.open(i);
      },
    });
    const bar = h('div', { class: 'search-bar big' }, this.field.el, this.kbdBtn, this.micBtn, this.info);
    watchToggleClick(this.view.el, (n) => this.view.indexOf(n), (i) => this.toggleAt(i));
    this.content.appendChild(bar);
    this.content.appendChild(this.loadingNotice);
    this.content.appendChild(this.view.el);
    this.showResults('');
    this.paint();
  }

  onShow(): void {
    super.onShow();
    // PC: o cursor já está no campo, dá para digitar sem apertar nada
    if (!usesSystemKeyboard() && this.zone === 'content') this.field.edit();
    const voiceQuery = this.ctx.takeVoiceQuery?.();
    if (voiceQuery) { this.setVoiceQuery(voiceQuery); return; }
    if (this.ctx.takeVoiceRequest?.()) this.speak();
  }

  onHide(): void {
    cancelDictation();
    this.field.stopEdit();
    this.unsubscribeLoading?.();
  }

  private paint(): void {
    const on = this.zone === 'content';
    this.field.setFocused(on && this.zone2 === 'field');
    this.kbdBtn.classList.toggle('focus', on && this.zone2 === 'kbd');
    this.micBtn?.classList.toggle('focus', on && this.zone2 === 'mic');
    this.view.setActive(on && this.zone2 === 'results');
  }

  protected zoneChanged(): void {
    this.paint();
  }

  private setZone2(z: Zone2, edit = true): void {
    if (this.zone2 === z) return;
    if (this.zone2 === 'field') this.field.stopEdit();
    this.zone2 = z;
    this.paint();
    if (z === 'field' && edit && !usesSystemKeyboard()) this.field.edit();
  }

  refresh(): void {
    this.runSearch();
  }

  private runSearch(): void {
    const q = this.field.value();
    const profileKey = profileAccessKey(this.ctx);
    const queryKey = searchKey(q, this.ctx.snap().counts);
    const renderKey = `${profileKey}|${queryKey}|${this.ctx.stateRevision()}|${this.ctx.isLight() ? 1 : 0}`;
    if (renderKey === this.lastRenderKey) {
      this.showResults(q);
      return;
    }
    const sameQuery = queryKey === this.lastQueryKey && profileKey === this.lastProfileKey;
    this.lastProfileKey = profileKey;
    this.lastQueryKey = queryKey;
    this.lastRenderKey = renderKey;
    const keep = this.view.focusIndex;
    this.results = q.trim() ? this.ctx.core.search(q, 200) : [];
    this.view.setData(this.results.length, (i) => this.results[i]);
    if (this.results.length) this.view.setFocus(sameQuery && keep >= 0 ? Math.min(keep, this.results.length - 1) : 0);
    this.showResults(q);
    this.paint();
  }

  /** Contagem no campo de cima; sem resultados (ou antes da busca), o aviso no lugar da grade. */
  private showResults(query: string): void {
    const found = this.results.length;
    this.info.textContent = found ? tr('search.results', found) : '';
    this.empty?.remove();
    this.empty = found ? null : emptyState(tr(query.trim() ? 'search.empty' : 'search.start_title'), tr(query.trim() ? 'search.empty_hint' : 'search.type_hint'));
    this.view.el.style.display = found ? '' : 'none';
    if (this.empty) this.content.appendChild(this.empty);
  }

  /** Letras do teclado físico fora do campo: caem no campo. */
  typeChar(ch: string): boolean {
    if (this.zone !== 'content') this.setZone('content');
    this.setZone2('field', false);
    this.field.setValue(this.field.value() + ch, true);
    this.field.edit();
    this.field.flush();
    return true;
  }

  /** Preenche o campo com texto reconhecido por voz e busca imediatamente. */
  setVoiceQuery(text: string): void {
    if (this.zone !== 'content') this.setZone('content');
    this.setZone2('field', false);
    this.field.setValue(text);
    if (this.results.length) this.setZone2('results');
  }

  /**
   * Busca por voz: aviso de privacidade na primeira vez, depois o reconhecedor do sistema; o texto entra no campo como
   * se tivesse sido digitado (mesmo caminho da busca).
   */
  speak(): void {
    if (!this.micBtn) return;
    this.field.stopEdit();
    withVoiceNotice(this.ctx.store, this.ctx.modal, () => {
      void dictate(getLang()).then((r) => {
        if (r.status === 'ok') {
          this.setVoiceQuery(r.text);
        } else if (r.status === 'denied') this.ctx.toast(tr('voice.denied'));
        else if (r.status === 'unavailable') this.ctx.toast(tr('voice.unavailable'));
        else if (r.status === 'error') this.ctx.toast(tr('voice.error'));
      });
    });
  }

  private toggleAt(i: number): void {
    const it = this.results[i];
    if (!it || it.kind === 'live') return;
    void toggleWatched(this.ctx, it).then(() => this.view.rerender(i)).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
  }

  private open(i: number): void {
    const it = this.results[i];
    if (it) activateItem(this.ctx, it);
  }

  /** Teclado de tela (D-pad / mouse): alternativa ao IME. */
  private openKeyboard(): void {
    this.field.stopEdit();
    const keys: { label: string; act: 'char' | 'space' | 'back' | 'clear' | 'done'; ch?: string }[] = [
      ...LETTERS.map((c) => ({ label: c, act: 'char' as const, ch: c })),
      { label: tr('search.space'), act: 'space' },
      { label: '⌫', act: 'back' },
      { label: tr('search.clear'), act: 'clear' },
      { label: tr('common.ok'), act: 'done' },
    ];
    let idx = 0;
    const box = h('div', { class: 'search-box' });
    const els = keys.map((k, i) => {
      const e = h('div', { class: 'key focusable' + (k.act === 'char' ? '' : ' wide'), text: k.label });
      e.addEventListener('mouseenter', () => {
        idx = i;
        paint();
      });
      e.addEventListener('click', () => {
        idx = i;
        press();
      });
      return e;
    });
    const showText = () => (box.textContent = this.field.value() || tr('search.placeholder'));
    const paint = () => els.forEach((e, i) => e.classList.toggle('focus', i === idx));
    const done = () => {
      this.ctx.modal.closeTop();
      this.field.flush();
      if (this.results.length) this.setZone2('results');
    };
    const press = () => {
      const k = keys[idx];
      const v = this.field.value();
      if (k.act === 'char') this.field.setValue(v + k.ch, true);
      else if (k.act === 'space' && v && !v.endsWith(' ')) this.field.setValue(v + ' ', true);
      else if (k.act === 'back') this.field.setValue(v.slice(0, -1), true);
      else if (k.act === 'clear') this.field.setValue('', true);
      else if (k.act === 'done') return done();
      showText();
      this.field.flush();
    };
    const kbd = h('div', { class: 'kbd' }, ...els);
    showText();
    paint();
    const modal: ModalBase = {
      el: h('div', { class: 'modal' }, h('h2', { text: tr('search.kbd') }), box, kbd),
      onKey: (k) => {
        const n = keys.length;
        switch (k) {
          case 'left':
            idx = Math.max(0, idx - 1);
            break;
          case 'right':
            idx = Math.min(n - 1, idx + 1);
            break;
          case 'up':
            idx = Math.max(0, idx - KBD_COLS);
            break;
          case 'down':
            idx = Math.min(n - 1, idx + KBD_COLS);
            break;
          case 'ok':
            press();
            return true;
          case 'back':
            done();
            return true;
          default:
            return true;
        }
        paint();
        return true;
      },
    };
    this.ctx.modal.show(modal);
  }

  protected contentKey(k: LogicalKey): boolean {
    const f = this.field;
    switch (this.zone2) {
      case 'field':
        switch (k) {
          case 'ok':
            if (f.editing) {
              f.stopEdit();
              f.flush();
              if (this.results.length) this.setZone2('results');
            } else f.edit();
            return true;
          case 'down':
            f.stopEdit();
            f.flush();
            if (this.results.length) this.setZone2('results');
            return true;
          case 'right':
            this.setZone2('kbd');
            return true;
          case 'back':
            if (f.editing) {
              f.stopEdit();
              return true;
            }
            return false;
          case 'up':
            f.stopEdit();
            return true;
          default:
            return false;
        }
      case 'kbd':
        switch (k) {
          case 'ok':
            this.openKeyboard();
            return true;
          case 'left':
            this.setZone2('field', false);
            return true;
          case 'right':
            if (this.micBtn) this.setZone2('mic');
            return true;
          case 'down':
            if (this.results.length) this.setZone2('results');
            return true;
          default:
            return k !== 'back';
        }
      case 'mic':
        switch (k) {
          case 'ok':
            this.speak();
            return true;
          case 'left':
            this.setZone2('kbd');
            return true;
          case 'down':
            if (this.results.length) this.setZone2('results');
            return true;
          default:
            return k !== 'back';
        }
      default: {
        const v = this.view;
        switch (k) {
          case 'up':
          case 'down':
          case 'left':
          case 'right': {
            const n = moveInGrid(v.focusIndex, k, v.columns, v.itemCount);
            if (n === null) {
              if (k === 'up') this.setZone2('field');
              else if (k === 'left') return false;
              return true;
            }
            v.setFocus(n);
            return true;
          }
          case 'ok':
            this.open(v.focusIndex);
            return true;
          case 'yellow':
            this.toggleAt(v.focusIndex);
            return true;
          case 'blue':
            return true;
          default:
            return false;
        }
      }
    }
  }
}
