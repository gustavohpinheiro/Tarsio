// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Reprodutor para navegador (desenvolvimento/testes): <video> + hls.js + mpegts.js. */

import { ALL_VIDEO_FILTERS, CSS_VIDEO_FILTER, type VideoFilter } from '../core/video-filter';
import { audioPlan, DEFAULT_AUDIO, type AudioPrefs, type AudioSupport } from '../core/audio';
import { DNS_MARK } from '../core/errors';
import { currentUserAgent, desktopBrowser, hasWebAudio, sameOriginMedia, WebAudioChain } from './webaudio';
import { bufferPlan, estimateBufferPercent } from './buffering';
import {
  Emitter,
  videoLayout,
  type VideoRules,
  sniffBytes,
  streamType,
  type AspectMode,
  type OpenOptions,
  type PlayerAdapter,
  type PlayerEvents,
  type PlayerState,
  type Rect,
  type TrackInfo,
} from './adapter';

interface HlsLike {
  loadSource(url: string): void;
  attachMedia(v: HTMLVideoElement): void;
  destroy(): void;
  on(ev: string, cb: (...a: unknown[]) => void): void;
  currentLevel?: number;
  levels?: { bitrate?: number; videoCodec?: string; codecs?: string }[];
  audioTracks: { name?: string; lang?: string }[];
  audioTrack: number;
  subtitleTracks: { name?: string; lang?: string }[];
  subtitleTrack: number;
}

interface MpegtsLike {
  attachMediaElement(v: HTMLVideoElement): void;
  load(): void;
  play(): Promise<void> | void;
  destroy(): void;
  on(ev: string, cb: (...a: unknown[]) => void): void;
}

/** Lê só o início do stream (até 1 KB) e identifica o tipo. `null` se não der (CORS, rede). */
async function sniffUrl(url: string, ctl: AbortController | null): Promise<'hls' | 'ts' | 'file' | null> {
  if (typeof fetch === 'undefined') return null;
  const t = setTimeout(() => ctl?.abort(), 6000);
  try {
    const r = await fetch(url, { headers: { range: 'bytes=0-1023' }, signal: ctl?.signal });
    if (!r.ok) return null;
    const reader = r.body?.getReader();
    let bytes: Uint8Array;
    if (reader) {
      const first = await reader.read();
      bytes = first.value ?? new Uint8Array(0);
      void reader.cancel().catch(() => undefined);
    } else bytes = new Uint8Array(await r.arrayBuffer()).subarray(0, 1024);
    ctl?.abort();
    return sniffBytes(bytes);
  } catch {
    return null;
  } finally {
    clearTimeout(t);
  }
}

/** Pergunta ao proxy de DEV (cabeçalho `x-tn-error`) por que a URL falhou. */
async function probeProxyError(url: string): Promise<string | null> {
  if (typeof fetch === 'undefined') return null;
  const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
  const t = setTimeout(() => ctl?.abort(), 8000);
  try {
    const r = await fetch(url, { headers: { range: 'bytes=0-0' }, signal: ctl?.signal });
    const k = r.headers.get('x-tn-error');
    ctl?.abort();
    return k;
  } catch {
    return null;
  } finally {
    clearTimeout(t);
  }
}

export class Html5Adapter implements PlayerAdapter {
  private filter: VideoFilter = 'normal';
  videoFilters(): VideoFilter[] { return ALL_VIDEO_FILTERS; }
  setVideoFilter(filter: VideoFilter): boolean {
    this.filter = filter;
    if (this.video) this.video.style.filter = CSS_VIDEO_FILTER[filter];
    return false;
  }

  readonly name = 'html5';
  /** Navegador/webOS: o áudio passa pelo Web Audio (`webaudio.ts`). */
  readonly audioSupport: AudioSupport = hasWebAudio() && desktopBrowser(currentUserAgent()) ? 'web' : 'none';
  private ev = new Emitter();
  private video: HTMLVideoElement | null = null;
  private host: HTMLElement | null = null;
  private chain: WebAudioChain | null = null;
  private audio: AudioPrefs = DEFAULT_AUDIO;
  /** O fluxo atual pode passar pelo Web Audio. */
  private audioOk = false;
  private hls: HlsLike | null = null;
  private ts: MpegtsLike | null = null;
  private state: PlayerState = 'idle';
  private bufferTargetSec = 3;
  private resumeSec = 3;
  private started = false;
  private rect: Rect = { x: 0, y: 0, w: 1920, h: 1080 };
  private url = '';
  /** Tipo já identificado de endereços sem extensão: reconectar não sonda o servidor de novo. */
  private readonly sniffed = new Map<string, 'hls' | 'ts' | 'file'>();
  private aspect: AspectMode = 'auto';
  /** Evita que erros de uma abertura antiga (já trocada) contaminem a atual. */
  private gen = 0;

  constructor(private readonly core: VideoRules) {}

  init(host: HTMLElement, before?: Node | null): void {
    const v = document.createElement('video');
    v.className = 'html5-video';
    v.setAttribute('playsinline', '');
    v.style.position = 'absolute';
    v.style.background = '#000';
    if (before && before.parentNode === host) host.insertBefore(v, before);
    else host.appendChild(v);
    this.host = host;
    this.video = v;
    if (this.filter !== 'normal') v.style.filter = CSS_VIDEO_FILTER[this.filter];
    this.chain = this.audioSupport === 'web' ? new WebAudioChain(v) : null;
    this.applyRect();
    const attach = (track: TextTrack) => {
      if (track.kind !== 'subtitles' && track.kind !== 'captions') return;
      track.addEventListener('cuechange', () => {
        const cues = track.activeCues;
        if (!cues) return;
        for (let i = 0; i < cues.length; i++) {
          const cue = cues[i] as VTTCue;
          if (typeof cue.text === 'string') this.ev.emit('subtitle', { text: cue.text, startMs: cue.startTime * 1000, endMs: cue.endTime * 1000 });
        }
      });
      if (track.mode === 'showing') track.mode = 'hidden';
    };
    if (v.textTracks) {
      for (let i = 0; i < v.textTracks.length; i++) attach(v.textTracks[i]);
      v.textTracks.addEventListener?.('addtrack', (event) => { if (event.track) attach(event.track); });
    }
    v.addEventListener('loadeddata', () => this.ev.emit('firstFrame'));
    v.addEventListener('playing', () => { this.chain?.resume(); if (!this.started) { this.started = true; this.bufferTargetSec = this.resumeSec; } this.setState('playing'); });
    v.addEventListener('pause', () => {
      if (!v.ended) this.setState('paused');
    });
    v.addEventListener('waiting', () => this.setState('buffering'));
    v.addEventListener('ended', () => this.setState('ended'));
    v.addEventListener('timeupdate', () =>
      this.ev.emit('time', Math.floor(v.currentTime * 1000), this.duration()),
    );
    v.addEventListener('error', () => this.fail(v.error ? `erro de mídia ${v.error.code}` : 'erro de mídia'));
  }

  /** Erro fatal. Se o proxy de DEV respondeu `x-tn-error: dns`, troca a mensagem por uma marca de DNS. */
  private fail(message: string): void {
    this.setState('error');
    const url = this.url;
    const generation = this.gen;
    if (!url.includes('/__proxy?')) {
      this.ev.emit('error', message);
      return;
    }
    void probeProxyError(url).then((k) => { if (generation === this.gen) this.ev.emit('error', k === 'dns' ? DNS_MARK : message); });
  }

  private setState(s: PlayerState) {
    if (this.state !== s) {
      this.state = s;
      this.ev.emit('state', s);
    }
  }

  /** A sondagem do tipo também é uma conexão: não pode correr ao lado da seguinte. */
  private sniffAbort: AbortController | null = null;

  private teardown() {
    this.sniffAbort?.abort();
    this.sniffAbort = null;
    this.hls?.destroy();
    this.hls = null;
    this.ts?.destroy();
    this.ts = null;
    if (this.video) {
      this.video.removeAttribute('src');
      this.video.load();
    }
  }

  /** Troca o `<video>` por um novo na MESMA posição do contêiner (o antigo fica preso ao Web Audio) e fecha a cadeia. */
  private renewVideo(): void {
    const host = this.host;
    if (!host) return;
    const old = this.video;
    const before = old ? old.nextSibling : null;
    this.chain?.destroy();
    old?.remove();
    this.init(host, before);
  }

  /** Cadeia de áudio deste fluxo; `ok` = o fluxo pode passar pelo Web Audio sem ficar mudo. */
  private gateAudio(ok: boolean): HTMLVideoElement {
    const plan = ok ? audioPlan(this.audio) : null;
    // vídeo já capturado e este fluxo não usa a cadeia (outra origem ou áudio desligado): vídeo novo, contexto fechado
    if (this.chain?.captured() && !plan) this.renewVideo();
    this.chain?.setAllowed(ok);
    this.audioOk = ok;
    this.chain?.setPlan(plan);
    // falhou depois de capturar e nem o desvio ligou: o vídeo ficaria mudo
    if (this.chain?.broken()) this.renewVideo();
    return this.video as HTMLVideoElement;
  }

  setAudio(audio: AudioPrefs): void {
    this.audio = audio;
    // só mexe na cadeia se o fluxo atual foi liberado; sem fluxo, a cadeia nasce na abertura
    if (this.audioOk) this.chain?.setPlan(audioPlan(audio));
  }

  async open(url: string, o: OpenOptions): Promise<void> {
    if (!this.video) throw new Error('player não inicializado');
    let v: HTMLVideoElement = this.video;
    const gen = ++this.gen;
    this.teardown();
    this.setState('loading');
    this.url = url;
    const plan = bufferPlan(o.live, o.bufferMs);
    this.bufferTargetSec = plan.playSec;
    this.resumeSec = plan.resumeSec;
    this.started = false;
    let type = streamType(url);
    if (type === 'unknown') {
      // sem extensão: olha o conteúdo (HLS -> MPEG-TS -> nativo)
      type = o.live ? 'ts' : 'file';
      let sniffed = this.sniffed.get(url) ?? null;
      if (!sniffed) {
        this.sniffAbort = typeof AbortController !== 'undefined' ? new AbortController() : null;
        sniffed = await sniffUrl(url, this.sniffAbort);
      }
      if (sniffed) this.sniffed.set(url, sniffed);
      if (gen !== this.gen) return;
      if (sniffed) type = sniffed;
    }
    const startMs = o.startMs && !o.live ? o.startMs : 0;
    const begin = () => {
      if (gen !== this.gen) return;
      if (o.canStart && !o.canStart()) { this.stop(); return; }
      if (startMs) v.currentTime = startMs / 1000;
      void v.play().catch(() => { if (gen === this.gen) this.setState('paused'); });
    };
    if (type === 'hls') {
      const { default: Hls } = (await import('hls.js')) as unknown as {
        default: { new (cfg: object): HlsLike; isSupported(): boolean };
      };
      if (gen !== this.gen) return;
      if (Hls.isSupported()) {
        v = this.gateAudio(true);
        const hls = new Hls({ maxBufferLength: Math.max(2, o.bufferMs / 1000), lowLatencyMode: false });
        this.hls = hls;
        hls.on('hlsManifestParsed', () => {
          begin();
        });
        hls.on('hlsAudioTracksUpdated', () => { if (gen === this.gen) this.ev.emit('tracks', this.tracks()); });
        hls.on('hlsError', (_e: unknown, data: unknown) => {
          const d = data as { fatal?: boolean; details?: string; response?: { code?: number } };
          if (gen === this.gen && d?.fatal) this.fail(d.response?.code ? `HTTP ${d.response.code}` : d.details ?? 'erro HLS');
        });
        hls.attachMedia(v);
        hls.loadSource(url);
        return;
      }
      v = this.gateAudio(sameOriginMedia(url, this.origin()));
      v.src = url; // HLS nativo (Safari)
      begin();
      return;
    }
    if (type === 'ts') {
      const mod = (await import('mpegts.js')) as unknown as {
        default: {
          isSupported(): boolean;
          createPlayer(cfg: object, opts?: object): MpegtsLike;
        };
      };
      if (gen !== this.gen) return;
      const M = mod.default;
      if (M.isSupported()) {
        v = this.gateAudio(true);
        const p = M.createPlayer({ type: 'mpegts', isLive: o.live, url }, { enableWorker: false, liveBufferLatencyChasing: o.live });
        this.ts = p;
        p.on('error', (...a: unknown[]) => {
          if (gen !== this.gen) return;
          // o código HTTP distingue um canal removido de uma queda
          const code = (a[2] as { code?: number } | undefined)?.code;
          this.fail(String(a[1] ?? 'erro MPEG-TS') + (code && code >= 400 ? ` HTTP ${code}` : ''));
        });
        p.attachMediaElement(v);
        p.load();
        if (o.canStart && !o.canStart()) { this.stop(); return; }
        const r = p.play();
        if (r && typeof (r as Promise<void>).catch === 'function') (r as Promise<void>).catch(() => { if (gen === this.gen) this.setState('paused'); });
        return;
      }
    }
    v = this.gateAudio(sameOriginMedia(url, this.origin()));
    v.src = url;
    v.addEventListener('loadedmetadata', begin, { once: true });
    v.load();
  }

  play(): void {
    void this.video?.play().catch(() => undefined);
  }

  pause(): void {
    this.video?.pause();
  }

  stop(): void {
    this.gen++;
    this.teardown();
    this.setState('idle');
  }

  isOpened(): boolean {
    return Boolean(this.hls || this.ts || this.video?.getAttribute?.('src'));
  }

  /** Captura o quadro atual em canvas quando permitido por CORS; senão devolve `null` (usa a capa). */
  captureFrame(): string | null {
    const v = this.video;
    if (!v || v.readyState < 2 || !v.videoWidth || !v.videoHeight) return null;
    let canvas: HTMLCanvasElement | null = null;
    try {
      const maxW = 960;
      const scale = v.videoWidth > maxW ? maxW / v.videoWidth : 1;
      const w = Math.max(1, Math.round(v.videoWidth * scale));
      const h = Math.max(1, Math.round(v.videoHeight * scale));
      canvas = document.createElement('canvas');
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext('2d');
      if (!ctx) return null;
      ctx.drawImage(v, 0, 0, w, h);
      return canvas.toDataURL('image/jpeg', 0.82);
    } catch {
      return null;
    } finally {
      if (canvas) { canvas.width = 0; canvas.height = 0; }
    }
  }

  seekTo(ms: number): void {
    if (this.video) this.video.currentTime = Math.max(0, ms / 1000);
  }

  private bufferedAheadSec(): number | undefined {
    const v = this.video;
    if (!v) return undefined;
    let ahead = 0;
    const b = v.buffered;
    if (!b) return undefined;
    for (let i = 0; i < b.length; i++) {
      if (b.start(i) <= v.currentTime + 0.5 && b.end(i) >= v.currentTime) ahead = b.end(i) - v.currentTime;
    }
    return ahead;
  }

  /** Estimativa por buffered contra o alvo do buffer (sem eventos próprios: só é lida pela tela, com limite de frequência). */
  bufferPercent(): number | null {
    if (this.state !== 'loading' && this.state !== 'buffering') return null;
    const ahead = this.bufferedAheadSec();
    return ahead === undefined ? null : estimateBufferPercent(ahead, this.bufferTargetSec);
  }

  bufferInfo() {
    const aheadSec = this.bufferedAheadSec();
    if (aheadSec === undefined && !this.bufferTargetSec) return null;
    return { aheadSec, targetSec: this.bufferTargetSec, percent: this.bufferPercent() };
  }

  position(): number {
    return this.video ? Math.floor(this.video.currentTime * 1000) : 0;
  }

  duration(): number {
    const d = this.video?.duration ?? 0;
    return Number.isFinite(d) ? Math.floor(d * 1000) : 0;
  }

  videoQuality() {
    const v = this.video;
    const level = this.hls?.currentLevel;
    const hlsLevel = typeof level === 'number' && level >= 0 ? this.hls?.levels?.[level] : undefined;
    const bitrate = hlsLevel?.bitrate;
    const rawCodec = hlsLevel?.videoCodec || hlsLevel?.codecs || '';
    const codec = rawCodec ? this.core.video_codec(rawCodec) || rawCodec : undefined;
    const pq = (v as unknown as { getVideoPlaybackQuality?: () => { droppedVideoFrames?: number; totalVideoFrames?: number }; webkitDroppedFrameCount?: number } | null);
    const q = pq?.getVideoPlaybackQuality?.();
    const droppedFrames = typeof q?.droppedVideoFrames === 'number'
      ? q.droppedVideoFrames
      : typeof pq?.webkitDroppedFrameCount === 'number'
        ? pq.webkitDroppedFrameCount
        : undefined;
    const totalFrames = typeof q?.totalVideoFrames === 'number' ? q.totalVideoFrames : undefined;
    return v && v.videoWidth && v.videoHeight
      ? { width: v.videoWidth, height: v.videoHeight, bitrate, codec, droppedFrames, totalFrames }
      : null;
  }

  /** Lê cues já disponíveis, inclusive futuras, para antecipar legendas. */
  subtitleCues(positionMs: number): import('../core/subtitles').SubtitleCue[] {
    const out: import('../core/subtitles').SubtitleCue[] = [];
    const tracks = this.video?.textTracks;
    if (!tracks) return out;
    for (let i = 0; i < tracks.length; i++) {
      const track = tracks[i];
      if (track.kind !== 'subtitles' && track.kind !== 'captions') continue;
      if (track.mode === 'showing') track.mode = 'hidden';
      if (track.mode !== 'hidden' || !track.cues) continue;
      const cues = track.cues;
      let lo = 0, hi = cues.length;
      while (lo < hi) { const mid = (lo + hi) >>> 1; if (cues[mid].startTime * 1000 < positionMs - 10000) lo = mid + 1; else hi = mid; }
      for (let j = lo; j < cues.length; j++) {
        const cue = cues[j] as VTTCue;
        if (cue.startTime * 1000 > positionMs + 5500) break;
        if (typeof cue.text === 'string') out.push({ text: cue.text, startMs: cue.startTime * 1000, endMs: cue.endTime * 1000 });
      }
    }
    return out;
  }

  tracks(): TrackInfo[] {
    const out: TrackInfo[] = [];
    if (this.hls) {
      this.hls.audioTracks.forEach((t, i) =>
        out.push({ index: i, kind: 'audio', lang: t.lang ?? '', label: t.name || t.lang || `áudio ${i + 1}`, selected: i === this.hls?.audioTrack }),
      );
      this.hls.subtitleTracks.forEach((t, i) =>
        out.push({ index: i, kind: 'subtitle', lang: t.lang ?? '', label: t.name || t.lang || `legenda ${i + 1}`, selected: i === this.hls?.subtitleTrack }),
      );
    }
    if (!this.hls && this.video?.textTracks) for (let i = 0; i < this.video.textTracks.length; i++) {
      const track = this.video.textTracks[i];
      if (track.kind === 'subtitles' || track.kind === 'captions') out.push({ index: i, kind: 'subtitle', lang: track.language, label: track.label || track.language || `legenda ${i + 1}`, selected: track.mode !== 'disabled' });
    }
    return out;
  }

  selectTrack(t: TrackInfo): void {
    if (!this.hls) {
      if (t.kind === 'subtitle' && this.video?.textTracks) for (let i = 0; i < this.video.textTracks.length; i++) this.video.textTracks[i].mode = i === t.index ? 'hidden' : 'disabled';
      return;
    }
    if (t.kind === 'audio') this.hls.audioTrack = t.index;
    else {
      this.hls.subtitleTrack = t.index;
      if (this.video?.textTracks) for (let i = 0; i < this.video.textTracks.length; i++) if (this.video.textTracks[i].mode === 'showing') this.video.textTracks[i].mode = 'hidden';
    }
  }

  setRect(r: Rect): void {
    this.rect = r;
    this.applyRect();
  }

  private applyRect() {
    const v = this.video;
    if (!v) return;
    // coordenadas na resolução base 1920x1080; o contêiner já é escalado por CSS
    const layout = videoLayout(this.core, this.rect, this.aspect);
    const r = layout.rect;
    v.style.left = `${r.x}px`;
    v.style.top = `${r.y}px`;
    v.style.width = `${r.w}px`;
    v.style.height = `${r.h}px`;
    v.style.objectFit = layout.object_fit;
  }

  setAspect(mode: AspectMode): void {
    this.aspect = mode;
    this.applyRect();
  }

  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void {
    this.ev.on(ev, cb);
  }

  private origin(): string {
    return typeof location !== 'undefined' && location.origin ? location.origin : '';
  }

  destroy(): void {
    this.teardown();
    this.chain?.destroy();
    this.chain = null;
    this.video?.remove();
    this.video = null;
  }
}
