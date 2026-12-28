// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Controle de reprodução: liga o adaptador de player ao núcleo (progresso, prévia, tela cheia) e
 * cuida da segurança dos dados: posição gravada a cada 5 s (síncrono), em pausa/erro/queda/saída,
 * retomada com escolha ("Continuar de 12:34" / "Do início") e reconexão automática com recuo.
 * Regra de rede: uma conexão só. O reprodutor é fechado por completo antes de cada espera e reabertura.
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
  /** O fluxo do item caiu; chamado antes de fechar o reprodutor (quem grava por ele encerra como interrompida). */
  onDropped?: (id: string) => void;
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

/** Tempo tocando sem falhas para uma queda ser dada por encerrada. */
export const STABLE_PLAY_MS = 30_000;
/** Por quanto tempo depois de tocar uma recusa (401/403) ainda pode ser a conexão anterior contada. */
export const REFUSED_GRACE_MS = 120_000;

/** Folga para uma reabertura ser dada como chegada ao ponto pedido (o salto cai no quadro-chave anterior). */
const ARRIVAL_SLACK_MS = 15_000;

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
  /** Reconexão automática em curso (número da tentativa, ou 0). */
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
  hasPlayed = false;
  /** Primeiro quadro de vídeo já desenhado nesta abertura: "Conectando… 0%" pode sumir. */
  frameRendered = false;
  private attempts = 0;
  private refusals = 0;
  /** Queda em curso: desde quando, e se começou (ou passou) por um vídeo que tocava. */
  private outage: { since: number | null; waited: number; played: boolean } | null = null;
  private awakeHeld = false;
  /** Filme pausado que caiu: nada conectado e nenhuma tentativa até pedirem para tocar. */
  private parked = false;
  private pausedByUser = false;
  /** Tempo tocado desde a última queda, somado entre travadinhas e pausas. */
  private playedMs = 0;
  private playingSince: number | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private onlineHandler: (() => void) | undefined;
  private stableTimer: ReturnType<typeof setTimeout> | undefined;
  /** O erro da abertura atual já foi tratado (os adaptadores podem avisar a mesma falha duas vezes). */
  private errorHandled = false;
  /** Fechando para reconectar ou desistir: os avisos da parada não são estado novo. */
  private closing = false;
  /** Quando cada item tocou pela última vez nesta execução. */
  private readonly lastGood = new Map<string, number>();
  private prematureEndMs: number | null = null;
  /** Ponto pedido por uma abertura que ainda não chegou lá: posições anteriores não são gravadas. */
  private floorMs: number | null = null;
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
    d.adapter.on('firstFrame', () => {
      if (!this.frameRendered) {
        this.frameRendered = true;
        this.notify();
      }
    });
    // a rede sumiu: o ponto fica guardado mesmo que o reprodutor demore a perceber
    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') window.addEventListener('offline', () => this.saveProgress(true));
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
    const kind = this.lastErrorKind ?? classifyPlayerError(this.d.core.raw, this.lastError, this.playedBefore());
    const key = diagnosticKey(this.d.core.raw, this.lastError, { has_played: this.playedBefore() });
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
    if (this.parked) return;
    // à espera da próxima tentativa o reprodutor está fechado: o que ainda chegar é da abertura anterior
    if (this.closing || (this.retryTimer !== undefined && s !== 'playing')) return;
    // o erro só vira estado depois que `onError` decide: quem observa não vê "erro" no meio de uma reconexão
    if (s === 'error') { this.adapterState = s; this.clearStall(); return; }
    if (this.suspended) {
      this.adapterState = s;
      this.clearStall();
      if (s === 'ended') { this.failSuspended(); return; }
      this.state = 'paused';
      this.notify();
      return;
    }
    if (s === 'ended' && this.endedByDrop()) return;
    const prev = this.state;
    this.adapterState = s;
    this.state = s;
    this.clearStall();
    this.clearStable();
    if (s === 'playing' || s === 'paused') {
      this.holdAwake(false);
      this.pausedByUser = s === 'paused';
      this.stopOutageClock();
    }
    if (s === 'playing') {
      this.cancelRetry();
      this.errorHandled = false;
      if (this.currentId) this.lastGood.set(this.currentId, this.nowMs());
      if (this.outage) {
        this.outage.played = true;
        this.playingSince = this.nowMs();
        this.stableTimer = setTimeout(() => this.endOutage(), Math.max(0, STABLE_PLAY_MS - this.playedMs));
      }
      this.openingMs = Math.max(0, this.nowMs() - this.openStarted);
      if (this.currentId && this.currentFormat && this.trialFormat && !this.lastOpen?.preview) this.d.onFormatWorking?.(this.currentId, this.currentFormat);
      this.trialFormat = null;
      if (!this.hasPlayed && this.currentId && !this.lastOpen?.preview && this.d.core.raw.cache_record_use?.(this.currentId, this.d.nowSec())) this.d.onProgressSaved();
      this.hasPlayed = true;
      this.frameRendered = true;
      this.reconnecting = 0;
    } else if (s === 'paused' && prev !== 'paused') {
      this.saveProgress(true);
    } else if (s === 'ended') {
      this.finishNow();
    } else if (s === 'buffering' || s === 'loading') {
      if (prev === 'playing') this.saveProgress(false); // possível queda de rede: garante a posição
      // travou: sem avanço por 25 s (15 s na prévia) => tratar como queda
      this.stallTimer = setTimeout(() => this.onError('tempo esgotado (travado)'), this.lastOpen?.preview ? 15_000 : 25_000);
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

  private failSuspended(): void {
    if (!this.suspended) return;
    this.suspended.reopening = false;
    this.suspended.reopenReady = false;
    this.suspended.reopenFailed = true;
    this.suspended.frameReady = false;
    this.clearFrameReadyTimer();
    this.closeAdapter();
    this.holdAwake(false);
    this.d.onVideoVisibilityChanged?.(false);
    this.state = 'paused';
    this.notify();
  }

  private onError(message: string): void {
    this.clearStall();
    this.clearStable();
    if (this.suspended) {
      this.failSuspended();
      return;
    }
    if (this.parked || this.retryTimer !== undefined || this.errorHandled) return;
    this.errorHandled = true;
    if (this.currentId && !this.lastOpen?.preview) this.d.onDropped?.(this.currentId);
    const known = this.playedBefore();
    this.lastError = message;
    this.lastErrorKind = classifyPlayerError(this.d.core.raw, message, known);
    if (this.hasPlayed && this.currentId) this.lastGood.set(this.currentId, this.nowMs());
    if (!this.live || this.catchup) this.saveProgress(true);
    const cause = diagnosticKey(this.d.core.raw, message, { has_played: known }) ?? 'unknown';
    // o AVPlay recusa a operação quando o estado não permite: só vale insistir no meio de uma queda
    if (/invalid_operation/i.test(message) && !this.outage) { this.giveUp(); return; }
    if (!this.lastOpen?.preview && this.tryAlternateFormat(cause, known)) return;
    if (this.scheduleRetry(cause)) return;
    this.giveUp();
  }

  /** Este item já tocou (agora, há pouco ou em outra sessão)? Uma falha ambígua é então de rede, não de formato. */
  private playedBefore(): boolean {
    if (this.hasPlayed || this.outage?.played) return true;
    if (!this.currentId) return false;
    return this.lastGood.has(this.currentId) || (!this.live && (this.d.resume.get?.(this.currentId)?.pos ?? 0) > 0);
  }

  /** Sem vídeo na espera entre tentativas, a tela apagaria (ou entraria o protetor): segura enquanto durar. */
  private holdAwake(on: boolean): void {
    if (!on && !this.awakeHeld) return;
    this.awakeHeld = on;
    this.d.adapter.keepAwake?.(on);
  }

  private closeAdapter(): void {
    this.frameRendered = false;
    this.closing = true;
    try { this.d.adapter.stop?.(true); } finally { this.closing = false; }
  }

  /** Erro final: nada fica conectado. */
  private giveUp(): void {
    this.closeAdapter();
    this.holdAwake(false);
    // na prévia, um quadro congelado por baixo do aviso pareceria vídeo parado
    if (this.lastOpen?.preview) this.d.onVideoVisibilityChanged?.(false);
    this.reconnecting = 0;
    this.state = 'error';
    this.notify();
  }

  private tryAlternateFormat(cause: string, known: boolean): boolean {
    if (['auth', 'forbidden', 'connection_limit', 'removed', 'account_expired', 'account_disabled'].includes(cause)) return false;
    const alternative = this.d.core.raw.alternate_live_format?.(this.live, this.currentFormat ?? '', this.formatFallbackTried, !!this.lastOpen, known, this.lastErrorKind ?? '', true);
    if (!alternative) return false;
    this.formatFallbackTried = true;
    this.trialFormat = alternative as 'ts' | 'hls';
    this.outage ??= { since: this.nowMs(), waited: 0, played: this.hasPlayed };
    this.outage.since ??= this.nowMs();
    this.clearStable();
    this.playedMs = 0;
    this.attempts++;
    this.waitAndReopen(this.d.core.raw.playback_recovery_delay('network', this.outage.played, 0, 0) ?? 0, true);
    return true;
  }

  /** Agenda a próxima tentativa conforme a política do núcleo; `false` = desistir. */
  private scheduleRetry(cause: string): boolean {
    if (!this.lastOpen || !this.currentId) return false;
    const rules = this.d.core.raw;
    const kind = this.lastErrorKind ?? '';
    const errorClass = rules.playback_error_class?.(kind, cause);
    // a prévia só insiste em falha de rede: nunca bate de novo em quem recusou
    const preview = !!this.lastOpen.preview;
    if (!errorClass || errorClass === 'never' || (preview && errorClass !== 'network')) return false;
    const now = this.nowMs();
    const outage = this.outage ?? { since: now, waited: 0, played: this.hasPlayed };
    const refused = errorClass === 'refused';
    const played = refused
      ? outage.played || now - (this.lastGood.get(this.currentId) ?? -Infinity) < REFUSED_GRACE_MS
      : outage.played;
    const delay = rules.playback_recovery_delay(preview ? 'preview' : errorClass, played, refused ? this.refusals : this.attempts,
      outage.waited + (outage.since === null ? 0 : now - outage.since));
    if (delay === undefined || delay === null) return false;
    this.outage = outage;
    outage.since ??= now;
    this.playedMs = 0;
    // pausado não há o que insistir: reabre quando pedirem para tocar (nenhuma conexão até lá)
    if (this.pausedByUser && !this.live) { this.park(); return true; }
    if (refused) this.refusals++;
    else this.attempts++;
    // o formato alternativo não tocou: as próximas tentativas voltam ao preferido
    if (this.trialFormat) {
      this.trialFormat = null;
      this.currentFormat = this.d.formatFor?.(this.currentId) ?? null;
    }
    this.waitAndReopen(delay, false);
    return true;
  }

  /** Só o tempo sem tocar e sem pausa conta no prazo das tentativas. */
  private stopOutageClock(): void {
    const o = this.outage;
    if (!o || o.since === null) return;
    o.waited += this.nowMs() - o.since;
    o.since = null;
  }

  /** Fecha tudo e fica pausado no ponto guardado. */
  private park(): void {
    this.saveProgress(true);
    this.cancelRetry();
    this.clearStall();
    this.clearStable();
    this.openGeneration++;
    this.closeAdapter();
    this.holdAwake(false);
    this.stopOutageClock();
    this.parked = true;
    this.reconnecting = 0;
    this.state = 'paused';
    this.notify();
  }

  pausePlayback(): void {
    if (this.parked) return;
    if (!this.live) {
      this.pausedByUser = true;
      // pausa pedida durante a reconexão: não há reprodutor para pausar
      if (this.lastOpen && (this.retryTimer !== undefined || this.reconnecting > 0)) { this.park(); return; }
    }
    this.d.adapter.pause();
  }

  resumePlayback(): void {
    this.pausedByUser = false;
    if (!this.parked || !this.lastOpen) { this.d.adapter.play(); return; }
    this.endOutage();
    void this.open({ ...this.lastOpen, startMs: Math.max(0, this.lastPosMs - 2000), startPaused: false }, true);
  }

  private waitAndReopen(delay: number, fromStart: boolean): void {
    // Fecha por completo antes de esperar: nunca mantém duas conexões abertas.
    this.closeAdapter();
    this.holdAwake(true);
    this.reconnectTotal++;
    this.reconnecting = this.attempts + this.refusals;
    this.state = 'loading';
    this.notify();
    const run = () => {
      this.cancelRetry();
      const o = this.lastOpen;
      if (!o) return;
      if (this.d.castActive?.()) { this.stopAll(); return; }
      const startMs = o.live || fromStart ? 0 : Math.max(0, this.lastPosMs - 2000);
      void this.open({ ...o, startMs }, true);
    };
    this.retryTimer = setTimeout(run, delay);
    // a volta da rede só antecipa a tentativa: sem o evento (ou com `onLine` preso) a agenda vale
    if (typeof window !== 'undefined') {
      let anticipated = false;
      this.onlineHandler = () => {
        if (anticipated || delay <= 1000) return;
        anticipated = true;
        clearTimeout(this.retryTimer);
        this.retryTimer = setTimeout(run, 1000);
      };
      window.addEventListener('online', this.onlineHandler);
    }
  }

  private cancelRetry(): void {
    if (this.retryTimer !== undefined) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    if (this.onlineHandler && typeof window !== 'undefined') window.removeEventListener('online', this.onlineHandler);
    this.onlineHandler = undefined;
  }

  private clearStable(): void {
    if (this.playingSince !== null) this.playedMs += this.nowMs() - this.playingSince;
    this.playingSince = null;
    if (this.stableTimer) clearTimeout(this.stableTimer);
    this.stableTimer = undefined;
  }

  private endOutage(): void {
    this.clearStable();
    this.playedMs = 0;
    this.outage = null;
    this.attempts = 0;
    this.refusals = 0;
  }

  /**
   * Alguns reprodutores dão o fluxo por encerrado quando a conexão cai. Ao vivo não termina; um filme "terminado"
   * longe do fim também não (a menos que volte a parar no mesmo ponto: aí o arquivo é mais curto que o anunciado).
   */
  private endedByDrop(): boolean {
    if (!this.lastOpen || this.catchup || this.suspended) return false;
    if (!this.live) {
      const dur = this.d.adapter.duration?.() || this.lastDurMs;
      const pos = Math.max(this.lastPosMs, this.d.adapter.position?.() || 0);
      if (!(dur > 0) || dur - pos <= Math.max(30_000, dur * 0.1)) return false;
      if (this.prematureEndMs !== null && Math.abs(pos - this.prematureEndMs) < 5000) { this.stopShort(); return true; }
      this.prematureEndMs = pos;
    }
    this.onError('network: stream ended early');
    return true;
  }

  /** Acabou de novo no mesmo ponto, longe do fim: para ali, sem dar por visto. */
  private stopShort(): void {
    this.saveProgress(true);
    if (this.currentId) this.d.onDropped?.(this.currentId);
    this.clearStall();
    this.cancelRetry();
    this.lastError = 'network: stream ended early';
    this.lastErrorKind = 'network';
    this.giveUp();
  }

  /** Nova tentativa explícita: conexão nova, estado limpo e a posição mais recente em VOD. */
  retry(): void {
    if (!this.lastOpen) return;
    this.cancelRetry();
    this.closeAdapter();
    const args = this.lastOpen;
    void this.open({ ...args, startMs: args.live ? 0 : this.lastPosMs });
  }

  /** Reabre depois de mudar a preferência de formato do canal. */
  reopenFormat(): void {
    if (!this.lastOpen || !this.lastOpen.live) return;
    this.cancelRetry();
    void this.open({ ...this.lastOpen, startMs: 0 });
  }

  /**
   * A posição informada é do ponto pedido, ou o reprodutor ainda não chegou nele? Um servidor que ignora a busca
   * recomeça do zero: o ponto antigo fica até a pessoa buscar ou o vídeo passar dele.
   */
  private arrived(posMs: number): boolean {
    if (this.floorMs !== null && posMs >= this.floorMs - ARRIVAL_SLACK_MS) this.floorMs = null;
    return this.floorMs === null;
  }

  /** Posição de reprodução confiável (ms): nunca a de um reprodutor fechado, caído ou a caminho do ponto pedido. */
  position(): number {
    if (this.parked || this.retryTimer !== undefined || this.floorMs !== null) return this.lastPosMs;
    const now = this.d.adapter.position();
    if (this.state === 'error') return Math.max(this.lastPosMs, now || 0);
    return now > 0 ? now : this.lastPosMs;
  }

  /** Duração confiável (ms): mantém a última conhecida quando o reprodutor está fechado ou estacionado. */
  duration(): number {
    if (this.parked || this.retryTimer !== undefined) return this.lastDurMs;
    return this.d.adapter.duration() || this.lastDurMs;
  }

  /** Ponto do filme que está guardado (s), ou `null` quando não há o que prometer. */
  savedPointSec(): number | null {
    if (this.live || this.catchup || this.lastPosMs < 1000 || this.d.core.raw.anonymous?.()) return null;
    return Math.floor(this.lastPosMs / 1000);
  }

  private onTime(posMs: number, durMs: number) {
    if (this.parked || this.retryTimer !== undefined) return;
    if (durMs > 0) this.lastDurMs = durMs;
    const arrived = this.arrived(posMs);
    if (arrived) this.lastPosMs = posMs;
    if (this.d.adapter.name === 'android') {
      const dropped = this.d.adapter.videoQuality?.()?.droppedFrames;
      if (typeof dropped === 'number' && this.dropGuard.check(dropped, this.nowMs(), this.videoFilter !== 'normal')) this.disableVideoFilter();
    }
    if (this.suspended?.reopenReady && !this.suspended.frameReady) {
      this.suspended.frameReady = true;
      this.clearFrameReadyTimer();
    }
    if (this.live || this.catchup || !this.currentId || durMs <= 0 || !arrived) {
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
    const p = posMs ?? this.position();
    // nunca grava zero: uma reabertura sem nada tocado não apaga o ponto anterior
    if (!(p >= 1000)) return;
    let dur = durMs ?? this.d.adapter.duration();
    if (!(dur > 0)) dur = this.lastDurMs;
    const measured = dur > 0;
    if (!measured) {
      dur = this.knownDurationMs(this.currentId);
      // duração de outra fonte pode estar errada: não serve para dar o filme por visto
      if (isFinished(p / 1000, dur / 1000)) dur = 0;
      if (!(dur > 0) && p < MIN_RESUME_SEC * 1000) return;
    }
    this.lastSaveMs = this.nowMs();
    const meta = this.meta && this.meta.id === this.currentId ? this.meta : this.buildMeta(this.currentId);
    if (!meta) return;
    this.meta = meta;
    this.d.resume.save(meta, p / 1000, dur / 1000);
    if (final && dur > 0) {
      this.d.core.raw.set_progress(this.currentId, Math.floor(p / 1000), Math.floor(dur / 1000), this.d.nowSec());
      this.d.onProgressSaved();
    }
  }

  /** Duração já conhecida do título (ms): a do registro anterior ou a do catálogo; 0 = nenhuma. */
  private knownDurationMs(id: string): number {
    return 1000 * (this.d.resume.get?.(id)?.dur || this.d.core.item?.(id)?.dur || 0);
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
    this.errorHandled = false;
    this.parked = false;
    this.clearStable();
    if (!reconnect) { this.pausedByUser = !!a.startPaused; }
    if (!reconnect) { this.cancelRetry(); this.endOutage(); this.holdAwake(false); this.prematureEndMs = null; }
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
    this.frameRendered = false;
    if (!reconnect) {
      this.lastError = '';
      this.lastErrorKind = null;
      this.hasPlayed = false;
      this.reconnecting = 0;
      this.reconnectTotal = 0;
      this.openingMs = null;
      this.finishedFired = false;
      this.lastPosMs = a.startMs;
      this.lastDurMs = 0;
      this.meta = a.live ? null : this.buildMeta(a.id);
    }
    this.lastSaveMs = this.nowMs();
    this.floorMs = !a.live && a.startMs > 0 ? a.startMs : null;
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
    this.floorMs = null;
    this.lastPosMs = 0;
    this.lastDurMs = 0;
    this.lastError = '';
    this.lastErrorKind = null;
    this.hasPlayed = false;
    this.reconnecting = 0;
    this.reconnectTotal = 0;
    this.openingMs = null;
    this.openStarted = this.nowMs();
    this.lastOpen = null;
    this.errorHandled = false;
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
    // entrar de novo durante uma reconexão sempre abre uma conexão nova
    const recovering = this.retryTimer !== undefined || this.reconnecting > 0;
    this.cancelRetry();
    if (live && !this.catchup && id) this.d.resume.setLastLive(id, snap.session?.channel.name ?? '');
    if (!recovering && this.currentUrl === url && (this.state === 'playing' || this.state === 'buffering' || this.state === 'loading')) {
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
    if (snap.screen === 'live' && snap.settings.preview && profile().livePreview && this.live && !this.catchup && this.lastOpen && this.state !== 'error' && !this.reconnecting) {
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
    this.cancelRetry();
    this.endOutage();
    this.holdAwake(false);
    this.parked = false;
    this.pausedByUser = false;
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
    this.floorMs = null;
    this.lastPosMs = 0;
    this.lastDurMs = 0;
    this.clearFrameReadyTimer();
    this.frameRendered = false;
    this.hasPlayed = false;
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
    if (this.currentUrl === req.url && this.state !== 'error') {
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
      ? Math.max(0, this.position())
      : 0;
    const durMs = !this.live || this.catchup
      ? Math.max(0, this.d.adapter.duration() || this.lastDurMs)
      : 0;
    if (!this.live && !this.catchup) this.saveProgress(true, posMs, durMs);
    const frameUrl = this.d.adapter.captureFrame?.() ?? null;
    this.cancelRetry();
    this.holdAwake(false);
    this.parked = false;
    this.clearStable();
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
    const position = this.live ? 0 : this.position();
    // trocar o filtro com o vídeo pausado mantém a pausa
    const paused = this.state === 'paused';
    if (this.localTitle) {
      void this.playLocalFile(this.localTitle, this.currentUrl ?? '').then(() => {
        this.d.adapter.seekTo(position);
        if (paused) this.d.adapter.pause();
      });
    } else if (this.lastOpen) {
      this.cancelRetry();
      void this.open({ ...this.lastOpen, startMs: position, startPaused: paused });
    }
  }

  setAspect(m: AspectMode): void {
    this.aspect = m;
    this.d.onAspectChanged?.(m);
    this.d.adapter.setAspect(m);
  }

  togglePause(): void {
    if (this.state === 'paused') this.resumePlayback();
    else this.pausePlayback();
  }

  /** Busca pedida pela pessoa: passa a ser o ponto a guardar, mesmo para trás. */
  seekTo(ms: number): void {
    // até a reabertura tocar não há onde buscar
    if (this.retryTimer !== undefined || this.reconnecting > 0) return;
    this.floorMs = null;
    this.lastPosMs = Math.max(0, ms);
    // pausado e desligado: a reabertura parte daqui
    if (this.parked) { this.saveProgress(false); this.notify(); return; }
    this.d.adapter.seekTo(ms);
  }

  seekBy(ms: number): void {
    const dur = this.duration();
    const target = this.position() + ms;
    this.seekTo(dur > 0 ? Math.min(dur - 1000, Math.max(0, target)) : Math.max(0, target));
  }

  /** Vai para uma fração (0..1) da duração (clique na barra de progresso). */
  seekToFraction(f: number): void {
    const dur = this.duration();
    if (dur > 0) this.seekTo(Math.max(0, Math.min(dur - 1000, Math.floor(dur * f))));
  }

  tracks(): TrackInfo[] {
    return this.d.adapter.tracks();
  }
}
