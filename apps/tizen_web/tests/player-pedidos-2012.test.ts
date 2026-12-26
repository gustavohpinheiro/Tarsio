// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { setImageUrlRewriter } from '../src/ui/img';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { DEFAULT_PREFS, MemoryKV, Store, importPlayerPrefs, loadPrefs, shouldShowPlayerClock, type Prefs } from '../src/core/storage';
import { AvPlayAdapter, type AvPlayApi } from '../src/player/avplay';
import { AndroidPlayerAdapter, type NativeBridge } from '../src/player/android';
import { Html5Adapter } from '../src/player/html5';
import { AVPLAY_FRAME_READY_MS, PlaybackController, type PlaybackDeps } from '../src/ui/playback';
import { PlayerScreen } from '../src/ui/screens/player';
import { SettingsScreen } from '../src/ui/screens/settings';
import { ModalHost } from '../src/ui/modal';
import type { Ctx } from '../src/ui/ctx';
import { setLang, tr } from '../src/ui/strings';

const { Engine: VideoEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const videoCore = new VideoEngine();
const playbackRaw = () => ({
  confirm_playback: () => true,
  set_progress: vi.fn(),
  subtitle_queue: () => videoCore.subtitle_queue(),
  video_resolution: (w: number, h: number) => videoCore.video_resolution(w, h),
  video_codec: (c: string) => videoCore.video_codec(c),
  video_hdr: (j: string) => videoCore.video_hdr(j),
  video_layout: (r: string, m: string, w: number, h: number, s: number | null, a: boolean) => videoCore.video_layout(r, m, w, h, s, a),
  playback_recovery_delay: (c: string, p: boolean, n: number, ms: number) => videoCore.playback_recovery_delay(c, p, n, ms),
  playback_error_class: (k: string, c: string) => videoCore.playback_error_class(k, c),
  player_error_kind: (m: string, p: boolean) => videoCore.player_error_kind(m, p),
  retryable_player_error: (m: string, p: boolean) => videoCore.retryable_player_error(m, p),
  diagnostic_key: (m: string, p: boolean) => videoCore.diagnostic_key(m, p),
  alternate_live_format: (l: boolean, f: string, t: boolean, o: boolean, p: boolean, k: string, on: boolean) => videoCore.alternate_live_format(l, f, t, o, p, k, on),
  buffer_timeout_seconds: (ms: number) => videoCore.buffer_timeout_seconds(ms),
  sleep_due: () => false,
  sleep_warning: () => false,
  next_episode_due: () => false,
  next_offer: () => false,
});

class FakeElement {
  children: FakeElement[] = [];
  parent: FakeElement | null = null;
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  className = '';
  textContent = '';
  innerHTML = '';
  attributes: Record<string, string> = {};
  listeners: Record<string, ((e: { stopPropagation(): void }) => void)[]> = {};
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
  addEventListener(ev: string, fn: (e: { stopPropagation(): void }) => void) { (this.listeners[ev] ??= []).push(fn); }
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  removeAttribute(k: string) { delete this.attributes[k]; }
  querySelector(sel: string): FakeElement | null { return this.find(x => sel[0] === '.' && x.classList.contains(sel.slice(1))); }
  find(f: (x: FakeElement) => boolean): FakeElement | null { for (const x of this.children) { if (f(x)) return x; const c = x.find(f); if (c) return c; } return null; }
  get offsetTop() { return 0; }
  get offsetHeight() { return 60; }
}

const fakeDocument = {
  hidden: false,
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

describe('relógio do player desativável', () => {
  it('resolve corretamente Sempre, Só no ao vivo e Nunca (padrão = Nunca)', () => {
    expect(DEFAULT_PREFS.playerClock).toBeUndefined();
    expect(shouldShowPlayerClock(undefined, false)).toBe(false);
    expect(shouldShowPlayerClock(undefined, true)).toBe(false);
    expect(shouldShowPlayerClock('always', false)).toBe(true);
    expect(shouldShowPlayerClock('always', true)).toBe(true);
    expect(shouldShowPlayerClock('live', true)).toBe(true);
    expect(shouldShowPlayerClock('live', false)).toBe(false);
    expect(shouldShowPlayerClock('never', true)).toBe(false);
    expect(shouldShowPlayerClock('never', false)).toBe(false);
  });

  it('persiste junto das demais preferências em Store', () => {
    const store = new Store(new MemoryKV());
    expect(loadPrefs(store).playerClock).toBeUndefined();
    store.save('prefs', { ...loadPrefs(store), playerClock: 'always', playerClockChosen: true });
    expect(loadPrefs(store).playerClock).toBe('always');
    store.save('prefs', { ...loadPrefs(store), playerClock: 'live' });
    expect(loadPrefs(store).playerClock).toBe('live');
    store.save('prefs', { ...loadPrefs(store), playerClock: 'never' });
    expect(loadPrefs(store).playerClock).toBe('never');
  });

  it('migra uma única vez o padrão antigo gravado sem escolha da pessoa', () => {
    const store = new Store(new MemoryKV());
    store.save('prefs', { playerClock: 'always', volume: 80 });
    expect(loadPrefs(store)).toMatchObject({ volume: 80 });
    expect(loadPrefs(store).playerClock).toBeUndefined();
    // depois da migração nada volta a ser mexido, e gravar outra opção não grava o relógio
    store.save('prefs', { ...loadPrefs(store), volume: 50 });
    expect(store.load<Record<string, unknown>>('prefs', {})).not.toHaveProperty('playerClock');
    store.save('prefs', { ...loadPrefs(store), playerClock: 'always' });
    expect(loadPrefs(store).playerClock).toBe('always');
  });

  it('mantém quem já tinha escolhido e não aceita o padrão antigo vindo de outra cópia', () => {
    for (const choice of ['live', 'never'] as const) {
      const store = new Store(new MemoryKV());
      store.save('prefs', { playerClock: choice });
      expect(loadPrefs(store).playerClock).toBe(choice);
    }
    expect(importPlayerPrefs({ playerClock: 'always' })).not.toHaveProperty('playerClock');
    expect(importPlayerPrefs({ playerClock: 'always', playerClockChosen: true })).toMatchObject({ playerClock: 'always', playerClockChosen: true });
    expect(importPlayerPrefs({ playerClock: 'live' })).toMatchObject({ playerClock: 'live' });
  });

  it('oculta ou mostra .player-clock no PlayerScreen conforme live/VOD e preferência', () => {
    const root = new FakeElement();
    const modal = new ModalHost(root as unknown as HTMLElement);
    const prefs: Prefs = { ...DEFAULT_PREFS, playerClock: 'always' };
    const playback = {
      position() { return (this as any).adapter.position(); },
      live: false, state: 'playing', reconnecting: 0, currentId: 'v1', suspended: null,
      adapter: { name: 'html5', position: () => 10000, duration: () => 100000 },
      tracks: () => [], nextEpisodeCached: () => null, providerBusy: () => true,
      onChange: () => () => {}, togglePause: vi.fn(), seekBy: vi.fn(), saveProgress: vi.fn(),
    };
    const ctx = {
      playback, modal, dispatch: vi.fn(), prefs: () => prefs,
      core: { raw: videoCore, item: () => null, nowNext: () => ({}) },
      snap: () => ({ session: { channel: { id: 'v1', name: 'Filme', live: playback.live, catchup_days: 0 } }, settings: { logos: true } }),
      nowSec: () => 3600, resume: { get: () => undefined }, toast: vi.fn(),
    } as unknown as Ctx;
    const screen = new PlayerScreen(ctx);
    const clock = (screen.el as unknown as FakeElement).querySelector('.player-clock')!;
    expect(clock.style.display).toBe('');

    prefs.playerClock = 'live';
    screen.refresh();
    expect(clock.style.display).toBe('none');

    playback.live = true;
    screen.refresh();
    expect(clock.style.display).toBe('');

    prefs.playerClock = 'never';
    screen.refresh();
    expect(clock.style.display).toBe('none');
  });

  it('aparece em Configurações > Player e tem textos pt/en/es', () => {
    const root = new FakeElement();
    const modal = new ModalHost(root as unknown as HTMLElement);
    const prefs: Prefs = { ...DEFAULT_PREFS };
    const savePrefs = vi.fn((p: Partial<Prefs>) => Object.assign(prefs, p));
    const ctx = {
      core: {
        raw: videoCore,
        snapshot: () => ({ sources: [], settings: { buffer_ms: 2500, audio_passthrough: false, language: 'pt-BR', light_mode: false }, counts: { live: 0, vod: 0, series: 0 }, has_pin: false, unlocked: true }),
      },
      playback: { audioSupport: () => 'tv' },
      modal, prefs: () => prefs, savePrefs, refresh: vi.fn(),
      snap: () => ({ sources: [], settings: { buffer_ms: 2500, audio_passthrough: false, language: 'pt-BR', light_mode: false }, counts: { live: 0, vod: 0, series: 0 }, has_pin: false, unlocked: true }),
      resume: { activeProfile: () => 'p1' },
    } as unknown as Ctx;
    const settings = new SettingsScreen(ctx, 'player');
    const row = (settings.el as unknown as FakeElement).find(x => x.textContent === tr('set.player_clock'));
    expect(row).not.toBeNull();
    setLang('en'); expect(tr('set.player_clock_live')).toBe('Live only');
    setLang('es'); expect(tr('set.player_clock_never')).toBe('Nunca');
  });
});

describe('voltar de minimizado: último quadro e cartão de pausa', () => {
  it('AVPlay VOD: fecha conexão ao ocultar, reabre pausado na posição ao voltar e retoma sem segunda conexão no OK', async () => {
    let time = 125_000;
    let listener: { oncurrentplaytime?: (ms: number) => void } = {};
    const api = {
      open: vi.fn(),
      close: vi.fn(),
      stop: vi.fn(),
      play: vi.fn(),
      pause: vi.fn(),
      seekTo: vi.fn(),
      getCurrentTime: () => time,
      getDuration: () => 600_000,
      setStreamingProperty: vi.fn(),
      setBufferingParam: vi.fn(),
      setListener: (l: typeof listener) => { listener = l; },
      setDisplayRect: vi.fn(),
      setDisplayMethod: vi.fn(),
      prepareAsync: (ok: () => void) => ok(),
      getTotalTrackInfo: () => [],
    } as unknown as AvPlayApi;
    const adapter = new AvPlayAdapter(api, videoCore);
    const visible = vi.fn();
    const save = vi.fn();
    const req = { url: 'http://example.invalid/movie.mp4', headers: {} };
    const deps = {
      adapter,
      onVideoVisibilityChanged: visible,
      core: {
        raw: playbackRaw(),
        item: () => ({ id: 'm1', kind: 'vod', name: 'Filme Teste', cover: 'http://example.invalid/poster.jpg' }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'm1', name: 'Filme Teste', live: false, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u },
      toScreen: (r: unknown) => r,
      nowSec: () => 100,
      onProgressSaved: vi.fn(),
      resume: { save, get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, req.url, {}, 'm1', 1);
    await Promise.resolve();
    expect(api.open).toHaveBeenCalledTimes(1);
    expect(api.play).toHaveBeenCalledTimes(1);

    // 1. Ocultar/minimizar: teardown completo na hora, nenhuma conexão aberta enquanto oculto
    pb.suspendForBackground();
    expect(api.stop).toHaveBeenCalledTimes(1);
    expect(api.close).toHaveBeenCalledTimes(1);
    expect(visible).toHaveBeenLastCalledWith(false);
    expect(pb.suspended).toMatchObject({ id: 'm1', live: false, posMs: 125_000, durMs: 600_000 });
    expect(save).toHaveBeenCalled();

    // 2. Voltar visível (chamado duas vezes): reabre UMA conexão PAUSADA na posição salva (prepare + seekTo sem play)
    pb.resumeFromBackground();
    pb.resumeFromBackground();
    await Promise.resolve();
    pb.resumeFromBackground();
    expect(api.open).toHaveBeenCalledTimes(2);
    expect(api.seekTo).toHaveBeenLastCalledWith(125_000);
    expect(api.play).toHaveBeenCalledTimes(1); // ainda sem play!
    expect(pb.state).toBe('paused');
    expect(pb.suspended?.reopenReady).toBe(true);
    expect(pb.suspended?.frameReady).toBe(false);

    // 3. Tela mostra capa até haver indício de quadro (time após seek), e só então revela plano transparente
    // o casco fino troca http(s) pela rota nativa: a capa da pausa também passa por ela
    setImageUrlRewriter((u) => (u.startsWith('http:') ? '/__proxy?url=' + u : u));
    const modal = new ModalHost(new FakeElement() as unknown as HTMLElement);
    const screen = new PlayerScreen({
      playback: pb, modal, dispatch: vi.fn(), prefs: () => ({ ...DEFAULT_PREFS }),
      core: deps.core as never, snap: deps.core.snapshot as never,
      nowSec: () => 100, resume: deps.resume as never, toast: vi.fn(),
    } as unknown as Ctx);
    screen.onShow();
    const card = (screen.el as unknown as FakeElement).querySelector('.player-pause-overlay')!;
    const bg = (screen.el as unknown as FakeElement).querySelector('.player-pause-bg')!;
    const thumb = (screen.el as unknown as FakeElement).querySelector('.player-pause-thumb')!;
    expect(card.style.display).toBe('flex');
    expect(card.classList.contains('has-video-plane')).toBe(false);
    expect(bg.attributes.src).toBe('/__proxy?url=http://example.invalid/poster.jpg');
    setImageUrlRewriter(null);
    expect((screen.el as unknown as FakeElement).querySelector('.player-pause-title')!.textContent).toBe('Filme Teste');
    expect((screen.el as unknown as FakeElement).querySelector('.player-pause-meta')!.textContent).toContain('2:05');

    listener.oncurrentplaytime?.(125_000);
    expect(pb.suspended?.frameReady).toBe(true);
    expect(card.classList.contains('has-video-plane')).toBe(true);
    expect(bg.attributes.src).toBeUndefined();

    expect(screen.onKey('ok')).toBe(true);
    expect(api.open).toHaveBeenCalledTimes(2); // mesma conexão já preparada!
    expect(api.play).toHaveBeenCalledTimes(2);
    expect(pb.suspended).toBeNull();
    expect(card.style.display).toBe('none');
    expect(bg.attributes.src).toBeUndefined();
    expect(thumb.attributes.src).toBeUndefined();
    screen.onHide();
    pb.stopAll();
  });

  it('AVPlay VOD: prazo libera o plano transparente mesmo sem oncurrentplaytime e canStart negado não marca reopenReady', async () => {
    let allow = true;
    const api = {
      open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), seekTo: vi.fn(),
      getCurrentTime: () => 30_000, getDuration: () => 200_000,
      setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(),
      setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(),
      prepareAsync: (ok: () => void) => ok(),
      getTotalTrackInfo: () => [],
    } as unknown as AvPlayApi;
    let ticket = 1;
    const raw = { ...playbackRaw(), confirm_playback: () => allow };
    const adapter = new AvPlayAdapter(api, videoCore);
    const visible = vi.fn();
    const deps = {
      adapter,
      onVideoVisibilityChanged: visible,
      core: {
        raw,
        item: () => ({ id: 'm1', kind: 'vod', name: 'Filme', cover: 'http://example.invalid/capa.jpg' }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'm1', name: 'Filme', live: false, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 0,
      onProgressSaved: vi.fn(), resume: { save: vi.fn(), get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/v.mp4', {}, 'm1', ticket);
    await Promise.resolve();
    pb.suspendForBackground();
    pb.resumeFromBackground();
    await Promise.resolve();
    expect(pb.suspended?.frameReady).toBe(false);
    vi.advanceTimersByTime(AVPLAY_FRAME_READY_MS);
    expect(pb.suspended?.frameReady).toBe(true);

    // canStart falso dentro de prepareAsync fecha o adaptador e não pode marcar reopenReady
    pb.suspendForBackground();
    let triggerPrepared = () => {};
    (api as unknown as { prepareAsync: (ok: () => void) => void }).prepareAsync = (ok) => { triggerPrepared = ok; };
    pb.resumeFromBackground();
    allow = false;
    triggerPrepared();
    await Promise.resolve();
    expect(pb.suspended?.reopenReady).toBe(false);
    expect(pb.suspended?.reopenFailed).toBe(true);
    expect(visible).toHaveBeenLastCalledWith(false);
    pb.stopAll();
  });

  it('checkAccess: revisão muda enquanto oculto renova ticket se permitido e derruba quadro/reabertura se negado', async () => {
    let revision = 1;
    let allowed = true;
    const bridge: NativeBridge = {
      playerOpen: vi.fn(), playerPlay: vi.fn(), playerPause: vi.fn(),
      playerStop: vi.fn(), playerSuspend: vi.fn(),
      playerLastFrame: vi.fn(() => 'data:image/jpeg;base64,FRAME'),
      playerSeek: vi.fn(), playerRect: vi.fn(), playerSelectTrack: vi.fn(),
    };
    vi.stubGlobal('window', {});
    const adapter = new AndroidPlayerAdapter(bridge, videoCore);
    const deps = {
      adapter,
      onVideoVisibilityChanged: vi.fn(),
      core: {
        raw: {
          ...playbackRaw(),
          access_revision: () => revision,
          confirm_playback: (_id: string, t: number) => allowed && t === revision,
        },
        playbackRequest: () => {
          if (!allowed) throw new Error('bloqueado');
          return { url: 'http://example.invalid/m.mp4', headers: {}, access_ticket: revision };
        },
        item: () => ({ id: 'm1', kind: 'vod', name: 'Filme' }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'm1', name: 'Filme', live: false, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 0,
      onProgressSaved: vi.fn(), resume: { save: vi.fn(), get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/m.mp4', {}, 'm1', 1);
    await Promise.resolve();
    pb.suspendForBackground();

    // Caso 1: revisão mudou (1 -> 2), mas o item segue autorizado -> renova ticket e retoma no OK
    revision = 2;
    pb.resumeFromBackground();
    expect(pb.suspended).not.toBeNull();
    pb.resumeSuspended();
    await Promise.resolve();
    expect(bridge.playerOpen).toHaveBeenCalledTimes(2);

    // Caso 2: revisão mudou enquanto oculto (2 -> 3) e o item foi negado -> sem quadro e sem reabrir
    pb.suspendForBackground();
    revision = 3;
    allowed = false;
    pb.resumeFromBackground();
    expect(pb.suspended).toBeNull();
    expect(bridge.playerStop).toHaveBeenCalled();
    pb.resumeSuspended();
    expect(bridge.playerOpen).toHaveBeenCalledTimes(2);
  });

  it('AVPlay VOD: reminimizar com cartão aberto fecha a conexão e Voltar no cartão sai do player', async () => {
    const api = {
      open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), seekTo: vi.fn(),
      getCurrentTime: () => 50_000, getDuration: () => 200_000,
      setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(),
      setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(),
      prepareAsync: (ok: () => void) => ok(),
      getTotalTrackInfo: () => [],
    } as unknown as AvPlayApi;
    const adapter = new AvPlayAdapter(api, videoCore);
    const deps = {
      adapter,
      onVideoVisibilityChanged: vi.fn(),
      core: {
        raw: playbackRaw(),
        item: () => ({ id: 'm1', kind: 'vod', name: 'Filme' }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'm1', name: 'Filme', live: false, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 0,
      onProgressSaved: vi.fn(), resume: { save: vi.fn(), get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/v.mp4', {}, 'm1', 1);
    await Promise.resolve();
    pb.suspendForBackground();
    pb.resumeFromBackground();
    await Promise.resolve();
    expect(pb.suspended?.reopenReady).toBe(true);

    // Reminimizar fecha a conexão preparada novamente
    pb.suspendForBackground();
    expect(api.stop).toHaveBeenCalledTimes(2);
    expect(pb.suspended?.reopenReady).toBe(false);

    pb.resumeFromBackground();
    await Promise.resolve();
    const dispatch = vi.fn();
    const screen = new PlayerScreen({
      playback: pb, modal: new ModalHost(new FakeElement() as unknown as HTMLElement),
      dispatch, prefs: () => ({ ...DEFAULT_PREFS }),
      core: deps.core as never, snap: deps.core.snapshot as never,
      nowSec: () => 0, resume: deps.resume as never, toast: vi.fn(),
    } as unknown as Ctx);
    expect(screen.onKey('back')).toBe(true);
    expect(pb.suspended).toBeNull();
    expect(dispatch).toHaveBeenCalledWith({ type: 'key', key: 'back' });
  });

  it('AVPlay VOD com falha ao reabrir pausado mantém cartão com fallback de capa e OK tenta novamente', async () => {
    let calls = 0;
    const api = {
      open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), seekTo: vi.fn(),
      getCurrentTime: () => 90_000, getDuration: () => 500_000,
      setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(),
      setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(),
      prepareAsync: (ok: () => void, fail: (e: unknown) => void) => {
        calls++;
        if (calls === 2) fail('network');
        else ok();
      },
      getTotalTrackInfo: () => [],
    } as unknown as AvPlayApi;
    const adapter = new AvPlayAdapter(api, videoCore);
    const deps = {
      adapter,
      onVideoVisibilityChanged: vi.fn(),
      core: {
        raw: playbackRaw(),
        item: () => ({ id: 'm1', kind: 'vod', name: 'Filme', cover: 'http://example.invalid/capa.jpg' }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'm1', name: 'Filme', live: false, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 0,
      onProgressSaved: vi.fn(), resume: { save: vi.fn(), get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/v.mp4', {}, 'm1', 1);
    await Promise.resolve();
    pb.suspendForBackground();
    pb.resumeFromBackground();
    await Promise.resolve();
    expect(pb.suspended?.reopenFailed).toBe(true);
    expect(pb.state).toBe('paused');

    const screen = new PlayerScreen({
      playback: pb, modal: new ModalHost(new FakeElement() as unknown as HTMLElement),
      dispatch: vi.fn(), prefs: () => ({ ...DEFAULT_PREFS }),
      core: deps.core as never, snap: deps.core.snapshot as never,
      nowSec: () => 0, resume: deps.resume as never, toast: vi.fn(),
    } as unknown as Ctx);
    const bg = (screen.el as unknown as FakeElement).querySelector('.player-pause-bg')!;
    expect(bg.attributes.src).toBe('http://example.invalid/capa.jpg');
    expect(bg.classList.contains('fallback')).toBe(true);

    screen.onKey('ok');
    await Promise.resolve();
    expect(api.open).toHaveBeenCalledTimes(3);
    expect(api.play).toHaveBeenCalledTimes(2);
    pb.stopAll();
  });

  it('Ao vivo ao voltar mostra canal e programa atual sem posição e sem reabrir conexão antes do OK', async () => {
    const api = {
      open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), seekTo: vi.fn(),
      getCurrentTime: () => 0, getDuration: () => 0,
      setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(),
      setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(),
      prepareAsync: (ok: () => void) => ok(),
      getTotalTrackInfo: () => [],
    } as unknown as AvPlayApi;
    const adapter = new AvPlayAdapter(api, videoCore);
    const deps = {
      adapter,
      onVideoVisibilityChanged: vi.fn(),
      core: {
        raw: playbackRaw(),
        item: () => ({ id: 'c1', kind: 'live', name: 'Canal Um', logo: 'http://example.invalid/logo.png' }),
        nowNext: () => ({ c1: { now: { t: 'Jornal da Noite', s: 3600, e: 7200, p: 0.5 }, next: null } }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'c1', name: 'Canal Um', number: 10, logo: 'http://example.invalid/logo.png', live: true, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 5400,
      onProgressSaved: vi.fn(), resume: { save: vi.fn(), get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/live.ts', {}, 'c1', 1);
    await Promise.resolve();
    pb.suspendForBackground();
    expect(api.stop).toHaveBeenCalledTimes(1);
    pb.resumeFromBackground();
    await Promise.resolve();
    // Ao vivo não reabre enquanto pausado
    expect(api.open).toHaveBeenCalledTimes(1);

    const screen = new PlayerScreen({
      playback: pb, modal: new ModalHost(new FakeElement() as unknown as HTMLElement),
      dispatch: vi.fn(), prefs: () => ({ ...DEFAULT_PREFS }),
      core: deps.core as never, snap: deps.core.snapshot as never,
      nowSec: () => 5400, resume: deps.resume as never, toast: vi.fn(),
    } as unknown as Ctx);
    expect((screen.el as unknown as FakeElement).querySelector('.player-pause-title')!.textContent).toBe('10 · Canal Um');
    expect((screen.el as unknown as FakeElement).querySelector('.player-pause-meta')!.textContent).toContain('Jornal da Noite');
    expect((screen.el as unknown as FakeElement).querySelector('.player-pause-progress')!.style.display).toBe('none');

    screen.onKey('ok');
    await Promise.resolve();
    expect(api.open).toHaveBeenCalledTimes(2);
    pb.stopAll();
  });

  it('Android: captura último quadro via ponte sem apagar na suspensão e exibe sob o cartão ao voltar', async () => {
    vi.stubGlobal('window', {});
    let frame = 'data:image/jpeg;base64,AAA';
    const bridge: NativeBridge = {
      playerOpen: vi.fn(),
      playerPlay: vi.fn(),
      playerPause: vi.fn(),
      playerStop: vi.fn(),
      playerSuspend: vi.fn(),
      playerLastFrame: vi.fn(() => frame),
      playerSeek: vi.fn(),
      playerRect: vi.fn(),
      playerSelectTrack: vi.fn(),
    };
    const adapter = new AndroidPlayerAdapter(bridge, videoCore);
    const deps = {
      adapter,
      onVideoVisibilityChanged: vi.fn(),
      core: {
        raw: playbackRaw(),
        item: () => ({ id: 'm1', kind: 'vod', name: 'Filme Android' }),
        snapshot: () => ({ screen: 'player', session: { channel: { id: 'm1', name: 'Filme Android', live: false, catchup_days: 0 } }, settings: { buffer_ms: 1000, logos: true } }),
      },
      net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 0,
      onProgressSaved: vi.fn(), resume: { save: vi.fn(), get: () => undefined, setLastLive: vi.fn() },
      altServers: () => ({ servers: {}, hosts: {} }),
    } as unknown as PlaybackDeps;

    const pb = new PlaybackController(deps);
    pb.play(1, 'http://example.invalid/m.mp4', {}, 'm1', 1);
    const firstGen = (bridge.playerOpen as ReturnType<typeof vi.fn>).mock.calls[0][0] as number;
    (window as unknown as { __tnNative: { onPlayer(e: unknown): void } }).__tnNative.onPlayer({ t: 'ready', g: firstGen });
    (window as unknown as { __tnNative: { onPlayer(e: unknown): void } }).__tnNative.onPlayer({ t: 'time', g: firstGen, p: 45_000, d: 120_000 });
    await Promise.resolve();

    pb.suspendForBackground();
    expect(bridge.playerSuspend).toHaveBeenCalledOnce();
    expect(bridge.playerStop).not.toHaveBeenCalled();
    expect(pb.suspended?.frameUrl).toBe('data:image/jpeg;base64,AAA');

    pb.resumeFromBackground();
    expect(bridge.playerOpen).toHaveBeenCalledTimes(1); // não reabre antes do OK

    const screen = new PlayerScreen({
      playback: pb, modal: new ModalHost(new FakeElement() as unknown as HTMLElement),
      dispatch: vi.fn(), prefs: () => ({ ...DEFAULT_PREFS }),
      core: deps.core as never, snap: deps.core.snapshot as never,
      nowSec: () => 0, resume: deps.resume as never, toast: vi.fn(),
    } as unknown as Ctx);
    expect((screen.el as unknown as FakeElement).querySelector('.player-pause-bg')!.attributes.src).toBe('data:image/jpeg;base64,AAA');

    screen.onKey('ok');
    expect(bridge.playerOpen).toHaveBeenCalledTimes(2);
    expect(JSON.parse((bridge.playerOpen as ReturnType<typeof vi.fn>).mock.calls[1][2])).toMatchObject({ startMs: 45_000 });
    pb.stopAll();
  });

  it('HTML5: captura quadro por canvas quando permitido e cai na capa se CORS bloquear', () => {
    const adapter = new Html5Adapter(videoCore);
    const host = new FakeElement();
    adapter.init(host as unknown as HTMLElement);
    const video = host.children[0] as unknown as { readyState: number; videoWidth: number; videoHeight: number };
    video.readyState = 4; video.videoWidth = 1280; video.videoHeight = 720;

    const canvas = {
      width: 0, height: 0,
      getContext: () => ({ drawImage: vi.fn() }),
      toDataURL: () => 'data:image/jpeg;base64,CANVAS',
    };
    const origCreate = fakeDocument.createElement;
    fakeDocument.createElement = ((tag?: string) => (tag === 'canvas' ? canvas : origCreate()) as unknown as FakeElement) as typeof fakeDocument.createElement;
    expect(adapter.captureFrame()).toBe('data:image/jpeg;base64,CANVAS');
    expect(canvas.width).toBe(0);
    expect(canvas.height).toBe(0);

    canvas.toDataURL = () => { throw new Error('SecurityError: tainted'); };
    expect(adapter.captureFrame()).toBeNull();
    expect(canvas.width).toBe(0);
    fakeDocument.createElement = origCreate;
  });
});
