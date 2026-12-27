// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Detalhes ricos de filme/série: pôster/fundo, elenco, direção, trailer, sinopse expansível, temporadas e episódios. */

import { clampPercent } from '../../core/progress';
import type { LogicalKey } from '../../input/keys';
import type { EpisodeMeta, Item, MediaMetadata, SeasonMeta } from '../../types';
import type { SeriesInfo } from '../../core/engine';
import { openTrailer } from '../../core/trailer';
import { castButtonMode } from '../../core/cast';
import { sourceIdOfItem } from '../../core/altserver';
import type { Ctx, Screen } from '../ctx';
import { clear, h, ICONS } from '../dom';
import { appendCover } from '../cover';
import { lazyImg, releaseImages } from '../img';
import { loadingIndicator } from '../loading';
import { MIN_RESUME_SEC } from '../../core/resume';
import { parseQuality } from '../../core/quality';
import { toggleWatched } from '../watched';
import { ratingText, votesText } from '../../core/imdb';
import { fmtDuration, getLang, tr } from '../strings';
import { isDesktopUi } from '../desktopmode';
import { moveInGrid, VirtualView } from '../virtual';
import { cardOfItem, fillCard, sizePosterCell } from '../cards';
import { verticalElement } from '../spatial';

/** Preserva a ordem do núcleo e distingue filme e série com o mesmo identificador. */
export function uniqueActorItems(items: Item[]): Item[] {
  const seen = new Set<string>();
  return items.filter(item => {
    const key = JSON.stringify([item.kind, item.id]);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

const PLOT_COLLAPSE_THRESHOLD = 210;
const MAX_CAST = 15;
const SEASON_FETCH_DEBOUNCE_MS = 300;

export function initialsOf(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return '?';
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return (parts[0][0] + parts[parts.length - 1][0]).toUpperCase();
}

export function tmdbImgUrl(
  path: string | null | undefined,
  size: 'w185' | 'w300' | 'w780' | 'w1280',
): string {
  const raw = (path ?? '').trim();
  if (!raw) return '';
  if (/^https?:\/\//i.test(raw)) return raw;
  if (raw.startsWith('/')) return `https://image.tmdb.org/t/p/${size}${raw}`;
  return '';
}

export function formatRuntimeLabel(secs: number | null | undefined): string {
  if (!secs || secs < 60) return '';
  const totalMins = Math.floor(secs / 60);
  const hours = Math.floor(totalMins / 60);
  const mins = totalMins % 60;
  if (hours > 0 && mins > 0) return `${hours}h ${mins}m`;
  if (hours > 0) return `${hours}h`;
  return `${mins}m`;
}

export function formatDetailMeta(it: Item, meta: MediaMetadata | null): string {
  const year = meta?.year ?? it.year;
  const dateLabel = meta?.release_date && year
    ? meta.release_date
    : year
      ? String(year)
      : '';
  const dur = formatRuntimeLabel(meta?.duration_secs ?? it.dur);
  const genresList = (meta?.genres && meta.genres.length > 0 ? meta.genres : it.genres ?? []).slice(0, 3);
  const genres = genresList.join(', ');
  return [dateLabel, dur, genres].filter(Boolean).join('  ·  ');
}

export function shouldShowTmdbAttribution(meta: MediaMetadata | null): boolean {
  return meta?.origin === 'tmdb' || meta?.origin === 'merged';
}

/** Indicador de carregamento compartilhado do aplicativo (`src/ui/loading.ts`). */
export function renderDetailLoadingIndicator(label: string): HTMLElement {
  return loadingIndicator(label, true);
}

type DetailButton = { label: string; run: () => void; primary?: boolean; icon?: string; isCast?: boolean; iconOnly?: boolean; on?: boolean; gap?: boolean; back?: boolean };

export class DetailScreen implements Screen {
  readonly el: HTMLElement;
  private item: Item;
  private info: SeriesInfo | null = null;
  private meta: MediaMetadata | null = null;
  private btnIdx = 0;
  private castKey = '';
  private unsubCast: (() => void) | undefined;
  private castIdx = 0;
  private actorPending = false;
  private actorView: VirtualView<Item> | null = null;
  private actorItems: Item[] = [];
  private actorScreen: HTMLElement | null = null;
  private zone: 'plot' | 'buttons' | 'cast' | 'seasons' | 'episodes' = 'buttons';
  private plotExpanded = false;
  private seasonIdx = 0;
  private epFocus = 0;
  private epView: VirtualView<Item> | null = null;
  private episodes: Item[] = [];
  private loadingEps = false;
  private loadingMeta = false;
  private alive = true;
  private ctl: AbortController | null = null;
  private requestedSeasons = new Set<number>();
  private seasonFetchTimer: ReturnType<typeof setTimeout> | null = null;
  private lastArtKey = '';
  private plotEl: HTMLElement | null = null;
  private plotMoreEl: HTMLElement | null = null;
  private btnsEl: HTMLElement | null = null;
  private castBtnEl: HTMLElement | null = null;
  private castInsertAt = 0;
  private btnRuns = new WeakMap<HTMLElement, () => void>();
  private btnEls: HTMLElement[] = [];
  private castEls: HTMLElement[] = [];
  private seasonRowEls: HTMLElement[] = [];
  private epColEl: HTMLElement | null = null;
  private backdropEl = h('div', { class: 'detail-backdrop' });
  private body = h('div', { class: 'detail' });
  private scrollEl = h('div', { class: 'content detail-scroll', style: { padding: '48px 64px', position: 'relative', zIndex: '1' } }, this.body);
  private episodeTitle = h('div', { class: 'detail-episode-title' });
  private episodesVisible = false;
  private seriesWrap: HTMLElement | null = null;
  private seriesWrapSig = '';

  constructor(
    private readonly ctx: Ctx,
    item: Item,
    private readonly close: () => void,
  ) {
    this.item = item;
    this.el = h(
      'div',
      { class: 'screen detail-screen', style: { zIndex: '21' } },
      this.backdropEl,
      this.scrollEl,
      this.episodeTitle,
    );
    this.load();
  }

  onShow(): void {
    this.alive = true;
    if (!this.ctl || this.ctl.signal.aborted) this.ctl = new AbortController();
    this.actorView?.refreshVisible();
    // o botão Transmitir aparece/some quando o casco avisa aparelhos ou sessão: insere/atualiza só ele, mantendo o foco
    this.unsubCast?.();
    this.unsubCast = this.ctx.cast?.onChange(() => { if (this.alive && this.castSig() !== this.castKey) this.syncCastButton(); });
  }

  onHide(): void {
    this.alive = false;
    this.unsubCast?.();
    this.unsubCast = undefined;
    this.clearSeasonTimer();
    this.ctl?.abort();
    releaseImages(this.el);
  }

  private clearSeasonTimer(): void {
    if (this.seasonFetchTimer !== null) {
      clearTimeout(this.seasonFetchTimer);
      this.seasonFetchTimer = null;
    }
  }

  private dismiss(): void {
    this.onHide();
    this.close();
  }

  private load(): void {
    this.ctl?.abort();
    const ctl = new AbortController();
    this.ctl = ctl;
    const now = this.ctx.nowSec();
    this.meta = this.ctx.core.metadataGet(this.item.id, now);

    if (this.item.kind === 'series') {
      this.info = this.ctx.core.seriesInfo(this.item.id);
      if (this.info && !this.info.loaded) {
        this.loadingEps = true;
        this.ctx.loader
          .ensureSeriesInfo(this.item.id, ctl.signal)
          .catch((e) => {
            if (this.alive && !ctl.signal.aborted) this.ctx.toast(String(e instanceof Error ? e.message : e));
          })
          .then(() => {
            if (!this.alive || ctl.signal.aborted) return;
            this.loadingEps = false;
            this.info = this.ctx.core.seriesInfo(this.item.id);
            this.item = this.ctx.core.item(this.item.id) ?? this.item;
            this.meta = this.ctx.core.metadataGet(this.item.id, this.ctx.nowSec()) ?? this.meta;
            this.render();
            void this.fetchRichMetadata(ctl.signal);
          });
      } else {
        void this.fetchRichMetadata(ctl.signal);
      }
    } else {
      this.item = this.ctx.core.vodInfo(this.item.id) ?? this.item;
      if (this.ctx.loader.ensureVodInfo && !this.meta) {
        this.loadingMeta = true;
        this.ctx.loader
          .ensureVodInfo(this.item.id, ctl.signal)
          .catch(() => false)
          .then(() => {
            if (!this.alive || ctl.signal.aborted) return;
            this.item = this.ctx.core.vodInfo(this.item.id) ?? this.item;
            this.meta = this.ctx.core.metadataGet(this.item.id, this.ctx.nowSec()) ?? this.meta;
            this.render();
            void this.fetchRichMetadata(ctl.signal);
          });
      } else {
        void this.fetchRichMetadata(ctl.signal);
      }
    }
    this.render();
  }

  private async fetchRichMetadata(signal: AbortSignal): Promise<void> {
    if (!this.alive || signal.aborted) return;
    this.loadingMeta = !this.meta || (this.meta.origin === 'provider' && this.ctx.tmdb.hasDetailKey());
    this.render();
    try {
      const m = await this.ctx.tmdb.fetchItemMetadata(this.item.id, getLang(), signal);
      if (!this.alive || signal.aborted) return;
      if (m) this.meta = m;
      this.item = (this.item.kind === 'vod' ? this.ctx.core.vodInfo(this.item.id) : null) ?? this.ctx.core.item(this.item.id) ?? this.item;
    } finally {
      if (this.alive && !signal.aborted) {
        this.loadingMeta = false;
        this.render();
        if (this.item.kind === 'series') {
          const seasons = this.seasonList();
          const cur = seasons[this.seasonIdx];
          if (cur) void this.ensureSeasonMeta(cur.season);
        }
      }
    }
  }

  private scheduleSeasonMeta(seasonNum: number): void {
    this.clearSeasonTimer();
    this.seasonFetchTimer = setTimeout(() => {
      this.seasonFetchTimer = null;
      void this.ensureSeasonMeta(seasonNum);
    }, SEASON_FETCH_DEBOUNCE_MS);
  }

  private async ensureSeasonMeta(seasonNum: number): Promise<void> {
    if (!this.alive || this.requestedSeasons.has(seasonNum)) return;
    const existing = this.seasonMetaOf(seasonNum);
    if (existing?.tmdb_loaded) return;
    const raw = this.ctx.core.raw;
    const plan = raw.metadata_season_plan?.(this.item.id, seasonNum, getLang(), this.ctx.nowSec());
    // Só marca como solicitada quando já existe plano/tmdb_id (evita travar a temporada inicial).
    if (!plan) return;
    this.requestedSeasons.add(seasonNum);
    const signal = this.ctl?.signal;
    const m = await this.ctx.tmdb.fetchSeasonMetadata(this.item.id, seasonNum, getLang(), signal);
    if (!this.alive || signal?.aborted) return;
    if (m) {
      this.meta = m;
      const curSeason = this.seasonList()[this.seasonIdx]?.season;
      if (curSeason === seasonNum && this.epColEl) {
        this.fillEpisodesColumn(seasonNum);
        this.syncFocus();
      } else {
        this.render();
      }
    }
  }

  private seasonMetaOf(seasonNum: number): SeasonMeta | undefined {
    return this.meta?.seasons?.find((s) => s.season === seasonNum);
  }

  private episodeMetaOf(ep: Item, seasonMeta: SeasonMeta | undefined): EpisodeMeta | undefined {
    if (!seasonMeta?.episodes?.length) return undefined;
    if (ep.number != null) {
      return seasonMeta.episodes.find((m) => m.number === ep.number);
    }
    return undefined;
  }

  private effectivePlot(): string {
    return (this.meta?.plot || this.item.plot || '').trim();
  }

  private isPlotCollapsible(): boolean {
    return this.effectivePlot().length > PLOT_COLLAPSE_THRESHOLD;
  }

  private castList() {
    return (this.meta?.cast ?? []).slice(0, MAX_CAST);
  }

  private castAllowed(): boolean {
    if (this.item.kind !== 'vod') return false;
    const sources = this.ctx.snap().sources;
    const sid = sourceIdOfItem(this.item.id);
    const src = sid ? sources.find((s) => s.id === sid) : (sources.length === 1 ? sources[0] : undefined);
    return !src?.user_agent?.trim();
  }

  private castSig(): string {
    return this.item.kind === 'vod' ? castButtonMode(this.ctx.cast, this.item.id, this.castAllowed()) : '';
  }

  /** Transmite o filme (retomando de onde parou) ou pára a transmissão em andamento. */
  private castHere(casting: boolean): void {
    const cast = this.ctx.cast;
    if (!cast) return;
    if (casting) { cast.stop(); return; }
    const pb = this.ctx.playback;
    const entry = pb.resumeEntryFor(this.item.id);
    this.ctx.castItem?.(this.item.id, entry ? entry.pos * 1000 : 0, () => { if (pb.currentId || pb.providerBusy()) pb.stopAll(); });
  }

  private makeBtnEl(b: DetailButton): HTMLElement {
    const el = b.iconOnly
      // só o ícone: o nome aparece sob o botão em foco, fora do fluxo, sem mover os vizinhos
      ? h('span', { class: 'btn focusable icon-only' + (b.on ? ' on' : ''), attrs: { role: 'button', 'aria-label': b.label.replace('✓ ', ''), 'aria-pressed': String(!!b.on) } },
        h('span', { class: 'btn-tip', text: b.label }))
      : h('span', { class: 'btn focusable' + (b.primary ? ' primary' : '') + (b.back ? ' btn-back' : ''), text: b.label });
    if (b.gap) el.className += ' group-start';
    if (b.icon) el.insertBefore(h('span', { html: ICONS[b.icon], attrs: { 'aria-hidden': 'true' } }), el.firstChild);
    this.btnRuns.set(el, b.run);
    el.addEventListener('mouseenter', () => {
      const idx = this.btnEls.indexOf(el);
      if (idx < 0 || (this.zone === 'buttons' && this.btnIdx === idx)) return;
      this.zone = 'buttons';
      this.btnIdx = idx;
      this.syncFocus();
    });
    el.addEventListener('click', () => this.btnRuns.get(el)?.());
    return el;
  }

  /** Insere, atualiza ou remove apenas o botão Transmitir sem redesenhar a tela e preservando o botão focado. */
  private syncCastButton(): void {
    if (this.item.kind !== 'vod' || !this.btnsEl) return;
    const mode = this.castSig();
    this.castKey = mode;
    const focusedEl = this.zone === 'buttons' ? this.btnEls[this.btnIdx] : null;
    if (mode === 'hidden') {
      if (this.castBtnEl) {
        const idx = this.btnEls.indexOf(this.castBtnEl);
        if (idx >= 0) this.btnEls.splice(idx, 1);
        this.castBtnEl.remove();
        this.castBtnEl = null;
      }
    } else {
      const label = tr(mode === 'stop' ? 'cast.stop' : 'cast.button');
      const run = () => this.castHere(mode === 'stop');
      if (this.castBtnEl) {
        const text = this.castBtnEl.lastChild; // o ícone vem antes do texto
        if (text) text.textContent = label;
        this.btnRuns.set(this.castBtnEl, run);
      } else {
        const el = this.makeBtnEl({ icon: 'cast', label, run, isCast: true });
        const at = Math.min(this.castInsertAt, this.btnEls.length);
        const before = this.btnEls[at] ?? null;
        this.btnsEl.insertBefore(el, before);
        this.btnEls.splice(at, 0, el);
        this.castBtnEl = el;
      }
    }
    if (this.zone === 'buttons') {
      const nextIdx = focusedEl ? this.btnEls.indexOf(focusedEl) : -1;
      this.btnIdx = nextIdx >= 0 ? nextIdx : 0;
    }
    this.syncFocus();
  }

  private buttons(): DetailButton[] {
    const b: DetailButton[] = [];
    if (this.ctx.core.raw.versions) {
      const versions = JSON.parse(this.ctx.core.raw.versions(this.item.id)) as (Item & { source?: string })[];
      if (versions.length > 1) {
        b.push({
          icon: 'series',
          label: tr('detail.versions'),
          run: () => {
            this.ctx.modal.choose(
              tr('detail.versions'),
              versions.map((v) => ({
                label: v.name + ' · ' + (this.ctx.snap().sources.find((s) => s.id === v.source)?.name ?? v.source ?? ''),
                value: v.id,
              })),
              (id) => {
                this.ctx.core.raw.choose_version?.(id);
                this.ctx.persistUser();
                const chosen = versions.find((v) => v.id === id);
                if (chosen) {
                  this.item = chosen;
                  this.info = null;
                  this.meta = null;
                  this.requestedSeasons.clear();
                  this.clearSeasonTimer();
                  this.load();
                }
              },
            );
          },
        });
      }
    }
    if (this.item.kind === 'vod') {
      // o progresso vale para o objeto: o da versão mais recente (de qualquer fonte do mesmo título)
      const e = typeof this.ctx.resume.objectEntry === 'function' ? this.ctx.resume.objectEntry(this.item.id) : this.ctx.resume.get(this.item.id);
      const pos = e ? (e.done ? 0 : e.pos) : (this.item.pos ?? 0);
      if (pos >= MIN_RESUME_SEC) {
        b.push({ icon: 'play', label: tr('detail.continue_from', fmtDuration(pos)), primary: true, run: () => this.ctx.playItem(this.item.id, 'resume') });
        b.push({ icon: 'retry', label: tr('detail.from_start'), run: () => this.ctx.playItem(this.item.id, 'start') });
      } else b.push({ icon: 'play', label: tr('detail.watch'), primary: true, run: () => this.ctx.playItem(this.item.id, 'start') });
      // Transmitir: só com a ponte do casco (Android) e aparelho na rede; no Tizen e no navegador nunca aparece
      this.castInsertAt = b.length;
      const castMode = castButtonMode(this.ctx.cast, this.item.id, this.castAllowed());
      this.castKey = castMode;
      if (castMode !== 'hidden') b.push({ icon: 'cast', label: tr(castMode === 'stop' ? 'cast.stop' : 'cast.button'), run: () => this.castHere(castMode === 'stop'), isCast: true });
    }
    if (this.item.kind === 'series') b.unshift(this.seriesPlayButton());
    b.push({
      icon: 'favorites',
      label: this.item.fav ? tr('detail.unfavorite') : tr('detail.favorite'),
      run: () => this.toggleFav(),
    });
    const secondGroup = b.length;
    if (this.meta?.trailer_youtube_key) {
      const key = this.meta.trailer_youtube_key;
      b.push({
        icon: 'movies',
        label: tr('detail.trailer'),
        run: () => {
          void openTrailer(key).then((res) => {
            if (!res.ok) {
              this.ctx.toast(res.reason === 'no_youtube' ? tr('detail.trailer_no_youtube') : tr('detail.trailer_unavailable'));
            }
          });
        },
      });
    }
    if (this.item.kind === 'vod' || this.item.kind === 'series') {
      b.push({
        icon: 'watched',
        label: this.ctx.resume.isWatched(this.item.id) ? tr('watched.unmark') : tr('watched.mark'),
        run: () => {
          void toggleWatched(this.ctx, this.item).then(() => this.render()).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
        },
      });
    }
    if ((this.item.kind === 'vod' || this.item.kind === 'series') && this.ctx.core.raw.toggle_vote) {
      for (const vote of [1, -1]) {
        const selected = this.ctx.core.raw.vote?.(this.item.id) === vote;
        b.push({
          icon: vote === 1 ? 'like' : 'dislike',
          label: (selected ? '✓ ' : '') + tr(vote === 1 ? 'recommend.like' : 'recommend.dislike'),
          iconOnly: true,
          on: selected,
          run: () => {
            this.ctx.core.raw.toggle_vote?.(this.item.id, vote, this.ctx.nowSec());
            this.ctx.persistUser();
            this.render();
          },
        });
      }
    }
    if (b.length > secondGroup) b[secondGroup].gap = true;
    // no controle remoto a tecla Voltar basta; o botão é para o ponteiro
    b.push({ icon: 'back', label: tr('common.back'), run: () => this.dismiss(), back: true });
    return b;
  }

  /** Série: o primeiro botão toca o episódio da vez, só com o que o aparelho já sabe (sem pedir nada ao provedor). */
  private seriesPlayButton(): DetailButton {
    const resume = this.ctx.resume;
    const episodes: { id: string; season: number; number: number }[] = [];
    for (const s of this.seasonList()) s.episodes.forEach((e, i) => episodes.push({ id: e.id, season: e.season || s.season, number: e.number ?? i + 1 }));
    if (this.loadingEps || !episodes.length) {
      return {
        icon: 'series', label: tr('detail.see_eps'), primary: true,
        run: () => this.ctx.toast(tr(this.loadingEps ? 'common.loading' : 'detail.no_episodes')),
      };
    }
    const entryOf = (e: typeof episodes[number]) => resume.episodeEntry ? resume.episodeEntry(this.item.id, e.season, e.number, e.id) : resume.get(e.id);
    const watched = (e: typeof episodes[number]) => resume.isEpisodeWatched ? resume.isEpisodeWatched(this.item.id, e.season, e.number, e.id) : resume.isWatched(e.id);
    let last = -1, lastAt = 0;
    episodes.forEach((e, i) => {
      const at = entryOf(e)?.at ?? 0;
      if (at > lastAt) { last = i; lastAt = at; }
    });
    const play = (e: typeof episodes[number]): DetailButton => ({ icon: 'play', label: tr('detail.watch_ep', e.season, e.number), primary: true, run: () => this.ctx.playItem(e.id) });
    if (last >= 0) {
      // o último aberto continua sendo o da vez enquanto não for concluído, mesmo que por poucos segundos
      const e = episodes[last], current = entryOf(e);
      if (current && !current.done && !watched(e)) {
        if (current.pos < MIN_RESUME_SEC) return play(e);
        return { icon: 'play', label: tr('detail.continue_ep', e.season, e.number, fmtDuration(current.pos)), primary: true, run: () => this.ctx.playItem(e.id, 'resume') };
      }
    }
    // sem por onde seguir, começa pelas temporadas de verdade, não pelos especiais (temporada 0)
    const regular = episodes.filter((e) => e.season > 0);
    const start = regular.length ? regular : episodes;
    const after = last >= 0 ? episodes.find((e, i) => i > last && !watched(e)) : undefined;
    return play(after ?? start.find((e) => !watched(e)) ?? start[0]);
  }

  /** Último botão alcançável pelas setas: sem ponteiro, o Voltar fica de fora. */
  private lastButton(count: number): number {
    const pointer = typeof document !== 'undefined' && !!document.body?.classList?.contains('pointer');
    return Math.max(0, count - (pointer ? 1 : 2));
  }

  private toggleFav(): void {
    const on = this.ctx.core.raw.toggle_favorite(this.item.id);
    this.item = { ...this.item, fav: on };
    this.ctx.persistUser();
    this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
    this.render();
  }

  private seasonList(): { season: number; episodes: Item[] }[] {
    return this.info?.seasons ?? [];
  }

  private ratingsLine(it: Item): HTMLElement | null {
    const children: (HTMLElement | string)[] = [];
    if (it.imdb) {
      children.push(
        h('span', { class: 'detail-rating-imdb' },
          h('b', { class: 'imdb-star', html: ICONS.star }),
          ` ${ratingText(it.imdb.r)}`,
          h('span', { class: 'muted', text: ' · ' + votesText(it.imdb.v, getLang()) + ' · IMDb' }),
        ),
      );
    }
    const tmdbScore = this.meta?.tmdb_rating;
    const providerScore = this.meta?.provider_rating ?? it.rating;
    const secondary = tmdbScore && tmdbScore > 0 ? tmdbScore : (!it.imdb && providerScore && providerScore > 0 ? providerScore : null);
    if (secondary != null && secondary > 0) {
      const label = tmdbScore && tmdbScore > 0
        ? tr('detail.tmdb_rating', secondary.toFixed(1))
        : `★ ${secondary.toFixed(1)}`;
      children.push(h('span', { class: 'detail-tmdb-pill', text: label }));
    }
    if (children.length === 0) return null;
    return h('div', { class: 'imdb-line detail-ratings' }, ...children);
  }

  private renderBackdrop(it: Item): void {
    const logos = this.ctx.snap().settings.logos;
    const raw = (!logos || this.ctx.isLight())
      ? ''
      : (tmdbImgUrl(this.meta?.backdrop, 'w1280') || tmdbImgUrl(this.meta?.poster || it.cover, 'w780'));
    if (raw === this.lastArtKey) return;
    this.lastArtKey = raw;
    releaseImages(this.backdropEl);
    clear(this.backdropEl);
    if (raw) {
      this.backdropEl.appendChild(lazyImg(raw, 1280, 720, 'detail-backdrop-img'));
    }
  }

  private syncPlotUi(): void {
    if (!this.plotEl) return;
    const collapsible = this.isPlotCollapsible();
    this.plotEl.classList.toggle('detail-plot-clamped', collapsible && !this.plotExpanded);
    if (this.plotMoreEl) {
      this.plotMoreEl.textContent = tr(this.plotExpanded ? 'detail.read_less' : 'detail.read_more');
    }
  }

  /** Atualiza apenas classes de foco (sem recriar DOM nem recarregar imagens a cada tecla). */
  private syncFocus(): void {
    if (this.plotEl) {
      this.plotEl.classList.toggle('focus', this.zone === 'plot');
    }
    const showEpisodes = this.zone === 'seasons' || this.zone === 'episodes';
    if (showEpisodes !== this.episodesVisible) {
      this.episodesVisible = showEpisodes;
      this.episodeTitle.classList.toggle('visible', showEpisodes);
      const series = this.body.querySelector<HTMLElement>('.detail-series-wrap');
      if (showEpisodes && series) {
        const top = series.getBoundingClientRect().top - this.scrollEl.getBoundingClientRect().top + this.scrollEl.scrollTop - 88;
        this.scrollEl.scrollTo({ top: Math.max(0, top), behavior: 'smooth' });
      } else if (!showEpisodes) {
        this.scrollEl.scrollTo({ top: 0, behavior: 'smooth' });
      }
    }
    this.btnEls.forEach((el, i) => {
      el.classList.toggle('focus', this.zone === 'buttons' && i === this.btnIdx);
    });
    this.castEls.forEach((el, i) => {
      const focused = this.zone === 'cast' && i === this.castIdx;
      el.classList.toggle('focus', focused);
      if (focused && el.parentElement) {
        const list = el.parentElement;
        const margin = 16; // folga para escala e contorno do foco
        if (el.offsetLeft - margin < list.scrollLeft) list.scrollLeft = Math.max(0, el.offsetLeft - margin);
        else if (el.offsetLeft + el.offsetWidth + margin > list.scrollLeft + list.clientWidth) {
          list.scrollLeft = el.offsetLeft + el.offsetWidth + margin - list.clientWidth;
        }
      }
    });
    this.seasonRowEls.forEach((el, i) => {
      el.classList.toggle('current', i === this.seasonIdx);
      el.classList.toggle('focus', this.zone === 'seasons' && i === this.seasonIdx);
    });
    this.epView?.setActive(this.zone === 'episodes');
  }

  private castSection(): HTMLElement | null {
    const cast = this.castList();
    this.castEls = [];
    if (cast.length === 0) return null;
    this.castIdx = Math.min(this.castIdx, cast.length - 1);
    const showPhotos = this.ctx.snap().settings.logos && !this.ctx.isLight();
    const list = h('div', { class: 'detail-cast-list' });
    cast.forEach((member, idx) => {
      const photoUrl = showPhotos ? tmdbImgUrl(member.photo, 'w185') : '';
      const avatar = h('div', { class: 'detail-cast-avatar' }, h('span', { class: 'detail-cast-initials', text: initialsOf(member.name) }));
      if (photoUrl) {
        const img = lazyImg(photoUrl, 96, 96, 'detail-cast-img');
        img.addEventListener('error', () => {
          img.style.display = 'none';
        });
        avatar.appendChild(img);
      }
      const card = h(
        'div',
        { class: 'detail-cast-card focusable' },
        avatar,
        h('div', { class: 'detail-cast-name ell', text: member.name }),
        member.character ? h('div', { class: 'detail-cast-char ell', text: member.character }) : null,
      );
      card.addEventListener('mouseenter', () => {
        if (this.zone === 'cast' && this.castIdx === idx) return;
        this.zone = 'cast';
        this.castIdx = idx;
        this.syncFocus();
      });
      card.addEventListener('click', () => { void this.openActor(idx); });
      this.castEls.push(card);
      list.appendChild(card);
    });
    return h(
      'div',
      { class: 'detail-cast-section' },
      h('div', { class: 'col-title', text: tr('detail.cast') }),
      list,
    );
  }

  private async openActor(index: number): Promise<void> {
    const member = this.castList()[index];
    if (!member || this.actorPending) return;
    if (!member.tmdb_id) { this.ctx.toast(tr('actor.no_id')); return; }
    if (!this.ctx.tmdb.hasDetailKey()) { this.ctx.toast(tr('actor.no_key')); return; }
    this.actorPending = true;
    this.ctx.toast(tr('actor.loading'));
    try {
      const credits = await this.ctx.tmdb.fetchPersonCredits(member.tmdb_id, getLang(), this.ctl?.signal);
      if (!this.alive) return;
      const items = JSON.parse(this.ctx.core.raw.actor_credits_match(credits, this.ctx.nowSec())) as Item[];
      this.showActor(member.name, member.photo, items);
    } catch {
      if (this.alive) this.ctx.toast(tr('actor.network'));
    } finally {
      this.actorPending = false;
    }
  }

  private showActor(name: string, photo: string | null | undefined, items: Item[]): void {
    this.actorItems = uniqueActorItems(items);
    const grid = new VirtualView<Item>({
      rowH: 424, cellW: 250, cols: 6, viewportH: 848,
      cellClass: 'poster focusable', showPosition: true,
      render: (el, it) => {
        const size = sizePosterCell(el, grid);
        if (!it) { el.textContent = ''; return; }
        fillCard(el, cardOfItem(it, this.ctx.resume), size);
      },
      onHover: i => grid.setFocus(i, false),
      onPick: i => { grid.setFocus(i, false); this.openActorItem(i); },
    });
    this.actorView = grid;
    grid.setData(this.actorItems.length, i => this.actorItems[i]);
    if (this.actorItems.length) grid.setFocus(0);
    grid.setActive(true);
    const photoUrl = this.ctx.snap().settings.logos && !this.ctx.isLight() ? tmdbImgUrl(photo, 'w185') : '';
    const heading = h('div', { class: 'actor-heading' },
      photoUrl ? lazyImg(photoUrl, 72, 72) : null, h('h1', { text: name }));
    this.actorScreen = h('div', { class: 'screen actor-results', style: { position: 'absolute', top: '0', right: '0', bottom: '0', left: '0', zIndex: '25', background: 'var(--bg, #101018)', padding: '48px 64px' } },
      heading, this.actorItems.length ? grid.el : h('p', { class: 'muted', text: tr('actor.empty') }));
    this.el.appendChild(this.actorScreen);
  }

  private openActorItem(index: number): void {
    const item = this.actorItems[index];
    if (item) this.ctx.openDetail(item);
  }

  private render(): void {
    const posterUrl = tmdbImgUrl(this.meta?.poster || this.item.cover, 'w780') || (this.item.cover ?? '');
    const existingPoster = this.body.querySelector<HTMLImageElement>('.detail-cover-img');
    const poster = existingPoster && existingPoster.dataset.posterUrl === posterUrl && this.ctx.snap().settings.logos
      ? existingPoster : null;
    if (poster) poster.remove();
    // Volta do player e demais redesenhos: a lista de temporadas/episódios já montada é reaproveitada
    // (só o progresso muda); recriar o VirtualView e as miniaturas era o custo do "voltar" lento.
    const keepSeries = this.reusableSeriesWrap();
    if (keepSeries) keepSeries.remove();
    releaseImages(this.body);
    clear(this.body);
    this.btnEls = [];
    this.btnsEl = null;
    this.castBtnEl = null;
    this.castEls = [];
    if (!keepSeries) {
      this.seasonRowEls = [];
      this.epColEl = null;
      this.epView = null;
      this.seriesWrap = null;
    }
    const it = this.item;
    if (this.playedMarkAt < 0) this.followLastPlayed(); // marca de partida: só o que for tocado depois move o foco
    this.renderBackdrop(it);

    const cover = h('div', { class: 'cover' });
    const art = appendCover(cover, this.ctx.snap().settings.logos ? posterUrl : '', 300, 450, 'detail-cover-img', it.kind === 'live' ? 'live' : it.kind === 'vod' ? 'vod' : 'series', poster);
    if (art) art.dataset.posterUrl = posterUrl;

    const metaText = [it.kind === 'live' ? '' : tr(it.kind === 'series' ? 'kind.series' : 'kind.vod'), formatDetailMeta(it, this.meta)].filter(Boolean).join('  ·  ');
    const btns = this.buttons();
    this.btnIdx = Math.min(this.btnIdx, this.lastButton(btns.length));
    const btnEls = btns.map((b) => {
      const el = this.makeBtnEl(b);
      if (b.isCast) this.castBtnEl = el;
      return el;
    });
    this.btnEls = btnEls;
    this.btnsEl = h('div', { class: 'btns' }, ...btnEls);

    const q = parseQuality(it.name, it.cat);
    this.episodeTitle.textContent = q.title;
    const titleEl = h('h1', { text: (this.ctx.resume.isWatched(it.id) ? '✓ ' : '') + q.title });
    const badgesEl = q.badges.length > 0
      ? h('div', { class: 'detail-badges' }, ...q.badges.map((b) => h('span', { class: 'q-pill q-' + b.kind, text: b.label })))
      : null;

    const plotText = this.effectivePlot();
    const collapsible = this.isPlotCollapsible();
    this.plotMoreEl = collapsible ? h('span', { class: 'detail-plot-more', text: tr(this.plotExpanded ? 'detail.read_less' : 'detail.read_more') }) : null;
    this.plotEl = plotText
      ? h(
          'div',
          { class: 'plot' + (collapsible ? ' focusable detail-plot-toggle' : '') },
          h('span', { text: plotText }),
          this.plotMoreEl,
        )
      : null;
    if (this.plotEl && collapsible) {
      this.plotEl.addEventListener('click', () => {
        this.plotExpanded = !this.plotExpanded;
        this.syncPlotUi();
      });
    }
    this.syncPlotUi();

    const directors = this.meta?.directors ?? [];
    const directorEl = directors.length > 0
      ? h('div', { class: 'detail-director' }, h('strong', { text: tr('detail.director') + ': ' }), directors.slice(0, 3).join(', '))
      : null;

    const info = h(
      'div',
      { class: 'info' },
      badgesEl ? h('div', { class: 'detail-head' }, titleEl, badgesEl) : titleEl,
      this.ctx.resume.isWatched(it.id) ? h('div', { class: 'watched-tag', text: tr('watched.badge') }) : null,
      this.loadingMeta ? renderDetailLoadingIndicator(tr('detail.loading_meta')) : null,
      metaText ? h('div', { class: 'meta', text: metaText }) : null,
      this.ratingsLine(it),
      directorEl,
      this.plotEl,
      // só depois que a busca de dados terminou
      !this.plotEl && !this.loadingMeta && !this.loadingEps && it.kind !== 'live' ? h('div', { class: 'detail-noplot muted', text: tr('detail.no_plot') }) : null,
      this.btnsEl,
    );

    const castEl = this.castSection();
    if (castEl) info.appendChild(castEl);
    this.body.classList.toggle('detail-series', it.kind === 'series');
    if (shouldShowTmdbAttribution(this.meta)) {
      info.appendChild(h('div', { class: 'detail-tmdb-attr', text: tr('tmdb.attribution') }));
    }

    this.body.appendChild(cover);
    this.body.appendChild(info);
    if (it.kind === 'series') {
      if (keepSeries) {
        this.body.appendChild(keepSeries);
        this.refreshSeriesProgress();
      } else {
        const wrap = this.seriesBlock();
        this.seriesWrap = this.epView ? wrap : null;
        this.seriesWrapSig = this.seriesWrap ? this.seriesSignature() : '';
        this.body.appendChild(wrap);
      }
    }
    this.syncFocus();
  }

  /** Assinatura de tudo que muda o desenho da lista de episódios, exceto o progresso assistido. */
  private seriesSignature(): string {
    const seasons = this.seasonList();
    const meta = (this.meta?.seasons ?? []).map((s) => `${s.season}:${s.tmdb_loaded ? 1 : 0}:${s.episodes?.length ?? 0}`).join(',');
    const logos = this.ctx.snap().settings.logos ? 1 : 0;
    return [
      this.item.id, this.loadingEps ? 1 : 0, logos, this.ctx.isLight() ? 1 : 0, getLang(), meta,
      seasons.map((s) => `${s.season}:${s.episodes.length}`).join(','),
    ].join('|');
  }

  private reusableSeriesWrap(): HTMLElement | null {
    if (this.item.kind !== 'series' || !this.seriesWrap || !this.epView || this.loadingEps) return null;
    return this.seriesWrapSig === this.seriesSignature() ? this.seriesWrap : null;
  }

  /** Atualiza só o que o assistir muda: contagem por temporada e marcas das linhas visíveis. */
  private refreshSeriesProgress(): void {
    const seasons = this.seasonList();
    this.ctx.resume.rememberEpisodes?.(this.item.id, seasons);
    this.seasonIdx = Math.min(this.seasonIdx, seasons.length - 1);
    seasons.forEach((s, i) => {
      const sub = this.seasonRowEls[i]?.querySelector('.season-sub');
      if (!sub) return;
      const done = s.episodes.filter((e) => this.ctx.resume.isEpisodeWatched ? this.ctx.resume.isEpisodeWatched(this.item.id, e.season || s.season, e.number ?? 0, e.id) : this.ctx.resume.isWatched(e.id)).length;
      sub.textContent = done === 0 ? tr('detail.season_eps', s.episodes.length) : done >= s.episodes.length ? tr('detail.season_done') : tr('detail.season_seen', done, s.episodes.length);
    });
    const active = seasons[this.seasonIdx];
    if (active) this.episodes = active.episodes;
    this.epView?.refreshVisible();
  }

  private fillEpisodesColumn(seasonNum: number): void {
    const col = this.epColEl;
    if (!col) return;
    releaseImages(col);
    clear(col);
    if (this.loadingEps) {
      col.appendChild(loadingIndicator(tr('detail.loading_eps'), true));
      return;
    }
    const seasons = this.seasonList();
    const activeSeason = seasons[this.seasonIdx];
    if (!activeSeason) return;
    const seasonMeta = this.seasonMetaOf(seasonNum);
    this.episodes = activeSeason.episodes;

    const showThumbs = this.ctx.snap().settings.logos && !this.ctx.isLight();
    const hasRichEps = Boolean(seasonMeta?.episodes?.length) || showThumbs;
    const rowH = hasRichEps ? 104 : 64;
    const ev = new VirtualView<Item>({
      rowH,
      viewportH: hasRichEps ? 416 : 380,
      desktop: { rowH: hasRichEps ? 84 : 44 },
      render: (el, e) => {
        el.className = 'vcell row focusable detail-ep-row';
        releaseImages(el);
        el.textContent = '';
        if (!e) return;
        const epMeta = this.episodeMetaOf(e, seasonMeta);
        const still = showThumbs ? tmdbImgUrl(epMeta?.still || e.cover, 'w300') : '';
        if (showThumbs) {
          const box = h('div', { class: 'detail-ep-thumbbox' });
          appendCover(box, still, 160, 90, 'detail-ep-thumb', 'series');
          el.appendChild(box);
        }
        const epTitle = epMeta?.name && !e.name.includes(epMeta.name)
          ? `${e.number ? e.number + '. ' : ''}${epMeta.name}`
          : (e.number ? `${e.number}. ` : '') + e.name;
        const epOverview = (epMeta?.overview || e.plot || '').trim();
        const epRating = epMeta?.rating ?? e.rating;
        const topLine = h(
          'div',
          { class: 'detail-ep-head' },
          h('span', { class: 'name ell', text: epTitle }),
          epRating && epRating > 0
            ? h('span', { class: 'detail-ep-rating' }, h('span', { html: ICONS.star }), epRating.toFixed(1))
            : null,
        );
        const textCol = h(
          'div',
          { class: 'detail-ep-body' },
          topLine,
          epOverview ? h('div', { class: 'detail-ep-plot ell2', text: epOverview }) : null,
        );
        el.appendChild(textCol);

        const epSeason = e.season || seasonNum;
        const epNum = e.number ?? 0;
        const r = this.ctx.resume.episodeEntry ? this.ctx.resume.episodeEntry(this.item.id, epSeason, epNum, e.id) : this.ctx.resume.get(e.id);
        const epWatched = this.ctx.resume.isEpisodeWatched ? this.ctx.resume.isEpisodeWatched(this.item.id, epSeason, epNum, e.id) : this.ctx.resume.isWatched(e.id);
        if (epWatched) el.appendChild(h('span', { class: 'ok-mark', text: '✓' }));
        else if (r && r.dur) el.appendChild(h('span', { class: 'sub', text: `${clampPercent((r.pos / r.dur) * 100)}%` }));
        else if (e.pos && e.dur) el.appendChild(h('span', { class: 'sub', text: `${clampPercent((e.pos / e.dur) * 100)}%` }));
      },
      onHover: (i) => {
        this.epFocus = i;
        if (this.zone !== 'episodes') {
          this.zone = 'episodes';
          this.syncFocus();
        }
        this.epView?.setFocus(i, false);
      },
      onPick: (i) => {
        this.epFocus = i;
        const e = this.episodes[i];
        if (e) this.ctx.playItem(e.id);
      },
    });
    ev.setData(this.episodes.length, (i) => this.episodes[i]);
    ev.setFocus(Math.min(this.epFocus, Math.max(0, this.episodes.length - 1)));
    ev.setActive(this.zone === 'episodes');
    if (isDesktopUi()) {
      const epRowH = hasRichEps ? 84 : 44;
      ev.el.style.height = Math.min(Math.max(160, this.episodes.length * epRowH), Math.max(240, window.innerHeight - 220)) + 'px';
    }
    this.epView = ev;

    if (seasonMeta?.overview) {
      col.appendChild(h('div', { class: 'detail-season-plot', text: seasonMeta.overview }));
    }
    col.appendChild(ev.el);
  }

  private switchSeason(newIdx: number, immediateFetch: boolean): void {
    const seasons = this.seasonList();
    if (newIdx < 0 || newIdx >= seasons.length) return;
    if (newIdx !== this.seasonIdx) {
      this.seasonIdx = newIdx;
      this.epFocus = 0;
      this.fillEpisodesColumn(seasons[this.seasonIdx].season);
    }
    this.syncFocus();
    const seasonNum = seasons[this.seasonIdx].season;
    if (immediateFetch) {
      this.clearSeasonTimer();
      void this.ensureSeasonMeta(seasonNum);
    } else {
      this.scheduleSeasonMeta(seasonNum);
    }
  }

  private seriesBlock(): HTMLElement {
    const wrap = h('div', { class: 'detail-series-wrap' });
    if (this.loadingEps) {
      wrap.appendChild(renderDetailLoadingIndicator(tr('detail.loading_eps')));
      return wrap;
    }
    const seasons = this.seasonList();
    if (seasons.length === 0) {
      wrap.appendChild(h('div', { class: 'muted', text: tr('common.none') }));
      return wrap;
    }
    this.seasonIdx = Math.min(this.seasonIdx, seasons.length - 1);
    const activeSeason = seasons[this.seasonIdx];

    const sl = h('div', { class: 'detail-seasons-col' }, h('div', { class: 'col-title', text: tr('detail.seasons') }));
    this.ctx.resume.rememberEpisodes?.(this.item.id, seasons);
    const total = seasons.reduce((n, s) => n + s.episodes.length, 0);
    this.ctx.resume.setSeriesTotal(this.item.id, total);
    this.seasonRowEls = [];
    seasons.forEach((s, i) => {
      const done = s.episodes.filter((e) => this.ctx.resume.isEpisodeWatched ? this.ctx.resume.isEpisodeWatched(this.item.id, e.season || s.season, e.number ?? 0, e.id) : this.ctx.resume.isWatched(e.id)).length;
      const row = h(
        'div',
        { class: 'row focusable season-row', style: { height: '76px' } },
        h(
          'div',
          { class: 'season-text' },
          h('div', { class: 'name ell', text: tr('detail.season', s.season) }),
          h('div', { class: 'season-sub ell', text: done === 0 ? tr('detail.season_eps', s.episodes.length) : done >= s.episodes.length ? tr('detail.season_done') : tr('detail.season_seen', done, s.episodes.length) }),
        ),
      );
      row.addEventListener('mouseenter', () => {
        if (this.zone === 'seasons' && this.seasonIdx === i) return;
        this.zone = 'seasons';
        this.switchSeason(i, false);
      });
      row.addEventListener('click', () => {
        this.zone = 'episodes';
        this.switchSeason(i, true);
      });
      this.seasonRowEls.push(row);
      sl.appendChild(row);
    });

    this.epColEl = h('div', { class: 'detail-episodes-col' });
    this.fillEpisodesColumn(activeSeason.season);

    wrap.appendChild(sl);
    wrap.appendChild(this.epColEl);
    return wrap;
  }

  private moveButtonVertically(direction: 'up' | 'down'): boolean {
    const best = verticalElement(this.btnEls.slice(0, this.lastButton(this.btnEls.length) + 1), this.btnIdx, direction);
    if (best < 0) return false;
    this.btnIdx = best;
    return true;
  }

  onKey(k: LogicalKey): boolean {
    if (this.actorScreen) {
      if (k === 'back') {
        releaseImages(this.actorScreen); this.actorScreen.remove(); this.actorScreen = null; this.actorView = null;
        this.zone = 'cast'; this.syncFocus(); return true;
      }
      const grid = this.actorView;
      if (grid && (k === 'up' || k === 'down' || k === 'left' || k === 'right')) {
        const next = moveInGrid(grid.focusIndex, k, grid.columns, grid.itemCount);
        if (next !== null) grid.setFocus(next);
      } else if (grid && k === 'ok') this.openActorItem(grid.focusIndex);
      return true;
    }
    if (k === 'back') {
      if (this.zone !== 'buttons') {
        this.zone = 'buttons';
        this.syncFocus();
      } else {
        this.dismiss();
      }
      return true;
    }

    const cast = this.castList();
    const seasons = this.seasonList();

    if (this.zone === 'plot') {
      if (k === 'ok') {
        this.plotExpanded = !this.plotExpanded;
        this.syncPlotUi();
      } else if (k === 'down') {
        this.zone = 'buttons';
        this.syncFocus();
      }
      return true;
    }

    if (this.zone === 'buttons') {
      // os botões desenhados valem: montá-los de novo percorreria todos os episódios a cada tecla
      if (k === 'left') this.btnIdx = Math.max(0, this.btnIdx - 1);
      else if (k === 'right') this.btnIdx = Math.min(this.lastButton(this.btnEls.length), this.btnIdx + 1);
      else if ((k === 'up' || k === 'down') && this.moveButtonVertically(k)) {
        this.syncFocus();
        return true;
      } else if (k === 'ok') {
        this.btnRuns.get(this.btnEls[this.btnIdx])?.();
        return true;
      } else if (k === 'up' && this.isPlotCollapsible()) {
        this.zone = 'plot';
      } else if (k === 'down') {
        if (cast.length > 0) this.zone = 'cast';
        else if (this.item.kind === 'series' && seasons.length > 0) this.zone = 'seasons';
        else return true;
      } else return true;
      this.syncFocus();
      return true;
    }

    if (this.zone === 'cast') {
      if (k === 'left') this.castIdx = Math.max(0, this.castIdx - 1);
      else if (k === 'right') this.castIdx = Math.min(cast.length - 1, this.castIdx + 1);
      else if (k === 'up') this.zone = 'buttons';
      else if (k === 'ok') { void this.openActor(this.castIdx); return true; }
      else if (k === 'down' && this.item.kind === 'series' && seasons.length > 0) this.zone = 'seasons';
      else return true;
      this.syncFocus();
      return true;
    }

    if (this.zone === 'seasons') {
      if (k === 'up') {
        if (this.seasonIdx > 0) {
          this.switchSeason(this.seasonIdx - 1, false);
          return true;
        }
        this.zone = cast.length > 0 ? 'cast' : 'buttons';
        this.syncFocus();
      } else if (k === 'down') {
        if (this.seasonIdx < seasons.length - 1) {
          this.switchSeason(this.seasonIdx + 1, false);
        }
      } else if (k === 'right' || k === 'ok') {
        this.clearSeasonTimer();
        const cur = seasons[this.seasonIdx];
        if (cur) void this.ensureSeasonMeta(cur.season);
        if (this.episodes.length > 0) {
          this.zone = 'episodes';
          this.syncFocus();
        }
      }
      return true;
    }

    const ev = this.epView;
    if (!ev) return true;
    if (k === 'up') {
      if (ev.focusIndex === 0) {
        this.zone = cast.length > 0 ? 'cast' : 'buttons';
        this.syncFocus();
      } else {
        ev.setFocus(ev.focusIndex - 1);
        this.epFocus = Math.max(0, ev.focusIndex);
      }
    } else if (k === 'down') {
      ev.setFocus(ev.focusIndex + 1);
      this.epFocus = ev.focusIndex;
    } else if (k === 'yellow') {
      const e = this.episodes[ev.focusIndex];
      if (e) {
        const epSeason = e.season || seasons[this.seasonIdx].season;
        const epNum = e.number ?? 0;
        const watched = this.ctx.resume.isEpisodeWatched ? this.ctx.resume.isEpisodeWatched(this.item.id, epSeason, epNum, e.id) : this.ctx.resume.isWatched(e.id);
        if (this.ctx.resume.setEpisodeWatched) this.ctx.resume.setEpisodeWatched(this.item.id, epSeason, epNum, e.id, !watched);
        else this.ctx.resume.setWatched(e.id, !watched);
        this.switchSeason(this.seasonIdx, false);
        const curEl = this.epColEl;
        if (curEl) {
          this.fillEpisodesColumn(seasons[this.seasonIdx].season);
          this.syncFocus();
        }
      }
    } else if (k === 'left') {
      this.zone = 'seasons';
      this.syncFocus();
    } else if (k === 'ok') {
      const e = this.episodes[ev.focusIndex];
      if (e) this.ctx.playItem(e.id);
    }
    return true;
  }

  refresh(): void {
    if (this.actorView) {
      this.actorItems = this.actorItems.map(item => {
        const fresh = this.ctx.core.item(item.id);
        return fresh && fresh.kind === item.kind ? fresh : item;
      });
      this.actorView.refreshVisible();
    }
    if (this.item.kind === 'vod') this.item = this.ctx.core.vodInfo(this.item.id) ?? this.ctx.core.item(this.item.id) ?? this.item;
    else {
      this.item = this.ctx.core.item(this.item.id) ?? this.item;
      this.info = this.ctx.core.seriesInfo(this.item.id);
    }
    this.meta = this.ctx.core.metadataGet(this.item.id, this.ctx.nowSec()) ?? this.meta;
    this.followLastPlayed();
    this.render();
  }

  private playedMarkAt = -1;

  /** Depois de assistir (inclusive o "próximo episódio" do player), o foco vai para o último episódio tocado. */
  private followLastPlayed(): void {
    if (this.item.kind !== 'series' || this.loadingEps) return;
    const seasons = this.seasonList();
    let best = this.playedMarkAt < 0 ? 0 : this.playedMarkAt, si = -1, ei = -1;
    seasons.forEach((s, i) => s.episodes.forEach((e, j) => {
      const at = this.ctx.resume.get(e.id)?.at ?? 0;
      if (at > best) { best = at; si = i; ei = j; }
    }));
    if (this.playedMarkAt < 0) { this.playedMarkAt = Math.max(best, 0); return; }
    this.playedMarkAt = Math.max(this.playedMarkAt, best, 0);
    if (si < 0) return;
    if (si !== this.seasonIdx) this.seriesWrapSig = '';
    this.seasonIdx = si;
    this.epFocus = ei;
    this.zone = 'episodes';
  }
}
