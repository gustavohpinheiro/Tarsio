// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Assistidos: filmes concluídos e séries com episódios vistos, do mais recente ao mais antigo. */

import { parseQuality } from '../../core/quality';
import type { LogicalKey } from '../../input/keys';
import type { Item } from '../../types';
import { cardOfItem, fillCard } from '../cards';
import type { Ctx } from '../ctx';
import { h, ICONS } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { moveInGrid, VirtualView } from '../virtual';
import { unmarkWatched, watchedScreenItems, watchToggleClick } from '../watched';
import { activateItem } from './home';

const COLS = 6;
const CELL_W = 250;
const CELL_H = 424;

export class WatchedScreen extends MainScreen {
  private list: Item[] = [];
  private grid: VirtualView<Item>;
  private empty: HTMLElement;
  private hint: HTMLElement;
  private sig = '';

  constructor(ctx: Ctx) {
    super(ctx, 'watched');
    this.grid = new VirtualView<Item>({
      prefetchUrl: it => it.kind === 'live' ? null : it.cover || it.logo,
      rowH: CELL_H,
      cellW: CELL_W,
      cols: COLS,
      viewportH: 848,
      cellClass: 'poster focusable',
      showPosition: true,
      render: (el, it, i) => {
        el.style.width = `${CELL_W - 24}px`;
        el.style.height = `${CELL_H - 16}px`;
        if (!it) {
          el.textContent = '';
          return;
        }
        fillCard(el, cardOfItem(it, this.ctx.resume), { w: CELL_W - 24, imgH: 336 });
      },
      onHover: (i) => {
        this.enterContent();
        this.grid.setFocus(i, false);
      },
      onPick: (i) => {
        this.grid.setFocus(i, false);
        this.openAt(i);
      },
    });
    watchToggleClick(this.grid.el, (n) => this.grid.indexOf(n), (i) => this.unmarkAt(i));
    this.empty = h(
      'div',
      { class: 'empty-state' },
      h('div', { class: 'empty-art', html: ICONS.watched }),
      h('p', { text: tr('watched.empty') }),
    );
    this.hint = h('div', { class: 'muted hint-line', text: tr('watched.hint') });
    this.content.appendChild(h('h1', { text: tr('watched.title') }));
    this.content.appendChild(this.grid.el);
    this.content.appendChild(this.empty);
    this.content.appendChild(this.hint);
    this.build();
  }

  refresh(): void {
    const c = this.ctx.snap().counts;
    const sig = `${this.ctx.stateRevision()}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    if (sig === this.sig) return;
    this.build();
  }

  private build(): void {
    const c = this.ctx.snap().counts;
    this.sig = `${this.ctx.stateRevision()}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    const keep = this.grid.focusIndex;
    this.list = watchedScreenItems(this.ctx);
    this.grid.setData(this.list.length, (i) => this.list[i]);
    if (this.list.length > 0) this.grid.setFocus(Math.max(0, Math.min(keep, this.list.length - 1)));
    this.empty.style.display = this.list.length ? 'none' : 'flex';
    this.grid.el.style.display = this.list.length ? '' : 'none';
    this.hint.style.display = this.list.length ? '' : 'none';
    this.grid.setActive(this.zone === 'content');
    this.settleFocus();
  }

  protected zoneChanged(): void {
    this.grid.setActive(this.zone === 'content');
  }

  private openAt(i: number): void {
    const it = this.list[i];
    if (it) activateItem(this.ctx, it);
  }

  private unmarkAt(i: number): void {
    const it = this.list[i];
    if (!it) return;
    const title = parseQuality(it.name, it.cat).title;
    const profile = this.ctx.resume.activeProfile();
    const msg =
      it.kind === 'series'
        ? tr('watched.confirm_unmark_series', title)
        : tr('watched.confirm_unmark_movie', title);
    this.ctx.modal.confirm(
      msg,
      () => {
        if (this.ctx.resume.activeProfile() !== profile) return;
        void unmarkWatched(this.ctx, it).then(() => this.build()).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
      },
      tr('watched.unmark_btn'),
    );
  }

  protected contentKey(k: LogicalKey): boolean {
    const g = this.grid;
    switch (k) {
      case 'up':
      case 'down':
      case 'left':
      case 'right': {
        const n = moveInGrid(g.focusIndex, k, COLS, g.itemCount);
        if (n === null) return k !== 'left';
        g.setFocus(n);
        return true;
      }
      case 'ch_up':
      case 'ch_down':
        g.setFocus(g.focusIndex + (k === 'ch_up' ? -COLS * 2 : COLS * 2));
        return true;
      case 'ok':
        this.openAt(g.focusIndex);
        return true;
      case 'yellow':
      case 'red':
        this.unmarkAt(g.focusIndex);
        return true;
      default:
        return false;
    }
  }
}
