// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Filmes e Séries: categorias à esquerda; à direita barra de busca (filtra a categoria atual ou
 * todas) e grade de pôsteres (2:3) virtualizada, com título e barra de progresso.
 */

import type { LogicalKey } from '../../input/keys';
import { usesSystemKeyboard } from '../../core/platform';
import { ScopedSearch } from '../../core/catsearch';
import { moveInGrid, PageCache, VirtualView } from '../virtual';
import type { Item, Kind } from '../../types';
import { cardOfItem, fillCard, sizePosterCell } from '../cards';
import { readProfileKeys, type Ctx } from '../ctx';
import { h } from '../dom';
import { displayCategoryNames } from '../catnames';
import { MainScreen } from '../shell';
import { CategoryChipStrip, handleCategoryKey } from '../catchips';
import { SearchField } from '../searchfield';
import { tr } from '../strings';
import { isPortraitMobileUi } from '../touch';
import { applyWatchFilter, filterLabel, toggleWatched, watchedCandidates, watchToggleClick, WATCH_FILTERS, type WatchFilter } from '../watched';
import { loadGroup } from '../../core/catsearch';
import { CatalogLoading } from '../catalog-loading';

const FAV = '__fav';
const COLS = 5;
const CELL_W = 248;
const CELL_H = 424;

interface CatRow {
  id: string;
  name: string;
  count?: number;
  locked?: boolean;
}

type Sub = 'cats' | 'search' | 'toggle' | 'sort' | 'filter' | 'grid';

/** Ordem da grade: do provedor, melhor nota do IMDb, ou só nota 7+ (melhor primeiro). */
export type SortMode = 'default' | 'rating' | 'rating7';
export const SORT_MODES: SortMode[] = ['default', 'rating', 'rating7'];

/** Parâmetros do núcleo para a ordem escolhida: [ordem, nota mínima x10]. */
export function sortParams(m: SortMode): [string, number] {
  return m === 'default' ? ['', 0] : m === 'rating' ? ['rating', 0] : ['rating', 70];
}

export class CatalogScreen extends MainScreen {
  private cats: CatRow[] = [];
  private catView: VirtualView<CatRow>;
  private grid: VirtualView<Item>;
  private cache: PageCache<Item> | null = null;
  private buildTimer: ReturnType<typeof setTimeout> | undefined;
  private sub: Sub = 'grid';
  private catId = '';
  private catTitle: HTMLElement;
  private catChips: CategoryChipStrip;
  private field: SearchField;
  private toggle: HTMLElement;
  private filterChip: HTMLElement;
  private sortChip: HTMLElement;
  private sort: SortMode = 'default';
  private filter: WatchFilter = 'all';
  private countEl: HTMLElement;
  private empty: HTMLElement;
  private allCats = false;
  private results: Item[] | null = null;
  private scoped: ScopedSearch;
  private sig = '';
  private lastProfileKey = '';
  private loading: CatalogLoading;
  private selecting = false;
  private selected = new Set<string>();

  constructor(
    ctx: Ctx,
    private readonly kind: Extract<Kind, 'vod' | 'series'>,
  ) {
    super(ctx, kind === 'vod' ? 'movies' : 'series', false, true);
    this.scoped = new ScopedSearch({ page: (k, c, o, l) => ctx.core.page(k, c, o, l), search: (q, l) => ctx.core.search(q, l) }, kind);
    this.catTitle = h('div', { class: 'col-title ell' });
    this.catView = new VirtualView<CatRow>({
      rowH: 76,
      desktop: { rowH: 36 },
      viewportH: 860,
      render: (el, c) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!c) return;
        el.className = 'vcell row cat-row focusable' + (c.id === this.catId ? ' current' : '');
        el.title = c.name;
        el.appendChild(h('span', { class: 'name cat-name', text: c.name }));
        if (c.locked) el.appendChild(h('span', { class: 'badge tag-locked', text: '🔒' }));
        else if (c.count !== undefined) el.appendChild(h('span', { class: 'sub', text: String(c.count) }));
      },
      onHover: (i) => {
        this.enterContent();
        this.setSub('cats');
        this.catView.setFocus(i, false);
        this.syncCatChipFocus();
      },
      onPick: (i) => {
        this.catView.setFocus(i, false);
        this.pickCategory();
      },
    });
    this.catChips = new CategoryChipStrip((_i, c) => {
      const idx = this.cats.findIndex((x) => x.id === c.id);
      if (idx < 0) return;
      this.catView.setFocus(idx, false);
      this.syncCatChipFocus();
      this.pickCategory();
    });
    this.grid = new VirtualView<Item>({
      prefetchUrl: it => it.kind === 'live' ? null : it.cover || it.logo,
      rowH: CELL_H,
      cellW: CELL_W,
      cols: COLS,
      viewportH: 848,
      overscan: 0,
      cellClass: 'poster focusable',
      showPosition: true,
      render: (el, it, i) => {
        const size = sizePosterCell(el, this.grid);
        if (!it) {
          el.textContent = '';
          return;
        }
        fillCard(el, cardOfItem(it, this.ctx.resume), size);
        if (this.selecting) el.appendChild(h('span', { class: 'badge', text: this.selected.has(it.id) ? '✓' : '○' }));
      },
      onHover: (i) => {
        this.enterContent();
        this.setSub('grid');
        this.grid.setFocus(i, false);
      },
      onPick: (i) => {
        this.setSub('grid');
        this.grid.setFocus(i, false);
        if (this.selecting) this.markAt(i); else this.openAt(i);
      },
    });
    this.field = new SearchField(
      tr('search.in_cat'),
      (q) => this.applyQuery(q),
      ctx.isLight() ? 320 : 180,
      () => {
        this.enterContent();
        this.setSub('search', false);
      },
    );
    this.toggle = h('span', { class: 'chip focusable' });
    this.toggle.addEventListener('mouseenter', () => {
      this.enterContent();
      this.setSub('toggle');
    });
    this.toggle.addEventListener('click', () => this.flipScope());
    this.sortChip = h('span', { class: 'chip focusable' });
    this.sortChip.addEventListener('mouseenter', () => {
      this.enterContent();
      this.setSub('sort');
    });
    this.sortChip.addEventListener('click', () => this.flipSort());
    this.filterChip = h('span', { class: 'chip focusable' });
    this.filterChip.addEventListener('mouseenter', () => {
      this.enterContent();
      this.setSub('filter');
    });
    this.filterChip.addEventListener('click', () => this.flipFilter());
    this.countEl = h('span', { class: 'muted bar-count' });
    this.empty = h('div', { class: 'empty-inline muted', text: tr('search.empty') });
    this.empty.style.display = 'none';
    this.loading = new CatalogLoading(kind, () => this.ctx.snap().counts[kind]);
    const bar = h('div', { class: 'search-bar' }, this.field.el, this.toggle, this.sortChip, this.filterChip, this.countEl);
    watchToggleClick(this.grid.el, (n) => this.grid.indexOf(n), (i) => this.toggleAt(i));
    const left = h('div', { class: 'col', style: { width: '456px' } }, this.catTitle, this.catView.el, this.catChips.el);
    const right = h('div', { class: 'col col-grid', style: { flex: '1', padding: '12px 0' } }, bar, this.grid.el, this.loading.el, this.empty);
    this.content.appendChild(h('div', { class: 'cols' }, left, right));
    this.build();
  }

  private sigOf(accessKey: string): string {
    const s = this.ctx.snap();
    const c = s.counts;
    return `${accessKey}|${this.ctx.stateRevision()}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}|${s.versions_ready ? 1 : 0}`;
  }

  refresh(): void {
    const keys = readProfileKeys(this.ctx);
    const sig = this.sigOf(keys.access);
    if (sig === this.sig) return;
    this.build(keys, sig, false);
  }

  onHide(): void { clearTimeout(this.buildTimer); this.loading.dispose(); }

  private build(keys = readProfileKeys(this.ctx), sig = this.sigOf(keys.access), prompt = true): void {
    const profileChanged = keys.identity !== this.lastProfileKey;
    const focusedId = profileChanged ? this.catId : (this.cats[this.catView.focusIndex]?.id ?? this.catId);
    this.lastProfileKey = keys.identity;
    this.sig = sig;
    this.scoped.invalidate();
    if (profileChanged) {
      this.cache = null;
      this.results = null;
      this.grid.setData(0, () => undefined);
      this.countEl.textContent = '';
      this.empty.style.display = 'none';
    }
    const infos = this.ctx.core.categories(this.kind);
    this.cats = [
      { id: '', name: tr('common.all') },
      { id: FAV, name: tr('live.favorites_cat') },
      ...((names) => infos.map((c2, i) => ({ id: c2.id, name: names[i], count: c2.count, locked: c2.locked })))(displayCategoryNames(infos.map((c2) => c2.name))),
    ];
    if (!this.cats.some((c2) => c2.id === this.catId)) this.catId = '';
    const targetFocus = this.cats.findIndex((c2) => c2.id === focusedId);
    const selectedIdx = Math.max(0, this.cats.findIndex((c2) => c2.id === this.catId));
    this.catView.setData(this.cats.length, (i) => this.cats[i]);
    this.catView.setFocus(targetFocus >= 0 ? targetFocus : selectedIdx);
    this.catChips.setData(this.cats);
    this.catChips.setSelected(this.catId, true);
    clearTimeout(this.buildTimer);
    this.buildTimer = setTimeout(() => { this.buildTimer = undefined; this.selectCategory(this.catId, prompt); }, 0);
    this.updateToggle();
    this.paintFocus();
  }

  private selectCategory(id: string, prompt = true): void {
    clearTimeout(this.buildTimer);
    this.buildTimer = undefined;
    this.catId = id;
    const section = tr(this.kind === 'vod' ? 'nav.movies' : 'nav.series');
    const name = this.cats.find((c) => c.id === id)?.name;
    this.catTitle.textContent = name ? `${section}  ·  ${name}` : section;
    this.catView.refreshVisible();
    this.catChips?.setSelected(id, true);
    const [sortKey, min10] = sortParams(this.sort);
    const cache = new PageCache<Item>((o, l, cursor) =>
      this.sort === 'default' ? this.ctx.core.page(this.kind, id, o, l, cursor) : this.ctx.core.pageSorted(this.kind, id, o, l, sortKey, min10, cursor),
    );
    cache.reset();
    const probe = this.ctx.core.page(this.kind, id, 0, 1);
    this.cache = cache;
    if (probe.locked) {
      this.results = null;
      this.grid.setData(0, () => undefined);
      this.countEl.textContent = '';
      this.empty.style.display = 'none';
      if (prompt) {
        this.ctx.modal.pin(tr('live.locked'), (pin) => {
          if (this.ctx.unlockPin(pin)) {
            this.ctx.refresh();
            this.build();
            return;
          }
          return tr('set.pin_wrong');
        });
      }
      return;
    }
    this.applyQuery(this.field.value(), true);
  }

  /** Aplica o texto da busca (vazio = paginação normal da categoria). */
  private applyQuery(q: string, keepFocus = false): void {
    const cache = this.cache;
    if (!cache) return;
    let base = this.scoped.run(q, this.catId, this.allCats);
    if (this.filter !== 'all') {
      if (base === null) base = this.filterBase();
      base = applyWatchFilter(base, this.filter, this.ctx.resume);
    }
    this.results = base;
    const r = this.results;
    if (r) {
      this.grid.setData(r.length, (i) => r[i]);
      this.countEl.textContent = tr('search.filter_count', r.length, this.allCats || this.catId === '' ? this.totalAll() : cache.total);
    } else {
      this.grid.setData(cache.total, (i) => cache.get(i));
      this.countEl.textContent = '';
    }
    this.empty.style.display = r && r.length === 0 ? 'block' : 'none';
    if (this.grid.itemCount > 0) this.grid.setFocus(keepFocus ? Math.max(0, this.grid.focusIndex) : 0);
  }

  private totalAll(): number {
    const c = this.ctx.snap().counts;
    return this.kind === 'vod' ? c.vod : c.series;
  }

  /** Lista base quando há filtro de assistidos e nenhum texto (sem varrer o catálogo inteiro). */
  private filterBase(): Item[] {
    if (this.filter === 'watched') return watchedCandidates(this.ctx, this.kind, this.allCats ? '' : this.catId);
    const cat = this.allCats ? '' : this.catId;
    return loadGroup((o, l) => this.ctx.core.page(this.kind, cat, o, l), 2000, 60000).items;
  }

  private flipSort(): void {
    this.sort = SORT_MODES[(SORT_MODES.indexOf(this.sort) + 1) % SORT_MODES.length];
    this.updateToggle();
    this.selectCategory(this.catId);
  }

  private flipFilter(): void {
    this.filter = WATCH_FILTERS[(WATCH_FILTERS.indexOf(this.filter) + 1) % WATCH_FILTERS.length];
    this.updateToggle();
    this.applyQuery(this.field.value());
  }

  private toggleAt(i: number): void {
    const it = this.item(i);
    if (!it) return;
    void toggleWatched(this.ctx, it).then(() => {
      if (this.filter === 'all') this.grid.rerender(i);
      else this.applyQuery(this.field.value(), true);
    }).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
  }

  private updateToggle(): void {
    this.sortChip.textContent = tr('imdb.sort', tr('imdb.sort.' + this.sort));
    this.sortChip.classList.toggle('on', this.sort !== 'default');
    this.filterChip.textContent = filterLabel(this.filter);
    this.filterChip.classList.toggle('on', this.filter !== 'all');
    this.toggle.textContent = this.allCats ? tr('search.all_cats') : tr('search.this_cat');
    this.toggle.classList.toggle('on', this.allCats);
  }

  private flipScope(): void {
    this.allCats = !this.allCats;
    this.updateToggle();
    this.applyQuery(this.field.value());
  }

  private item(i: number): Item | undefined {
    return this.results ? this.results[i] : this.cache?.get(i);
  }

  protected zoneChanged(): void {
    this.paintFocus();
  }

  private setSub(s: Sub, edit = true): void {
    if (this.sub === s) return;
    if (this.sub === 'search') this.field.stopEdit();
    this.sub = s;
    this.paintFocus();
    // PC: o cursor já fica no campo (digita direto); na TV o IME só abre com OK
    if (s === 'search' && edit && !usesSystemKeyboard()) this.field.edit();
  }

  private syncCatChipFocus(): void {
    const active = this.zone === 'content' && this.sub === 'cats';
    this.catChips?.setFocused(active ? (this.cats[this.catView.focusIndex]?.id ?? null) : null);
  }

  private paintFocus(): void {
    const on = this.zone === 'content';
    this.catView.setActive(on && this.sub === 'cats');
    this.syncCatChipFocus();
    this.grid.setActive(on && this.sub === 'grid');
    this.field.setFocused(on && this.sub === 'search');
    this.toggle.classList.toggle('focus', on && this.sub === 'toggle');
    this.sortChip.classList.toggle('focus', on && this.sub === 'sort');
    this.filterChip.classList.toggle('focus', on && this.sub === 'filter');
  }

  /** Letras do teclado físico fora do campo: vão para a busca. */
  typeChar(ch: string): boolean {
    if (this.zone !== 'content') this.setZone('content');
    this.setSub('search', false);
    this.field.setValue(this.field.value() + ch, true);
    this.field.edit();
    this.field.flush();
    return true;
  }

  private pickCategory(): void {
    const c = this.cats[this.catView.focusIndex];
    if (c) this.selectCategory(c.id);
    this.setSub('grid');
  }

  private openAt(i: number): void {
    const it = this.item(i);
    if (it) this.ctx.openDetail(it);
  }

  protected contentKey(k: LogicalKey): boolean {
    switch (this.sub) {
      case 'cats':
        return handleCategoryKey(k, this.catView, isPortraitMobileUi(), () => this.pickCategory(), () => this.syncCatChipFocus());
      case 'search':
        return this.searchKey(k);
      case 'toggle':
        switch (k) {
          case 'ok':
            this.flipScope();
            return true;
          case 'left':
            this.setSub('search', false);
            return true;
          case 'right':
            this.setSub('sort');
            return true;
          case 'down':
            if (this.grid.itemCount > 0) this.setSub('grid');
            return true;
          default:
            return true;
        }
      case 'sort':
        switch (k) {
          case 'ok':
            this.flipSort();
            return true;
          case 'left':
            this.setSub('toggle');
            return true;
          case 'right':
            this.setSub('filter');
            return true;
          case 'down':
            if (this.grid.itemCount > 0) this.setSub('grid');
            return true;
          default:
            return true;
        }
      case 'filter':
        switch (k) {
          case 'ok':
            this.flipFilter();
            return true;
          case 'left':
            this.setSub('sort');
            return true;
          case 'down':
            if (this.grid.itemCount > 0) this.setSub('grid');
            return true;
          default:
            return true;
        }
      default:
        return this.gridKey(k);
    }
  }

  private searchKey(k: LogicalKey): boolean {
    const f = this.field;
    switch (k) {
      case 'ok':
        if (f.editing) {
          f.stopEdit();
          f.flush();
          if (this.grid.itemCount > 0) this.setSub('grid');
        } else f.edit();
        return true;
      case 'down':
        f.stopEdit();
        f.flush();
        if (this.grid.itemCount > 0) this.setSub('grid');
        return true;
      case 'back':
        if (f.editing) {
          f.stopEdit();
          return true;
        }
        this.setSub('cats');
        return true;
      case 'up':
        f.stopEdit();
        return true;
      case 'right':
        this.setSub('toggle');
        return true;
      case 'left':
        this.setSub('cats');
        return true;
      default:
        return true;
    }
  }

  private gridKey(k: LogicalKey): boolean {
    const g = this.grid;
    switch (k) {
      case 'up':
      case 'down':
      case 'left':
      case 'right': {
        const n = moveInGrid(g.focusIndex, k, g.columns, g.itemCount);
        if (n === null) {
          if (k === 'left') this.setSub('cats');
          else if (k === 'up') this.setSub('search');
          return true;
        }
        g.setFocus(n);
        return true;
      }
      case 'ch_up':
      case 'ch_down':
        g.setFocus(g.focusIndex + (k === 'ch_up' ? -g.columns * 2 : g.columns * 2));
        return true;
      case 'ok':
        if (this.selecting) this.markAt(g.focusIndex); else this.openAt(g.focusIndex);
        return true;
      case 'green':
        this.selecting = !this.selecting;
        this.selected.clear();
        { const keep = g.focusIndex; this.selectCategory(this.catId); g.setFocus(keep); }
        this.ctx.toast(tr('favorites.select_mode', 0));
        return true;
      case 'blue':
        if (!this.selecting || !this.selected.size) return true;
        this.ctx.modal.choose(tr('favorites.organize'), [
          { label: tr('favorites.add_selection'), value: true },
          { label: tr('favorites.remove_selection'), value: false },
        ], on => {
          try {
            this.ctx.core.raw.set_favorites_batch(JSON.stringify(Array.from(this.selected)), on);
            this.ctx.persistUser();
            this.selected.clear(); this.selecting = false;
            this.selectCategory(this.catId);
          } catch { this.ctx.toast(tr('favorites.error')); }
        });
        return true;
      case 'yellow':
        this.toggleAt(g.focusIndex);
        return true;
      case 'red': {
        const it = this.item(g.focusIndex);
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

  private markAt(index: number): void {
    const item = this.item(index);
    if (!item) return;
    if (this.selected.has(item.id)) this.selected.delete(item.id); else this.selected.add(item.id);
    this.grid.rerender(index);
    this.ctx.toast(tr('favorites.select_mode', this.selected.size));
  }
}
