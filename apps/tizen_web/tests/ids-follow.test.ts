// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Numa lista M3U o id é o hash do endereço: trocada a senha, o que foi assistido segue para os ids novos.

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { createServer, type Server } from 'node:http';
import { createRequire } from 'node:module';
import type { AddressInfo } from 'node:net';
import { Core } from '../src/core/engine';
import { Net } from '../src/core/net';
import { followNewIds, ResumeStore, trackedItems } from '../src/core/resume';
import { SourceLoader } from '../src/core/sources';
import { App } from '../src/ui/app';
import { MemoryBlobStore, MemoryKV, saveUserData, Store } from '../src/core/storage';
import type { EngineApi, Item, SourceRecord } from '../src/types';

const wasm = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };

let server: Server;
let base = '';
/** `dup`: a lista passa a ter dois filmes iguais; nenhum deles pode herdar o progresso. */
let dup = false;
let hits = 0;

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
    hits++;
    res.shouldKeepAlive = false;
    res.writeHead(200);
    const query = new URL(req.url ?? '/', 'http://localhost').searchParams;
    res.end(query.has('outra')
      ? `#EXTM3U\n#EXTINF:-1 group-title="Filmes",De Outra Lista\n${base}/outra/1.mp4\n`
      : list(query.get('password') ?? ''));
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(async () => { server.closeAllConnections(); await new Promise<void>(resolve => server.close(() => resolve())); });

const record = (pass: string): SourceRecord => ({ id: 'l', name: 'Lista', kind: 'm3u_url', url: `${base}/get.php?password=${pass}`, username: null, secret_ref: null, user_agent: null, refresh_hours: 24 });

function device(blobs = new MemoryBlobStore(), store = new Store(new MemoryKV()), onStatus: () => void = () => {}) {
  const engine = new wasm.Engine();
  const core = new Core(engine, () => '');
  const resume = new ResumeStore(store, () => 5000);
  const profiles = () => (JSON.parse(engine.profiles()) as { profiles: { id: string }[] }).profiles.map(p => p.id);
  const loader = new SourceLoader({ core, net: new Net({ fetchImpl: (url, init) => fetch(url, init as RequestInit) as never }), blobs, store,
    nowSec: () => 1000, onStatus, onEpgUrls: () => {},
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

describe('atualização interrompida', () => {
  it('app fechado entre a gravação da lista nova e a adoção: a abertura religa pelo que foi anotado antes', async () => {
    const x = device();
    await x.refresh('a');
    const old = await x.watch();
    await x.refresh('a'); // anota as identidades antes de baixar
    const saved = (x.engine as unknown as { user_json(): string }).user_json();
    const worker = device(x.blobs);
    await worker.refresh('b'); // grava o cache novo; o app fecha antes de adotá-lo
    const reopened = device(x.blobs, x.store);
    (reopened.engine as unknown as { load_user_json(json: string): void }).load_user_json(saved);
    reopened.core.dispatch({ type: 'sources_loaded', sources: [record('b')] });
    await reopened.loader.loadAllFromCache([record('b')]);
    await (reopened.loader as unknown as { followReboundIds(): Promise<void> }).followReboundIds();
    await expectFollowed(reopened, old);
    for (const d of [x, worker, reopened]) d.engine.free();
  });

  it('filmes e canais seguem mesmo que a atualização falhe depois de publicar', async () => {
    let fail = false;
    let before = '';
    const x: ReturnType<typeof device> = device(new MemoryBlobStore(), new Store(new MemoryKV()), () => {
      if (fail && x.named('vod', 'Filme Um') !== before) throw new Error('falha depois da publicação');
    });
    await x.refresh('a');
    const old = await x.watch();
    before = old.movie;
    fail = true;
    const outcome = await x.refresh('b').then(() => 'ok', () => 'falhou');
    fail = false;
    expect(outcome).toBe('falhou');
    expect(x.resume.get(x.named('vod', 'Filme Um'))?.pos).toBe(100);
    x.engine.free();
  });
});

type Loading = { ensureSeriesInfo(series: string): Promise<void>; followReboundIds(): Promise<void>; d: { isPlaying?: () => boolean } };

describe('espera antes e depois da atualização', () => {
  it('edição enquanto os episódios do histórico carregam não liga para o endereço antigo', async () => {
    const x = device();
    await x.refresh('a');
    await x.watch();
    // reaberto: os episódios da série assistida ainda não foram carregados
    const reopened = device(x.blobs, x.store);
    (reopened.engine as unknown as { load_user_json(json: string): void }).load_user_json((x.engine as unknown as { user_json(): string }).user_json());
    reopened.core.dispatch({ type: 'sources_loaded', sources: [record('a')] });
    await reopened.loader.loadAllFromCache([record('a')]);
    const loader = reopened.loader as unknown as Loading;
    const load = loader.ensureSeriesInfo.bind(reopened.loader);
    let release = () => {};
    const gate = new Promise<void>(resolve => { release = resolve; });
    const spy = vi.spyOn(loader, 'ensureSeriesInfo').mockImplementation(async series => { await gate; await load(series); });
    const before = hits;
    const run = reopened.loader.refresh(record('a'), true).then(() => 'publicada', (e: Error) => e.message);
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    reopened.loader.supersede('l'); // o que a edição da lista faz
    release();
    expect(await run).toBe('source_changed');
    expect(hits).toBe(before);
    for (const d of [x, reopened]) d.engine.free();
  });

  it('histórico de outra lista não faz a abertura recarregar as séries', async () => {
    const x = device();
    const outra: SourceRecord = { ...record('a'), id: 'm', name: 'Outra', url: `${base}/get.php?outra=1` };
    x.core.dispatch({ type: 'sources_loaded', sources: [record('a'), outra] });
    x.store.save('sources', [record('a'), outra]);
    for (const source of [record('a'), outra]) {
      await x.loader.refresh(source, true);
      await x.loader.waitForParsed(source.id);
    }
    const eps = await x.episodes();
    for (const id of [eps.ids[1], x.named('vod', 'Filme Um'), x.named('vod', 'De Outra Lista')]) {
      x.engine.set_progress(id, 100, 1000, 4000);
      x.resume.save({ id, kind: 'vod', name: 'x' }, 100, 1000);
    }
    await x.loader.refresh(record('a'), true); // anota as identidades
    const reopened = device(x.blobs, x.store);
    (reopened.engine as unknown as { load_user_json(json: string): void }).load_user_json((x.engine as unknown as { user_json(): string }).user_json());
    reopened.core.dispatch({ type: 'sources_loaded', sources: [record('a'), outra] });
    const spy = vi.spyOn(reopened.loader as unknown as Loading, 'ensureSeriesInfo');
    await reopened.loader.loadAllFromCache([record('a'), outra]);
    await (reopened.loader as unknown as Loading).followReboundIds();
    expect(spy).not.toHaveBeenCalled();
    for (const d of [x, reopened]) d.engine.free();
  });

  it('os episódios a religar só carregam com a TV sem vídeo', async () => {
    const x = device();
    const loader = x.loader as unknown as Loading;
    (x.engine as unknown as { pending_episode_series(): string }).pending_episode_series = () => '["l:serie"]';
    const spy = vi.spyOn(loader, 'ensureSeriesInfo').mockResolvedValue(undefined);
    let playing = true;
    loader.d.isPlaying = () => playing;
    const run = loader.followReboundIds();
    await new Promise(resolve => setTimeout(resolve, 100));
    expect(spy).not.toHaveBeenCalled();
    playing = false;
    await run;
    expect(spy).toHaveBeenCalledTimes(1);
    x.engine.free();
  });
});

describe('sem espaço para gravar', () => {
  it('saem os dados de religação e o principal é gravado', () => {
    const kv = new MemoryKV();
    const set = kv.setItem.bind(kv);
    kv.setItem = (key: string, value: string) => { if (value.length > 200) throw new Error('QuotaExceededError'); set(key, value); };
    const store = new Store(kv);
    const user = { favorites: ['a'], history_keys: { a: 'x'.repeat(300) } as Record<string, string> };
    const raw = { user_json: () => JSON.stringify(user), drop_rebinding_aids: () => { user.history_keys = {}; } };
    expect(saveUserData(store, raw)).toBe(true);
    expect(store.load<{ favorites: string[] }>('user', { favorites: [] }).favorites).toEqual(['a']);
    user.favorites = ['y'.repeat(300)];
    expect(saveUserData(store, raw)).toBe(false);
  });
});

describe('sem espaço para o que a casca guarda', () => {
  /** Armazenamento em que, depois de `full()`, nada novo é gravado até `free()`. */
  const limited = () => {
    const kv = new MemoryKV();
    const set = kv.setItem.bind(kv);
    let blocked = false;
    kv.setItem = (key: string, value: string) => { if (blocked) throw new Error('QuotaExceededError'); set(key, value); };
    const store = new Store(kv);
    store.save('watched', ['a']);
    return { store, full: () => { blocked = true; }, free: () => { blocked = false; } };
  };

  it('libera os dados de religação e tenta de novo, ou diz que não gravou', () => {
    const x = limited();
    x.full();
    expect(followNewIds(x.store, ['default'], { a: 'b' })).toBe(false);
    expect(followNewIds(x.store, ['default'], { a: 'b' }, () => x.free())).toBe(true);
    expect(x.store.load<string[]>('watched', [])).toEqual(['b']);
  });

  it('o núcleo nativo só é confirmado depois de gravado', () => {
    const x = limited();
    const ack = vi.fn();
    const drop = vi.fn();
    const toast = vi.fn();
    const app = Object.assign(Object.create(App.prototype), {
      store: x.store, core: { raw: { take_rebound_ids: () => '{"a":"b"}', ack_rebound_ids: ack, drop_rebinding_aids: drop, user_json: () => '{}' } },
      resume: { reload: () => {} }, profileIds: () => ['default'], persistUser: () => {}, refresh: () => {}, pushTrackedIds: () => {}, toast,
    }) as { followNativeIds(): void };
    x.full();
    app.followNativeIds();
    app.followNativeIds();
    expect(drop).toHaveBeenCalled();
    expect(ack).not.toHaveBeenCalled();
    expect(toast).toHaveBeenCalledTimes(1);
    x.free();
    app.followNativeIds();
    expect(ack).toHaveBeenCalledTimes(1);
    expect(x.store.load<string[]>('watched', [])).toEqual(['b']);
  });

  it('avisa quando o continuar assistindo ou o assistido não são gravados', () => {
    const x = limited();
    const failed = vi.fn();
    const resume = new ResumeStore(x.store, () => 5000, undefined, failed);
    x.full();
    resume.save({ id: 'm', kind: 'vod', name: 'm' }, 100, 1000);
    expect(failed).toHaveBeenCalled();
    failed.mockClear();
    resume.setWatched('m', true);
    expect(failed).toHaveBeenCalled();
  });
});

describe('troca de ids no que a casca guarda', () => {
  const stored = () => {
    const store = new Store(new MemoryKV());
    const entry = (id: string, pos: number, at: number) => ({ id, kind: 'vod', name: id, pos, dur: 1000, at, done: false });
    store.save('resume', { entries: { a: entry('a', 1, 10), b: entry('b', 2, 20) } });
    store.save('watched', ['a', 'b']);
    store.save('watchedat', { a: 10, b: 20 });
    return store;
  };
  const positions = (store: Store) => Object.fromEntries(Object.entries(store.load<{ entries: Record<string, { pos: number }> }>('resume', { entries: {} }).entries).map(([id, e]) => [id, e.pos]));

  it('troca sem mudança não apaga nada', () => {
    const store = stored();
    followNewIds(store, ['default'], { a: 'a' });
    expect(positions(store)).toEqual({ a: 1, b: 2 });
    expect(store.load('watchedat', {})).toEqual({ a: 10, b: 20 });
  });

  it('em cadeia e cruzada, cada um leva o que era seu', () => {
    const chain = stored();
    followNewIds(chain, ['default'], { a: 'b', b: 'c' });
    expect(positions(chain)).toEqual({ b: 1, c: 2 });
    const swap = stored();
    followNewIds(swap, ['default'], { a: 'b', b: 'a' });
    expect(positions(swap)).toEqual({ a: 2, b: 1 });
    expect(swap.load('watchedat', {})).toEqual({ a: 20, b: 10 });
    expect(swap.load<string[]>('watched', []).sort()).toEqual(['a', 'b']);
  });
});
