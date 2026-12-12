/** Reprodutor nativo da TV Samsung (`webapis.avplay`). O vídeo é desenhado numa camada atrás da página. */

import {
  Emitter,
  type AspectMode,
  type OpenOptions,
  type PlayerAdapter,
  type PlayerEvents,
  type PlayerState,
  type Rect,
  type TrackInfo,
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
  getCurrentStreamInfo?(): { index: number; type: string }[];
  setSelectTrack(type: string, index: number): void;
  setStreamingProperty(prop: string, value: string): void;
  setBufferingParam(option: string, unit: string, amount: number): void;
  setTimeoutForBuffer?(sec: number): void;
  setSilentSubtitle?(silent: boolean): void;
}

const ASPECT: Record<AspectMode, string> = {
  auto: 'PLAYER_DISPLAY_MODE_AUTO_ASPECT_RATIO',
  '16:9': 'PLAYER_DISPLAY_MODE_LETTER_BOX',
  '4:3': 'PLAYER_DISPLAY_MODE_ASPECT_RATIO_4_3',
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
  private cached: TrackInfo[] = [];
  private opened = false;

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
        a.setTimeoutForBuffer?.(20);
        a.setListener({
          onbufferingstart: () => this.setState('buffering'),
          onbufferingcomplete: () => this.setState('playing'),
          oncurrentplaytime: (ms) => this.ev.emit('time', ms, this.safeDuration()),
          onstreamcompleted: () => {
            this.setState('ended');
          },
          onerror: (t) => {
            this.setState('error');
            this.ev.emit('error', String(t));
          },
          onevent: () => undefined,
        });
        a.setDisplayRect(this.rect.x, this.rect.y, this.rect.w, this.rect.h);
        this.setState('loading');
        a.prepareAsync(
          () => {
            try {
              this.cached = this.readTracks();
              this.ev.emit('tracks', this.cached);
              if (o.startMs && !o.live) a.seekTo(o.startMs);
              a.play();
              this.setState('playing');
              resolve();
            } catch (e) {
              this.setState('error');
              reject(e);
            }
          },
          (e) => {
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
    for (const t of this.api.getTotalTrackInfo()) {
      const kind = t.type === 'AUDIO' ? 'audio' : t.type === 'TEXT' ? 'subtitle' : t.type === 'VIDEO' ? 'video' : null;
      if (!kind || kind === 'video') continue;
      const lang = parseLang(t.extra_info);
      out.push({ index: t.index, kind, lang, label: lang || `${kind} ${t.index + 1}` });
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
    if (!this.opened) return;
    this.opened = false;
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

  tracks(): TrackInfo[] {
    return this.cached;
  }

  selectTrack(t: TrackInfo): void {
    try {
      this.api.setSelectTrack(t.kind === 'audio' ? 'AUDIO' : 'TEXT', t.index);
      if (t.kind === 'subtitle') this.api.setSilentSubtitle?.(false);
      this.cached = this.cached.map((x) => (x.kind === t.kind ? { ...x, selected: x.index === t.index } : x));
    } catch {
      /* faixa indisponível */
    }
  }

  setRect(r: Rect): void {
    this.rect = r;
    try {
      if (this.opened) this.api.setDisplayRect(r.x, r.y, r.w, r.h);
    } catch {
      /* ainda não preparado */
    }
  }

  setAspect(mode: AspectMode): void {
    try {
      this.api.setDisplayMethod(ASPECT[mode]);
    } catch {
      /* ignorado */
    }
  }

  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void {
    this.ev.on(ev, cb);
  }

  destroy(): void {
    this.close();
  }
}
