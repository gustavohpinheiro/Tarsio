// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { createRequire } from 'node:module';
import { importGuideStream, isPausedForPlayback, type GuideStreamHooks } from '../src/core/epg-stream';
import { Net, type FetchLike } from '../src/core/net';
import type { EngineApi } from '../src/types';

const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };
const now = 1_750_000_000;
const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const CHANNELS = 300;
const xml = '<tv>' + Array.from({ length: CHANNELS }, (_, i) => `<channel id="c${i}"><display-name>Canal ${i}</display-name></channel>`
  + `<programme channel="c${i}" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Programa ${i}</title></programme>`).join('') + '</tv>';
const bytes = new TextEncoder().encode(xml);

interface Connection { range: string | undefined; ifRange: string | undefined; status: number; aborted: boolean; delivered: number }
function server(options: { ranges: boolean; encoded?: boolean; etags?: string[] }) {
  const connections: Connection[] = [];
  const fetchImpl: FetchLike = async (_url, init) => {
    const range = init?.headers?.Range; const ifRange = init?.headers?.['If-Range'];
    const match = range ? /^bytes=(\d+)-$/.exec(range) : null;
    const from = options.ranges && match ? Number(match[1]) : 0;
    const connection: Connection = { range, ifRange, status: from > 0 ? 206 : 200, aborted: false, delivered: 0 };
    connections.push(connection);
    let position = from;
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        if (init?.signal?.aborted) { connection.aborted = true; controller.error(new DOMException('abort', 'AbortError')); return; }
        if (position >= bytes.length) { controller.close(); return; }
        const part = bytes.slice(position, position + 400); position += part.length; connection.delivered += part.length;
        controller.enqueue(part);
      },
      cancel() { connection.aborted = true; },
    });
    init?.signal?.addEventListener('abort', () => { connection.aborted = true; });
    const headers: Record<string, string> = { ETag: options.etags?.[connections.length - 1] ?? '"v1"', 'Content-Length': String(bytes.length - from) };
    if (connection.status === 206) headers['Content-Range'] = `bytes ${from}-${bytes.length - 1}/${bytes.length}`;
    if (options.encoded) headers['Content-Encoding'] = 'gzip';
    return new Response(stream, { status: connection.status, headers }) as never;
  };
  return { connections, net: new Net({ fetchImpl }) };
}

async function run(options: { ranges: boolean; encoded?: boolean; etags?: string[] }) {
  const raw = new wasm.Engine();
  raw.epg_add_source!('Guia', 'http://guia.invalid/xmltv.php');
  const id = (JSON.parse(raw.epg_sources_json!()) as Array<{ id: string }>)[0].id;
  const { connections, net } = server(options);
  let paused = false; let pushed = 0;
  const original = raw.epg_stream_push!.bind(raw);
  raw.epg_stream_push = (chunk: Uint8Array) => { original(chunk); pushed += chunk.length; if (pushed > 3000 && connections.length === 1 && !paused) paused = true; };
  const hooks: GuideStreamHooks = { signal: new AbortController().signal, prefix: 'teste.', isPaused: () => paused,
    waitResume: async () => { await new Promise(resolve => setTimeout(resolve, 30)); paused = false; } };
  const result = await importGuideStream(raw, net, { id, url: 'http://guia.invalid/xmltv.php', now }, hooks);
  const page = JSON.parse(raw.epg_source_page!(id, 0, 500)) as Array<{ programmes: unknown[] }>;
  raw.free();
  return { result, connections, page };
}

describe('pausa por reprodução no download do guia', () => {
  it('solta a conexão do provedor e retoma com Range e If-Range sem repetir bytes', async () => {
    const { result, connections, page } = await run({ ranges: true });
    expect(connections.length).toBe(2);
    expect(connections[0].aborted).toBe(true);
    expect(connections[1]).toMatchObject({ status: 206, ifRange: '"v1"' });
    const resumeFrom = Number(/^bytes=(\d+)-$/.exec(connections[1].range!)![1]);
    expect(resumeFrom).toBeGreaterThan(0);
    expect(resumeFrom).toBeLessThanOrEqual(connections[0].delivered);
    expect(resumeFrom + connections[1].delivered).toBe(bytes.length);
    expect(result.reconnects).toBe(1);
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    expect(page.every(item => item.programmes.length === 1)).toBe(true);
  });

  it('recomeça do zero quando o servidor ignora a faixa', async () => {
    const { result, connections } = await run({ ranges: false });
    expect(connections.length).toBe(2);
    expect(connections[0].aborted).toBe(true);
    expect(connections[1].delivered).toBe(bytes.length);
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
  });

  it('recomeça do zero quando a resposta tem Content-Encoding (offsets não batem)', async () => {
    const { result, connections } = await run({ ranges: true, encoded: true });
    expect(connections.length).toBe(2);
    expect(connections[1].range).toBeUndefined();
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
  });

  it('resposta 200 numa retomada recalcula validador e codificação com os da resposta nova', async () => {
    const { result, connections } = await run({ ranges: false, etags: ['"v1"', '"v2"'] });
    expect(connections.length).toBe(2);
    expect(result.meta.etag).toBe('"v2"');
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
  });

  it('com yieldOnPause solta a conexão, descarta o parcial e rejeita sem abrir outra conexão', async () => {
    const raw = new wasm.Engine();
    raw.epg_add_source!('Guia', 'http://guia.invalid/xmltv.php');
    const id = (JSON.parse(raw.epg_sources_json!()) as Array<{ id: string }>)[0].id;
    const { connections, net } = server({ ranges: true });
    let paused = false; let pushed = 0; let waited = 0;
    const original = raw.epg_stream_push!.bind(raw);
    raw.epg_stream_push = (chunk: Uint8Array) => { original(chunk); pushed += chunk.length; if (pushed > 3000) paused = true; };
    const hooks: GuideStreamHooks = { signal: new AbortController().signal, prefix: 'teste.', isPaused: () => paused,
      waitResume: async () => { waited++; }, yieldOnPause: true };
    const error = await importGuideStream(raw, net, { id, url: 'http://guia.invalid/xmltv.php', now }, hooks).catch(e => e);
    expect(isPausedForPlayback(error)).toBe(true);
    expect(connections).toHaveLength(1);
    expect(connections[0].aborted).toBe(true);
    expect(waited).toBe(0);
    // O parcial não ficou no núcleo: uma nova importação do zero termina completa.
    paused = false; pushed = -1e9;
    const again = await importGuideStream(raw, net, { id, url: 'http://guia.invalid/xmltv.php', now }, hooks);
    expect(again.stats).toMatchObject({ epg_channels: CHANNELS });
    raw.free();
  });
});
