/**
 * Controle de reprodução: liga o adaptador de player ao núcleo (progresso, prévia, tela cheia) e
 * cuida da segurança dos dados: posição gravada a cada 5 s (síncrono), em pausa/erro/queda/saída,
 * retomada com escolha ("Continuar de 12:34" / "Do início") e reconexão automática com recuo.
 */

import type { Core } from '../core/engine';
import type { Net } from '../core/net';
import type { PlayerPort } from '../core/effects';
import { altUrlForItem, type AltConfig } from '../core/altserver';
import { classifyPlayerError, errorTextKey, isRetryable, type ErrorKind } from '../core/errors';
import {
  isFinished,
  MIN_RESUME_SEC,
  nextEpisode,
  retryDelay,
  RETRY_DELAYS_MS,
  SAVE_EVERY_SEC,
  seriesIdOfEpisode,
  type ResumeEntry,
  type ResumeMeta,
  type ResumeStore,
} from '../core/resume';
import { FULLSCREEN, type AspectMode, type PlayerAdapter, type PlayerState, type Rect, type TrackInfo } from '../player/adapter';
import type { Item, PlayRequest } from '../types';
import { tr } from './strings';

export interface PlaybackDeps {
  core: Core;
  net: Net;
  adapter: PlayerAdapter;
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
}

/** Reprodução aguardando a escolha "Continuar / Do início". */
export interface PendingResume {
  id: string;
  entry: ResumeEntry;
}

interface OpenArgs {
  id: string;
  req: PlayRequest;
  rect: Rect;
  live: boolean;
  startMs: number;
}

export class PlaybackController implements PlayerPort {
  state: PlayerState = 'idle';
  lastError = '';
  lastErrorKind: ErrorKind | null = null;
  currentId: string | null = null;
  currentUrl: string | null = null;
  live = true;
  private lastSaveMs = 0;
  private listeners: (() => void)[] = [];
  private finishedListeners: ((e: ResumeEntry) => void)[] = [];
  aspect: AspectMode = 'auto';
  /** URL de catch-up a usar no próximo `play` (substitui a URL ao vivo). */
  overrideNext: string | null = null;
  /** Escolha prévia do usuário para o próximo item VOD (botão "Continuar"/"Do início"). */
  choice: 'resume' | 'start' | null = null;
  pending: PendingResume | null = null;
  /** Reconexão automática em curso (tentativa 1..N). */
  reconnecting = 0;
  private catchup = false;
  private meta: ResumeMeta | null = null;
  private lastPosMs = 0;
  private lastDurMs = 0;
  private hasPlayed = false;
  private attempt = 0;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private stallTimer: ReturnType<typeof setTimeout> | undefined;
  private lastOpen: OpenArgs | null = null;
  private finishedFired = false;
  private pendingArgs: (OpenArgs & { entry: ResumeEntry }) | null = null;

  constructor(private readonly d: PlaybackDeps) {
    d.adapter.on('state', (s) => this.onState(s));
    d.adapter.on('error', (m) => this.onError(m));
    d.adapter.on('time', (pos, dur) => this.onTime(pos, dur));
    d.adapter.on('tracks', () => this.notify());
  }

  /** Registra um ouvinte de mudanças; devolve a função que o remove. */
  onChange(cb: () => void): () => void {
    this.listeners.push(cb);
    return () => {
      this.listeners = this.listeners.filter((l) => l !== cb);
    };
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

  /** Texto amigável do último erro (português). */
  errorMessage(): string {
    const kind = this.lastErrorKind ?? classifyPlayerError(this.lastError);
    return tr(errorTextKey(kind, !!this.d.tizen));
  }

  // ------------------------------------------------------------------ eventos do player

  private onState(s: PlayerState): void {
    const prev = this.state;
    this.state = s;
    this.clearStall();
    if (s === 'playing') {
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
      this.stallTimer = setTimeout(() => this.onError('tempo esgotado (travado)'), 25_000);
    }
    this.notify();
  }

  private clearStall(): void {
    if (this.stallTimer) clearTimeout(this.stallTimer);
    this.stallTimer = undefined;
  }

  private onError(message: string): void {
    this.clearStall();
    this.lastError = message;
    this.lastErrorKind = classifyPlayerError(message);
    if (!this.live || this.catchup) this.saveProgress(true);
    if (this.tryReconnect()) return;
    this.state = 'error';
    this.notify();
  }

  /** Reabre o stream na última posição, até 3 vezes, com espera crescente. */
  private tryReconnect(): boolean {
    const o = this.lastOpen;
    if (!o || !this.hasPlayed || !this.currentId || this.lastErrorKind === null || !isRetryable(this.lastErrorKind)) return false;
    const delay = retryDelay(this.attempt);
    if (delay === null) return false;
    this.attempt++;
    this.reconnecting = this.attempt;
    this.state = 'loading';
    this.notify();
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = setTimeout(() => {
      const startMs = !o.live ? Math.max(0, this.lastPosMs - 2000) : 0;
      void this.open({ ...o, startMs }, true);
    }, delay);
    return true;
  }

  /** Total de tentativas automáticas. */
  static readonly MAX_RETRIES = RETRY_DELAYS_MS.length;

  private onTime(posMs: number, durMs: number) {
    this.lastPosMs = posMs;
    if (durMs > 0) this.lastDurMs = durMs;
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
      meta.series = it.series;
      meta.season = it.season;
      meta.number = it.number;
      meta.seriesId = seriesIdOfEpisode(id, (sid) => this.d.core.item(sid) !== null) ?? undefined;
    }
    return meta;
  }

  /**
   * Grava a posição do VOD (síncrono, em `localStorage`). `final` também atualiza o núcleo Rust
   * (favoritos/progresso do catálogo), que é mais caro e por isso não roda a cada 5 s.
   */
  saveProgress(final = false, posMs?: number, durMs?: number): void {
    if (this.live || this.catchup || !this.currentId) return;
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
  nextEpisodeOf(id: string): Item | null {
    const e = this.d.resume.get(id);
    const sid = e?.seriesId ?? seriesIdOfEpisode(id, (s) => this.d.core.item(s) !== null);
    if (!sid) return null;
    const info = this.d.core.seriesInfo(sid);
    return info?.seasons ? nextEpisode(info.seasons, id, (x) => this.d.resume.isWatched(x)) : null;
  }

  // ------------------------------------------------------------------ abertura

  private async open(a: OpenArgs, reconnect = false): Promise<void> {
    const snap = this.d.core.snapshot();
    const ua = a.req.headers['User-Agent'];
    const url = this.d.net.playbackUrl(altUrlForItem(a.req.url, a.id, this.d.altServers()), ua);
    this.lastOpen = a;
    this.currentId = a.id;
    this.currentUrl = a.req.url;
    this.live = a.live;
    if (!reconnect) {
      this.lastError = '';
      this.lastErrorKind = null;
      this.hasPlayed = false;
      this.attempt = 0;
      this.reconnecting = 0;
      this.finishedFired = false;
      this.lastPosMs = a.startMs;
      this.lastDurMs = 0;
      this.meta = a.live ? null : this.buildMeta(a.id);
    }
    this.lastSaveMs = this.nowMs();
    this.d.adapter.setRect(this.d.toScreen(a.rect));
    try {
      await this.d.adapter.open(url, {
        live: a.live,
        bufferMs: snap.settings.buffer_ms,
        startMs: a.startMs,
        headers: a.req.headers,
        audioPassthrough: snap.settings.audio_passthrough,
      });
      this.d.adapter.setAspect(this.aspect);
    } catch (e) {
      this.onError(e instanceof Error ? e.message : String(e));
    }
  }

  /** Efeito `play` do núcleo (tela cheia). Reaproveita a prévia se for o mesmo fluxo. */
  play(_session: number, liveUrl: string, headers: Record<string, string>): void {
    const url = this.overrideNext ?? liveUrl;
    this.catchup = this.overrideNext !== null;
    this.overrideNext = null;
    const snap = this.d.core.snapshot();
    const id = snap.session?.channel.id ?? '';
    const live = this.catchup ? false : (snap.session?.channel.live ?? true);
    const choice = this.choice;
    this.choice = null;
    this.pending = null;
    this.pendingArgs = null;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    if (live && !this.catchup && id) this.d.resume.setLastLive(id, snap.session?.channel.name ?? '');
    if (this.currentUrl === url && (this.state === 'playing' || this.state === 'buffering' || this.state === 'loading')) {
      this.currentId = id;
      this.live = live;
      this.d.adapter.setRect(this.d.toScreen(FULLSCREEN));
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
          this.pendingArgs = { id, req: { url, headers }, rect: FULLSCREEN, live, startMs: 0, entry: e };
          this.currentId = id;
          this.currentUrl = null;
          this.live = false;
          this.state = 'idle';
          this.notify();
          return;
        }
      }
    }
    void this.open({ id, req: { url, headers }, rect: FULLSCREEN, live, startMs });
  }

  /** Entrada de retomada válida (>= 30 s, não concluída), vinda do armazenamento ou do núcleo. */
  resumeEntryFor(id: string): ResumeEntry | null {
    const e = this.d.resume.get(id);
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
    this.stopAll();
  }

  stopAll(): void {
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.clearStall();
    this.d.adapter.stop();
    this.currentId = null;
    this.currentUrl = null;
    this.lastOpen = null;
    this.pending = null;
    this.pendingArgs = null;
    this.reconnecting = 0;
    this.state = 'idle';
    this.notify();
  }

  /** Prévia de um canal numa caixa da tela (sem sessão do núcleo). */
  preview(itemId: string, rect: Rect): void {
    let req: PlayRequest;
    try {
      req = this.d.core.playbackRequest(itemId);
    } catch {
      return;
    }
    if (this.currentUrl === req.url) {
      this.d.adapter.setRect(this.d.toScreen(rect));
      return;
    }
    this.catchup = false;
    void this.open({ id: itemId, req, rect, live: true, startMs: 0 });
  }

  stopPreview(): void {
    if (this.currentUrl) this.stopAll();
  }

  setRect(r: Rect): void {
    this.d.adapter.setRect(this.d.toScreen(r));
  }

  setAspect(m: AspectMode): void {
    this.aspect = m;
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
