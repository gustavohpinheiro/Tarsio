/**
 * Ao vivo: categorias | busca + canais (número, logo, nome, programa atual) | prévia + agora/a seguir.
 * A busca filtra a categoria atual (ou todas, pelo botão) com campo <input> real.
 */

import type { LogicalKey } from '../../input/keys';
import { isTizen } from '../../core/platform';
import { ScopedSearch } from '../../core/catsearch';
import type { CategoryInfo, Item, NowNext } from '../../types';
import { fmtClock, tr } from '../strings';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { displayCategoryNames } from '../catnames';
import { lazyImg } from '../img';
import { baseRectOf } from '../layout';
import { MainScreen } from '../shell';
import { SearchField } from '../searchfield';
import { PageCache, VirtualView } from '../virtual';

const FAV = '__fav';

interface CatRow {
  id: string;
  name: string;
  count?: number;
  locked?: boolean;
}

type Sub = 'cats' | 'search' | 'toggle' | 'channels';

export class LiveScreen extends MainScreen {
  private cats: CatRow[] = [];
  private catView: VirtualView<CatRow>;
  private chView: VirtualView<Item>;
  private cache: PageCache<Item> | null = null;
  private sub: Sub = 'channels';
  private catId = '';
  private previewBox: HTMLElement;
  private epgBox: HTMLElement;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private epgCache = new Map<string, { at: number; v: NowNext | undefined }>();
  private field: SearchField;
  private toggle: HTMLElement;
  private countEl: HTMLElement;
  private empty: HTMLElement;
  private allCats = false;
  private results: Item[] | null = null;
  private scoped: ScopedSearch;
  private sig = '';
  private selecting = false;
  private selected = new Set<string>();

  constructor(ctx: Ctx) {
    super(ctx, 'live', false, true);
    this.scoped = new ScopedSearch({ page: (k, c, o, l) => ctx.core.page(k, c, o, l), search: (q, l) => ctx.core.search(q, l) }, 'live');
    this.catView = new VirtualView<CatRow>({
      rowH: 76,
      viewportH: 820,
      render: (el, c) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!c) return;
        el.className = 'vcell row cat-row focusable';
        el.title = c.name;
        el.appendChild(h('span', { class: 'name cat-name', text: c.name }));
        if (c.locked) el.appendChild(h('span', { class: 'badge tag-locked', text: '🔒' }));
        else if (c.count !== undefined) el.appendChild(h('span', { class: 'sub', text: String(c.count) }));
      },
      onHover: (i) => {
        this.enterContent();
        this.setSub('cats');
        this.catView.setFocus(i, false);
      },
      onPick: (i) => {
        this.catView.setFocus(i, false);
        this.pickCategory();
      },
    });
    this.chView = new VirtualView<Item>({
      rowH: 76,
      viewportH: 748,
      focusRerender: true,
      showPosition: true,
      render: (el, it, i) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!it) return;
        el.appendChild(h('span', { class: 'num', text: it.n ? String(it.n) : '' }));
        // logo: sempre no normal; no Modo leve só no canal focado
        const light = this.ctx.isLight();
        const showLogo = this.ctx.snap().settings.logos || (light && i === this.chView?.focusIndex && this.sub === 'channels');
        if (showLogo || !light) el.appendChild(lazyImg(showLogo ? it.logo : null, 56, 56, 'logo'));
        const nn = this.nowNextOf(it);
        el.appendChild(
          h(
            'span',
            { class: 'name' },
            h('div', { class: 'ell', text: (this.selecting ? (this.selected.has(it.id) ? '✓ ' : '○ ') : '') + (it.fav ? '★ ' : '') + it.name }),
            h('div', { class: 'sub ell', text: nn?.now ? nn.now.t : '' }),
          ),
        );
      },
      onHover: (i) => {
        this.enterContent();
        this.setSub('channels');
        if (this.chView.focusIndex !== i) {
          this.chView.setFocus(i, false);
          this.updateSide();
          this.schedulePreview();
        }
      },
      onPick: (i) => {
        this.setSub('channels');
        this.chView.setFocus(i, false);
        if (this.selecting) this.markFocused(); else this.playFocused();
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
    this.countEl = h('span', { class: 'muted bar-count' });
    this.empty = h('div', { class: 'empty-inline muted', text: tr('search.empty') });
    this.empty.style.display = 'none';
    this.previewBox = h('div', { class: 'preview' }, h('div', { class: 'ph', text: tr('live.press_ok') }));
    this.epgBox = h('div', { class: 'epg-card' });
    const bar = h('div', { class: 'search-bar' }, this.field.el, this.toggle, this.countEl);
    const left = h('div', { class: 'col', style: { width: '440px' } }, h('div', { class: 'col-title', text: tr('nav.live') }), this.catView.el);
    const mid = h('div', { class: 'col', style: { width: '660px' } }, bar, this.chView.el, this.empty);
    const right = h(
      'div',
      { class: 'col col-preview', style: { flex: '1' } },
      h('div', { class: 'preview-frame' }, this.previewBox),
      this.epgBox,
    );
    this.el.classList.add('screen-live');
    this.content.appendChild(
      h('div', { class: 'cols' }, left, h('div', { class: 'col-gap' }), mid, h('div', { class: 'col-gap' }), right),
    );
    this.buildCats();
    const last = ctx.prefs().lastLiveCategory;
    const idx = Math.max(0, this.cats.findIndex((c) => c.id === last));
    this.catView.setFocus(idx);
    this.selectCategory(this.cats[idx]?.id ?? '');
    this.updateToggle();
    this.catView.setActive(false);
  }

  private nowNextOf(it: Item): NowNext | undefined {
    const now = this.ctx.nowSec();
    const hit = this.epgCache.get(it.id);
    if (hit && now - hit.at < 30) return hit.v;
    const v = this.ctx.core.nowNext([it.id], now)[it.id];
    this.epgCache.set(it.id, { at: now, v });
    return v;
  }

  private buildCats(): void {
    const infos: CategoryInfo[] = this.ctx.core.categories('live');
    this.cats = [
      { id: '', name: tr('common.all') },
      { id: FAV, name: tr('live.favorites_cat') },
      ...((names) => infos.map((c, i) => ({ id: c.id, name: names[i], count: c.count, locked: c.locked })))(displayCategoryNames(infos.map((c) => c.name))),
    ];
    this.catView.setData(this.cats.length, (i) => this.cats[i]);
  }

  refresh(): void {
    const c = this.ctx.snap().counts;
    const sig = `${c.live}|${c.epg_matched}|${this.ctx.isLight() ? 1 : 0}`;
    if (sig === this.sig) return;
    this.sig = sig;
    this.epgCache.clear();
    this.scoped.invalidate();
    this.buildCats();
    this.selectCategory(this.catId, true);
  }

  private selectCategory(id: string, keepFocus = false): void {
    this.catId = id;
    this.ctx.savePrefs({ lastLiveCategory: id });
    this.ctx.core.raw.set_live_context(id === FAV ? '' : id);
    const cache = new PageCache<Item>((o, l) => this.ctx.core.page('live', id, o, l));
    cache.reset();
    this.cache = cache;
    const probe = this.ctx.core.page('live', id, 0, 1);
    if (probe.locked) {
      this.results = null;
      this.chView.setData(0, () => undefined);
      this.epgBox.textContent = tr('live.locked');
      this.askPin(id);
      return;
    }
    this.applyQuery(this.field.value(), keepFocus);
  }

  private applyQuery(q: string, keepFocus = false): void {
    const cache = this.cache as PageCache<Item>;
    this.results = this.scoped.run(q, this.catId, this.allCats);
    const r = this.results;
    if (r) {
      this.chView.setData(r.length, (i) => r[i]);
      this.countEl.textContent = tr('search.filter_count', r.length, this.allCats || this.catId === '' ? this.ctx.snap().counts.live : cache.total);
    } else {
      this.chView.setData(cache.total, (i) => cache.get(i));
      this.countEl.textContent = '';
    }
    this.empty.style.display = r && r.length === 0 ? 'block' : 'none';
    if (this.chView.itemCount > 0) this.chView.setFocus(keepFocus ? Math.max(0, this.chView.focusIndex) : 0);
    this.updateSide();
  }

  private updateToggle(): void {
    this.toggle.textContent = this.allCats ? tr('search.all_cats') : tr('search.this_cat');
    this.toggle.classList.toggle('on', this.allCats);
  }

  private flipScope(): void {
    this.allCats = !this.allCats;
    this.updateToggle();
    this.applyQuery(this.field.value());
  }

  private askPin(id: string): void {
    this.ctx.modal.pin(tr('live.locked'), (pin) => {
      if (this.ctx.unlockPin(pin)) {
        this.ctx.refresh();
        this.selectCategory(id);
        return;
      }
      return tr('set.pin_wrong');
    });
  }

  onShow(): void {
    super.onShow();
    this.paintFocus();
    this.schedulePreview();
  }

  onHide(): void {
    if (this.timer) clearTimeout(this.timer);
    this.field.stopEdit();
    this.ctx.playback.stopPreview();
  }

  protected zoneChanged(): void {
    this.paintFocus();
  }

  private setSub(s: Sub, edit = true): void {
    if (this.sub === s) return;
    if (this.sub === 'search') this.field.stopEdit();
    const wasCh = this.sub === 'channels';
    this.sub = s;
    if (wasCh && s !== 'channels') this.ctx.playback.stopPreview();
    this.paintFocus();
    if (s === 'search' && edit && !isTizen()) this.field.edit();
    if (s === 'channels') this.schedulePreview();
  }

  private paintFocus(): void {
    const on = this.zone === 'content';
    this.catView.setActive(on && this.sub === 'cats');
    this.chView.setActive(on && this.sub === 'channels');
    this.field.setFocused(on && this.sub === 'search');
    this.toggle.classList.toggle('focus', on && this.sub === 'toggle');
    if (this.ctx.isLight()) this.chView.rerender(this.chView.focusIndex);
  }

  private item(i: number): Item | undefined {
    return this.results ? this.results[i] : this.cache?.get(i);
  }

  private focused(): Item | undefined {
    return this.item(this.chView.focusIndex);
  }

  private updateSide(): void {
    const it = this.focused();
    clear(this.epgBox);
    if (!it) return;
    const nn = this.nowNextOf(it);
    this.epgBox.appendChild(h('div', { class: 'muted', text: `${it.n ?? ''}  ${it.name}` }));
    if (nn?.now) {
      this.epgBox.appendChild(h('div', { class: 'accent', text: `${tr('live.now')} · ${fmtClock(nn.now.s)}–${fmtClock(nn.now.e)}` }));
      this.epgBox.appendChild(h('div', { class: 't ell', text: nn.now.t }));
      this.epgBox.appendChild(h('div', { class: 'mini-progress' }, h('i', { style: { width: `${Math.round((nn.now.p ?? 0) * 100)}%` } })));
      if (nn.next) this.epgBox.appendChild(h('div', { class: 'muted', style: { marginTop: '12px' }, text: `${tr('live.next')} · ${fmtClock(nn.next.s)} ${nn.next.t}` }));
    } else {
      this.epgBox.appendChild(h('div', { class: 'muted', text: tr('live.noepg') }));
    }
  }

  private schedulePreview(): void {
    if (this.timer) clearTimeout(this.timer);
    const snap = this.ctx.snap();
    if (!snap.settings.preview) return;
    this.timer = setTimeout(() => {
      const it = this.focused();
      if (!it || this.zone !== 'content' || this.sub !== 'channels') return;
      this.previewBox.querySelector('.ph')?.remove();
      this.ctx.playback.preview(it.id, baseRectOf(this.previewBox));
    }, 700);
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
    if (this.chView.itemCount > 0) this.setSub('channels');
  }

  private playFocused(): void {
    const it = this.focused();
    if (it) {
      this.ctx.playback.stopPreview();
      this.ctx.playItem(it.id);
    }
  }

  protected contentKey(k: LogicalKey): boolean {
    switch (this.sub) {
      case 'cats': {
        const v = this.catView;
        switch (k) {
          case 'up':
            v.setFocus(v.focusIndex - 1);
            return true;
          case 'down':
            v.setFocus(v.focusIndex + 1);
            return true;
          case 'right':
          case 'ok':
            this.pickCategory();
            return true;
          default:
            return false;
        }
      }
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
          case 'down':
            if (this.chView.itemCount > 0) this.setSub('channels');
            return true;
          default:
            return true;
        }
      default:
        return this.channelKey(k);
    }
  }

  private searchKey(k: LogicalKey): boolean {
    const f = this.field;
    switch (k) {
      case 'ok':
        if (f.editing) {
          f.stopEdit();
          f.flush();
          if (this.chView.itemCount > 0) this.setSub('channels');
        } else f.edit();
        return true;
      case 'down':
        f.stopEdit();
        f.flush();
        if (this.chView.itemCount > 0) this.setSub('channels');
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

  private channelKey(k: LogicalKey): boolean {
    const v = this.chView;
    switch (k) {
      case 'up':
        if (v.focusIndex <= 0) {
          this.setSub('search');
          return true;
        }
        v.setFocus(v.focusIndex - 1);
        this.updateSide();
        this.schedulePreview();
        return true;
      case 'down':
        v.setFocus(v.focusIndex + 1);
        this.updateSide();
        this.schedulePreview();
        return true;
      case 'ch_up':
      case 'ch_down':
        v.setFocus(v.focusIndex + (k === 'ch_up' ? -10 : 10));
        this.updateSide();
        this.schedulePreview();
        return true;
      case 'left':
        this.setSub('cats');
        return true;
      case 'ok':
        if (this.selecting) this.markFocused(); else this.playFocused();
        return true;
      case 'green': {
        this.selecting = !this.selecting;
        this.selected.clear();
        const keep = v.focusIndex;
        this.selectCategory(this.catId, true);
        v.setFocus(keep);
        this.ctx.toast(tr('favorites.select_mode', 0));
        return true;
      }
      case 'blue':
        if (!this.selecting || !this.selected.size) return true;
        this.ctx.modal.choose(tr('favorites.organize'), [
          { label: tr('favorites.add_selection'), value: true },
          { label: tr('favorites.remove_selection'), value: false },
        ], on => {
          try {
            this.ctx.core.raw.set_favorites_batch(JSON.stringify(Array.from(this.selected)), on);
            this.ctx.persistUser(); this.selected.clear(); this.selecting = false;
            this.selectCategory(this.catId, true);
          } catch { this.ctx.toast(tr('favorites.error')); }
        });
        return true;
      case 'red': {
        const it = this.focused();
        if (!it) return true;
        const on = this.ctx.core.raw.toggle_favorite(it.id);
        this.ctx.persistUser();
        this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        const keep = v.focusIndex;
        this.selectCategory(this.catId, true);
        v.setFocus(Math.min(keep, Math.max(0, v.itemCount - 1)));
        return true;
      }
      default:
        return false;
    }
  }

  private markFocused(): void {
    const item = this.focused();
    if (!item) return;
    if (this.selected.has(item.id)) this.selected.delete(item.id); else this.selected.add(item.id);
    this.chView.rerender(this.chView.focusIndex);
    this.ctx.toast(tr('favorites.select_mode', this.selected.size));
  }
}
