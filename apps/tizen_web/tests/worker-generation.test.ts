// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import type { HostHandler } from '../src/core/worker-host';
const state = vi.hoisted(() => ({ handlers: {} as Record<string, HostHandler>, steps: [] as string[], abort: false, epg: [] as string[], provider: '', m3u: false }));
vi.mock('../src/core/worker-host', () => ({ serveWorker: (_p: unknown, h: Record<string, HostHandler>) => { state.handlers = h; } }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({ snapshot: () => ({counts:{live:0,vod:0,series:0}}), dispatch: () => [], raw: {} }) }));
vi.mock('../src/core/sources', () => ({ SourceLoader: class {
  constructor(private deps: { onEpgUrls?: (urls: string[]) => void; onProviderEpgUrl?: (url: string) => void; onM3uResult?: (result: { warnings: number; epg_urls: string[] }) => void }) {}
  async loadAllFromCache() {}
  beginGeneration() { state.steps.push('begin'); }
  async refresh() { state.steps.push('refresh'); if (state.m3u) this.deps.onM3uResult?.({ warnings: 2, epg_urls: state.epg }); this.deps.onEpgUrls?.(state.epg); if (state.provider) this.deps.onProviderEpgUrl?.(state.provider); return {live:0,vod:0,series:0}; }
  wasUnchanged() { return false; }
  async waitForParsed() { state.steps.push('parsed'); if (state.abort) state.abort = false; return true; }
  async finishGeneration(_id: string, publish: boolean) { state.steps.push(publish ? 'publish' : 'discard'); }
} }));
vi.mock('../src/core/storage', () => ({ IdbBlobStore: class { async get() { return null; } }, MemoryBlobStore: class {},
  MemoryKV: class {}, Store: class { private values = new Map(); save(k: string,v: unknown) { this.values.set(k,v); } load(k: string,d: unknown) { return this.values.get(k) ?? d; } } }));

it('só troca ponteiro depois do catálogo completo e descarta se cancelado antes', async () => {
  vi.stubGlobal('self', { addEventListener: () => {}, postMessage: () => {} });
  await import('../src/core/core-worker'); const ctl = new AbortController(); const progress = () => {};
  await state.handlers.initialize([], ctl.signal, progress);
  await state.handlers.restore([{ sources: [], backgroundRefresh:true }], ctl.signal, progress);
  const src = { id:'s' }; state.steps = [];
  await state.handlers.refresh([src, false], ctl.signal, progress);
  expect(state.steps).toEqual(['begin', 'refresh', 'parsed', 'publish']);
  state.steps = [];
  const interrupted = new AbortController();
  const loader = state.handlers.refresh([src, false], interrupted.signal, progress);
  interrupted.abort();
  await expect(loader).rejects.toMatchObject({ name:'AbortError' });
  expect(state.steps).toEqual(['begin', 'refresh', 'parsed', 'discard']);
  vi.unstubAllGlobals();
}, 30000);

it('encaminha fontes de guia do worker para M3U e Xtream sem duplicação', async () => {
  vi.stubGlobal('self', { addEventListener: () => {}, postMessage: () => {} });
  await import('../src/core/core-worker');
  const ctl = new AbortController(); const progress = () => {};
  await state.handlers.initialize([], ctl.signal, progress);
  await state.handlers.restore([{ sources: [], backgroundRefresh: true }], ctl.signal, progress);
  state.epg = ['https://example.invalid/xmltv'];
  for (const m3u of [true, false]) {
    state.m3u = m3u;
    const result = await state.handlers.refresh([{ id: 's' }, false], ctl.signal, progress) as { metadata: { warnings: number; epg_urls: string[] } };
    expect(result.metadata).toEqual({ warnings: m3u ? 2 : 0, epg_urls: state.epg });
  }
  state.epg = []; state.provider = 'https://example.invalid/xmltv.php';
  const inferred = await state.handlers.refresh([{ id: 's' }, false], ctl.signal, progress) as { metadata: { provider_epg_url: string } };
  expect(inferred.metadata.provider_epg_url).toBe(state.provider);
  state.provider = '';
  state.epg = []; state.m3u = false;
  vi.unstubAllGlobals();
});
