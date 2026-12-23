// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Favoritos de todos os tipos em grade única de cartões; OK abre detalhes/canal e Vermelho remove. */

import type { LogicalKey } from '../../input/keys';
import type { Item } from '../../types';
import { cardOfItem, fillCard } from '../cards';
import type { Ctx } from '../ctx';
import { h } from '../dom';
import { emptyState } from '../empty';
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
  private folder = '';
  private selecting = false;
  private selected = new Set<string>();
  private grid: VirtualView<Item>;
  private empty: HTMLElement;
  private organizeBtn!: HTMLElement;
  private hint: HTMLElement;
  private sig = '';

  constructor(ctx: Ctx) {
    super(ctx, 'favorites');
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
        if (this.selecting) el.appendChild(h('span', { class: 'badge', text: this.selected.has(it.id) ? '✓' : '○' }));
      },
      onHover: (i) => {
        this.enterContent();
        this.grid.setFocus(i, false);
      },
      onPick: (i) => {
        this.grid.setFocus(i, false);
        const it = this.favs[i];
        if (it) this.pick(it);
      },
    });
    watchToggleClick(this.grid.el, (n) => this.grid.indexOf(n), (i) => this.toggleAt(i));
    this.empty = emptyState(tr('favorites.empty_title'), tr('favorites.empty'));
    this.hint = h('div', { class: 'muted hint-line', text: tr('favorites.hint') });
    this.content.appendChild(h('h1', { text: tr('nav.favorites') }));
    this.organizeBtn = h('div', { class: 'btn focusable', text: tr('favorites.organize') });
    this.organizeBtn.addEventListener('click', () => this.organize());
    this.content.appendChild(this.organizeBtn);
    this.content.appendChild(this.grid.el);
    this.content.appendChild(this.empty);
    this.content.appendChild(this.hint);
    this.build();
  }

  private build(): void {
    const c = this.ctx.snap().counts;
    this.sig = `${this.ctx.stateRevision()}|${c.live}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    const keep = this.grid.focusIndex;
    this.favs = this.folder ? JSON.parse(this.ctx.core.raw.favorite_folder_items(this.folder)) as Item[] : this.ctx.core.favorites(5000);
    this.hint.textContent = (this.selecting ? tr('favorites.select_mode', this.selected.size) + ' · ' : '') + tr('favorites.organize_hint');
    this.grid.setData(this.favs.length, (i) => this.favs[i]);
    if (this.favs.length > 0) this.grid.setFocus(Math.max(0, Math.min(keep, this.favs.length - 1)));
    this.empty.style.display = this.favs.length ? 'none' : 'flex';
    this.grid.el.style.display = this.favs.length ? '' : 'none';
    this.hint.style.display = this.favs.length ? '' : 'none';
    // dentro de uma pasta vazia ainda é preciso poder trocar ou apagar a pasta
    this.organizeBtn.style.display = this.favs.length || this.folder ? '' : 'none';
    this.settleFocus();
    this.zoneChanged();
  }

  private pick(it: Item): void {
    if (!this.selecting) { activateItem(this.ctx, it); return; }
    if (this.selected.has(it.id)) this.selected.delete(it.id); else this.selected.add(it.id);
    this.build();
  }

  private organize(): void {
    const raw = this.ctx.core.raw;
    const folders = JSON.parse(raw.favorite_folders()) as { id: string; name: string; count: number }[];
    const options = [
      { label: tr('favorites.folder_choose'), value: 'choose' },
      { label: tr('favorites.folder_create'), value: 'create' },
      ...(this.folder ? [{ label: tr('favorites.folder_rename'), value: 'rename' }, { label: tr('favorites.folder_delete'), value: 'delete' }] : []),
      ...(this.selected.size ? [{ label: tr('favorites.copy'), value: 'copy' }, ...(this.folder ? [{ label: tr('favorites.move'), value: 'move' }] : []), { label: tr('favorites.remove_selection'), value: 'remove' }] : []),
    ];
    this.ctx.modal.choose(tr('favorites.organize'), options, action => {
      const done = () => { this.ctx.persistUser(); this.selected.clear(); this.build(); };
      const fail = () => this.ctx.toast(tr('favorites.error'));
      const current = folders.find(f => f.id === this.folder);
      if (action === 'choose') {
        this.ctx.modal.choose(tr('favorites.folder_choose'), [{ label: tr('favorites.all'), value: '' }, ...folders.map(f => ({ label: f.name + ' (' + f.count + ')', value: f.id }))], id => { this.folder = id; this.selected.clear(); this.build(); });
      } else if (action === 'create' || action === 'rename') {
        this.ctx.modal.form(tr(action === 'create' ? 'favorites.folder_create' : 'favorites.folder_rename'), [{ key: 'name', label: tr('favorites.folder_name'), value: action === 'rename' ? current?.name : '', required: true }], tr('common.save'), v => {
          try { if (action === 'create') raw.favorite_folder_create('f' + Date.now().toString(36) + Math.random().toString(36).slice(2, 7), v.name); else raw.favorite_folder_rename(this.folder, v.name); done(); } catch { fail(); }
        });
      } else if (action === 'delete') {
        this.ctx.modal.confirm(tr('favorites.folder_delete') + ': ' + (current?.name ?? '') + '?', () => { try { raw.favorite_folder_delete(this.folder); this.folder = ''; done(); } catch { fail(); } });
      } else if (action === 'copy' || action === 'move') {
        const targets = folders.filter(f => f.id !== this.folder).map(f => ({ label: f.name, value: f.id }));
        if (!targets.length) { fail(); return; }
        this.ctx.modal.choose(tr('favorites.folder_choose'), targets, id => { try { raw.favorite_folder_transfer(this.folder, id, JSON.stringify(Array.from(this.selected)), action === 'move'); done(); } catch { fail(); } });
      } else if (action === 'remove') {
        this.ctx.modal.confirm(tr('favorites.remove_selection') + '?', () => { try { const ids = JSON.stringify(Array.from(this.selected)); if (this.folder) raw.favorite_folder_remove(this.folder, ids); else raw.set_favorites_batch(ids, false); done(); } catch { fail(); } });
      }
    });
  }

  override onKey(k: LogicalKey): boolean {
    if (k === 'blue') { this.organize(); return true; }
    // em pasta vazia o único alvo visível é o Organizar; na lista geral vazia ele some
    if (k === 'ok' && this.zone === 'content' && this.favs.length === 0 && this.folder) { this.organize(); return true; }
    return super.onKey(k);
  }

  refresh(): void {
    const c = this.ctx.snap().counts;
    const sig = `${this.ctx.stateRevision()}|${c.live}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    if (sig === this.sig) return;
    this.build();
  }

  protected hasFocusTarget(): boolean {
    return this.favs.length > 0 || !!this.folder;
  }

  protected zoneChanged(): void {
    this.grid.setActive(this.zone === 'content');
    this.organizeBtn.classList.toggle('focus', this.zone === 'content' && this.favs.length === 0 && !!this.folder);
  }

  private toggleAt(i: number): void {
    const it = this.favs[i];
    if (!it || it.kind === 'live') return;
    void toggleWatched(this.ctx, it).then(() => this.grid.rerender(i)).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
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
        if (it) this.pick(it);
        return true;
      }
      case 'green':
        this.selecting = !this.selecting;
        this.selected.clear();
        this.build();
        return true;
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
