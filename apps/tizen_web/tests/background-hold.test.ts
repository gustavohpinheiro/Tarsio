// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Uma conexão por vez no provedor: os downloads de fundo param antes de o vídeo conectar e durante a gravação.

import { describe, expect, it, vi } from 'vitest';
import { EpgManager } from '../src/core/epg';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import { PlaybackController, type PlaybackDeps } from '../src/ui/playback';

const source = { id: 'epg:1', name: 'Guia', url: 'http://h.invalid/guia.xml', enabled: true };

/** Guia na página, com um servidor que recebe o pedido e nunca responde. */
function guide(playing: () => boolean) {
  const signals: { aborted: boolean }[] = [];
  const fetchStream = vi.fn((_url: string, opts: { signal: { aborted: boolean; addEventListener(t: string, f: () => void): void } }) => {
    signals.push(opts.signal);
    return new Promise<number>((_resolve, reject) => opts.signal.addEventListener('abort', () => reject(new Error('cancelado'))));
  });
  const failed = vi.fn(); const deferred = vi.fn(); const status = vi.fn();
  const store = new Store(new MemoryKV());
  const epg = new EpgManager({ core: { raw: { epg_sources_json: () => JSON.stringify([source]), epg_set_source_error: failed } } as never,
    net: { fetchStream } as never, store, blobs: new MemoryBlobStore(), nowSec: () => 1000, isPlaying: playing,
    onUserDataChanged: () => {}, onDeferred: deferred, status, useWorker: false });
  return { epg, fetchStream, signals, failed, deferred, status };
}

describe('guia na página', () => {
  it('derruba o download parado à espera da resposta antes de o vídeo abrir', async () => {
    const { epg, fetchStream, signals, failed, status } = guide(() => false);
    const refresh = epg.refreshSource(source.id);
    await vi.waitFor(() => expect(fetchStream).toHaveBeenCalledTimes(1));
    epg.holdForPlayback();
    expect(signals[0].aborted).toBe(true);
    await refresh;
    expect(failed).not.toHaveBeenCalled();
    // o indicador de "atualizando o guia" sai da tela
    expect(status).toHaveBeenLastCalledWith({ phase: 'idle', sourceId: source.id, message: '' });
  });

  it('com gravação ou reprodução, o pedido do usuário avisa e fica para depois', async () => {
    let playing = true;
    const { epg, fetchStream, deferred } = guide(() => playing);
    void epg.refreshSource(source.id);
    await vi.waitFor(() => expect(deferred).toHaveBeenCalledTimes(1));
    await new Promise(resolve => setTimeout(resolve, 400));
    expect(fetchStream).not.toHaveBeenCalled();
    playing = false;
    await vi.waitFor(() => expect(fetchStream).toHaveBeenCalledTimes(1));
    epg.holdForPlayback();
  });

  it('a sonda do guia do provedor interrompida não conta como falha', async () => {
    const store = new Store(new MemoryKV());
    let aborted = false;
    const open = vi.fn((_url: string, o: { signal: { addEventListener(t: string, f: () => void): void } }) =>
      new Promise((_resolve, reject) => o.signal.addEventListener('abort', () => { aborted = true; reject(new Error('cancelado')); })));
    const epg = new EpgManager({ core: { raw: { epg_sources_json: () => '[]', epg_register_provider_source: vi.fn() } } as never,
      net: { open } as never, store, blobs: new MemoryBlobStore(), nowSec: () => 1000, isPlaying: () => false, onUserDataChanged: () => {} });
    const probe = epg.registerProviderSource('http://h.invalid/xmltv.php?username=u&password=p');
    epg.holdForPlayback();
    await probe;
    expect(aborted).toBe(true);
    expect(store.load('epg_probe_backoff', {})).toEqual({});
  });
});

it('o reprodutor segura os downloads antes de abrir o vídeo, também na prévia', async () => {
  const order: string[] = [];
  const adapter = { name: 'fake', on: () => {}, setAspect: vi.fn(), setRect: vi.fn(), position: () => 0, duration: () => 0, stop: vi.fn(),
    open: vi.fn(async () => { order.push('open'); }) };
  const req = { url: 'http://h.invalid/live/u/p/1.ts', headers: {} };
  const core = { raw: {}, playbackRequest: () => req, item: () => ({ id: 'a', kind: 'live', name: 'A' }),
    snapshot: () => ({ settings: { buffer_ms: 2500, audio_passthrough: false } }) };
  const deps = { adapter, core, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0,
    resume: { setLastLive: vi.fn(), get: () => undefined }, altServers: () => ({ servers: {}, hosts: {} }),
    beforeStream: () => order.push('hold') } as unknown as PlaybackDeps;
  const player = new PlaybackController(deps);
  player.preview('a', { x: 0, y: 0, w: 100, h: 100 });
  await vi.waitFor(() => expect(order).toContain('open'));
  player.play(1, req.url, {}, 'b');
  await vi.waitFor(() => expect(order.length).toBe(4));
  expect(order).toEqual(['hold', 'open', 'hold', 'open']);
  player.stopAll();
});

it('o vídeo só abre depois que os downloads de fundo soltam o provedor', async () => {
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  const adapter = { name: 'fake', on: () => {}, setAspect: vi.fn(), setRect: vi.fn(), position: () => 0, duration: () => 0, stop: vi.fn(),
    open: vi.fn(async () => {}) };
  const req = { url: 'http://h.invalid/live/u/p/1.ts', headers: {} };
  const core = { raw: {}, playbackRequest: () => req, item: () => ({ id: 'a', kind: 'live', name: 'A' }),
    snapshot: () => ({ settings: { buffer_ms: 2500, audio_passthrough: false } }) };
  const deps = { adapter, core, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0,
    resume: { setLastLive: vi.fn(), get: () => undefined }, altServers: () => ({ servers: {}, hosts: {} }),
    beforeStream: () => held } as unknown as PlaybackDeps;
  const player = new PlaybackController(deps);
  player.play(1, req.url, {}, 'a');
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(adapter.open).not.toHaveBeenCalled();
  release();
  await vi.waitFor(() => expect(adapter.open).toHaveBeenCalledTimes(1));
  player.stopAll();
});
