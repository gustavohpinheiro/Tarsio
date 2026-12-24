// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Controle de reprodução: liga o adaptador de player ao núcleo (progresso, prévia, tela cheia) e
 * cuida da segurança dos dados: posição gravada a cada 5 s (síncrono), em pausa/erro/queda/saída,
 * retomada com escolha ("Continuar de 12:34" / "Do início") e reconexão automática com recuo.
 */

import { DropGuard, type VideoFilter } from '../core/video-filter';
import type { Core } from '../core/engine';
import type { SubtitleCue } from '../core/subtitles';
import type { Net } from '../core/net';
import type { PlayerPort } from '../core/effects';
import { altUrlForItem, type AltConfig } from '../core/altserver';
import { classifyPlayerError, diagnosticKey, errorTextKey, type ErrorKind } from '../core/errors';
import {
  isFinished,
  MIN_RESUME_SEC,
  nextEpisode,
  stepEpisode,
  SAVE_EVERY_SEC,
  seriesIdOfEpisode,
  type ResumeEntry,
  type ResumeMeta,
  type ResumeStore,
} from '../core/resume';
import { FULLSCREEN, type AspectMode, type PlayerAdapter, type PlayerState, type Rect, type TrackInfo } from '../player/adapter';
import type { Item, PlayRequest } from '../types';
import { tr } from './strings';
import { profile } from './perfstate';

export interface PlaybackDeps {
  core: Core;
  ensureSeriesInfo?: (id: string, signal?: AbortSignal) => Promise<void>;
  net: Net;
  adapter: PlayerAdapter;
  initialAspect?: AspectMode;
  /** Preferência de áudio do perfil ativo (aplicada antes de cada abertura). */
  audio?: () => import('../core/audio').AudioPrefs;
  /** Filtro de imagem do perfil ativo. */
  videoFilter?: () => VideoFilter;
  onVideoFilterChanged?: (filter: VideoFilter) => void;
  onVideoFilterFailed?: () => void;
  /** Canal com gravação em andamento (reabrir o fluxo a interromperia). */
  isRecording?: (id: string) => boolean;
  onAspectChanged?: (mode: AspectMode) => void;
  onOpenLive?: (id: string) => void;
  /** Antes de conectar ao provedor (inclusive prévia, troca e retomada): para os downloads de fundo. */
  beforeStream?: () => void | Promise<void>;
  /** Chamado antes de abrir qualquer reprodução fora de prévia (para avisos da conta). */
  onBeforeOpen?: (id: string, live: boolean) => void;
  /** Informação recente de conexões da conta do item (`max_connections` / `active_cons`). */
  connectionInfoFor?: (id: string) => { max: number; active: number; checkedAt: number } | undefined;
  /** Avisa antes de abrir vídeo e depois de pará-lo, inclusive prévias e mini player. */
  onVideoVisibilityChanged?: (visible: boolean) => void;
  formatFor?: (id: string) => 'ts' | 'hls' | null;
  onFormatWorking?: (id: string, format: 'ts' | 'hls') => void;
  /** Converte retângulo da resolução base para a tela (escala do #stage). */
  toScreen: (r: Rect) => Rect;
  nowSec: () => number;
  onProgressSaved: () => void;
  resume: ResumeStore;
  /** Servidores alternativos por fonte (lidos a cada abertura). */
  altServers: () => AltConfig;
  tizen?: boolean;
  /** Relógio em ms (injetável nos testes). */
  nowMs?: () => number;
  /** A revisão de acesso mudou (troca de perfil, trava): quem transmite para o Chromecast reconfere já. */
  onAccessChanged?: () => void;
  /** Há transmissão para o Chromecast em andamento? Então nenhuma prévia abre (o provedor já tem a conexão do Chromecast). */
  castActive?: () => boolean;
  /** Gravação sem assistir em andamento: bloqueia toda tentativa de abrir reprodução (play, canal +/-, número, prévia, retomada). */
  playbackBlocked?: () => boolean;
  onPlaybackBlocked?: () => void;
}

/** Reprodução aguardando a escolha "Continuar / Do início". */
export interface PendingResume {
  id: string;
  entry: ResumeEntry;
}

/** Prazo máximo (ms) para exibir a capa antes de revelar o plano de vídeo AVPlay pausado. */
export const AVPLAY_FRAME_READY_MS = 1200;

/** Estado guardado ao minimizar/ocultar o app durante a reprodução para voltar pausado sem tela preta. */
export interface SuspendedPlayback {
  id: string;
  live: boolean;
  catchup: boolean;
  posMs: number;
  durMs: number;
  frameUrl: string | null;
  reopening: boolean;
  reopenReady: boolean;
  reopenFailed: boolean;
  frameReady: boolean;
}

interface OpenArgs {
  id: string;
  req: PlayRequest;
  rect: Rect;
  live: boolean;
  startMs: number;
  preview?: boolean;
  startPaused?: boolean;
}

export class PlaybackController implements PlayerPort {
  private accessRevision: number | undefined;
  state: PlayerState = 'idle';
  lastError = '';
  lastErrorKind: ErrorKind | null = null;
  currentId: string | null = null;
  currentUrl: string | null = null;
  live = true;
  private lastSaveMs = 0;
  private lastRect: Rect | null = null;
  private listeners: (() => void)[] = [];
  private subtitleListeners: ((cue: SubtitleCue) => void)[] = [];
  private finishedListeners: ((e: ResumeEntry) => void)[] = [];
  aspect: AspectMode = 'auto';
  private readonly dropGuard = new DropGuard();
  /** O aparelho não deu conta: sem filtro até o app fechar ou a pessoa escolher de novo; a escolha do perfil fica. */
  private filterSuppressed = false;
  /** URL de catch-up a usar no próximo `play` (substitui a URL ao vivo). */
  overrideNext: string | null = null;
  /** Escolha prévia do usuário para o próximo item VOD (botão "Continuar"/"Do início"). */
  choice: 'resume' | 'start' | null = null;
  pending: PendingResume | null = null;
  suspended: SuspendedPlayback | null = null;
  /** Reconexão automática em curso (tentativa 1..N). */
  reconnecting = 0;
  reconnectTotal = 0;
  openingMs: number | null = null;
  currentFormat: 'ts' | 'hls' | null = null;
  localTitle: string | null = null;
  /** O stream atual exigiu cabeçalhos próprios (`User-Agent`/`Referer`)? O receptor padrão do Cast não os envia. */
  hasCustomHeaders = false;
  private openStarted = 0;
  private trialFormat: 'ts' | 'hls' | null = null;
  private formatFallbackTried = false;
  private catchup = false;
  private meta: ResumeMeta | null = null;
  private lastPosMs = 0;
  private lastDurMs = 0;
  private hasPlayed = false;
  private attempt = 0;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private offlineTimer: ReturnType<typeof setTimeout> | undefined;
  private offlineHandler: (() => void) | undefined;
  private openGeneration = 0;
  private stallTimer: ReturnType<typeof setTimeout> | undefined;
  private frameReadyTimer: ReturnType<typeof setTimeout> | undefined;
  private adapterState: PlayerState = 'idle';
  private lastOpen: OpenArgs | null = null;
  private finishedFired = false;
  private pendingArgs: (OpenArgs & { entry: ResumeEntry }) | null = null;

  constructor(private readonly d: PlaybackDeps) {
    const a = d.initialAspect;
    if (a && ['auto', '16:9', '4:3', '21:9', 'zoom', 'fill'].includes(a)) this.aspect = a;
    if (d.adapter.name === 'avplay' && this.aspect === 'zoom') this.aspect = 'auto';
    d.adapter.setAspect(this.aspect);
    d.adapter.on('filterOff', broken => this.disableVideoFilter(broken));
    d.adapter.on('state', (s) => this.onState(s));
    d.adapter.on('error', (m) => this.onError(m));
    d.adapter.on('time', (pos, dur) => this.onTime(pos, dur));
    d.adapter.on('tracks', () => this.notify());
    d.adapter.on('subtitle', cue => { for (const cb of this.subtitleListeners) cb(cue); });
    d.adapter.on('frame', url => {
      if (this.suspended && url) {
        this.suspended.frameUrl = url;
        this.notify();
      }
    });
  }

  /** Registra um ouvinte de mudanças; devolve a função que o remove. */
  onChange(cb: () => void): () => void {
    this.listeners.push(cb);
    return () => {
      this.listeners = this.listeners.filter((l) => l !== cb);
    };
  }

  onSubtitle(cb: (cue: SubtitleCue) => void): () => void {
    this.subtitleListeners.push(cb);
    return () => { this.subtitleListeners = this.subtitleListeners.filter(x => x !== cb); };
  }

  /** Avisa quando um VOD passa de 95 % (a UI oferece o próximo episódio). */
  onFinished(cb: (e: ResumeEntry) => void): () => void {
    this.finishedListeners.push(cb);
    return () => {
      this.finishedListeners = this.finishedListeners.filter((l) => l !== cb);
    };
  }

  private notify() {
    for (const l of this.listeners) l();
  }

  get adapter(): PlayerAdapter {
    return this.d.adapter;
  }

  private nowMs(): number {
    return this.d.nowMs ? this.d.nowMs() : Date.now();
  }

  /** A abertura atual é a prévia do menu (não uma reprodução do usuário)? */
  isPreview(): boolean { return !!this.lastOpen?.preview; }

  /** Texto amigável do último erro (pt/en/es), explicando limite de conexões quando aplicável. */
  errorMessage(): string {
    const kind = this.lastErrorKind ?? classifyPlayerError(this.d.core.raw, this.lastError, this.hasPlayed);
    const key = diagnosticKey(this.d.core.raw, this.lastError, { has_played: this.hasPlayed });
    const cause = key ?? (kind === 'timeout' ? 'timeout' : kind === 'dns' ? 'dns' : kind === 'unsupported' ? 'unsupported' : kind === 'network' ? 'network' : 'unknown');
    const conn = this.currentId ? this.d.connectionInfoFor?.(this.currentId) : undefined;
    if (conn && conn.max > 0 && conn.active >= conn.max
        && this.d.core.raw?.connection_limit_explains?.(cause ?? 'unknown', conn.max, conn.active, conn.checkedAt, this.d.nowSec(), this.hasPlayed)) {
      return tr('diagnosis.connections_refused', conn.max);
    }
    return key && key !== 'unknown' ? tr('diagnosis.' + key) : tr(errorTextKey(kind, !!this.d.tizen));
  }

  // ------------------------------------------------------------------ eventos do player

  private onState(s: PlayerState): void {
    const prev = this.state;
    this.adapterState = s;
    if (this.suspended && !this.suspended.reopenReady) {
      this.clearStall();
      this.state = 'paused';
      this.notify();
      return;
    }
    this.state = s;
    this.clearStall();
    if (s === 'playing') {
      this.clearOfflineWait();
      if (this.retryTimer) clearTimeout(this.retryTimer);
      this.retryTimer = undefined;
      this.openingMs = Math.max(0, this.nowMs() - this.openStarted);
      if (this.currentId && this.currentFormat && this.trialFormat && !this.lastOpen?.preview) this.d.onFormatWorking?.(this.currentId, this.currentFormat);
      this.trialFormat = null;
      if (!this.hasPlayed && this.currentId && !this.lastOpen?.preview && this.d.core.raw.cache_record_use?.(this.currentId, this.d.nowSec())) this.d.onProgressSaved();
      this.hasPlayed = true;
      this.attempt = 0;
      this.reconnecting = 0;
    } else if (s === 'paused' && prev !== 'paused') {
      this.saveProgress(true);
    } else if (s === 'ended') {
      this.finishNow();
    } else if (s === 'buffering' || s === 'loading') {
      if (prev === 'playing') this.saveProgress(false); // possível queda de rede: garante a posição
      // travou: sem avanço por 25 s => tratar como queda
      this.stallTimer = setTimeout(() => {
        if (this.lastOpen?.preview) {
          this.state = 'error';
          this.notify();
        } else this.onError('tempo esgotado (travado)');
      }, this.lastOpen?.preview ? 15_000 : 25_000);
    }
    this.notify();
  }

  private clearStall(): void {
    if (this.stallTimer) clearTimeout(this.stallTimer);
    this.stallTimer = undefined;
  }

  private clearFrameReadyTimer(): void {
    if (this.frameReadyTimer) clearTimeout(this.frameReadyTimer);
    this.frameReadyTimer = undefined;
  }

  private onError(message: string): void {
    this.clearStall();
    if (this.suspended && !this.suspended.reopenReady) {
      this.suspended.reopening = false;
      this.suspended.reopenReady = false;
      this.suspended.reopenFailed = true;
      this.d.adapter.stop(true);
      this.d.onVideoVisibilityChanged?.(false);
      this.state = 'paused';
      this.notify();
      return;
    }
    if (this.retryTimer) return;
    this.lastError = message;
    this.lastErrorKind = classifyPlayerError(this.d.core.raw, message, this.hasPlayed);
    if (this.lastOpen?.preview) { this.state = 'error'; this.notify(); return; }
    if (!this.live || this.catchup) this.saveProgress(true);
    if (this.hasPlayed && this.offline()) {
      this.d.adapter.stop?.(true);
      this.lastErrorKind = 'network';
      this.waitForOnline();
      return;
    }
    const cause = diagnosticKey(this.d.core.raw, message, { has_played: this.hasPlayed });
    if ((cause && ['offline', 'auth', 'forbidden', 'removed', 'account_expired', 'account_disabled'].includes(cause))
        || /invalid_operation/i.test(message)) {
      this.reconnecting = 0; this.state = 'error'; this.notify(); return;
    }
    const alternative = this.d.core.raw.alternate_live_format(this.live, this.currentFormat ?? '', this.formatFallbackTried, !!this.lastOpen, this.hasPlayed, this.lastErrorKind ?? '', !(typeof navigator !== 'undefined' && navigator.onLine === false));
    if (alternative) {
      // Sempre fecha a conexão anterior antes de aguardar e reabrir no formato alternativo.
      this.d.adapter.stop?.(true);
      this.formatFallbackTried = true;
      this.trialFormat = alternative as 'ts' | 'hls';
      this.attempt = 1; this.reconnectTotal++;
      this.reconnecting = 1; this.state = 'loading'; this.notify();
      this.retryTimer = setTimeout(() => {
        this.retryTimer = undefined;
        if (this.lastOpen) void this.open({ ...this.lastOpen, startMs: 0 }, true);
      }, this.d.core.raw.playback_retry_delay(0) ?? 0);
      return;
    }
    if (this.tryReconnect()) return;
    this.reconnecting = 0;
    this.state = 'error';
    this.notify();
  }

  /** Reabre o stream na última posição, até 3 vezes, com espera crescente. */
  private tryReconnect(): boolean {
    const o = this.lastOpen;
    if (!this.d.core.raw.can_reconnect(!!o, this.hasPlayed, !!this.currentId, this.lastErrorKind ?? '')) return false;
    if (!o) return false;
    const delay = this.d.core.raw.playback_retry_delay(this.attempt) ?? null;
    if (delay === null) return false;
    // Fecha imediatamente antes da espera progressiva: nunca mantém duas conexões abertas.
    this.d.adapter.stop?.(true);
    this.attempt++;
    this.reconnectTotal++;
    this.reconnecting = this.attempt;
    this.state = 'loading';
    this.notify();
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = setTimeout(() => {
      this.retryTimer = undefined;
      if (this.offline()) { this.attempt--; this.reconnectTotal--; this.waitForOnline(); return; }
      const startMs = !o.live ? Math.max(0, this.lastPosMs - 2000) : 0;
      void this.open({ ...o, startMs }, true);
    }, delay);
    return true;
  }

  private offline(): boolean { return typeof navigator !== 'undefined' && navigator.onLine === false; }

  private clearOfflineWait(): void {
    if (this.offlineTimer) clearTimeout(this.offlineTimer);
    this.offlineTimer = undefined;
    if (this.offlineHandler && typeof window !== 'undefined') window.removeEventListener('online', this.offlineHandler);
    this.offlineHandler = undefined;
  }

  /** Aguardar conectividade não consome uma tentativa de reprodução. */
  private waitForOnline(): void {
    if (this.offlineHandler) return;
    this.state = 'loading'; this.reconnecting = Math.min(this.attempt + 1, this.maxRetries); this.notify();
    const check = () => {
      if (!this.offline()) {
        this.clearOfflineWait();
        if (!this.tryReconnect()) { this.reconnecting = 0; this.state = 'error'; this.notify(); }
      } else this.offlineTimer = setTimeout(check, 1000);
    };
    this.offlineHandler = check;
    if (typeof window !== 'undefined') window.addEventListener('online', check);
    this.offlineTimer = setTimeout(check, 1000);
  }

  /** Nova tentativa explícita conserva a posição mais recente em VOD. */
  retry(): void {
    if (!this.lastOpen) return;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    this.clearOfflineWait();
    const args = this.lastOpen;
    void this.open({ ...args, startMs: args.live ? 0 : this.lastPosMs });
  }

  /** Reabre depois de mudar a preferência de formato do canal. */
  reopenFormat(): void {
    if (!this.lastOpen || !this.lastOpen.live) return;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = undefined; this.clearOfflineWait();
    void this.open({ ...this.lastOpen, startMs: 0 });
  }

  /** Total de tentativas automáticas. */
  get maxRetries(): number { return this.d.core.raw.playback_retry_count(); }

  private onTime(posMs: number, durMs: number) {
    this.lastPosMs = posMs;
    if (durMs > 0) this.lastDurMs = durMs;
    if (this.d.adapter.name === 'android') {
      const dropped = this.d.adapter.videoQuality?.()?.droppedFrames;
      if (typeof dropped === 'number' && this.dropGuard.check(dropped, this.nowMs(), this.videoFilter !== 'normal')) this.disableVideoFilter();
    }
    if (this.suspended?.reopenReady && !this.suspended.frameReady) {
      this.suspended.frameReady = true;
      this.clearFrameReadyTimer();
    }
    if (this.live || this.catchup || !this.currentId || durMs <= 0) {
      this.notify();
      return;
    }
    if (this.state === 'buffering' || this.state === 'loading') {
      // voltou a andar sem evento 'playing' (alguns motores): considera reproduzindo
      this.clearStall();
    }
    const now = this.nowMs();
    if (now - this.lastSaveMs >= SAVE_EVERY_SEC * 1000) this.saveProgress(false, posMs, durMs);
    if (!this.finishedFired && isFinished(posMs / 1000, durMs / 1000)) this.finishNow(posMs, durMs);
    this.notify();
  }

  // ------------------------------------------------------------------ gravação

  private buildMeta(id: string): ResumeMeta | null {
    const it: Item | null = this.d.core.item(id);
    if (!it) return null;
    const isEp = it.kind === 'episode' || id.startsWith('ep:');
    const meta: ResumeMeta = { id, kind: isEp ? 'episode' : 'vod', name: it.name, img: it.cover || it.logo || null };
    if (isEp) {
      // o item do episódio traz em `series` o id da série, não o nome
      const sid = it.series && this.d.core.item(it.series) ? it.series
        : seriesIdOfEpisode(id, (x) => this.d.core.item(x) !== null) ?? undefined;
      meta.series = (sid ? this.d.core.item(sid)?.name : undefined) ?? undefined;
      meta.season = it.season;
      meta.number = it.number;
      meta.seriesId = sid;
    }
    return meta;
  }

  /**
   * Grava a posição do VOD (síncrono, em `localStorage`). `final` também atualiza o núcleo Rust
   * (favoritos/progresso do catálogo), que é mais caro e por isso não roda a cada 5 s.
   */
  saveProgress(final = false, posMs?: number, durMs?: number): void {
    if (this.live || this.catchup || !this.currentId) return;
    if (this.d.core.raw.anonymous?.()) return;
    let p = posMs ?? this.d.adapter.position();
    if (!(p > 0)) p = this.lastPosMs;
    let dur = durMs ?? this.d.adapter.duration();
    if (!(dur > 0)) dur = this.lastDurMs;
    if (!(dur > 0)) return;
    this.lastSaveMs = this.nowMs();
    const meta = this.meta && this.meta.id === this.currentId ? this.meta : this.buildMeta(this.currentId);
    if (!meta) return;
    this.meta = meta;
    this.d.resume.save(meta, p / 1000, dur / 1000);
    if (final) {
      this.d.core.raw.set_progress(this.currentId, Math.floor(p / 1000), Math.floor(dur / 1000), this.d.nowSec());
      this.d.onProgressSaved();
    }
  }

  private finishNow(posMs?: number, durMs?: number): void {
    if (this.live || this.catchup || !this.currentId || this.finishedFired) return;
    const dur = durMs ?? (this.d.adapter.duration() || this.lastDurMs);
    if (!(dur > 0)) return;
    this.finishedFired = true;
    this.saveProgress(true, posMs ?? dur, dur);
    const e = this.d.resume.get(this.currentId);
    if (e && e.done) for (const l of this.finishedListeners) l(e);
  }

  /** Próximo episódio da série do episódio em reprodução (ou `null`). */
  nextEpisodeCached(id: string): Item | null {
    const e = this.d.resume.get(id);
    const sid = e?.seriesId ?? seriesIdOfEpisode(id, (s) => this.d.core.item(s) !== null);
    if (!sid) return null;
    const info = this.d.core.seriesInfo(sid);
    if (!info?.seasons) return null;
    this.d.resume.rememberEpisodes?.(sid, info.seasons);
    const byId = new Map<string, [number, number]>();
    for (const s of info.seasons) for (const ep of s.episodes) byId.set(ep.id, [ep.season || s.season, ep.number ?? 0]);
    return nextEpisode(info.seasons, id, (x) => {
      const c = byId.get(x);
      return this.d.resume.isEpisodeWatched ? this.d.resume.isEpisodeWatched(sid, c?.[0] ?? 0, c?.[1] ?? 0, x) : this.d.resume.isWatched(x);
    });
  }

  /**
   * Episódio vizinho para CH+/CH−, só com a lista já carregada (com algo tocando o provedor está ocupado: nenhuma
   * conexão extra). Fora da lista: edge 'unknown'. A reprodução do vizinho passa por `playItem` (ticket de acesso).
   */
  stepEpisodeCached(id: string, dir: 1 | -1): { item: Item | null; edge: 'first' | 'last' | 'unknown' | null } {
    const sid = this.d.resume.get(id)?.seriesId ?? seriesIdOfEpisode(id, (s) => this.d.core.item(s) !== null);
    const info = sid ? this.d.core.seriesInfo(sid) : null;
    return info?.seasons ? stepEpisode(info.seasons, id, dir) : { item: null, edge: 'unknown' };
  }

  /** A reprodução atual é um programa passado (catch-up), não o item ao vivo? */
  isCatchup(): boolean { return this.catchup; }

  /** Há vídeo aberto no player (tocando, pausado, carregando): o servidor do provedor já está ocupado com ele. */
  providerBusy(): boolean {
    return this.state === 'playing' || this.state === 'paused' || this.state === 'buffering' || this.state === 'loading';
  }

  /**
   * Próximo episódio. A lista de episódios de uma série Xtream vem do provedor: com algo tocando não se pede
   * (provedores limitam conexões por conta); devolve só o que já se sabe e a busca fica para quando o episódio
   * termina ou o player para (ou para a pré-busca ociosa em `core/nextup.ts`).
   */
  async nextEpisodeOf(id: string, signal?: AbortSignal): Promise<Item | null> {
    const sid = this.d.resume.get(id)?.seriesId ?? seriesIdOfEpisode(id, s => this.d.core.item(s) !== null);
    if (sid && !this.d.core.seriesInfo(sid)?.loaded) {
      if (this.providerBusy()) return null;
      // Sempre com sinal e teto de tempo: este chamador nunca segura o pedido compartilhado para sempre.
      const ctl = new AbortController();
      const onAbort = (): void => ctl.abort();
      signal?.addEventListener('abort', onAbort);
      const cap = setTimeout(() => ctl.abort(), 20_000);
      try { await this.d.ensureSeriesInfo?.(sid, ctl.signal); } finally { clearTimeout(cap); signal?.removeEventListener('abort', onAbort); }
    }
    return this.nextEpisodeCached(id);
  }

  // ------------------------------------------------------------------ abertura

  private async open(a: OpenArgs, reconnect = false): Promise<void> {
    if (this.d.playbackBlocked?.()) {
      this.stopAll(true);
      this.d.onPlaybackBlocked?.();
      return;
    }
    const generation = ++this.openGeneration;
    if (this.accessRevision === undefined) this.accessRevision = this.d.core.raw?.access_revision?.();
    const canStart = () => generation === this.openGeneration && (!this.d.core.raw?.confirm_playback || (a.req.access_ticket !== undefined && this.d.core.raw.confirm_playback(a.id, a.req.access_ticket)));
    if (!canStart()) { this.stopAll(true); return; }
    if (!reconnect) { if (this.retryTimer) clearTimeout(this.retryTimer); this.retryTimer = undefined; this.clearOfflineWait(); }
    const snap = this.d.core.snapshot();
    const ua = a.req.headers['User-Agent'];
    this.hasCustomHeaders = Object.keys(a.req.headers ?? {}).length > 0;
    if (!reconnect) { this.trialFormat = null; this.formatFallbackTried = false; }
    const format = a.live ? (reconnect ? this.trialFormat ?? this.currentFormat : this.d.formatFor?.(a.id)) ?? null : null;
    const formatted = format ? this.d.core.raw?.xtream_live_format?.(a.req.url, format) : undefined;
    this.currentFormat = formatted ? format : null;
    const url = this.d.net.playbackUrl(altUrlForItem(formatted ?? a.req.url, a.id, this.d.altServers()), ua);
    this.openStarted = this.nowMs();
    this.lastOpen = { ...a, startPaused: false };
    if (a.id !== this.currentId) this.dropGuard.forget();
    this.currentId = a.id;
    this.currentUrl = a.req.url;
    this.live = a.live;
    if (!reconnect) {
      this.lastError = '';
      this.lastErrorKind = null;
      this.hasPlayed = false;
      this.attempt = 0;
      this.reconnecting = 0;
      this.reconnectTotal = 0;
      this.openingMs = null;
      this.finishedFired = false;
      this.lastPosMs = a.startMs;
      this.lastDurMs = 0;
      this.meta = a.live ? null : this.buildMeta(a.id);
    }
    this.lastSaveMs = this.nowMs();
    if (!reconnect && !a.preview) {
      this.d.onBeforeOpen?.(a.id, a.live);
      if (a.live) this.d.onOpenLive?.(a.id);
    }
    const held = this.d.beforeStream?.();
    if (held) { await held; if (generation !== this.openGeneration) return; }
    this.d.onVideoVisibilityChanged?.(true);
    this.place(a.rect);
    this.d.adapter.setAspect(this.aspect);
    this.applyVideoFilter();
    if (this.d.audio) this.d.adapter.setAudio?.(this.d.audio());
    try {
      await this.d.adapter.open(url, {
        canStart,
        live: a.live,
        bufferMs: snap.settings.buffer_ms,
        bufferTimeoutSec: this.d.core.raw?.buffer_timeout_seconds?.(snap.settings.buffer_ms),
        startMs: a.startMs,
        startPaused: !!a.startPaused,
        headers: a.req.headers,
        audioPassthrough: snap.settings.audio_passthrough,
        swAudioDecoder: snap.settings.sw_audio_decoder,
      });
      if (generation === this.openGeneration && this.suspended?.reopening) {
        this.suspended.reopening = false;
        const opened = this.d.adapter.isOpened
          ? this.d.adapter.isOpened()
          : (this.adapterState === 'playing' || this.adapterState === 'paused');
        const ready = opened && (this.adapterState === 'paused' || this.adapterState === 'playing');
        this.suspended.reopenReady = ready;
        this.suspended.reopenFailed = !ready;
        if (!ready) {
          this.d.onVideoVisibilityChanged?.(false);
        } else {
          this.clearFrameReadyTimer();
          this.frameReadyTimer = setTimeout(() => {
            this.frameReadyTimer = undefined;
            if (this.suspended?.reopenReady && !this.suspended.frameReady) {
              this.suspended.frameReady = true;
              this.notify();
            }
          }, AVPLAY_FRAME_READY_MS);
        }
        this.state = 'paused';
        this.notify();
      }
    } catch (e) {
      if (generation === this.openGeneration) this.onError(e instanceof Error ? e.message : String(e));
    }
  }

  /** Reprodução de arquivo gravado localmente (sem nenhuma chamada ao provedor). */
  async playLocalFile(title: string, fileUrl: string): Promise<void> {
    if (this.d.playbackBlocked?.()) {
      this.d.onPlaybackBlocked?.();
      return;
    }
    this.stopAll(true);
    const generation = ++this.openGeneration;
    const snap = this.d.core.snapshot();
    this.localTitle = title;
    this.currentId = null;
    this.currentUrl = fileUrl;
    this.live = false;
    this.catchup = false;
    this.lastError = '';
    this.lastErrorKind = null;
    this.hasPlayed = false;
    this.reconnecting = 0;
    this.reconnectTotal = 0;
    this.openingMs = null;
    this.openStarted = this.nowMs();
    this.lastOpen = null;
    this.d.onVideoVisibilityChanged?.(true);
    this.place(FULLSCREEN);
    this.d.adapter.setAspect(this.aspect);
    this.applyVideoFilter();
    if (this.d.audio) this.d.adapter.setAudio?.(this.d.audio());
    try {
      await this.d.adapter.open(fileUrl, {
        canStart: () => generation === this.openGeneration,
        live: false,
        bufferMs: snap.settings.buffer_ms,
        bufferTimeoutSec: this.d.core.raw?.buffer_timeout_seconds?.(snap.settings.buffer_ms),
        startMs: 0,
        startPaused: false,
        audioPassthrough: snap.settings.audio_passthrough,
        swAudioDecoder: snap.settings.sw_audio_decoder,
      });
    } catch (e) {
      if (generation === this.openGeneration) this.onError(e instanceof Error ? e.message : String(e));
    }
    this.notify();
  }

  /** Efeito `play` do núcleo (tela cheia). Reaproveita a prévia se for o mesmo fluxo. */
  play(_session: number, liveUrl: string, headers: Record<string, string>, itemId?: string, ticket?: number): void {
    if (this.d.playbackBlocked?.()) {
      this.stopAll(true);
      this.d.onPlaybackBlocked?.();
      return;
    }
    const url = this.overrideNext ?? liveUrl;
    this.catchup = this.overrideNext !== null;
    this.overrideNext = null;
    const snap = this.d.core.snapshot();
    const id = itemId ?? snap.session?.channel.id ?? '';
    if (this.d.core.raw?.confirm_playback && (ticket === undefined || !this.d.core.raw.confirm_playback(id, ticket))) { this.stopAll(true); return; }
    const live = this.catchup ? false : (snap.session?.channel.live ?? true);
    const choice = this.choice;
    this.choice = null;
    this.pending = null;
    this.pendingArgs = null;
    this.suspended = null;
    this.clearFrameReadyTimer();
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    if (live && !this.catchup && id) this.d.resume.setLastLive(id, snap.session?.channel.name ?? '');
    if (this.currentUrl === url && (this.state === 'playing' || this.state === 'buffering' || this.state === 'loading')) {
      this.currentId = id;
      this.live = live;
      if (live && this.lastOpen?.preview) {
        this.lastOpen.preview = false;
        this.lastOpen.req.access_ticket = ticket;
        this.lastOpen.rect = FULLSCREEN;
        if (this.hasPlayed && this.d.core.raw.cache_record_use?.(id, this.d.nowSec())) this.d.onProgressSaved();
        this.d.onBeforeOpen?.(id, true);
        this.d.onOpenLive?.(id);
      }
      this.place(FULLSCREEN);
      this.notify();
      return;
    }
    this.saveProgress(true);
    let startMs = 0;
    if (!live && !this.catchup) {
      const e = this.resumeEntryFor(id);
      if (e) {
        if (choice === 'resume') startMs = e.pos * 1000;
        else if (choice !== 'start') {
          // pergunta antes de abrir: "Continuar de 12:34" / "Do início"
          this.pending = { id, entry: e };
          this.pendingArgs = { id, req: { url, headers, access_ticket: ticket }, rect: FULLSCREEN, live, startMs: 0, entry: e };
          this.currentId = id;
          this.currentUrl = null;
          this.live = false;
          this.state = 'idle';
          this.notify();
          return;
        }
      }
    }
    void this.open({ id, req: { url, headers, access_ticket: ticket }, rect: FULLSCREEN, live, startMs });
  }

  /** Entrada de retomada válida (>= 30 s, não concluída), vinda do armazenamento ou do núcleo. */
  resumeEntryFor(id: string): ResumeEntry | null {
    const e = typeof this.d.resume.objectEntry === 'function' ? this.d.resume.objectEntry(id) : this.d.resume.get(id);
    if (e && !e.done && e.pos >= MIN_RESUME_SEC) return e;
    if (e) return null;
    const it = this.d.core.item(id);
    if (it && it.pos && it.dur && it.pos >= MIN_RESUME_SEC && !isFinished(it.pos, it.dur)) {
      return { id, kind: 'vod', name: it.name, pos: it.pos, dur: it.dur, at: 0 };
    }
    return null;
  }

  /** O usuário escolheu na pergunta de retomada. */
  startPending(fromStart: boolean): void {
    const a = this.pendingArgs;
    this.pending = null;
    this.pendingArgs = null;
    if (!a) return;
    void this.open({ ...a, startMs: fromStart ? 0 : a.entry.pos * 1000 });
    this.notify();
  }

  cancelPending(): void {
    this.pending = null;
    this.pendingArgs = null;
    this.currentId = null;
  }

  /** Efeito `stop` do núcleo. */
  stop(_session: number): void {
    this.saveProgress(true);
    const snap = this.d.core.snapshot();
    // sem caixa de prévia (modo economia) o vídeo ficaria atrás do Ao vivo, segurando a conexão
    if (snap.screen === 'live' && snap.settings.preview && profile().livePreview && this.live && !this.catchup && this.lastOpen && this.state !== 'error') {
      this.lastOpen.preview = true;
      return;
    }
    this.stopAll(this.accessChanged());
  }

  /** Há mudança de acesso ainda não tratada por `checkAccess`? */
  private accessChanged(): boolean {
    const revision = this.d.core.raw?.access_revision?.();
    return revision !== undefined && revision !== this.accessRevision;
  }

  /** `immediate`: a parada vem de mudança de acesso e o AVPlay para na hora. */
  stopAll(immediate = false): void {
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    this.clearOfflineWait();
    this.openGeneration++;
    this.clearStall();
    this.clearFrameReadyTimer();
    this.d.adapter.stop(immediate);
    this.d.onVideoVisibilityChanged?.(false);
    this.localTitle = null;
    this.currentId = null;
    this.currentUrl = null;
    this.hasCustomHeaders = false;
    this.lastOpen = null;
    this.pending = null;
    this.pendingArgs = null;
    this.suspended = null;
    this.clearFrameReadyTimer();
    this.reconnecting = 0;
    this.state = 'idle';
    this.notify();
  }

  /** Interrompe o item atual se uma nova revisão deixou de autorizá-lo, ou renova o ticket se segue autorizado. */
  checkAccess(): void {
    const revision = this.d.core.raw.access_revision?.();
    if (revision === undefined || revision === this.accessRevision) return;
    this.accessRevision = revision;
    this.d.onAccessChanged?.();
    if (!this.currentId) return;
    try {
      const refreshed = this.d.core.playbackRequest(this.currentId);
      if (this.lastOpen && this.lastOpen.id === this.currentId) {
        this.lastOpen = { ...this.lastOpen, req: { ...this.lastOpen.req, access_ticket: refreshed.access_ticket } };
      }
      if (this.pendingArgs && this.pendingArgs.id === this.currentId) {
        this.pendingArgs = { ...this.pendingArgs, req: { ...this.pendingArgs.req, access_ticket: refreshed.access_ticket } };
      }
    } catch {
      this.stopAll(true);
    }
  }

  /** Prévia de um canal numa caixa da tela (sem sessão do núcleo). */
  preview(itemId: string, rect: Rect): void {
    if (this.d.castActive?.()) return; // o Chromecast já ocupa a conexão do provedor
    let req: PlayRequest;
    try {
      req = this.d.core.playbackRequest(itemId);
    } catch {
      return;
    }
    if (this.currentUrl === req.url) {
      if (this.lastOpen) this.lastOpen.preview = true;
      this.place(rect);
      return;
    }
    this.catchup = false;
    void this.open({ id: itemId, req, rect, live: true, startMs: 0, preview: true });
  }

  stopPreview(): void {
    if (this.lastOpen?.preview) this.stopAll();
  }

  /**
   * App ficou oculto/minimizado: grava progresso, captura o quadro quando possível e fecha toda conexão
   * ao provedor imediatamente (nenhuma conexão aberta enquanto oculto).
   */
  suspendForBackground(): void {
    if (this.isPreview()) {
      this.stopPreview();
      return;
    }
    if (this.suspended) {
      this.openGeneration++;
      this.clearStall();
      this.clearFrameReadyTimer();
      if (this.d.adapter.suspend) this.d.adapter.suspend();
      else this.d.adapter.stop(true);
      this.d.onVideoVisibilityChanged?.(false);
      this.suspended.reopening = false;
      this.suspended.reopenReady = false;
      this.suspended.frameReady = false;
      this.state = 'paused';
      this.notify();
      return;
    }
    if (!this.lastOpen || !this.currentId || this.pending) return;
    if (!['playing', 'paused', 'buffering', 'loading'].includes(this.state)) return;
    const posMs = !this.live || this.catchup
      ? Math.max(0, this.d.adapter.position() || this.lastPosMs)
      : 0;
    const durMs = !this.live || this.catchup
      ? Math.max(0, this.d.adapter.duration() || this.lastDurMs)
      : 0;
    if (!this.live && !this.catchup) this.saveProgress(true, posMs, durMs);
    const frameUrl = this.d.adapter.captureFrame?.() ?? null;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    this.clearOfflineWait();
    this.openGeneration++;
    this.clearStall();
    this.clearFrameReadyTimer();
    if (this.d.adapter.suspend) this.d.adapter.suspend();
    else this.d.adapter.stop(true);
    this.d.onVideoVisibilityChanged?.(false);
    this.suspended = {
      id: this.currentId,
      live: this.live,
      catchup: this.catchup,
      posMs,
      durMs,
      frameUrl,
      reopening: false,
      reopenReady: false,
      reopenFailed: false,
      frameReady: false,
    };
    this.state = 'paused';
    this.notify();
  }

  /**
   * App voltou de minimizado: recolhe quadro capturado (Android) ou, no Tizen AVPlay VOD/série,
   * reabre PAUSADO na posição salva (prepare + seek sem play, uma só conexão).
   */
  resumeFromBackground(): void {
    if (this.d.playbackBlocked?.()) {
      this.stopAll(true);
      return;
    }
    const sup = this.suspended;
    if (!sup || sup.reopening || sup.reopenReady) return;
    this.checkAccess();
    if (!this.suspended) return;
    if (!sup.frameUrl) {
      const late = this.d.adapter.lastFrame?.() ?? null;
      if (late) sup.frameUrl = late;
    }
    if (this.d.adapter.name === 'avplay' && !sup.live && !sup.catchup && this.lastOpen) {
      sup.reopening = true;
      sup.reopenReady = false;
      sup.reopenFailed = false;
      sup.frameReady = false;
      this.d.onVideoVisibilityChanged?.(true);
      this.state = 'paused';
      this.notify();
      void this.open({ ...this.lastOpen, startMs: sup.posMs, startPaused: true });
      return;
    }
    this.d.onVideoVisibilityChanged?.(false);
    this.state = 'paused';
    this.notify();
  }

  /** Usuário apertou OK / Play no cartão de pausa ao voltar de minimizado. */
  resumeSuspended(): void {
    this.checkAccess();
    const sup = this.suspended;
    if (!sup) return;
    this.clearFrameReadyTimer();
    this.suspended = null;
    if (sup.reopenReady) {
      this.d.onVideoVisibilityChanged?.(true);
      this.d.adapter.play();
      this.notify();
      return;
    }
    const args = this.lastOpen;
    if (!args) return;
    void this.open({ ...args, startMs: sup.live ? 0 : sup.posMs, startPaused: false });
    this.notify();
  }

  setRect(r: Rect): void {
    this.place(r);
  }

  /** O palco mudou de escala (giro, janela): o vídeo nativo não acompanha o CSS, repõe o retângulo. */
  refitRect(): void {
    if (this.currentId && this.lastRect) this.d.adapter.setRect(this.d.toScreen(this.lastRect));
  }

  private place(r: Rect): void {
    this.lastRect = r;
    this.d.adapter.setRect(this.d.toScreen(r));
  }

  setVideoPosition(mode: import('../player/avplay').AvplayPositionMode): void {
    this.d.adapter.setVideoPosition?.(mode);
  }

  /** Quem processa o áudio neste aparelho (decide o que a tela de Configurações mostra). */
  audioSupport(): import('../core/audio').AudioSupport {
    return this.d.adapter.audioSupport ?? 'none';
  }

  /** Reaplica a preferência de áudio na hora (sem reiniciar o vídeo). */
  applyAudio(): void {
    if (this.d.audio) this.d.adapter.setAudio?.(this.d.audio());
  }

  /** Filtros disponíveis neste aparelho (só `normal` = nada a oferecer). */
  videoFilters(): VideoFilter[] { return this.d.adapter.videoFilters?.() ?? ['normal']; }

  get videoFilter(): VideoFilter {
    const saved = this.filterSuppressed ? 'normal' : this.d.videoFilter?.() ?? 'normal';
    return this.videoFilters().indexOf(saved) >= 0 ? saved : 'normal';
  }

  private applyVideoFilter(): void {
    this.dropGuard.reset();
    this.d.adapter.setVideoFilter?.(this.videoFilter);
  }

  /** `false` = não dá para trocar agora (ligar o filtro reabriria o fluxo e pararia a gravação). */
  setVideoFilter(filter: VideoFilter): boolean {
    const previous = this.videoFilter;
    const suppressed = this.filterSuppressed;
    const recording = !!this.currentId && !!this.d.isRecording?.(this.currentId);
    const reopen = this.d.adapter.setVideoFilter?.(filter, recording) ?? false;
    if (reopen && recording) {
      this.d.adapter.setVideoFilter?.(previous, true);
      this.filterSuppressed = suppressed;
      return false;
    }
    this.filterSuppressed = false;
    this.d.onVideoFilterChanged?.(filter);
    this.dropGuard.reset();
    if (reopen) this.reopenAtPosition();
    this.notify();
    return true;
  }

  /** O aparelho não dá conta (efeito não suportado ou quadros perdidos): desliga nesta sessão e avisa. */
  private disableVideoFilter(broken = false): void {
    const recording = !!this.currentId && !!this.d.isRecording?.(this.currentId);
    this.filterSuppressed = true;
    this.dropGuard.reset();
    const reopen = this.d.adapter.setVideoFilter?.('normal', recording) ?? false;
    this.d.onVideoFilterFailed?.();
    if (broken || reopen) this.reopenAtPosition();
    this.notify();
  }

  private reopenAtPosition(): void {
    const position = this.live ? 0 : this.d.adapter.position() || this.lastPosMs;
    // trocar o filtro com o vídeo pausado mantém a pausa
    const paused = this.state === 'paused';
    if (this.localTitle) {
      void this.playLocalFile(this.localTitle, this.currentUrl ?? '').then(() => {
        this.d.adapter.seekTo(position);
        if (paused) this.d.adapter.pause();
      });
    } else if (this.lastOpen) {
      if (this.retryTimer) clearTimeout(this.retryTimer);
      this.retryTimer = undefined; this.clearOfflineWait();
      void this.open({ ...this.lastOpen, startMs: position, startPaused: paused });
    }
  }

  setAspect(m: AspectMode): void {
    this.aspect = m;
    this.d.onAspectChanged?.(m);
    this.d.adapter.setAspect(m);
  }

  togglePause(): void {
    if (this.state === 'paused') this.d.adapter.play();
    else this.d.adapter.pause();
  }

  seekBy(ms: number): void {
    const dur = this.d.adapter.duration();
    const target = this.d.adapter.position() + ms;
    this.d.adapter.seekTo(dur > 0 ? Math.min(dur - 1000, Math.max(0, target)) : Math.max(0, target));
  }

  /** Vai para uma fração (0..1) da duração (clique na barra de progresso). */
  seekToFraction(f: number): void {
    const dur = this.d.adapter.duration();
    if (dur > 0) this.d.adapter.seekTo(Math.max(0, Math.min(dur - 1000, Math.floor(dur * f))));
  }

  tracks(): TrackInfo[] {
    return this.d.adapter.tracks();
  }
}
