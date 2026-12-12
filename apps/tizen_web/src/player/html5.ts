/** Reprodutor para navegador (desenvolvimento/testes): <video> + hls.js + mpegts.js. */

import {
  Emitter,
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

export class Html5Adapter implements PlayerAdapter {
  readonly name = 'html5';
  private ev = new Emitter();
  private video: HTMLVideoElement | null = null;
  private hls: HlsLike | null = null;
  private ts: MpegtsLike | null = null;
  private state: PlayerState = 'idle';
  private rect: Rect = { x: 0, y: 0, w: 1920, h: 1080 };

  init(host: HTMLElement): void {
    const v = document.createElement('video');
    v.className = 'html5-video';
    v.setAttribute('playsinline', '');
    v.style.position = 'absolute';
    v.style.background = '#000';
    host.appendChild(v);
    this.video = v;
    this.applyRect();
    v.addEventListener('playing', () => this.setState('playing'));
    v.addEventListener('pause', () => {
      if (!v.ended) this.setState('paused');
    });
    v.addEventListener('waiting', () => this.setState('buffering'));
    v.addEventListener('ended', () => this.setState('ended'));
    v.addEventListener('timeupdate', () =>
      this.ev.emit('time', Math.floor(v.currentTime * 1000), this.duration()),
    );
    v.addEventListener('error', () => {
      this.setState('error');
      this.ev.emit('error', v.error ? `erro de mídia ${v.error.code}` : 'erro de mídia');
    });
  }

  private setState(s: PlayerState) {
    if (this.state !== s) {
      this.state = s;
      this.ev.emit('state', s);
    }
  }

  private teardown() {
    this.hls?.destroy();
    this.hls = null;
    this.ts?.destroy();
    this.ts = null;
    if (this.video) {
      this.video.removeAttribute('src');
      this.video.load();
    }
  }

  async open(url: string, o: OpenOptions): Promise<void> {
    const v = this.video;
    if (!v) throw new Error('player não inicializado');
    this.teardown();
    this.setState('loading');
    const type = streamType(url);
    const startMs = o.startMs && !o.live ? o.startMs : 0;
    const begin = () => {
      if (startMs) v.currentTime = startMs / 1000;
      void v.play().catch(() => this.setState('paused'));
    };
    if (type === 'hls') {
      const { default: Hls } = (await import('hls.js')) as unknown as {
        default: { new (cfg: object): HlsLike; isSupported(): boolean };
      };
      if (Hls.isSupported()) {
        const hls = new Hls({ maxBufferLength: Math.max(2, o.bufferMs / 1000), lowLatencyMode: false });
        this.hls = hls;
        hls.on('hlsManifestParsed', () => {
          begin();
        });
        hls.on('hlsAudioTracksUpdated', () => this.ev.emit('tracks', this.tracks()));
        hls.on('hlsError', (_e: unknown, data: unknown) => {
          const d = data as { fatal?: boolean; details?: string };
          if (d?.fatal) {
            this.setState('error');
            this.ev.emit('error', d.details ?? 'erro HLS');
          }
        });
        hls.attachMedia(v);
        hls.loadSource(url);
        return;
      }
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
      const M = mod.default;
      if (M.isSupported()) {
        const p = M.createPlayer({ type: 'mpegts', isLive: o.live, url }, { enableWorker: false, liveBufferLatencyChasing: o.live });
        this.ts = p;
        p.on('error', (...a: unknown[]) => {
          this.setState('error');
          this.ev.emit('error', String(a[1] ?? 'erro MPEG-TS'));
        });
        p.attachMediaElement(v);
        p.load();
        const r = p.play();
        if (r && typeof (r as Promise<void>).catch === 'function') (r as Promise<void>).catch(() => this.setState('paused'));
        return;
      }
    }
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
    this.teardown();
    this.setState('idle');
  }

  seekTo(ms: number): void {
    if (this.video) this.video.currentTime = Math.max(0, ms / 1000);
  }

  position(): number {
    return this.video ? Math.floor(this.video.currentTime * 1000) : 0;
  }

  duration(): number {
    const d = this.video?.duration ?? 0;
    return Number.isFinite(d) ? Math.floor(d * 1000) : 0;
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
    return out;
  }

  selectTrack(t: TrackInfo): void {
    if (!this.hls) return;
    if (t.kind === 'audio') this.hls.audioTrack = t.index;
    else this.hls.subtitleTrack = t.index;
  }

  setRect(r: Rect): void {
    this.rect = r;
    this.applyRect();
  }

  private applyRect() {
    const v = this.video;
    if (!v) return;
    // coordenadas na resolução base 1920x1080; o contêiner já é escalado por CSS
    v.style.left = `${this.rect.x}px`;
    v.style.top = `${this.rect.y}px`;
    v.style.width = `${this.rect.w}px`;
    v.style.height = `${this.rect.h}px`;
  }

  setAspect(mode: AspectMode): void {
    if (!this.video) return;
    this.video.style.objectFit = mode === 'fill' ? 'fill' : mode === 'auto' ? 'contain' : 'contain';
  }

  on<K extends keyof PlayerEvents>(ev: K, cb: PlayerEvents[K]): void {
    this.ev.on(ev, cb);
  }

  destroy(): void {
    this.teardown();
    this.video?.remove();
    this.video = null;
  }
}
