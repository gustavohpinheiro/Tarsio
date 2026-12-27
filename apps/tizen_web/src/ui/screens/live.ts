// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Ao vivo: categorias | busca + canais (número, logo, nome, programa atual) | prévia + agora/a seguir.
 * Inclui seletor manual de programação com busca com espera (debounce de 300 ms).
 */

import type { LogicalKey } from '../../input/keys';
import { usesSystemKeyboard } from '../../core/platform';
import { focusForTyping } from '../../input/dictation';
import { ScopedSearch } from '../../core/catsearch';
import type { CategoryInfo, EpgChannelCandidate, Item, NowNext } from '../../types';
import { hasKey, epgErrorText, fmtClock, tr } from '../strings';
import { profileIdentityKey, readProfileKeys, type Ctx } from '../ctx';
import { clear, h } from '../dom';
import type { ModalBase } from '../modal';
import { displayCategoryNames } from '../catnames';
import { appendCover } from '../cover';
import { baseRectOf } from '../layout';
import { MainScreen } from '../shell';
import { CategoryChipStrip, handleCategoryKey } from '../catchips';
import { SearchField } from '../searchfield';
import { isDesktopUi } from '../desktopmode';
import { isPortraitMobileUi, isTouchUi } from '../touch';
import { PageCache, VirtualView } from '../virtual';
import { profile } from '../perfstate';
import { CatalogLoading } from '../catalog-loading';

const FAV = '__fav';
let lastPlayedFocus: { profile: string; id: string; category: string; index: number; query: string; allCats: boolean } | null = null;

/** As fontes automáticas levam o endereço do servidor no nome ("Auto (host)"): ele não vai para a tela. */
export function shownSourceName(name: string | null | undefined): string {
  return !name || /^Auto \(.*\)$/.test(name) ? '' : name;
}

interface CatRow {
  id: string;
  name: string;
  count?: number;
  locked?: boolean;
}

type Sub = 'cats' | 'search' | 'toggle' | 'channels' | 'epg_pick';

export class LiveScreen extends MainScreen {
  private cats: CatRow[] = [];
  private catView: VirtualView<CatRow>;
  private chView: VirtualView<Item>;
  private cache: PageCache<Item> | null = null;
  private sub: Sub = 'channels';
  private catId = '';
  private previewBox: HTMLElement;
  private epgBox: HTMLElement;
  private epgPickBtn: HTMLElement;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private offPlayback: (() => void) | undefined;
  private epgCache = new Map<string, { at: number; v: NowNext | undefined }>();
  private field: SearchField;
  private toggle: HTMLElement;
  private countEl: HTMLElement;
  private empty: HTMLElement;
  private allCats = false;
  private results: Item[] | null = null;
  private scoped: ScopedSearch;
  private sig = '';
  private lastProfileKey: string;
  private loading: CatalogLoading;
  private selecting = false;
  private selected = new Set<string>();
  private previewId = '';
  /** Canal que o último clique pediu para a prévia (computador): o clique seguinte nele abre em tela cheia. */
  private pickedId = '';
  private catTitle = h('div', { class: 'col-title ell', text: tr('nav.live') });
  private catChips: CategoryChipStrip;
  private previewedRow: Element | null = null;

  constructor(ctx: Ctx) {
    super(ctx, 'live', false, true);
    this.scoped = new ScopedSearch(
      { page: (k, c, o, l) => ctx.core.page(k, c, o, l), search: (q, l) => ctx.core.search(q, l) },
      'live',
    );
    this.catView = new VirtualView<CatRow>({
      rowH: 76,
      desktop: { rowH: 36 },
      viewportH: 820,
      render: (el, c) => {
        el.className = 'vcell row cat-row focusable' + (c?.id === this.catId ? ' current' : '');
        el.textContent = '';
        if (!c) return;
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
      this.setSub('cats');
      this.catView.setFocus(idx, false);
      this.syncCatChipFocus();
      this.pickCategory();
    });
    this.chView = new VirtualView<Item>({
      rowH: 76,
      desktop: { rowH: 52 },
      viewportH: 748,
      showPosition: true,
      render: (el, it, i) => {
        el.className = this.channelRowClass(i);
        el.textContent = '';
        if (!it) return;
        el.appendChild(h('span', { class: 'num', text: it.n ? String(it.n) : '' }));
        const showLogo = this.ctx.snap().settings.logos;
        const logoBox = h('div', { class: 'logo-box' });
        appendCover(logoBox, showLogo ? it.logo : null, 56, 56, 'logo', 'live');
        el.appendChild(logoBox);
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
        if (this.selecting) this.markFocused();
        else if (!this.previewPicked()) this.playFocused();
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
    this.loading = new CatalogLoading('live', () => this.ctx.snap().counts.live);
    this.previewBox = h('div', { class: isDesktopUi() ? 'preview preview-opaque' : 'preview' }, h('div', { class: 'ph', text: tr('live.press_ok') }));
    this.epgBox = h('div', { class: 'epg-card' });
    this.epgPickBtn = h('button', {
      attrs: { type: 'button' },
      class: 'btn epg-pick-btn focusable',
      text: tr('epg.bind_btn'),
    });
    this.epgPickBtn.addEventListener('mouseenter', () => {
      this.enterContent();
      this.setSub('epg_pick');
    });
    this.epgPickBtn.addEventListener('click', () => {
      const it = this.focused();
      if (it) this.openEpgPicker(it);
    });
    const bar = h('div', { class: 'search-bar' }, this.field.el, this.toggle, this.countEl);
    const left = h('div', { class: 'col', style: { width: '440px' } }, this.catTitle, this.catView.el, this.catChips.el);
    const mid = h('div', { class: 'col', style: { width: '660px' } }, bar, this.chView.el, this.loading.el, this.empty);
    const right = h(
      'div',
      { class: 'col col-preview', style: { flex: '1' } },
      h('div', { class: 'preview-frame' }, this.previewBox),
      this.epgBox,
    );
    this.el.classList.add('screen-live');
    // ponteiro (mouse ou dedo): tocar na prévia vai para a tela cheia
    if (isDesktopUi() || isTouchUi()) {
      this.previewBox.addEventListener('click', () => { if (this.focused()) this.playFocused(); });
      if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.fitPreview()).observe(this.previewBox);
    }
    this.content.appendChild(
      h('div', { class: 'cols' }, left, h('div', { class: 'col-gap' }), mid, h('div', { class: 'col-gap' }), right),
    );
    this.buildCats();
    const { identity, access } = readProfileKeys(ctx);
    this.lastProfileKey = identity;
    if (lastPlayedFocus && lastPlayedFocus.profile !== identity) lastPlayedFocus = null;
    const last = ctx.resume.lastLiveCategory();
    const idx = Math.max(0, this.cats.findIndex((c) => c.id === last));
    this.catView.setFocus(idx);
    if (lastPlayedFocus && this.ctx.playback.currentId === lastPlayedFocus.id) {
      this.field.setValue(lastPlayedFocus.query, true);
      this.allCats = lastPlayedFocus.allCats;
    }
    this.selectCategory(this.cats[idx]?.id ?? '');
    this.sig = this.sigOf(access);
    if (lastPlayedFocus && lastPlayedFocus.category === this.catId && this.ctx.playback.currentId === lastPlayedFocus.id) {
      this.chView.setFocus(lastPlayedFocus.index);
      this.updateSide();
    }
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
      ...((names) => infos.map((c, i) => ({ id: c.id, name: names[i], count: c.count, locked: c.locked })))(
        displayCategoryNames(infos.map((c) => c.name)),
      ),
    ];
    this.catView.setData(this.cats.length, (i) => this.cats[i]);
    this.catChips.setData(this.cats);
  }

  private sigOf(access: string): string {
    const c = this.ctx.snap().counts;
    return `${access}|${c.live}|${c.epg_matched}|${this.ctx.isLight() ? 1 : 0}`;
  }

  refresh(): void {
    const { identity, access } = readProfileKeys(this.ctx);
    const identityChanged = identity !== this.lastProfileKey;
    if (lastPlayedFocus && lastPlayedFocus.profile !== identity) lastPlayedFocus = null;
    if (identityChanged) {
      this.lastProfileKey = identity;
      this.field.setValue('', true);
      this.allCats = false;
      this.updateToggle();
    }
    const sig = this.sigOf(access);
    if (sig === this.sig) return;
    this.sig = sig;
    this.epgCache.clear();
    this.scoped.invalidate();
    const focusedId = identityChanged ? '' : (this.cats[this.catView.focusIndex]?.id ?? this.catId);
    this.buildCats();
    const targetCat = this.cats.some((c) => c.id === this.catId) ? this.catId : '';
    const targetFocus = this.cats.findIndex((c) => c.id === focusedId);
    const fallbackFocus = Math.max(0, this.cats.findIndex((c) => c.id === targetCat));
    this.catView.setFocus(targetFocus >= 0 ? targetFocus : fallbackFocus, false);
    this.selectCategory(targetCat, !identityChanged, false);
    this.syncCatChipFocus();
  }

  private selectCategory(id: string, keepFocus = false, prompt = true): void {
    this.catId = id;
    this.markCategory();
    this.ctx.resume.setLastLiveCategory(id);
    this.ctx.core.raw.set_live_context(id === FAV ? '' : id);
    const cache = new PageCache<Item>((o, l) => this.ctx.core.page('live', id, o, l));
    cache.reset();
    this.cache = cache;
    const probe = this.ctx.core.page('live', id, 0, 1);
    if (probe.locked) {
      this.results = null;
      this.chView.setData(0, () => undefined);
      this.countEl.textContent = '';
      this.empty.style.display = 'none';
      this.epgBox.textContent = tr('live.locked');
      if (prompt) this.askPin(id);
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
      this.countEl.textContent = tr(
        'search.filter_count',
        r.length,
        this.allCats || this.catId === '' ? this.ctx.snap().counts.live : cache.total,
      );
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
    this.catChips.refresh();
    this.offPlayback = this.ctx.playback.onChange(() => this.paintPreview());
    this.paintPreview();
    this.paintFocus();
    this.schedulePreview();
  }

  onHide(): void {
    this.offPlayback?.();
    this.offPlayback = undefined;
    this.loading.dispose();
    if (this.timer) clearTimeout(this.timer);
    this.field.stopEdit();
    this.ctx.playback.stopPreview();
    this.pickedId = '';
  }

  protected zoneChanged(): void {
    this.paintFocus();
  }

  private setSub(s: Sub, edit = true): void {
    if (this.sub === s) return;
    if (this.sub === 'search') this.field.stopEdit();
    const wasPreview = this.sub === 'channels' || this.sub === 'epg_pick';
    this.sub = s;
    if (wasPreview && s !== 'channels' && s !== 'epg_pick') this.ctx.playback.stopPreview();
    this.paintFocus();
    if (s === 'search' && edit && !usesSystemKeyboard()) this.field.edit();
    if (s === 'channels') this.schedulePreview();
  }

  private syncCatChipFocus(): void {
    const active = this.zone === 'content' && this.sub === 'cats';
    this.catChips?.setFocused(active ? (this.cats[this.catView.focusIndex]?.id ?? null) : null);
  }

  private paintFocus(): void {
    const on = this.zone === 'content';
    this.catView.setActive(on && this.sub === 'cats');
    this.syncCatChipFocus();
    this.chView.setActive(on && this.sub === 'channels');
    this.field.el.classList.toggle('focus', on && this.sub === 'search');
    this.toggle.classList.toggle('focus', on && this.sub === 'toggle');
    this.epgPickBtn.classList.toggle('focus', on && this.sub === 'epg_pick');
    this.markPreviewed();
  }

  /** A categoria aberta fica marcada (fundo, sem borda: borda é foco) e dá nome à coluna. */
  private markCategory(): void {
    const name = this.cats.find((c) => c.id === this.catId)?.name;
    this.catTitle.textContent = name ? `${tr('nav.live')}  ·  ${name}` : tr('nav.live');
    this.catView.el.querySelectorAll<HTMLElement>('[data-i]').forEach((cell) => cell.classList.toggle('current', this.cats[Number(cell.getAttribute('data-i'))]?.id === this.catId));
    this.catChips?.setSelected(this.catId, true);
  }

  /** O canal em foco é o da prévia, mas o foco visível está em outro lugar. */
  private previewElsewhere(): boolean {
    return this.sub === 'epg_pick' || (this.sub === 'channels' && this.zone !== 'content');
  }

  private channelRowClass(i: number): string {
    return 'vcell row focusable' + (i === this.chView?.focusIndex && this.previewElsewhere() ? ' current' : '');
  }

  /** O canal da prévia continua marcado quando o foco vai para outro lugar. */
  private markPreviewed(): void {
    this.previewedRow?.classList.remove('current');
    this.previewedRow = this.previewElsewhere() ? this.chView.el.querySelector(`[data-i="${this.chView.focusIndex}"]`) : null;
    this.previewedRow?.classList.add('current');
  }

  private focused(): Item | undefined {
    const i = this.chView.focusIndex;
    return this.results ? this.results[i] : this.cache?.get(i);
  }

  private updateSide(): void {
    const it = this.focused();
    clear(this.epgBox);
    if (!it) {
      this.epgBox.appendChild(h('div', { class: 'muted', text: tr('live.select_channel') }));
      return;
    }
    const nn = this.nowNextOf(it);
    if (nn?.now) {
      this.epgBox.appendChild(h('div', { class: 'epg-label', text: tr('live.now') }));
      this.epgBox.appendChild(h('div', { class: 'epg-title', text: nn.now.t }));
      this.epgBox.appendChild(h('div', { class: 'epg-time', text: `${fmtClock(nn.now.s)} – ${fmtClock(nn.now.e)}` }));
      if (nn.now.p !== undefined) {
        this.epgBox.appendChild(h('div', { class: 'mini-progress epg-progress' }, h('i', { style: { width: `${Math.round(nn.now.p * 100)}%` } })));
      }
      if (nn.next) {
        this.epgBox.appendChild(h('div', { class: 'epg-label epg-next-label', text: tr('live.next') }));
        this.epgBox.appendChild(h('div', { class: 'epg-next', text: `${fmtClock(nn.next.s)} ${nn.next.t}` }));
      }
    } else {
      this.epgBox.appendChild(h('div', { class: 'muted', text: tr('live.no_epg') }));
    }
    this.epgBox.appendChild(this.epgPickBtn);
  }

  /** De onde vem a programação do canal; aparece no diálogo de vínculo, não na prévia. */
  private bindingText(it: Item): string {
    const binding = this.ctx.epg.channelBinding(it.id);
    if (!binding) return tr('epg.bind_none');
    const rule = binding.manual ? 'manual' : binding.rule || binding.method || 'name';
    const ruleLabel = tr(hasKey('epg.rule_' + rule) ? 'epg.rule_' + rule : 'epg.rule_other');
    const source = shownSourceName(binding.source_name);
    return `${tr('epg.bind_current', binding.epg_display_name || binding.epg_id, ruleLabel)}${source ? ` · ${source}` : ''}`;
  }

  private openEpgPicker(it: Item): void {
    const epg = this.ctx.epg;
    const binding = epg.channelBinding(it.id);
    const input = document.createElement('input');
    input.type = 'text';
    input.placeholder = tr('epg.bind_search');
    input.autocomplete = 'off';
    input.className = 'epg-pick-input';

    const listEl = h('div', { class: 'choose-list epg-pick-list' });
    let items: { label: string; epgId: string | null; sourceId?: string | null; active?: boolean }[] = [];
    let rows: HTMLElement[] = [];
    let focusZone: 'input' | 'list' = 'list';
    let idx = 0;
    let debounceTimer: ReturnType<typeof setTimeout> | null = null;

    const clearDebounce = () => {
      if (debounceTimer !== null) {
        clearTimeout(debounceTimer);
        debounceTimer = null;
      }
    };

    const paint = () => {
      input.classList.toggle('focus', focusZone === 'input');
      rows.forEach((r, i) => r.classList.toggle('focus', focusZone === 'list' && i === idx));
      const cur = rows[idx];
      if (cur) listEl.scrollTop = Math.max(0, cur.offsetTop - 140);
    };

    const pickAt = async (pos: number) => {
      const item = items[pos];
      if (!item) return;
      clearDebounce();
      this.ctx.modal.closeTop();
      try {
        if (item.epgId === null) {
          epg.clearChannelOverride(it.id);
        } else {
          await epg.setChannelOverride(it.id, item.epgId, item.sourceId ?? null);
        }
        this.epgCache.delete(it.id);
        this.chView.refreshVisible();
        this.updateSide();
      } catch (e) {
        this.ctx.toast(epgErrorText(e instanceof Error ? e.message : String(e), this.ctx.core.raw));
      }
    };

    const refreshList = () => {
      clearDebounce();
      clear(listEl);
      let cands: EpgChannelCandidate[] = [];
      try {
        cands = epg.channelCandidates(it.id, input.value.trim(), 30);
      } catch (e) {
        this.ctx.toast(epgErrorText(e instanceof Error ? e.message : String(e), this.ctx.core.raw));
      }
      items = [];
      if (binding?.manual || binding?.is_manual) {
        items.push({ label: tr('epg.bind_reset'), epgId: null, active: false });
      }
      for (const c of cands) {
        const source = shownSourceName(c.source_name);
        const src = source ? ` [${source}]` : '';
        const cnt = c.future_programs > 0 ? ` (${c.future_programs})` : '';
        const selected = binding?.epg_id === c.epg_id && (!c.source_id || c.source_id === binding.source_id);
        items.push({
          label: `${selected ? '● ' : ''}${c.display_name}${src}${cnt}`,
          epgId: c.epg_id,
          sourceId: c.source_id ?? null,
          active: selected,
        });
      }
      if (items.length === 0) {
        listEl.appendChild(h('div', { class: 'muted', style: { padding: '14px' }, text: tr('epg.bind_empty') }));
        rows = [];
        idx = 0;
        paint();
        return;
      }
      idx = Math.max(0, items.findIndex((x) => x.active));
      rows = items.map((opt, i) => {
        const row = h('div', { class: 'setting epg-cand-row focusable', text: opt.label });
        row.addEventListener('mouseenter', () => {
          focusZone = 'list';
          idx = i;
          paint();
        });
        row.addEventListener('click', () => {
          idx = i;
          void pickAt(i);
        });
        listEl.appendChild(row);
        return row;
      });
      paint();
    };

    // Debounce de 300 ms para não disparar busca a cada tecla na TV.
    input.addEventListener('input', () => {
      clearDebounce();
      debounceTimer = setTimeout(() => {
        refreshList();
      }, 300);
    });
    input.addEventListener('focus', () => {
      focusZone = 'input';
      paint();
    });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === 'ArrowDown') {
        e.preventDefault();
        e.stopPropagation();
        input.blur();
        refreshList();
        if (rows.length > 0) focusZone = 'list';
        paint();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        input.blur();
        clearDebounce();
        this.ctx.modal.closeTop();
      }
    });

    refreshList();
    const box = h('div', { class: 'modal epg-pick-modal' }, h('h2', { text: `${tr('epg.bind_title')} — ${it.name}` }),
      h('div', { class: 'muted epg-bind-meta', text: this.bindingText(it) }), input, listEl);

    const m: ModalBase = {
      el: box,
      close: () => clearDebounce(),
      onKey: (k) => {
        if (k === 'back') {
          clearDebounce();
          this.ctx.modal.closeTop();
          return true;
        }
        if (focusZone === 'input') {
          if (k === 'down') {
            input.blur();
            refreshList();
            if (rows.length > 0) focusZone = 'list';
            paint();
            return true;
          }
          if (k === 'ok') {
            refreshList();
            return true;
          }
          return true;
        }
        switch (k) {
          case 'up':
            if (idx <= 0) {
              focusZone = 'input';
              paint();
              setTimeout(() => focusForTyping(input), 0);
            } else {
              idx--;
              paint();
            }
            return true;
          case 'down':
            if (rows.length > 0) {
              idx = Math.min(rows.length - 1, idx + 1);
              paint();
            }
            return true;
          case 'ok':
            void pickAt(idx);
            return true;
          default:
            return true;
        }
      },
    };
    this.ctx.modal.show(m);
  }

  private schedulePreview(): void {
    if (this.timer) clearTimeout(this.timer);
    if (!this.ctx.snap().settings.preview || !profile().livePreview) return;
    if (this.zone !== 'content' || this.sub !== 'channels') return;
    const it = this.focused();
    if (!it) return;
    this.paintPreview();
    this.timer = setTimeout(() => {
      const nowIt = this.focused();
      if (!nowIt || nowIt.id !== it.id) return;
      if (this.zone !== 'content' || (this.sub !== 'channels' && this.sub !== 'epg_pick')) return;
      const r = baseRectOf(this.previewBox);
      if (r.w === 0) return;
      this.previewId = it.id;
      this.ctx.playback.preview(it.id, r);
    }, 350);
  }

  /**
   * No computador o primeiro clique num canal o abre na prévia; o segundo (ou o clique na prévia) vai
   * para a tela cheia sem abrir outra conexão. Devolve `false` quando é para ir direto à tela cheia.
   */
  private previewPicked(): boolean {
    const it = this.focused();
    if (!(isDesktopUi() || isTouchUi()) || !it || !this.ctx.snap().settings.preview || !profile().livePreview) return false;
    // num duplo clique a prévia ainda nem começou: vale o canal já pedido
    const current = this.ctx.playback.currentId === it.id;
    if (current ? this.ctx.playback.state !== 'error' : this.pickedId === it.id) return false;
    this.pickedId = it.id;
    if (this.chView.itemCount === 0 || this.cats[this.catView.focusIndex]?.locked) return false;
    this.updateSide();
    this.schedulePreview();
    return true;
  }

  private fitPreview(): void {
    const box = baseRectOf(this.previewBox);
    if (box.w > 0 && this.previewId && this.ctx.playback.currentId === this.previewId && this.ctx.snap().screen !== 'player') this.ctx.playback.setRect(box);
  }

  private paintPreview(): void {
    const player = this.ctx.playback;
    const current = this.focused()?.id === player.currentId;
    const message = current && player.state === 'error' ? tr('live.preview_unavailable')
      : current && (player.state === 'loading' || player.state === 'buffering') ? tr('live.preview_loading')
      : current && player.state === 'playing' ? '' : tr('live.press_ok');
    if (isDesktopUi()) {
      const showingVideo = current && (player.state === 'playing' || player.state === 'buffering');
      this.previewBox.classList.toggle('preview-opaque', !showingVideo);
    }
    const placeholder = this.previewBox.querySelector('.ph');
    if (placeholder) placeholder.textContent = message;
  }

  private playFocused(): void {
    const it = this.focused();
    if (!it) return;
    // uma prévia ainda por começar não pode abrir depois da tela cheia
    if (this.timer) clearTimeout(this.timer);
    lastPlayedFocus = { profile: profileIdentityKey(this.ctx), id: it.id, category: this.catId, index: this.chView.focusIndex, query: this.field.value(), allCats: this.allCats };
    this.ctx.playItem(it.id);
  }

  private pickCategory(): void {
    const c = this.cats[this.catView.focusIndex];
    if (!c) return;
    this.selectCategory(c.id);
    if (this.chView.itemCount > 0) this.setSub('channels');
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
          case 'down':
            if (this.chView.itemCount > 0) this.setSub('channels');
            return true;
          default:
            return true;
        }
      case 'epg_pick':
        switch (k) {
          case 'left':
          case 'back':
            this.setSub('channels');
            return true;
          case 'ok': {
            const it = this.focused();
            if (it) this.openEpgPicker(it);
            return true;
          }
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
      case 'right':
        if (this.focused()) {
          this.setSub('epg_pick');
          return true;
        }
        return false;
      case 'blue': {
        if (this.selecting) {
          if (!this.selected.size) return true;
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
        }
        const it = this.focused();
        if (it) this.openEpgPicker(it);
        return true;
      }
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
