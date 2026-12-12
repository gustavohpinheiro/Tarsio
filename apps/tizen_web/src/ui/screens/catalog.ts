/** Filmes e Séries: categorias à esquerda e grade de pôsteres virtualizada. */

import type { LogicalKey } from '../../input/keys';
import { moveInGrid, PageCache, VirtualView } from '../virtual';
import type { Item, Kind } from '../../types';
import type { Ctx } from '../ctx';
import { h } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';

const FAV = '__fav';
const COLS = 4;
const CELL_W = 290;
const CELL_H = 430;

interface CatRow {
  id: string;
  name: string;
  count?: number;
  locked?: boolean;
}

export class CatalogScreen extends MainScreen {
  private cats: CatRow[] = [];
  private catView: VirtualView<CatRow>;
  private grid: VirtualView<Item>;
  private cache: PageCache<Item> | null = null;
  private sub: 'cats' | 'grid' = 'grid';
  private catId = '';

  constructor(
    ctx: Ctx,
    private readonly kind: Extract<Kind, 'vod' | 'series'>,
  ) {
    super(ctx, kind === 'vod' ? 'movies' : 'series');
    const withLogos = ctx.snap().settings.logos;
    this.catView = new VirtualView<CatRow>({
      rowH: 64,
      viewportH: 880,
      render: (el, c) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!c) return;
        el.appendChild(h('span', { class: 'name ell', text: c.name }));
        if (c.locked) el.appendChild(h('span', { class: 'badge tag-locked', text: '🔒' }));
        else if (c.count !== undefined) el.appendChild(h('span', { class: 'sub', text: String(c.count) }));
      },
    });
    this.grid = new VirtualView<Item>({
      rowH: CELL_H,
      cellW: CELL_W,
      cols: COLS,
      viewportH: 900,
      cellClass: 'poster focusable',
      render: (el, it) => {
        el.textContent = '';
        el.style.width = `${CELL_W - 24}px`;
        el.style.height = `${CELL_H - 16}px`;
        if (!it) return;
        const img = h('div', { class: 'img' });
        if (it.cover && withLogos) img.style.backgroundImage = `url("${it.cover.replace(/"/g, '%22')}")`;
        else img.textContent = it.name;
        el.appendChild(img);
        el.appendChild(h('div', { class: 'cap ell', text: (it.fav ? '★ ' : '') + it.name }));
        if (it.pos && it.dur) el.appendChild(h('div', { class: 'pbar mini-progress' }, h('i', { style: { width: `${Math.min(100, (it.pos / it.dur) * 100)}%` } })));
      },
    });
    const left = h('div', { class: 'col', style: { width: '340px' } }, h('div', { class: 'col-title', text: tr(kind === 'vod' ? 'nav.movies' : 'nav.series') }), this.catView.el);
    const right = h('div', { class: 'col', style: { flex: '1', padding: '12px 0' } }, this.grid.el);
    this.content.appendChild(h('div', { class: 'cols' }, left, right));
    this.build();
  }

  refresh(): void {
    this.build();
  }

  private build(): void {
    const infos = this.ctx.core.categories(this.kind);
    this.cats = [
      { id: '', name: tr('common.all') },
      { id: FAV, name: tr('live.favorites_cat') },
      ...infos.map((c) => ({ id: c.id, name: c.name, count: c.count, locked: c.locked })),
    ];
    this.catView.setData(this.cats.length, (i) => this.cats[i]);
    this.catView.setFocus(Math.max(0, this.cats.findIndex((c) => c.id === this.catId)));
    this.selectCategory(this.catId);
    this.paintFocus();
  }

  private selectCategory(id: string): void {
    this.catId = id;
    const cache = new PageCache<Item>((o, l) => this.ctx.core.page(this.kind, id, o, l), 100);
    cache.reset();
    const probe = this.ctx.core.page(this.kind, id, 0, 1);
    this.cache = cache;
    if (probe.locked) {
      this.grid.setData(0, () => undefined);
      this.ctx.modal.pin(tr('live.locked'), (pin) => {
        if (this.ctx.core.raw.unlock(pin)) {
          this.ctx.refresh();
          return;
        }
        return tr('set.pin_wrong');
      });
      return;
    }
    this.grid.setData(cache.total, (i) => cache.get(i));
    if (cache.total > 0) this.grid.setFocus(0);
  }

  protected zoneChanged(): void {
    this.paintFocus();
  }

  private paintFocus(): void {
    this.catView.setActive(this.zone === 'content' && this.sub === 'cats');
    this.grid.setActive(this.zone === 'content' && this.sub === 'grid');
  }

  protected contentKey(k: LogicalKey): boolean {
    if (this.sub === 'cats') {
      const v = this.catView;
      switch (k) {
        case 'up':
          v.setFocus(v.focusIndex - 1);
          return true;
        case 'down':
          v.setFocus(v.focusIndex + 1);
          return true;
        case 'ok':
        case 'right': {
          const c = this.cats[v.focusIndex];
          if (c) this.selectCategory(c.id);
          if (this.grid.itemCount > 0) this.sub = 'grid';
          this.paintFocus();
          return true;
        }
        default:
          return false;
      }
    }
    const g = this.grid;
    switch (k) {
      case 'up':
      case 'down':
      case 'left':
      case 'right': {
        const n = moveInGrid(g.focusIndex, k, COLS, g.itemCount);
        if (n === null) {
          if (k === 'left') {
            this.sub = 'cats';
            this.paintFocus();
            return true;
          }
          return true;
        }
        g.setFocus(n);
        return true;
      }
      case 'ch_up':
      case 'ch_down':
        g.setFocus(g.focusIndex + (k === 'ch_up' ? -COLS * 2 : COLS * 2));
        return true;
      case 'ok': {
        const it = this.cache?.get(g.focusIndex);
        if (it) this.ctx.openDetail(it);
        return true;
      }
      case 'red': {
        const it = this.cache?.get(g.focusIndex);
        if (!it) return true;
        const on = this.ctx.core.raw.toggle_favorite(it.id);
        this.ctx.persistUser();
        this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        const keep = g.focusIndex;
        this.selectCategory(this.catId);
        g.setFocus(Math.min(keep, Math.max(0, g.itemCount - 1)));
        return true;
      }
      default:
        return false;
    }
  }
}
