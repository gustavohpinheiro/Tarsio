// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import type { BlobStore } from '../src/core/storage';
import type { EngineApi } from '../src/types';
import { EpgManager } from '../src/core/epg';
import { Core } from '../src/core/engine';
import { Net } from '../src/core/net';
import { MemoryKV, Store } from '../src/core/storage';
import type { WorkerRpc } from '../src/core/worker-rpc';

type NodeEngine = EngineApi & { free(): void };
const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => NodeEngine };
const state = vi.hoisted(() => ({ store: null as unknown, raw: null as unknown }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({ raw: state.raw, snapshot: () => ({}) }) }));
vi.mock('../src/core/storage', async (original) => {
  const actual = await original<typeof import('../src/core/storage')>();
  const shared = new actual.MemoryBlobStore();
  state.store = shared;
  class SharedBlobs { constructor() { return shared as unknown as SharedBlobs; } }
  return { ...actual, IdbBlobStore: SharedBlobs };
});

const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const now = 1_750_000_000;
const xml = `<tv><channel id="42"><display-name>Aurora</display-name></channel><channel id="99"><display-name>VEGA</display-name></channel>`
  + `<programme channel="42" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Jornal</title></programme>`
  + `<programme channel="99" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Novela</title></programme></tv>`;
const playlist = '#EXTM3U\n#EXTINF:-1,Aurora FHD [L]\nhttps://painel.invalid/live/usuario/senha/42.ts\n#EXTINF:-1,VEGA HD\nhttps://painel.invalid/live/usuario/senha/99.ts\n';
const guideUrl = 'https://guia.invalid/xmltv.xml';

/** Porta que liga o servidor SERIAL REAL do worker (`serveWorker`) ao gerenciador, sem mocks do host. */
function realHostWorkers() {
  const listeners = new Set<EventListener>();
  const replies = new Map<number, { resolve(v: unknown): void; reject(e: Error): void }>();
  const port = {
    postMessage(message: { type: string; id: number; value?: unknown; message?: string }) {
      const waiting = replies.get(message.id);
      if (!waiting) return;
      if (message.type === 'result') { replies.delete(message.id); waiting.resolve(message.value); }
      else if (message.type === 'failure') { replies.delete(message.id); waiting.reject(new Error(message.message)); }
    },
    addEventListener(_type: string, listener: EventListener) { listeners.add(listener); },
    removeEventListener(_type: string, listener: EventListener) { listeners.delete(listener); },
  };
  const dispatch = (data: unknown) => { for (const listener of [...listeners]) listener({ data } as unknown as Event); };
  let next = 1;
  const worker = {
    call: (method: string, args: unknown[] = []) => new Promise((resolve, reject) => {
      const id = next++; replies.set(id, { resolve, reject }); dispatch({ type: 'call', id, method, args });
    }),
    setRefreshControl: (paused: boolean, bytesPerSecond: number) => dispatch({ type: 'refresh_control', paused, bytesPerSecond }),
  } as unknown as WorkerRpc;
  const opens = { count: 0, inUse: 0 };
  return { port, worker, opens, pool: { use: async <T,>(run: (w: WorkerRpc) => Promise<T>) => { opens.count++; opens.inUse++; try { return await run(worker); } finally { opens.inUse--; } }, close: () => undefined } };
}

afterEach(() => { vi.unstubAllGlobals(); });

describe('guia pausado por reprodução com o host serial real do worker', () => {
  it('nenhum fetch durante a reprodução, o casamento termina com o download pausado e o download recomeça depois', async () => {
    const host = realHostWorkers();
    state.raw = new wasm.Engine();
    vi.stubGlobal('self', host.port);
    vi.stubGlobal('Worker', class {});
    await import('../src/core/core-worker');
    await (host.worker as unknown as { call(m: string, a: unknown[]): Promise<unknown> }).call('initialize', []);

    let playing = false;
    let fetches = 0; let fetchesWhilePlaying = 0; let stall = false;
    vi.stubGlobal('fetch', async (_url: string, init?: { signal?: AbortSignal }) => {
      fetches++;
      if (playing) fetchesWhilePlaying++;
      if (!stall) return new Response(xml, { status: 200, headers: { ETag: '"v1"' } });
      // Resposta que nunca termina: pedaços pequenos até a conexão ser abortada.
      let timer: ReturnType<typeof setInterval> | undefined;
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          timer = setInterval(() => { try { controller.enqueue(new TextEncoder().encode('<!-- ainda baixando -->')); } catch { /* fechado */ } }, 20);
          init?.signal?.addEventListener('abort', () => { clearInterval(timer); try { controller.error(new DOMException('abort', 'AbortError')); } catch { /* fechado */ } });
        },
        cancel() { clearInterval(timer); },
      });
      return new Response(body, { status: 200, headers: { ETag: '"v2"' } });
    });

    const blobs = state.store as BlobStore; const store = new Store(new MemoryKV());
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('painel', new TextEncoder().encode(playlist), null);
    const mgr = new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => playing, onUserDataChanged: () => {}, net: new Net(), guideWorkers: host.pool });
    const [source] = await mgr.addSource('Guia', guideUrl);
    expect(mgr.sources()[0].programme_count).toBe(2);

    // Segunda atualização: o servidor passa a entregar sem fim e, no meio, a reprodução começa.
    stall = true;
    const refreshing = mgr.refreshSource(source.id, true);
    await new Promise(resolve => setTimeout(resolve, 300));
    expect(fetches).toBe(2);
    playing = true;
    const before = fetches;
    // O worker é serial: se o download pausado o prendesse, o casamento nunca terminaria.
    const matched = await Promise.race([mgr.rematch().then(() => true), new Promise<boolean>(resolve => setTimeout(() => resolve(false), 5000))]);
    expect(matched).toBe(true);
    await new Promise(resolve => setTimeout(resolve, 800));
    expect(fetches).toBe(before);
    expect(fetchesWhilePlaying).toBe(0);
    expect(host.opens.inUse).toBe(0);

    // A reprodução termina: o download recomeça e conclui.
    stall = false; playing = false;
    await refreshing;
    expect(fetches).toBeGreaterThan(before);
    expect(mgr.sources()[0].programme_count).toBe(2);
    mgr.dispose();
  }, 30000);
});
