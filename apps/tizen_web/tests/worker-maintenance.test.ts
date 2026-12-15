import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { SourceRecord } from '../src/types';
import { SourceLoader } from '../src/core/sources';
import { openWorkerOrFallback } from '../src/core/worker-rpc';
import { DEFAULT_META } from '../src/core/imdb';

vi.mock('../src/core/worker-rpc', async importOriginal => ({
  ...(await importOriginal<typeof import('../src/core/worker-rpc')>()), openWorkerOrFallback: vi.fn(),
}));

const source: SourceRecord = { id:'s', name:'teste', kind:'m3u_url', url:'http://example.invalid/list',
  username:null, secret_ref:null, user_agent:null, refresh_hours:24 };
function setup(worker: object, paused = false) {
  vi.mocked(openWorkerOrFallback).mockResolvedValue(worker as never);
  const core = { raw: { user_json: () => '{}', parsed_cache_epoch: () => 1 },
    snapshot: () => ({ counts: { live: 0, vod: 0, series: 0 } }) };
  const loader = new SourceLoader({ core: core as never, net: {} as never, blobs: new MemoryBlobStore(),
    store: new Store(new MemoryKV()), nowSec: () => 0, onStatus: () => {}, backgroundCore: true,
    refreshControl: () => ({ paused, bytesPerSecond: 0, allowDuringPlayback: true }) });
  return loader as unknown as { prepareInWorker(s: SourceRecord, manual: boolean, check: () => void): Promise<unknown> };
}
const fake = (call: ReturnType<typeof vi.fn>) => ({ call, close: vi.fn(), confirmShrink: vi.fn(),
  subscribeProgress: vi.fn(), setRefreshControl: vi.fn() });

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
    expect(worker.close).toHaveBeenCalledOnce();
  });

  it('reagenda pausa na restauração sem usar fallback local', async () => {
    const call = vi.fn(async (_method: string, _args: unknown[], options: {signal?: AbortSignal}) => {
      if (options?.signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
      return { counts: { live: 0, vod: 0, series: 0 } };
    });
    const worker = fake(call); const loader = setup(worker, true);
    await expect(loader.prepareInWorker(source, false, () => {})).rejects.toThrow('maintenance_deferred');
    expect(call).toHaveBeenCalledTimes(1); expect(worker.close).toHaveBeenCalled();
  });
  it('retorna fallback se a restauração falhar antes de baixar', async () => {
    const worker = fake(vi.fn(async () => { throw new Error('cache inválido'); }));
    await expect(setup(worker).prepareInWorker(source, false, () => {})).resolves.toBeNull();
    expect(worker.close).toHaveBeenCalled();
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