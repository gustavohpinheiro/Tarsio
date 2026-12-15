import { describe, expect, it, vi } from 'vitest';
import {
  clampSegments, pumpRanges, pumpSegmented, RangeChangedError, SegmentedFallbackError, type RangeFn,
} from '../src/core/imdb';

const wait = (ms: number) => new Promise<void>(r => setTimeout(r, ms));

/** CDN simulada: `latency` ms por pedido (rede independente por faixa), conteúdo i % 251. */
function fakeCdn(size: number, o: { latency?: number; validator?: string; flaky?: (from: number, call: number) => boolean } = {}) {
  const data = new Uint8Array(size).map((_, i) => i % 251);
  const calls: number[] = [];
  let active = 0;
  let maxActive = 0;
  const perOffset = new Map<number, number>();
  const range: RangeFn = async (_url, from, to) => {
    calls.push(from);
    const n = (perOffset.get(from) ?? 0) + 1;
    perOffset.set(from, n);
    active++; maxActive = Math.max(maxActive, active);
    try {
      if (o.latency) await wait(o.latency);
      if (o.flaky?.(from, n)) throw new Error('queda');
      return { bytes: data.slice(from, Math.min(to + 1, size)), total: size, status: 206, start: from, validator: o.validator ?? '"v1"' };
    } finally { active--; }
  };
  return { data, range, calls, maxActive: () => maxActive };
}

describe('pumpSegmented', () => {
  it('limita as faixas à configuração e remonta os bytes em ordem', async () => {
    const cdn = fakeCdn(95, { latency: 3 });
    const got: number[] = [];
    const progress: number[] = [];
    await pumpSegmented('u', c => got.push(...c), { range: cdn.range, chunk: 10, concurrency: 3, onBytes: n => progress.push(n) });
    expect(got).toEqual(Array.from(cdn.data));
    expect(cdn.maxActive()).toBeLessThanOrEqual(3);
    expect(cdn.maxActive()).toBeGreaterThanOrEqual(2);
    expect([...cdn.calls].sort((a, b) => a - b)).toEqual([0, 10, 20, 30, 40, 50, 60, 70, 80, 90]);
    expect(progress[progress.length - 1]).toBe(95);
    expect(progress).toEqual([...progress].sort((a, b) => a - b));
  });

  it('nunca passa de concurrency+1 faixas guardadas (teto de memória) mesmo com consumidor lento', async () => {
    const cdn = fakeCdn(200, { latency: 1 });
    let delivered = 0;
    let maxAhead = 0;
    await pumpSegmented('u', async c => { delivered += c.length; maxAhead = Math.max(maxAhead, cdn.calls.length * 10 - delivered); await wait(2); }, { range: cdn.range, chunk: 10, concurrency: 2 });
    expect(delivered).toBe(200);
    // pedidas - entregues: no máximo a faixa em processamento + 2 à frente (30 bytes)
    expect(maxAhead).toBeLessThanOrEqual(30);
  });

  it('refaz só a faixa que falhou, sem repetir as outras', async () => {
    const cdn = fakeCdn(50, { latency: 1, flaky: (from, call) => from === 20 && call === 1 });
    const got: number[] = [];
    await pumpSegmented('u', c => got.push(...c), { range: cdn.range, chunk: 10, concurrency: 2 });
    expect(got).toEqual(Array.from(cdn.data));
    expect(cdn.calls.filter(f => f === 20).length).toBe(2);
    expect(cdn.calls.filter(f => f === 30).length).toBe(1);
  });

  it('desiste após três falhas da mesma faixa e cancela as demais', async () => {
    const cdn = fakeCdn(50, { latency: 1, flaky: from => from === 20 });
    await expect(pumpSegmented('u', () => {}, { range: cdn.range, chunk: 10, concurrency: 2 })).rejects.toThrow('queda');
    expect(cdn.calls.filter(f => f === 20).length).toBe(3);
  });

  it('recusa arquivo que mudou no meio (ETag diferente) sem repetir a faixa', async () => {
    let call = 0;
    const range: RangeFn = async (_u, from) => ({ bytes: new Uint8Array(10), total: 30, status: 206, start: from, validator: call++ === 0 ? '"a"' : '"b"' });
    await expect(pumpSegmented('u', () => {}, { range, chunk: 10 })).rejects.toBeInstanceOf(RangeChangedError);
    expect(call).toBeLessThanOrEqual(3);
  });

  it('recusa tamanho total diferente em faixa posterior', async () => {
    const range: RangeFn = async (_u, from) => ({ bytes: new Uint8Array(10), total: from === 0 ? 30 : 31, status: 206, start: from, validator: '"a"' });
    await expect(pumpSegmented('u', () => {}, { range, chunk: 10 })).rejects.toThrow('mudou');
  });

  it('servidor que ignora Range cai no fluxo único sem entregar byte nenhum (definitivo)', async () => {
    const got: number[] = [];
    const range: RangeFn = async () => ({ bytes: new Uint8Array([1, 2, 3]), total: 3, status: 200 });
    const error = await pumpSegmented('u', c => got.push(...c), { range, chunk: 2 }).catch(e => e);
    expect(error).toBeInstanceOf(SegmentedFallbackError);
    expect(error.definitive).toBe(true);
    expect(got).toEqual([]);
  });

  it('servidor que limita o tamanho da resposta também cai no fluxo único', async () => {
    const range: RangeFn = async (_u, from) => ({ bytes: new Uint8Array(4), total: 100, status: 206, start: from, validator: '"a"' });
    const error = await pumpSegmented('u', () => {}, { range, chunk: 10 }).catch(e => e);
    expect(error).toBeInstanceOf(SegmentedFallbackError);
    expect(error.definitive).toBe(true);
  });

  it('falha de rede na sondagem é passageira (não marca o servidor como sem Range)', async () => {
    const error = await pumpSegmented('u', () => {}, { range: async () => { throw new Error('queda'); }, chunk: 10 }).catch(e => e);
    expect(error).toBeInstanceOf(SegmentedFallbackError);
    expect(error.definitive).toBe(false);
  });

  it('entrega o cabeçalho da primeira faixa (ETag, data e tamanho) antes dos bytes', async () => {
    const events: string[] = [];
    const range: RangeFn = async (_u, from) => ({ bytes: new Uint8Array(5), total: 5, status: 206, start: from, validator: '"a"', etag: '"a"', lastModified: 'ontem' });
    await pumpSegmented('u', () => events.push('bytes'), { range, chunk: 10, onHead: h => events.push(`${h.total}|${h.etag}|${h.lastModified}`) });
    expect(events).toEqual(['5|"a"|ontem', 'bytes']);
  });

  it('cancelamento interrompe as faixas em voo', async () => {
    const ctl = new AbortController();
    const seen: AbortSignal[] = [];
    const range: RangeFn = (_u, from, _to, signal) => {
      if (signal) seen.push(signal);
      if (from === 0) return Promise.resolve({ bytes: new Uint8Array(10), total: 100, status: 206, start: 0, validator: 'a' });
      return new Promise(() => {});
    };
    const run = expect(pumpSegmented('u', () => {}, { range, chunk: 10, concurrency: 2, signal: ctl.signal })).rejects.toThrow('cancelado');
    await wait(5);
    ctl.abort();
    await run;
    expect(seen.length).toBeGreaterThan(1);
    expect(seen.slice(1).every(s => s.aborted)).toBe(true);
  });

  it('clampSegments: 1 a 3, padrão 2', () => {
    expect([clampSegments(0), clampSegments(1), clampSegments(2), clampSegments(3), clampSegments(9), clampSegments('x'), clampSegments(undefined)]).toEqual([1, 1, 2, 3, 3, 2, 2]);
  });
});

describe('medição: faixa a faixa x segmentado (rede simulada com latência e consumidor lento)', () => {
  it('2 e 3 faixas terminam mais rápido que o fluxo em sequência', async () => {
    const chunk = 10;
    const size = chunk * 16;
    const run = async (mode: 'seq' | number) => {
      const cdn = fakeCdn(size, { latency: 20 });
      const slowSink = () => { const t = Date.now(); while (Date.now() - t < 4) { /* consumidor ocupa a CPU */ } };
      const t0 = performance.now();
      if (mode === 'seq') await pumpRanges('u', slowSink, { range: cdn.range, chunk });
      else await pumpSegmented('u', slowSink, { range: cdn.range, chunk, concurrency: mode });
      return performance.now() - t0;
    };
    await run('seq'); // aquecimento
    const seq = await run('seq');
    const two = await run(2);
    const three = await run(3);
    console.log(`[medição imdb] sequencial=${seq.toFixed(0)}ms  2 faixas=${two.toFixed(0)}ms  3 faixas=${three.toFixed(0)}ms`);
    expect(two).toBeLessThan(seq * 0.75);
    expect(three).toBeLessThan(two * 1.1);
  }, 20_000);
});

vi.setConfig({ testTimeout: 20_000 });
