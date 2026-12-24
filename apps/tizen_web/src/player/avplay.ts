// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Reprodutor nativo da TV Samsung (`webapis.avplay`). O vídeo é desenhado numa camada atrás da página. */

import { OVERLAY_VIDEO_FILTERS, type VideoFilter } from '../core/video-filter';
import {
  Emitter,
  videoLayout,
  type VideoRules,
  parsePixelAspect,
  type AspectMode,
  type OpenOptions,
  type PlayerAdapter,
  type PlayerEvents,
  type PlayerState,
  type Rect,
  type TrackInfo,
  type VideoQuality,
} from './adapter';

import { tizenVersion } from '../core/perf';
import { bufferPlan } from './buffering';

export type AvplayPositionMode = 'auto' | 'normal' | 'compat';
export interface AvplayRectFix { posScale: number; sizeScale: number }

export function avplayFixFor(mode: AvplayPositionMode, ua: string | undefined): AvplayRectFix {
  const version = tizenVersion(ua);
  const compat = mode === 'compat' || (mode !== 'normal' && version !== null && version >= 5 && version < 6);
  return { posScale: compat ? 0.5 : 1, sizeScale: 1 };
}

/** Retângulo que cobre a tela inteira (a origem é 0 e não muda com a correção de posição). */
export function isFullScreenRect(rect: Rect): boolean {
  return rect.x <= 0 && rect.y <= 0 && rect.w >= 1920 && rect.h >= 1080;
}

export function avplayRectFix(rect: Rect, fix: AvplayRectFix): Rect {
  return { x: Math.round(rect.x * fix.posScale), y: Math.round(rect.y * fix.posScale), w: Math.round(rect.w * fix.sizeScale), h: Math.round(rect.h * fix.sizeScale) };
}

interface AvPlayListener {
  onbufferingstart?: () => void;
  onbufferingprogress?: (percent: number) => void;
  onbufferingcomplete?: () => void;
  oncurrentplaytime?: (ms: number) => void;
  onevent?: (type: string, data: string) => void;
  onerror?: (type: string) => void;
  onstreamcompleted?: () => void;
  onsubtitlechange?: (duration: string, text: string, type: string, attr: unknown) => void;
}

/** Subconjunto de `webapis.appcommon`: o protetor de tela da TV. */
interface AppCommonApi {
  AppCommonScreenSaverState: { SCREEN_SAVER_OFF: unknown; SCREEN_SAVER_ON: unknown };
  setScreenSaver(state: unknown): void;
}

/** Subconjunto da API `webapis.avplay` usado aqui. */
export interface AvPlayApi {
  open(url: string): void;
  close(): void;
  prepareAsync(ok: () => void, fail: (e: unknown) => void): void;
  play(): void;
  pause(): void;
  stop(): void;
  seekTo(ms: number, ok?: () => void, fail?: (e: unknown) => void): void;
  getCurrentTime(): number;
  getDuration(): number;
  getState(): string;
  setListener(l: AvPlayListener): void;
  setDisplayRect(x: number, y: number, w: number, h: number): void;
  setDisplayMethod(m: string): void;
  getTotalTrackInfo(): { index: number; type: string; extra_info: string }[];
  getCurrentStreamInfo?(): { index: number; type: string; extra_info?: string }[];
  setSelectTrack(type: string, index: number): void;
  setStreamingProperty(prop: string, value: string): void;
  setBufferingParam(option: string, unit: string, amount: number): void;
  setTimeoutForBuffer?(sec: number): void;
  setSilentSubtitle?(silent: boolean): void;
}

function parseLang(extra: string): string {
  try {
    const o = JSON.parse(extra) as { language?: string; track_lang?: string };
    return (o.language || o.track_lang || '').toString();
  } catch {
    const m = /language[":=\s]+"?([A-Za-z-]+)/.exec(extra);
    return m ? m[1] : '';
  }
}

export class AvPlayAdapter implements PlayerAdapter {
  /** Só o que uma camada translúcida sobre o plano de vídeo consegue (desenhada pela tela do player). */
  videoFilters(): VideoFilter[] { return OVERLAY_VIDEO_FILTERS; }
  readonly name = 'avplay';
  /** O AVPlay decodifica e emite o áudio direto na TV: o app não processa (só o "Volume automático" da TV). */
  readonly audioSupport = 'tv' as const;
  private ev = new Emitter();
  private state: PlayerState = 'idle';
  private rect: Rect = { x: 0, y: 0, w: 1920, h: 1080 };
  private aspect: AspectMode = 'auto';
  private positionMode: AvplayPositionMode = 'auto';
  private aspectSignature = '';
  private cached: TrackInfo[] = [];
  private opened = false;
  private pausedHold = false;
  private generation = 0;
  private quality: (VideoQuality & { sar: number | null }) | null = null;
  private qualityCheckedAt = -Infinity;
  private bufferingPercent: number | null = null;
  private bufferTargetSec = 3;
  private bufferResumeSec = 3;
  private started = false;

  constructor(private readonly api: AvPlayApi, private readonly core: VideoRules) {
    // app oculto durante a janela do adiamento: conclui a parada nativa na hora
    if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
      document.addEventListener('visibilitychange', () => { if (document.hidden) this.flushTeardown(); });
    }
  }

  init(_host: HTMLElement): void {
    // a camada de vídeo é o <object type="application/avplayer"> declarado em index.html
  }

  private setState(s: PlayerState) {
    if (this.state !== s) {
      this.state = s;
      this.ev.emit('state', s);
    }
  }

  open(url: string, o: OpenOptions): Promise<void> {
    this.flushTeardown();
    this.close();
    // uma queda pode ter deixado o objeto aberto sem o adaptador saber; `open` fora de NONE lança para sempre
    this.ensureClosed();
    this.pausedHold = !!o.startPaused;
    const generation = ++this.generation;
    const current = () => generation === this.generation;
    const a = this.api;
    return new Promise<void>((resolve, reject) => {
      try {
        a.open(url);
        this.opened = true;
        const ua = o.headers?.['User-Agent'];
        if (ua) a.setStreamingProperty('USER_AGENT', ua);
        const plan = bufferPlan(o.live, o.bufferMs);
        this.bufferTargetSec = plan.playSec;
        this.bufferResumeSec = plan.resumeSec;
        this.started = false;
        a.setBufferingParam('PLAYER_BUFFER_FOR_PLAY', 'PLAYER_BUFFER_SIZE_IN_SECOND', plan.playSec);
        a.setBufferingParam('PLAYER_BUFFER_FOR_RESUME', 'PLAYER_BUFFER_SIZE_IN_SECOND', plan.resumeSec);
        a.setTimeoutForBuffer?.(o.bufferTimeoutSec ?? 20);
        a.setListener({
          onbufferingstart: () => { if (current()) { this.bufferingPercent = null; this.setState('buffering'); } },
          onbufferingprogress: (percent) => { if (current() && Number.isFinite(percent)) this.bufferingPercent = Math.max(0, Math.min(100, percent)); },
          onbufferingcomplete: () => { if (current()) { this.bufferingPercent = null; this.started = true; this.setState(this.pausedHold ? 'paused' : 'playing'); } },
          oncurrentplaytime: (ms) => {
            if (!current()) return;
            if ((this.state === 'playing' || this.state === 'paused') && Date.now() - this.qualityCheckedAt >= 5000) this.refreshAspect();
            this.ev.emit('time', ms, this.safeDuration());
          },
          onsubtitlechange: (duration, text) => {
            if (!current() || !text) return;
            const startMs = this.position();
            const length = Math.max(0, Number(duration) || 0);
            if (length) this.ev.emit('subtitle', { text, startMs, endMs: startMs + length });
          },
          onstreamcompleted: () => {
            if (!current()) return;
            this.setState('ended');
          },
          onerror: (t) => {
            if (!current()) return;
            this.setState('error');
            this.ev.emit('error', String(t));
          },
          onevent: () => undefined,
        });
        this.setState('loading');
        a.prepareAsync(
          () => {
            if (!current()) { resolve(); return; }
            try {
              if (o.canStart && !o.canStart()) { this.close(); resolve(); return; }
              if (o.startMs && !o.live) a.seekTo(o.startMs);
              if (o.startPaused) {
                this.setState('paused');
                this.refreshAspect(true);
                this.cached = this.readTracks();
                this.ev.emit('tracks', this.cached);
                resolve();
                return;
              }
              a.play();
              this.setState('playing');
              this.refreshAspect(true);
              this.cached = this.readTracks();
              this.ev.emit('tracks', this.cached);
              resolve();
            } catch (e) {
              this.setState('error');
              reject(e);
            }
          },
          (e) => {
            if (!current()) { resolve(); return; }
            this.setState('error');
            this.ev.emit('error', String(e));
            reject(new Error(String(e)));
          },
        );
      } catch (e) {
        // falhou ao abrir ou configurar: nada fica aberto para a próxima tentativa
        this.opened = false;
        this.nativeClose();
        this.ensureClosed();
        this.setState('error');
        reject(e instanceof Error ? e : new Error(String(e)));
      }
    });
  }

  /** Estado nativo, quando o aparelho o informa. */
  private nativeState(): string | null {
    try {
      return typeof this.api.getState === 'function' ? this.api.getState() : null;
    } catch {
      return null;
    }
  }

  /** Fecha o que o AVPlay ainda diz ter aberto, mesmo que o adaptador já o considere fechado. */
  private ensureClosed(): void {
    for (let attempt = 0; attempt < 2; attempt++) {
      const state = this.nativeState();
      if (!state || state === 'NONE') return;
      this.nativeClose();
    }
  }

  private safeDuration(): number {
    try {
      return this.api.getDuration();
    } catch {
      return 0;
    }
  }

  private readTracks(): TrackInfo[] {
    const out: TrackInfo[] = [];
    let current: { index: number; type: string }[] = [];
    if (this.state === 'playing' || this.state === 'paused') {
      try { current = this.api.getCurrentStreamInfo?.() || []; } catch { /* indisponível */ }
    }
    for (const t of this.api.getTotalTrackInfo()) {
      const kind = t.type === 'AUDIO' ? 'audio' : t.type === 'TEXT' ? 'subtitle' : t.type === 'VIDEO' ? 'video' : null;
      if (!kind || kind === 'video') continue;
      const lang = parseLang(t.extra_info);
      out.push({ index: t.index, kind, lang, label: lang || `${kind} ${t.index + 1}`, selected: current.some(x => x.type === t.type && x.index === t.index) });
    }
    return out;
  }

  play(): void {
    this.pausedHold = false;
    try {
      this.api.play();
      this.setState('playing');
    } catch {
      /* estado inválido */
    }
  }

  pause(): void {
    this.pausedHold = false;
    try {
      this.api.pause();
      this.setState('paused');
    } catch {
      /* estado inválido */
    }
  }

  /**
   * Para sem travar a interface: o estado vira `idle` na hora e o `stop()/close()` nativo
   * (síncrono, centenas de ms numa TV) roda depois do primeiro desenho da tela de destino.
   * Uma nova abertura conclui a parada pendente antes de usar o AVPlay.
   */
  stop(immediate = false): void {
    this.close(true);
    // Mudança de acesso (perfil/infantil): o vídeo não pode seguir vivo até a parada adiada.
    if (immediate) this.flushTeardown();
  }

  isOpened(): boolean {
    return this.opened;
  }

  keepAwake(on: boolean): void {
    try {
      const common = (globalThis as unknown as { webapis?: { appcommon?: AppCommonApi } }).webapis?.appcommon;
      if (!common) return;
      const states = common.AppCommonScreenSaverState;
      common.setScreenSaver(on ? states.SCREEN_SAVER_OFF : states.SCREEN_SAVER_ON);
    } catch { /* TV sem a API */ }
  }

  private teardownPending = false;
  private teardownTimers: ReturnType<typeof setTimeout>[] = [];

  private flushTeardown(): void {
    if (!this.teardownPending) return;
    this.teardownPending = false;
    for (const t of this.teardownTimers) clearTimeout(t);
    this.teardownTimers = [];
    this.nativeClose();
    this.ensureClosed();
  }

  private nativeClose(): void {
    try {
      this.api.stop();
    } catch {
      /* já parado */
    }
    try {
      this.api.close();
    } catch {
      /* já fechado */
    }
  }

  private scheduleTeardown(): void {
    this.teardownPending = true;
    const run = () => { if (this.teardownPending) this.flushTeardown(); };
    // depois do desenho; o prazo curto garante a parada mesmo sem quadros (aba oculta)
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(() => { if (this.teardownPending) this.teardownTimers.push(setTimeout(run, 0)); });
    this.teardownTimers.push(setTimeout(run, 300));
  }

  private close(deferred = false): void {
    this.generation++;
    this.pausedHold = false;
    this.bufferingPercent = null;
    if (!this.opened) {
      // com uma parada já agendada, ela cuida do objeto
      if (!this.teardownPending) this.ensureClosed();
      return;
    }
    this.opened = false;
    this.quality = null;
    this.qualityCheckedAt = -Infinity;
    this.aspectSignature = '';
    if (deferred) {
      this.setState('idle');
      this.scheduleTeardown();
      return;
    }
    this.nativeClose();
    this.ensureClosed();
    this.setState('idle');
  }

  seekTo(ms: number): void {
    try {
      this.api.seekTo(Math.max(0, Math.floor(ms)));
    } catch {
      /* fora de faixa */
    }
  }

  position(): number {
    try {
      return this.api.getCurrentTime();
    } catch {
      return 0;
    }
  }

  duration(): number {
    return this.safeDuration();
  }

  bufferPercent(): number | null { return this.bufferingPercent; }

  bufferInfo() {
    if (!this.opened) return null;
    return { targetSec: this.started ? this.bufferResumeSec : this.bufferTargetSec, percent: this.bufferingPercent };
  }

  videoQuality(): (VideoQuality & { sar: number | null }) | null {
    return this.quality;
  }

  private readQuality(): (VideoQuality & { sar: number | null }) | null {
    try {
      const v = this.api.getCurrentStreamInfo?.().find(t => t.type === 'VIDEO');
      if (!v || !v.extra_info) return null;
      const info = JSON.parse(v.extra_info) as Record<string, unknown>;
      const width = Number(info.Width || info.width || 0), height = Number(info.Height || info.height || 0);
      if (!width || !height) return null;
      const hdr = this.core.video_hdr(JSON.stringify(info));
      const bitrate = Number(info.Bitrate || info.bitrate || info.bit_rate || 0);
      const dropped = Number(info.DroppedFrames ?? info.droppedFrames ?? info.dropped_frames);
      return {
        width,
        height,
        bitrate: Number.isFinite(bitrate) && bitrate > 0 ? bitrate : undefined,
        droppedFrames: Number.isFinite(dropped) && dropped >= 0 ? dropped : undefined,
        sar: parsePixelAspect(info.SAR ?? info.sar ?? info.PixelAspectRatio ?? info.pixel_aspect_ratio),
        codec: this.core.video_codec(String(info.fourCC || info.fourcc || info.codec || '')),
        hdr,
      };
    } catch { return null; }
  }

  tracks(): TrackInfo[] {
    return this.cached;
  }

  selectTrack(t: TrackInfo): void {
    try {
      if (t.kind === 'subtitle' && t.index === -1) { this.api.setSilentSubtitle?.(true); this.cached = this.cached.map(x => x.kind === 'subtitle' ? { ...x, selected: false } : x); return; }
      this.api.setSelectTrack(t.kind === 'audio' ? 'AUDIO' : 'TEXT', t.index);
      if (t.kind === 'subtitle') this.api.setSilentSubtitle?.(false);
      this.cached = this.cached.map((x) => (x.kind === t.kind ? { ...x, selected: x.index === t.index } : x));
      this.refreshAspect(true);
    } catch {
      /* faixa indisponível */
    }
  }

  setRect(r: Rect): void {
    this.rect = r;
    try {
      if (this.opened) this.applyAspect();
    } catch {
      console.warn('AVPlay: não foi possível atualizar o retângulo.');
    }
  }

  private refreshAspect(force = false): void {
    if (this.state !== 'playing' && this.state !== 'paused') return;
    const now = Date.now();
    if (!force && now - this.qualityCheckedAt < 5000) return;
    this.qualityCheckedAt = now;
    this.quality = this.readQuality();
    const q = this.quality;
    const signature = q ? `${q.width}:${q.height}:${q.sar}` : '';
    if (force || signature !== this.aspectSignature) {
      try { if (this.opened) this.applyAspect(); } catch { console.warn('AVPlay: não foi possível atualizar o aspecto.'); }
    }
  }

  private applyAspect(): void {
    const q = this.quality;
    const fix = avplayFixFor(this.positionMode, typeof navigator === 'undefined' ? undefined : navigator.userAgent);
    // Nas TVs com correção de posição (Tizen 5.x), um filme ultrawide em tela cheia ficava acima do
    // centro: as tarjas calculadas aqui passavam pela escala de posição. Em tela cheia no modo
    // automático, entregue a tela inteira ao LETTER_BOX do próprio AVPlay, que centraliza sozinho.
    const fullAuto = fix.posScale !== 1 && this.aspect === 'auto' && isFullScreenRect(this.rect);
    const layout = videoLayout(this.core, this.rect, this.aspect, q?.width ?? 0, q?.height ?? 0, q?.sar ?? null, !fullAuto);
    const r = avplayRectFix(layout.rect, fix);
    this.api.setDisplayRect(r.x, r.y, r.w, r.h);
    const methods: Record<string, string> = { letterbox: 'PLAYER_DISPLAY_MODE_LETTER_BOX', auto_aspect: 'PLAYER_DISPLAY_MODE_AUTO_ASPECT_RATIO', fullscreen: 'PLAYER_DISPLAY_MODE_FULL_SCREEN' };
    this.api.setDisplayMethod(methods[layout.avplay_method]);
    this.aspectSignature = q ? `${q.width}:${q.height}:${q.sar}` : '';
  }

  setVideoPosition(mode: AvplayPositionMode): void {
    this.positionMode = mode;
    try { if (this.opened) this.applyAspect(); } catch { console.warn('AVPlay: não foi possível atualizar a posição.'); }
  }

  setAspect(mode: AspectMode): void {
    this.aspect = mode;
    try { if (this.opened) this.applyAspect(); } catch { console.warn('AVPlay: não foi possível atualizar o aspecto.'); }
  }

  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void {
    this.ev.on(ev, cb);
  }

  destroy(): void {
    this.close();
  }
}

