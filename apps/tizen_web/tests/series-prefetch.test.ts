import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SourceLoader } from '../src/core/sources';
import { NextUpPrefetcher, PROVIDER_TIMEOUT_MS } from '../src/core/nextup';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';

const SOURCE = { id: 'x', name: 'X', kind: 'xtream', url: 'http://prov', username: 'u', secret_ref: null, user_agent: null, refresh_hours: null };

function setup(ids: string[], o: { latency?: number; loaded?: string[] } = {}) {
  const loaded = new Set<string>(o.loaded ?? []);
  const state = { playing: false, active: 0, maxActive: 0, calls: [] as string[], signals: [] as AbortSignal[] };
  const core = {
    seriesInfo: (id: string) => ({ loaded: loaded.has(id) }),
    item: () => ({ kind: 'series' }),
    xtreamUrl: (base: string, _u: string, _p: string, action: string, params: Record<string, string>) => `${base}/${action}?${Object.values(params)[0]}`,
    raw: { load_series_info: (id: string) => { loaded.add(id); } },
  };
  const net = {
    fetchText: vi.fn((url: string, opts: { signal?: AbortSignal } = {}) => new Promise<string>((resolve, reject) => {
      state.calls.push(url);
      if (opts.signal) state.signals.push(opts.signal);
      state.active++; state.maxActive = Math.max(state.maxActive, state.active);
      const timer = setTimeout(() => { state.active--; resolve('{}'); }, o.latency ?? 100);
      opts.signal?.addEventListener('abort', () => { clearTimeout(timer); state.active--; reject(new DOMException('cancelado', 'AbortError')); });
    })),
  };
  const loader = new SourceLoader({
    core, net, store: new Store(new MemoryKV()), blobs: new MemoryBlobStore(), nowSec: () => 1, onStatus: () => undefined,
    homeIds: () => ids, isPlaying: () => state.playing,
  } as never);
  (loader as unknown as { records: Map<string, unknown> }).records.set('x', SOURCE);
  const prefetch = () => (loader as unknown as { prefetchHomeEpisodes(): void }).prefetchHomeEpisodes();
  return { loader, state, net, loaded, prefetch };
}

describe('ensureSeriesInfo: pedido único e cancelável', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('pedidos simultâneos da mesma série compartilham um só get_series_info', async () => {
    const { loader, net } = setup([]);
    const a = loader.ensureSeriesInfo('x:1');
    const b = loader.ensureSeriesInfo('x:1');
    await vi.advanceTimersByTimeAsync(150);
    await Promise.all([a, b]);
    expect(net.fetchText).toHaveBeenCalledTimes(1);
    await loader.ensureSeriesInfo('x:1'); // já carregada: nada
    expect(net.fetchText).toHaveBeenCalledTimes(1);
  });

  it('o sinal chega até a rede; com outro interessado esperando, abortar um não derruba o pedido', async () => {
    const { loader, state } = setup([]);
    const ctlA = new AbortController();
    const a = loader.ensureSeriesInfo('x:1', ctlA.signal);
    const b = loader.ensureSeriesInfo('x:1');
    ctlA.abort();
    await expect(a).rejects.toThrow('cancelado');
    expect(state.signals[0].aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(150);
    await b;
  });

  it('se todos os interessados desistem, o pedido de rede é abortado', async () => {
    const { loader, state } = setup([]);
    const ctl = new AbortController();
    const a = expect(loader.ensureSeriesInfo('x:1', ctl.signal)).rejects.toThrow();
    ctl.abort();
    await a;
    expect(state.signals[0].aborted).toBe(true);
    expect(state.active).toBe(0);
  });
});

describe('pré-busca das listas de episódios da casa: fila serial', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('um de cada vez, pulando séries já carregadas', async () => {
    const { prefetch, state } = setup(['x:1', 'x:2', 'x:3', 'x:4'], { loaded: ['x:2'] });
    prefetch();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(state.calls.map(u => u.split('?')[1])).toEqual(['1', '3', '4']);
    expect(state.maxActive).toBe(1);
  });

  it('enquanto algo toca não pede nada; ao parar, a fila retoma sozinha', async () => {
    const { prefetch, state } = setup(['x:1', 'x:2']);
    state.playing = true;
    prefetch();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(state.calls).toEqual([]);
    state.playing = false;
    await vi.advanceTimersByTimeAsync(SourceLoader.HOME_PREFETCH_RETRY_MS + 1_000);
    expect(state.calls.length).toBe(2);
    expect(state.maxActive).toBe(1);
  });

  it('teto por rodada: só HOME_PREFETCH_PER_ROUND por rodada, o resto na seguinte', async () => {
    const ids = Array.from({ length: 9 }, (_, i) => `x:${i + 1}`);
    const { prefetch, state } = setup(ids);
    prefetch();
    await vi.advanceTimersByTimeAsync(SourceLoader.HOME_PREFETCH_PER_ROUND * 100 + 50);
    expect(state.calls.length).toBe(SourceLoader.HOME_PREFETCH_PER_ROUND);
    await vi.advanceTimersByTimeAsync(SourceLoader.HOME_PREFETCH_RETRY_MS + 1_000);
    expect(state.calls.length).toBe(9);
    expect(state.maxActive).toBe(1);
  });

  it('tempo limite curto: aborta o pedido lento e segue para a próxima série', async () => {
    const { prefetch, state } = setup(['x:1', 'x:2'], { latency: SourceLoader.HOME_PREFETCH_TIMEOUT_MS * 3 });
    prefetch();
    await vi.advanceTimersByTimeAsync(SourceLoader.HOME_PREFETCH_TIMEOUT_MS + 100);
    expect(state.signals[0].aborted).toBe(true);
    expect(state.calls.length).toBe(2); // a segunda começou só depois da primeira terminar de verdade
    expect(state.maxActive).toBe(1);
  });

  it('abortHomePrefetch (reprodução começou) cancela o pedido em andamento e não abre outro enquanto toca', async () => {
    const { loader, prefetch, state } = setup(['x:1', 'x:2', 'x:3']);
    prefetch();
    await vi.advanceTimersByTimeAsync(10);
    expect(state.active).toBe(1);
    state.playing = true;
    loader.abortHomePrefetch();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(state.signals[0].aborted).toBe(true);
    expect(state.calls.length).toBe(1);
    expect(state.active).toBe(0);
  });
});

describe('trava global de pré-busca ao provedor (NextUp + fila da Início + chamador sem sinal)', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('no máximo 1 pedido simultâneo ao provedor, e 0 durante a reprodução', async () => {
    const { loader, state, prefetch } = setup(['x:h1', 'x:h2'], { latency: 60_000 });
    const next = new NextUpPrefetcher({
      isPlaying: () => state.playing,
      now: () => Date.now(),
      plan: () => ['x:n1', 'x:n2'].map(id => ({ key: 'series:' + id, cls: 'provider' as const, run: (signal: AbortSignal) => loader.prefetchSeriesInfo(id, signal) })),
    });
    // chamador SEM sinal (ex.: tela) já espera a mesma série que o NextUp vai pedir
    const user = loader.ensureSeriesInfo('x:n1').catch(() => undefined);
    void user;
    void next.run();
    prefetch(); // a fila da Início tenta ao mesmo tempo
    await vi.advanceTimersByTimeAsync(PROVIDER_TIMEOUT_MS + 500); // tempo limite do NextUp
    expect(state.maxActive).toBe(1);
    expect(next.maxProviderActive).toBe(1);
    // reprodução começa: tudo da pré-busca é cancelado, inclusive o que o chamador sem sinal compartilhava
    state.playing = true;
    loader.abortHomePrefetch();
    next.abortProvider();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(state.active).toBe(0);
    const callsAtPlay = state.calls.length;
    await vi.advanceTimersByTimeAsync(60_000);
    void next.run();
    prefetch();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(state.calls.length).toBe(callsAtPlay);
    expect(state.active).toBe(0);
    expect(state.maxActive).toBe(1);
  });

  it('a trava só solta quando o pedido real termina (depois de abortar, o próximo espera assentar)', async () => {
    const { loader, state } = setup([], { latency: 20_000 });
    const ctl = new AbortController();
    const first = loader.prefetchSeriesInfo('x:1', ctl.signal).catch(() => 'fim');
    await vi.advanceTimersByTimeAsync(10);
    await expect(loader.prefetchSeriesInfo('x:2', new AbortController().signal)).rejects.toMatchObject({ busy: true });
    ctl.abort();
    await first;
    expect(state.active).toBe(0);
    const second = loader.prefetchSeriesInfo('x:2', new AbortController().signal);
    await vi.advanceTimersByTimeAsync(20_100);
    await second;
    expect(state.maxActive).toBe(1);
  });
});
