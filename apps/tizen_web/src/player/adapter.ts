// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Contrato dos reprodutores (AVPlay na TV; HTML5 + hls.js/mpegts.js no navegador). */

export interface TrackInfo {
  /** Índice global usado por `selectTrack`. */
  index: number;
  kind: 'audio' | 'subtitle' | 'video';
  lang: string;
  label: string;
  selected?: boolean;
}

export type PlayerState = 'idle' | 'loading' | 'buffering' | 'playing' | 'paused' | 'ended' | 'error';

export interface OpenOptions {
  canStart?: () => boolean;
  live: boolean;
  /** Buffer inicial desejado (ms). */
  bufferMs: number;
  bufferTimeoutSec?: number;
  /** Posição inicial (ms) para retomar VOD. */
  startMs?: number;
  /** Reabre preparado e posicionado sem iniciar a reprodução (AVPlay ao voltar de minimizado). */
  startPaused?: boolean;
  headers?: Record<string, string>;
  audioPassthrough?: boolean;
  swAudioDecoder?: boolean;
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface PlayerEvents {
  state: (s: PlayerState) => void;
  error: (message: string) => void;
  time: (positionMs: number, durationMs: number) => void;
  tracks: (tracks: TrackInfo[]) => void;
  subtitle: (cue: import('../core/subtitles').SubtitleCue) => void;
  frame: (url: string) => void;
  /** Primeiro quadro visível do vídeo já desenhado (momento de ocultar "Conectando…"). */
  firstFrame: () => void;
  /** O aparelho não conseguiu aplicar o filtro de imagem; `broken` = a reprodução parou e precisa reabrir. */
  filterOff: (broken: boolean) => void;
}

export interface PlayerAdapter {
  readonly name: string;
  /** Prepara o reprodutor dentro do elemento hospedeiro. */
  init(host: HTMLElement): void;
  open(url: string, opts: OpenOptions): Promise<void>;
  play(): void;
  pause(): void;
  /** `immediate`: parada nativa na hora (mudança de acesso), sem o adiamento do AVPlay. */
  stop(immediate?: boolean): void;
  /** Indica se há mídia aberta/preparada no adaptador (false após close/teardown). */
  isOpened?(): boolean;
  /** Suspende ao ir para segundo plano: fecha o fluxo mantendo eventual quadro capturado pelo casco. */
  suspend?(): void;
  /** Captura o último quadro exibido como URL de imagem (`data:image/...`), se a plataforma permitir. */
  captureFrame?(): string | null;
  /** Lê quadro capturado de forma assíncrona pelo casco nativo (Android PixelCopy). */
  lastFrame?(): string | null;
  seekTo(ms: number): void;
  /** Posição e duração atuais (ms). */
  position(): number;
  duration(): number;
  /** Percentual informado pelo AVPlay durante buffer, quando disponível. */
  bufferPercent?(): number | null;
  /** Estado atual do buffer (segundos à frente e alvo configurado), quando disponível. */
  bufferInfo?(): { aheadSec?: number; targetSec?: number; percent?: number | null } | null;
  /** Fala de legenda ativa em tempo real no adaptador nativo (Android Media3). */
  liveSubtitleAt?(effectivePositionMs: number): string;
  tracks(): TrackInfo[];
  subtitleCues?(positionMs: number): import('../core/subtitles').SubtitleCue[];
  videoQuality?(): VideoQuality | null;
  selectTrack(track: TrackInfo): void;
  /** Define o retângulo de vídeo na tela (coordenadas da resolução base 1920x1080). */
  setRect(r: Rect): void;
  setAspect(mode: AspectMode): void;
  /** Filtros que este reprodutor aplica de verdade (ausente = nenhum). */
  videoFilters?(): import('../core/video-filter').VideoFilter[];
  /** `true` = só vale reabrindo o fluxo; com `keepStream` aplica o que der sem reabrir. */
  setVideoFilter?(filter: import('../core/video-filter').VideoFilter, keepStream?: boolean): boolean;
  setVideoPosition?(mode: import('./avplay').AvplayPositionMode): void;
  /** Segura a tela acordada sem vídeo tocando (espera de reconexão); `false` volta ao comportamento normal. */
  keepAwake?(on: boolean): void;
  /** Quem processa o áudio: Web Audio (`web`), o casco Android (`native`), só a TV (`tv`, AVPlay) ou ninguém (`none`). */
  readonly audioSupport: import('../core/audio').AudioSupport;
  /** Normalização, equalizador e amplificador; vale na hora, sem reiniciar o vídeo. */
  setAudio?(audio: import('../core/audio').AudioPrefs): void;
  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void;
  destroy(): void;
}

export type AspectMode = 'auto' | '16:9' | '4:3' | '21:9' | 'zoom' | 'fill';

export const FULLSCREEN: Rect = { x: 0, y: 0, w: 1920, h: 1080 };

/** Reprodutores que desenham o vídeo numa camada nativa ATRÁS da página (AVPlay e a SurfaceView do Android). */
export function isNativeVideo(adapterName: string): boolean {
  return adapterName === 'avplay' || adapterName === 'android';
}

/** Despachante de eventos simples reaproveitado pelos adaptadores. */
export class Emitter {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  private l: Record<string, ((...a: any[]) => void)[]> = {};

  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void {
    (this.l[ev] ??= []).push(cb as (...a: unknown[]) => void);
  }

  emit<K extends keyof PlayerEvents>(ev: K, ...args: Parameters<PlayerEvents[K]>): void {
    const list = this.l[ev];
    if (list) for (const cb of list) cb(...args);
  }
}

/** Extensões de contêiner tocadas direto pelo `<video>`. */
const FILE_EXT = /\.(mp4|m4v|mkv|avi|mov|webm|mp3|aac|m4a|ogg|flv|wmv)$/;

export type StreamType = 'hls' | 'ts' | 'file' | 'unknown';

/**
 * Escolhe o tipo de fluxo pela URL (usado pelo adaptador HTML5). `unknown` = sem extensão
 * reconhecível: o adaptador identifica pelo conteúdo (HLS, depois MPEG-TS, depois nativo).
 */
export function streamType(url: string): StreamType {
  // em DEV a URL passa pelo proxy: o tipo vem da URL original no parâmetro `url`
  const proxied = /\/__proxy\?(?:.*&)?url=([^&]+)/.exec(url);
  if (proxied) return streamType(decodeURIComponent(proxied[1]));
  const [path, query = ''] = url.split('#')[0].split('?');
  const p = path.toLowerCase();
  if (p.endsWith('.m3u8') || p.includes('/hls/') || /(^|&)(output|type|extension|format)=m3u8/i.test(query)) return 'hls';
  if (p.endsWith('.ts') || p.endsWith('.m2ts') || /(^|&)(output|type|extension|format)=(ts|mpegts)(&|$)/i.test(query)) return 'ts';
  // Xtream: /live/usuario/senha/id sem extensão = MPEG-TS
  if (/\/live\/[^/]+\/[^/]+\/[^/.]+$/.test(p)) return 'ts';
  if (FILE_EXT.test(p)) return 'file';
  const last = p.slice(p.lastIndexOf('/') + 1);
  return last.includes('.') ? 'file' : 'unknown';
}

/** Identifica o fluxo pelos primeiros bytes: HLS (#EXTM3U), MPEG-TS (0x47 a cada 188 B) ou arquivo. */
export function sniffBytes(b: Uint8Array): 'hls' | 'ts' | 'file' {
  let i = 0;
  if (b.length >= 3 && b[0] === 0xef && b[1] === 0xbb && b[2] === 0xbf) i = 3; // BOM
  while (i < b.length && (b[i] === 0x20 || b[i] === 0x0a || b[i] === 0x0d || b[i] === 0x09)) i++;
  const tag = '#EXTM3U';
  let hls = b.length - i >= tag.length;
  for (let k = 0; hls && k < tag.length; k++) if (b[i + k] !== tag.charCodeAt(k)) hls = false;
  if (hls) return 'hls';
  if (b.length > 0 && b[0] === 0x47 && (b.length <= 188 || b[188] === 0x47)) return 'ts';
  return 'file';
}

export interface VideoQuality { width: number; height: number; hdr?: boolean; codec?: string; bitrate?: number; droppedFrames?: number; totalFrames?: number }

export type VideoRules = Pick<import('../types').EngineApi, 'video_resolution' | 'video_codec' | 'video_hdr' | 'video_layout'>;
export function videoLayout(core: VideoRules, r: Rect, mode: AspectMode, width = 0, height = 0, sar: number | null = null, automatic = false): { rect: Rect; avplay_method: string; object_fit: string } {
  return JSON.parse(core.video_layout(JSON.stringify(r), mode, width, height, sar, automatic));
}

export function parsePixelAspect(value: unknown): number | null {
  if (typeof value === 'number') return Number.isFinite(value) && value > 0 ? value : null;
  if (typeof value === 'string') {
    const pair = /^(\d+(?:\.\d+)?)\s*[:/]\s*(\d+(?:\.\d+)?)$/.exec(value);
    if (pair && Number(pair[1]) > 0 && Number(pair[2]) > 0) return Number(pair[1]) / Number(pair[2]);
    const n = Number(value); if (Number.isFinite(n) && n > 0) return n;
  }
  return null;
}
export function pixelAspect(value: unknown): number { return parsePixelAspect(value) ?? 1; }

