// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Player em tela cheia: OSD (canal, programa, progresso), controles clicáveis (play/pause, ±10 s,
 * barra de progresso, faixas, voltar), indicador "Reconectando…", pergunta de retomada e oferta do
 * próximo episódio. O DOM do OSD é criado uma vez e só atualizado (clique/hover não se perdem).
 */

import { verticalElement } from '../spatial';

import type { LogicalKey } from '../../input/keys';
import { rememberChannelFormat, sourceIdOfItem } from '../../core/format-memory';
import { castButtonMode, castItemEligible } from '../../core/cast';
import { isDigit } from '../../input/keys';
import { episodeTag, ratioOf, seriesIdOfEpisode } from '../../core/resume';
import { PercentThrottle, STEP_DEBOUNCE_MS } from '../../player/buffering';
import { streamType, type AspectMode } from '../../player/adapter';
import { shouldShowPlayerClock } from '../../core/storage';
import { DEFAULT_SUBTITLE_STYLE, SubtitleQueue, subtitleCss, effectiveSubtitleDelay, safeSubtitleMarkup, type SubtitleStyle } from '../../core/subtitles';
import type { Item } from '../../types';
import { fmtBytes, fmtRecDuration } from '../../core/recorder';
import type { Ctx, Screen } from '../ctx';
import { h, ICONS, LOGO_SVG } from '../dom';
import { isDesktopUi, ignoreCarriedClicks } from '../desktopmode';
import { isPortraitMobileUi } from '../touch';
import { decoratePlayer } from '../desktop';
import { imageUrl } from '../img';
import { loadingIndicator, setLoadingLabel } from '../loading';
import { fmtClock, fmtDuration, tr, trackName } from '../strings';

const OSD_MS = 5000;
const HINT_VIEWS = 3;
const SEEK_STEPS = [10, 30, 60, 300, 600];
const SKIP_INTRO_STEPS = [0, 30, 45, 60, 75, 85, 90, 120];
const MANUAL_SKIP_WINDOW_MS = 10 * 60_000;
const MINI_GUIDE_ROWS = 8;

export class PlayerScreen implements Screen {
  readonly el: HTMLElement;
  /** Zera a contagem de cliques próprios; a tela nova começa sem nenhum. */
  private forgetClicks: () => void;
  private osd: HTMLElement;
  private clock: HTMLElement;
  private entry: HTMLElement;
  private status: HTMLElement;
  private statusIndicator: HTMLElement | null = null;
  private chNum: HTMLElement;
  private chName: HTMLElement;
  private quality: HTMLElement;
  private progLine: HTMLElement;
  private nextLine: HTMLElement;
  private bar: HTMLElement;
  private barFill: HTMLElement;
  private times: HTMLElement;
  private tPos: HTMLElement;
  private tState: HTMLElement;
  private tDur: HTMLElement;
  private hints: HTMLElement;
  private btnPlay: HTMLElement;
  private btnRetry: HTMLElement;
  private btnCast: HTMLElement;
  private btnRew: HTMLElement;
  private btnFwd: HTMLElement;
  private btnUp: HTMLElement;
  private btnDown: HTMLElement;
  private btnBack: HTMLElement;
  private ctl: HTMLElement;
  private buttons: { el: HTMLElement; run: () => void; kind: 'vod' | 'live' | 'both' }[] = [];
  private focusedButton: HTMLElement | null = null;
  private timeline = false;
  private seekTarget: number | null = null;
  private seekCount = 0;
  private seekDirection = 0;
  private seekTimer: ReturnType<typeof setTimeout> | undefined;
  private osdTimer: ReturnType<typeof setTimeout> | undefined;
  private tick: ReturnType<typeof setInterval> | undefined;
  private osdVisible = true;
  private active = false;
  private unsub: (() => void)[] = [];
  private promptOpen = false;
  private last: Record<string, string> = {};
  private seekMenu: HTMLElement | null = null;
  private seekMenuIndex = 0;
  private seekSeconds = 10;
  private subtitle = h('div', { class: 'subtitle-layer' });
  /** Filtro de imagem sobre o plano de vídeo do AVPlay: abaixo de legendas e controles. */
  private shade = h('div', { class: 'video-shade' });
  private subtitleQueue: SubtitleQueue;
  private subtitleTick: ReturnType<typeof setInterval> | undefined;
  private subtitleLastId: string | null = null;
  private subtitleLastPos = 0;
  private subtitleEnabled = true;
  private subtitleStyleKey = '';
  private stepTarget: string | null = null;
  private stepTimer: ReturnType<typeof setTimeout> | undefined;
  private cornerNote = h('div', { class: 'player-corner-note' });
  private cornerTimer: ReturnType<typeof setTimeout> | undefined;
  private pctThrottle = new PercentThrottle(500);
  private skipHint = h('div', { class: 'intro-skip-hint', text: tr('series.skip_hint') });
  private nextCard = h('div', { class: 'next-episode-card' });
  private nextText = h('div');
  private nextNow = h('span', { class: 'btn focusable' });
  private nextCancel = h('span', { class: 'btn focusable' });
  private nextId: string | null = null;
  private nextLoading: string | null = null;
  private nextButtonLoading: string | null = null;
  private nextFor: string | null = null;
  private nextDismissed: string | null = null;
  private nextDeadline = 0;
  private nextFocus = 0;
  private sleepDeadline = 0;
  private sleepAtEnd = false;
  private sleepWarned = false;
  private sleepWaiting = false;
  private sleepWarningOpen = false;
  private btnSkip: HTMLElement;
  private btnRecord: HTMLElement;
  private btnFav: HTMLElement;
  private btnLast: HTMLElement;
  private btnCatchup: HTMLElement;
  private btnNext: HTMLElement;
  private recBadge: HTMLElement;
  private btnMiniGuide: HTMLElement;
  private miniGuide: HTMLElement;
  private miniGuideTitle: HTMLElement;
  private miniGuideHint: HTMLElement;
  private miniGuideRows: { el: HTMLElement; num: HTMLElement; name: HTMLElement; epg: HTMLElement; bar: HTMLElement }[] = [];
  private miniGuideOpen = false;
  private miniGuideCat = '';
  private miniGuideCatLabel = '';
  private miniGuideSavedCat = '';
  private miniGuideIndex = 0;
  private miniGuideTotal = 0;
  private miniGuideWindowOffset = -1;
  private miniGuideItems: Item[] = [];
  private miniGuideEpgCache: { minute: number; cat: string; offset: number; map: Record<string, import('../../types').NowNext> } | null = null;
  private pauseOverlay: HTMLElement;
  private pauseBg: HTMLElement;
  private pauseThumb: HTMLElement;
  private pauseTitle: HTMLElement;
  private pauseMeta: HTMLElement;
  private pauseProgress: HTMLElement;
  private pauseProgressFill: HTMLElement;

  constructor(private readonly ctx: Ctx) {
    this.subtitleQueue = new SubtitleQueue(ctx.core.raw);
    const savedSeek = ctx.prefs?.().seekStepSeconds;
    if (savedSeek && SEEK_STEPS.includes(savedSeek)) this.seekSeconds = savedSeek;
    this.clock = h('div', { class: 'player-clock' });
    this.entry = h('div', { class: 'player-entry' });
    this.status = h('div', { class: 'player-status' });
    this.chNum = h('span', { class: 'chnum' });
    this.chName = h('span', { class: 'chname ell' });
    this.quality = h('span', { class: 'q-badges' });
    this.progLine = h('div', { class: 'prog' });
    this.nextLine = h('div', { class: 'next' });
    this.barFill = h('i');
    this.bar = h('div', { class: 'bar' }, this.barFill);
    this.tPos = h('span');
    this.tState = h('span');
    this.tDur = h('span');
    this.times = h('div', { class: 'times' }, this.tPos, this.tState, this.tDur);
    this.hints = h('div', { class: 'hints', text: tr('player.hints') });
    const mk = (label: string, icon: string, run: () => void, cls = '', kind: 'vod' | 'live' | 'both' = 'both') => {
      const b = h('span', { class: 'pbtn ' + cls, attrs: { 'aria-label': label } }, h('span', { class: 'pbtn-icon', html: ICONS[icon] }), h('span', { class: 'pbtn-label', text: label }));
      this.buttons.push({ el: b, run, kind });
      b.addEventListener('mouseenter', () => { this.focusedButton = b; this.timeline = false; this.paintFocus(); });
      b.addEventListener('click', (e) => {
        e.stopPropagation();
        run();
        this.showOsd();
      });
      return b;
    };
    this.btnRew = mk(tr('player.rew'), 'rewind', () => { this.subtitleQueue.clear(); ctx.playback.seekBy(-this.seekSeconds * 1000); }, '', 'vod');
    this.btnPlay = mk(tr('player.pause'), 'pause', () => ctx.playback.togglePause(), 'main', 'vod');
    this.focusedButton = this.btnPlay;
    this.btnFwd = mk(tr('player.fwd'), 'forward', () => { this.subtitleQueue.clear(); ctx.playback.seekBy(this.seekSeconds * 1000); }, '', 'vod');
    this.btnDown = mk(tr('player.channel_down'), 'channelDown', () => this.channelStep('ch_down'), '', 'live');
    this.btnUp = mk(tr('player.channel_up'), 'channelUp', () => this.channelStep('ch_up'), '', 'live');
    const btnAudio = mk(tr('player.audio'), 'audio', () => this.trackMenu('audio'));
    const btnSub = mk(tr('player.subtitles'), 'subtitles', () => this.trackMenu('subtitle'));
    this.btnNext = mk(tr('player.next_button'), 'next', () => { const id = ctx.playback.currentId; if (id) void ctx.playback.nextEpisodeOf(id).then(next => { if (next && ctx.playback.currentId === id) ctx.playItem(next.id, 'start'); }).catch(() => ctx.toast('Não foi possível carregar os episódios')); }, '', 'vod');
    this.btnNext.dataset.nextEpisode = '1';
    this.btnCatchup = mk(tr('player.catchup'), 'catchup', () => this.catchupMenu(), '', 'live');
    this.btnCatchup.dataset.catchup = '1';
    this.btnFav = mk(tr('live.favorite'), 'star', () => this.onKey('red'), '', 'live');
    this.btnLast = mk(tr('player.last'), 'lastChannel', () => this.onKey('yellow'), '', 'live');
    this.btnMiniGuide = mk(tr('player.mini_guide'), 'guide', () => this.openMiniGuide(), '', 'live');
    this.btnSkip = mk(tr('series.skip_intro'), 'skipIntro', () => this.skipIntro(), '', 'vod');
    this.btnRecord = mk(tr('rec.button'), 'record', () => this.toggleRecord());
    this.btnRecord.style.display = 'none';
    this.btnRetry = mk(tr('player.retry'), 'retry', () => ctx.playback.retry());
    this.btnCast = mk(tr('cast.button'), 'cast', () => this.castNow());
    this.btnCast.style.display = 'none';
    const btnMore = mk(tr('player.more'), 'more', () => this.moreMenu());
    btnMore.dataset.more = '1';
    this.btnBack = mk(tr('common.back'), 'back', () => this.onKey('back'), 'back');
    this.ctl = h('div', { class: 'ctl' }, this.btnRew, this.btnPlay, this.btnFwd, this.btnDown, this.btnUp, btnAudio, btnSub, this.btnNext, this.btnCatchup, this.btnFav, this.btnLast, this.btnMiniGuide, this.btnSkip, this.btnRecord, this.btnCast, this.btnRetry, btnMore, this.btnBack);
    // clique na barra = ir para aquele ponto (somente VOD)
    this.bar.addEventListener('click', (e) => {
      e.stopPropagation();
      // no computador a barra é arrastável e a busca sai ao soltar
      if (ctx.playback.live || isDesktopUi()) return;
      const r = this.bar.getBoundingClientRect();
      if (r.width > 0) ctx.playback.seekToFraction(Math.max(0, Math.min(1, ((e as MouseEvent).clientX - r.left) / r.width)));
      this.showOsd();
    });
    if (isDesktopUi()) {
      decoratePlayer({
        controls: this.ctl,
        bar: this.bar,
        fill: this.barFill,
        seekable: () => !ctx.playback.live,
        duration: () => ctx.playback.duration?.() ?? ctx.playback.adapter.duration(),
        seek: (fraction) => {
          this.subtitleQueue.clear();
          ctx.playback.seekToFraction(fraction);
          this.showOsd();
        },
        keepVisible: () => this.showOsd(),
      });
    }
    this.updateSeekLabels();
    this.osd = h('div', { class: 'osd' }, h('div', { class: 'top' }, this.chNum, this.chName, this.quality), this.progLine, this.nextLine, this.bar, this.times, this.ctl, this.hints);
    this.osd.addEventListener('click', (e) => e.stopPropagation());
    this.nextNow.textContent = tr('series.play_now'); this.nextCancel.textContent = tr('common.cancel');
    this.nextNow.addEventListener('click', e => { e.stopPropagation(); this.playNext(); });
    this.nextCancel.addEventListener('click', e => { e.stopPropagation(); this.cancelNext(); });
    this.nextCard.appendChild(this.nextText); this.nextCard.appendChild(this.nextNow); this.nextCard.appendChild(this.nextCancel);
    this.nextCard.style.display = 'none';
    this.skipHint.addEventListener('click', e => { e.stopPropagation(); this.skipIntro(); });
    this.pauseBg = h('img', { class: 'player-pause-bg', attrs: { alt: '' } });
    this.pauseBg.style.display = 'none';
    this.pauseThumb = h('img', { class: 'player-pause-thumb', attrs: { alt: '' } });
    this.pauseThumb.style.display = 'none';
    this.pauseTitle = h('div', { class: 'player-pause-title ell' });
    this.pauseMeta = h('div', { class: 'player-pause-meta ell' });
    this.pauseProgressFill = h('i');
    this.pauseProgress = h('div', { class: 'player-pause-progress' }, this.pauseProgressFill);
    const pauseBtn = h(
      'span',
      { class: 'btn primary focusable focus player-pause-btn' },
      h('span', { html: ICONS.play, attrs: { 'aria-hidden': 'true' } }),
      tr('player.pause_resume_hint'),
    );
    pauseBtn.addEventListener('click', (e) => { e.stopPropagation(); ctx.playback.resumeSuspended(); this.showOsd(); });
    const pauseCard = h(
      'div',
      { class: 'player-pause-card' },
      h('div', { class: 'player-pause-brand', html: `${LOGO_SVG}<span class="player-pause-brand-name">${tr('app.name')}</span>` }, h('span', { class: 'player-pause-badge', text: tr('player.paused_badge') })),
      h('div', { class: 'player-pause-body' }, this.pauseThumb, h('div', { class: 'player-pause-info' }, this.pauseTitle, this.pauseMeta, this.pauseProgress)),
      h('div', { class: 'player-pause-actions' }, pauseBtn),
    );
    pauseCard.addEventListener('click', (e) => e.stopPropagation());
    this.pauseOverlay = h('div', { class: 'player-pause-overlay' }, this.pauseBg, pauseCard);
    this.pauseOverlay.style.display = 'none';
    this.pauseOverlay.addEventListener('click', (e) => { e.stopPropagation(); ctx.playback.resumeSuspended(); this.showOsd(); });
    this.miniGuideTitle = h('div', { class: 'mini-guide-head ell', text: tr('player.mini_guide') });
    const miniGuideList = h('div', { class: 'mini-guide-list' });
    for (let i = 0; i < MINI_GUIDE_ROWS; i++) {
      const num = h('span', { class: 'mg-num' });
      const name = h('div', { class: 'mg-name ell' });
      const epg = h('div', { class: 'mg-epg ell' });
      const bar = h('i');
      const row = h('div', { class: 'mini-guide-row focusable' }, num, h('div', { class: 'mg-info' }, name, epg, h('div', { class: 'mini-progress mg-bar' }, bar)));
      row.addEventListener('mouseenter', () => {
        if (!this.miniGuideOpen) return;
        const start = this.miniGuideStart();
        if (start + i < this.miniGuideTotal) { this.miniGuideIndex = start + i; this.renderMiniGuide(); }
      });
      row.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!this.miniGuideOpen) return;
        const start = this.miniGuideStart();
        if (start + i < this.miniGuideTotal) { this.miniGuideIndex = start + i; this.tuneMiniGuide(); }
      });
      miniGuideList.appendChild(row);
      this.miniGuideRows.push({ el: row, num, name, epg, bar });
    }
    this.miniGuideHint = h('div', { class: 'mini-guide-hint', text: tr('player.mini_guide_hint') });
    this.miniGuide = h('div', { class: 'mini-guide' }, this.miniGuideTitle, miniGuideList, this.miniGuideHint);
    this.miniGuide.style.display = 'none';
    this.miniGuide.addEventListener('click', (e) => e.stopPropagation());
    this.recBadge = h('div', { class: 'player-rec-badge' });
    this.recBadge.style.display = 'none';
    this.el = h('div', { class: 'player' }, this.shade, this.subtitle, this.clock, this.recBadge, this.entry, this.status, this.cornerNote, this.skipHint, this.nextCard, this.miniGuide, this.osd, this.pauseOverlay);
    // mouse: mexer mostra o OSD; clicar no vídeo pausa/retoma (VOD) ou mostra o OSD (ao vivo)
    this.forgetClicks = ignoreCarriedClicks(this.el);
    this.el.addEventListener('mousemove', () => this.pokeOsd());
    this.el.addEventListener('click', () => {
      if (this.miniGuideOpen) { this.closeMiniGuide(); return; }
      if (ctx.playback.suspended) { ctx.playback.resumeSuspended(); this.showOsd(); return; }
      if (!ctx.playback.live) ctx.playback.togglePause();
      this.showOsd();
    });
    this.cornerNote.style.display = 'none';
    this.draw();
  }

  onShow(): void {
    this.forgetClicks();
    this.active = true;
    if (isDesktopUi()) document.body.classList.add('in-player');
    this.hints.style.display = this.countHintView() ? '' : 'none';
    this.showOsd();
    if (!this.tick) this.tick = setInterval(() => { if (this.active) this.draw(); else this.updateConveniences(); }, 1000);
    this.unsub.push(this.ctx.playback.onChange(() => this.draw()));
    if (this.ctx.cast) this.unsub.push(this.ctx.cast.onChange(() => { if (this.active) this.draw(); }));
    if (this.ctx.playback.onSubtitle) this.unsub.push(this.ctx.playback.onSubtitle(cue => {
      if (!this.subtitleEnabled) return;
      const id = this.ctx.playback.currentId;
      const pos = this.ctx.playback.adapter.position();
      // Só limpa em troca de item ou salto para trás (evita apagar falas na fila com atraso grande).
      if (id !== this.subtitleLastId || pos + 1500 < this.subtitleLastPos) {
        this.subtitleQueue.clear();
        this.subtitleLastId = id;
        this.subtitleLastPos = pos;
      } else if (pos > this.subtitleLastPos) {
        this.subtitleLastPos = pos;
      }
      this.subtitleQueue.add(cue);
    }));
    this.subtitleTick = setInterval(() => this.drawSubtitle(), 100);

    this.checkPrompt();
  }

  onHide(): void {
    this.active = false;
    if (isDesktopUi()) document.body.classList.remove('in-player', 'osd-idle');
    this.closeMiniGuide();
    this.closeSeekMenu();
    if (this.tick && !this.sleepDeadline && !this.sleepAtEnd) { clearInterval(this.tick); this.tick = undefined; }
    if (this.subtitleTick) clearInterval(this.subtitleTick);
    this.subtitleQueue.clear();
    this.subtitleLastId = null;
    this.subtitleLastPos = 0;
    if (this.cornerTimer) clearTimeout(this.cornerTimer);
    if (this.stepTimer) clearTimeout(this.stepTimer);
    this.stepTimer = undefined; this.stepTarget = null;
    this.cornerNote.style.display = 'none';
    this.nextId = null; this.nextFor = null; this.nextCard.style.display = 'none';
    if (this.seekTimer) clearTimeout(this.seekTimer);
    if (this.osdTimer) clearTimeout(this.osdTimer);
    for (const u of this.unsub) u();
    this.unsub = [];
  }

  modalKey(): void { this.showOsd(); }

  refresh(): void {
    this.draw();
    this.checkPrompt();
  }

  private pokeOsd(): void {
    // no computador os controles ficam enquanto o mouse se mexe
    if (!this.osdVisible || isDesktopUi()) this.showOsd();
  }

  /** A dica fixa ensina os comandos nas primeiras vezes; depois só ocupa espaço. */
  private countHintView(): boolean {
    const seen = this.ctx.prefs().playerHintViews ?? 0;
    if (seen >= HINT_VIEWS) return false;
    this.ctx.savePrefs?.({ playerHintViews: seen + 1 });
    return true;
  }

  private showOsd(): void {
    this.osdVisible = true;
    this.osd.classList.remove('hidden');
    if (isDesktopUi()) document.body.classList.remove('osd-idle');
    if (this.osdTimer) clearTimeout(this.osdTimer);
    this.osdTimer = setTimeout(() => {
      if (this.ctx.modal.open || this.ctx.playback.state === 'error' || this.seekMenu || this.seekTarget !== null) { this.showOsd(); return; }
      this.osdVisible = false;
      this.osd.classList.add('hidden');
      // o cursor e a barra de título somem junto
      if (isDesktopUi() && this.active) document.body.classList.add('osd-idle');
    }, isDesktopUi() ? 3000 : OSD_MS);
  }

  /** Escreve só se mudou (evita trabalho de layout a cada segundo). */
  private set(key: string, el: HTMLElement, text: string): void {
    if (this.last[key] === text) return;
    this.last[key] = text;
    el.textContent = text;
  }

  /** Em pé, Voltar fica sobre o canto superior esquerdo do vídeo em vez de empurrar uma 2ª linha no rodapé. */
  private syncPortraitBack(): void {
    const portrait = typeof document !== 'undefined' && !!document.documentElement?.classList?.contains('mobile-portrait');
    const target = portrait ? this.el : this.ctl;
    if (this.btnBack.parentElement !== target) {
      if (portrait) this.el.insertBefore(this.btnBack, this.osd);
      else this.ctl.appendChild(this.btnBack);
    }
  }

  private draw(): void {
    this.syncPortraitBack();
    const snap = this.ctx.snap();
    const pb = this.ctx.playback;
    const ch = snap.session?.channel;
    const live = ch ? (pb.live && ch.live) : pb.live;
    const overlay = pb.adapter.name === 'avplay' ? pb.videoFilter : 'normal';
    const shadeClass = overlay === 'normal' ? 'video-shade' : 'video-shade ' + overlay;
    if (this.shade.className !== shadeClass) this.shade.className = shadeClass;
    const showClock = shouldShowPlayerClock(this.ctx.prefs?.().playerClock, live);
    this.clock.style.display = showClock ? '' : 'none';
    if (showClock) this.set('clock', this.clock, fmtClock(this.ctx.nowSec()));
    this.set('entry', this.entry, snap.entry ?? '');
    this.drawPauseCard(snap, ch);
    const st = pb.state;
    if (st === 'error' && this.last.errorState !== st) this.showOsd();
    this.last.errorState = st;
    let msg = '';
    let base = '';
    if (pb.reconnecting > 0) {
      const saved = pb.savedPointSec?.() ?? null;
      msg = saved === null ? tr('player.reconnecting', pb.reconnecting) : tr('player.reconnecting_saved', pb.reconnecting, fmtDuration(saved));
    }
    else if (st === 'error') msg = pb.errorMessage();
    else if ((st === 'loading' && !pb.frameRendered) || (st === 'buffering' && (pb.hasPlayed || !pb.frameRendered))) {
      const pct = this.pctThrottle.next(pb.adapter.bufferPercent?.() ?? null, Date.now());
      base = tr(st === 'loading' ? 'player.connecting' : 'player.buffering');
      msg = base + (pct == null ? '' : ' ' + pct + '%');
    } else this.pctThrottle.reset();
    this.status.style.display = msg ? 'block' : 'none';
    const statusKey = (base || msg) + ':' + st + ':' + pb.reconnecting;
    if (base && this.statusIndicator && this.last.status === statusKey) {
      // só a porcentagem mudou: troca o texto sem refazer o indicador nem a animação do rótulo
      const label = this.statusIndicator.querySelector('.loading-label');
      if (label && label.textContent !== msg) label.textContent = msg;
    } else if (this.last.status !== statusKey) {
      this.last.status = statusKey;
      if (msg && (st !== 'error' || pb.reconnecting > 0)) {
        if (!this.statusIndicator) {
          this.status.textContent = '';
          this.statusIndicator = loadingIndicator(msg, true);
          this.status.appendChild(this.statusIndicator);
        } else setLoadingLabel(this.statusIndicator, msg);
      } else {
        this.statusIndicator = null;
        this.status.textContent = msg;
      }
    }
    this.status.classList.toggle('err', st === 'error' && pb.reconnecting === 0);
    const activeRec = this.ctx.recorder?.activeState() ?? null;
    if (activeRec) {
      this.recBadge.style.display = '';
      this.set('recBadge', this.recBadge, `● REC ${fmtRecDuration(activeRec.durationSecs)} · ${fmtBytes(activeRec.sizeBytes)}`);
    } else {
      this.recBadge.style.display = 'none';
    }
    const localTitle = pb.localTitle;
    if (!ch && !localTitle) return;
    const isLocal = !ch && !!localTitle;
    for (const b of this.buttons) b.el.style.display = b.kind === 'both' || (live ? b.kind === 'live' : b.kind === 'vod') ? '' : 'none';
    if (isLocal) {
      this.buttons.find(b => b.el.dataset.nextEpisode === '1')?.el && ((this.buttons.find(b => b.el.dataset.nextEpisode === '1')!).el.style.display = 'none');
      this.btnSkip.style.display = 'none';
      this.btnCast.style.display = 'none';
    }
    this.btnRetry.style.display = st === 'error' ? '' : 'none';
    const recEnabled = !isLocal && !!this.ctx.recorder?.isRecordingEnabled();
    this.btnRecord.style.display = recEnabled ? '' : 'none';
    if (recEnabled) {
      const recordingThis = !!(pb.currentId && this.ctx.recorder?.isRecordingChannel(pb.currentId));
      const recLabel = tr(recordingThis ? 'rec.stop' : 'rec.button');
      if (this.last.recLabel !== recLabel) {
        this.last.recLabel = recLabel;
        const lbl = this.btnRecord.querySelector('.pbtn-label');
        if (lbl) lbl.textContent = recLabel;
        this.btnRecord.setAttribute('aria-label', recLabel);
      }
      this.btnRecord.classList.toggle('recording-on', recordingThis);
    }
    // Transmitir: só com a ponte do casco, aparelho na rede e mídia compatível (sem cabeçalhos próprios nem MPEG-TS cru)
    const castOk = !isLocal && !pb.isCatchup?.() && castItemEligible(live, pb.currentUrl, pb.hasCustomHeaders, pb.currentFormat, u => this.ctx.core.raw?.xtream_live_format?.(u, 'hls'));
    const castMode = castButtonMode(this.ctx.cast, pb.currentId, castOk);
    this.btnCast.style.display = castMode === 'hidden' ? 'none' : '';
    this.setCastLabel(castMode === 'stop');
    const seriesId = !isLocal && !live ? this.seriesId() : null;
    const hasMarkedIntro = !!(seriesId && this.ctx.prefs?.().introBySeries?.[seriesId]);
    const canSkipMarked = hasMarkedIntro && this.introTarget() !== null;
    const manualSec = this.manualSkipSeconds();
    const canSkipManual = this.canManualSkip(seriesId, live);
    const canSkip = canSkipMarked || canSkipManual;
    this.btnSkip.style.display = canSkip ? '' : 'none';
    const skipLabel = canSkipMarked ? tr('series.skip_intro') : tr('series.skip_intro_manual', manualSec);
    const skipText = this.btnSkip.querySelector('.pbtn-label');
    if (skipText && skipText.textContent !== skipLabel) skipText.textContent = skipLabel;
    this.btnSkip.setAttribute('aria-label', skipLabel);
    this.skipHint.style.display = canSkipMarked ? 'block' : 'none';
    if (this.miniGuideOpen) {
      if (!live) this.closeMiniGuide();
      else this.renderMiniGuide();
    }
    this.updateConveniences();
    const id = pb.currentId;
    this.btnCatchup.style.display = !isLocal && live && ch && ch.catchup_days > 0 ? '' : 'none';
    if (!isLocal && !live && id && pb.nextEpisodeCached(id)) {
      this.btnNext.style.display = '';
    } else {
      this.btnNext.style.display = 'none';
      if (!isLocal && !live && id && !pb.nextEpisodeCached(id) && !pb.providerBusy() && this.nextButtonLoading !== id) {
        this.nextButtonLoading = id;
        void pb.nextEpisodeOf(id).then(next => {
          if (pb.currentId === id && !isPortraitMobileUi()) this.btnNext.style.display = next ? '' : 'none';
        }).catch(() => undefined).then(() => { if (this.nextButtonLoading === id) this.nextButtonLoading = null; });
      }
    }
    // Em retrato a barra tem no máximo 336 px (em 360 px): ações menos usadas vão para Mais
    if (isPortraitMobileUi()) {
      for (const b of [this.btnLast, this.btnCatchup, this.btnMiniGuide, this.btnNext, this.btnSkip, this.btnRecord, this.btnCast]) b.style.display = 'none';
    }
    this.paintFocus();
    this.set('num', this.chNum, !isLocal && ch?.number ? String(ch.number) : '');
    const entry = !isLocal && pb.currentId ? this.ctx.resume.get(pb.currentId) : undefined;
    const tag = entry ? episodeTag(entry) : '';
    const titleName = isLocal ? (localTitle ?? '') : (ch?.name ?? '');
    this.set('name', this.chName, tag ? `${titleName}  ·  ${tag}` : titleName);
    const quality = pb.adapter.videoQuality?.() || null;
    const grade = quality ? this.ctx.core.raw.video_resolution(quality.width, quality.height) || null : null;
    const signature = [grade, quality?.hdr, quality?.codec].join('|');
    if (this.last.quality !== signature) {
      this.last.quality = signature;
      this.quality.textContent = '';
      if (grade) this.quality.appendChild(h('span', { class: 'q-badge ' + (grade === '4K' ? 'q-4k' : ''), text: grade }));
      if (quality?.hdr) this.quality.appendChild(h('span', { class: 'q-badge q-hdr', text: 'HDR' }));
      if (quality?.codec) this.quality.appendChild(h('span', { class: 'q-badge q-codec', text: quality.codec }));
    }
    this.btnRew.style.display = this.btnFwd.style.display = live ? 'none' : '';
    this.btnUp.style.display = this.btnDown.style.display = live ? '' : 'none';
    const playLabel = st === 'paused' ? tr('player.play') : tr('player.pause');
    this.set('play', this.btnPlay.querySelector('.pbtn-label') as HTMLElement, playLabel);
    if (this.last.playState !== st) {
      this.last.playState = st;
      this.btnPlay.setAttribute('aria-label', playLabel);
      (this.btnPlay.querySelector('.pbtn-icon') as HTMLElement).innerHTML = ICONS[st === 'paused' ? 'play' : 'pause'];
    }
    this.btnPlay.style.display = live ? 'none' : '';
    if (live && ch) {
      const nn = this.ctx.core.nowNext([ch.id], this.ctx.nowSec())[ch.id];
      if (nn?.now) {
        this.set('prog', this.progLine, `${fmtClock(nn.now.s)}–${fmtClock(nn.now.e)}  ${nn.now.t}`);
        this.barFill.style.width = `${Math.round((nn.now.p ?? 0) * 100)}%`;
        this.set('next', this.nextLine, nn.next ? `${tr('live.next')}: ${fmtClock(nn.next.s)} ${nn.next.t}` : '');
      } else {
        this.set('prog', this.progLine, '');
        this.barFill.style.width = '0%';
        this.set('next', this.nextLine, tr('live.noepg'));
      }
      this.times.style.display = 'none';
    } else {
      const pos = (this.seekTarget === null ? pb.position() : this.seekTarget) / 1000;
      const dur = (pb.duration?.() ?? pb.adapter.duration()) / 1000;
      this.set('prog', this.progLine, '');
      this.set('next', this.nextLine, '');
      const w = dur > 0 ? Math.min(100, (pos / dur) * 100) : entry ? ratioOf(entry) * 100 : 0;
      this.barFill.style.width = `${w}%`;
      this.times.style.display = '';
      this.set('tpos', this.tPos, fmtDuration(pos));
      this.set('tstate', this.tState, st === 'paused' ? '❚❚' : '');
      this.set('tdur', this.tDur, fmtDuration(dur));
    }
    this.checkPrompt();
  }

  private drawPauseCard(snap: ReturnType<Ctx['snap']>, ch: NonNullable<ReturnType<Ctx['snap']>['session']>['channel'] | undefined): void {
    const pb = this.ctx.playback;
    const sup = pb.suspended;
    if (!sup) {
      if (this.last.pauseShown !== '0') {
        this.last.pauseShown = '0';
        this.last.pauseBg = '';
        this.last.pauseThumb = '';
        this.pauseBg.removeAttribute?.('src');
        this.pauseBg.style.display = 'none';
        this.pauseThumb.removeAttribute?.('src');
        this.pauseThumb.style.display = 'none';
        this.pauseOverlay.style.display = 'none';
        this.osd.style.display = '';
      }
      return;
    }
    this.last.pauseShown = '1';
    this.osd.style.display = 'none';
    this.pauseOverlay.style.display = 'flex';
    const transparentVideoPlane = !sup.frameUrl && pb.adapter.name === 'avplay' && !sup.live && !sup.catchup && !sup.reopenFailed && sup.frameReady;
    this.pauseOverlay.classList.toggle('has-video-plane', transparentVideoPlane);
    const it = this.ctx.core.item?.(sup.id) ?? null;
    const meta = !sup.live ? this.ctx.core.metadataGet?.(sup.id, this.ctx.nowSec()) ?? null : null;
    const light = !!this.ctx.isLight?.();
    const resolveTmdb = (p: string | null | undefined, size: 'w780' | 'w1280') => {
      const s = (p ?? '').trim();
      if (!s) return '';
      if (/^https?:\/\//i.test(s)) return s;
      return s.startsWith('/') ? `https://image.tmdb.org/t/p/${size}${s}` : '';
    };
    const fallbackCover = resolveTmdb(meta?.backdrop, 'w1280') || resolveTmdb(meta?.poster, 'w780') || it?.cover || it?.logo || ch?.logo || '';
    const bgSrc = sup.frameUrl ? sup.frameUrl : (!transparentVideoPlane && !light && fallbackCover ? fallbackCover : '');
    if (bgSrc) {
      if (this.last.pauseBg !== bgSrc) {
        this.last.pauseBg = bgSrc;
        this.pauseBg.setAttribute('src', imageUrl(bgSrc, 1920));
      }
      this.pauseBg.classList.toggle('fallback', !sup.frameUrl);
      this.pauseBg.style.display = '';
    } else {
      this.last.pauseBg = '';
      this.pauseBg.removeAttribute?.('src');
      this.pauseBg.style.display = 'none';
    }
    const logosEnabled = snap.settings?.logos ?? true;
    const thumbSrc = sup.live
      ? (logosEnabled ? (ch?.logo || it?.logo || '') : '')
      : (!light ? (it?.cover || it?.logo || resolveTmdb(meta?.poster, 'w780')) : '');
    if (thumbSrc) {
      if (this.last.pauseThumb !== thumbSrc) {
        this.last.pauseThumb = thumbSrc;
        this.pauseThumb.setAttribute('src', imageUrl(thumbSrc, 160));
      }
      this.pauseThumb.classList.toggle('live-logo', sup.live);
      this.pauseThumb.style.display = '';
    } else {
      this.last.pauseThumb = '';
      this.pauseThumb.removeAttribute?.('src');
      this.pauseThumb.style.display = 'none';
    }
    const entry = this.ctx.resume.get(sup.id);
    const tag = !sup.live && entry ? episodeTag(entry) : '';
    const baseName = ch?.name || it?.name || '';
    const title = sup.live
      ? (ch?.number ? `${ch.number} · ${baseName}` : baseName)
      : (tag ? `${baseName}  ·  ${tag}` : baseName);
    this.set('pauseTitle', this.pauseTitle, title);
    if (sup.live) {
      const nn = ch ? this.ctx.core.nowNext?.([ch.id], this.ctx.nowSec())?.[ch.id] : undefined;
      const metaText = nn?.now ? `${fmtClock(nn.now.s)}–${fmtClock(nn.now.e)}  ${nn.now.t}` : tr('live.noepg');
      this.set('pauseMeta', this.pauseMeta, metaText);
      this.pauseProgress.style.display = 'none';
    } else {
      const posSec = sup.posMs / 1000;
      const durSec = sup.durMs / 1000;
      const metaText = durSec > 0 ? `${fmtDuration(posSec)} / ${fmtDuration(durSec)}` : fmtDuration(posSec);
      this.set('pauseMeta', this.pauseMeta, metaText);
      if (durSec > 0) {
        this.pauseProgress.style.display = '';
        this.pauseProgressFill.style.width = `${Math.min(100, Math.max(0, Math.round((posSec / durSec) * 100)))}%`;
      } else {
        this.pauseProgress.style.display = 'none';
      }
    }
  }

  /** Pergunta "Continuar de 12:34 / Do início" quando o item tem retomada pendente. */
  private checkPrompt(): void {
    const pb = this.ctx.playback;
    if (!pb.pending || this.promptOpen || this.ctx.modal.open) return;
    this.promptOpen = true;
    const pos = pb.pending.entry.pos;
    this.ctx.modal.choose<boolean>(
      tr('resume.title'),
      [
        { label: tr('resume.continue', fmtDuration(pos)), value: false, selected: true },
        { label: tr('resume.start'), value: true },
      ],
      (fromStart) => {
        this.promptOpen = false;
        pb.startPending(fromStart);
      },
      () => {
        // Voltar na pergunta: desiste de abrir e volta à tela anterior
        this.promptOpen = false;
        pb.cancelPending();
        this.ctx.dispatch({ type: 'key', key: 'back' });
      },
    );
  }

  private seriesId(): string | null {
    const id = this.ctx.playback.currentId;
    if (!id || !id.startsWith('ep:')) return null;
    return seriesIdOfEpisode(id, sid => this.ctx.core.item(sid) !== null);
  }

  private manualSkipSeconds(): number {
    const v = this.ctx.prefs?.().manualSkipSeconds;
    return typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 85;
  }

  private canManualSkip(seriesId: string | null, live: boolean): boolean {
    if (live || !seriesId) return false;
    if (this.manualSkipSeconds() <= 0) return false;
    if (this.ctx.prefs?.().introBySeries?.[seriesId]) return false;
    const pos = this.ctx.playback.position();
    return pos >= 0 && pos <= MANUAL_SKIP_WINDOW_MS;
  }

  private introTarget(): number | null {
    const sid = this.seriesId(); if (!sid) return null;
    const mark = this.ctx.prefs().introBySeries?.[sid]; if (!mark) return null;
    const pos = this.ctx.playback.position();
    const raw = this.ctx.core.raw;
    return raw.intro_skip_target(pos, mark.startMs, mark.endMs) ?? null;
  }
  private skipIntro(): void {
    const sid = this.seriesId();
    const hasMark = !!(sid && this.ctx.prefs?.().introBySeries?.[sid]);
    if (hasMark) {
      const target = this.introTarget();
      if (target !== null) { this.subtitleQueue.clear(); this.ctx.playback.seekTo(target); }
      return;
    }
    const sec = this.manualSkipSeconds();
    if (this.canManualSkip(sid, this.ctx.playback.live)) {
      this.subtitleQueue.clear();
      this.ctx.playback.seekBy(sec * 1000);
      this.noteCorner(tr('series.skipped_manual', sec));
    }
  }
  private introMenu(): void {
    const sid = this.seriesId(); if (!sid) return;
    const current = this.ctx.prefs().introBySeries ?? {};
    const skipSec = this.manualSkipSeconds();
    this.ctx.modal.choose(tr('series.intro_menu'), [
      { label: tr('series.mark_intro'), value: 'mark' },
      { label: tr('series.clear_intro'), value: 'clear' },
      { label: `${tr('set.skip_intro_seconds')}: ${skipSec > 0 ? `${skipSec} s` : tr('set.skip_intro_off')}`, value: 'manual' },
    ], choice => {
      if (choice === 'manual') {
        this.ctx.modal.choose(
          tr('set.skip_intro_seconds'),
          SKIP_INTRO_STEPS.map(v => ({ label: v > 0 ? `${v} s` : tr('set.skip_intro_off'), value: v, selected: v === skipSec })),
          v => { this.ctx.savePrefs({ manualSkipSeconds: v }); this.draw(); },
        );
        return;
      }
      const updated = { ...current };
      if (choice === 'clear') delete updated[sid];
      else { const endMs = Math.floor(this.ctx.playback.position()); if (endMs <= 0) return; updated[sid] = { startMs: 0, endMs }; }
      this.ctx.savePrefs({ introBySeries: updated }); this.draw();
    });
  }
  private markCredits(): void {
    const sid = this.seriesId(); if (!sid) return;
    const value = Math.floor(this.ctx.playback.position()); if (value <= 0) return;
    this.ctx.savePrefs({ creditsBySeries: { ...this.ctx.prefs().creditsBySeries, [sid]: value } });
    this.ctx.toast(tr('series.credits_saved'));
  }

  private updateConveniences(): void {
    const pb = this.ctx.playback; const id = pb.currentId; const now = Date.now();
    const rules = this.ctx.core.raw;
    const sleepDue = rules.sleep_due(this.sleepDeadline, now, this.sleepAtEnd, pb.state === 'ended');
    // parar o vídeo encerraria a gravação feita por ele: o temporizador espera ela acabar
    const recording = sleepDue && pb.state !== 'ended' && !!id && !!this.ctx.recorder?.isRecordingChannel(id);
    if (recording && !this.sleepWaiting) {
      this.sleepWaiting = true; this.ctx.toast(tr('sleep.after_recording'));
      if (this.sleepWarningOpen) { this.sleepWarningOpen = false; this.ctx.modal.closeTop(); }
    }
    if (sleepDue && !recording) {
      this.sleepDeadline = 0; this.sleepAtEnd = false; this.nextId = null; this.nextCard.style.display = 'none';
      if (this.sleepWarningOpen) { this.sleepWarningOpen = false; this.ctx.modal.closeTop(); }
      if (this.active) { pb.saveProgress(true); this.ctx.dispatch({ type: 'key', key: 'back' }); }
      else { if (['playing', 'paused', 'loading', 'buffering'].includes(pb.state)) pb.stopAll(); this.ctx.toast(tr('sleep.stopped')); if (this.tick) clearInterval(this.tick); this.tick = undefined; }
      return;
    }
    const duration = pb.adapter.duration(), position = pb.adapter.position();
    if (!recording && rules.sleep_warning(this.sleepDeadline, now, this.sleepAtEnd, duration, position, this.sleepWarned)) {
      this.sleepWarned = true; this.sleepWarningOpen = true;
      this.ctx.modal.choose(tr('sleep.warning'), [
        { label: tr('sleep.extend'), value: true }, { label: tr('sleep.keep'), value: false },
      ], extend => { this.sleepWarningOpen = false; if (extend) { this.sleepDeadline = rules.sleep_extend(this.sleepDeadline, Date.now(), this.sleepAtEnd); this.sleepAtEnd = false; this.sleepWarned = false; } }, () => { this.sleepWarningOpen = false; });
    }
    if (!this.active) return;
    if (id !== this.nextFor) { this.nextFor = id; this.nextId = null; this.nextDeadline = 0; this.nextDismissed = null; this.nextCard.style.display = 'none'; }
    if (!id || pb.live || this.sleepAtEnd || this.nextDismissed === id) return;
    const pos = pb.adapter.position(), dur = pb.adapter.duration();
    const sid = this.seriesId();
    const credits = (sid ? this.ctx.prefs().creditsBySeries?.[sid] : undefined) ?? this.ctx.prefs().creditsByTitle?.[id];
    const automatic = this.ctx.prefs().autoNextEpisode !== false;
    const due = pb.state === 'ended' || rules.next_episode_due(pos, dur, credits);
    if (!this.nextId && rules.next_offer(automatic, pb.state === 'playing', pb.state === 'ended', due)) {
      const cached = pb.nextEpisodeCached(id);
      if (cached) { this.nextId = cached.id; this.nextDeadline = rules.next_deadline(now, automatic); this.nextFocus = 0; this.nextCard.style.display = 'block'; }
      else if (this.nextLoading !== id && !pb.providerBusy()) {
        this.nextLoading = id;
        void pb.nextEpisodeOf(id).then(next => {
          if (next && this.active && pb.currentId === id && this.nextDismissed !== id) { this.nextId = next.id; this.nextDeadline = rules.next_deadline(Date.now(), automatic); this.nextFocus = 0; this.nextCard.style.display = 'block'; }
        }).catch(() => undefined).then(() => { if (this.nextLoading === id) this.nextLoading = null; });
      }
    }
    if (this.nextId) {
      const seconds = rules.next_seconds(this.nextDeadline, now);
      this.nextText.textContent = this.nextDeadline ? tr('series.next_countdown', seconds) : tr('player.next_ep');
      this.nextNow.classList.toggle('focus', this.nextFocus === 0); this.nextCancel.classList.toggle('focus', this.nextFocus === 1);
      if (this.nextDeadline && !seconds) this.playNext();
    }
  }
  private playNext(): void { const id = this.nextId; this.nextId = null; this.nextCard.style.display = 'none'; if (id) this.ctx.playItem(id, 'start'); }
  private cancelNext(): void { this.nextDismissed = this.nextFor; this.nextId = null; this.nextCard.style.display = 'none'; }
  private sleepMenu(): void {
    const options = [15, 30, 45, 60, 90].map(n => ({ label: tr('sleep.minutes', n), value: n }));
    if (!this.ctx.playback.live) options.push({ label: tr('sleep.end'), value: -1 });
    options.push({ label: tr('sleep.off'), value: 0 });
    this.ctx.modal.choose(tr('sleep.menu'), options, n => {
      this.sleepAtEnd = n === -1; this.sleepDeadline = this.ctx.core.raw.sleep_deadline(Date.now(), n); this.sleepWarned = false; this.sleepWaiting = false;
      if (this.sleepAtEnd) this.cancelNext();
    });
  }

  onKey(k: LogicalKey): boolean {
    const pb = this.ctx.playback;
    const snap = this.ctx.snap();
    const live = pb.live;
    if (pb.suspended) {
      if (k === 'ok' || k === 'play' || k === 'play_pause') { pb.resumeSuspended(); this.showOsd(); return true; }
      if (k === 'back' || k === 'stop') { pb.saveProgress(true); pb.stopAll(); this.ctx.dispatch({ type: 'key', key: 'back' }); return true; }
      return true;
    }
    if (this.nextId) {
      if (k === 'left' || k === 'right') { this.nextFocus = k === 'left' ? 0 : 1; this.updateConveniences(); return true; }
      if (k === 'ok') { if (this.nextFocus === 0) this.playNext(); else this.cancelNext(); return true; }
      if (k === 'back') { this.cancelNext(); return true; }
    }
    if (this.miniGuideOpen) {
      return this.onMiniGuideKey(k);
    }
    if (this.osdVisible) this.showOsd();
    if (this.seekMenu) {
      if (k === 'up' || k === 'down') { this.seekMenuIndex = Math.max(0, Math.min(SEEK_STEPS.length - 1, this.seekMenuIndex + (k === 'up' ? -1 : 1))); this.paintSeekMenu(); }
      else if (k === 'ok') { this.seekSeconds = SEEK_STEPS[this.seekMenuIndex]; this.ctx.savePrefs({ seekStepSeconds: this.seekSeconds }); this.updateSeekLabels(); this.closeSeekMenu(); }
      else if (k === 'back') this.closeSeekMenu();
      this.showOsd(); return true;
    }
    if (isDigit(k)) {
      this.ctx.dispatch({ type: 'key', key: k });
      return true;
    }
    switch (k) {
      case 'back':
        if (this.seekTarget !== null) { this.finishSeek(false); return true; }
        if (pb.localTitle) {
          pb.stopAll(true);
          this.ctx.dispatch({ type: 'key', key: 'back' });
          return true;
        }
        if (pb.currentId && this.ctx.recorder?.isRecordingChannel(pb.currentId)) {
          this.ctx.modal.confirm(tr('rec.exit_confirm'), () => {
            void this.ctx.recorder?.stopRecording('stopped').then(() => {
              pb.saveProgress(true);
              this.ctx.dispatch({ type: 'key', key: 'back' });
            });
          });
          return true;
        }
        pb.saveProgress(true);
        this.ctx.dispatch({ type: 'key', key: 'back' });
        return true;
      case 'stop':
        if (pb.localTitle) {
          pb.stopAll(true);
          this.ctx.dispatch({ type: 'key', key: 'back' });
          return true;
        }
        if (pb.currentId && this.ctx.recorder?.isRecordingChannel(pb.currentId)) {
          this.ctx.modal.confirm(tr('rec.exit_confirm'), () => {
            void this.ctx.recorder?.stopRecording('stopped').then(() => {
              pb.saveProgress(true);
              this.ctx.dispatch({ type: 'key', key: 'back' });
            });
          });
          return true;
        }
        pb.saveProgress(true); this.ctx.dispatch({ type: 'key', key: 'back' }); return true;
      case 'ok':
        if (this.seekTarget !== null) this.finishSeek(true);
        else if (!this.osdVisible) this.showOsd();
        else if (this.timeline) pb.togglePause();
        else this.visibleButtons().find(b => b.el === this.focusedButton)?.run();
        this.showOsd(); return true;
      case 'info': this.showOsd(); return true;
      case 'play_pause': if (!live) pb.togglePause(); this.showOsd(); return true;
      case 'play': pb.resumePlayback(); return true;
      case 'pause': pb.pausePlayback(); return true;
      case 'ch_up': case 'ch_down':
        if (live) this.channelStep(k);
        else if (this.seriesId()) this.stepEpisode(k);
        this.showOsd(); return true;
      case 'up': case 'down':
        if (k === 'down' && this.osdVisible && !live && !this.timeline && (this.focusedButton === this.btnRew || this.focusedButton === this.btnFwd)) { this.openSeekMenu(); return true; }
        if (this.osdVisible && !this.timeline) {
          const buttons = this.visibleButtons().map(b => b.el);
          const next = verticalElement(buttons, this.focusedButton ? buttons.indexOf(this.focusedButton) : -1, k);
          if (next >= 0) { this.focusedButton = buttons[next]; this.paintFocus(); this.showOsd(); return true; }
        }
        if (!this.osdVisible && live) this.channelStep(k === 'up' ? 'ch_up' : 'ch_down');
        else if (this.osdVisible && !live) { this.timeline = k === 'up'; this.paintFocus(); }
        this.showOsd(); return true;
      case 'left': case 'right':
        if (!live && (!this.osdVisible || this.timeline)) this.previewSeek(k === 'left' ? -1 : 1);
        else if (this.osdVisible) {
          const bs = this.visibleButtons();
          const index = bs.findIndex(b => b.el === this.focusedButton);
          this.focusedButton = bs[Math.max(0, Math.min(bs.length - 1, index + (k === 'left' ? -1 : 1)))]?.el ?? null;
          this.paintFocus();
        }
        this.showOsd(); return true;
      case 'rw': case 'ff':
        if (!live) this.previewSeek(k === 'rw' ? -1 : 1);
        this.showOsd(); return true;
      case 'red': {
        const id = snap.session?.channel.id;
        if (id) {
          const on = this.ctx.core.raw.toggle_favorite(id);
          this.ctx.persistUser();
          this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        }
        return true;
      }
      case 'yellow':
        this.ctx.dispatch({ type: 'key', key: 'last' });
        return true;
      case 'green':
        if (!live) {
          const sid = this.seriesId();
          if (this.introTarget() !== null || this.canManualSkip(sid, live)) {
            this.skipIntro();
            return true;
          }
          return false;
        }
        this.catchupMenu();
        return true;
      case 'guide':
        if (live) { this.openMiniGuide(); return true; }
        return false;
      case 'blue':
      case 'menu':
        this.trackMenu('audio');
        return true;
      default:
        return false;
    }
  }

  private setCastLabel(casting: boolean): void {
    const label = tr(casting ? 'cast.stop' : 'cast.button');
    if (this.last.castLabel === label) return;
    this.last.castLabel = label;
    const text = this.btnCast.querySelector('.pbtn-label');
    if (text) text.textContent = label;
    this.btnCast.setAttribute('aria-label', label);
  }

  /**
   * Transmitir/Parar transmissão. O núcleo autoriza no casco nativo, que também para o vídeo local antes de entregar o
   * stream ao Chromecast; quando ele aceita, o player fecha pelo mesmo caminho do Voltar (grava a posição e libera a sessão).
   */
  private castNow(): void {
    const pb = this.ctx.playback;
    const id = pb.currentId;
    const cast = this.ctx.cast;
    if (!id || !cast) return;
    if (cast.isCasting(id)) { cast.stop(); return; }
    const startMs = pb.live ? 0 : Math.max(0, Math.floor(pb.position()));
    this.ctx.castItem?.(id, startMs, () => {
      pb.saveProgress(true);
      // para tudo já (inclusive limpa currentId/state) para não virar prévia ao fechar para o Ao vivo
      pb.stopAll();
      this.ctx.dispatch({ type: 'key', key: 'back' });
    });
  }

  private noteCorner(text: string): void {
    this.cornerNote.textContent = text;
    this.cornerNote.style.display = 'block';
    if (this.cornerTimer) clearTimeout(this.cornerTimer);
    this.cornerTimer = setTimeout(() => { this.cornerNote.style.display = 'none'; }, 2500);
  }

  /**
   * CH+/CH− no player de série: episódio seguinte/anterior (atravessa temporadas) com a lista já carregada, respeitando
   * "inverter teclas de canal". Toques rápidos viram um só episódio, aberto após 500 ms (contas com 1 conexão).
   */
  private stepEpisode(key: 'ch_up' | 'ch_down'): void {
    const pb = this.ctx.playback;
    const from = this.stepTarget ?? pb.currentId;
    if (!from) return;
    const reversed = !!this.ctx.prefs?.().invertChannelKeys;
    const dir: 1 | -1 = (key === 'ch_up') !== reversed ? 1 : -1;
    const r = pb.stepEpisodeCached(from, dir);
    if (r.item) {
      this.stepTarget = r.item.id;
      if (this.stepTimer) clearTimeout(this.stepTimer);
      this.stepTimer = setTimeout(() => {
        const id = this.stepTarget; this.stepTarget = null; this.stepTimer = undefined;
        if (id && id !== pb.currentId) this.ctx.playItem(id);
      }, STEP_DEBOUNCE_MS);
      return;
    }
    if (r.edge === 'last') this.noteCorner(tr('player.last_episode'));
    else if (r.edge === 'first') this.noteCorner(tr('player.first_episode'));
    else this.noteCorner(tr('player.episodes_unavailable'));
  }

  private channelStep(key: 'ch_up' | 'ch_down'): void {
    const reversed = this.ctx.prefs?.().invertChannelKeys;
    this.ctx.dispatch({ type: 'key', key: reversed ? (key === 'ch_up' ? 'ch_down' : 'ch_up') : key });
  }

  private stepLabel(seconds: number): string { return seconds < 60 ? `${seconds} s` : `${seconds / 60} min`; }

  private updateSeekLabels(): void {
    for (const [button, prefix] of [[this.btnRew, '−'], [this.btnFwd, '+']] as [HTMLElement, string][]) {
      const label = prefix + this.stepLabel(this.seekSeconds);
      const text = button.querySelector('.pbtn-label'); if (text) text.textContent = label;
      button.setAttribute('aria-label', label);
      button.setAttribute('title', tr('player.seek_options'));
    }
  }

  private openSeekMenu(): void {
    this.seekMenuIndex = SEEK_STEPS.indexOf(this.seekSeconds);
    this.seekMenu = h('div', { class: 'seek-options' });
    (this.focusedButton || this.btnRew).appendChild(this.seekMenu);
    this.paintSeekMenu(); this.showOsd();
  }
  private paintSeekMenu(): void {
    if (!this.seekMenu) return;
    this.seekMenu.textContent = '';
    SEEK_STEPS.forEach((n, i) => this.seekMenu?.appendChild(h('div', { class: i === this.seekMenuIndex ? 'selected' : '', text: this.stepLabel(n) })));
  }
  private closeSeekMenu(): void { this.seekMenu?.remove(); this.seekMenu = null; }

  private visibleButtons() { return this.buttons.filter(b => b.el.style.display !== 'none'); }

  private paintFocus(): void {
    const bs = this.visibleButtons();
    if (!bs.some(b => b.el === this.focusedButton)) {
      const previous = this.buttons.findIndex(b => b.el === this.focusedButton);
      this.focusedButton = (bs.find(b => this.buttons.indexOf(b) > previous) ?? bs[bs.length - 1])?.el ?? null;
    }
    this.buttons.forEach(b => b.el.classList.toggle('focus', !this.timeline && b.el === this.focusedButton));
    this.bar.classList.toggle('focus', this.timeline);
  }

  private previewSeek(direction: number): void {
    const pb = this.ctx.playback;
    const dur = pb.duration?.() ?? pb.adapter.duration();
    if (dur <= 0) return;
    if (this.seekDirection !== direction || this.seekTarget === null) this.seekCount = 0;
    this.seekDirection = direction;
    this.seekTarget = Math.max(0, Math.min(dur - 1000, (this.seekTarget === null ? pb.position() : this.seekTarget) + direction * this.ctx.core.raw.seek_step_ms(this.seekCount++)));
    this.timeline = true;
    if (this.seekTimer) clearTimeout(this.seekTimer);
    this.seekTimer = setTimeout(() => this.finishSeek(true), 700);
    this.draw();
  }

  private finishSeek(commit: boolean): void {
    if (this.seekTimer) clearTimeout(this.seekTimer);
    if (commit && this.seekTarget !== null) { this.subtitleQueue.clear(); this.ctx.playback.seekTo(this.seekTarget); }
    this.seekTarget = null; this.seekCount = 0; this.seekDirection = 0; this.draw();
  }

  private drawSubtitle(): void {
    const pb = this.ctx.playback;
    const id = pb.currentId;
    const pos = pb.adapter.position();
    if (id !== this.subtitleLastId || pos + 1500 < this.subtitleLastPos) { this.subtitleQueue.clear(); this.subtitleLastId = id; }
    this.subtitleLastPos = pos;
    const prefs = this.ctx.prefs();
    const style = { ...DEFAULT_SUBTITLE_STYLE, ...prefs.subtitleStyle };
    const styleKey = [style.size, style.color, style.background, style.high].join(':');
    if (styleKey !== this.subtitleStyleKey) { Object.assign(this.subtitle.style, subtitleCss(style)); this.subtitle.classList.toggle('subtitle-shadow', style.background === 'shadow'); this.subtitleStyleKey = styleKey; }
    const delay = (id ? prefs.subtitleDelayByTitle?.[id] : undefined) ?? prefs.subtitleDelayMs ?? 0;
    const effective = effectiveSubtitleDelay(this.ctx.core.raw, delay, pb.adapter.name);
    if (this.subtitleEnabled) for (const cue of pb.adapter.subtitleCues?.(pos) ?? []) this.subtitleQueue.add(cue);
    const queued = this.subtitleQueue.textAt(pos, effective);
    const liveText = this.subtitleEnabled ? (pb.adapter.liveSubtitleAt?.(pos - effective) ?? '') : '';
    const text = queued && liveText && queued !== liveText ? `${queued}\n${liveText}` : (queued || liveText);
    if (this.last.subtitle !== text) { this.last.subtitle = text; this.subtitle.innerHTML = safeSubtitleMarkup(text); }
  }

  private trackMenu(kind: 'audio' | 'subtitle'): void {
    const pb = this.ctx.playback;
    const tracks = pb.tracks().filter(t => t.kind === kind);
    if (!tracks.length && kind === 'audio') { this.ctx.toast(tr('player.tracks_none')); return; }
    const opts = tracks.map((t, n) => ({ label: trackName(t, n, tr(kind === 'audio' ? 'player.audio' : 'player.subtitles')), selected: t.selected, value: () => { this.subtitleQueue.clear(); if (kind === 'subtitle') this.subtitleEnabled = true; pb.adapter.selectTrack(t); } }));
    if (kind === 'subtitle') {
      opts.unshift({ label: tr('player.subtitles_off'), selected: !tracks.some(t => t.selected), value: () => { this.subtitleEnabled = false; this.subtitleQueue.clear(); this.last.subtitle = ''; this.subtitle.textContent = ''; pb.adapter.selectTrack({ index: -1, kind: 'subtitle', lang: '', label: '' }); } });
      opts.push({ label: tr('subtitle.style'), selected: false, value: () => this.subtitleStyleMenu() });
      opts.push({ label: tr('subtitle.delay'), selected: false, value: () => this.subtitleDelayMenu(false) });
      opts.push({ label: tr('subtitle.default_delay'), selected: false, value: () => this.subtitleDelayMenu(true) });
    }
    this.ctx.modal.choose(tr(kind === 'audio' ? 'player.audio' : 'player.subtitles'), opts, fn => { fn(); this.showOsd(); }, () => this.showOsd());
  }

  private subtitleStyleMenu(): void {
    const style = { ...DEFAULT_SUBTITLE_STYLE, ...this.ctx.prefs().subtitleStyle };
    const set = (patch: Partial<SubtitleStyle>) => { this.ctx.savePrefs({ subtitleStyle: { ...style, ...patch } }); this.drawSubtitle(); };
    this.ctx.modal.choose(tr('subtitle.style'), [
      { label: tr('subtitle.size'), value: () => this.ctx.modal.choose(tr('subtitle.size'), (['s', 'm', 'l', 'xl'] as const).map(v => ({ label: tr('subtitle.size_' + v), value: v, selected: style.size === v })), v => set({ size: v })) },
      { label: tr('subtitle.color'), value: () => this.ctx.modal.choose(tr('subtitle.color'), (['white', 'yellow', 'cyan'] as const).map(v => ({ label: tr('subtitle.' + v), value: v, selected: style.color === v })), v => set({ color: v })) },
      { label: tr('subtitle.background'), value: () => this.ctx.modal.choose(tr('subtitle.background'), (['none', 'shadow', 'box'] as const).map(v => ({ label: tr('subtitle.' + v), value: v, selected: style.background === v })), v => set({ background: v })) },
      { label: tr('subtitle.position'), value: () => this.ctx.modal.choose(tr('subtitle.position'), [false, true].map(v => ({ label: tr(v ? 'subtitle.high' : 'subtitle.normal'), value: v, selected: style.high === v })), v => set({ high: v })) },
    ], fn => fn());
  }

  private subtitleDelayMenu(global: boolean): void {
    const id = this.ctx.playback.currentId; const prefs = this.ctx.prefs();
    const current = global ? prefs.subtitleDelayMs ?? 0 : (id && prefs.subtitleDelayByTitle?.[id]) ?? prefs.subtitleDelayMs ?? 0;
    const options = Array.from({ length: 101 }, (_, i) => (i - 50) * 100).map(v => ({ label: `${v > 0 ? '+' : ''}${(v / 1000).toFixed(1)} s`, value: v, selected: v === current }));
    const limited = this.ctx.playback.adapter.name === 'avplay' || this.ctx.playback.adapter.name === 'android';
    this.ctx.modal.choose(tr(global ? 'subtitle.default_delay' : 'subtitle.delay') + (limited ? ' — ' + tr('subtitle.tv_limit') : ''), options, value => {
      if (global) this.ctx.savePrefs({ subtitleDelayMs: value });
      else if (id) this.ctx.savePrefs({ subtitleDelayByTitle: { ...prefs.subtitleDelayByTitle, [id]: value } });
    });
  }

  private formatMenu(): void {
    const pb = this.ctx.playback;
    const id = pb.currentId;
    if (!id || !pb.currentFormat) return;
    this.ctx.modal.choose(tr('player.format'), (['ts', 'hls'] as const).map(format => ({ label: format.toUpperCase(), value: format, selected: pb.currentFormat === format })), format => {
      const prefs = this.ctx.prefs();
      const source = sourceIdOfItem(this.ctx.snap().sources.filter(s => s.kind === 'xtream'), id);
      if (!source) return;
      const updated = rememberChannelFormat(this.ctx.core.raw, prefs.xtreamChannelFormats, id, format, prefs.xtreamFormats?.[source.id] ?? 'ts');
      if (updated) this.ctx.savePrefs({ xtreamChannelFormats: updated });
      pb.reopenFormat(); this.showOsd();
    }, () => this.showOsd());
  }

  /** Controles pouco usados, num painel que só abre ao clicar; Voltar fecha sem sair do vídeo. */
  private moreMenu(): void {
    const pb = this.ctx.playback;
    const snap = this.ctx.snap();
    const ch = snap.session?.channel;
    const live = ch ? (pb.live && ch.live) : pb.live;
    const isLocal = !ch && !!pb.localTitle;
    const options: { label: string; value: () => void }[] = [];
    const add = (label: string, run: () => void) => options.push({ label, value: run });
    if (isPortraitMobileUi()) {
      if (!isLocal && live) {
        add(tr('player.mini_guide'), () => this.openMiniGuide());
        add(tr('player.last'), () => this.onKey('yellow'));
        if (ch && ch.catchup_days > 0) add(tr('player.catchup'), () => this.catchupMenu());
      } else if (!isLocal && !live) {
        const id = pb.currentId;
        if (id && pb.nextEpisodeCached(id)) {
          add(tr('player.next_button'), () => { void pb.nextEpisodeOf(id).then(next => { if (next && pb.currentId === id) this.ctx.playItem(next.id, 'start'); }).catch(() => this.ctx.toast('Não foi possível carregar os episódios')); });
        }
        const sid = this.seriesId();
        const hasMark = !!(sid && this.ctx.prefs?.().introBySeries?.[sid]);
        const canSkip = (hasMark && this.introTarget() !== null) || this.canManualSkip(sid, live);
        if (canSkip) add(hasMark ? tr('series.skip_intro') : tr('series.skip_intro_manual', this.manualSkipSeconds()), () => this.skipIntro());
      }
      if (!isLocal && this.ctx.recorder?.isRecordingEnabled()) {
        const recThis = !!(pb.currentId && this.ctx.recorder.isRecordingChannel(pb.currentId));
        add(tr(recThis ? 'rec.stop' : 'rec.button'), () => this.toggleRecord());
      }
      const castOk = !isLocal && !pb.isCatchup?.() && castItemEligible(live, pb.currentUrl, pb.hasCustomHeaders, pb.currentFormat, u => this.ctx.core.raw?.xtream_live_format?.(u, 'hls'));
      const castMode = castButtonMode(this.ctx.cast, pb.currentId, castOk);
      if (castMode !== 'hidden') add(tr(castMode === 'stop' ? 'cast.stop' : 'cast.button'), () => this.castNow());
    }
    if (pb.videoFilters().length > 1) add(`${tr('filter.title')}: ${tr('filter.' + pb.videoFilter)}`, () => this.filterMenu());
    add(tr('player.aspect'), () => this.aspectMenu());
    add(tr('sleep.menu'), () => this.sleepMenu());
    if (!pb.localTitle && pb.live && pb.currentFormat) add(tr('player.format'), () => this.formatMenu());
    if (!pb.localTitle && !pb.live && this.seriesId()) {
      add(tr('series.intro_menu'), () => this.introMenu());
      add(tr('series.mark_credits'), () => this.markCredits());
    }
    add(tr('player.stats'), () => this.statsMenu());
    this.ctx.modal.choose(tr('player.more'), options, run => { this.showOsd(); run(); }, () => this.showOsd());
  }

  private filterMenu(): void {
    const pb = this.ctx.playback;
    this.ctx.modal.choose(tr('filter.title'), pb.videoFilters().map(value => ({ label: tr('filter.' + value), value, selected: pb.videoFilter === value })), value => {
      if (!pb.setVideoFilter(value)) this.ctx.toast(tr('filter.recording'));
      this.showOsd();
    }, () => this.showOsd());
  }

  private statsMenu(): void {
    const pb = this.ctx.playback;
    const quality = pb.adapter.videoQuality?.();
    const buf = pb.adapter.bufferInfo?.();
    const bufferText = buf
      ? (buf.aheadSec !== undefined && buf.targetSec
        ? `${buf.aheadSec.toFixed(1)} s / ${buf.targetSec.toFixed(0)} s`
        : buf.aheadSec !== undefined
          ? `${buf.aheadSec.toFixed(1)} s`
          : buf.targetSec
            ? (buf.percent !== null && buf.percent !== undefined ? `${buf.targetSec.toFixed(0)} s (${buf.percent}%)` : `${buf.targetSec.toFixed(0)} s`)
            : '—')
      : '—';
    const info = [
      [tr('player.stats_resolution'), quality ? `${quality.width} × ${quality.height}` : '—'],
      [tr('player.stats_codec'), quality?.codec || '—'],
      [tr('player.stats_bitrate'), quality?.bitrate ? `${(quality.bitrate / 1000000).toFixed(1)} Mb/s` : '—'],
      [tr('player.stats_buffer_detail'), bufferText],
      [tr('player.stats_dropped'), typeof quality?.droppedFrames === 'number' ? String(quality.droppedFrames) : '—'],
      [tr('player.stats_format'), pb.currentFormat?.toUpperCase() ?? (pb.currentUrl ? streamType(pb.currentUrl).toUpperCase() : '—')],
      [tr('player.stats_buffer'), tr('player.state_' + pb.state)],
      [tr('player.stats_open'), pb.openingMs === null ? '—' : `${pb.openingMs} ms`],
      [tr('player.stats_reconnects'), String(pb.reconnectTotal)],
    ];
    this.ctx.modal.choose(tr('player.stats'), info.map(([label, value]) => ({ label: `${label}: ${value}`, value: false })), () => this.showOsd(), () => this.showOsd());
  }

  private miniGuideStart(): number {
    if (this.miniGuideTotal <= MINI_GUIDE_ROWS) return 0;
    const half = Math.floor(MINI_GUIDE_ROWS / 2);
    return Math.max(0, Math.min(this.miniGuideTotal - MINI_GUIDE_ROWS, this.miniGuideIndex - half));
  }

  private loadMiniGuideWindow(force = false): void {
    const start = this.miniGuideStart();
    if (!force && start === this.miniGuideWindowOffset) return;
    const page = this.ctx.core.page?.('live', this.miniGuideCat, start, MINI_GUIDE_ROWS);
    if (!page || page.locked) {
      this.miniGuideTotal = 0;
      this.miniGuideItems = [];
      this.miniGuideWindowOffset = -1;
      return;
    }
    this.miniGuideTotal = page.total;
    this.miniGuideItems = page.items;
    this.miniGuideWindowOffset = start;
    if (this.miniGuideTotal > 0 && this.miniGuideIndex >= this.miniGuideTotal) {
      this.miniGuideIndex = this.miniGuideTotal - 1;
      const clampedStart = this.miniGuideStart();
      if (clampedStart !== start) this.loadMiniGuideWindow(true);
    }
  }

  private resolveMiniGuideCatLabel(): void {
    this.miniGuideCatLabel = this.miniGuideCat
      ? (this.ctx.core.categories?.('live').find(c => c.id === this.miniGuideCat)?.name ?? tr('common.all'))
      : tr('common.all');
  }

  private openMiniGuide(): void {
    if (!this.ctx.playback.live) return;
    const saved = this.ctx.resume?.lastLiveCategory?.() ?? '';
    this.miniGuideSavedCat = saved && saved !== '__fav' ? saved : '';
    this.miniGuideCat = this.miniGuideSavedCat;
    this.resolveMiniGuideCatLabel();
    this.miniGuideEpgCache = null;
    this.miniGuideIndex = 0;
    this.miniGuideWindowOffset = -1;
    const currentId = this.ctx.snap().session?.channel.id;
    const probe = this.ctx.core.page?.('live', this.miniGuideCat, 0, Math.min(80, MINI_GUIDE_ROWS * 10));
    if (probe && !probe.locked) {
      this.miniGuideTotal = probe.total;
      const hit = currentId ? probe.items.findIndex(it => it.id === currentId) : -1;
      if (hit >= 0) this.miniGuideIndex = hit;
    }
    this.miniGuideOpen = true;
    this.osdVisible = false;
    this.osd.classList.add('hidden');
    this.miniGuide.style.display = 'flex';
    this.loadMiniGuideWindow(true);
    this.renderMiniGuide();
  }

  private closeMiniGuide(): void {
    if (!this.miniGuideOpen) return;
    this.miniGuideOpen = false;
    this.miniGuideEpgCache = null;
    this.miniGuide.style.display = 'none';
  }

  private renderMiniGuide(): void {
    if (!this.miniGuideOpen) return;
    this.loadMiniGuideWindow();
    const title = `${tr('player.mini_guide')} · ${this.miniGuideCatLabel || tr('common.all')}`;
    this.miniGuideHint.textContent = tr('player.mini_guide_hint') + (this.ctx.recorder?.isRecordingEnabled() ? tr('rec.mini_guide_hint') : '');
    if (this.miniGuideTitle.textContent !== title) this.miniGuideTitle.textContent = title;
    const start = this.miniGuideStart();
    const nowSec = this.ctx.nowSec();
    const minute = Math.floor(nowSec / 60);
    if (!this.miniGuideEpgCache
        || this.miniGuideEpgCache.minute !== minute
        || this.miniGuideEpgCache.cat !== this.miniGuideCat
        || this.miniGuideEpgCache.offset !== start) {
      const ids = this.miniGuideItems.map(it => it.id);
      const map = ids.length ? (this.ctx.core.nowNext?.(ids, nowSec) ?? {}) : {};
      this.miniGuideEpgCache = { minute, cat: this.miniGuideCat, offset: start, map };
    }
    const epgMap = this.miniGuideEpgCache.map;
    const currentId = this.ctx.snap().session?.channel.id;
    for (let i = 0; i < MINI_GUIDE_ROWS; i++) {
      const row = this.miniGuideRows[i];
      const item = this.miniGuideItems[i];
      if (!item) {
        row.el.style.display = 'none';
        row.el.classList.remove('focus');
        continue;
      }
      row.el.style.display = '';
      const globalIdx = start + i;
      row.el.classList.toggle('focus', globalIdx === this.miniGuideIndex);
      row.el.classList.toggle('current', item.id === currentId);
      row.num.textContent = item.n ? String(item.n) : '';
      row.name.textContent = (item.fav ? '★ ' : '') + item.name;
      const nn = epgMap[item.id];
      row.epg.textContent = nn?.now ? `${fmtClock(nn.now.s)} ${nn.now.t}` : tr('live.noepg');
      row.bar.style.width = nn?.now?.p !== undefined ? `${Math.round(nn.now.p * 100)}%` : '0%';
    }
    if (this.miniGuideTotal === 0) {
      this.miniGuideRows[0].el.style.display = '';
      this.miniGuideRows[0].el.classList.remove('focus', 'current');
      this.miniGuideRows[0].num.textContent = '';
      this.miniGuideRows[0].name.textContent = tr('player.mini_guide_empty');
      this.miniGuideRows[0].epg.textContent = '';
      this.miniGuideRows[0].bar.style.width = '0%';
    }
  }

  private tuneMiniGuide(): void {
    const start = this.miniGuideStart();
    const item = this.miniGuideItems[this.miniGuideIndex - start];
    this.closeMiniGuide();
    if (item) this.ctx.playItem(item.id);
  }

  private onMiniGuideKey(k: LogicalKey): boolean {
    switch (k) {
      case 'up':
        if (this.miniGuideIndex > 0) this.miniGuideIndex--;
        this.renderMiniGuide();
        return true;
      case 'down':
        if (this.miniGuideIndex + 1 < this.miniGuideTotal) this.miniGuideIndex++;
        this.renderMiniGuide();
        return true;
      case 'ch_up':
        this.miniGuideIndex = Math.max(0, this.miniGuideIndex - MINI_GUIDE_ROWS);
        this.renderMiniGuide();
        return true;
      case 'ch_down':
        this.miniGuideIndex = Math.max(0, Math.min(this.miniGuideTotal - 1, this.miniGuideIndex + MINI_GUIDE_ROWS));
        this.renderMiniGuide();
        return true;
      case 'left':
      case 'right':
        if (this.miniGuideSavedCat) {
          this.miniGuideCat = this.miniGuideCat ? '' : this.miniGuideSavedCat;
          this.resolveMiniGuideCatLabel();
          this.miniGuideEpgCache = null;
          this.miniGuideIndex = 0;
          this.miniGuideWindowOffset = -1;
          this.loadMiniGuideWindow(true);
          this.renderMiniGuide();
        }
        return true;
      case 'ok':
        this.tuneMiniGuide();
        return true;
      case 'red':
        if (this.ctx.recorder?.isRecordingEnabled()) {
          const start = this.miniGuideStart();
          const item = this.miniGuideItems[this.miniGuideIndex - start];
          if (item) {
            const nn = this.miniGuideEpgCache?.map?.[item.id];
            this.closeMiniGuide();
            this.ctx.startOrToggleRecording?.(item, nn?.now?.t ?? null, nn?.now?.e ?? null);
          }
        }
        return true;
      case 'back':
      case 'guide':
        this.closeMiniGuide();
        return true;
      default:
        return true;
    }
  }

  private toggleRecord(): void {
    const pb = this.ctx.playback;
    const id = pb.currentId;
    if (!id) return;
    if (this.ctx.recorder?.isRecordingChannel(id)) {
      void this.ctx.recorder.stopRecording('stopped');
      return;
    }
    const ch = this.ctx.snap().session?.channel;
    const item: Item = this.ctx.core.item(id) ?? {
      id,
      kind: pb.live ? 'live' : 'vod',
      name: ch?.name ?? '',
      n: ch?.number ?? null,
    };
    const nn = pb.live && ch ? this.ctx.core.nowNext([ch.id], this.ctx.nowSec())?.[ch.id] : undefined;
    this.ctx.startOrToggleRecording?.(item, nn?.now?.t ?? null, nn?.now?.e ?? null);
  }

  private aspectMenu(): void {
    const modes: AspectMode[] = ['auto', '16:9', '4:3', '21:9', ...(this.ctx.playback.adapter.name === 'avplay' ? [] : ['zoom' as AspectMode]), 'fill'];
    this.ctx.modal.choose(tr('player.aspect'), modes.map(a => ({ label: a === 'auto' ? tr('player.aspect_auto') : a === 'zoom' ? tr('player.aspect_zoom') : a === 'fill' ? tr('player.aspect_fill') : a, value: a, selected: this.ctx.playback.aspect === a })), a => { this.ctx.playback.setAspect(a); this.showOsd(); }, () => this.showOsd());
  }

  private catchupMenu(): void {
    const snap = this.ctx.snap();
    const ch = snap.session?.channel;
    if (!ch || ch.catchup_days <= 0) {
      this.ctx.toast(tr('player.catchup_none'));
      return;
    }
    const now = this.ctx.nowSec();
    const list = (this.ctx.core.epgWindow([ch.id], now - ch.catchup_days * 86400, now)[ch.id] ?? []).filter((p) => p.e <= now).reverse().slice(0, 60);
    if (list.length === 0) {
      this.ctx.toast(tr('live.noepg'));
      return;
    }
    this.ctx.modal.choose(
      tr('player.catchup'),
      list.map((p) => ({ label: `${fmtClock(p.s)}  ${p.t}`, value: p })),
      (p) => {
        try {
          this.ctx.playCatchup(ch.id, this.ctx.core.catchupUrl(ch.id, p.s, p.e, now));
        } catch (e) {
          this.ctx.toast(tr('player.catchup_fail', e instanceof Error ? e.message : String(e)));
        }
      },
    );
  }
}
