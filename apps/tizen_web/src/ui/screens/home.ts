// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Início: área de destaque (hero) com a arte do item focado e faixas horizontais — Continuar
 * assistindo, Favoritos, Canais recentes, Filmes e Séries. Esqueletos enquanto carrega e estado
 * vazio com chamada para adicionar fonte. No Modo leve: sem imagens e sem transições.
 */

import { clampPercent } from '../../core/progress';
import { yieldToUi } from '../../core/imdb';
import type { LogicalKey } from '../../input/keys';
import { episodeTag, type ResumeEntry } from '../../core/resume';
import type { Item, SourceInfo } from '../../types';
import { cardOfContinue, cardOfItem, fillCard, resolveContinueItem, type CardData } from '../cards';
import { readProfileKeys, type Ctx } from '../ctx';
import { clear, h, ICONS } from '../dom';
import { appendCover } from '../cover';
import { releaseImages } from '../img';
import { loadingIndicator } from '../loading';
import { DESKTOP_CAPTION_H } from '../virtual';
import { isDesktopUi } from '../desktopmode';
import { isFluidUi, isMobileUi, isTouchUi } from '../touch';
import { dragScroll } from '../drag';
import { HRail } from '../rail';
import { profile } from '../perfstate';
import { MainScreen } from '../shell';
import { fmtDateTime, fmtDuration, fmtNumber, getLang, resolveSourceErrorMessage, tr, type Lang } from '../strings';
import { isListEnabled } from '../../core/source-gate';
import { toggleWatched, watchToggleClick } from '../watched';
import { removeContinue, removeRecentLive } from '../history';

// duas fileiras inteiras cabem abaixo do destaque (BLOCK_H também vale para `.rail-block` no CSS)
const CARD_W = 152;
const IMG_H = 228;
export const CARD_H = IMG_H + 80;
const GAP = 20;
export const BLOCK_H = 40 + CARD_H + 24 + 4;
const RAIL_W = 1544;
const DESKTOP_CARD_W = 160;
const DESKTOP_GAP = 16;
const MOBILE_CARD_W = 112;
const MOBILE_GAP = 8;

const recommendationCache = new WeakMap<object, { profile: string; signature: string; items: Item[] }>();

type RailId = 'news' | 'recommended' | 'because' | 'continue' | 'favorites' | 'recent' | 'movies' | 'series';

interface RailItem {
  card: CardData;
  item?: Item;
  entry?: ResumeEntry;
  kind: Item['kind'];
  name: string;
  meta: string;
  hasDuration: boolean;
  rating?: number | null;
  plot: string;
  art?: string | null;
}

interface RailState {
  id: RailId;
  title: string;
  items: RailItem[];
  view: HRail<RailItem>;
  countEl: HTMLElement;
}

export function formatHomeSync(sources: SourceInfo[], fetched: Record<string, number>, lang: Lang = getLang()): string {
  const synced = sources.map((s) => ({ name: s.name, at: fetched[s.id] ?? 0 }));
  if (!synced.some((s) => s.at > 0)) return tr('home.sync_never');
  if (sources.length <= 1) return tr('home.sync_one', fmtDateTime(synced[0].at, lang));
  const shown = synced.slice(0, 3).map((s) => `${s.name}: ${s.at > 0 ? fmtDateTime(s.at, lang) : '—'}`);
  if (synced.length > 3) shown.push(tr('home.sync_more', synced.length - 3));
  return tr('home.sync_multi', shown.join(' · '));
}

export function activateItem(ctx: Ctx, it: Item): void {
  if (it.kind === 'vod' || it.kind === 'series') ctx.openDetail(it);
  else ctx.playItem(it.id);
}

/** Navegação do destaque: `null` representa o foco na fileira. */
export function heroKey(focus: number | null, key: LogicalKey, firstRail: boolean, hasDetails = true): number | null | 'activate' | 'menu' | 'pass' {
  if (focus === null) return key === 'up' && firstRail ? 0 : null;
  if (key === 'ok') return 'activate';
  if (key === 'back' || key === 'down' || key === 'up') return null;
  if (key === 'left') return focus === 0 ? 'menu' : 0;
  if (key === 'right') return hasDetails ? 1 : 0;
  return 'pass';
}

export function showHomeSkeleton(loading: boolean, bootLoading: boolean, count: number): boolean {
  return loading || (bootLoading && count === 0);
}

export function runHeroAction(ctx: Pick<Ctx, 'playItem' | 'openDetail'>, it: { item?: Item; entry?: Pick<ResumeEntry, 'id'> }, index: number): void {
  if (index === 1) {
    if (it.item) {
      if (it.item.kind === 'live') ctx.playItem(it.item.id);
      else ctx.openDetail(it.item);
    }
  } else if (it.entry) ctx.playItem(it.entry.id, 'resume');
  else if (it.item?.kind === 'series') ctx.openDetail(it.item);
  else if (it.item) ctx.playItem(it.item.id);
}

/** Texto do botão principal do destaque: diz o que `runHeroAction` vai fazer com este item. */
export function heroWatchLabel(it: { item?: Item; entry?: Pick<ResumeEntry, 'pos'> }): string {
  if (it.entry) return tr('detail.continue_from', fmtDuration(it.entry.pos));
  return tr(it.item?.kind === 'series' ? 'detail.see_eps' : 'detail.watch');
}

export function metaOf(it: Item): string {
  const duration = it.dur && it.dur >= 60 ? `${Math.floor(it.dur / 3600) ? Math.floor(it.dur / 3600) + 'h ' : ''}${Math.floor(it.dur % 3600 / 60)}m` : '';
  const year = it.year ? String(it.year) : '';
  if (it.genres && it.genres.length > 0) {
    return [...it.genres.slice(0, 3), duration, year].filter(Boolean).join('  ·  ');
  }
  return [duration, year].filter(Boolean).join('  ·  ');
}

/** Restaura o índice de foco pela chave única do item na faixa (`entry.id` ou `card.id`); se ele saiu, escolhe o vizinho mais próximo. */
function restoreRailFocusIndex(previousItems: RailItem[], previousIndex: number, nextItems: RailItem[]): number {
  if (nextItems.length === 0) return 0;
  const nextIndexById = new Map<string, number>();
  for (let i = 0; i < nextItems.length; i++) nextIndexById.set(nextItems[i].entry?.id ?? nextItems[i].card.id, i);
  const currentId = previousItems[previousIndex]?.entry?.id ?? previousItems[previousIndex]?.card.id;
  if (currentId !== undefined) {
    const exact = nextIndexById.get(currentId);
    if (exact !== undefined) return exact;
  }
  for (let d = 1; d < previousItems.length; d++) {
    for (const offset of [d, -d]) {
      const item = previousItems[previousIndex + offset];
      const id = item?.entry?.id ?? item?.card.id;
      const idx = id !== undefined ? nextIndexById.get(id) : undefined;
      if (idx !== undefined) return idx;
    }
  }
  return Math.max(0, Math.min(previousIndex, nextItems.length - 1));
}

function railItemOfItem(ctx: Ctx, it: Item): RailItem {
  const card = cardOfItem(it, ctx.resume);
  return { card, item: it, kind: it.kind, name: card.name, meta: metaOf(it), hasDuration: !!it.dur && it.dur >= 60, rating: it.imdb?.r ?? it.rating, plot: it.plot ?? '', art: it.kind === 'live' ? it.logo : it.cover || it.logo };
}

function railItemOfEntry(c: Ctx, e: ResumeEntry): RailItem {
  const item = resolveContinueItem(c.core, e);
  const card = cardOfContinue(e, item, c.resume);
  const tag = episodeTag(e);
  const title = card.name;
  const pct = tr('home.pct_watched', clampPercent((e.pos / Math.max(1, e.dur)) * 100));
  const meta = item
    ? [metaOf(item), tag, tag ? e.name : '', pct].filter(Boolean).join('  ·  ')
    : [tag, tag ? e.name : '', pct].filter(Boolean).join('  ·  ');
  return {
    card,
    item: item ?? undefined,
    entry: e,
    kind: item ? item.kind : (e.kind === 'episode' ? 'episode' : 'vod'),
    name: title,
    meta,
    hasDuration: !!item?.dur && item.dur >= 60,
    rating: item?.imdb?.r ?? item?.rating,
    plot: item?.plot ?? '',
    art: card.img,
  };
}

export class HomeScreen extends MainScreen {
  private rails: RailState[] = [];
  private r = 0;
  private cta: HTMLElement | null = null;
  private failedActions: HTMLElement[] = [];
  private failedIdx = 0;
  private hero!: HTMLElement;
  private heroBg!: HTMLElement;
  private heroTitle!: HTMLElement;
  private heroCategory!: HTMLElement;
  private heroMeta!: HTMLElement;
  private heroPlot!: HTMLElement;
  private heroButtons: HTMLElement[] = [];
  private heroWatchText!: HTMLElement;
  private heroFocus: number | null = null;
  private stack!: HTMLElement;
  private heroTimer: ReturnType<typeof setTimeout> | undefined;
  private heroKey = '';
  private sig = '';
  private recommendationItems: Item[] = [];
  private recommendationProfile = '';
  private lastAccessKey = '';
  private recommendationGeneration = 0;
  private newsGeneration = 0;
  private newsVersion = '';
  private newsItems: Item[] = [];

  constructor(ctx: Ctx) {
    super(ctx, 'home');
    this.build();
  }

  refresh(): void {
    this.build(readProfileKeys(this.ctx));
  }

  onHide(): void {
    this.recommendationGeneration++;
    this.newsGeneration++;
    if (this.heroTimer) clearTimeout(this.heroTimer);
    for (const r of this.rails) r.view.setItems([]);
  }

  private signature(profileKey: string): string {
    const snap = this.ctx.snap();
    const c = snap.counts;
    const fetched = this.ctx.store.load<Record<string, number>>('fetched', {});
    const errors = this.ctx.store.load<Record<string, string>>('source_errors', {});
    const fetchSig = snap.sources.map((s) => `${s.id}:${fetched[s.id] ?? 0}:${isListEnabled(this.ctx.core.raw, s.id) ? 1 : 0}:${errors[s.id] ?? ''}`).join(',');
    const cont = this.ctx.resume.continueList(12).map((e) => `${e.id}@${e.pos}`).join(',');
    const fav = this.ctx.core.favorites(12).map((i) => i.id).join(',');
    const rec = this.ctx.resume.recentLive(12).map((i) => i.id).join(',');
    return [this.ctx.store.load<number>('source_news_revision', 0), Math.floor(this.ctx.nowSec() / 3600), snap.sources.length, c.live, c.vod, c.series, fetchSig, getLang(), this.ctx.isLoading() ? 1 : 0, this.ctx.isBootLoading?.() ? 1 : 0, this.ctx.isLight() ? 1 : 0, cont, fav, rec, profileKey, this.ctx.stateRevision(), this.ctx.core.raw.cache_home_count?.() ?? 0, this.ctx.core.raw.recommendation_revision?.() ?? 0].join('|');
  }

  private build(keys = readProfileKeys(this.ctx)): void {
    const snap = this.ctx.snap();
    const sig = this.signature(keys.access);
    if (sig === this.sig && this.rails.length + (this.cta ? 1 : 0) + this.failedActions.length > 0) return; // nada mudou
    const focused = this.rails[this.r];
    const focusedId = focused?.id;
    const focusedIndex = focused?.view.focusIndex ?? 0;
    const focusedItems = focused?.items ?? [];
    this.sig = sig;
    if (keys.identity !== this.recommendationProfile) {
      this.recommendationProfile = keys.identity;
      this.lastAccessKey = keys.access;
      this.recommendationItems = [];
      this.recommendationGeneration++;
      this.newsItems = [];
      this.newsGeneration++;
      this.newsVersion = '';
    } else if (keys.access !== this.lastAccessKey) {
      this.lastAccessKey = keys.access;
      // Descarta já antes de desenhar títulos cuja categoria acabou de ser bloqueada no mesmo perfil.
      this.recommendationItems = this.recommendationItems.filter((it) => !!this.ctx.core.item(it.id));
      this.newsItems = this.newsItems.filter((it) => !!this.ctx.core.item(it.id));
    }
    const newsVersion = this.newsSignature(keys.access);
    if (this.newsVersion !== newsVersion) {
      this.newsVersion = newsVersion;
      void this.loadNews(newsVersion, keys.access);
    }
    if (this.ctx.isBootLoading?.() && this.ctx.core.raw.cache_recommendations) {
      this.recommendationGeneration++;
      try { this.recommendationItems = JSON.parse(this.ctx.core.raw.cache_recommendations()) as Item[]; } catch { this.recommendationItems = []; }
    } else if (!this.skipRecommendationLoad) {
      const recSig = this.recommendationSignature(keys.access);
      const cached = recommendationCache.get(this.ctx.core);
      if (cached?.profile === keys.access && cached.signature === recSig) this.recommendationItems = cached.items;
      else void this.loadRecommendations(keys.access, recSig);
    }
    if (this.heroTimer) clearTimeout(this.heroTimer);
    clear(this.content);
    this.rails = [];
    this.cta = null;
    this.failedActions = [];
    this.heroFocus = null;
    this.heroKey = '';
    if (snap.sources.length === 0) {
      this.content.classList.remove('home-has-summary');
      const t = this.ctx.core.raw.t.bind(this.ctx.core.raw);
      this.cta = h('span', { class: 'btn primary focusable', text: tr('empty.cta') });
      this.cta.addEventListener('mouseenter', () => this.enterContent());
      this.cta.addEventListener('click', () => this.ctx.go('settings'));
      this.content.appendChild(
        h(
          'div',
          { class: 'center-box' },
          h('div', { class: 'empty-art', html: '<svg viewBox="0 0 64 64" width="1em" height="1em"><rect x="6" y="14" width="52" height="34" rx="5" fill="none" stroke="currentColor" stroke-width="3"/><path d="M22 54h20M32 48v6" stroke="currentColor" stroke-width="3" stroke-linecap="round"/><path d="M27 24l12 7-12 7z" fill="currentColor"/></svg>' }),
          h('h1', { text: t('empty.title') }),
          h('p', { text: t('empty.body') }),
          h('p', { text: t('empty.hint') }),
          this.cta,
          h('div', { class: 'disclaimer', text: tr('onb.disclaimer') }),
        ),
      );
      this.cta.classList.toggle('focus', this.zone === 'content');
      this.settleFocus();
      return;
    }

    const fetched = this.ctx.store.load<Record<string, number>>('fetched', {});
    const syncText = formatHomeSync(snap.sources, fetched, getLang());
    const summaryBar = h(
      'div',
      { class: 'home-summary' },
      h('span', { class: 'home-counts', text: this.ctx.isBootLoading?.() ? '' : tr('home.counts', { live: snap.counts.live, vod: snap.counts.vod, series: snap.counts.series }) }),
      isDesktopUi()
        ? h('span', { class: 'home-sync muted ell' }, h('span', { class: 'home-sync-icon', html: ICONS.retry, attrs: { 'aria-hidden': 'true' } }), syncText)
        : h('span', { class: 'home-sync muted ell', text: '⟳  ' + syncText }),
    );
    this.content.classList.add('home-has-summary');
    this.heroBg = h('div', { class: 'hero-bg' });
    this.heroCategory = h('div', { class: 'hero-category' });
    this.heroTitle = h('div', { class: 'hero-title' });
    this.heroMeta = h('div', { class: 'hero-meta ell' });
    this.heroPlot = h('div', { class: 'hero-plot' });
    this.heroWatchText = h('span', { class: 'hero-watch-text', text: tr('detail.watch') });
    const watch = h('span', { class: 'hero-action primary focusable' }, h('span', { html: ICONS.play }), this.heroWatchText);
    const details = h('span', { class: 'hero-action focusable' }, tr('detail.more'));
    this.heroButtons = [watch, details];
    this.heroButtons.forEach((button, i) => {
      button.addEventListener('mouseenter', () => { this.enterContent(); this.heroFocus = i; this.paint(); });
      button.addEventListener('click', () => { this.heroFocus = i; this.activateHero(i); });
    });
    this.hero = h('div', { class: 'hero' }, this.heroBg, h('div', { class: 'hero-info' }, this.heroCategory, this.heroTitle, this.heroMeta, this.heroPlot, h('div', { class: 'hero-actions' }, watch, details)));
    this.stack = h('div', { class: 'rails-stack' });
    const viewport = h('div', { class: 'rails-view' }, this.stack);
    viewport.addEventListener(
      'wheel',
      (e) => {
        // no computador a página rola sozinha
        if (e.defaultPrevented || this.rails.length < 2 || isFluidUi()) return;
        e.preventDefault();
        this.enterContent();
        this.moveRail((e as WheelEvent).deltaY > 0 ? 1 : -1);
      },
      { passive: false },
    );
    // tablet deitado (palco escalado): o dedo anda de fileira em fileira
    if (isTouchUi() && !isFluidUi()) {
      dragScroll(viewport, 'y', {
        noFling: true,
        move: () => {},
        end: (total) => {
          this.enterContent();
          const rows = Math.sign(total) * Math.max(1, Math.round(Math.abs(total) / BLOCK_H));
          this.moveRail(rows);
        },
      });
    }
    this.content.appendChild(summaryBar);
    this.content.appendChild(this.hero);
    this.content.appendChild(viewport);

    const defs = this.railDefs();
    const desktop = isFluidUi();
    const cardW = isMobileUi() ? MOBILE_CARD_W : DESKTOP_CARD_W;
    for (let ri = 0; ri < defs.length; ri++) {
      const d = defs[ri];
      const view = new HRail<RailItem>({
        cardW: desktop ? cardW : CARD_W,
        cardH: desktop ? cardW * 1.5 + DESKTOP_CAPTION_H : CARD_H,
        gap: desktop ? (isMobileUi() ? MOBILE_GAP : DESKTOP_GAP) : GAP,
        viewportW: RAIL_W,
        render: (el, it) => {
          fillCard(el, it.card, desktop ? { w: cardW, imgH: cardW * 1.5 } : { w: CARD_W, imgH: IMG_H });
          if (d.id === 'continue' && it.item) {
            el.appendChild(h('span', { class: it.card.toggle ? 'card-i' : 'card-i', text: 'i', attrs: { title: tr('cont.details') } }));
          }
        },
        onHover: (i) => {
          this.enterContent();
          this.focusRail(this.rails.findIndex((x) => x.view === view), i, false);
        },
        onPick: (i) => {
          this.focusRail(this.rails.findIndex((x) => x.view === view), i, false);
          this.activate();
        },
      });
      watchToggleClick(view.el, (n) => view.indexOf(n), (i) => {
        const railItem = d.items[i];
        if (railItem?.item && railItem.item.kind !== 'live') {
          void toggleWatched(this.ctx, railItem.item).then(() => { this.sig = ''; this.build(); }).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
        }
      });
      if (d.id === 'continue') {
        view.el.addEventListener(
          'click',
          (ev) => {
            const t = ev.target as HTMLElement;
            if (t && t.classList && t.classList.contains('card-i')) {
              ev.stopPropagation();
              const i = view.indexOf(t);
              const railItem = d.items[i];
              if (railItem?.item) activateItem(this.ctx, railItem.item);
            }
          },
          true,
        );
      }
      view.setItems(d.items);
      const countEl = h('span', { class: 'rail-pos muted' });
      this.rails.push({ id: d.id, title: d.title, items: d.items, view, countEl });
      this.stack.appendChild(h('div', { class: 'rail-block' }, h('div', { class: 'rail-head' }, h('h2', { class: 'rail-title', text: d.title }), countEl), view.el));
    }

    for (const button of this.heroButtons) {
      button.style.display = this.rails.length ? '' : 'none';
      button.classList.toggle('focusable', this.rails.length > 0);
    }

    if (this.rails.length === 0) {
      const failed = this.failedEmptySource();
      if (failed) {
        this.renderFailedEmpty(failed.source, failed.error);
        return;
      }
      // sem nada ainda: esqueletos enquanto carrega, ou dica
      if (showHomeSkeleton(this.ctx.isLoading(), !!this.ctx.isBootLoading?.(), snap.counts.live + snap.counts.vod + snap.counts.series)) {
        for (let i = 0; i < 2; i++) {
          const row = h('div', { class: 'skel-row' });
          for (let k = 0; k < 8; k++) row.appendChild(h('div', { class: 'skel-card' }));
          this.stack.appendChild(h('div', { class: 'rail-block' }, h('div', { class: 'skel-title' }), row));
        }
        this.heroTitle.textContent = tr('common.loading');
        this.heroPlot.appendChild(loadingIndicator(tr('common.loading'), true));
      } else {
        this.heroTitle.textContent = tr('nav.home');
        this.heroPlot.textContent = tr('home.hint');
      }
    }
    const restored = this.rails.findIndex((rail) => rail.id === focusedId);
    this.r = restored >= 0 ? restored : Math.max(0, Math.min(this.r, this.rails.length - 1));
    if (restored >= 0) {
      const targetIndex = restoreRailFocusIndex(focusedItems, focusedIndex, this.rails[restored].items);
      this.rails[restored].view.setFocus(targetIndex, true);
    }
    this.paint();
    this.settleFocus();
  }

  private newsSignature(profileKey: string): string {
    const counts = this.ctx.snap().counts;
    return `${profileKey}:${this.ctx.store.load<number>('source_news_revision', 0)}:${Math.floor(this.ctx.nowSec() / 3600)}:${counts.live}:${counts.vod}:${counts.series}`;
  }

  private async loadNews(version: string, accessKey: string): Promise<void> {
    const generation = ++this.newsGeneration;
    let items: Item[];
    try { items = await this.ctx.loader.recentNews(); } catch { items = []; }
    const keys = readProfileKeys(this.ctx);
    if (generation !== this.newsGeneration || keys.access !== accessKey || version !== this.newsSignature(keys.access)) return;
    this.newsItems = items;
    this.sig = '';
    this.buildWithoutRecommendationReload(keys);
  }

  private recommendationSignature(profileKey: string): string {
    return [profileKey, this.ctx.core.raw.recommendation_revision?.() ?? '', this.ctx.resume.recommendationRevision()].join('|');
  }

  private async loadRecommendations(accessKey: string, signature: string): Promise<void> {
    const raw = this.ctx.core.raw;
    const generation = ++this.recommendationGeneration;
    const current = () => {
      if (generation !== this.recommendationGeneration) return false;
      const pk = readProfileKeys(this.ctx).access;
      return pk === accessKey && this.recommendationSignature(pk) === signature;
    };
    if (!raw.recommendations_begin || !raw.recommendations_total || !raw.recommendations_step || !raw.recommendations_finish) return;
    await yieldToUi();
    if (!current()) return;
    const hasSignals = raw.recommendations_begin(Math.floor(Date.now() / 1000), JSON.stringify(this.ctx.resume.watchedDated()));
    const total = hasSignals ? raw.recommendations_total() : 0;
    if (total) {
      await yieldToUi();
      if (!current()) return;
    }
    let offset = 0;
    while (offset < total) {
      const started = performance.now();
      do { offset = raw.recommendations_step(offset, 100); } while (offset < total && performance.now() - started < 10);
      if (offset < total) await yieldToUi();
      if (!current()) return;
    }
    const items = hasSignals ? JSON.parse(raw.recommendations_finish()) as Item[] : [];
    if (!current()) return;
    recommendationCache.set(this.ctx.core, { profile: accessKey, signature, items });
    this.recommendationItems = items;
    if (!this.ctx.isBootLoading?.() && raw.cache_recommendations_set?.(JSON.stringify(items.map(item => item.id)))) this.ctx.persistUser();
    this.sig = '';
    this.buildWithoutRecommendationReload(readProfileKeys(this.ctx));
  }

  private buildWithoutRecommendationReload(keys = readProfileKeys(this.ctx)): void {
    // Reutiliza o resultado calculado sem iniciar outra varredura.
    this.skipRecommendationLoad = true;
    this.build(keys);
    this.skipRecommendationLoad = false;
  }
  private skipRecommendationLoad = false;

  private railDefs(): { id: RailId; title: string; items: RailItem[] }[] {
    const c = this.ctx;
    const because = this.recommendationItems.find((i) => i.because)?.because;
    const explained = because && this.recommendationItems.length > 1 ? this.recommendationItems.filter((i) => i.because === because).slice(0, Math.min(6, this.recommendationItems.length - 1)) : [];
    const explainedIds = new Set(explained.map((i) => i.id));
    const defs: { id: RailId; title: string; items: RailItem[] }[] = [
      { id: 'news', title: tr('home.source_news'), items: this.newsItems.map((i) => railItemOfItem(c, i)) },
      { id: 'recommended', title: tr('recommend.title'), items: this.recommendationItems.filter((i) => !explainedIds.has(i.id)).slice(0, 12).map((i) => railItemOfItem(c, i)) },
      { id: 'because', title: tr('recommend.because', because ?? ''), items: explained.map((i) => railItemOfItem(c, i)) },
      { id: 'continue', title: tr('home.continue'), items: c.resume.continueList(60).filter(e => c.core.raw.can_access_resume(e.id, e.seriesId ?? '')).slice(0, 12).map((e) => railItemOfEntry(c, e)) },
      { id: 'favorites', title: tr('home.favorites'), items: c.core.favorites(12).map((i) => railItemOfItem(c, i)) },
      {
        id: 'recent',
        title: tr('home.recent'),
        items: c.resume
          .recentLive(12)
          .map((r) => c.core.item(r.id))
          .filter((i): i is Item => !!i)
          .map((i) => railItemOfItem(c, i)),
      },
      { id: 'movies', title: tr('home.movies'), items: c.core.page('vod', '', 0, 12).items.map((i) => railItemOfItem(c, i)) },
      { id: 'series', title: tr('home.series'), items: c.core.page('series', '', 0, 12).items.map((i) => railItemOfItem(c, i)) },
    ];
    return defs.filter((d) => d.items.length > 0);
  }

  private sourceHasStoredItems(id: string): boolean {
    const rawCounts = this.ctx.core.raw.source_counts?.(id);
    if (typeof rawCounts !== 'string') return false;
    try {
      const c = JSON.parse(rawCounts) as { live?: number; vod?: number; series?: number };
      return (c.live ?? 0) + (c.vod ?? 0) + (c.series ?? 0) > 0;
    } catch { return false; }
  }

  private failedEmptySource(): { source: SourceInfo; error: string } | null {
    const snap = this.ctx.snap();
    if (!snap.sources.length) return null;
    if ((snap.counts.live ?? 0) + (snap.counts.vod ?? 0) + (snap.counts.series ?? 0) > 0) return null;
    if (showHomeSkeleton(this.ctx.isLoading(), !!this.ctx.isBootLoading?.(), 0)) return null;
    if (snap.sources.some((s) => isListEnabled(this.ctx.core.raw, s.id) && this.sourceHasStoredItems(s.id))) return null;
    try {
      const ps = JSON.parse(this.ctx.core.raw.profiles?.() ?? '') as { active?: string; auth_pending?: boolean; profiles?: { id: string; child?: boolean }[] };
      if (ps.auth_pending) return null;
      if (ps.profiles?.find((p) => p.id === ps.active)?.child) return null;
    } catch {
      /* perfil ausente em mocks mínimos */
    }
    const errors = this.ctx.store.load<Record<string, string>>('source_errors', {});
    for (let i = snap.sources.length - 1; i >= 0; i--) {
      const s = snap.sources[i];
      if (!isListEnabled(this.ctx.core.raw, s.id)) continue;
      const err = errors[s.id];
      if (typeof err === 'string' && err.length > 0) return { source: s, error: err };
    }
    return null;
  }

  private safeSourceName(name: string): string {
    const trimmed = name.trim();
    if (!trimmed || /^https?:\/\//i.test(trimmed) || /@/.test(trimmed)) return tr('set.sources');
    return trimmed;
  }

  private renderFailedEmpty(source: SourceInfo, rawError: string): void {
    clear(this.content);
    this.content.classList.remove('home-has-summary');
    const reason = resolveSourceErrorMessage(this.ctx.core.raw, rawError, 'first.import_failed_hint');
    const retry = h('span', { class: 'btn primary focusable', text: tr('first.retry') });
    const edit = h('span', { class: 'btn focusable', text: tr('first.edit_playlist') });
    this.failedActions = [retry, edit];
    this.failedIdx = Math.min(this.failedIdx, this.failedActions.length - 1);
    const runRetry = () => {
      const errors = this.ctx.store.load<Record<string, string>>('source_errors', {});
      if (source.id in errors) {
        delete errors[source.id];
        this.ctx.store.save('source_errors', errors);
      }
      this.ctx.dispatch({ type: 'refresh_source', id: source.id });
    };
    const runEdit = () => {
      if (this.ctx.editSource) this.ctx.editSource(source.id);
      else this.ctx.go('settings', 'sources');
    };
    const actions = [runRetry, runEdit];
    this.failedActions.forEach((b, i) => {
      b.addEventListener('mouseenter', () => { this.failedIdx = i; this.enterContent(); this.paintFailed(); });
      b.addEventListener('click', () => { this.failedIdx = i; this.enterContent(); actions[i](); });
    });
    this.content.appendChild(
      h(
        'div',
        { class: 'center-box home-failed-empty' },
        h('div', { class: 'empty-art', html: '<svg viewBox="0 0 64 64" width="1em" height="1em"><rect x="6" y="14" width="52" height="34" rx="5" fill="none" stroke="currentColor" stroke-width="3"/><path d="M22 54h20M32 48v6" stroke="currentColor" stroke-width="3" stroke-linecap="round"/><path d="M32 23v11M32 40h.01" stroke="currentColor" stroke-width="3" stroke-linecap="round"/></svg>' }),
        h('h1', { text: tr('first.import_failed') }),
        h('p', { class: 'home-failed-name', text: this.safeSourceName(source.name) }),
        h('p', { class: 'home-failed-reason', text: reason }),
        h('div', { class: 'btns' }, retry, edit),
      ),
    );
    this.paintFailed();
    this.settleFocus();
  }

  private paintFailed(): void {
    this.failedActions.forEach((b, i) => b.classList.toggle('focus', this.zone === 'content' && i === this.failedIdx));
  }

  protected zoneChanged(): void {
    this.cta?.classList.toggle('focus', this.zone === 'content');
    this.paintFailed();
    this.paint();
  }

  private focusRail(ri: number, i: number, scroll: boolean): void {
    if (ri < 0 || ri >= this.rails.length) return;
    this.heroFocus = null;
    this.r = ri;
    this.rails[ri].view.setFocus(i, scroll);
    this.paint();
  }

  private moveRail(d: number): void {
    const n = Math.max(0, Math.min(this.rails.length - 1, this.r + d));
    if (n === this.r) return;
    const idx = this.rails[this.r].view.focusIndex;
    this.r = n;
    const v = this.rails[n].view;
    v.setFocus(v.focusIndex >= 0 ? v.focusIndex : Math.min(idx, v.length - 1));
    this.paint();
  }

  /** Foco visual + deslocamento vertical das faixas + hero. */
  private paint(): void {
    if (this.stack && !isFluidUi()) this.stack.style.transform = `translateY(${-Math.min(this.r, Math.max(0, this.rails.length - 1)) * BLOCK_H}px)`;
    // no computador a página rola: o teclado leva a fileira focada para a vista
    else if (document.documentElement.classList.contains('by-key') && this.heroFocus === null) this.rails[this.r]?.view.el.parentElement?.scrollIntoView({ block: 'nearest' });
    this.rails.forEach((r, i) => {
      const active = this.zone === 'content' && this.heroFocus === null && i === this.r;
      if (active && r.view.focusIndex < 0) r.view.setFocus(0);
      r.view.setActive(active);
      if (active && r.items.length > 1 && r.view.focusIndex >= 0) {
        r.countEl.textContent = `${fmtNumber(r.view.focusIndex + 1)} / ${fmtNumber(r.items.length)}`;
        r.countEl.classList.add('on');
      } else {
        r.countEl.classList.remove('on');
      }
    });
    this.heroButtons.forEach((el, i) => el.classList.toggle('focus', this.zone === 'content' && this.heroFocus === i));
    this.scheduleHero();
  }

  private activateHero(index: number): void {
    const it = this.current();
    if (!it) return;
    runHeroAction(this.ctx, it, index);
  }

  private current(): RailItem | undefined {
    const r = this.rails[this.r];
    return r ? r.items[r.view.focusIndex] : undefined;
  }

  /** Atualiza o destaque (com pequena espera para não carregar imagem a cada tecla). */
  private scheduleHero(): void {
    const it = this.current();
    const key = it ? it.card.id : '';
    if (key === this.heroKey) return;
    this.heroKey = key;
    if (this.heroTimer) clearTimeout(this.heroTimer);
    this.heroTimer = setTimeout(() => this.drawHero(), profile().focusDetailDelay);
  }

  private drawHero(): void {
    const it = this.current();
    if (!it || !this.heroBg) return;
    const hasDetails = !!it.item && it.item.kind !== 'live';
    this.heroButtons[1].style.display = hasDetails ? '' : 'none';
    this.heroButtons[1].classList.toggle('focusable', hasDetails);
    if (!hasDetails && this.heroFocus === 1) this.heroFocus = 0;
    this.heroWatchText.textContent = heroWatchLabel(it);
    releaseImages(this.heroBg);
    this.heroBg.textContent = '';
    // logo de canal não é foto: não é ampliada nem recortada
    this.heroBg.classList.toggle('logo-art', it.kind === 'live');
    this.heroCategory.textContent = it.kind === 'live' ? tr('nav.live') : it.kind === 'series' ? tr('nav.series') : tr('nav.movies');
    this.heroTitle.textContent = it.name;
    this.heroMeta.textContent = '';
    if (it.hasDuration) this.heroMeta.appendChild(h('span', { class: 'hero-meta-icon', html: ICONS.clock }));
    this.heroMeta.appendChild(document.createTextNode(it.meta));
    if (it.rating != null && it.rating > 0) {
      if (it.meta) this.heroMeta.appendChild(document.createTextNode('  ·  '));
      this.heroMeta.appendChild(h('span', { class: 'hero-rating' }, h('b', { class: 'imdb-star', html: ICONS.star }), ` ${it.rating}`));
    }
    this.heroPlot.textContent = it.plot;
    const desktop = isDesktopUi();
    appendCover(this.heroBg, this.ctx.isLight() ? '' : it.art, desktop ? 960 : 360, desktop ? 540 : 300, 'hero-photo', it.kind === 'live' ? 'live' : it.kind === 'series' ? 'series' : 'vod');
  }

  private activate(): void {
    const it = this.current();
    if (!it) return;
    if (it.entry) this.ctx.playItem(it.entry.id, 'resume');
    else if (it.item) activateItem(this.ctx, it.item);
  }

  protected contentKey(k: LogicalKey): boolean {
    if (this.failedActions.length > 0) {
      if (k === 'left') {
        if (this.failedIdx <= 0) return false;
        this.failedIdx--;
        this.paintFailed();
        return true;
      }
      if (k === 'right') {
        if (this.failedIdx + 1 < this.failedActions.length) {
          this.failedIdx++;
          this.paintFailed();
        }
        return true;
      }
      if (k === 'ok') {
        this.failedActions[this.failedIdx]?.click();
        return true;
      }
      if (k === 'up' || k === 'down') return true;
      return false;
    }
    if (this.cta) {
      if (k === 'ok') {
        this.ctx.go('settings');
        return true;
      }
      return false;
    }
    if (this.rails.length === 0) return false;
    if (this.heroFocus !== null) {
      const current = this.current();
      const next = heroKey(this.heroFocus, k, this.r === 0, !!current?.item && current.item.kind !== 'live');
      if (next === 'activate') { this.activateHero(this.heroFocus); return true; }
      if (next === 'menu') { this.heroFocus = null; return false; }
      if (next !== 'pass') {
        this.heroFocus = next;
        this.paint();
        return true;
      }
    }
    if (k === 'up' && this.r === 0) { this.heroFocus = 0; this.paint(); return true; }
    const view = this.rails[this.r].view;
    switch (k) {
      case 'right':
        view.setFocus(view.focusIndex + 1);
        break;
      case 'left':
        if (view.focusIndex <= 0) return false;
        view.setFocus(view.focusIndex - 1);
        break;
      case 'down':
        this.moveRail(1);
        break;
      case 'up':
        this.moveRail(-1);
        break;
      case 'ok':
        this.activate();
        return true;
      case 'info':
      case 'menu': {
        const it = this.current();
        if (k === 'menu' && this.rails[this.r]?.id === 'recent' && it?.item) {
          const item = it.item;
          this.ctx.modal.choose(tr('history.options'), [{ label: tr('history.remove'), value: 'remove' }], () => removeRecentLive(this.ctx, item.id, () => { this.sig = ''; this.build(); }));
          return true;
        }
        if (it?.item) activateItem(this.ctx, it.item);
        return true;
      }
      case 'yellow': {
        const it = this.current();
        if (it && it.item && it.item.kind !== 'live') {
          void toggleWatched(this.ctx, it.item).then(() => { this.sig = ''; this.build(); }).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
        }
        return true;
      }
      case 'red': {
        const rs = this.rails[this.r];
        const it = this.current();
        if (!it) return true;
        if (rs.id === 'continue' && it.entry) {
          removeContinue(this.ctx, it.entry, () => { this.sig = ''; this.build(); });
          return true;
        } else if (it.item) {
          const on = this.ctx.core.raw.toggle_favorite(it.item.id);
          this.ctx.persistUser();
          this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        }
        this.sig = '';
        this.build();
        return true;
      }
      default:
        return false;
    }
    this.paint();
    return true;
  }
}
