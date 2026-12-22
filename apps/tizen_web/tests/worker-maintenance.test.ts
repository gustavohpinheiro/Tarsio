// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { SourceRecord } from '../src/types';
import { SourceLoader, waitForPreparedEpisodes } from '../src/core/sources';
import { openWorkerOrFallback } from '../src/core/worker-rpc';
import { DEFAULT_META } from '../src/core/imdb';

vi.mock('../src/core/worker-rpc', async importOriginal => ({
  ...(await importOriginal<typeof import('../src/core/worker-rpc')>()), openWorkerOrFallback: vi.fn(),
}));

const source: SourceRecord = { id:'s', name:'teste', kind:'m3u_url', url:'http://example.invalid/list',
  username:null, secret_ref:null, user_agent:null, refresh_hours:24 };
function setup(worker: object, paused = false, playing?: () => boolean, video?: () => boolean) {
  vi.mocked(openWorkerOrFallback).mockResolvedValue(worker as never);
  const core = { raw: { user_json: () => '{}', parsed_cache_epoch: () => 1 },
    snapshot: () => ({ counts: { live: 0, vod: 0, series: 0 }, sources: [source] }), dispatch: () => [] };
  const loader = new SourceLoader({ core: core as never, net: {} as never, blobs: new MemoryBlobStore(),
    store: new Store(new MemoryKV()), nowSec: () => 0, onStatus: () => {}, backgroundCore: true,
    isPlaying: video, refreshControl: () => ({ paused: playing ? playing() : paused, bytesPerSecond: 0, allowDuringPlayback: true }) });
  return loader as unknown as { prepareInWorker(s: SourceRecord, manual: boolean, check: () => void): Promise<unknown> };
}
// A vaga única de worker troca `close` por um invólucro; `closed` guarda o espião original.
const fake = (call: ReturnType<typeof vi.fn>) => { const closed = vi.fn(); return { call, close: closed, closed, confirmShrink: vi.fn(),
  subscribeProgress: vi.fn(), onCatalogPrepared: vi.fn(), setRefreshControl: vi.fn() }; };

describe('atualização em Worker', () => {
  beforeEach(() => vi.clearAllMocks());
  it('executa a primeira passagem no worker e publica páginas no núcleo', async () => {
    let revision = 0;
    const raw = { user_json: () => '{}', imdb_state_counts: () => JSON.stringify({ revision }),
      imdb_apply_records: vi.fn(() => { revision++; }), imdb_clear: vi.fn() };
    const call = vi.fn(async (method: string, _args: unknown[]) => {
      if (method === 'ratings') return { meta: { ...DEFAULT_META, updatedAt: 123 }, unchanged: false };
      if (method === 'ratingsPage') return { records: [{ key: 'filme' }], seen: [], next: 1, more: false };
      return {};
    });
    const worker = { ...fake(call), subscribeProgress: vi.fn(() => () => {}) };
    vi.mocked(openWorkerOrFallback).mockResolvedValue(worker as never);
    const loader = new SourceLoader({ core: { raw } as never, net: { dev: false } as never,
      blobs: new MemoryBlobStore(), store: new Store(new MemoryKV()), nowSec: () => 0,
      onStatus: () => {}, backgroundCore: true });
    const plan = { redo: false, full: true, ratings: false };
    const result = await loader.runRatingsInWorker(plan, DEFAULT_META, new AbortController().signal, () => {}, true);
    expect(result.meta.updatedAt).toBe(123);
    expect(call.mock.calls.map(([method]) => method)).toEqual(['restore', 'ratings', 'ratingsPage']);
    expect((call.mock.calls[1][1] as unknown[])[1]).toEqual(plan);
    expect(raw.imdb_apply_records).toHaveBeenCalledOnce();
    expect(worker.closed).toHaveBeenCalledOnce();
  });

  it('informa ao worker quando o catálogo vazio pode ser adotado antecipadamente', async () => {
    const call = vi.fn(async (method: string, _args: unknown[]) => {
      if (method === 'restore') return { counts: { live: 0, vod: 0, series: 0 } };
      throw new Error('fim');
    });
    const worker = fake(call);
    await expect(setup(worker).prepareInWorker(source, true, () => {})).rejects.toThrow('fim');
    expect(call.mock.calls.find(([method]) => method === 'refresh')?.[1]).toEqual([source, true, true]);
  });

  it('não solicita buffers quando há várias fontes ou catálogo anterior', async () => {
    for (const multiple of [true, false]) {
      const counts = { live: multiple ? 0 : 1, vod: 0, series: 0 };
      const call = vi.fn(async (method: string, _args: unknown[]) => {
        if (method === 'restore') return { counts };
        throw new Error('fim');
      });
      const worker = fake(call);
      vi.mocked(openWorkerOrFallback).mockResolvedValue(worker as never);
      const core = { raw: { user_json: () => '{}', parsed_cache_epoch: () => 1 }, snapshot: () => ({ counts, sources: multiple ? [source, { ...source, id: 's2' }] : [source] }), dispatch: () => [] };
      const loader = new SourceLoader({ core: core as never, net: {} as never, blobs: new MemoryBlobStore(), store: new Store(new MemoryKV()), nowSec: () => 0, onStatus: () => {}, backgroundCore: true });
      await expect((loader as unknown as { prepareInWorker(s: SourceRecord, manual: boolean, check: () => void): Promise<unknown> }).prepareInWorker(source, true, () => {})).rejects.toThrow('fim');
      expect(call.mock.calls.find(([method]) => method === 'refresh')?.[1]).toEqual([source, true, false]);
    }
  });

  it('reagenda pausa na restauração sem usar fallback local', async () => {
    const call = vi.fn(async (_method: string, _args: unknown[], options: {signal?: AbortSignal}) => {
      if (options?.signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
      return { counts: { live: 0, vod: 0, series: 0 } };
    });
    const worker = fake(call); const loader = setup(worker, true);
    await expect(loader.prepareInWorker(source, false, () => {})).rejects.toThrow('maintenance_deferred');
    // Pausado desde o início: a vaga de worker nem é pedida (o sinal já nasce abortado), então nada é aberto, chamado ou fechado.
    expect(vi.mocked(openWorkerOrFallback)).not.toHaveBeenCalled();
    expect(call).not.toHaveBeenCalled();
    expect(worker.closed).not.toHaveBeenCalled();
  });
  it('retorna fallback se a restauração falhar antes de baixar', async () => {
    const worker = fake(vi.fn(async () => { throw new Error('cache inválido'); }));
    await expect(setup(worker).prepareInWorker(source, false, () => {})).resolves.toBeNull();
    expect(worker.closed).toHaveBeenCalled();
  });
  it('recomeça após falha do worker depois da publicação antecipada', async () => {
    let prepared!: (value: { generation: string; manifest: string }) => void;
    const call = vi.fn(async (method: string) => {
      if (method === 'restore') return { counts: { live: 0, vod: 0, series: 0 } };
      prepared({ generation: 'g', manifest: JSON.stringify({ counts: { live: 0 } }) });
      await Promise.resolve(); await Promise.resolve();
      throw new Error('falha interna do cache');
    });
    const worker = fake(call);
    worker.onCatalogPrepared.mockImplementation(fn => { prepared = fn; });
    const loader = setup(worker) as unknown as SourceLoader;
    vi.spyOn(loader as never, 'readParsed' as never).mockResolvedValue(true as never);
    const retry = vi.spyOn(loader as never, 'retryEarlyCatalog' as never).mockResolvedValue(undefined as never);
    await expect((loader as unknown as { prepareInWorker(s: SourceRecord, manual: boolean, check: () => void): Promise<unknown> }).prepareInWorker(source, false, () => {})).rejects.toThrow('falha interna do cache');
    expect(retry).toHaveBeenCalledOnce();
  });
  it('pausa o worker durante reprodução após a publicação antecipada', async () => {
    let prepared!: (value: { generation: string; manifest: string }) => void;
    let playing = false;
    let aborted = false;
    const call = vi.fn(async (method: string, _args: unknown[], options: { signal?: AbortSignal }) => {
      if (method === 'restore') return { counts: { live: 0, vod: 0, series: 0 } };
      prepared({ generation: 'g', manifest: JSON.stringify({ counts: { live: 0 } }) });
      await Promise.resolve(); await Promise.resolve();
      playing = true;
      await new Promise(resolve => setTimeout(resolve, 300));
      aborted = !!options.signal?.aborted;
      throw new Error('fim de teste');
    });
    const worker = fake(call); worker.onCatalogPrepared.mockImplementation(fn => { prepared = fn; });
    const loader = setup(worker, false, () => false, () => playing) as unknown as SourceLoader;
    vi.spyOn(loader as never, 'readParsed' as never).mockResolvedValue(true as never);
    vi.spyOn(loader as never, 'retryEarlyCatalog' as never).mockResolvedValue(undefined as never);
    await expect((loader as unknown as { prepareInWorker(s: SourceRecord, manual: boolean, check: () => void): Promise<unknown> }).prepareInWorker(source, false, () => {})).rejects.toThrow('fim de teste');
    expect(worker.setRefreshControl).toHaveBeenCalledWith(true, 0);
    expect(aborted).toBe(false);
  });
  it('aguarda o fim da reprodução antes de tentar recuperar a fonte', async () => {
    const worker = fake(vi.fn()); const loader = setup(worker) as unknown as SourceLoader;
    let resume!: () => void;
    const idle = new Promise<void>(resolve => { resume = resolve; });
    vi.spyOn(loader as never, 'waitUntilIdleAfterCommit' as never).mockReturnValue(idle as never);
    const refresh = vi.spyOn(loader, 'refresh').mockResolvedValue({ live: 0, vod: 0, series: 1 });
    const work = (loader as unknown as { retryEarlyCatalog(s: SourceRecord): Promise<void> }).retryEarlyCatalog(source);
    await new Promise(resolve => setTimeout(resolve, 10));
    expect(refresh).not.toHaveBeenCalled();
    resume(); await work;
    expect(refresh).toHaveBeenCalledWith(source, true);
  });
  it('limita a espera e oculta falhas internas da atualização', async () => {
    await expect(waitForPreparedEpisodes(Promise.reject(new Error('detalhe interno')), 20)).rejects.toThrow('Os episódios ainda estão sendo preparados');
    await expect(waitForPreparedEpisodes(new Promise<void>(() => {}), 5)).rejects.toThrow('Tente novamente em instantes');
  });
  it('propaga falha após restauração em vez de tentar fallback', async () => {
    const call = vi.fn(async (method: string) => {
      if (method === 'restore') return { counts: { live: 0, vod: 0, series: 0 } };
      throw new Error('falha após gravação');
    });
    const worker = fake(call);
    await expect(setup(worker).prepareInWorker(source, false, () => {})).rejects.toThrow('falha após gravação');
    expect(call.mock.calls.map(([method]) => method)).toEqual(['restore', 'refresh']);
  });
});
