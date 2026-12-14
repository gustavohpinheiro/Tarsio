/** Favoritos de todos os tipos em grade única de cartões; OK abre detalhes/canal e Vermelho remove. */

import type { LogicalKey } from '../../input/keys';
import type { Item } from '../../types';
import { cardOfItem, fillCard } from '../cards';
import type { Ctx } from '../ctx';
import { h, ICONS } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { moveInGrid, VirtualView } from '../virtual';
import { toggleWatched, watchToggleClick } from '../watched';
import { activateItem } from './home';

const COLS = 6;
const CELL_W = 250;
const CELL_H = 424;

export class FavoritesScreen extends MainScreen {
  private favs: Item[] = [];
  private grid: VirtualView<Item>;
  private empty: HTMLElement;
  private hint: HTMLElement;
  private sig = '';

  constructor(ctx: Ctx) {
    super(ctx, 'favorites');
    this.grid = new VirtualView<Item>({
      rowH: CELL_H,
      cellW: CELL_W,
      cols: COLS,
      viewportH: 848,
      cellClass: 'poster focusable',
      focusRerender: true,
      showPosition: true,
      render: (el, it, i) => {
        el.style.width = `${CELL_W - 24}px`;
        el.style.height = `${CELL_H - 16}px`;
        if (!it) {
          el.textContent = '';
          return;
        }
        const light = this.ctx.isLight() && !(i === this.grid?.focusIndex && this.zone === 'content');
        fillCard(el, cardOfItem(it, this.ctx.resume), { w: CELL_W - 24, imgH: 336, light });
      },
      onHover: (i) => {
        this.enterContent();
        this.grid.setFocus(i, false);
      },
      onPick: (i) => {
        this.grid.setFocus(i, false);
        const it = this.favs[i];
        if (it) activateItem(this.ctx, it);
      },
    });
    watchToggleClick(this.grid.el, (n) => this.grid.indexOf(n), (i) => this.toggleAt(i));
    this.empty = h(
      'div',
      { class: 'empty-state' },
      h('div', { class: 'empty-art', html: ICONS.favorites }),
      h('p', { text: tr('favorites.empty') }),
    );
    this.hint = h('div', { class: 'muted hint-line', text: tr('favorites.hint') });
    this.content.appendChild(h('h1', { text: tr('nav.favorites') }));
    this.content.appendChild(this.grid.el);
    this.content.appendChild(this.empty);
    this.content.appendChild(this.hint);
    this.build();
  }

  private build(): void {
    const c = this.ctx.snap().counts;
    this.sig = `${this.ctx.stateRevision()}|${c.live}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    const keep = this.grid.focusIndex;
    this.favs = this.ctx.core.favorites(5000);
    this.grid.setData(this.favs.length, (i) => this.favs[i]);
    if (this.favs.length > 0) this.grid.setFocus(Math.max(0, Math.min(keep, this.favs.length - 1)));
    this.empty.style.display = this.favs.length ? 'none' : 'flex';
    this.grid.el.style.display = this.favs.length ? '' : 'none';
    this.hint.style.display = this.favs.length ? '' : 'none';
    this.grid.setActive(this.zone === 'content');
    this.settleFocus();
  }

  refresh(): void {
    const c = this.ctx.snap().counts;
    const sig = `${this.ctx.stateRevision()}|${c.live}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    if (sig === this.sig) return;
    this.build();
  }

  protected zoneChanged(): void {
    this.grid.setActive(this.zone === 'content');
    if (this.ctx.isLight()) this.grid.rerender(this.grid.focusIndex);
  }

  private toggleAt(i: number): void {
    const it = this.favs[i];
    if (!it || it.kind === 'live') return;
    toggleWatched(this.ctx, it);
    this.grid.rerender(i);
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
      case 'ok': {
        const it = this.favs[g.focusIndex];
        if (it) activateItem(this.ctx, it);
        return true;
      }
      case 'yellow':
        this.toggleAt(g.focusIndex);
        return true;
      case 'red': {
        const it = this.favs[g.focusIndex];
        if (!it) return true;
        this.ctx.core.raw.toggle_favorite(it.id);
        this.ctx.persistUser();
        this.ctx.toast(tr('toast.fav_off'));
        this.build();
        return true;
      }
      default:
        return false;
    }
  }
}
