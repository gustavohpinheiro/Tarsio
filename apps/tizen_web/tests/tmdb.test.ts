// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { gzipSync } from 'node:zlib';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { Core } from '../src/core/engine';
import type { Net } from '../src/core/net';
import { ImdbManager } from '../src/core/imdb';
import { avatarSearchPath, personCreditsPath, estimateSecs, RateLimiter, retryDelaySecs, scrub, SECRET_REF, TmdbManager, type SleepFn } from '../src/core/tmdb';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import { allKeys, rowOf, setLang } from '../src/ui/strings';
import type { EngineApi, TmdbSessionApi } from '../src/types';
import { canonical } from '../../relay/src/tmdb.js';

const { Engine: RulesEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const rules = new RulesEngine();
// Relógio real: o núcleo wasm também lê a hora do sistema, e data no futuro (além de 1 dia) vale como vencida.
const NOW = Math.floor(Date.now() / 1000);
const KEY = 'chave-de-teste';

describe('regras puras', () => {
  it('passa os caminhos web reais pela lista do relay', () => {
    for (const path of [avatarSearchPath('Chão'), personCreditsPath(42, 'en'), personCreditsPath(42, 'es')]) {
      expect(canonical(new URL('https://relay.invalid/tmdb' + path))).not.toBeNull();
    }
  });

  it('estimativa: ceil(n * 4 / 20)', () => {
    expect(estimateSecs(rules, 0)).toBe(0);
    expect(estimateSecs(rules, 100)).toBe(20);
    expect(estimateSecs(rules, 20)).toBe(4);
  });

  it('Retry-After: segundos, padrão 2·2^tentativa, teto de 60 s', () => {
    expect(retryDelaySecs(rules, '3', 0)).toBe(3);
    expect(retryDelaySecs(rules, '999', 0)).toBe(60);
    expect(retryDelaySecs(rules, null, 0)).toBe(2);
    expect(retryDelaySecs(rules, null, 2)).toBe(8);
    expect(retryDelaySecs(rules, null, 9)).toBe(60);
  });

  it('limitador: no máximo `perSec` pedidos por segundo', async () => {
    let t = 0;
    const slept: number[] = [];
    const sleep: SleepFn = async (ms) => {
      slept.push(ms);
      t += ms;
    };
    const rl = new RateLimiter(rules, 20, () => t, sleep);
    for (let i = 0; i < 20; i++) await rl.take(); // balde cheio: sem espera
    expect(slept).toEqual([]);
    for (let i = 0; i < 20; i++) await rl.take();
    expect(t).toBeGreaterThanOrEqual(950); // mais 20 pedidos custam ~1 s
    expect(t).toBeLessThanOrEqual(1100);
  });

  it('scrub tira chave e URLs', () => {
    const m = scrub(`falhou https://api.themoviedb.org/3/x?api_key=${KEY} com ${KEY}`, KEY);
    expect(m).not.toContain(KEY);
    expect(m).not.toContain('themoviedb');
  });

  it('textos tmdb.* existem nos três idiomas e a atribuição é a exigida', () => {
    const ks = allKeys().filter((k) => k.startsWith('tmdb.'));
    expect(ks.length).toBeGreaterThan(20);
    for (const k of ks) expect(rowOf(k)!.every((s) => s.length > 0), k).toBe(true);
    expect(rowOf('tmdb.attribution')![0]).toBe('Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.');
    expect(rowOf('tmdb.attribution')![1]).toBe('This product uses the TMDB API but is not endorsed or certified by TMDB.');
    expect(rowOf('tmdb.attribution')![2]).toBe('Este producto usa la API de TMDB, pero no está respaldado ni certificado por TMDB.');
    expect(rowOf('set.copyright')![0]).toContain('gustavohpinheiro');
    expect(rowOf('tmdb.title')![0]).toBe('TMDb (opcional)');
    const svg = fs.readFileSync(path.resolve(import.meta.dirname, '../src/assets/brand/tmdb-logo.svg'), 'utf8');
    expect(svg).toContain('<svg');
    const settingsSrc = fs.readFileSync(path.resolve(import.meta.dirname, '../src/ui/screens/settings.ts'), 'utf8');
    expect(settingsSrc).toContain('tmdb-logo.svg');
    expect(settingsSrc).toContain("tr('tmdb.attribution')");
  });
});

// ------------------------------------------------------------------------- wasm real (Node)

const wasmDir = path.resolve(__dirname, 'wasm-node');
const has = fs.existsSync(path.join(wasmDir, 'iptv_wasm.js'));

const gz = (s: string) => new Uint8Array(gzipSync(Buffer.from(s, 'utf8')));
const AKAS = 'titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n';
const BASICS =
  'tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n' +
  'tt0000001\tmovie\tFilme Bom\tFilme Bom\t0\t2020\t\\N\t100\tDrama\n' +
  'tt0000002\tmovie\tFilme Bom Original\tFilme Bom Original\t0\t2020\t\\N\t100\tDrama\n';
const RATINGS = 'tconst\taverageRating\tnumVotes\ntt0000001\t6.0\t1000\ntt0000002\t8.8\t200000\n';
const poster = (f: string) => `https://image.tmdb.org/t/p/w300/${f}`;
const M3U =
  '#EXTM3U\n' +
  `#EXTINF:-1 tvg-logo="${poster('abc.jpg')}" group-title="FILMES | DRAMA",Filme Bom (2020)\nhttp://h/movie/u/p/1.mp4\n` +
  `#EXTINF:-1 tvg-logo="${poster('zzz.jpg')}" group-title="FILMES | DRAMA",Sem Registro No Tmdb (2019)\nhttp://h/movie/u/p/2.mp4\n`;

interface Call {
  url: string;
  headers?: Record<string, string>;
}

type Reply = { status: number; body?: string; headers?: Record<string, string> };
type Handler = (url: URL, n: number) => Reply | Promise<Reply>;

/** Rede falsa: IMDb (title.ratings em fluxo) e TMDb (JSON enlatado pelo `tmdb`). */
function fakeNet(tmdb: Handler) {
  const calls: Call[] = [];
  const hits = new Map<string, number>();
  const net = {
    dev: false,
    resolve: (u: string) => u,
    devFileUrl: (p: string) => 'dev:' + p,
    open: async (url: string, o: { signal?: AbortSignal; headers?: Record<string, string> } = {}) => {
      calls.push({ url, headers: o.headers });
      if (o.signal?.aborted) throw new Error('cancelado');
      if (url.includes('datasets.imdbws.com')) {
        const bytes = gz(RATINGS);
        let i = 0;
        return {
          ok: true,
          status: 200,
          headers: { get: () => null },
          arrayBuffer: async () => bytes.buffer,
          body: { getReader: () => ({ read: async () => (i++ === 0 ? { done: false, value: bytes } : { done: true }) }) },
        };
      }
      const u = new URL(url);
      const n = (hits.get(u.pathname) ?? 0) + 1;
      hits.set(u.pathname, n);
      const r = await tmdb(u, n);
      const enc = new TextEncoder().encode(r.body ?? '{}');
      return {
        ok: r.status >= 200 && r.status < 300,
        status: r.status,
        headers: { get: (h: string) => r.headers?.[h.toLowerCase()] ?? null },
        arrayBuffer: async () => enc.buffer.slice(enc.byteOffset, enc.byteOffset + enc.byteLength),
        body: null,
      };
    },
  };
  const tmdbCalls = () => calls.filter((c) => c.url.includes('api.themoviedb.org'));
  return { net: net as never, calls, tmdbCalls };
}

/** TMDb falso: "Filme Bom" -> id 100 com a capa /abc.jpg e `imdb_id` tt0000002; o resto não existe. */
const goodTmdb: Handler = (u) => {
  if (u.pathname === '/3/search/movie') {
    const q = u.searchParams.get('query') ?? '';
    if (q.startsWith('Filme Bom')) return { status: 200, body: JSON.stringify({ results: [{ id: 100, poster_path: '/abc.jpg' }] }) };
    return { status: 200, body: JSON.stringify({ results: [] }) };
  }
  if (u.pathname === '/3/movie/100') {
    return {
      status: 200,
      body: JSON.stringify({ id: 100, poster_path: '/abc.jpg', title: 'Filme Bom', release_date: '2020-05-01', external_ids: { imdb_id: 'tt0000002' } }),
    };
  }
  if (u.pathname === '/3/configuration') return { status: 200, body: '{"images":{}}' };
  return { status: 404 };
};

describe.runIf(has)('TmdbManager com o wasm real e rede falsa', () => {
  const req = createRequire(import.meta.url);
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const wasm = req(path.join(wasmDir, 'iptv_wasm.js')) as {
    Engine: new () => EngineApi;
    tmdb_session: (j: string) => TmdbSessionApi;
  };

  /** Núcleo com a lista carregada e o IMDb já casado (Filme Bom -> tt0000001, por título/ano). */
  function setup(tmdb: Handler, o: { ratePerSec?: number; relayUrl?: string; playlist?: string; noImdb?: boolean; nowSec?: () => number } = {}) {
    const e = new wasm.Engine();
    e.load_m3u('s1', new TextEncoder().encode(o.playlist ?? M3U), undefined);
    const job = e.imdb_job(2026);
    if (!o.noImdb) [AKAS, BASICS, RATINGS].forEach((t, i) => {
      job.begin(i);
      job.push(gz(t));
      job.end();
    });
    if (!o.noImdb) e.imdb_merge(job.finish(NOW));
    const core = new Core(e, (() => '') as never, undefined, (j) => wasm.tmdb_session(j));
    const n = fakeNet(tmdb);
    const kv = new MemoryKV();
    const store = new Store(kv);
    const blobs = new MemoryBlobStore();
    const imdb = new ImdbManager({ core, net: n.net, store, blobs, nowSec: () => NOW, localDir: () => '' });
    imdb.meta.updatedAt = o.noImdb ? 0 : NOW - 10;
    const sleeps: number[] = [];
    const tm = new TmdbManager({
      core,
      relayUrl: o.relayUrl,
      net: n.net,
      store,
      imdb,
      nowSec: o.nowSec ?? (() => NOW),
      sleep: async (ms, signal) => {
        sleeps.push(ms);
        if (signal?.aborted) throw new Error('cancelado');
      },
      ratePerSec: o.ratePerSec ?? 100_000,
    });
    const items = () => (JSON.parse(e.items_page('vod', '', 0, 20)) as { items: { name: string; imdb?: { r: number; id: string } }[] }).items;
    return { e, core, tm, imdb, n, kv, store, blobs, sleeps, items };
  }

  it('não inicia a importação grande durante recuo do servidor', () => {
    const s = setup(goodTmdb, { noImdb: true });
    expect(s.imdb.autoCheck(false, 25)).toBe(false);
    expect(s.imdb.state.running).toBe(false);
    expect(s.n.calls).toHaveLength(0);
  });

  it('usa recuo crescente e exige falhas repetidas durante três dias', async () => {
    let now = NOW;
    const s = setup(() => ({ status: 429, headers: { 'retry-after': '1' } }), { nowSec: () => now });
    s.tm.setKey(KEY);
    for (const delay of [900, 3600, 21600, 86400]) {
      await s.tm.run(false);
      expect(s.store.load('tmdb-retry-at', 0) - now).toBe(delay);
      now += delay;
    }
    expect(s.tm.canUseImdbFallback()).toBe(false);
    now = NOW + 3 * 86400;
    expect(s.tm.canUseImdbFallback()).toBe(false);
    await s.tm.run(false);
    expect(s.tm.canUseImdbFallback()).toBe(true);
  });

  it('erro persistente de um título não mantém indisponibilidade após serviço responder', async () => {
    let now = NOW;
    const s = setup((url, n) => {
      if (url.pathname.endsWith('/configuration')) return { status: 200, body: '{}' };
      if (url.searchParams.get('query')?.startsWith('Sem Registro')) return { status: 503 };
      return goodTmdb(url, n);
    }, { nowSec: () => now });
    s.tm.setKey(KEY); s.tm.setAll(true);
    await s.tm.run(false);
    expect(s.tm.state.error).toBeTruthy();
    expect(s.store.load('tmdb-outage-since', 0)).toBe(0);
    now += 3 * 86400;
    await s.tm.run(false);
    expect(s.store.load('tmdb-outage-since', 0)).toBe(0);
    expect(s.tm.canUseImdbFallback()).toBe(false);
  });

  it('guarda 400 do relay como resultado negativo', async () => {
    const s = setup(() => ({ status: 400 }), { relayUrl: 'https://relay.invalid', noImdb: true });
    await s.tm.run(false);
    expect(s.tm.state.error).toBeNull();
    expect(s.tm.counts.checked).toBeGreaterThan(0);
  });

  it('fila pequena limitada pelo servidor mantém recuo e não vira sucesso', async () => {
    const s = setup(() => ({ status: 429, headers: { 'retry-after': '1' } }));
    s.tm.setKey(KEY);
    await s.tm.run(false);
    expect(s.tm.state.error).toBeTruthy();
    expect(s.tm.canUseImdbFallback()).toBe(false);
    expect(s.tm.counts.checked).toBe(0);
  });

  it('mantém a reserva adiada após erro transitório e libera após três dias', async () => {
    let now = NOW;
    const s = setup(() => ({ status: 429, headers: { 'retry-after': '1' } }), { nowSec: () => now });
    s.tm.setKey(KEY);
    await s.tm.run(false);
    expect(s.tm.state.error).toBeTruthy();
    expect(s.tm.canUseImdbFallback()).toBe(false);
    now += 3 * 86400;
    expect(s.tm.canUseImdbFallback()).toBe(false);
    await s.tm.run(false);
    expect(s.tm.canUseImdbFallback()).toBe(true);
  });

  it('retoma uma varredura de refazer sem esquecer o modo completo', async () => {
    let started!: () => void;
    const ready = new Promise<void>(resolve => { started = resolve; });
    let first = true;
    const s = setup((url, n) => {
      if (first) { first = false; started(); return new Promise<Reply>(() => {}); }
      return goodTmdb(url, n);
    });
    s.tm.setKey(KEY);
    const work = s.tm.redoForImdb(); await ready;
    s.tm.interrupt(); await work;
    expect(s.tm.hasResume()).toBe(true);
    expect(s.tm.autoCheck()).toBe(true);
    await vi.waitFor(() => expect(s.tm.hasResume()).toBe(false));
    expect(s.tm.counts.confirmed).toBeGreaterThan(0);
  });

  it('mantém a nota visível durante um refazer demorado e cancelado', async () => {
    let started!: () => void;
    const ready = new Promise<void>(resolve => { started = resolve; });
    const s = setup(() => { started(); return new Promise<Reply>(() => {}); });
    const before = s.items().find(i => i.name.startsWith('Filme Bom'))?.imdb?.id;
    s.tm.setKey(KEY);
    const work = s.tm.redoForImdb();
    await ready;
    expect(s.items().find(i => i.name.startsWith('Filme Bom'))?.imdb?.id).toBe(before);
    s.tm.cancel();
    await work;
    expect(s.items().find(i => i.name.startsWith('Filme Bom'))?.imdb?.id).toBe(before);
  });

  it('preserva notas existentes quando refazer falha', async () => {
    const s = setup(() => ({ status: 401 }));
    const before = s.items().find(i => i.name.startsWith('Filme Bom'))?.imdb?.id;
    s.tm.setKey(KEY);
    expect(await s.tm.redoForImdb()).toBe(true);
    expect(s.tm.state.error).toBeTruthy();
    expect(s.items().find(i => i.name.startsWith('Filme Bom'))?.imdb?.id).toBe(before);
  });

  it('refaz casamento pelo TMDb e arquivo diário sem bases grandes', async () => {
    const playlist = '#EXTM3U\n#EXTINF:-1 tvg-logo="https://image.tmdb.org/t/p/w300/abc.jpg" group-title="FILMES | DRAMA",Filme Bom (2020)\nhttp://h/movie/u/p/1.mp4\n';
    const s = setup(goodTmdb, { playlist });
    s.tm.setKey(KEY);
    expect(await s.tm.redoForImdb()).toBe(true);
    expect(s.tm.state.error).toBeNull();
    expect(s.items()[0].imdb?.id).toBe('tt0000002');
    expect(s.n.calls.some(c => c.url.includes('title.ratings.tsv.gz'))).toBe(true);
    expect(s.n.calls.some(c => /title\.(akas|basics)\.tsv/.test(c.url))).toBe(false);
  });

  it('adiciona nota diária que passou a existir para ID já identificado', async () => {
    const s = setup(goodTmdb, { noImdb: true });
    s.e.tmdb_merge(JSON.stringify([{ k: 'm', key: 'filme bom|2020', tmdb_id: 100, imdb_id: 'tt0000002', ph: 1, at: NOW, by: 2 }]));
    s.e.tmdb_apply('[]', NOW);
    expect(s.items()[0].imdb).toBeUndefined();
    s.imdb.meta.updatedAt = NOW - 86401;
    expect(s.imdb.known()).toBeGreaterThan(0);
    await s.imdb.run({ redo: false, full: false, ratings: true });
    expect(s.imdb.state.error).toBeNull();
    expect(s.items()[0].imdb?.id).toBe('tt0000002');
  });

  it('identifica item sem capa antes da primeira importação IMDb', async () => {
    const playlist = '#EXTM3U\n#EXTINF:-1 group-title="FILMES | DRAMA",Filme Bom (2020)\nhttp://h/movie/u/p/1.mp4\n';
    const s = setup(u => {
      if (u.pathname === '/tmdb/search/movie') return { status: 200, body: '{"results":[{"id":100,"title":"Filme Bom","release_date":"2020-01-01"}]}' };
      if (u.pathname === '/tmdb/movie/100') return { status: 200, body: '{"id":100,"external_ids":{"imdb_id":"tt0000002"}}' };
      return { status: 404 };
    }, { relayUrl: 'https://relay.invalid', playlist, noImdb: true });
    expect(await s.tm.startBeforeImdb()).toBe(true);
    while (s.tm.state.running) await new Promise(resolve => setTimeout(resolve, 1));
    expect(s.tm.state.error).toBeNull();
    expect(s.items()[0].imdb?.id).toBe('tt0000002');
    expect(s.n.calls.some(c => c.url.includes('tarsio_class=scan'))).toBe(true);
    expect(s.n.calls.some(c => c.url.includes('title.ratings.tsv.gz'))).toBe(true);
    expect(s.n.calls.some(c => /title\.(akas|basics)\.tsv/.test(c.url))).toBe(false);
  });

  it('usa o servidor sem chave e a chave pessoal tem prioridade', async () => {
    const s = setup(() => ({ status: 200, body: '{"images":{}}' }), { relayUrl: 'https://relay.invalid' });
    expect(s.tm.hasKey()).toBe(true);
    expect((await s.tm.testKey()).ok).toBe(true);
    expect(s.n.calls[0].url).toBe('https://relay.invalid/tmdb/configuration');
    expect(s.n.calls[0].headers?.Authorization).toBeUndefined();
    s.tm.setKey(KEY);
    expect((await s.tm.testKey()).ok).toBe(true);
    expect(s.n.calls[1].url).toContain('api.themoviedb.org/3/configuration?api_key=');
  });

  it('sem chave nada muda: não consulta nada e a fila não dispara', async () => {
    const s = setup(goodTmdb);
    expect(s.tm.hasKey()).toBe(false);
    expect(s.tm.autoCheck()).toBe(false);
    await s.tm.run(false);
    expect(s.n.tmdbCalls()).toHaveLength(0);
    expect(await s.tm.searchAvatar('Ana')).toEqual([]);
    expect(s.n.tmdbCalls()).toHaveLength(0);
    expect(s.items().find((i) => i.name.startsWith('Filme Bom'))?.imdb?.id).toBe('tt0000001');
  });

  it('busca fotos e filtra caminhos inválidos', async () => {
    const s = setup(() => ({ status: 200, body: JSON.stringify({ results: [
      { media_type: 'person', name: 'Ana', profile_path: '/ana.jpg' },
      { media_type: 'movie', title: 'Filme', poster_path: '//host/a' },
    ] }) }));
    s.tm.setKey(KEY);
    expect(await s.tm.searchAvatar('Ana')).toEqual([{ label: 'Ana', path: '/ana.jpg' }]);
  });

  it('refazer notas não serializa o estado repetidamente durante falha de rede', async () => {
    const s = setup(goodTmdb);
    const serializa = vi.spyOn(s.e, 'imdb_state_json');
    (s.n.net as unknown as { open: () => Promise<unknown> }).open = () => Promise.reject(new Error('falha'));
    await s.imdb.run({ redo: true, full: true, ratings: false });
    expect(s.imdb.state.error).toBeTruthy();
    expect(serializa.mock.calls.length).toBeLessThanOrEqual(1);
  });

  it('refazer notas inclui itens já casados e só os substitui depois do download', async () => {
    const s = setup(goodTmdb);
    const before = s.e.imdb_state_json();
    let fail!: (reason: Error) => void; let started!: () => void;
    const ready = new Promise<void>(resolve => { started = resolve; });
    const net = s.n.net as unknown as Net;
    const original = net.open.bind(net);
    (s.n.net as unknown as { open: typeof original }).open = () => { started(); return new Promise((_resolve, reject) => { fail = reject; }); };
    const work = s.imdb.run({ redo: true, full: true, ratings: false });
    await ready; expect(s.e.imdb_state_json()).toBe(before);
    fail(new Error('falha')); await work;
    expect(s.e.imdb_state_json()).toBe(before);
    (s.n.net as unknown as { open: typeof original }).open = async (url, options) => {
      if (!url.includes('datasets.imdbws.com')) return original(url, options);
      const data = gz(url.includes('akas') ? AKAS : url.includes('basics') ? BASICS : RATINGS);
      let read = false;
      return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => data.buffer as ArrayBuffer,
        body: { getReader: () => ({ read: async () => read ? { done: true } : (read = true, { done: false, value: data }) }) } };
    };
    await s.imdb.run({ redo: true, full: true, ratings: false });
    expect(s.imdb.state.error).toBeNull();
    expect(s.items().find(i => i.name.startsWith('Filme Bom'))?.imdb?.id).toBe('tt0000001');
  });

  it('confirmação pela capa sobrepõe o casamento por título (ponta a ponta) e a chave fica só no cofre', async () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY);
    expect(s.tm.hasKey()).toBe(true);
    s.tm.setAll(true); // o casamento por título/ano parecia certo: só entra com "verificar todos"
    expect(s.tm.queueCount(true)).toBe(2);
    await s.tm.run(false);
    expect(s.tm.state.error).toBeNull();
    expect(s.tm.state.running).toBe(false);

    const filme = s.items().find((i) => i.name.startsWith('Filme Bom'))!;
    expect(filme.imdb).toMatchObject({ id: 'tt0000002', r: 8.8 });
    expect(s.tm.counts.confirmed).toBe(1);
    expect(s.tm.counts.unapplied).toBe(0);

    // a chave viajou como api_key e não ficou em nenhum outro lugar do armazenamento
    const urls = s.n.tmdbCalls().map((c) => c.url);
    expect(urls.every((u) => u.includes('api_key=' + KEY))).toBe(true);
    expect(JSON.parse(s.kv.getItem('tarsio:secrets')!).data[SECRET_REF]).toBe(KEY);
    for (const k of ['tarsio:tmdb', 'tarsio:imdb', 'tarsio:prefs']) expect(s.kv.getItem(k) ?? '').not.toContain(KEY);
    // o estado persistido (IndexedDB) leva as conferências, sem a chave
    const blob = await s.blobs.get('imdb-state');
    expect(blob).not.toBeNull();
    expect(new TextDecoder().decode(blob!)).not.toContain(KEY);
  });

  it('cache negativo e sem nova consulta na segunda execução', async () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    await s.tm.run(false);
    const first = s.n.tmdbCalls().length;
    expect(first).toBeGreaterThan(2);
    // "Sem Registro" não existe: ficou gravado como não encontrado
    expect(s.tm.counts.checked).toBe(2);
    expect(s.tm.queueCount(true)).toBe(0);
    await s.tm.run(false);
    expect(s.n.tmdbCalls()).toHaveLength(first);
    expect(s.tm.autoCheck()).toBe(true); // agenda a contagem em fatias
    await vi.waitFor(() => expect((s.tm as unknown as { autoQueuePending: boolean }).autoQueuePending).toBe(false));
    expect(s.tm.state.running).toBe(false);
    // "Conferir de novo" esquece e consulta tudo outra vez
    await s.tm.run(true);
    expect(s.n.tmdbCalls().length).toBeGreaterThanOrEqual(first * 2);
  });

  it('404 vira "não encontrado" (feed_missing) e fica no cache negativo', async () => {
    const s = setup(() => ({ status: 404 }));
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    await s.tm.run(false);
    expect(s.tm.state.error).toBeNull();
    expect(s.tm.counts.checked).toBe(2);
    expect(s.tm.counts.confirmed).toBe(0);
    expect(s.tm.queueCount(true)).toBe(0);
  });

  it('429: espera o Retry-After uma vez e depois conclui', async () => {
    let first = true;
    const s = setup((u, n) => {
      if (first && u.pathname === '/3/search/movie') {
        first = false;
        return { status: 429, headers: { 'retry-after': '3' } };
      }
      return goodTmdb(u, n);
    });
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    await s.tm.run(false);
    expect(s.tm.state.error).toBeNull();
    expect(s.sleeps).toContain(3000);
    expect(s.tm.counts.confirmed).toBe(1);
  });

  it('401 aborta a execução com mensagem clara, sem a chave e sem insistir no modo automático', async () => {
    const s = setup(() => ({ status: 401, body: '{"status_message":"Invalid API key"}' }));
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    await s.tm.run(false);
    expect(s.tm.state.error).toMatch(/Chave do TMDb recusada/);
    expect(s.tm.state.error).not.toContain(KEY);
    expect(s.tm.state.running).toBe(false);
    expect(s.tm.counts.checked).toBe(0);
    expect(s.tm.autoCheck()).toBe(false);
    expect(s.tm.queueCount(true)).toBe(2); // nada foi gravado: tenta de novo com chave nova
    // trocar a chave libera de novo
    s.tm.setKey('outra-chave-de-teste');
    expect(s.tm.state.error).toBeNull();
  });

  it('falhas de rede com a chave na mensagem: nada vaza e o item é pulado (não gravado)', async () => {
    const s = setup(() => ({ status: 500 }));
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    const net = s.n as unknown as { open: (u: string, o: unknown) => Promise<unknown> };
    const real = net.open;
    net.open = async (u: string, o: unknown) => {
      if (u.includes('themoviedb')) throw new Error(`fetch failed ${u}`);
      return real(u, o);
    };
    await s.tm.run(false);
    expect(JSON.stringify(s.tm.state)).not.toContain(KEY);
    expect(s.tm.counts.checked).toBe(0); // pulados: tentam de novo na próxima vez
    expect(s.tm.queueCount(true)).toBe(2);
    const t = await s.tm.testKey();
    expect(t.ok).toBe(false);
    expect(JSON.stringify(t)).not.toContain(KEY);
    expect(JSON.stringify(t)).not.toContain('themoviedb');
  });

  it('token v4 (eyJ…) vai no cabeçalho Authorization e não na URL', async () => {
    const s = setup(goodTmdb);
    s.tm.setKey('eyJ-token-de-teste');
    s.tm.setAll(true);
    await s.tm.run(false);
    const calls = s.n.tmdbCalls();
    expect(calls.length).toBeGreaterThan(0);
    for (const c of calls) {
      expect(c.headers?.Authorization).toBe('Bearer eyJ-token-de-teste');
      expect(c.url).not.toContain('api_key');
    }
    expect(s.tm.counts.confirmed).toBe(1);
  });

  it('testKey: 200 ok, 401 recusada', async () => {
    const ok = setup(goodTmdb);
    expect(await ok.tm.testKey(KEY)).toEqual({ ok: true });
    expect(ok.n.tmdbCalls()[0].url).toContain('/configuration?api_key=' + KEY);
    const bad = setup(() => ({ status: 401 }));
    const r = await bad.tm.testKey(KEY);
    expect(r.ok).toBe(false);
    expect(r.error).toMatch(/recusada/);
    expect(r.error).not.toContain(KEY);
    expect((await ok.tm.testKey('')).ok).toBe(false);
  });

  it('falha de teste de chave tem mensagem traduzida e código do núcleo', async () => {
    const s = setup(() => ({ status: 503 })); const messages: string[] = [];
    try {
      for (const lang of ['pt-BR', 'en', 'es'] as const) {
        setLang(lang);
        const result = await s.tm.testKey(KEY);
        expect(result.ok).toBe(false); expect(result.error).toContain('[provider_down]');
        expect(result.error).not.toContain(KEY); messages.push(result.error!);
      }
    } finally { setLang('pt-BR'); }
    expect(new Set(messages).size).toBe(3);
  });

  it('teste de chave encerra quando servidor não responde', async () => {
    vi.useFakeTimers();
    try {
      const s = setup(() => new Promise<Reply>(() => {}));
      const result = s.tm.testKey(KEY);
      await vi.advanceTimersByTimeAsync(30_000);
      expect((await result).ok).toBe(false);
      expect(s.n.tmdbCalls()).toHaveLength(1);
    } finally { vi.useRealTimers(); }
  });

  it('limita espera também em plataforma sem AbortController', async () => {
    vi.useFakeTimers();
    try {
      const s = setup(() => new Promise<Reply>(() => {}));
      vi.stubGlobal('AbortController', undefined);
      const result = s.tm.testKey(KEY);
      await vi.advanceTimersByTimeAsync(30_000);
      expect((await result).ok).toBe(false);
    } finally { vi.unstubAllGlobals(); vi.useRealTimers(); }
  });

  it('teste de chave limita também corpo que para depois dos cabeçalhos', async () => {
    vi.useFakeTimers();
    try {
      const s = setup(goodTmdb);
      (s.n.net as unknown as { open: () => Promise<unknown> }).open = async () => ({ ok: true, status: 200, headers: { get: () => null },
        arrayBuffer: () => new Promise<ArrayBuffer>(() => {}), body: null });
      const result = s.tm.testKey(KEY);
      await vi.advanceTimersByTimeAsync(30_000);
      expect((await result).ok).toBe(false);
    } finally { vi.useRealTimers(); }
  });

  it('recusa resposta TMDb sem tamanho anunciado que ultrapassa 8 MiB', async () => {
    const s = setup(goodTmdb); let reads = 0; let cancelled = false;
    (s.n.net as unknown as { open: (_url: string, options: { signal?: AbortSignal }) => Promise<unknown> }).open = async (_url, options) => {
      options.signal?.addEventListener('abort', () => { cancelled = true; });
      return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: () => { throw new Error('não deve acumular'); },
        body: { getReader: () => ({ read: async () => ({ done: false, value: new Uint8Array(++reads === 1 ? 8 * 1024 * 1024 : 1) }) }) } };
    };
    expect((await s.tm.testKey(KEY)).ok).toBe(false);
    expect(reads).toBe(2); expect(cancelled).toBe(true);
  });

  it('falha HTTP mantém confirmações e reenfileira apenas itens pulados', async () => {
    const s = setup((url, n) => {
      if (url.pathname === '/3/search/movie' && (url.searchParams.get('query') ?? '').startsWith('Sem')) return { status: 503, body: 'erro' };
      return goodTmdb(url, n);
    });
    s.tm.setKey(KEY); s.tm.setAll(true);
    await s.tm.run(false);
    expect(s.tm.counts.checked).toBe(1);
    expect(s.tm.queueItems(true)).toHaveLength(1);
    expect(s.tm.counts.unapplied).toBe(0);
    expect(s.tm.queueItems(true)[0].title).toMatch(/^Sem/);
    expect(await s.blobs.get('imdb-state')).not.toBeNull();
  });

  it('cancelar conserva o que foi confirmado e reenfileira o restante', async () => {
    let release: (() => void) | null = null;
    const s = setup(async (u, n) => {
      if (u.pathname === '/3/search/movie' && (u.searchParams.get('query') ?? '').startsWith('Sem')) {
        // segura o 2º item até o cancelamento
        await new Promise<void>((r) => (release = r));
      }
      return goodTmdb(u, n);
    });
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    const p = s.tm.run(false);
    await vi.waitFor(() => expect(release).not.toBeNull(), { timeout: 30000 });
    expect(release).not.toBeNull();
    s.tm.cancel();
    (release as unknown as () => void)();
    await p;
    expect(s.tm.state.running).toBe(false);
    expect(s.tm.state.error).toBeNull();
    expect(s.tm.counts.checked).toBe(1);
    expect(s.tm.queueItems(true)).toHaveLength(1);
    expect(s.tm.counts.unapplied).toBe(0);
    expect(s.tm.hasResume()).toBe(true);
    expect(s.tm.meta.auto).toBe(true);
    expect(s.tm.autoCheck()).toBe(false);
  });

  it('pausar para assistir retoma os itens restantes sem adiar por um dia', async () => {
    let release: (() => void) | null = null;
    let held = false;
    const s = setup(async (u, n) => {
      if (!held && u.pathname === '/3/search/movie' && (u.searchParams.get('query') ?? '').startsWith('Sem')) {
        held = true;
        await new Promise<void>(r => { release = r; });
      }
      return goodTmdb(u, n);
    });
    s.tm.setKey(KEY); s.tm.setAll(true);
    const work = s.tm.run();
    await vi.waitFor(() => expect(release).not.toBeNull());
    s.tm.interrupt();
    (release as unknown as () => void)();
    await work;
    expect(s.tm.hasResume()).toBe(true);
    expect(s.tm.counts.checked).toBe(1);
    expect(s.tm.autoCheck()).toBe(true);
    await vi.waitFor(() => expect(s.tm.hasResume()).toBe(false));
    expect(s.tm.counts.checked).toBe(2);
  });

  it('agendamento em segundo plano conserva a pendência até terminar', async () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY); s.tm.setAll(true);
    s.tm.schedule();
    expect(s.tm.hasResume()).toBe(true);
    s.store.save('tmdb-retry-at', NOW + 900);
    expect(s.tm.autoCheck()).toBe(false);
    s.store.save('tmdb-retry-at', 0);
    expect(s.tm.autoCheck()).toBe(true);
    await vi.waitFor(() => expect(s.tm.hasResume()).toBe(false));
    expect(s.tm.readyAt()).toBe(NOW);
  });

  it('refazer TMDb conserva itens confirmados antes da falha', async () => {
    const s = setup(goodTmdb); s.tm.setKey(KEY); s.tm.setAll(true);
    await s.tm.run(false);
    expect(s.tm.counts.checked).toBeGreaterThan(0);
    const beforePersist = vi.spyOn(s.imdb, 'persist');
    await s.tm.run(true);
    expect(s.tm.counts.checked).toBeGreaterThan(0);
    expect(beforePersist).toHaveBeenCalled();
  });

  it('falha ao baixar notas conserva conferências já gravadas', async () => {
    const s = setup(goodTmdb); s.tm.setKey(KEY); s.tm.setAll(true);
    let reject!: (reason: Error) => void; let started!: () => void;
    const ready = new Promise<void>(resolve => { started = resolve; });
    vi.spyOn(s.imdb, 'ratingsFor').mockImplementation(() => { started(); return new Promise((_resolve, fail) => { reject = fail; }); });
    const work = s.tm.run(false); await ready;
    expect(s.tm.counts.checked).toBe(2);
    expect(await s.blobs.get('imdb-state')).not.toBeNull();
    reject(new Error('falha de rede')); await work;
    expect(s.tm.state.error).toBeTruthy();
    expect(s.tm.counts.checked).toBe(2);
  });

  it('cancelar TMDb funciona sem AbortController', async () => {
    vi.stubGlobal('AbortController', undefined);
    try {
      const s = setup(goodTmdb); s.tm.setKey(KEY); s.tm.setAll(true);
      const before = s.e.imdb_state_json();
      let started!: () => void; const ready = new Promise<void>(resolve => { started = resolve; });
      (s.n.net as unknown as { open: () => Promise<unknown> }).open = () => { started(); return new Promise(() => {}); };
      const work = s.tm.run(false); await ready; s.tm.cancel(); await work;
      expect(s.tm.state.running).toBe(false); expect(s.tm.state.error).toBeNull();
      expect(s.e.imdb_state_json()).toBe(before);
    } finally { vi.unstubAllGlobals(); }
  });

  it('autoCheck: exige chave, automático e algo a conferir', async () => {
    const s = setup(goodTmdb);
    expect(s.tm.autoCheck()).toBe(false); // sem chave
    expect(s.tm.autoOutcome).toBe('empty');
    s.tm.setKey(KEY);
    s.tm.setAuto(false);
    expect(s.tm.autoCheck()).toBe(false);
    expect(s.tm.autoOutcome).toBe('empty');
    s.tm.setAuto(true);
    s.tm.setAll(true);
    s.imdb.state.running = true;
    expect(s.tm.autoCheck()).toBe(false); // IMDb em andamento
    expect(s.tm.autoOutcome).toBe('blocked');
    s.imdb.state.running = false;
    expect(s.tm.autoCheck()).toBe(true);
    expect(s.tm.autoOutcome).toBe('pending');
    expect(s.tm.isAutoPending()).toBe(true);
    expect(s.tm.autoCheck()).toBe(false); // já em execução
    expect(s.tm.autoOutcome).toBe('blocked');
    await vi.waitFor(() => expect(s.tm.counts.confirmed).toBe(1));
  });

  it('autoCheck: espera por falha ou cancelamento é bloqueio (não carimba); fila medida e vazia é vazio', async () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY);
    s.store.save('tmdb-retry-at', NOW + 600);
    expect(s.tm.autoCheck()).toBe(false);
    expect(s.tm.autoOutcome).toBe('blocked');
    s.store.save('tmdb-retry-at', 0);
    vi.spyOn(s.tm, 'queueItems').mockReturnValue([]);
    Object.assign(s.e, { tmdb_queue_begin: undefined, tmdb_queue_step: undefined });
    vi.spyOn(s.tm, 'counts', 'get').mockReturnValue({ confirmed: 0, checked: 0, unapplied: 0 });
    vi.spyOn(s.tm, 'queueCount').mockReturnValue(0);
    expect(s.tm.autoCheck()).toBe(false);
    expect(s.tm.autoOutcome).toBe('empty');
  });

  it('keyId identifica a chave sem expô-la', () => {
    const s = setup(goodTmdb);
    expect(s.tm.keyId()).toBe('');
    s.tm.setKey(KEY);
    expect(s.tm.keyId()).not.toBe('');
    expect(s.tm.keyId()).not.toContain(KEY);
  });

  it('autoCheck processa a fila em lotes sem chamar a varredura integral', async () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY);
    s.tm.setAll(true);
    s.imdb.meta.updatedAt = NOW;
    const integral = vi.spyOn(s.tm, 'queueItems');
    expect(s.tm.autoCheck()).toBe(true);
    await vi.waitFor(() => expect(s.tm.counts.confirmed).toBe(1));
    expect(integral).not.toHaveBeenCalled();
  });

  it('autoCheck só lê contagens quando a fila está vazia', () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY);
    Object.assign(s.e, { tmdb_queue_begin: undefined, tmdb_queue_step: undefined });
    const counts = vi.spyOn(s.tm, 'counts', 'get').mockReturnValue({ confirmed: 0, checked: 0, unapplied: 1 });
    const queue = vi.spyOn(s.tm, 'queueCount').mockReturnValue(2);
    vi.spyOn(s.tm, 'run').mockResolvedValue(undefined);
    expect(s.tm.autoCheck()).toBe(true);
    expect(counts).not.toHaveBeenCalled();
    queue.mockReturnValue(0);
    expect(s.tm.autoCheck()).toBe(true);
    expect(counts).toHaveBeenCalledTimes(1);
  });

  it('clearKey remove a chave do cofre', () => {
    const s = setup(goodTmdb);
    s.tm.setKey(KEY);
    s.tm.clearKey();
    expect(s.tm.hasKey()).toBe(false);
    expect(s.kv.getItem('tarsio:secrets')).not.toContain(KEY);
  });
});
