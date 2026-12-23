// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Uma conexão por vez no provedor: a lista em download solta o servidor antes de o vídeo conectar.

import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { createServer, type Server } from 'node:http';
import { createRequire } from 'node:module';
import type { AddressInfo } from 'node:net';
import { Core } from '../src/core/engine';
import { EffectExecutor } from '../src/core/effects';
import { Net } from '../src/core/net';
import { SourceLoader, type StatusEvent } from '../src/core/sources';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { EngineApi, SourceRecord } from '../src/types';

const wasm = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };
const playlist = '#EXTM3U\n#EXTINF:-1,Canal anterior\nhttp://example.invalid/1.ts\n';
const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

/** `hold`: qual pedido fica preso ('' nenhum); `where`: antes dos cabeçalhos ou no meio do corpo. */
let hold = '';
let where: 'headers' | 'body' = 'headers';
const open = new Set<object>();
let held: () => void = () => undefined;
let server: Server;
let base = '';

beforeAll(async () => {
  server = createServer((req, res) => {
    const action = new URL(req.url ?? '/', 'http://localhost').searchParams.get('action') ?? (req.url?.startsWith('/lista') ? 'm3u' : 'auth');
    res.shouldKeepAlive = false;
    open.add(res); res.on('close', () => open.delete(res));
    const body = action === 'm3u' ? playlist : action === 'auth' ? '{"user_info":{"auth":1}}'
      : action === 'get_live_streams' ? '[{"name":"Canal","stream_id":1}]' : '[]';
    if (hold === action) {
      if (where === 'body') { res.writeHead(200); res.write(body.slice(0, Math.max(1, body.length >> 1))); }
      held(); return;
    }
    res.writeHead(200); res.end(body);
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(async () => { server.closeAllConnections(); await new Promise<void>(resolve => server.close(() => resolve())); });
afterEach(() => { hold = ''; server.closeAllConnections(); });

function setup(kind: 'm3u' | 'xtream') {
  const source: SourceRecord = { id: 'l', name: 'Lista', kind: kind === 'xtream' ? 'xtream' : 'm3u_url', url: kind === 'xtream' ? base : `${base}/lista`,
    username: kind === 'xtream' ? 'u' : null, secret_ref: kind === 'xtream' ? 's' : null, user_agent: null, refresh_hours: 24 };
  const raw = new wasm.Engine();
  const core = new Core(raw, (url, _user, _pass, action) => `${url}/api?action=${action ?? 'auth'}`);
  const store = new Store(new MemoryKV());
  store.save('secrets', { s: 'p' });
  core.dispatch({ type: 'sources_loaded', sources: [source] });
  const blobs = new MemoryBlobStore();
  const state = { playing: false };
  const statuses: StatusEvent[] = [];
  const loader = new SourceLoader({ core, net: new Net({ fetchImpl: (url, init) => fetch(url, init as RequestInit) as never }), blobs, store,
    nowSec: () => 1000, onStatus: e => statuses.push(e), isPlaying: () => state.playing, onEpgUrls: () => {} });
  const onDeferred = vi.fn();
  const toast = vi.fn();
  const exec = new EffectExecutor({ core, store, loader, player: { play: () => {}, stop: () => {} }, onChange: () => {}, toast,
    failText: (_name, error) => error, onDeferred });
  const counts = () => core.snapshot().counts.live;
  const attempts = () => store.load<Record<string, unknown>>('source_attempts', {});
  return { source, raw, core, store, blobs, state, statuses, loader, exec, onDeferred, toast, counts, attempts };
}

/** O vídeo (ou a gravação) vai conectar: depois disso, quantos pedidos de lista ainda estão abertos? */
async function openVideo(x: ReturnType<typeof setup>): Promise<number> {
  await x.loader.interruptForPlayback();
  x.state.playing = true;
  for (let i = 0; i < 100 && open.size; i++) await pause(10);
  return open.size;
}

const cases: Array<[string, 'm3u' | 'xtream', string, 'headers' | 'body']> = [
  ['M3U manual antes dos cabeçalhos', 'm3u', 'm3u', 'headers'],
  ['M3U manual no meio do corpo', 'm3u', 'm3u', 'body'],
  ['Xtream no login, antes dos cabeçalhos', 'xtream', 'auth', 'headers'],
  ['Xtream no login, no meio do corpo', 'xtream', 'auth', 'body'],
  ['Xtream nas categorias', 'xtream', 'get_live_categories', 'body'],
  ['Xtream nos itens, antes dos cabeçalhos', 'xtream', 'get_vod_streams', 'headers'],
  ['Xtream nos itens, no meio do corpo', 'xtream', 'get_live_streams', 'body'],
];

describe('lista em download quando o vídeo abre', () => {
  it.each(cases)('%s: solta a conexão, fica para depois e não vira erro', async (_name, kind, action, at) => {
    const x = setup(kind);
    await x.exec.fetchSource(x.source, true);
    expect(x.counts()).toBe(1);

    hold = action; where = at;
    const reached = new Promise<void>(resolve => { held = resolve; });
    const update = x.exec.fetchSource(x.source, true);
    await reached;
    await pause(30);
    expect(open.size).toBe(1);

    expect(await openVideo(x)).toBe(0);
    await update;
    expect(x.onDeferred).toHaveBeenCalledWith(x.source, true, true);
    expect(x.toast).not.toHaveBeenCalled();
    expect(x.statuses.filter(e => e.phase === 'error')).toEqual([]);
    expect(x.attempts()).toEqual({});
    expect(x.counts()).toBe(1); // a lista boa continua inteira

    // parou o vídeo: o mesmo pedido agora termina
    hold = ''; x.state.playing = false;
    await x.loader.refresh(x.source, true);
    expect(x.counts()).toBe(1);
    x.raw.free();
  }, 20_000);

  it.each(['headers', 'body'] as const)('alternativo com lista inválida e principal preso (%s): o vídeo abre com o principal solto', async at => {
    const rejected = createServer((_req, res) => { res.shouldKeepAlive = false; res.writeHead(200); res.end('<html>indisponível</html>'); });
    await new Promise<void>(resolve => rejected.listen(0, '127.0.0.1', resolve));
    const x = setup('m3u');
    x.store.save('prefs', { altServers: { l: `http://127.0.0.1:${(rejected.address() as AddressInfo).port}` } });
    hold = 'm3u'; where = at;
    const reached = new Promise<void>(resolve => { held = resolve; });
    const deferred = expect(x.loader.refresh(x.source, true)).rejects.toThrow('maintenance_deferred');
    await reached;
    await pause(30);
    expect(open.size).toBe(1);
    expect(await openVideo(x)).toBe(0);
    await deferred;
    rejected.closeAllConnections(); rejected.close();
    x.raw.free();
  }, 20_000);

  it('avisa só uma vez por lista interrompida, até ela terminar', async () => {
    const x = setup('m3u');
    const interrupt = async () => {
      hold = 'm3u'; where = 'headers';
      const reached = new Promise<void>(resolve => { held = resolve; });
      const update = x.exec.fetchSource(x.source, true);
      await reached;
      await openVideo(x);
      await update;
      hold = ''; x.state.playing = false;
      await pause(3100); // a espera dada à conexão do vídeo
    };
    await interrupt();
    await interrupt();
    await x.exec.fetchSource(x.source, true); // termina: a próxima interrupção avisa de novo
    await interrupt();
    expect(x.onDeferred.mock.calls.map(call => call[2])).toEqual([true, false, true]);
    x.raw.free();
  }, 30_000);

  it('gravação sem assistir: o pedido feito com o aviso dado não abre conexão', async () => {
    const x = setup('m3u');
    await x.loader.interruptForPlayback(); // o gravador vai conectar; o estado "tocando" ainda não mudou
    const update = x.exec.fetchSource(x.source, false);
    await pause(100);
    expect(open.size).toBe(0);
    x.state.playing = true;
    await x.loader.interruptForPlayback();
    await update;
    expect(x.onDeferred).toHaveBeenCalledWith(x.source, false, false);
    expect(open.size).toBe(0);
    x.raw.free();
  });

  it('atualização pedida durante a reprodução espera e não pede nada ao servidor', async () => {
    const x = setup('xtream');
    x.state.playing = true;
    const update = x.loader.refresh(x.source, true);
    update.catch(() => undefined);
    await pause(300);
    expect(open.size).toBe(0);
    x.state.playing = false;
    await update;
    x.raw.free();
  }, 20_000);

  it('não tenta o servidor alternativo quando o download foi interrompido', async () => {
    const x = setup('m3u');
    x.store.save('prefs', { altServers: { l: base } });
    hold = 'm3u'; where = 'headers';
    let requests = 0;
    const reached = new Promise<void>(resolve => { held = () => { requests++; resolve(); }; });
    const deferred = expect(x.loader.refresh(x.source, true)).rejects.toThrow('maintenance_deferred');
    await reached;
    expect(await openVideo(x)).toBe(0);
    await deferred;
    await pause(100);
    expect(requests).toBe(1);
    x.raw.free();
  });
});
