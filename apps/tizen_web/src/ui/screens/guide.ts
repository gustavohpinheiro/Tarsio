// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Guia: grade tempo x canais virtualizada e "Agora no ar por tema" (janela de 6 h, sem servidor). */

import { verticalElement } from '../spatial';

import type { LogicalKey } from '../../input/keys';
import type { EpgTopicId, Item, ProgramInfo, TopicProgrammeItem } from '../../types';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { appendCover } from '../cover';
import { MainScreen } from '../shell';
import { fmtClock, tr } from '../strings';
import { isDesktopUi } from '../desktopmode';
import { isFluidUi, isMobileUi, isTouchUi } from '../touch';
import { dragScroll } from '../drag';
import { PageCache, VirtualView } from '../virtual';

const WINDOW_MIN = 180;
const SLOTS_W = 1180;
/** Grade estreita (celular em pé): menos horas, para os títulos caberem. */
const NARROW_SLOTS_W = 360;
const NARROW_WINDOW_MIN = 90;
const PPM = SLOTS_W / WINDOW_MIN;

type GuideMode = 'schedule' | EpgTopicId;

const MODES: { id: GuideMode; labelKey: string }[] = [
  { id: 'schedule', labelKey: 'guide.tab_channels' },
  { id: 'sports', labelKey: 'guide.tab_sports' },
  { id: 'movies', labelKey: 'guide.tab_movies' },
  { id: 'series', labelKey: 'guide.tab_series' },
  { id: 'news', labelKey: 'guide.tab_news' },
  { id: 'kids', labelKey: 'guide.tab_kids' },
  { id: 'documentaries', labelKey: 'guide.tab_documentaries' },
];

/** Início da janela alinhado a 30 minutos. */
export function alignWindow(nowSec: number): number {
  return Math.floor(nowSec / 1800) * 1800 - 1800;
}

/** Layout de um programa dentro da janela [start, start+WINDOW). Devolve `null` se fora dela. */
export function slotLayout(
  p: { s: number; e: number },
  winStart: number,
  ppm = PPM,
  windowMin = WINDOW_MIN,
): { left: number; width: number } | null {
  const winEnd = winStart + windowMin * 60;
  if (p.e <= winStart || p.s >= winEnd) return null;
  const s = Math.max(p.s, winStart);
  const e = Math.min(p.e, winEnd);
  return { left: ((s - winStart) / 60) * ppm, width: Math.max(8, ((e - s) / 60) * ppm - 4) };
}

export class GuideScreen extends MainScreen {
  private cache: PageCache<Item>;
  private view: VirtualView<Item>;
  private topicView: VirtualView<TopicProgrammeItem>;
  private winStart: number;
  private cursor: number;
  private head: HTMLElement;
  private scheduleWrap: HTMLElement;
  private topicWrap: HTMLElement;
  private tabsBar: HTMLElement;
  private navBar: HTMLElement | null = null;
  private modBar: HTMLElement;
  private empty: HTMLElement;
  private topicEmpty: HTMLElement;
  /** Posição da linha de agora dentro da grade; null quando fora da janela. */
  private nowX: number | null = null;
  /** Largura da coluna dos canais e da linha do tempo (no computador, segue a janela). */
  private readonly channelColumn = isMobileUi() ? 104 : isDesktopUi() ? 208 : 260;
  private slotsW = SLOTS_W;
  private windowMin = WINDOW_MIN;

  private mode: GuideMode = 'schedule';
  private focusArea: 'tabs' | 'mods' | 'body' = 'body';
  private tabIdx = 0;
  private modIdx = 0;
  private modalityFilter: string | null = null;
  private availModalities: string[] = [];
  private topicCounts: Record<string, number> = {};
  private topicItems: TopicProgrammeItem[] = [];
  private indexingPoll: ReturnType<typeof setInterval> | null = null;

  constructor(ctx: Ctx) {
    super(ctx, 'guide');
    const now = ctx.nowSec();
    this.winStart = alignWindow(now);
    this.cursor = now;
    this.cache = new PageCache<Item>((o, l) => ctx.core.page('live', '', o, l));
    this.head = h('div', { class: 'guide-head' });
    this.tabsBar = h('div', { class: 'guide-tabs' });
    this.modBar = h('div', { class: 'guide-mods' });
    this.empty = h('div', { class: 'muted', style: { fontSize: '26px', margin: '12px 0' }, text: tr('guide.no_epg') });
    this.topicEmpty = h('div', { class: 'muted', style: { fontSize: '26px', margin: '18px 0' }, text: tr('guide.topic_empty') });

    this.view = new VirtualView<Item>({
      rowH: 76,
      desktop: { rowH: 48 },
      viewportH: 740,
      showPosition: true,
      render: (el, it) => this.renderRow(el, it),
      onHover: (i) => {
        this.enterContent();
        this.focusArea = 'body';
        this.paintBars();
        if (this.view.focusIndex !== i) {
          this.view.setFocus(i, false);
          this.view.refreshVisible();
        }
      },
      onPick: (i) => {
        this.enterContent();
        this.focusArea = 'body';
        this.view.setFocus(i, false);
        this.contentKey('ok');
      },
    });

    this.topicView = new VirtualView<TopicProgrammeItem>({
      rowH: 88,
      desktop: { rowH: 68 },
      viewportH: 700,
      focusRerender: true,
      showPosition: true,
      render: (el, it) => this.renderTopicRow(el, it),
      onHover: (i) => {
        this.enterContent();
        this.focusArea = 'body';
        this.paintBars();
        if (this.topicView.focusIndex !== i) {
          this.topicView.setFocus(i, false);
        }
      },
      onPick: (i) => {
        this.enterContent();
        this.focusArea = 'body';
        this.topicView.setFocus(i, false);
        const item = this.topicItems[i];
        if (item) this.ctx.playItem(item.channel_id);
      },
    });

    // o dedo arrasta a grade no tempo, de meia em meia hora
    if (isTouchUi()) dragScroll(this.view.el, 'x', { noFling: true, move: () => {}, end: (total) => this.panTime(total) });
    if (isFluidUi() && typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.fitTimeline()).observe(this.view.el);

    this.scheduleWrap = h('div', { class: 'guide' }, this.head, this.view.el);
    this.topicWrap = h('div', { class: 'guide-topics' }, this.topicEmpty, this.topicView.el);

    let topBar: HTMLElement = this.tabsBar;
    if (isDesktopUi()) {
      const prevBtn = h('span', { class: 'chip', text: '‹ −1 h', attrs: { title: '−1 h' } });
      const nowBtn = h('span', { class: 'chip', text: tr('live.now') });
      const nextBtn = h('span', { class: 'chip', text: '+1 h ›', attrs: { title: '+1 h' } });
      prevBtn.addEventListener('click', () => this.shiftWindow(-3600));
      nowBtn.addEventListener('click', () => this.shiftWindow(null));
      nextBtn.addEventListener('click', () => this.shiftWindow(3600));
      this.navBar = h('div', { class: 'guide-nav' }, prevBtn, nowBtn, nextBtn);
      topBar = h('div', { class: 'guide-top' }, this.tabsBar, this.navBar);
      this.scheduleWrap.addEventListener('wheel', (e) => {
        if (!e.shiftKey && Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
        const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
        if (!delta) return;
        e.preventDefault();
        this.shiftWindow(delta > 0 ? 3600 : -3600);
      }, { passive: false });
    }

    this.content.appendChild(h('h1', { text: tr('guide.title') }));
    this.content.appendChild(topBar);
    this.content.appendChild(this.modBar);
    this.content.appendChild(this.empty);
    this.content.appendChild(this.scheduleWrap);
    this.content.appendChild(this.topicWrap);
    this.build();
  }

  refresh(): void {
    this.build();
  }

  onHide(): void {
    this.stopIndexingPoll();
  }

  private stopIndexingPoll(): void {
    if (this.indexingPoll !== null) {
      clearInterval(this.indexingPoll);
      this.indexingPoll = null;
    }
  }

  private ensureIndexingPoll(): void {
    if (this.indexingPoll !== null) return;
    this.indexingPoll = setInterval(() => {
      if (this.mode === 'schedule') {
        this.stopIndexingPoll();
        return;
      }
      if (this.ctx.epg.isTopicIndexReady()) {
        this.stopIndexingPoll();
        this.loadTopic(this.mode);
      }
    }, 350);
  }

  private build(): void {
    const counts = this.ctx.snap().counts;
    this.empty.style.display = counts.epg_matched === 0 && this.mode === 'schedule' ? 'block' : 'none';
    if (this.mode === 'schedule') {
      this.stopIndexingPoll();
      this.scheduleWrap.style.display = '';
      this.topicWrap.style.display = 'none';
      this.modBar.style.display = 'none';
      this.cache.reset();
      this.drawHead();
      this.view.setData(counts.live, (i) => this.cache.get(i));
      this.view.setFocus(Math.min(Math.max(0, this.view.focusIndex), Math.max(0, counts.live - 1)));
      this.paintBars();
      this.zoneChanged();
    } else {
      this.scheduleWrap.style.display = 'none';
      this.topicWrap.style.display = '';
      this.loadTopic(this.mode);
    }
  }

  private loadTopic(topic: EpgTopicId): void {
    // Nunca mostra "nenhum programa" enquanto a indexação das 6 h ainda está em andamento.
    if (!this.ctx.epg.isTopicIndexReady()) {
      this.topicItems = [];
      this.availModalities = [];
      this.topicView.setData(0, () => undefined);
      this.topicView.el.style.display = 'none';
      this.topicEmpty.textContent = tr('guide.indexing');
      this.topicEmpty.style.display = 'block';
      this.paintBars();
      this.zoneChanged();
      this.ensureIndexingPoll();
      return;
    }

    const res = this.ctx.epg.topicNow(topic, topic === 'sports' ? this.modalityFilter : null, 0, 200);
    this.topicCounts = res.topic_counts ?? {};
    this.availModalities = res.available_modalities ?? res.sport_modalities ?? [];
    if (!res.index_ready && res.ready === false) {
      this.topicItems = [];
      this.topicView.setData(0, () => undefined);
      this.topicView.el.style.display = 'none';
      this.topicEmpty.textContent = tr('guide.indexing');
      this.topicEmpty.style.display = 'block';
      this.paintBars();
      this.zoneChanged();
      this.ensureIndexingPoll();
      return;
    }

    this.stopIndexingPoll();
    this.topicItems = res.items ?? [];
    this.topicView.setData(this.topicItems.length, (i) => this.topicItems[i]);
    if (this.topicItems.length === 0) {
      this.topicEmpty.textContent = tr('guide.topic_empty');
      this.topicEmpty.style.display = 'block';
      this.topicView.el.style.display = 'none';
    } else {
      this.topicEmpty.style.display = 'none';
      this.topicView.el.style.display = 'block';
    }
    this.paintBars();
    this.zoneChanged();
  }

  private paintBars(): void {
    clear(this.tabsBar);
    const on = this.zone === 'content';
    MODES.forEach((m, i) => {
      const count = m.id !== 'schedule' ? this.topicCounts[m.id] : undefined;
      const text = count !== undefined && count > 0 ? `${tr(m.labelKey)} (${count})` : tr(m.labelKey);
      const chip = h('span', {
        class:
          'chip focusable' +
          (this.mode === m.id ? ' on' : '') +
          (on && this.focusArea === 'tabs' && this.tabIdx === i ? ' focus' : ''),
        text,
      });
      chip.addEventListener('mouseenter', () => {
        this.enterContent();
        this.focusArea = 'tabs';
        this.tabIdx = i;
        this.paintBars();
      });
      chip.addEventListener('click', () => {
        this.enterContent();
        this.tabIdx = i;
        this.selectMode(m.id);
      });
      this.tabsBar.appendChild(chip);
    });

    clear(this.modBar);
    if (this.navBar) this.navBar.style.display = this.mode === 'schedule' ? 'flex' : 'none';
    if (this.mode === 'sports' && this.availModalities.length > 0) {
      this.modBar.style.display = 'flex';
      const mods: { id: string | null; label: string }[] = [
        { id: null, label: tr('guide.mod_all') },
        ...this.availModalities.map((id) => ({ id, label: tr('guide.mod_' + id) })),
      ];
      mods.forEach((mod, i) => {
        const chip = h('span', {
          class:
            'chip mod-chip focusable' +
            (this.modalityFilter === mod.id ? ' on' : '') +
            (on && this.focusArea === 'mods' && this.modIdx === i ? ' focus' : ''),
          text: mod.label,
        });
        chip.addEventListener('mouseenter', () => {
          this.enterContent();
          this.focusArea = 'mods';
          this.modIdx = i;
          this.paintBars();
        });
        chip.addEventListener('click', () => {
          this.enterContent();
          this.modIdx = i;
          this.modalityFilter = mod.id;
          this.loadTopic('sports');
        });
        this.modBar.appendChild(chip);
      });
    } else {
      this.modBar.style.display = 'none';
    }
  }

  private selectMode(m: GuideMode): void {
    this.mode = m;
    if (m !== 'sports') {
      this.modalityFilter = null;
      this.modIdx = 0;
    }
    this.build();
  }

  private get ppm(): number {
    return this.slotsW / this.windowMin;
  }

  private shiftWindow(deltaSec: number | null): void {
    const now = this.ctx.nowSec();
    if (deltaSec === null) {
      this.winStart = alignWindow(now);
      this.cursor = now;
    } else {
      this.winStart += deltaSec;
      const winEnd = this.winStart + WINDOW_MIN * 60 - 1;
      if (this.cursor < this.winStart || this.cursor > winEnd) this.cursor = this.winStart + 1800;
    }
    this.drawHead();
    this.view.refreshVisible();
  }

  private fitTimeline(): void {
    const width = this.view.el.clientWidth - this.channelColumn - 10;
    if (width <= 0 || width === this.slotsW) return;
    this.slotsW = width;
    this.windowMin = isMobileUi() && width < NARROW_SLOTS_W ? NARROW_WINDOW_MIN : WINDOW_MIN;
    this.drawHead();
    this.view.refreshVisible();
  }

  private panTime(pixels: number): void {
    const half = Math.round(pixels / this.ppm / 30) || Math.sign(pixels);
    this.winStart += half * 1800;
    this.cursor += half * 1800;
    this.drawHead();
    this.view.refreshVisible();
  }

  private drawHead(): void {
    clear(this.head);
    for (let m = 0; m < this.windowMin; m += 30) {
      const t = h('div', { class: 'tick', text: fmtClock(this.winStart + m * 60) });
      t.style.left = `${m * this.ppm}px`;
      this.head.appendChild(t);
    }
    const x = ((this.ctx.nowSec() - this.winStart) / 60) * this.ppm;
    this.nowX = x >= 0 && x <= this.slotsW ? x : null;
  }

  private programmes(it: Item): ProgramInfo[] {
    const to = this.winStart + this.windowMin * 60;
    return this.ctx.core.epgWindow([it.id], this.winStart, to)[it.id] ?? [];
  }

  private renderRow(el: HTMLElement, it: Item | undefined): void {
    el.className = 'vcell guide-row';
    el.textContent = '';
    if (!it) return;
    el.appendChild(
      h('div', { class: 'guide-ch' }, h('span', { class: 'accent', text: it.n ? String(it.n) : '' }), h('span', { class: 'ell', text: it.name })),
    );
    const slots = h('div', { class: 'guide-slots' });
    const now = this.ctx.nowSec();
    const list = this.programmes(it);
    const focusedRow = this.view.focusIndex >= 0 && this.cache.get(this.view.focusIndex)?.id === it.id;
    const activeRow = focusedRow && this.zone === 'content' && this.focusArea === 'body';
    if (list.length === 0) {
      const s = h('div', { class: 'slot focusable' + (activeRow ? ' focus' : '') }, h('div', { text: tr('guide.no_programme') }));
      s.style.left = '0px';
      s.style.width = `${this.slotsW - 4}px`;
      s.style.color = 'var(--muted)';
      slots.appendChild(s);
    }
    for (const p of list) {
      const lay = slotLayout(p, this.winStart, this.ppm, this.windowMin);
      if (!lay) continue;
      const selected = activeRow && this.cursor >= p.s && this.cursor < p.e;
      const scheduled = !!this.ctx.recorder?.list().some(
        (r) => r.channel_id === it.id && r.started_at === p.s && (r.status === 'scheduled' || r.status === 'recording'),
      );
      const s = h(
        'div',
        { class: 'slot focusable' + (p.s <= now && now < p.e ? ' now' : '') + (selected ? ' focus' : '') + (scheduled ? ' rec-scheduled' : '') },
        h('div', { class: 'ell', text: (scheduled ? '● REC ' : '') + p.t }),
        h('div', { class: 'ts', text: `${fmtClock(p.s)}–${fmtClock(p.e)}` }),
      );
      s.style.left = `${lay.left}px`;
      s.style.width = `${lay.width}px`;
      if (isDesktopUi()) s.addEventListener('click', () => { this.cursor = Math.max(this.winStart, p.s); });
      slots.appendChild(s);
    }
    // um trecho por canal: assim a linha passa sob o texto e acaba no último canal
    if (this.nowX !== null) {
      const line = h('div', { class: 'now-line' });
      line.style.left = `${this.nowX}px`;
      slots.appendChild(line);
    }
    el.appendChild(slots);
  }

  private renderTopicRow(el: HTMLElement, it: TopicProgrammeItem | undefined): void {
    el.className = 'vcell row topic-row focusable';
    el.textContent = '';
    if (!it) return;
    el.appendChild(h('span', { class: 'num', text: it.channel_number ? String(it.channel_number) : '' }));
    if (!this.ctx.isLight()) {
      const logoBox = h('div', { class: 'logo-box' });
      appendCover(logoBox, it.channel_logo, 56, 56, 'logo', 'live');
      el.appendChild(logoBox);
    }
    const badge = it.sport_modality ? tr('guide.mod_' + it.sport_modality) : (it.category ?? '');
    const pct = Math.max(0, Math.min(100, Math.round((it.progress ?? 0) * 100)));
    el.appendChild(
      h(
        'div',
        { class: 'topic-main' },
        h(
          'div',
          { class: 'topic-top' },
          h('span', { class: 'topic-ch ell', text: it.channel_name }),
          badge ? h('span', { class: 'topic-badge', text: badge }) : null,
          h('span', { class: 'topic-time', text: `${fmtClock(it.start)}–${fmtClock(it.stop)}` }),
        ),
        h('div', { class: 'topic-prog ell', text: it.title }),
        h('div', { class: 'mini-progress topic-progbar' }, h('i', { style: { width: `${pct}%` } })),
      ),
    );
  }

  protected zoneChanged(): void {
    this.view.setActive(this.zone === 'content' && this.mode === 'schedule' && this.focusArea === 'body');
    this.topicView.setActive(this.zone === 'content' && this.mode !== 'schedule' && this.focusArea === 'body');
    this.view.refreshVisible();
    this.topicView.refreshVisible();
    this.paintBars();
  }

  private current(): { it: Item; prog: ProgramInfo | null } | null {
    const it = this.cache.get(this.view.focusIndex);
    if (!it) return null;
    const prog = this.programmes(it).find((p) => this.cursor >= p.s && this.cursor < p.e) ?? null;
    return { it, prog };
  }

  private hasMods(): boolean {
    return this.mode === 'sports' && this.availModalities.length > 0;
  }

  protected contentKey(k: LogicalKey): boolean {
    if (this.focusArea === 'tabs') {
      if (k === 'up' || k === 'down') {
        const next = verticalElement(Array.from(this.tabsBar.children) as HTMLElement[], this.tabIdx, k);
        if (next >= 0) { this.tabIdx = next; this.paintBars(); return true; }
      }
      switch (k) {
        case 'left':
          if (this.tabIdx === 0) return false;
          this.tabIdx--;
          this.paintBars();
          return true;
        case 'right':
          this.tabIdx = Math.min(MODES.length - 1, this.tabIdx + 1);
          this.paintBars();
          return true;
        case 'ok':
          this.selectMode(MODES[this.tabIdx].id);
          return true;
        case 'down':
          if (this.hasMods()) {
            this.focusArea = 'mods';
            this.paintBars();
            return true;
          }
          if ((this.mode === 'schedule' && this.cache.total > 0) || (this.mode !== 'schedule' && this.topicItems.length > 0)) {
            this.focusArea = 'body';
            this.zoneChanged();
            return true;
          }
          return true;
        default:
          return false;
      }
    }

    if (this.focusArea === 'mods') {
      const modCount = this.availModalities.length + 1;
      if (k === 'up' || k === 'down') {
        const next = verticalElement(Array.from(this.modBar.children) as HTMLElement[], this.modIdx, k);
        if (next >= 0) { this.modIdx = next; this.paintBars(); return true; }
      }
      switch (k) {
        case 'left':
          if (this.modIdx === 0) return false;
          this.modIdx--;
          this.paintBars();
          return true;
        case 'right':
          this.modIdx = Math.min(modCount - 1, this.modIdx + 1);
          this.paintBars();
          return true;
        case 'up':
          this.focusArea = 'tabs';
          this.paintBars();
          return true;
        case 'down':
          if (this.topicItems.length > 0) {
            this.focusArea = 'body';
            this.zoneChanged();
          }
          return true;
        case 'ok':
          this.modalityFilter = this.modIdx === 0 ? null : (this.availModalities[this.modIdx - 1] ?? null);
          this.loadTopic('sports');
          return true;
        default:
          return false;
      }
    }

    if (this.mode !== 'schedule') {
      const tv = this.topicView;
      switch (k) {
        case 'up':
          if (tv.focusIndex <= 0) {
            this.focusArea = this.hasMods() ? 'mods' : 'tabs';
            this.zoneChanged();
            return true;
          }
          tv.setFocus(tv.focusIndex - 1);
          return true;
        case 'down':
          tv.setFocus(tv.focusIndex + 1);
          return true;
        case 'ch_up':
        case 'ch_down':
          tv.setFocus(tv.focusIndex + (k === 'ch_up' ? -8 : 8));
          return true;
        case 'ok': {
          const item = this.topicItems[tv.focusIndex];
          if (item) this.ctx.playItem(item.channel_id);
          return true;
        }
        default:
          return false;
      }
    }

    const v = this.view;
    switch (k) {
      case 'up':
        if (v.focusIndex <= 0) {
          this.focusArea = 'tabs';
          this.zoneChanged();
          return true;
        }
        v.setFocus(v.focusIndex - 1);
        v.refreshVisible();
        return true;
      case 'down':
        v.setFocus(v.focusIndex + 1);
        v.refreshVisible();
        return true;
      case 'ch_up':
      case 'ch_down':
        v.setFocus(v.focusIndex + (k === 'ch_up' ? -8 : 8));
        v.refreshVisible();
        return true;
      case 'left': {
        const c = this.current();
        if (!c || !c.prog) {
          this.cursor -= 1800;
        } else {
          const prev = this.programmes(c.it).filter((p) => p.e <= c.prog!.s).pop();
          if (!prev && c.prog.s <= this.winStart) {
            this.winStart -= 3600;
            this.cursor = c.prog.s - 1;
            this.drawHead();
            v.refreshVisible();
            return true;
          }
          this.cursor = prev ? prev.s : c.prog.s - 1;
        }
        if (this.cursor < this.winStart) {
          this.winStart -= 3600;
          this.drawHead();
        }
        v.refreshVisible();
        return true;
      }
      case 'right': {
        const c = this.current();
        const winEnd = this.winStart + this.windowMin * 60;
        if (!c || !c.prog) this.cursor += 1800;
        else this.cursor = c.prog.e;
        if (this.cursor >= winEnd) {
          this.winStart += 3600;
          this.drawHead();
        }
        v.refreshVisible();
        return true;
      }
      case 'red': {
        const c = this.current();
        if (!c || !this.ctx.recorder?.isRecordingEnabled()) return false;
        const now = this.ctx.nowSec();
        if (c.prog && c.prog.s > now) {
          this.ctx.scheduleRecording?.(c.it, c.prog);
          this.view.refreshVisible();
        } else {
          this.ctx.startOrToggleRecording?.(c.it, c.prog?.t ?? null, c.prog?.e ?? null);
        }
        return true;
      }
      case 'ok': {
        const c = this.current();
        if (!c) return true;
        const now = this.ctx.nowSec();
        if (c.prog && c.prog.s > now && this.ctx.recorder?.isRecordingEnabled()) {
          this.ctx.modal.choose(
            `${c.it.name} · ${c.prog.t}`,
            [
              { label: tr('rec.watch_now'), value: 'watch' },
              { label: tr('rec.schedule_btn'), value: 'schedule' },
            ],
            (choice) => {
              if (choice === 'schedule') {
                this.ctx.scheduleRecording?.(c.it, c.prog!);
                this.view.refreshVisible();
              } else {
                this.ctx.playItem(c.it.id);
              }
            },
          );
          return true;
        }
        if (!c.prog || (c.prog.s <= now && now < c.prog.e) || c.prog.s > now) {
          this.ctx.playItem(c.it.id);
        } else if ((c.it.catchup ?? 0) > 0) {
          try {
            const url = this.ctx.core.catchupUrl(c.it.id, c.prog.s, c.prog.e, now);
            this.ctx.playCatchup(c.it.id, url);
          } catch (e) {
            this.ctx.toast(tr('player.catchup_fail', e instanceof Error ? e.message : String(e)));
          }
        } else this.ctx.toast(tr('player.catchup_none'));
        return true;
      }
      default:
        return false;
    }
  }
}
