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
  live: boolean;
  /** Buffer inicial desejado (ms). */
  bufferMs: number;
  bufferTimeoutSec?: number;
  /** Posição inicial (ms) para retomar VOD. */
  startMs?: number;
  headers?: Record<string, string>;
  audioPassthrough?: boolean;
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
}

export interface PlayerAdapter {
  readonly name: string;
  /** Prepara o reprodutor dentro do elemento hospedeiro. */
  init(host: HTMLElement): void;
  open(url: string, opts: OpenOptions): Promise<void>;
  play(): void;
  pause(): void;
  stop(): void;
  seekTo(ms: number): void;
  /** Posição e duração atuais (ms). */
  position(): number;
  duration(): number;
  /** Percentual informado pelo AVPlay durante buffer, quando disponível. */
  bufferPercent?(): number | null;
  tracks(): TrackInfo[];
  subtitleCues?(positionMs: number): import('../core/subtitles').SubtitleCue[];
  videoQuality?(): VideoQuality | null;
  selectTrack(track: TrackInfo): void;
  /** Define o retângulo de vídeo na tela (coordenadas da resolução base 1920x1080). */
  setRect(r: Rect): void;
  setAspect(mode: AspectMode): void;
  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void;
  destroy(): void;
}

export type AspectMode = 'auto' | '16:9' | '4:3' | '21:9' | 'zoom' | 'fill';

export const FULLSCREEN: Rect = { x: 0, y: 0, w: 1920, h: 1080 };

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

/** Retângulo centralizado para uma proporção forçada, em coordenadas do adaptador. */
export function aspectRect(r: Rect, mode: AspectMode): Rect {
  const ratio = mode === '16:9' ? 16 / 9 : mode === '4:3' ? 4 / 3 : mode === '21:9' ? 2.39 : 0;
  if (!ratio) return { ...r };
  const w = Math.round(Math.min(r.w, r.h * ratio));
  const h = Math.round(Math.min(r.h, r.w / ratio));
  return { x: Math.round(r.x + (r.w - w) / 2), y: Math.round(r.y + (r.h - h) / 2), w, h };
}

export interface VideoQuality { width: number; height: number; hdr?: boolean; codec?: string; bitrate?: number }
export function classifyQuality(q: VideoQuality | null): string | null {
  if (!q || !q.width || !q.height) return null;
  if (q.width >= 3800 || q.height >= 2000) return '4K';
  if (q.width >= 1900 || q.height >= 1000) return 'FULL HD';
  if (q.width >= 1200 || q.height >= 700) return 'HD';
  return 'SD';
}
export function codecName(s: string): string {
  if (/hevc|hvc1|hev1|h\.?265/i.test(s)) return 'HEVC';
  if (/avc|h\.?264/i.test(s)) return 'H.264';
  return '';
}

/** Letterbox centralizado; SAR converte pixels codificados em pixels de exibição. */
export function letterboxRect(r: Rect, width: number, height: number, sar = 1): Rect {
  if (!(width > 0 && height > 0 && sar > 0)) return { ...r };
  const ratio = width * sar / height;
  const w = Math.round(Math.min(r.w, r.h * ratio));
  const h = Math.round(Math.min(r.h, r.w / ratio));
  return { x: Math.round(r.x + (r.w - w) / 2), y: Math.round(r.y + (r.h - h) / 2), w, h };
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

/** Sem SAR, formatos comumente anamórficos dependem do letterbox do firmware. */
export function automaticVideoRect(r: Rect, width: number, height: number, sar: number | null): Rect {
  if (!(width > 0 && height > 0)) return { ...r };
  const sdAnamorphic = height <= 576 && [720, 704, 544, 528, 480, 352].includes(width);
  const hdvAnamorphic = height === 1080 && [1440, 960, 1280].includes(width);
  if (sar === null && (sdAnamorphic || hdvAnamorphic)) return { ...r };
  return letterboxRect(r, width, height, sar ?? 1);
}
