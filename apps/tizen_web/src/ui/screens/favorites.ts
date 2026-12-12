/** Favoritos de todos os tipos numa lista única; vermelho remove. */

import type { LogicalKey } from '../../input/keys';
import type { Item } from '../../types';
import type { Ctx } from '../ctx';
import { h } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { VirtualView } from '../virtual';
import { activateItem } from './home';

const KIND_LABEL: Record<string, string> = { live: 'nav.live', vod: 'nav.movies', series: 'nav.series', episode: 'nav.series' };

export class FavoritesScreen extends MainScreen {
  private favs: Item[] = [];
  private view: VirtualView<Item>;
  private empty: HTMLElement;

  constructor(ctx: Ctx) {
    super(ctx, 'favorites');
    this.view = new VirtualView<Item>({
      rowH: 76,
      viewportH: 860,
      render: (el, it) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!it) return;
        el.appendChild(h('span', { class: 'num', text: it.n ? String(it.n) : '' }));
        el.appendChild(h('span', { class: 'name ell', text: (this.ctx.resume.isWatched(it.id) && it.kind !== 'live' ? '✓ ' : '') + it.name }));
        el.appendChild(h('span', { class: 'sub', text: tr(KIND_LABEL[it.kind] ?? 'nav.live') }));
      },
      onHover: (i) => {
        this.enterContent();
        this.view.setFocus(i, false);
      },
      onPick: (i) => {
        this.view.setFocus(i, false);
        const it = this.favs[i];
        if (it) activateItem(this.ctx, it);
      },
    });
    this.empty = h('div', { class: 'muted', style: { fontSize: '28px' }, text: tr('common.none') });
    this.content.appendChild(h('h1', { text: tr('nav.favorites') }));
    this.content.appendChild(this.view.el);
    this.content.appendChild(this.empty);
    this.build();
  }

  private build(): void {
    this.favs = this.ctx.core.favorites(5000);
    this.view.setData(this.favs.length, (i) => this.favs[i]);
    this.view.setFocus(0);
    this.empty.style.display = this.favs.length ? 'none' : 'block';
    this.view.setActive(this.zone === 'content');
    this.settleFocus();
  }

  refresh(): void {
    this.build();
  }

  protected zoneChanged(): void {
    this.view.setActive(this.zone === 'content');
  }

  protected contentKey(k: LogicalKey): boolean {
    const v = this.view;
    switch (k) {
      case 'up':
        v.setFocus(v.focusIndex - 1);
        return true;
      case 'down':
        v.setFocus(v.focusIndex + 1);
        return true;
      case 'ok': {
        const it = this.favs[v.focusIndex];
        if (it) activateItem(this.ctx, it);
        return true;
      }
      case 'red': {
        const it = this.favs[v.focusIndex];
        if (!it) return true;
        this.ctx.core.raw.toggle_favorite(it.id);
        this.ctx.persistUser();
        this.ctx.toast(tr('toast.fav_off'));
        const keep = v.focusIndex;
        this.build();
        v.setFocus(Math.min(keep, this.favs.length - 1));
        return true;
      }
      default:
        return false;
    }
  }
}
