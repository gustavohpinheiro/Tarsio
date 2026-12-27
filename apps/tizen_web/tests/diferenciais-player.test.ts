// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { DEFAULT_PREFS, MemoryKV, Store, exportPlayerPrefs, importPlayerPrefs, loadPrefs, type Prefs } from '../src/core/storage';
import { sourceIdOfItem } from '../src/core/format-memory';
import { effectiveSubtitleDelay } from '../src/core/subtitles';
import { AndroidPlayerAdapter, type NativeBridge } from '../src/player/android';
import { Html5Adapter } from '../src/player/html5';
import { bufferPlan } from '../src/player/buffering';
import { ModalHost } from '../src/ui/modal';
import { PlaybackController, type PlaybackDeps } from '../src/ui/playback';
import { PlayerScreen } from '../src/ui/screens/player';
import { SettingsScreen } from '../src/ui/screens/settings';
import { setLang, sourceFailureText, tr } from '../src/ui/strings';
import type { Ctx } from '../src/ui/ctx';

const { Engine: WasmEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const wasmCore = new WasmEngine();

class FakeElement {
  children: FakeElement[] = [];
  parent: FakeElement | null = null;
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  className = '';
  textContent = '';
  innerHTML = '';
  attributes: Record<string, string> = {};
  scrollTop = 0;
  clientHeight = 800;
  scrollHeight = 800;
  classList = {
    add: (c: string) => { if (!this.className.split(' ').includes(c)) this.className = (this.className + ' ' + c).trim(); },
    remove: (c: string) => { this.className = this.className.split(' ').filter(x => x !== c).join(' '); },
    contains: (c: string) => this.className.split(' ').includes(c),
    toggle: (c: string, force?: boolean) => { const on = force === undefined ? !this.classList.contains(c) : force; if (on) this.classList.add(c); else this.classList.remove(c); return on; },
  };
  appendChild(c: FakeElement) { this.children.push(c); c.parent = this; return c; }
  insertBefore(c: FakeElement, ref: FakeElement | null) {
    const idx = ref ? this.children.indexOf(ref) : -1;
    if (idx < 0) return this.appendChild(c);
    this.children.splice(idx, 0, c); c.parent = this; return c;
  }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter(x => x !== this); }
  addEventListener() { /* no-op */ }
  click() { /* no-op */ }
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  removeAttribute(k: string) { delete this.attributes[k]; }
  querySelector(sel: string): FakeElement | null { return this.find(x => sel[0] === '.' && x.classList.contains(sel.slice(1))); }
  find(f: (x: FakeElement) => boolean): FakeElement | null { for (const x of this.children) { if (f(x)) return x; const c = x.find(f); if (c) return c; } return null; }
  findAll(f: (x: FakeElement) => boolean): FakeElement[] {
    const out: FakeElement[] = [];
    for (const x of this.children) { if (f(x)) out.push(x); out.push(...x.findAll(f)); }
    return out;
  }
  get offsetTop() { return 0; }
  get offsetHeight() { return 60; }
}

const fakeDocument = {
  hidden: false,
  body: new FakeElement(),
  createElement: () => new FakeElement(),
  createTextNode: (s: string) => { const n = new FakeElement(); n.textContent = s; return n; },
  addEventListener: vi.fn(),
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('document', fakeDocument);
  setLang('pt-BR');
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  setLang('pt-BR');
});

describe('1. diagnóstico em linguagem humana (pt/en/es, sem expor credenciais)', () => {
  it('classifica falhas de Media3/lista/rede sem expor URL, usuário ou senha', () => {
    const raw = wasmCore;
    for (const [msg, expected] of [
      ['ERROR_CODE_DECODING_FORMAT_UNSUPPORTED', 'unsupported'],
      ['ERROR_CODE_IO_BAD_HTTP_STATUS HTTP 403 http://user:SENHA@tv.invalid/live/u/p/1.ts', 'forbidden'],
      ['ERROR_CODE_IO_FILE_NOT_FOUND', 'removed'],
      ['net::ERR_NAME_NOT_RESOLVED', 'dns'],
      ['source_empty', 'playlist_invalid'],
      ['PLAYER_ERROR_INVALID_OPERATION', 'unknown'],
    ] as const) {
      expect(raw.diagnostic_key(JSON.stringify({ message: msg }))).toBe(expected);
    }

    for (const lang of ['pt-BR', 'en', 'es'] as const) {
      setLang(lang);
      const txt = sourceFailureText('MinhaLista', 'http://user:SECRETO@tv.invalid/get.php?password=SECRETO', 'provider_down');
      expect(txt).not.toContain('SECRETO');
      expect(txt).not.toContain('tv.invalid');
      expect(txt).toContain('[provider_down]');
    }
  });
});

describe('2. reconexão silenciosa sem conexão paralela, TS/HLS por canal e buffer', () => {
  it('fecha o adaptador antes da espera progressiva de reconexão e lembra formato em prefixos s: e vs:', async () => {
    const order: string[] = [];
    const events: Record<string, (...a: unknown[]) => void> = {};
    let openCalls = 0;
    const adapter = {
      name: 'avplay',
      on: (k: string, cb: (...a: unknown[]) => void) => { events[k] = cb; },
      setAspect: vi.fn(),
      setRect: vi.fn(),
      position: () => 0,
      duration: () => 0,
      stop: vi.fn(() => order.push('stop')),
      open: vi.fn(async () => {
        openCalls++;
        order.push('open:' + openCalls);
        if (openCalls === 2) { events.error('network'); throw new Error('network'); }
        events.state('playing');
      }),
    };
    const core = {
      raw: {
        playback_recovery_delay: wasmCore.playback_recovery_delay.bind(wasmCore),
        playback_error_class: wasmCore.playback_error_class.bind(wasmCore),
        player_error_kind: wasmCore.player_error_kind.bind(wasmCore),
        retryable_player_error: wasmCore.retryable_player_error.bind(wasmCore),
        alternate_live_format: wasmCore.alternate_live_format.bind(wasmCore),
        diagnostic_key: wasmCore.diagnostic_key.bind(wasmCore),
      },
      snapshot: () => ({ session: { channel: { id: 'vs1:10', name: 'Canal', live: true } }, settings: { buffer_ms: 2500, audio_passthrough: false } }),
    };
    const deps = {
      adapter,
      core,
      net: { playbackUrl: (u: string) => u },
      toScreen: (r: unknown) => r,
      nowSec: () => 100,
      resume: { setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;
    const p = new PlaybackController(deps);
    p.play(1, 'http://example.invalid/live/u/p/10.ts', {}, 'vs1:10');
    await Promise.resolve();
    events.error('network');
    expect(order).toEqual(['open:1', 'stop']);
    await vi.advanceTimersByTimeAsync(1000);
    expect(order).toEqual(['open:1', 'stop', 'open:2', 'stop']);
    await vi.advanceTimersByTimeAsync(3000);
    expect(order).toEqual(['open:1', 'stop', 'open:2', 'stop', 'open:3']);
    p.stopAll();

    const sources = [{ id: 's1' }, { id: 's10' }];
    expect(sourceIdOfItem(sources, 's10:99')?.id).toBe('s10');
    expect(sourceIdOfItem(sources, 'vs10:99')?.id).toBe('s10');
    expect(sourceIdOfItem([{ id: 'only' }], 'raw_id')?.id).toBe('only');
    expect(bufferPlan(true, 10000)).toEqual({ playSec: 10, resumeSec: 10 });
    expect(bufferPlan(false, 10000)).toEqual({ playSec: 3, resumeSec: 10 });
  });
});

describe('3. legendas: estilo, atraso e encaminhamento do casco Android', () => {
  it('AndroidPlayerAdapter exibe falas em tempo real e emite para fila ao encerrar', () => {
    vi.stubGlobal('window', {});
    const bridge: NativeBridge = {
      playerOpen: vi.fn(),
      playerPlay: vi.fn(),
      playerPause: vi.fn(),
      playerStop: vi.fn(),
      playerSeek: vi.fn(),
      playerRect: vi.fn(),
      playerSelectTrack: vi.fn(),
    };
    const adapter = new AndroidPlayerAdapter(bridge, wasmCore);
    const emitted: { text: string; startMs: number; endMs: number }[] = [];
    adapter.on('subtitle', (c) => emitted.push(c));
    void adapter.open('http://example.invalid/v.mp4', { live: false, bufferMs: 2500 });
    const host = (window as unknown as { __tnNative: { onPlayer: (e: unknown) => void } }).__tnNative;
    const gen = (bridge.playerOpen as ReturnType<typeof vi.fn>).mock.calls[0][0] as number;
    host.onPlayer({ t: 'cues', g: gen, p: 5000, list: ['Olá mundo'] });
    expect(adapter.liveSubtitleAt(5200)).toBe('Olá mundo');
    expect(adapter.liveSubtitleAt(4000)).toBe('');
    host.onPlayer({ t: 'cues', g: gen, p: 7500, list: [] });
    expect(adapter.liveSubtitleAt(7500)).toBe('');
    expect(emitted).toEqual([{ text: 'Olá mundo', startMs: 5000, endMs: 7500 }]);
    expect(effectiveSubtitleDelay(wasmCore, -2000, 'android')).toBe(0);
    expect(effectiveSubtitleDelay(wasmCore, 1500, 'android')).toBe(1500);
  });

  it('mantém falas com atraso grande na fila mesmo quando chegam com intervalo maior que 2 s', () => {
    let pos = 1000;
    let emitSub: ((c: { text: string; startMs: number; endMs: number }) => void) | undefined;
    const playback = {
      position() { return (this as any).adapter.position(); },
      live: false,
      state: 'playing',
      reconnecting: 0,
      currentId: 'ep:ser:1',
      adapter: { name: 'android', position: () => pos, duration: () => 1_200_000 },
      tracks: () => [{ id: 's0', index: 0, kind: 'subtitle', label: 'PT', selected: true }],
      nextEpisodeCached: () => null,
      providerBusy: () => true,
      onSubtitle: (cb: (c: { text: string; startMs: number; endMs: number }) => void) => { emitSub = cb; return () => {}; },
      onChange: () => () => {},
      saveProgress: vi.fn(),
    };
    const prefs: Prefs = { ...DEFAULT_PREFS, subtitleDelayMs: 4000 };
    const root = new FakeElement();
    const screen = new PlayerScreen({
      playback,
      modal: new ModalHost(root as unknown as HTMLElement),
      dispatch: vi.fn(),
      prefs: () => prefs,
      core: { raw: wasmCore, item: () => null, nowNext: () => ({}) },
      snap: () => ({ session: { channel: { id: 'ep:ser:1', name: 'Ep 1', live: false, catchup_days: 0 } }, settings: { logos: true } }),
      nowSec: () => 100,
      resume: { get: () => undefined },
      toast: vi.fn(),
    } as unknown as Ctx);
    screen.onShow();
    emitSub?.({ text: 'Fala atrasada', startMs: 1000, endMs: 3000 });
    pos = 5000;
    // Segunda fala chega > 2 s depois; a primeira ainda precisa aparecer em pos - 4000 = 1000
    emitSub?.({ text: 'Fala seguinte', startMs: 5000, endMs: 7000 });
    vi.advanceTimersByTime(100);
    expect((screen.el as unknown as FakeElement).querySelector('.subtitle-layer')?.innerHTML).toContain('Fala atrasada');
    screen.onHide();
  });
});

describe('4. pular abertura manual configurável e exportação/backup de preferências', () => {
  it('avança tempo configurável quando não há marcação e preserva marcação quando existe', () => {
    const root = new FakeElement();
    const modal = new ModalHost(root as unknown as HTMLElement);
    const prefs: Prefs = { ...DEFAULT_PREFS, manualSkipSeconds: 90 };
    const savePrefs = vi.fn((p: Partial<Prefs>) => Object.assign(prefs, p));
    const seekBy = vi.fn();
    const seekTo = vi.fn();
    const playback = {
      position() { return (this as any).adapter.position(); },
      live: false,
      state: 'playing',
      reconnecting: 0,
      currentId: 'ep:ser:1',
      adapter: { name: 'html5', position: () => 20_000, duration: () => 1_200_000, seekTo },
      seekTo,
      tracks: () => [],
      nextEpisodeCached: () => null,
      providerBusy: () => true,
      onChange: () => () => {},
      togglePause: vi.fn(),
      seekBy,
      saveProgress: vi.fn(),
    };
    const ctx = {
      playback,
      modal,
      dispatch: vi.fn(),
      prefs: () => prefs,
      savePrefs,
      core: { raw: wasmCore, item: (id: string) => id === 'ser' ? {} : null, nowNext: () => ({}) },
      snap: () => ({ session: { channel: { id: 'ep:ser:1', name: 'Ep 1', live: false, catchup_days: 0 } }, settings: { logos: true } }),
      nowSec: () => 100,
      resume: { get: () => undefined },
      toast: vi.fn(),
    } as unknown as Ctx;
    const screen = new PlayerScreen(ctx);
    screen.onShow();
    expect(screen.onKey('green')).toBe(true);
    expect(seekBy).toHaveBeenCalledWith(90_000);
    expect((screen.el as unknown as FakeElement).querySelector('.player-corner-note')?.textContent).toBe('Avançado +90 s');

    prefs.introBySeries = { ser: { startMs: 0, endMs: 75_000 } };
    screen.refresh();
    expect(screen.onKey('green')).toBe(true);
    expect(seekTo).toHaveBeenCalledWith(75_000);
    screen.onHide();
  });

  it('oculta pular abertura manual fora de episódios de série ou após 10 min', () => {
    const seekBy = vi.fn();
    let pos = 700_000;
    let currentId = 'ep:ser:1';
    const playback = {
      position() { return (this as any).adapter.position(); },
      live: false,
      state: 'playing',
      reconnecting: 0,
      get currentId() { return currentId; },
      adapter: { name: 'html5', position: () => pos, duration: () => 1_800_000 },
      tracks: () => [],
      nextEpisodeCached: () => null,
      providerBusy: () => true,
      onChange: () => () => {},
      seekBy,
      saveProgress: vi.fn(),
    };
    const prefs: Prefs = { ...DEFAULT_PREFS, manualSkipSeconds: 85 };
    const root = new FakeElement();
    const screen = new PlayerScreen({
      playback,
      modal: new ModalHost(root as unknown as HTMLElement),
      dispatch: vi.fn(),
      prefs: () => prefs,
      core: { raw: wasmCore, item: (id: string) => id === 'ser' ? {} : null, nowNext: () => ({}) },
      snap: () => ({ session: { channel: { id: currentId, name: 'Conteúdo', live: false, catchup_days: 0 } }, settings: { logos: true } }),
      nowSec: () => 100,
      resume: { get: () => undefined },
      toast: vi.fn(),
    } as unknown as Ctx);
    screen.onShow();
    // Episódio depois de 10 min: botão oculto e tecla verde sem efeito
    expect(screen.onKey('green')).toBe(false);
    expect(seekBy).not.toHaveBeenCalled();

    // Filme (VOD sem seriesId), mesmo aos 10 s: botão oculto e tecla verde sem efeito
    currentId = 's1:vod99';
    pos = 10_000;
    screen.refresh();
    expect(screen.onKey('green')).toBe(false);
    expect(seekBy).not.toHaveBeenCalled();
    screen.onHide();
  });

  it('exporta e importa preferências do player e novas preferências sem segredos', () => {
    const store = new Store(new MemoryKV());
    const prefs: Prefs = {
      ...DEFAULT_PREFS,
      manualSkipSeconds: 75,
      playerClock: 'live',
      subtitleStyle: { size: 'l', color: 'yellow', background: 'box', high: true },
      subtitleDelayMs: 400,
      xtreamFormats: { s1: 'hls' },
      xtreamChannelFormats: { 's1:10': 'ts' },
      altServers: { s1: 'alt.example.invalid' },
      imdbDir: 'C:/segredo',
    };
    const exported = exportPlayerPrefs(prefs);
    expect(exported).not.toHaveProperty('altServers');
    expect(exported).not.toHaveProperty('imdbDir');
    const longKey = 'k'.repeat(201);
    const restored = importPlayerPrefs({
      ...exported,
      manualSkipSeconds: 75,
      xtreamChannelFormats: { 's1:10': 'ts', [longKey]: 'hls' },
      unknownField: 'x',
    });
    expect(restored.manualSkipSeconds).toBe(75);
    expect(restored.playerClock).toBe('live');
    expect(restored.subtitleStyle).toEqual({ size: 'l', color: 'yellow', background: 'box', high: true });
    expect(restored.subtitleDelayMs).toBe(400);
    expect(restored.xtreamChannelFormats).toEqual({ 's1:10': 'ts' });

    store.save('prefs', { ...loadPrefs(store), ...restored });
    expect(loadPrefs(store).manualSkipSeconds).toBe(75);

    const root = new FakeElement();
    const modal = new ModalHost(root as unknown as HTMLElement);
    const saved: Partial<Prefs>[] = [];
    const sCtx = {
      core: {
        raw: {
          profiles: () => JSON.stringify({ active: 'p1', profiles: [{ id: 'p1', name: 'P1', child: false, has_pin: false, ask_pin_on_open: false }] }),
          key_profile: wasmCore.key_profile.bind(wasmCore),
          export_config: () => JSON.stringify({ version: 1, sources: [], preferences: {} }),
          sensitive_allowed: () => true,
        },
        snapshot: () => ({ sources: [], settings: { buffer_ms: 2500, audio_passthrough: false, language: 'pt-BR', light_mode: false }, counts: { live: 0, vod: 0, series: 0 }, has_pin: false, unlocked: true }),
      },
      playback: { audioSupport: () => 'tv', applyAudio: vi.fn(), setAspect: vi.fn(), setVideoPosition: vi.fn() },
      modal,
      store,
      dispatch: vi.fn(),
      persistUser: vi.fn(),
      toast: vi.fn(),
      prefs: () => prefs,
      savePrefs: (p: Partial<Prefs>) => { saved.push(p); Object.assign(prefs, p); },
      refresh: vi.fn(),
      snap: () => ({ sources: [], settings: { buffer_ms: 2500, audio_passthrough: false, language: 'pt-BR', light_mode: false }, counts: { live: 0, vod: 0, series: 0 }, has_pin: false, unlocked: true }),
      resume: { activeProfile: () => 'p1' },
    } as unknown as Ctx;
    const settings = new SettingsScreen(sCtx, 'player');
    expect((settings.el as unknown as FakeElement).find(x => x.textContent === tr('set.skip_intro_seconds'))).not.toBeNull();
    (settings as unknown as { exportConfigNow(): void }).exportConfigNow();
    const backup = store.load<string>('backup', '');
    expect(backup).toContain('"manualSkipSeconds": 75');
    prefs.manualSkipSeconds = 30;
    (settings as unknown as { importConfigNow(t: string): void }).importConfigNow(backup);
    expect(prefs.manualSkipSeconds).toBe(75);
    expect(saved.length).toBeGreaterThan(0);
  });
});

describe('5. aviso de limite de conexões e estatísticas da reprodução', () => {
  it('avisa antes de abrir VOD/ao vivo e explica limite de conexões ao falhar', async () => {
    const beforeOpen = vi.fn();
    let emitErr: (m: string) => void = () => {};
    const adapter = {
      name: 'html5',
      on: (k: string, cb: (...a: unknown[]) => void) => { if (k === 'error') emitErr = cb as (m: string) => void; },
      setAspect: vi.fn(),
      setRect: vi.fn(),
      position: () => 0,
      duration: () => 0,
      stop: vi.fn(),
      open: vi.fn(async () => {}),
    };
    const deps = {
      adapter,
      core: {
        item: () => null,
        raw: {
          confirm_playback: () => true,
          player_error_kind: wasmCore.player_error_kind.bind(wasmCore),
          retryable_player_error: wasmCore.retryable_player_error.bind(wasmCore),
          diagnostic_key: wasmCore.diagnostic_key.bind(wasmCore),
          connection_limit_explains: wasmCore.connection_limit_explains.bind(wasmCore),
          alternate_live_format: wasmCore.alternate_live_format.bind(wasmCore),
          playback_recovery_delay: wasmCore.playback_recovery_delay.bind(wasmCore),
          playback_error_class: wasmCore.playback_error_class.bind(wasmCore),
          buffer_timeout_seconds: wasmCore.buffer_timeout_seconds.bind(wasmCore),
        },
        snapshot: () => ({ session: { channel: { id: 's1:v1', name: 'Filme', live: false } }, settings: { buffer_ms: 2500, audio_passthrough: false } }),
      },
      net: { playbackUrl: (u: string) => u },
      toScreen: (r: unknown) => r,
      nowSec: () => 200,
      resume: { setLastLive: vi.fn(), get: () => undefined },
      altServers: () => ({ servers: {}, hosts: {} }),
      onBeforeOpen: beforeOpen,
      connectionInfoFor: () => ({ max: 1, active: 1, checkedAt: 150 }),
    } as unknown as PlaybackDeps;
    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/movie.mp4', {}, 's1:v1', 1);
    expect(beforeOpen).toHaveBeenCalledWith('s1:v1', false);

    emitErr('HTTP 401');
    expect(pb.errorMessage()).toBe(tr('diagnosis.connections_refused', 1));
    setLang('en');
    expect(pb.errorMessage()).toContain('all account connections were in use (1 screens allowed)');

    // Queda depois de iniciar reprodução não culpa limite de conexões, e invalid_operation não reconecta
    setLang('pt-BR');
    const events: Record<string, (...a: unknown[]) => void> = {};
    const ad2 = {
      name: 'avplay',
      on: (k: string, cb: (...a: unknown[]) => void) => { events[k] = cb; },
      setAspect: vi.fn(),
      setRect: vi.fn(),
      position: () => 0,
      duration: () => 0,
      stop: vi.fn(),
      open: vi.fn(async () => { events.state?.('playing'); }),
    };
    const pb2 = new PlaybackController({ ...deps, adapter: ad2 as unknown as PlaybackDeps['adapter'] });
    pb2.play(2, 'http://example.invalid/live.ts', {}, 's1:c1', 1);
    await Promise.resolve();
    events.error?.('PLAYER_ERROR_INVALID_OPERATION');
    await vi.advanceTimersByTimeAsync(10_000);
    expect(ad2.open).toHaveBeenCalledTimes(1);
    expect(pb2.reconnectTotal).toBe(0);
    expect(pb2.errorMessage()).not.toBe(tr('diagnosis.connections_refused', 1));
    pb2.stopAll();
    pb.stopAll();
  });

  it('mostra resolução, codec, taxa, buffer e quadros perdidos nas estatísticas', () => {
    const host = new FakeElement();
    const html5 = new Html5Adapter(wasmCore);
    html5.init(host as unknown as HTMLElement);
    const videoEl = host.children[0] as unknown as {
      videoWidth: number;
      videoHeight: number;
      currentTime: number;
      buffered: { length: number; start: (i: number) => number; end: (i: number) => number };
      getVideoPlaybackQuality: () => { droppedVideoFrames: number; totalVideoFrames: number };
    };
    videoEl.videoWidth = 1920;
    videoEl.videoHeight = 1080;
    videoEl.currentTime = 10;
    videoEl.buffered = { length: 1, start: () => 0, end: () => 14.5 };
    videoEl.getVideoPlaybackQuality = () => ({ droppedVideoFrames: 3, totalVideoFrames: 600 });
    expect(html5.videoQuality()).toMatchObject({ width: 1920, height: 1080, droppedFrames: 3 });
    expect(html5.bufferInfo()).toMatchObject({ aheadSec: 4.5, targetSec: 3 });

    const root = new FakeElement();
    const modal = new ModalHost(root as unknown as HTMLElement);
    const playback = {
      position() { return (this as any).adapter.position(); },
      live: true,
      state: 'playing',
      reconnecting: 0,
      reconnectTotal: 1,
      openingMs: 420,
      currentId: 's1:1',
      currentFormat: 'hls',
      currentUrl: 'http://example.invalid/live.m3u8',
      adapter: {
        name: 'html5',
        position: () => 10000,
        duration: () => 0,
        videoQuality: () => ({ width: 1920, height: 1080, codec: 'HEVC', bitrate: 5_200_000, droppedFrames: 3 }),
        bufferInfo: () => ({ aheadSec: 4.5, targetSec: 10, percent: null }),
      },
      tracks: () => [],
      onChange: () => () => {},
      saveProgress: vi.fn(),
    };
    const ctx = {
      playback,
      modal,
      dispatch: vi.fn(),
      prefs: () => DEFAULT_PREFS,
      core: { raw: wasmCore, item: () => null, nowNext: () => ({}) },
      snap: () => ({ session: { channel: { id: 's1:1', name: 'TV 1', live: true, number: 1, catchup_days: 0 } }, settings: { logos: true } }),
      nowSec: () => 100,
      resume: { get: () => undefined, lastLiveCategory: () => '' },
      toast: vi.fn(),
    } as unknown as Ctx;
    const screen = new PlayerScreen(ctx);
    (screen as unknown as { statsMenu(): void }).statsMenu();
    expect(root.find(x => x.textContent === 'Resolução: 1920 × 1080')).not.toBeNull();
    expect(root.find(x => x.textContent === 'Codec: HEVC')).not.toBeNull();
    expect(root.find(x => x.textContent === 'Taxa de bits: 5.2 Mb/s')).not.toBeNull();
    expect(root.find(x => x.textContent === 'Buffer: 4.5 s / 10 s')).not.toBeNull();
    expect(root.find(x => x.textContent === 'Quadros perdidos: 3')).not.toBeNull();
  });
});

describe('6. ergonomia do ao vivo: mini guia sobre o vídeo', () => {
  it('abre sobre o vídeo pela tecla guide, navega, troca categoria, sintoniza e fecha sem sair do player', () => {
    const root = new FakeElement();
    const modal = new ModalHost(root as unknown as HTMLElement);
    const playItem = vi.fn();
    const dispatch = vi.fn();
    const allChannels = [
      { id: 'c1', kind: 'live' as const, name: 'Canal 1', n: 1 },
      { id: 'c2', kind: 'live' as const, name: 'Canal 2', n: 2, fav: true },
      { id: 'c3', kind: 'live' as const, name: 'Canal 3', n: 3 },
    ];
    const playback = {
      position() { return (this as any).adapter.position(); },
      live: true,
      state: 'playing',
      reconnecting: 0,
      currentId: 'c1',
      adapter: { name: 'html5', position: () => 0, duration: () => 0 },
      tracks: () => [],
      onChange: () => () => {},
      saveProgress: vi.fn(),
    };
    const categoriesSpy = vi.fn(() => [{ id: 'cat1', name: 'Esportes', count: 2, locked: false }]);
    const nowNextSpy = vi.fn((ids: string[]) => Object.fromEntries(ids.map(id => [id, { now: { t: 'Jogo ' + id, s: 100, e: 200, p: 0.5 } }])));
    let nowSec = 125;
    const ctx = {
      playback,
      modal,
      dispatch,
      playItem,
      prefs: () => DEFAULT_PREFS,
      core: {
        raw: wasmCore,
        item: () => null,
        categories: categoriesSpy,
        page: (_k: string, cat: string, offset: number, limit: number) => {
          const list = cat === 'cat1' ? allChannels.slice(0, 2) : allChannels;
          return { total: list.length, items: list.slice(offset, offset + limit), locked: false };
        },
        nowNext: nowNextSpy,
      },
      snap: () => ({ session: { channel: { id: 'c1', name: 'Canal 1', live: true, number: 1, catchup_days: 0 } }, settings: { logos: true } }),
      nowSec: () => nowSec,
      resume: { get: () => undefined, lastLiveCategory: () => 'cat1' },
      toast: vi.fn(),
    } as unknown as Ctx;
    const screen = new PlayerScreen(ctx);
    screen.onShow();
    const mg = (screen.el as unknown as FakeElement).querySelector('.mini-guide')!;
    expect(mg.style.display).toBe('none');

    const miniGuideEpgCalls = () => nowNextSpy.mock.calls.filter(c => c[0].includes('c2')).length;
    expect(screen.onKey('guide')).toBe(true);
    expect(mg.style.display).toBe('flex');
    expect(mg.find(x => x.textContent?.includes('Esportes'))).not.toBeNull();
    expect(mg.find(x => x.textContent === '★ Canal 2')).not.toBeNull();
    expect(categoriesSpy).toHaveBeenCalledTimes(1);
    expect(miniGuideEpgCalls()).toBe(1);

    // Ticks dentro do mesmo minuto não repetem categories() nem nowNext() do mini guia
    nowSec = 150;
    vi.advanceTimersByTime(5000);
    expect(categoriesSpy).toHaveBeenCalledTimes(1);
    expect(miniGuideEpgCalls()).toBe(1);

    // Virada do minuto atualiza EPG sem reler categories()
    nowSec = 185;
    vi.advanceTimersByTime(1000);
    expect(categoriesSpy).toHaveBeenCalledTimes(1);
    expect(miniGuideEpgCalls()).toBe(2);

    // CSS do mini guia usa borda de 3 px e remove scale no foco
    const css = readFileSync(new URL('../src/ui/styles.css', import.meta.url), 'utf8');
    expect(css).toMatch(/\.mini-guide-row\s*\{[^}]*border:\s*3px solid transparent/);
    expect(css).toMatch(/\.mini-guide-row\.focus\s*\{[^}]*transform:\s*none[^}]*border-color:\s*var\(--accent\)/);
    expect(css).toMatch(/body\.theme-light\s+\.mini-guide-row\.focus\s*\{[^}]*border-color:\s*var\(--focus-ring\)/);

    // muda para "Todos" e volta, depois sintoniza Canal 2
    expect(screen.onKey('right')).toBe(true);
    expect(mg.find(x => x.textContent === 'Canal 3')).not.toBeNull();
    expect(screen.onKey('left')).toBe(true);
    expect(screen.onKey('down')).toBe(true);
    expect(screen.onKey('ok')).toBe(true);
    expect(playItem).toHaveBeenCalledWith('c2');
    expect(mg.style.display).toBe('none');
    expect(dispatch).not.toHaveBeenCalledWith({ type: 'key', key: 'back' });

    // abrir e fechar com Voltar não fecha o player
    screen.onKey('guide');
    expect(mg.style.display).toBe('flex');
    expect(screen.onKey('back')).toBe(true);
    expect(mg.style.display).toBe('none');
    expect(dispatch).not.toHaveBeenCalled();
    screen.onHide();
  });
});
