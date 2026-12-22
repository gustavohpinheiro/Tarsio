// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  clampSegments, NetworkTimeoutError, pumpRanges, pumpSegmented, RangeChangedError, SegmentedFallbackError, xhrRange, type RangeFn,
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


describe('medição: faixa a faixa x segmentado (rede simulada com latência e consumidor lento, relógio falso)', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('2 e 3 faixas terminam mais rápido que o fluxo em sequência', async () => {
    const chunk = 10;
    const size = chunk * 16;
    const run = async (mode: 'seq' | number) => {
      const cdn = fakeCdn(size, { latency: 20 });
      // o consumidor "gasta" 4 ms de relógio falso por faixa, enquanto as outras faixas seguem chegando
      const slowSink = () => { vi.advanceTimersByTime(4); };
      const t0 = Date.now();
      let done = false;
      const p = mode === 'seq'
        ? pumpRanges('u', slowSink, { range: cdn.range, chunk })
        : pumpSegmented('u', slowSink, { range: cdn.range, chunk, concurrency: mode });
      void p.then(() => { done = true; }, () => { done = true; });
      while (!done) await vi.advanceTimersByTimeAsync(1);
      await p;
      return Date.now() - t0;
    };
    const seq = await run('seq');
    const two = await run(2);
    const three = await run(3);
    console.log(`[medição imdb] sequencial=${seq}ms  2 faixas=${two}ms  3 faixas=${three}ms (relógio falso)`);
    expect(two).toBeLessThan(seq * 0.75);
    expect(three).toBeLessThanOrEqual(two);
  });
});

describe('prazo de silêncio da rede (não do pedido inteiro)', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  const slowRange = (progressEvery: number | null, totalMs: number): RangeFn => (_u, from, to, _s, onProgress) => new Promise((resolve) => {
    if (progressEvery) for (let t = progressEvery; t < totalMs; t += progressEvery) setTimeout(() => onProgress?.(), t);
    setTimeout(() => resolve({ bytes: new Uint8Array(Math.min(to + 1, 20) - from), total: 20, status: 206, start: from, validator: '"v"' }), totalMs);
  });

  it('faixa lenta que continua recebendo dados passa de 30 s sem estourar', async () => {
    const got: number[] = [];
    const run = pumpRanges('u', c => got.push(...c), { range: slowRange(10_000, 70_000), chunk: 20 });
    await vi.advanceTimersByTimeAsync(71_000);
    await run;
    expect(got.length).toBe(20);
  });

  it('segmentado: faixas lentas com progresso também não estouram', async () => {
    const run = pumpSegmented('u', () => {}, { range: slowRange(10_000, 45_000), chunk: 10, concurrency: 2 });
    await vi.advanceTimersByTimeAsync(200_000);
    await run;
  });

  it('silêncio de 30 s ainda estoura com NetworkTimeoutError', async () => {
    const run = expect(pumpRanges('u', () => {}, { range: slowRange(null, 120_000), chunk: 20 })).rejects.toBeInstanceOf(NetworkTimeoutError);
    await vi.advanceTimersByTimeAsync(100_000); // 3 tentativas de 30 s de silêncio
    await run;
  });

  it('xhrRange: prazo reinicia a cada onprogress e estoura sem dados', async () => {
    const xhrs: { onprogress?: (() => void) | null; aborted: boolean }[] = [];
    class FakeXhr {
      readyState = 0; status = 206; response = new ArrayBuffer(0); responseType = ''; aborted = false;
      onreadystatechange: (() => void) | null = null; onload: (() => void) | null = null; onerror: (() => void) | null = null;
      onabort: (() => void) | null = null; onprogress: (() => void) | null = null;
      open() {} setRequestHeader() {} getResponseHeader() { return null; }
      abort() { this.aborted = true; this.onabort?.(); }
      send() { xhrs.push(this); }
    }
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    try {
      const alive = xhrRange('u', 0, 9);
      await vi.advanceTimersByTimeAsync(25_000);
      xhrs[0].onprogress?.();
      await vi.advanceTimersByTimeAsync(25_000); // 50 s no total, mas 25 s desde o último dado
      expect(xhrs[0].aborted).toBe(false);
      const stalled = expect(alive).rejects.toBeInstanceOf(NetworkTimeoutError);
      await vi.advanceTimersByTimeAsync(6_000);
      await stalled;
      expect(xhrs[0].aborted).toBe(true);
    } finally { vi.unstubAllGlobals(); }
  });
});

vi.setConfig({ testTimeout: 20_000 });