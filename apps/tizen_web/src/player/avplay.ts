/** Reprodutor nativo da TV Samsung (`webapis.avplay`). O vídeo é desenhado numa camada atrás da página. */

import {
  Emitter,
  codecName,
  automaticVideoRect,
  parsePixelAspect,
  aspectRect,
  type AspectMode,
  type OpenOptions,
  type PlayerAdapter,
  type PlayerEvents,
  type PlayerState,
  type Rect,
  type TrackInfo,
  type VideoQuality,
} from './adapter';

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

const ASPECT: Record<AspectMode, string> = {
  auto: 'PLAYER_DISPLAY_MODE_LETTER_BOX',
  '16:9': 'PLAYER_DISPLAY_MODE_LETTER_BOX',
  '4:3': 'PLAYER_DISPLAY_MODE_LETTER_BOX',
  '21:9': 'PLAYER_DISPLAY_MODE_LETTER_BOX',
  zoom: 'PLAYER_DISPLAY_MODE_AUTO_ASPECT_RATIO',
  fill: 'PLAYER_DISPLAY_MODE_FULL_SCREEN',
};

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
  readonly name = 'avplay';
  private ev = new Emitter();
  private state: PlayerState = 'idle';
  private rect: Rect = { x: 0, y: 0, w: 1920, h: 1080 };
  private aspect: AspectMode = 'auto';
  private aspectSignature = '';
  private cached: TrackInfo[] = [];
  private opened = false;
  private generation = 0;
  private quality: (VideoQuality & { sar: number | null }) | null = null;
  private qualityCheckedAt = -Infinity;
  private bufferingPercent: number | null = null;

  constructor(private readonly api: AvPlayApi) {}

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
    this.close();
    const generation = ++this.generation;
    const current = () => generation === this.generation;
    const a = this.api;
    return new Promise<void>((resolve, reject) => {
      try {
        a.open(url);
        this.opened = true;
        const ua = o.headers?.['User-Agent'];
        if (ua) a.setStreamingProperty('USER_AGENT', ua);
        const sec = Math.max(1, Math.round(o.bufferMs / 1000));
        a.setBufferingParam('PLAYER_BUFFER_FOR_PLAY', 'PLAYER_BUFFER_SIZE_IN_SECOND', sec);
        a.setBufferingParam('PLAYER_BUFFER_FOR_RESUME', 'PLAYER_BUFFER_SIZE_IN_SECOND', sec);
        a.setTimeoutForBuffer?.(o.bufferTimeoutSec ?? 20);
        a.setListener({
          onbufferingstart: () => { if (current()) { this.bufferingPercent = null; this.setState('buffering'); } },
          onbufferingprogress: (percent) => { if (current() && Number.isFinite(percent)) this.bufferingPercent = Math.max(0, Math.min(100, percent)); },
          onbufferingcomplete: () => { if (current()) { this.bufferingPercent = null; this.setState('playing'); } },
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
              if (o.startMs && !o.live) a.seekTo(o.startMs);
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
        this.setState('error');
        reject(e instanceof Error ? e : new Error(String(e)));
      }
    });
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
    try {
      this.api.play();
      this.setState('playing');
    } catch {
      /* estado inválido */
    }
  }

  pause(): void {
    try {
      this.api.pause();
      this.setState('paused');
    } catch {
      /* estado inválido */
    }
  }

  stop(): void {
    this.close();
  }

  private close(): void {
    this.generation++;
    this.bufferingPercent = null;
    if (!this.opened) return;
    this.opened = false;
    this.quality = null;
    this.qualityCheckedAt = -Infinity;
    this.aspectSignature = '';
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
      const hdr = Object.keys(info).some(key => {
        const value = info[key];
        if (/^hdr$/i.test(key) && (value === true || value === 1 || /^(true|1|hdr)$/i.test(String(value)))) return true;
        return /HDR10|HLG|SMPTE.?2084|ARIB.?STD.?B67/i.test(String(value));
      });
      const bitrate = Number(info.Bitrate || info.bitrate || info.bit_rate || 0);
      return { width, height, bitrate: Number.isFinite(bitrate) && bitrate > 0 ? bitrate : undefined, sar: parsePixelAspect(info.SAR ?? info.sar ?? info.PixelAspectRatio ?? info.pixel_aspect_ratio), codec: codecName(String(info.fourCC || info.fourcc || info.codec || '')), hdr };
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
    const r = this.aspect === 'auto' && q ? automaticVideoRect(this.rect, q.width, q.height, q.sar) : aspectRect(this.rect, this.aspect);
    // Samsung documenta a área seguida do método e o estado READY após prepareAsync:
    // https://developer.samsung.com/smarttv/develop/guides/multimedia/media-playback/using-avplay.html
    this.api.setDisplayRect(r.x, r.y, r.w, r.h);
    const whole = r.x === this.rect.x && r.y === this.rect.y && r.w === this.rect.w && r.h === this.rect.h;
    const method = this.aspect === 'auto' ? (whole ? 'PLAYER_DISPLAY_MODE_LETTER_BOX' : 'PLAYER_DISPLAY_MODE_FULL_SCREEN')
      : this.aspect === 'zoom' ? ASPECT.zoom : 'PLAYER_DISPLAY_MODE_FULL_SCREEN';
    this.api.setDisplayMethod(method);
    this.aspectSignature = q ? `${q.width}:${q.height}:${q.sar}` : '';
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

