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
  tracks(): TrackInfo[];
  selectTrack(track: TrackInfo): void;
  /** Define o retângulo de vídeo na tela (coordenadas da resolução base 1920x1080). */
  setRect(r: Rect): void;
  setAspect(mode: AspectMode): void;
  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void;
  destroy(): void;
}

export type AspectMode = 'auto' | '16:9' | '4:3' | 'fill';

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

/** Escolhe o tipo de fluxo pela URL (usado pelo adaptador HTML5). */
export function streamType(url: string): 'hls' | 'ts' | 'file' {
  // em DEV a URL passa pelo proxy: o tipo vem da URL original no parâmetro `url`
  const proxied = /\/__proxy\?(?:.*&)?url=([^&]+)/.exec(url);
  if (proxied) return streamType(decodeURIComponent(proxied[1]));
  const path = url.split(/[?#]/)[0].toLowerCase();
  if (path.endsWith('.m3u8') || path.includes('/hls/')) return 'hls';
  if (path.endsWith('.ts') || /\/live\/[^/]+\/[^/]+\/\d+$/.test(path)) return 'ts';
  return 'file';
}
