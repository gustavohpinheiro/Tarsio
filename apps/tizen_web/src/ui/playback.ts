/** Controle de reprodução: liga o adaptador de player ao núcleo (progresso, prévia, tela cheia). */

import type { Core } from '../core/engine';
import type { Net } from '../core/net';
import type { PlayerPort } from '../core/effects';
import { FULLSCREEN, type AspectMode, type PlayerAdapter, type PlayerState, type Rect, type TrackInfo } from '../player/adapter';
import type { PlayRequest } from '../types';

export interface PlaybackDeps {
  core: Core;
  net: Net;
  adapter: PlayerAdapter;
  /** Converte retângulo da resolução base para a tela (escala do #stage). */
  toScreen: (r: Rect) => Rect;
  nowSec: () => number;
  onProgressSaved: () => void;
}

export class PlaybackController implements PlayerPort {
  state: PlayerState = 'idle';
  lastError = '';
  currentId: string | null = null;
  currentUrl: string | null = null;
  live = true;
  private lastSave = 0;
  private listeners: (() => void)[] = [];
  aspect: AspectMode = 'auto';
  /** URL de catch-up a usar no próximo `play` (substitui a URL ao vivo). */
  overrideNext: string | null = null;
  private catchup = false;

  constructor(private readonly d: PlaybackDeps) {
    d.adapter.on('state', (s) => {
      this.state = s;
      this.notify();
    });
    d.adapter.on('error', (m) => {
      this.lastError = m;
      this.notify();
    });
    d.adapter.on('time', (pos, dur) => this.onTime(pos, dur));
    d.adapter.on('tracks', () => this.notify());
  }

  onChange(cb: () => void): void {
    this.listeners.push(cb);
  }

  private notify() {
    for (const l of this.listeners) l();
  }

  get adapter(): PlayerAdapter {
    return this.d.adapter;
  }

  private onTime(posMs: number, durMs: number) {
    if (this.live || this.catchup || !this.currentId || durMs <= 0) {
      this.notify();
      return;
    }
    const now = this.d.nowSec();
    // salva o progresso a cada ~10 s de reprodução
    if (now - this.lastSave >= 10) {
      this.lastSave = now;
      this.saveProgress(posMs, durMs);
    }
    this.notify();
  }

  saveProgress(posMs?: number, durMs?: number): void {
    if (this.live || this.catchup || !this.currentId) return;
    const pos = (posMs ?? this.d.adapter.position()) / 1000;
    const dur = (durMs ?? this.d.adapter.duration()) / 1000;
    if (dur <= 0) return;
    this.d.core.raw.set_progress(this.currentId, pos, dur, this.d.nowSec());
    this.d.onProgressSaved();
  }

  private async open(id: string, req: PlayRequest, rect: Rect, live: boolean, startMs: number): Promise<void> {
    const snap = this.d.core.snapshot();
    const ua = req.headers['User-Agent'];
    const url = this.d.net.playbackUrl(req.url, ua);
    this.currentId = id;
    this.currentUrl = req.url;
    this.live = live;
    this.lastError = '';
    this.lastSave = this.d.nowSec();
    this.d.adapter.setRect(this.d.toScreen(rect));
    try {
      await this.d.adapter.open(url, {
        live,
        bufferMs: snap.settings.buffer_ms,
        startMs,
        headers: req.headers,
        audioPassthrough: snap.settings.audio_passthrough,
      });
      this.d.adapter.setAspect(this.aspect);
    } catch (e) {
      this.lastError = e instanceof Error ? e.message : String(e);
      this.state = 'error';
      this.notify();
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
    if (this.currentUrl === url && (this.state === 'playing' || this.state === 'buffering' || this.state === 'loading')) {
      this.currentId = id;
      this.live = live;
      this.d.adapter.setRect(this.d.toScreen(FULLSCREEN));
      this.notify();
      return;
    }
    this.saveProgress();
    const it = this.d.core.item(id);
    const startMs = !live && it?.pos ? it.pos * 1000 : 0;
    void this.open(id, { url, headers }, FULLSCREEN, live, startMs);
  }

  /** Efeito `stop` do núcleo. */
  stop(_session: number): void {
    this.saveProgress();
    this.stopAll();
  }

  stopAll(): void {
    this.d.adapter.stop();
    this.currentId = null;
    this.currentUrl = null;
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
    void this.open(itemId, req, rect, true, 0);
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

  tracks(): TrackInfo[] {
    return this.d.adapter.tracks();
  }
}
