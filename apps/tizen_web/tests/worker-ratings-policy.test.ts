// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import type { HostHandler } from '../src/core/worker-host';
const state = vi.hoisted(() => ({ handlers: {} as Record<string, HostHandler>, calls: [] as boolean[], queue: 0, now: 0, fullAge: 29, dataset: 0 }));
vi.mock('../src/core/worker-host', () => ({ serveWorker: (_p: unknown, h: Record<string, HostHandler>) => { state.handlers = h; } }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({ snapshot: () => ({counts:{live:0,vod:0,series:0}}), dispatch: () => [],
  raw: { imdb_queue_begin: () => {}, imdb_queue_begin_unrated: (at: number) => { state.dataset = at; }, imdb_queue_step: () => false, imdb_queue_result: () => state.queue,
    imdb_rating_count: () => 1, ratings_auto_plan: (_a: boolean, _u: number, _c: number, full: number, n: number, _k: number, now: number) =>
      JSON.stringify({ redo:false, ratings:false, full:n >= 25 && now - full >= 30 * 86400 }) } }) }));
vi.mock('../src/core/sources', () => ({ SourceLoader: class { async loadAllFromCache() {} } }));
vi.mock('../src/core/storage', () => ({ IdbBlobStore: class { async get() { return null; } }, MemoryBlobStore: class {},
  MemoryKV: class {}, Store: class { private values = new Map(); save(k: string,v: unknown) { this.values.set(k,v); } load(k: string,d: unknown) { return this.values.get(k) ?? d; } } }));
vi.mock('../src/core/imdb', async importOriginal => {
  const original = await importOriginal<typeof import('../src/core/imdb')>();
  return { ...original, ImdbManager: class {
    meta = { auto:true, updatedAt:1, checkedAt:1, fullAt:state.now - state.fullAge * 86400, signature:'' };
    state = { error:null, upToDate:false };
    async run(plan: { full: boolean }) { state.calls.push(plan.full); }
    cancel() {}
  } };
});

it('executa no worker o plano escolhido pelo agendador', async () => {
  state.now = Math.floor(Date.now() / 1000); state.calls = []; state.queue = 100;
  vi.stubGlobal('self', { addEventListener: () => {}, postMessage: () => {} });
  await import('../src/core/core-worker');
  const signal = new AbortController().signal; const progress = () => {};
  await state.handlers.initialize([], signal, progress);
  await state.handlers.restore([{ sources: [] }], signal, progress);
  await state.handlers.ratings([{ auto:true, updatedAt:1, checkedAt:1, fullAt:1, signature:'' }, { redo:false, ratings:true, full:true }], signal, progress);
  expect(state.calls).toEqual([true]);
  vi.unstubAllGlobals();
});
