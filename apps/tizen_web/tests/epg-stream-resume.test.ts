// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { createRequire } from 'node:module';
import { gzipSync } from 'node:zlib';
import { importGuideStream, isPausedForPlayback, type GuideStreamHooks } from '../src/core/epg-stream';
import { PARTIAL_MAX_AGE_MS, PARTIAL_SEGMENT_BYTES, partialPrefix, sweepPartials, type PartialMeta, type PartialStore } from '../src/core/epg-partial';
import { MAX_DECODED_JSON, MAX_DECODED_M3U, MAX_DECODED_XMLTV, Net, NetError, type FetchLike } from '../src/core/net';
import { epgErrorText } from '../src/ui/strings';
import type { EngineApi } from '../src/types';

const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };
const now = 1_750_000_000;
const URL_GUIDE = 'http://guia.invalid/xmltv.php';
const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const buildXml = (channels: number) => '<tv>' + Array.from({ length: channels }, (_, i) => `<channel id="c${i}"><display-name>Canal ${i}</display-name></channel>`
  + `<programme channel="c${i}" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Programa ${i} ${'x'.repeat(40)}</title></programme>`).join('') + '</tv>';
const CHANNELS = 3000;
const plain = new TextEncoder().encode(buildXml(CHANNELS));
const compressed = new Uint8Array(gzipSync(plain, { level: 1 }));

class MapStore implements PartialStore {
  map = new Map<string, Uint8Array>();
  async put(key: string, bytes: Uint8Array) { this.map.set(key, bytes); }
  async get(key: string) { return this.map.get(key) ?? null; }
  async delete(key: string) { this.map.delete(key); }
  async listKeys(prefix: string) { return Array.from(this.map.keys()).filter(key => key.startsWith(prefix)); }
}

interface Connection { range?: string; ifRange?: string; status: number; delivered: number; aborted: boolean }
interface ServerOptions {
  body: Uint8Array; ranges?: boolean; etag: () => string;
  /** Troca o `Content-Range` do 206 (para simular resposta incoerente). */
  contentRange?: (from: number, total: number) => string;
  /** Na conexão de número `connection` (1 = a primeira) derruba o corpo depois de `bytes` bytes. */
  drop?: { connection: number; bytes: number };
  lastModified?: string;
  /** Pedidos com Range recebem este status (sem corpo). */
  statusOnRange?: number;
  /** Sem `Content-Length` em todas as respostas (corpo em pedaços). */
  noContentLength?: boolean;
  /** Sem `Content-Length` só nas respostas 206 (faixa em pedaços). */
  noLengthOn206?: boolean;
  /** `Response.type` da resposta (`cors` = outra origem) e cabeçalhos extras. */
  responseType?: string; extraHeaders?: Record<string, string>;
  /** `Content-Length` anunciado na resposta 200 (menor que o corpo real: codificação invisível). */
  announcedLength?: number;
}
function server(options: ServerOptions) {
  const connections: Connection[] = [];
  const fetchImpl: FetchLike = async (_url, init) => {
    const range = init?.headers?.Range; const ifRange = init?.headers?.['If-Range'];
    const match = range ? /^bytes=(\d+)-$/.exec(range) : null;
    const etag = options.etag();
    // Regra do protocolo: If-Range diferente do validador atual manda o documento inteiro.
    const honor = !!options.ranges && !!match && (!ifRange || ifRange === etag || ifRange === options.lastModified);
    const from = honor ? Number(match![1]) : 0;
    if (range && options.statusOnRange) {
      connections.push({ range, ifRange, status: options.statusOnRange, delivered: 0, aborted: false });
      return new Response('', { status: options.statusOnRange }) as never;
    }
    const connection: Connection = { range, ifRange, status: from > 0 ? 206 : 200, delivered: 0, aborted: false };
    connections.push(connection);
    let position = from;
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        if (init?.signal?.aborted) { connection.aborted = true; controller.error(new DOMException('abort', 'AbortError')); return; }
        if (position >= options.body.length) { controller.close(); return; }
        if (options.drop && options.drop.connection === connections.length && connection.delivered >= options.drop.bytes) { controller.error(new TypeError('network error')); return; }
        const part = options.body.slice(position, position + 4000); position += part.length; connection.delivered += part.length;
        controller.enqueue(part);
      },
      cancel() { connection.aborted = true; },
    });
    init?.signal?.addEventListener('abort', () => { connection.aborted = true; });
    const headers: Record<string, string> = { ETag: etag, 'Content-Length': String(options.announcedLength && connection.status === 200 ? options.announcedLength : options.body.length - from), ...options.extraHeaders };
    if (options.noContentLength || (options.noLengthOn206 && connection.status === 206)) delete headers['Content-Length'];
    if (options.lastModified) headers['Last-Modified'] = options.lastModified;
    if (connection.status === 206) headers['Content-Range'] = options.contentRange ? options.contentRange(from, options.body.length) : `bytes ${from}-${options.body.length - 1}/${options.body.length}`;
    const response = new Response(stream, { status: connection.status, headers });
    if (options.responseType) Object.defineProperty(response, 'type', { value: options.responseType });
    return response as never;
  };
  return { connections, net: new Net({ fetchImpl }) };
}

function setup() {
  const raw = new wasm.Engine();
  raw.epg_add_source!('Guia', URL_GUIDE);
  const id = (JSON.parse(raw.epg_sources_json!()) as Array<{ id: string }>)[0].id;
  return { raw, id };
}
const hooksFor = (store: PartialStore, state: { paused: boolean }, signal = new AbortController().signal): GuideStreamHooks => ({
  signal, prefix: 'teste.', isPaused: () => state.paused, waitResume: async () => undefined, yieldOnPause: true, partial: store });

/** Primeira chamada: pausa quando passam `after` bytes enviados ao parser; devolve o erro de pausa. */
async function firstAttemptPaused(raw: EngineApi, id: string, net: Net, store: PartialStore, after: number) {
  const state = { paused: false }; let pushed = 0;
  const original = raw.epg_stream_push!.bind(raw);
  raw.epg_stream_push = (chunk: Uint8Array) => { original(chunk); pushed += chunk.length; if (pushed > after) state.paused = true; };
  const error = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, state)).catch(e => e);
  raw.epg_stream_push = original;
  return error;
}
const savedMeta = async (store: MapStore, id: string) => JSON.parse(new TextDecoder().decode(store.map.get(`${partialPrefix(id)}meta`)!)) as PartialMeta;
const channelsOf = (raw: EngineApi, id: string) => {
  let total = 0;
  for (;;) { const page = (JSON.parse(raw.epg_source_page!(id, total, 8)) as unknown[]).length; if (!page) return total; total += page; }
};

describe('retomada do guia entre chamadas (Range/If-Range)', () => {
  it('206: o prefixo vem do disco e a rede só traz o resto, sem repetir bytes', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
    expect(isPausedForPlayback(await firstAttemptPaused(raw, id, net, store, 300_000))).toBe(true);
    const meta = await savedMeta(store, id);
    expect(meta.bytes).toBeGreaterThan(PARTIAL_SEGMENT_BYTES);
    expect(meta.bytes).toBeLessThanOrEqual(connections[0].delivered);
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections).toHaveLength(2);
    expect(connections[1]).toMatchObject({ status: 206, range: `bytes=${meta.bytes}-`, ifRange: '"v1"' });
    expect(connections[1].delivered).toBe(plain.length - meta.bytes);
    expect(result.resumedBytes).toBe(meta.bytes);
    expect(result.received).toBe(plain.length);
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    expect(store.map.size).toBe(0);
    raw.free();
  });

  it('200 que reinicia: servidor ignora a faixa e o guia recomeça limpo, sem duplicar canais', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: false, etag: () => '"v1"' });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1].range).toBeDefined();
    expect(connections[1]).toMatchObject({ status: 200, delivered: plain.length });
    expect(result.resumedBytes).toBe(0);
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    expect(Array.from(store.map.keys()).filter(key => key.startsWith(partialPrefix(id)))).toEqual([]);
    raw.free();
  });

  it('ETag mudou: If-Range não bate, o servidor manda o arquivo novo inteiro e o parcial é descartado', async () => {
    const { raw, id } = setup(); const store = new MapStore(); let etag = '"v1"';
    const { connections, net } = server({ body: plain, ranges: true, etag: () => etag });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    etag = '"v2"';
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1]).toMatchObject({ status: 200, ifRange: '"v1"', delivered: plain.length });
    expect(result.meta.etag).toBe('"v2"');
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS });
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    expect(store.map.size).toBe(0);
    raw.free();
  });

  it('gzip: reabastece o descompressor do começo e o guia sai completo', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    expect(compressed.length).toBeGreaterThan(2 * 4000);
    const { connections, net } = server({ body: compressed, ranges: true, etag: () => '"gz1"' });
    // Pausa por bytes brutos já entregues pela rede (o parser vê bytes descomprimidos).
    const state = { paused: false }; const original = raw.epg_stream_push!.bind(raw);
    raw.epg_stream_push = (chunk: Uint8Array) => { original(chunk); if (connections[0].delivered > compressed.length / 2) state.paused = true; };
    const error = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, state)).catch(e => e);
    raw.epg_stream_push = original;
    expect(isPausedForPlayback(error)).toBe(true);
    const meta = await savedMeta(store, id);
    expect(meta.bytes).toBeGreaterThan(0);
    expect(meta.bytes).toBeLessThan(compressed.length);
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1]).toMatchObject({ status: 206, range: `bytes=${meta.bytes}-` });
    expect(connections[1].delivered).toBe(compressed.length - meta.bytes);
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    raw.free();
  });

  it('abortar no meio (cancelamento) e retomar: o que já estava em segmentos é reaproveitado', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
    const controller = new AbortController(); let pushed = 0;
    const original = raw.epg_stream_push!.bind(raw);
    raw.epg_stream_push = (chunk: Uint8Array) => { original(chunk); pushed += chunk.length; if (pushed > 300_000) controller.abort(); };
    await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }, controller.signal)).catch(e => e);
    raw.epg_stream_push = original;
    const meta = await savedMeta(store, id);
    expect(meta.bytes).toBeGreaterThan(0);
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1].range).toBe(`bytes=${meta.bytes}-`);
    expect(result.received).toBe(plain.length);
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    raw.free();
  });

  it('parcial vencido ou de outra URL é ignorado e apagado; a conexão nova começa sem Range', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    const meta = await savedMeta(store, id);
    store.map.set(`${partialPrefix(id)}meta`, new TextEncoder().encode(JSON.stringify({ ...meta, savedAt: Date.now() - PARTIAL_MAX_AGE_MS - 1000 })));
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1].range).toBeUndefined();
    expect(result.resumedBytes).toBe(0);
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    raw.free();
    const other = setup();
    await firstAttemptPaused(other.raw, other.id, net, store, 300_000);
    const again = await importGuideStream(other.raw, net, { id: other.id, url: 'http://outro.invalid/x.xml', now }, hooksFor(store, { paused: false }));
    expect(again.resumedBytes).toBe(0);
    expect(store.map.size).toBe(0);
    other.raw.free();
  });

  it('segmento ausente no disco: recomeça do zero sem erro', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    store.map.delete(`${partialPrefix(id)}seg:0`);
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1].range).toBeUndefined();
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS });
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    raw.free();
  });

  it('nunca abre conexão extra: nenhuma enquanto pausado, uma por tentativa depois', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    expect(connections).toHaveLength(1);
    const blocked = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: true })).catch(e => e);
    expect(isPausedForPlayback(blocked)).toBe(true);
    expect(connections).toHaveLength(1);
    expect(store.map.size).toBeGreaterThan(0);
    raw.free();
  });

  it('o manifesto guarda só a impressão da URL (nada de usuário e senha) e o validador completo volta no resultado', async () => {
    const secretUrl = 'http://guia.invalid/xmltv.php?username=fulano&password=segredo';
    const { raw, id } = setup(); const store = new MapStore();
    const { net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
    const state = { paused: false }; let pushed = 0;
    const original = raw.epg_stream_push!.bind(raw);
    raw.epg_stream_push = (chunk: Uint8Array) => { original(chunk); pushed += chunk.length; if (pushed > 300_000) state.paused = true; };
    await importGuideStream(raw, net, { id, url: secretUrl, now }, hooksFor(store, state)).catch(e => e);
    raw.epg_stream_push = original;
    const stored = Array.from(store.map.keys()).filter(key => key.endsWith(':meta')).map(key => new TextDecoder().decode(store.map.get(key)!)).join('');
    expect(stored).not.toMatch(/segredo|fulano|guia\.invalid/);
    const meta = await savedMeta(store, id);
    expect(meta).toMatchObject({ etag: '"v1"', size: plain.length });
    const result = await importGuideStream(raw, net, { id, url: secretUrl, now }, hooksFor(store, { paused: false }));
    expect(result.resumedBytes).toBeGreaterThan(0);
    // Depois da retomada (206 sem validadores próprios) o resultado ainda carrega os da primeira resposta.
    expect(result.meta).toMatchObject({ etag: '"v1"', size: plain.length });
    raw.free();
  });

  it('Content-Range incompleto ou incoerente é erro: guia não publicado e parcial descartado', async () => {
    const cases: Array<(from: number, total: number) => string> = [
      (from, total) => `bytes ${from}-${total - 2}/${total}`, // termina antes do fim
      (from, total) => `bytes ${from}-${total - 1}/${total + 10}`, // total diferente do da primeira resposta
      (from, total) => `bytes ${from}-${total - 1}/*`, // total desconhecido
      (from, total) => `bytes ${from + 5}-${total - 1}/${total}`, // início diferente do pedido
    ];
    for (const contentRange of cases) {
      const { raw, id } = setup(); const store = new MapStore();
      const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"', contentRange });
      await firstAttemptPaused(raw, id, net, store, 300_000);
      const error = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false })).catch(e => e);
      expect(error).toBeInstanceOf(Error);
      expect(isPausedForPlayback(error)).toBe(false);
      expect(connections).toHaveLength(2);
      expect(store.map.size).toBe(0);
      // Na próxima vez recomeça limpo e completo.
      const again = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
      expect(again.stats).toMatchObject({ epg_channels: CHANNELS });
      expect(connections[2].range).toBeUndefined();
      raw.free();
    }
  });

  it('queda de rede no meio do corpo do 206 mantém o parcial e a próxima vez continua dele', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"', drop: { connection: 2, bytes: 120_000 } });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    const first = await savedMeta(store, id);
    const failure = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false })).catch(e => e);
    expect(failure).toBeInstanceOf(Error);
    expect(connections).toHaveLength(2);
    const second = await savedMeta(store, id);
    expect(second.bytes).toBeGreaterThan(first.bytes);
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[2]).toMatchObject({ status: 206, range: `bytes=${second.bytes}-` });
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS });
    expect(store.map.size).toBe(0);
    raw.free();
  });

  it('servidor que ignora a faixa é lembrado: nas interrupções seguintes nada é guardado nem relido', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: false, etag: () => '"v1"' });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(connections[1].status).toBe(200);
    expect(store.map.has(`epg-norange:${id}`)).toBe(true);
    expect(Array.from(store.map.keys()).some(key => key.startsWith(partialPrefix(id)))).toBe(false);
    const error = await firstAttemptPaused(raw, id, net, store, 300_000);
    expect(isPausedForPlayback(error)).toBe(true);
    expect(Array.from(store.map.keys()).some(key => key.startsWith(partialPrefix(id)))).toBe(false);
    raw.free();
  });

  it('ETag mudado (arquivo novo) não marca o servidor como "sem faixa"', async () => {
    const { raw, id } = setup(); const store = new MapStore(); let etag = '"v1"';
    const { net } = server({ body: plain, ranges: true, etag: () => etag });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    etag = '"v2"';
    await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
    expect(store.map.has(`epg-norange:${id}`)).toBe(false);
    raw.free();
  });

  it('ETag fraco: o Last-Modified vai no If-Range; só com ETag fraco não há parcial nem marca de "sem faixa"', async () => {
    const modified = 'Wed, 21 Oct 2026 07:28:00 GMT';
    const withDate = setup(); const storeA = new MapStore();
    const serverA = server({ body: plain, ranges: true, etag: () => 'W/"v1"', lastModified: modified });
    await firstAttemptPaused(withDate.raw, withDate.id, serverA.net, storeA, 300_000);
    const resultA = await importGuideStream(withDate.raw, serverA.net, { id: withDate.id, url: URL_GUIDE, now }, hooksFor(storeA, { paused: false }));
    expect(serverA.connections[1]).toMatchObject({ status: 206, ifRange: modified });
    expect(resultA.stats).toMatchObject({ epg_channels: CHANNELS });
    withDate.raw.free();
    const weakOnly = setup(); const storeB = new MapStore();
    const serverB = server({ body: plain, ranges: true, etag: () => 'W/"v1"' });
    await firstAttemptPaused(weakOnly.raw, weakOnly.id, serverB.net, storeB, 300_000);
    expect(storeB.map.size).toBe(0);
    const resultB = await importGuideStream(weakOnly.raw, serverB.net, { id: weakOnly.id, url: URL_GUIDE, now }, hooksFor(storeB, { paused: false }));
    expect(serverB.connections[1].range).toBeUndefined();
    expect(resultB.stats).toMatchObject({ epg_channels: CHANNELS });
    expect(storeB.map.has(`epg-norange:${weakOnly.id}`)).toBe(false);
    weakOnly.raw.free();
  });

  it('erro HTTP passageiro na retomada (503, 429) mantém o parcial; 416 e 412 recomeçam limpo', async () => {
    for (const [status, kept] of [[503, true], [429, true], [416, false], [412, false]] as Array<[number, boolean]>) {
      const { raw, id } = setup(); const store = new MapStore();
      const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"', statusOnRange: status });
      await firstAttemptPaused(raw, id, net, store, 300_000);
      const meta = await savedMeta(store, id);
      const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false })).catch(e => e);
      expect(connections.length).toBeGreaterThanOrEqual(2);
      if (kept) {
        expect(result).toBeInstanceOf(Error);
        expect((await savedMeta(store, id)).bytes).toBe(meta.bytes);
      } else {
        if (result instanceof Error) throw result;
        // Recusa da faixa: parcial descartado e o guia sai completo na mesma chamada (uma conexão nova, sem Range).
        expect((result as { stats?: unknown }).stats).toMatchObject({ epg_channels: CHANNELS });
        expect(connections[connections.length - 1].range).toBeUndefined();
      }
      raw.free();
    }
  });

  it('sweepPartials não apaga segmento sem manifesto de fonte viva nem parcial com atividade recente', async () => {
    const store = new MapStore(); const enc = new TextEncoder();
    store.map.set(`${partialPrefix('vivo')}seg:0`, new Uint8Array(1)); // primeiro segmento, manifesto ainda não gravado
    store.map.set(`${partialPrefix('recente')}meta`, enc.encode(JSON.stringify({ urlHash: 'x', validator: 'v', bytes: 1, segments: 1, savedAt: Date.now() - 5000 })));
    store.map.set(`${partialPrefix('recente')}seg:0`, new Uint8Array(1));
    await sweepPartials(store, ['vivo'], Date.now());
    expect(store.map.size).toBe(3);
  });

  it('sweepPartials apaga parcial de fonte removida e vencido, e mantém o vivo', async () => {
    const store = new MapStore(); const enc = new TextEncoder();
    const put = (id: string, savedAt: number) => {
      store.map.set(`${partialPrefix(id)}meta`, enc.encode(JSON.stringify({ url: 'u', validator: 'v', bytes: 1, segments: 1, savedAt })));
      store.map.set(`${partialPrefix(id)}seg:0`, new Uint8Array(1));
    };
    put('vivo', Date.now()); put('velho', Date.now() - PARTIAL_MAX_AGE_MS - 5000); put('removido', Date.now() - 10 * 60_000);
    await sweepPartials(store, ['vivo', 'velho'], Date.now());
    expect(Array.from(store.map.keys()).every(key => key.startsWith(partialPrefix('vivo')))).toBe(true);
    expect(store.map.size).toBe(2);
  });
});


describe('retomada do guia: pontos menores da 3ª revisão', () => {
  const resume = (raw: EngineApi, id: string, net: Net, store: PartialStore) => importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false }));
  const partialKeys = (store: MapStore, id: string) => Array.from(store.map.keys()).filter(key => key.startsWith(partialPrefix(id)));

  it('sem Content-Length não se guarda parcial (com ele, guarda) e a chamada seguinte baixa tudo sem Range', async () => {
    // Controle: com Content-Length o parcial existe.
    { const { raw, id } = setup(); const store = new MapStore();
      const { net } = server({ body: plain, ranges: true, etag: () => '"v1"' });
      await firstAttemptPaused(raw, id, net, store, 300_000);
      expect(partialKeys(store, id).length).toBeGreaterThan(0); raw.free(); }
    // Defeito: corpo em pedaços (sem tamanho) não prova que os bytes são os do arquivo.
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"', noContentLength: true });
    expect(isPausedForPlayback(await firstAttemptPaused(raw, id, net, store, 300_000))).toBe(true);
    expect(partialKeys(store, id)).toEqual([]);
    const result = await resume(raw, id, net, store);
    expect(connections[1].range).toBeUndefined();
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    raw.free();
  });

  it('outra origem (CORS) que não libera Content-Encoding não guarda parcial; mesma origem ou liberado, sim', async () => {
    for (const [responseType, extraHeaders, kept] of [
      ['default', undefined, true],
      ['cors', undefined, false],
      ['cors', { 'Access-Control-Expose-Headers': 'ETag, Content-Encoding' }, true],
      ['cors', { 'Access-Control-Expose-Headers': '*' }, true],
      ['cors', { 'Access-Control-Expose-Headers': 'ETag' }, false],
    ] as Array<[string, Record<string, string> | undefined, boolean]>) {
      const { raw, id } = setup(); const store = new MapStore();
      const { net } = server({ body: plain, ranges: true, etag: () => '"v1"', responseType, extraHeaders });
      await firstAttemptPaused(raw, id, net, store, 300_000);
      expect(partialKeys(store, id).length > 0, `${responseType} ${JSON.stringify(extraHeaders)}`).toBe(kept);
      raw.free();
    }
  });

  it('corpo maior que o Content-Length (codificação invisível) apaga de imediato segmentos já gravados', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    // Anuncia 300 KB (> 256 KB, então o 1º segmento já vai para o disco) e falha depois de passar do limite.
    const { net } = server({ body: plain, ranges: true, etag: () => '"v1"', announcedLength: 300_000, drop: { connection: 1, bytes: 340_000 } });
    const error = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooksFor(store, { paused: false })).catch(e => e);
    expect(error).toBeInstanceOf(Error);
    expect(partialKeys(store, id)).toEqual([]);
    raw.free();
  });

  it('206 em pedaços (sem Content-Length): sem faixa por 7 dias, sem erro, guia completo na mesma chamada', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"', noLengthOn206: true });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    expect(partialKeys(store, id).length).toBeGreaterThan(0);
    const result = await resume(raw, id, net, store);
    expect(connections[1]).toMatchObject({ status: 206, aborted: true });
    expect(connections[2]).toMatchObject({ status: 200 });
    expect(connections[2].range).toBeUndefined();
    expect(connections).toHaveLength(3);
    expect(result.resumedBytes ?? 0).toBe(0);
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    expect(channelsOf(raw, id)).toBe(CHANNELS);
    expect(Array.from(store.map.keys())).toEqual([`epg-norange:${id}`]);
    // Próxima interrupção: nada é guardado (como no servidor que ignora a faixa).
    await firstAttemptPaused(raw, id, net, store, 300_000);
    expect(partialKeys(store, id)).toEqual([]);
    raw.free();
  });

  it('falha sem bytes novos não renova a validade de 8 h; bytes novos renovam', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { net } = server({ body: plain, ranges: true, etag: () => '"v1"', statusOnRange: 503 });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    // Criado há 5 h (ainda válido).
    const created = Date.now() - 5 * 3600 * 1000;
    const meta = await savedMeta(store, id);
    store.map.set(`${partialPrefix(id)}meta`, new TextEncoder().encode(JSON.stringify({ ...meta, savedAt: created })));
    for (let attempt = 0; attempt < 3; attempt++) {
      const failure = await resume(raw, id, net, store).catch(e => e);
      expect(failure).toBeInstanceOf(Error);
      expect((await savedMeta(store, id)).savedAt, `falha ${attempt + 1} sem bytes novos`).toBe(created);
    }
    // Controle: a retomada que recebe bytes novos (e depois cai) estende e renova.
    const control = setup(); const controlStore = new MapStore();
    const dropping = server({ body: plain, ranges: true, etag: () => '"v1"', drop: { connection: 2, bytes: 120_000 } });
    await firstAttemptPaused(control.raw, control.id, dropping.net, controlStore, 300_000);
    const old = await savedMeta(controlStore, control.id);
    controlStore.map.set(`${partialPrefix(control.id)}meta`, new TextEncoder().encode(JSON.stringify({ ...old, savedAt: created })));
    await resume(control.raw, control.id, dropping.net, controlStore).catch(e => e);
    const renewed = await savedMeta(controlStore, control.id);
    expect(renewed.bytes).toBeGreaterThan(old.bytes);
    expect(renewed.savedAt).toBeGreaterThan(created + 4 * 3600 * 1000);
    control.raw.free(); raw.free();
  });

  it('206 sem Content-Length mas com total incoerente falha e não marca sem faixa', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { net } = server({ body: plain, ranges: true, etag: () => '"v1"', noLengthOn206: true, contentRange: (from, total) => `bytes ${from}-${total + 9}/${total + 10}` });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    const error = await resume(raw, id, net, store).catch(e => e);
    expect(error).toBeInstanceOf(Error);
    expect(store.map.size).toBe(0);
    raw.free();
  });

  it('.xml.gz com vários membros e lixo curto no fim é aceito no wasm; lixo no meio ou cabeçalho começado falha', async () => {
    const half = Math.floor(plain.length / 2);
    const part1 = new Uint8Array(gzipSync(plain.subarray(0, half), { level: 1 }));
    const part2 = new Uint8Array(gzipSync(plain.subarray(half), { level: 1 }));
    const invalidHeader = new TextEncoder().encode('\x1f\x8b\x00\x00 cabecalho invalido');
    for (const tail of [new Uint8Array([0, 0, 0, 108, 105, 120, 111]), invalidHeader]) {
      const body = new Uint8Array(part1.length + part2.length + tail.length);
      body.set(part1, 0); body.set(part2, part1.length); body.set(tail, part1.length + part2.length);
      const { raw, id } = setup(); const store = new MapStore();
      const { net } = server({ body, ranges: true, etag: () => '"gz-tail"' });
      const result = await resume(raw, id, net, store);
      expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
      expect(channelsOf(raw, id)).toBe(CHANNELS);
      raw.free();
    }
    // Lixo no meio (membro bom + lixo + membro bom) e cabeçalho começado (`1f 8b...`) devem falhar.
    const middle = new Uint8Array(part1.length + 4 + part2.length);
    middle.set(part1, 0); middle.set([108, 105, 120, 111], part1.length); middle.set(part2, part1.length + 4);
    const started2 = new Uint8Array(part1.length + 2);
    started2.set(part1, 0); started2.set([0x1f, 0x8b], part1.length);
    const started3 = new Uint8Array(part1.length + 3);
    started3.set(part1, 0); started3.set([0x1f, 0x8b, 0x08], part1.length);
    for (const bad of [middle, started2, started3]) {
      const { raw, id } = setup(); const store = new MapStore();
      const { net } = server({ body: bad, ranges: true, etag: () => '"gz-bad"' });
      const error = await resume(raw, id, net, store).catch(e => e);
      expect(error).toBeInstanceOf(Error);
      raw.free();
    }
  });

  it('depois de 206 inutilizável, pausa na mesma chamada recomeça sem pedir Range', async () => {
    const { raw, id } = setup(); const store = new MapStore();
    const { connections, net } = server({ body: plain, ranges: true, etag: () => '"v1"', noLengthOn206: true });
    await firstAttemptPaused(raw, id, net, store, 300_000);
    const state = { paused: false }; let pausedOnce = false;
    const original = raw.epg_stream_push!.bind(raw);
    raw.epg_stream_push = (chunk: Uint8Array) => {
      original(chunk);
      if (connections.length === 3 && !pausedOnce && connections[2].delivered > 100_000) {
        pausedOnce = true;
        state.paused = true;
      }
    };
    const hooks: GuideStreamHooks = {
      signal: new AbortController().signal,
      prefix: 'teste.',
      isPaused: () => state.paused,
      yieldOnPause: false,
      waitResume: async () => { state.paused = false; },
      partial: store,
    };
    const result = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, hooks);
    raw.epg_stream_push = original;
    expect(pausedOnce).toBe(true);
    expect(connections).toHaveLength(4);
    expect(connections[1]).toMatchObject({ status: 206 });
    expect(connections[2].range).toBeUndefined();
    expect(connections[3].range).toBeUndefined();
    expect(result.stats).toMatchObject({ epg_channels: CHANNELS, kept: CHANNELS });
    raw.free();
  });

  it('bomba de descompressão no guia falha com epg_too_large e apaga parciais', async () => {
    expect(MAX_DECODED_XMLTV).toBe(1024 * 1024 * 1024);
    expect(MAX_DECODED_M3U).toBe(512 * 1024 * 1024);
    expect(MAX_DECODED_JSON).toBe(384 * 1024 * 1024);

    // Bomba sintética (2 MiB de espaços -> poucos KB em gzip) com teto de 512 KiB no fluxo.
    const big = new TextEncoder().encode(`<tv><channel id="a"><display-name>A</display-name></channel>${' '.repeat(2 * 1024 * 1024)}</tv>`);
    const gzBomb = new Uint8Array(gzipSync(big, { level: 1 }));
    expect(gzBomb.length).toBeLessThan(32 * 1024);

    const { raw, id } = setup(); const store = new MapStore();
    const { net } = server({ body: big, ranges: true, etag: () => '"bomb"' });
    const err = await importGuideStream(raw, net, { id, url: URL_GUIDE, now }, {
      ...hooksFor(store, { paused: false }),
      maxDecodedBytes: 512 * 1024,
    }).catch(e => e);
    expect(err).toBeInstanceOf(Error);
    expect((err as Error).message).toMatch(/^epg_too_large:/);
    expect(epgErrorText((err as Error).message)).toContain('[epg_too_large]');
    const srcs = JSON.parse(raw.epg_sources_json!()) as Array<{ id: string; channels?: number }>;
    expect(srcs.find(s => s.id === id)?.channels ?? 0).toBe(0);
    expect(store.map.size).toBe(0);

    // `Net.fetchBytes` com `maxBytes` por recurso falha claramente (sem truncar).
    const netBomb = new Net({
      fetchImpl: async () => new Response(big, { status: 200, headers: { 'Content-Length': String(big.length) } }) as never,
    });
    const netErr = await netBomb.fetchBytes(URL_GUIDE, { maxBytes: 512 * 1024 }).catch(e => e);
    expect(netErr).toBeInstanceOf(NetError);
    expect((netErr as NetError).tooLarge).toBe(true);
    raw.free();
  });
});
