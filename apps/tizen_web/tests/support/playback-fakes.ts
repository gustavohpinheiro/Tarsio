// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Falsos fiéis para os testes de recuperação: AVPlay com os estados nativos e o controlador com núcleo real. */

import { vi } from 'vitest';
import { createRequire } from 'node:module';
import { PlaybackController, type PlaybackDeps } from '../../src/ui/playback';
import { ResumeStore } from '../../src/core/resume';
import { MemoryKV, Store } from '../../src/core/storage';
import type { AvPlayApi } from '../../src/player/avplay';

const { Engine } = createRequire(import.meta.url)('../wasm-node/iptv_wasm.js');
export const wasmCore = new Engine();

/** NONE -> open -> IDLE -> prepareAsync -> READY -> play -> PLAYING; `open` fora de NONE lança. */
export class FakeAvPlay {
  state: 'NONE' | 'IDLE' | 'READY' | 'PLAYING' | 'PAUSED' = 'NONE';
  /** Servidor no ar? Fora do ar, `prepareAsync` falha. */
  up = true;
  /** Quantas vezes `close()` ainda vai falhar. */
  closeFailures = 0;
  /** Quantas vezes a configuração depois do `open` ainda vai lançar. */
  configFailures = 0;
  opens = 0;
  timeMs = 0;
  durationMs = 3_600_000;
  seeks: number[] = [];
  listener: { oncurrentplaytime?: (ms: number) => void; onerror?: (e: string) => void; onstreamcompleted?: () => void } = {};

  open(): void {
    if (this.state !== 'NONE') throw new Error('InvalidStateError');
    this.state = 'IDLE'; this.opens++; this.timeMs = 0;
  }
  close(): void {
    if (this.closeFailures > 0) { this.closeFailures--; throw new Error('UnknownError'); }
    this.state = 'NONE';
  }
  stop(): void { if (this.state === 'PLAYING' || this.state === 'PAUSED' || this.state === 'READY') this.state = 'IDLE'; }
  prepareAsync(ok: () => void, fail: (e: unknown) => void): void {
    setTimeout(() => {
      if (this.state !== 'IDLE') return;
      if (this.up) { this.state = 'READY'; ok(); } else fail('PLAYER_ERROR_CONNECTION_FAILED');
    }, 50);
  }
  play(): void { if (this.state !== 'READY' && this.state !== 'PAUSED' && this.state !== 'PLAYING') throw new Error('InvalidStateError'); this.state = 'PLAYING'; }
  pause(): void { this.state = 'PAUSED'; }
  seekTo(ms: number): void { this.seeks.push(ms); this.timeMs = ms; }
  getCurrentTime(): number { return this.state === 'NONE' || this.state === 'IDLE' ? 0 : this.timeMs; }
  getDuration(): number { return this.state === 'NONE' || this.state === 'IDLE' ? 0 : this.durationMs; }
  getState(): string { return this.state; }
  setListener(l: FakeAvPlay['listener']): void { this.listener = l; }
  setBufferingParam(): void {
    if (this.configFailures > 0) { this.configFailures--; throw new Error('InvalidAccessError'); }
  }
  setStreamingProperty(): void {}
  setDisplayRect(): void {}
  setDisplayMethod(): void {}
  setSelectTrack(): void {}
  getTotalTrackInfo(): [] { return []; }
  api(): AvPlayApi { return this as unknown as AvPlayApi; }
}

export type Events = Record<string, (...args: any[]) => void>;

/** Reprodutor genérico: cada `open` segue o "servidor" do momento. */
export function fakeAdapter(server: { error: string | null }, name = 'fake') {
  const events: Events = {};
  const a = {
    name, events, pos: 0, dur: 0, live: 0, maxLive: 0,
    opened: [] as { url: string; startMs: number }[],
    on: (k: string, cb: (...args: any[]) => void) => { events[k] = cb; },
    setAspect: vi.fn(), setRect: vi.fn(), play: vi.fn(), pause: vi.fn(),
    seekTo: vi.fn((ms: number) => { a.pos = ms; }),
    position: () => a.pos, duration: () => a.dur,
    stop: vi.fn(() => { a.live = 0; a.pos = 0; a.dur = 0; }),
    open: vi.fn(async (url: string, o: { startMs?: number }) => {
      // o adaptador real fecha o anterior antes de abrir
      a.live = 0; a.pos = 0; a.dur = 0;
      a.opened.push({ url, startMs: o.startMs ?? 0 });
      a.live++; a.maxLive = Math.max(a.maxLive, a.live);
      events.state?.('loading');
      if (server.error) { a.live = 0; events.state?.('error'); events.error?.(server.error); return; }
      a.pos = o.startMs ?? 0;
      events.state?.('playing');
    }),
    /** A reprodução anda até `ms`. */
    time(ms: number, dur = 3_600_000) { a.pos = ms; a.dur = dur; events.time?.(ms, dur); },
    /** A conexão cai. */
    drop(message = 'network') { a.pos = 0; a.dur = 0; events.state?.('error'); events.error?.(message); },
  };
  return a;
}

export function makeController(adapter: unknown, options: { live?: boolean; item?: Record<string, unknown> | null; kv?: MemoryKV; raw?: Record<string, unknown> } = {}) {
  const live = !!options.live;
  const resume = new ResumeStore(new Store(options.kv ?? new MemoryKV()), () => Math.floor(Date.now() / 1000));
  const raw = new Proxy({ confirm_playback: () => true, access_revision: () => 1, ...options.raw } as Record<string, unknown>, {
    get(target, key: string) {
      if (key in target) return target[key];
      if (key === 'can_reconnect') return (open: boolean, played: boolean, id: boolean, kind: string) => open && played && id && wasmCore.retryable_player_error(kind);
      if (['set_progress', 'cache_record_use', 'anonymous', 'xtream_live_format'].includes(key)) return () => undefined;
      const value = wasmCore[key];
      return typeof value === 'function' ? value.bind(wasmCore) : value;
    },
  });
  const item = options.item === undefined ? { id: 'v1', kind: 'vod', name: 'Filme' } : options.item;
  const core = {
    raw,
    item: () => item,
    playbackRequest: () => ({ url: 'http://127.0.0.1/movie.mp4', headers: {}, access_ticket: 1 }),
    snapshot: () => ({ screen: 'live', session: { channel: { id: 'v1', name: 'Filme', live } }, settings: { preview: true, buffer_ms: 2500, audio_passthrough: false } }),
  };
  const deps = {
    adapter, core, resume, net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r,
    nowSec: () => Math.floor(Date.now() / 1000), onProgressSaved: vi.fn(), altServers: () => ({ servers: {}, hosts: {} }),
  } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps);
  const url = live ? 'http://127.0.0.1/live/u/p/1.ts' : 'http://127.0.0.1/movie.mp4';
  const play = () => p.play(1, url, {}, 'v1', 1);
  const saved = () => resume.get('v1');
  return { p, play, saved, resume, url };
}

export function stubOnline(initial: boolean) {
  const net = { onLine: initial, userAgent: 'test' };
  const handlers: Record<string, Set<() => void>> = {};
  vi.stubGlobal('navigator', net);
  vi.stubGlobal('window', {
    addEventListener: (k: string, f: () => void) => { (handlers[k] ??= new Set()).add(f); },
    removeEventListener: (k: string, f: () => void) => { handlers[k]?.delete(f); },
  });
  return { net, fire: (k: string) => { for (const f of Array.from(handlers[k] ?? [])) f(); } };
}
