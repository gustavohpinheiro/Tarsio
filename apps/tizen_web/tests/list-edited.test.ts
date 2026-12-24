// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// A lista editada enquanto atualiza: para o pedido antigo, refaz uma vez com o novo e nunca mistura os dois.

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
const channels = (server: string) => (server === 'antigo' ? ['Um'] : ['Um', 'Dois']);
const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

/** `server action senha` de cada pedido; `hold` prende um deles. */
let log: string[] = [];
let hold = '';
let held: () => void = () => undefined;
const open = new Set<object>();
const servers: Server[] = [];
const bases: Record<string, string> = {};

beforeAll(async () => {
  for (const name of ['antigo', 'novo']) {
    const server = createServer((req, res) => {
      const url = new URL(req.url ?? '/', 'http://localhost');
      const action = url.searchParams.get('action') ?? 'm3u';
      log.push(`${name} ${action} ${url.searchParams.get('p') ?? ''}`);
      res.shouldKeepAlive = false;
      open.add(res); res.on('close', () => open.delete(res));
      const body = action === 'm3u' ? '#EXTM3U\n' + channels(name).map((c, i) => `#EXTINF:-1,${c}\nhttp://example.invalid/${name}${i}.ts\n`).join('')
        : action === 'auth' ? '{"user_info":{"auth":1}}'
        : action === 'get_live_streams' ? JSON.stringify(channels(name).map((c, i) => ({ name: c, stream_id: i + 1 }))) : '[]';
      res.writeHead(200);
      if (hold === `${name} ${action}`) { res.write(body.slice(0, 1)); hold = ''; held(); return; }
      res.end(body);
    });
    await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
    servers.push(server);
    bases[name] = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  }
});
afterAll(async () => { for (const s of servers) { s.closeAllConnections(); await new Promise<void>(resolve => s.close(() => resolve())); } });
afterEach(() => { hold = ''; log = []; for (const s of servers) s.closeAllConnections(); });

function setup(kind: 'm3u' | 'xtream') {
  const source: SourceRecord = { id: 'l', name: 'Lista', kind: kind === 'xtream' ? 'xtream' : 'm3u_url', url: kind === 'xtream' ? bases.antigo : `${bases.antigo}/lista`,
    username: kind === 'xtream' ? 'u' : null, secret_ref: kind === 'xtream' ? 's' : null, user_agent: null, refresh_hours: 24 };
  const moved: SourceRecord = { ...source, url: kind === 'xtream' ? bases.novo : `${bases.novo}/lista` };
  const raw = new wasm.Engine();
  const core = new Core(raw, (url, _user, pass, action) => `${url}/api?action=${action ?? 'auth'}&p=${pass}`);
  const store = new Store(new MemoryKV());
  store.save('secrets', { s: 'velha' });
  store.save('sources', [source]);
  core.dispatch({ type: 'sources_loaded', sources: [source] });
  const state = { playing: false };
  const statuses: StatusEvent[] = [];
  const loader = new SourceLoader({ core, net: new Net({ fetchImpl: (url, init) => fetch(url, init as RequestInit) as never }), blobs: new MemoryBlobStore(), store,
    nowSec: () => 1000, onStatus: e => statuses.push(e), isPlaying: () => state.playing, onEpgUrls: () => {} });
  const toast = vi.fn();
  const exec = new EffectExecutor({ core, store, loader, player: { play: () => {}, stop: () => {} }, onChange: () => {}, toast, failText: (_n, error) => error });
  /** Começa uma atualização e espera o pedido `at` ficar preso. */
  const stuck = async (at: string) => {
    hold = at;
    const reached = new Promise<void>(resolve => { held = resolve; });
    void exec.fetchSource(source, true);
    await reached;
    await pause(30);
  };
  /** Espera a fila de atualizações esvaziar. */
  const settled = async () => { for (let i = 0; i < 300 && (exec as unknown as { inflight: Map<string, unknown> }).inflight.size; i++) await pause(10); };
  const clean = () => {
    expect(statuses.filter(e => e.phase === 'error')).toEqual([]);
    expect(toast).not.toHaveBeenCalled();
    expect(store.load<Record<string, { failures: number }>>('source_attempts', {}).l?.failures ?? 0).toBe(0);
  };
  return { source, moved, raw, core, store, state, loader, exec, stuck, settled, clean, live: () => core.snapshot().counts.live };
}

describe('lista editada durante a atualização', () => {
  it.each([['Xtream', 'xtream', 'antigo get_live_streams'], ['M3U', 'm3u', 'antigo m3u']] as const)('%s: solta o pedido antigo e publica só a lista nova', async (_n, kind, at) => {
    const x = setup(kind);
    await x.stuck(at);
    log = [];

    x.store.save('secrets', { s: 'nova' });
    x.exec.execute(x.core.dispatch({ type: 'add_source', source: x.moved }));
    await x.settled();

    expect(x.live()).toBe(2);
    expect(open.size).toBe(0);
    expect(log.filter(line => line.startsWith('antigo'))).toEqual([]);
    expect(log.filter(line => line === 'novo ' + (kind === 'xtream' ? 'auth nova' : 'm3u '))).toHaveLength(1);
    x.clean();
    x.raw.free();
  }, 20_000);

  it('só a senha mudou: a atualização recomeça com a senha nova', async () => {
    const x = setup('xtream');
    await x.stuck('antigo get_live_streams');
    log = [];
    x.store.save('secrets', { s: 'nova' });
    x.exec.execute(x.core.dispatch({ type: 'add_source', source: x.source }));
    await x.settled();
    expect(log.filter(line => line === 'antigo auth nova')).toHaveLength(1);
    x.clean();
    x.raw.free();
  }, 20_000);

  it('a senha nova não segue no pedido que começou com o registro antigo', async () => {
    const x = setup('xtream');
    x.state.playing = true;
    const update = x.loader.refresh(x.source, true);
    await pause(100);
    // trocada enquanto o pedido esperava o vídeo fechar
    x.store.save('secrets', { s: 'nova' });
    x.state.playing = false;
    await update;
    expect(log).toContain('antigo auth velha');
    expect(log.filter(line => line.endsWith(' nova'))).toEqual([]);
    x.raw.free();
  }, 20_000);

  it('o mesmo registro pedido de novo não interrompe nada', async () => {
    const x = setup('m3u');
    hold = 'antigo m3u';
    const reached = new Promise<void>(resolve => { held = resolve; });
    void x.exec.fetchSource(x.source, true);
    await reached;
    void x.exec.fetchSource(x.source, true);
    await pause(100);
    expect(open.size).toBe(1);
    expect(log).toHaveLength(1);
    servers[0].closeAllConnections();
    await x.settled();
    x.raw.free();
  }, 20_000);

  it('com vídeo aberto, a nova busca espera o vídeo fechar', async () => {
    const x = setup('m3u');
    await x.stuck('antigo m3u');
    log = [];
    x.state.playing = true;
    x.exec.execute(x.core.dispatch({ type: 'add_source', source: x.moved }));
    await pause(600);
    expect(open.size).toBe(0);
    expect(log).toEqual([]);
    x.state.playing = false;
    await x.settled();
    expect(x.live()).toBe(2);
    x.clean();
    x.raw.free();
  }, 20_000);
});
