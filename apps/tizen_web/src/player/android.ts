// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Reprodutor nativo do casco Android (WebView): ExoPlayer/Media3 numa SurfaceView ATRÁS do WebView
 * transparente, controlado pela ponte `window.TarsioNative` (mesmo modelo do AVPlay da Samsung:
 * abrir/tocar/pausar/buscar/retângulo/estado/eventos). Os eventos voltam por `window.__tnNative.onPlayer`.
 */

import { ALL_VIDEO_FILTERS, type VideoFilter } from '../core/video-filter';
import { audioPlanJson, type AudioPrefs, type AudioSupport } from '../core/audio';
import {
  Emitter,
  pixelAspect,
  videoLayout,
  type AspectMode,
  type OpenOptions,
  type PlayerAdapter,
  type PlayerEvents,
  type PlayerState,
  type Rect,
  type TrackInfo,
  type VideoQuality,
  type VideoRules,
} from './adapter';

/** Ponte exposta pelo casco (`@JavascriptInterface`); só aceita tipos primitivos. */
export interface NativeBridge {
  playerOpen(generation: number, url: string, optsJson: string): void;
  playerPlay(): void;
  playerPause(): void;
  playerStop(): void;
  /** Suspende ao ir para segundo plano fechando o ExoPlayer mas preservando o último quadro capturado. */
  playerSuspend?(): void;
  /** Último quadro capturado via PixelCopy (`data:image/jpeg;base64,...`), ou string vazia. */
  playerLastFrame?(): string;
  playerSeek(ms: number): void;
  /** Retângulo em pixels CSS do viewport; `cssWidth` = largura CSS do viewport (o casco converte para pixels reais). */
  playerRect(x: number, y: number, w: number, h: number, cssWidth: number): void;
  /** Retângulo da superfície e caixa de recorte em pixels CSS (usado quando `zoom` passa da caixa). Cascos antigos não têm. */
  playerRectClipped?(x: number, y: number, w: number, h: number, bx: number, by: number, bw: number, bh: number, cssWidth: number): void;
  playerSelectTrack(kind: string, index: number): void;
  /** Plano de áudio (JSON de `audioPlanJson`; `{}` = sem processamento); vale na hora e nas próximas aberturas. Cascos antigos não têm. */
  playerAudio?(planJson: string): void;
  /** Troca o filtro de imagem de um vídeo já aberto com filtro (`normal` = sem efeito). Cascos antigos não têm. */
  playerFilter?(filter: string): void;
  /** Segura a tela acordada durante a espera de reconexão. Cascos antigos não têm. */
  playerKeepAwake?(on: boolean): void;
  /** Ponte de gravação nativa (`TeeDataSource` no player ativo ou 1 conexão OkHttp em segundo plano). */
  recStorages?(): string;
  recStartActive?(id: string, storageId: string, titleHint: string, maxWriteBytes: number, reserveBytes: number): string;
  recStartBackground?(id: string, url: string, optsJson: string, storageId: string, titleHint: string, maxWriteBytes: number, reserveBytes: number): string;
  recStop?(status: string, reason: string): string;
  recStatus?(): string;
  recDeleteFile?(path: string): boolean;
  exitApp?(): void;
}

export interface NativeRecEvent {
  t: 'rec';
  g?: number;
  id: string;
  status: string;
  sizeBytes: number;
  durationSecs: number;
  path: string;
  format?: string;
  reason?: string;
}

/** Mensagens que o casco envia (`g` = geração da abertura; eventos antigos são descartados). */
export type NativePlayerEvent =
  | { t: 'state'; g: number; v: PlayerState }
  | { t: 'ready'; g: number }
  | { t: 'time'; g: number; p: number; d: number; b?: number; dr?: number }
  | { t: 'tracks'; g: number; list: TrackInfo[] }
  | { t: 'cues'; g: number; p: number; list: string[] }
  | { t: 'quality'; g: number; w: number; h: number; sar: number; bitrate: number; codec: string; dropped?: number }
  | { t: 'filter_off'; g: number; broken?: boolean }
  | { t: 'frame'; g: number; ms?: number }
  | { t: 'frame_captured'; g: number; fg?: number; url: string }
  | NativeRecEvent
  | { t: 'error'; g: number; msg: string };

interface NativeHost {
  onPlayer?: (e: NativePlayerEvent) => void;
  onRec?: (e: NativeRecEvent) => void;
}

export function androidBridge(): NativeBridge | null {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as { TarsioNative?: NativeBridge } | undefined;
  return w?.TarsioNative ?? null;
}

/** Menor retângulo com a proporção `ratio` que cobre `r`, no mesmo centro (modo "zoom"). */
export function coverRect(r: Rect, ratio: number): Rect {
  if (!(ratio > 0) || r.w <= 0 || r.h <= 0) return r;
  const w = Math.max(r.w, r.h * ratio);
  const h = w / ratio;
  return { x: r.x + (r.w - w) / 2, y: r.y + (r.h - h) / 2, w, h };
}

export class AndroidPlayerAdapter implements PlayerAdapter {
  readonly name = 'android';
  /** `native` quando o casco traz o processador de áudio do ExoPlayer (`playerAudio`); cascos antigos não processam. */
  readonly audioSupport: AudioSupport;
  private ev = new Emitter();
  private state: PlayerState = 'idle';
  private rect: Rect = { x: 0, y: 0, w: 1920, h: 1080 };
  private aspect: AspectMode = 'auto';
  private generation = 0;
  private opened = false;
  private suspended = false;
  private filter: VideoFilter = 'normal';
  /** A abertura atual montou o processamento de vídeo do Media3 (só quando há filtro). */
  private pipeline = false;
  private pos = 0;
  private dur = 0;
  private bufferAheadMs: number | undefined;
  private targetBufferSec: number | undefined;
  private activeCues: { text: string; startMs: number }[] = [];
  private cached: TrackInfo[] = [];
  private quality: (VideoQuality & { sar: number | null }) | null = null;
  private pending: { resolve: () => void; reject: (e: Error) => void; generation: number } | null = null;

  constructor(private readonly bridge: NativeBridge, private readonly core: VideoRules) {
    this.audioSupport = typeof bridge.playerAudio === 'function' ? 'native' : 'none';
    const host = ((window as unknown as { __tnNative?: NativeHost }).__tnNative ??= {});
    host.onPlayer = (e) => this.onNative(e);
  }

  setAudio(audio: AudioPrefs): void {
    if (this.audioSupport !== 'native') return;
    try { this.bridge.playerAudio?.(audioPlanJson(audio)); } catch { /* sem ponte */ }
  }

  videoFilters(): VideoFilter[] {
    return typeof this.bridge.playerFilter === 'function' ? ALL_VIDEO_FILTERS : ['normal'];
  }

  setVideoFilter(filter: VideoFilter, keepStream = false): boolean {
    this.filter = filter;
    if (!this.opened) return false;
    if (!this.pipeline) return filter !== 'normal';
    // voltar ao normal reabre sem o processamento, para não ter custo nenhum
    if (filter === 'normal' && !keepStream) return true;
    try { this.bridge.playerFilter?.(filter); } catch { /* sem ponte */ }
    return false;
  }

  init(_host: HTMLElement): void {
    // o vídeo é uma SurfaceView nativa atrás do WebView; nada a criar na página
  }

  private setState(s: PlayerState): void {
    if (this.state !== s) {
      this.state = s;
      this.ev.emit('state', s);
    }
  }

  private onNative(e: NativePlayerEvent): void {
    if (e.t === 'frame_captured') {
      if (e.url) this.ev.emit('frame', e.url);
      return;
    }
    if (e.t === 'rec') {
      const host = (window as unknown as { __tnNative?: NativeHost }).__tnNative;
      host?.onRec?.(e);
      return;
    }
    if (e.g !== this.generation) return;
    switch (e.t) {
      case 'filter_off':
        if (!e.broken) this.pipeline = false;
        this.ev.emit('filterOff', !!e.broken);
        break;
      case 'frame':
        this.ev.emit('firstFrame');
        break;
      case 'state':
        this.setState(e.v);
        break;
      case 'ready':
        if (this.pending?.generation === e.g) { this.pending.resolve(); this.pending = null; }
        break;
      case 'time':
        this.pos = e.p;
        this.dur = e.d;
        if (typeof e.b === 'number' && Number.isFinite(e.b) && e.b >= 0) this.bufferAheadMs = e.b;
        if (typeof e.dr === 'number' && e.dr >= 0 && this.quality) this.quality.droppedFrames = e.dr;
        this.ev.emit('time', e.p, e.d);
        break;
      case 'tracks':
        this.cached = e.list;
        this.ev.emit('tracks', e.list);
        break;
      case 'cues': {
        const now = Number.isFinite(e.p) ? e.p : this.pos;
        const incoming = Array.isArray(e.list) ? e.list.filter((s): s is string => typeof s === 'string' && s.length > 0) : [];
        const stillActive: { text: string; startMs: number }[] = [];
        for (const prev of this.activeCues) {
          if (incoming.includes(prev.text)) stillActive.push(prev);
          else this.ev.emit('subtitle', { text: prev.text, startMs: prev.startMs, endMs: Math.max(prev.startMs + 100, now) });
        }
        for (const text of incoming) {
          if (!stillActive.some(c => c.text === text)) stillActive.push({ text, startMs: now });
        }
        this.activeCues = stillActive;
        break;
      }
      case 'quality': {
        const codec = this.core.video_codec(e.codec || '') || (e.codec ? e.codec.replace(/^video\//i, '').toUpperCase() : undefined);
        const droppedFrames = typeof e.dropped === 'number' && e.dropped >= 0 ? e.dropped : undefined;
        this.quality = { width: e.w, height: e.h, sar: e.sar > 0 ? e.sar : null, bitrate: e.bitrate > 0 ? e.bitrate : undefined, codec, droppedFrames };
        this.applyRect();
        break;
      }
      case 'error':
        this.setState('error');
        this.ev.emit('error', e.msg);
        if (this.pending?.generation === e.g) { this.pending.reject(new Error(e.msg)); this.pending = null; }
        break;
    }
  }

  open(url: string, o: OpenOptions): Promise<void> {
    this.close();
    const generation = ++this.generation;
    this.opened = true;
    this.suspended = false;
    this.pos = 0;
    this.dur = 0;
    this.bufferAheadMs = undefined;
    this.targetBufferSec = Math.max(1, Math.round(o.bufferMs / 1000));
    this.activeCues = [];
    this.quality = null;
    this.cached = [];
    this.pipeline = this.filter !== 'normal' && typeof this.bridge.playerFilter === 'function';
    const filter = this.pipeline ? { filter: this.filter } : {};
    return new Promise<void>((resolve, reject) => {
      this.pending = { resolve, reject, generation };
      this.setState('loading');
      try {
        this.bridge.playerOpen(generation, url, JSON.stringify({
          live: o.live,
          bufferMs: o.bufferMs,
          startMs: o.startMs ?? 0,
          ...filter,
          ...(o.startPaused ? { startPaused: true } : {}),
          userAgent: o.headers?.['User-Agent'] ?? '',
          ...(o.audioPassthrough !== undefined ? { passthrough: o.audioPassthrough } : {}),
          ...(o.swAudioDecoder !== undefined ? { swAudioDecoder: o.swAudioDecoder } : {}),
        }));
        this.applyRect();
      } catch (e) {
        this.pending = null;
        this.setState('error');
        reject(e instanceof Error ? e : new Error(String(e)));
      }
    }).then(() => {
      if (o.canStart && generation === this.generation && !o.canStart()) this.close();
    });
  }

  private close(): void {
    this.generation++;
    if (this.pending) { this.pending.resolve(); this.pending = null; }
    if (!this.opened && !this.suspended) return;
    this.opened = false;
    this.suspended = false;
    this.bufferAheadMs = undefined;
    this.activeCues = [];
    this.quality = null;
    try { this.bridge.playerStop(); } catch { /* já parado */ }
    this.setState('idle');
  }

  play(): void { try { this.bridge.playerPlay(); } catch { /* ignorado */ } }
  pause(): void { try { this.bridge.playerPause(); } catch { /* ignorado */ } }
  keepAwake(on: boolean): void {
    try { this.bridge.playerKeepAwake?.(on); } catch { /* sem ponte */ }
  }

  stop(): void { this.close(); }
  isOpened(): boolean { return this.opened; }
  suspend(): void {
    this.generation++;
    if (this.pending) { this.pending.resolve(); this.pending = null; }
    if (this.opened) {
      this.opened = false;
      this.suspended = true;
      this.bufferAheadMs = undefined;
      this.activeCues = [];
      this.quality = null;
      try {
        if (this.bridge.playerSuspend) this.bridge.playerSuspend();
        else this.bridge.playerStop();
      } catch { /* já parado */ }
    }
    this.setState('paused');
  }
  captureFrame(): string | null { return this.lastFrame(); }
  lastFrame(): string | null {
    try {
      const f = this.bridge.playerLastFrame?.() ?? '';
      return f || null;
    } catch { return null; }
  }
  seekTo(ms: number): void { try { this.bridge.playerSeek(Math.max(0, Math.floor(ms))); this.pos = Math.max(0, ms); } catch { /* fora de faixa */ } }
  position(): number { return this.pos; }
  duration(): number { return this.dur; }
  bufferPercent(): number | null {
    if ((this.state !== 'loading' && this.state !== 'buffering') || this.bufferAheadMs === undefined || !this.targetBufferSec) return null;
    return Math.max(0, Math.min(99, Math.round((this.bufferAheadMs / (this.targetBufferSec * 1000)) * 100)));
  }
  bufferInfo() {
    if (this.bufferAheadMs === undefined && !this.targetBufferSec) return null;
    return {
      aheadSec: this.bufferAheadMs !== undefined ? this.bufferAheadMs / 1000 : undefined,
      targetSec: this.targetBufferSec,
      percent: this.bufferPercent(),
    };
  }
  liveSubtitleAt(effectivePositionMs: number): string {
    return this.activeCues.filter(c => c.startMs <= effectivePositionMs).map(c => c.text).join('\n');
  }
  tracks(): TrackInfo[] { return this.cached; }
  videoQuality(): (VideoQuality & { sar: number | null }) | null { return this.quality; }

  selectTrack(t: TrackInfo): void {
    try {
      if (t.kind === 'subtitle' && t.index === -1) this.activeCues = [];
      this.bridge.playerSelectTrack(t.kind, t.index);
      this.cached = this.cached.map((x) => (x.kind === t.kind ? { ...x, selected: x.index === t.index } : x));
    } catch { /* faixa indisponível */ }
  }

  setRect(r: Rect): void {
    this.rect = r;
    this.applyRect();
  }

  setAspect(mode: AspectMode): void {
    this.aspect = mode;
    this.applyRect();
  }

  /** Recorta `r` aos limites da caixa `box` para que um vídeo em zoom não vaze em cascos sem recorte nativo. */
  private clipRectToBox(r: Rect, box: Rect): Rect {
    const left = Math.max(r.x, box.x);
    const top = Math.max(r.y, box.y);
    const right = Math.min(r.x + r.w, box.x + box.w);
    const bottom = Math.min(r.y + r.h, box.y + box.h);
    return { x: left, y: top, w: Math.max(0, right - left), h: Math.max(0, bottom - top) };
  }

  /** `rect` chega em pixels CSS do viewport (ver `rectMapperFor`); o casco escala para pixels reais da SurfaceView. */
  private applyRect(): void {
    if (!this.opened) return;
    const q = this.quality;
    const layout = videoLayout(this.core, this.rect, this.aspect, q?.width ?? 0, q?.height ?? 0, q?.sar ?? null, true);
    const box = layout.rect;
    // "zoom" corta as sobras: a superfície passa do retângulo, na proporção do vídeo, e o casco recorta na caixa
    const r = layout.object_fit === 'cover' && q ? coverRect(box, (q.width * pixelAspect(q.sar)) / q.height) : box;
    const cssWidth = window.innerWidth || 1920;
    try {
      if (this.bridge.playerRectClipped) {
        this.bridge.playerRectClipped(
          Math.round(r.x), Math.round(r.y), Math.round(r.w), Math.round(r.h),
          Math.round(box.x), Math.round(box.y), Math.round(box.w), Math.round(box.h),
          cssWidth,
        );
      } else {
        const clipped = this.clipRectToBox(r, box);
        this.bridge.playerRect(Math.round(clipped.x), Math.round(clipped.y), Math.round(clipped.w), Math.round(clipped.h), cssWidth);
      }
    } catch { /* sem ponte */ }
  }

  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void {
    this.ev.on(ev, cb);
  }

  destroy(): void {
    this.close();
  }
}
