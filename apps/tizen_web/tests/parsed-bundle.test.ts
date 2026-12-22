// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { ParsedBundleWorker, ParsedBundleWorkerPool, ParsedBundleWriter, readParsedBundle } from '../src/core/parsed-bundle';

describe('cache agrupado', () => {
  it('verifica versão, tamanho e checksum antes de entregar páginas', async () => {
    const writer = new ParsedBundleWriter(null);
    await writer.push('vod', new TextEncoder().encode('{"rows":[1]}'));
    await writer.push('metadata', new TextEncoder().encode('{"cats":[]}'));
    const bytes = await writer.finish();
    const seen: string[] = [];
    await readParsedBundle(bytes, null, (kind, page) => seen.push(kind + page));
    expect(seen).toEqual(['vod{"rows":[1]}', 'metadata{"cats":[]}']);
    for (const change of [(b: Uint8Array) => { b[0] ^= 1; }, (b: Uint8Array) => { b[4] ^= 1; }, (b: Uint8Array) => { b[b.length - 1] ^= 1; }]) {
      const bad = bytes.slice(); change(bad); const push = vi.fn();
      await expect(readParsedBundle(bad, null, push)).rejects.toThrow();
      expect(push).not.toHaveBeenCalled();
    }
  });

  it('entrega páginas em ordem por lotes e mantém pausas para priorização', async () => {
    const limits: number[] = [];
    class FakeWorker {
      listeners = new Map<string, Set<EventListener>>();
      pos = 0;
      addEventListener(type: string, fn: EventListener) { const set = this.listeners.get(type) ?? new Set<EventListener>(); set.add(fn); this.listeners.set(type, set); }
      removeEventListener(type: string, fn: EventListener) { this.listeners.get(type)?.delete(fn); }
      terminate() {}
      postMessage(msg: { id: number; method: string; limit?: number }) {
        let value: unknown = true;
        if (msg.method === 'next') {
          limits.push(msg.limit!);
          const pages = [];
          while (this.pos < 10 && pages.length < msg.limit!) pages.push({ kind: 'vod', json: String(this.pos++) });
          value = { pages, done: this.pos === 10 };
        }
        queueMicrotask(() => { for (const fn of this.listeners.get('message') ?? []) fn({ data: { id: msg.id, value } } as MessageEvent); });
      }
    }
    vi.stubGlobal('window', {});
    vi.stubGlobal('Worker', FakeWorker);
    try {
      const worker = await ParsedBundleWorker.open();
      expect(worker).not.toBeNull();
      const pages: string[] = [];
      let yields = 0;
      await worker!.read(new Uint8Array([1]), (_kind, json) => { pages.push(json); }, undefined, async () => { if (yields === 0) expect(limits).toEqual([1]); yields++; });
      worker!.close();
      expect(pages).toEqual(Array.from({ length: 10 }, (_, i) => String(i)));
      expect(limits).toEqual([1, 8, 8]);
      expect(yields).toBe(9);
    } finally { vi.unstubAllGlobals(); }
  });

  it('reutiliza leitores entre partes e isola a priorização aninhada', async () => {
    const first = { close: vi.fn() } as unknown as ParsedBundleWorker;
    const second = { close: vi.fn() } as unknown as ParsedBundleWorker;
    const open = vi.fn().mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    const pool = new ParsedBundleWorkerPool(open);
    expect(await pool.acquire()).toBe(first);
    expect(await pool.acquire()).toBe(second);
    pool.release(second, true);
    expect(second.close).toHaveBeenCalledOnce();
    pool.release(first, true);
    expect(await pool.acquire()).toBe(first);
    pool.close();
    expect(first.close).toHaveBeenCalledOnce();
    expect(open).toHaveBeenCalledTimes(2);
    const retry = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce(first);
    const retryPool = new ParsedBundleWorkerPool(retry);
    expect(await retryPool.acquire()).toBeNull();
    expect(await retryPool.acquire()).toBe(first);
    retryPool.close();
  });

  it('agrupa buffers sem alterar o formato ou perder quadros nas fronteiras', async () => {
    const normal = new ParsedBundleWriter(null);
    const compact = new ParsedBundleWriter(null, true);
    const encoder = new TextEncoder();
    for (let i = 0; i < 1000; i++) {
      const page = encoder.encode(JSON.stringify({ rows: [i, 'x'.repeat(i % 301)] }));
      await normal.push('vod', page);
      await compact.push('vod', page);
    }
    expect(await compact.finish()).toEqual(await normal.finish());
  });
});

