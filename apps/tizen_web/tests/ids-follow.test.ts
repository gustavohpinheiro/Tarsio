// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Numa lista M3U o id é o hash do endereço: trocada a senha, o que foi assistido segue para os ids novos.

import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { createServer, type Server } from 'node:http';
import { createRequire } from 'node:module';
import type { AddressInfo } from 'node:net';
import { Core } from '../src/core/engine';
import { Net } from '../src/core/net';
import { followNewIds, ResumeStore, trackedItems } from '../src/core/resume';
import { SourceLoader } from '../src/core/sources';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { EngineApi, Item, SourceRecord } from '../src/types';

const wasm = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };

let server: Server;
let base = '';
/** `dup`: a lista passa a ter dois filmes iguais; nenhum deles pode herdar o progresso. */
let dup = false;

const list = (pass: string) => {
  const entry = (group: string, name: string, path: string) => `#EXTINF:-1 group-title="${group}",${name}\n${base}/${path}?password=${pass}\n`;
  return '#EXTM3U\n'
    + entry('Canais', 'Canal Um', 'live/1.ts')
    + entry('Filmes', 'Filme Um', 'movie/1.mp4')
    + entry('Filmes', 'Filme Dois', 'movie/2.mp4')
    + (dup ? entry('Filmes', 'Filme Dois', 'movie/3.mp4') : '')
    + entry('Séries', 'Série S01E01', 'series/1.mp4')
    + entry('Séries', 'Série S01E02', 'series/2.mp4');
};

beforeAll(async () => {
  server = createServer((req, res) => {
    res.shouldKeepAlive = false;
    res.writeHead(200);
    res.end(list(new URL(req.url ?? '/', 'http://localhost').searchParams.get('password') ?? ''));
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(async () => { server.closeAllConnections(); await new Promise<void>(resolve => server.close(() => resolve())); });

const record = (pass: string): SourceRecord => ({ id: 'l', name: 'Lista', kind: 'm3u_url', url: `${base}/get.php?password=${pass}`, username: null, secret_ref: null, user_agent: null, refresh_hours: 24 });

function device(blobs = new MemoryBlobStore()) {
  const engine = new wasm.Engine();
  const core = new Core(engine, () => '');
  const store = new Store(new MemoryKV());
  const resume = new ResumeStore(store, () => 5000);
  const profiles = () => (JSON.parse(engine.profiles()) as { profiles: { id: string }[] }).profiles.map(p => p.id);
  const loader = new SourceLoader({ core, net: new Net({ fetchImpl: (url, init) => fetch(url, init as RequestInit) as never }), blobs, store,
    nowSec: () => 1000, onStatus: () => {}, onEpgUrls: () => {},
    trackedIds: () => trackedItems(store, profiles()),
    onRebound: map => { followNewIds(store, profiles(), map); resume.reload(); } });
  const refresh = async (pass: string) => {
    core.dispatch({ type: 'sources_loaded', sources: [record(pass)] });
    store.save('sources', [record(pass)]);
    await loader.refresh(record(pass), true);
    await loader.waitForParsed('l');
  };
  const items = (kind: 'live' | 'vod' | 'series') => (JSON.parse(engine.items_page(kind, '', 0, 20)) as { items: Item[] }).items;
  const named = (kind: 'live' | 'vod', name: string) => items(kind).find(i => i.name === name)!.id;
  const episodes = async () => {
    const series = items('series')[0].id;
    await loader.ensureSeriesInfo(series);
    return { series, ids: core.seriesInfo(series)!.seasons![0].episodes.map(e => e.id) };
  };
  /** Assiste um filme, outro, um canal e o segundo episódio; devolve os ids. */
  const watch = async () => {
    const eps = await episodes();
    const ids = { movie: named('vod', 'Filme Um'), other: named('vod', 'Filme Dois'), live: named('live', 'Canal Um'), episode: eps.ids[1], series: eps.series };
    for (const id of [ids.movie, ids.other, ids.episode]) engine.set_progress(id, 100, 1000, 4000);
    engine.toggle_favorite(ids.live);
    resume.save({ id: ids.movie, kind: 'vod', name: 'Filme Um' }, 100, 1000);
    resume.save({ id: ids.episode, kind: 'episode', name: 'Série', seriesId: ids.series, season: 1, number: 2 }, 200, 1000);
    resume.setWatched(ids.other, true);
    resume.setLastLive(ids.live, 'Canal Um');
    return ids;
  };
  const progressed = () => Object.keys((JSON.parse(engine.user_json()) as { progress: Record<string, unknown> }).progress).sort();
  return { engine, core, store, blobs, resume, loader, refresh, named, episodes, watch, progressed };
}

/** O que está guardado aponta para os itens que o catálogo tem agora. */
async function expectFollowed(x: ReturnType<typeof device>, old: Awaited<ReturnType<ReturnType<typeof device>['watch']>>) {
  const episode = (await x.episodes()).ids[1];
  const now = { movie: x.named('vod', 'Filme Um'), other: x.named('vod', 'Filme Dois'), live: x.named('live', 'Canal Um'), episode };
  expect(now.movie).not.toBe(old.movie);
  expect(x.progressed()).toEqual([now.movie, now.other, now.episode].sort());
  expect(x.resume.get(now.movie)?.pos).toBe(100);
  expect(x.resume.get(now.episode)?.pos).toBe(200);
  expect(x.resume.get(old.movie)).toBeUndefined();
  expect(x.resume.isWatched(now.other)).toBe(true);
  expect(x.resume.lastLive()?.id).toBe(now.live);
  expect(x.resume.recentLive().map(r => r.id)).toEqual([now.live]);
  expect(JSON.parse(x.engine.user_json()).favorites).toEqual([now.live]);
  return now;
}

describe('lista M3U com a senha trocada', () => {
  it('progresso, assistidos, recentes e favoritos seguem; voltando a senha, voltam', async () => {
    const x = device();
    await x.refresh('a');
    const old = await x.watch();
    // um segundo perfil, que não é o ativo na hora da troca
    x.engine.add_profile('p2', 'Dois');
    x.engine.select_profile('p2');
    x.resume.setProfile('p2');
    x.engine.set_progress(old.movie, 300, 1000, 4000);
    x.resume.save({ id: old.movie, kind: 'vod', name: 'Filme Um' }, 300, 1000);
    x.engine.select_profile('default');
    x.resume.setProfile('default');
    await x.refresh('b');
    const now = await expectFollowed(x, old);
    x.engine.select_profile('p2');
    x.resume.setProfile('p2');
    expect(x.progressed()).toEqual([now.movie]);
    expect(x.resume.get(now.movie)?.pos).toBe(300);
    x.engine.select_profile('default');
    x.resume.setProfile('default');
    await x.refresh('a');
    expect(x.progressed()).toEqual([old.movie, old.other, old.episode].sort());
    expect(x.resume.get(old.episode)?.pos).toBe(200);
    x.engine.free();
  });

  it('com dois candidatos iguais nada é religado nem apagado', async () => {
    const x = device();
    await x.refresh('a');
    const old = await x.watch();
    dup = true;
    await x.refresh('b');
    dup = false;
    expect(x.progressed()).toContain(old.other);
    expect(x.progressed()).not.toContain(old.movie);
    expect(x.resume.isWatched(old.other)).toBe(true);
    x.engine.free();
  });

  it('progresso mais novo no id novo não é coberto pelo antigo', async () => {
    const x = device();
    await x.refresh('a');
    await x.watch();
    await x.refresh('b');
    const idB = x.named('vod', 'Filme Um');
    await x.refresh('a');
    // o id novo já tem uma posição mais recente (vinda de outro aparelho) quando a lista volta
    x.engine.set_progress(idB, 900, 1000, 9000);
    x.resume.save({ id: idB, kind: 'vod', name: 'Filme Um' }, 900, 1000);
    x.store.save('resume', { ...x.store.load<Record<string, object>>('resume', {}), [idB]: { ...x.resume.get(idB)!, at: 9_000_000 } });
    x.resume.reload();
    await x.refresh('b');
    expect(JSON.parse(x.engine.user_json()).progress[idB]).toContain(900);
    expect(x.resume.get(idB)?.pos).toBe(900);
    x.engine.free();
  });

  it('catálogo preparado fora do núcleo, com episódios ainda não carregados (TV)', async () => {
    const x = device();
    await x.refresh('a');
    const old = await x.watch();
    // outra instância prepara a lista nova e grava o cache; esta só a adota
    const worker = device(x.blobs);
    await worker.refresh('b');
    x.core.dispatch({ type: 'sources_loaded', sources: [record('b')] });
    x.engine.set_tracked_ids!(JSON.stringify(trackedItems(x.store, ['default'])));
    expect(await x.loader.loadFromCache(record('b'))).toBe(true);
    await (x.loader as unknown as { followReboundIds(): Promise<void> }).followReboundIds();
    await expectFollowed(x, old);
    x.engine.free();
    worker.engine.free();
  });
});
