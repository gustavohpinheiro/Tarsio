/** Ao vivo: categorias | canais (número, logo, nome, agora) | prévia + agora/a seguir. */

import type { LogicalKey } from '../../input/keys';
import type { CategoryInfo, Item, NowNext } from '../../types';
import { fmtClock, tr } from '../strings';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { baseRectOf } from '../layout';
import { MainScreen } from '../shell';
import { PageCache, VirtualView } from '../virtual';

const FAV = '__fav';

interface CatRow {
  id: string;
  name: string;
  count?: number;
  locked?: boolean;
}

export class LiveScreen extends MainScreen {
  private cats: CatRow[] = [];
  private catView: VirtualView<CatRow>;
  private chView: VirtualView<Item>;
  private cache: PageCache<Item> | null = null;
  private sub: 'cats' | 'channels' = 'channels';
  private catId = '';
  private previewBox: HTMLElement;
  private epgBox: HTMLElement;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private epgCache = new Map<string, { at: number; v: NowNext | undefined }>();

  constructor(ctx: Ctx) {
    super(ctx, 'live');
    const withLogos = ctx.snap().settings.logos;
    this.catView = new VirtualView<CatRow>({
      rowH: 64,
      viewportH: 820,
      render: (el, c) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!c) return;
        el.appendChild(h('span', { class: 'name ell', text: c.name }));
        if (c.locked) el.appendChild(h('span', { class: 'badge tag-locked', text: '🔒' }));
        else if (c.count !== undefined) el.appendChild(h('span', { class: 'sub', text: String(c.count) }));
      },
    });
    this.chView = new VirtualView<Item>({
      rowH: 76,
      viewportH: 820,
      render: (el, it) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!it) return;
        el.appendChild(h('span', { class: 'num', text: it.n ? String(it.n) : '' }));
        if (withLogos) {
          const img = h('img', { class: 'logo', attrs: { alt: '', loading: 'lazy' } }) as HTMLImageElement;
          if (it.logo) img.src = it.logo;
          else img.style.visibility = 'hidden';
          img.onerror = () => (img.style.visibility = 'hidden');
          el.appendChild(img);
        }
        const nn = this.nowNextOf(it);
        el.appendChild(
          h(
            'span',
            { class: 'name' },
            h('div', { class: 'ell', text: (it.fav ? '★ ' : '') + it.name }),
            h('div', { class: 'sub ell', text: nn?.now ? nn.now.t : '' }),
          ),
        );
      },
    });
    this.previewBox = h('div', { class: 'preview' }, h('div', { class: 'ph', text: tr('live.press_ok') }));
    this.epgBox = h('div', { class: 'epg-card' });
    const left = h('div', { class: 'col', style: { width: '340px' } }, h('div', { class: 'col-title', text: tr('nav.live') }), this.catView.el);
    const mid = h('div', { class: 'col', style: { width: '600px' } }, h('div', { class: 'col-title', text: '' }), this.chView.el);
    const right = h('div', { class: 'col', style: { flex: '1' } }, this.previewBox, this.epgBox);
    this.content.appendChild(h('div', { class: 'cols' }, left, mid, right));
    this.buildCats();
    const last = ctx.prefs().lastLiveCategory;
    const idx = Math.max(0, this.cats.findIndex((c) => c.id === last));
    this.catView.setFocus(idx);
    this.selectCategory(this.cats[idx]?.id ?? '');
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
      ...infos.map((c) => ({ id: c.id, name: c.name, count: c.count, locked: c.locked })),
    ];
    this.catView.setData(this.cats.length, (i) => this.cats[i]);
  }

  refresh(): void {
    this.epgCache.clear();
    this.buildCats();
    this.selectCategory(this.catId, true);
  }

  private selectCategory(id: string, keepFocus = false): void {
    this.catId = id;
    this.ctx.savePrefs({ lastLiveCategory: id });
    this.ctx.core.raw.set_live_context(id === FAV ? '' : id);
    const cache = new PageCache<Item>((o, l) => this.ctx.core.page('live', id, o, l), 100);
    cache.reset();
    this.cache = cache;
    const probe = this.ctx.core.page('live', id, 0, 1);
    if (probe.locked) {
      this.chView.setData(0, () => undefined);
      this.epgBox.textContent = tr('live.locked');
      this.askPin(id);
      return;
    }
    this.chView.setData(cache.total, (i) => cache.get(i));
    if (cache.total > 0) this.chView.setFocus(keepFocus ? this.chView.focusIndex : 0);
    this.updateSide();
  }

  private askPin(id: string): void {
    this.ctx.modal.pin(tr('live.locked'), (pin) => {
      if (this.ctx.core.raw.unlock(pin)) {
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
    this.ctx.playback.stopPreview();
  }

  protected zoneChanged(): void {
    this.paintFocus();
  }

  private paintFocus(): void {
    this.catView.setActive(this.zone === 'content' && this.sub === 'cats');
    this.chView.setActive(this.zone === 'content' && this.sub === 'channels');
  }

  private focused(): Item | undefined {
    return this.cache?.get(this.chView.focusIndex);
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
        case 'right':
        case 'ok': {
          const c = this.cats[v.focusIndex];
          if (c) this.selectCategory(c.id);
          if (this.chView.itemCount > 0) {
            this.sub = 'channels';
            this.paintFocus();
            this.schedulePreview();
          }
          return true;
        }
        default:
          return false;
      }
    }
    const v = this.chView;
    switch (k) {
      case 'up':
      case 'down': {
        v.setFocus(v.focusIndex + (k === 'up' ? -1 : 1));
        this.updateSide();
        this.schedulePreview();
        return true;
      }
      case 'ch_up':
      case 'ch_down':
        v.setFocus(v.focusIndex + (k === 'ch_up' ? -10 : 10));
        this.updateSide();
        this.schedulePreview();
        return true;
      case 'left':
        this.sub = 'cats';
        this.ctx.playback.stopPreview();
        this.paintFocus();
        return true;
      case 'ok': {
        const it = this.focused();
        if (it) {
          this.ctx.playback.stopPreview();
          this.ctx.playItem(it.id);
        }
        return true;
      }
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
}
