import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { gzipSync } from 'node:zlib';
import type { HostHandler } from '../src/core/worker-host';
import type { EngineApi } from '../src/types';

type NodeEngine = EngineApi & { free(): void };
const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => NodeEngine };
const state = vi.hoisted(() => ({ handlers: {} as Record<string, HostHandler>, raw: null as unknown }));
vi.mock('../src/core/worker-host', () => ({ serveWorker: (_port: unknown, handlers: Record<string, HostHandler>) => { state.handlers = handlers; } }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({ raw: state.raw, snapshot: () => ({}) }) }));

const signal = new AbortController().signal;
const progress = () => undefined;
const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const now = 1_750_000_000;
const xml = `<?xml version="1.0"?><tv><channel id="42"><display-name>Canal Exemplo</display-name></channel><channel id="99"><display-name>Canal Exemplo</display-name></channel>`
  + `<programme channel="42" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Jornal</title></programme>`
  + `<programme channel="42" start="${ts(now - 9 * 86400)}" stop="${ts(now - 9 * 86400 + 600)}"><title>Antigo demais</title></programme>`
  + `<programme channel="99" start="${ts(now + 4 * 86400)}" stop="${ts(now + 4 * 86400 + 600)}"><title>Futuro demais</title></programme></tv>`;
const streamOf = (bytes: Uint8Array, size: number) => new ReadableStream<Uint8Array>({
  start(controller) { for (let i = 0; i < bytes.length; i += size) controller.enqueue(bytes.slice(i, i + size)); controller.close(); },
});

afterEach(() => { vi.unstubAllGlobals(); });

describe('guia XMLTV em fluxo no Worker', () => {
  it('importa em pedaços, guarda só a janela útil e a interface adota as páginas sem o XML inteiro', async () => {
    const main = new wasm.Engine(); const worker = new wasm.Engine();
    state.raw = worker;
    vi.stubGlobal('self', {});
    await import('../src/core/core-worker');
    await state.handlers.initialize([], signal, progress);
    main.load_m3u('painel', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Canal Exemplo FHD [L]\nhttps://painel.invalid/live/usuario/senha/42.ts\n#EXTINF:-1,Canal Qualquer\nhttps://painel.invalid/live/usuario/senha/7.ts\n'), null);
    main.epg_add_source!('Automático do provedor', 'https://painel.invalid/xmltv.php?username=usuario&password=senha');
    const source = (JSON.parse(main.epg_sources_json!()) as Array<{ id: string }>)[0];
    const calls: Array<Record<string, string>> = [];
    const body = gzipSync(Buffer.from(xml));
    vi.stubGlobal('fetch', async (_url: string, init?: { headers?: Record<string, string> }) => {
      calls.push(init?.headers ?? {});
      if (init?.headers?.['If-None-Match'] === '"v1"') return new Response(null, { status: 304, headers: { ETag: '"v1"' } });
      return new Response(streamOf(body, 7), { status: 200, headers: { ETag: '"v1"', 'Content-Length': String(body.length) } });
    });
    const input = { id: source.id, url: 'https://painel.invalid/xmltv.php?username=usuario&password=senha', user: main.user_json(), now, cached: false };
    const result = await state.handlers.epgStream([input], signal, progress) as { unchanged: boolean; stats: { epg_channels: number; kept: number }; meta: { etag?: string } };
    expect(result.unchanged).toBe(false);
    expect(result.stats).toMatchObject({ epg_channels: 2, kept: 1 });
    expect(result.meta.etag).toBe('"v1"');
    // A janela publicada contém só o que o app usa.
    const pages = JSON.parse(await state.handlers.epgPage([source.id, 0, 8], signal, progress) as string) as Array<{ channel: { id: string }; programmes: Array<{ title: string }> }>;
    expect(pages.map(p => p.channel.id)).toEqual(['42', '99']);
    expect(pages[0].programmes.map(p => p.title)).toEqual(['Jornal']);
    expect(pages[1].programmes).toEqual([]);
    // A interface adota as páginas e casa o canal pelo identificador do stream, sem tvg-id.
    main.epg_stream_begin!(source.id, now - 6 * 3600, now + 3 * 86400, now);
    main.epg_adopt_page!(JSON.stringify(pages));
    main.epg_adopt_end!();
    while (main.epg_import_source_step!(8)) { /* fatias */ }
    main.epg_import_source_finish!(now);
    main.epg_rematch!();
    const rows = JSON.parse(main.epg_binding_page!(0, 16)) as { rows: unknown[] };
    expect(rows.rows.length).toBe(2);
    // Revalidação: o servidor responde 304 e nada é reimportado.
    const again = await state.handlers.epgStream([{ ...input, cached: true, prior: { etag: '"v1"', size: body.length } }], signal, progress) as { unchanged: boolean };
    expect(again.unchanged).toBe(true);
    expect(calls[1]['If-None-Match']).toBe('"v1"');
    main.free(); worker.free();
  }, 30000);
});
