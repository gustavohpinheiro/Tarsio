// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { gzipSync } from 'node:zlib';
import type { HostHandler } from '../src/core/worker-host';
import type { EngineApi } from '../src/types';

type NodeEngine = EngineApi & { free(): void };
const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => NodeEngine };
const state = vi.hoisted(() => ({ handlers: {} as Record<string, HostHandler>, raw: null as unknown, store: null as unknown }));
vi.mock('../src/core/worker-host', () => ({ serveWorker: (_port: unknown, handlers: Record<string, HostHandler>) => { state.handlers = handlers; } }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({ raw: state.raw, snapshot: () => ({}) }) }));
// O worker grava a janela no IndexedDB; nos testes o "IndexedDB" é uma memória compartilhada.
vi.mock('../src/core/storage', async (original) => {
  const actual = await original<typeof import('../src/core/storage')>();
  const shared = new actual.MemoryBlobStore();
  state.store = shared;
  class SharedBlobs { constructor() { return shared as unknown as SharedBlobs; } }
  return { ...actual, IdbBlobStore: SharedBlobs };
});

const signal = new AbortController().signal;
const progress = () => undefined;
const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const now = 1_750_000_000;
const xml = `<?xml version="1.0"?><tv><channel id="42"><display-name>Aurora</display-name></channel><channel id="99"><display-name>VEGA</display-name></channel>`
  + `<programme channel="42" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Jornal</title></programme>`
  + `<programme channel="42" start="${ts(now - 9 * 86400)}" stop="${ts(now - 9 * 86400 + 600)}"><title>Antigo demais</title></programme>`
  + `<programme channel="99" start="${ts(now + 4 * 86400)}" stop="${ts(now + 4 * 86400 + 600)}"><title>Futuro demais</title></programme></tv>`;
const streamOf = (bytes: Uint8Array, size: number) => new ReadableStream<Uint8Array>({
  start(controller) { for (let i = 0; i < bytes.length; i += size) controller.enqueue(bytes.slice(i, i + size)); controller.close(); },
});
const playlist = '#EXTM3U\n#EXTINF:-1,Aurora FHD [L]\nhttps://painel.invalid/live/usuario/senha/42.ts\n#EXTINF:-1,Canal Qualquer\nhttps://outro.invalid/live/outrouser/senha/99.ts\n';
const listUrl = 'https://painel.invalid/xmltv.php?username=usuario&password=senha';

afterEach(() => { vi.unstubAllGlobals(); });

describe('guia XMLTV em fluxo no Worker', () => {
  it('importa em pedaços, grava a janela útil no IndexedDB e casa só pelo mesmo painel via buffers', async () => {
    const main = new wasm.Engine(); const worker = new wasm.Engine();
    state.raw = worker;
    vi.stubGlobal('self', {});
    await import('../src/core/core-worker');
    await state.handlers.initialize([], signal, progress);
    main.load_m3u('painel', new TextEncoder().encode(playlist), null);
    main.epg_register_provider_source!('epg-secret://epg-provider:k', listUrl);
    const source = (JSON.parse(main.epg_sources_json!()) as Array<{ id: string; panel?: string }>)[0];
    expect(source.panel).toMatch(/^painel\.invalid\|/);
    expect(JSON.stringify(source)).not.toContain('usuario');
    const calls: Array<Record<string, string>> = [];
    const body = gzipSync(Buffer.from(xml));
    vi.stubGlobal('fetch', async (_url: string, init?: { headers?: Record<string, string> }) => {
      calls.push(init?.headers ?? {});
      if (init?.headers?.['If-None-Match'] === '"v1"') return new Response(null, { status: 304, headers: { ETag: '"v1"' } });
      return new Response(streamOf(body, 7), { status: 200, headers: { ETag: '"v1"', 'Content-Length': String(body.length) } });
    });
    const input = { id: source.id, url: listUrl, user: main.user_json(), now, cached: false, generation: '1-a' };
    const result = await state.handlers.epgStream([input], signal, progress) as { unchanged: boolean; pages: number; stats: { epg_channels: number; kept: number }; meta: { etag?: string } };
    expect(result.unchanged).toBe(false);
    expect(result.stats).toMatchObject({ epg_channels: 2, kept: 1 });
    expect(result.meta.etag).toBe('"v1"');
    // A janela (só o que o app usa) está no armazenamento, escrita pelo próprio worker.
    const store = state.store as { get(key: string): Promise<Uint8Array | null> };
    const page = JSON.parse(new TextDecoder().decode((await store.get(`epg-window:${source.id}:1-a:0`))!)) as Array<{ channel: { id: string }; programmes: Array<{ title: string }> }>;
    expect(page.map(p => p.channel.id)).toEqual(['42', '99']);
    expect(page[0].programmes.map(p => p.title)).toEqual(['Jornal']);
    expect(page[1].programmes).toEqual([]);
    // A interface adota as páginas guardadas.
    main.epg_stream_begin!(source.id, now - 6 * 3600, now + 3 * 86400, now);
    main.epg_adopt_page!(JSON.stringify(page));
    main.epg_adopt_end!();
    while (main.epg_import_source_step!(8)) { /* fatias */ }
    main.epg_import_source_finish!(now);
    // Casamento no worker com buffers transferidos: id de stream só vale para o canal do MESMO painel.
    const ensured = await state.handlers.epgEnsure([{ user: main.user_json(), now, sources: [{ id: source.id, generation: '1-a', pages: result.pages }] }], signal, progress);
    expect(ensured).toBe(1);
    const batch = JSON.parse(main.epg_channels_for_match!(0, 16, false)) as { channels: Array<{ url: string }> };
    expect(JSON.stringify(batch)).not.toContain('senha');
    const bytes = new TextEncoder().encode(JSON.stringify(batch.channels));
    const rows = JSON.parse(await state.handlers.epgMatch([bytes.buffer], signal, progress) as string) as Array<{ channel_id: string; binding: { epg_id: string; method: string } | null }>;
    expect(rows).toHaveLength(2);
    expect(rows[0].binding).toMatchObject({ epg_id: '42' });
    // O canal de outro painel (id 99 coincidente com o VEGA do guia) não é ligado por coincidência numérica.
    expect(rows[1].binding).toBeNull();
    // Revalidação: o servidor responde 304 e nada é reimportado.
    const again = await state.handlers.epgStream([{ ...input, cached: true, prior: { etag: '"v1"', size: body.length }, generation: '2-b' }], signal, progress) as { unchanged: boolean };
    expect(again.unchanged).toBe(true);
    expect(calls[1]['If-None-Match']).toBe('"v1"');
    main.free(); worker.free();
  }, 30000);
});
