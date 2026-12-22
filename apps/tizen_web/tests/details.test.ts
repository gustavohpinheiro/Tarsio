// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { Core } from '../src/core/engine';
import { TmdbManager } from '../src/core/tmdb';
import { Net, type ResponseLike } from '../src/core/net';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import { SAMSUNG_YOUTUBE_APP_ID, openTrailer, normalizeYoutubeKey } from '../src/core/trailer';
import { metaOf } from '../src/ui/screens/home';
import { formatDetailMeta, formatRuntimeLabel, initialsOf, shouldShowTmdbAttribution, tmdbImgUrl, uniqueActorItems } from '../src/ui/screens/detail';
import { setLang } from '../src/ui/strings';
import type { EngineApi, MediaMetadata } from '../src/types';
import type { ImdbManager } from '../src/core/imdb';

function makeMockCore() {
  const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
  const real = new Engine();
  const store = new Map<string, MediaMetadata>();
  const raw: Record<string, unknown> = {
    tmdb_auto_eligible: real.tmdb_auto_eligible.bind(real),
    tmdb_response: real.tmdb_response.bind(real),
    diagnostic_key: real.diagnostic_key.bind(real),
    tmdb_worker_count: real.tmdb_worker_count.bind(real),
    tmdb_stop_failures: real.tmdb_stop_failures.bind(real),
    tmdb_default_limits: real.tmdb_default_limits.bind(real),
    tmdb_rate_step: real.tmdb_rate_step.bind(real),
    tmdb_retry_secs: real.tmdb_retry_secs.bind(real),
    tmdb_estimate_secs: real.tmdb_estimate_secs.bind(real),
    load_m3u: () => '{}',
    load_m3u_begin: () => {},
    load_m3u_push: () => {},
    load_m3u_end: () => '{}',
    load_m3u_packed: () => '{}',
    load_xtream: () => '{}',
    load_series_info: () => 0,
    load_vod_info: () => '{}',
    metadata_get: (id: string) => {
      const m = store.get(id);
      return m ? JSON.stringify(m) : undefined;
    },
    metadata_tmdb_plan: (id: string, lang: string) => {
      const cur = store.get(id);
      if (cur && (cur.origin === 'tmdb' || cur.origin === 'merged')) {
        return JSON.stringify({ needed: false });
      }
      return JSON.stringify({
        needed: true,
        kind: 'vod',
        details_path: cur?.tmdb_id ? `/movie/${cur.tmdb_id}?language=${lang}&append_to_response=credits,videos,external_ids` : null,
        search_path: cur?.tmdb_id ? null : `/search/movie?query=Grid&year=1999&language=${lang}`,
        title: 'The Grid',
        year: 1999,
      });
    },
    metadata_pick_search_hit: (_k: string, body: string, _t: string, _y: number | null, _p: string | null, lang: string) => {
      const data = JSON.parse(body) as { results?: { id: number }[] };
      const id = data.results?.[0]?.id;
      return JSON.stringify({
        tmdb_id: id ?? null,
        details_path: id ? `/movie/${id}?language=${lang}&append_to_response=credits,videos,external_ids` : null,
      });
    },
    metadata_apply_tmdb: (id: string, body: string) => {
      const d = JSON.parse(body) as {
        id: number;
        title?: string;
        overview?: string;
        runtime?: number;
        release_date?: string;
        vote_average?: number;
        poster_path?: string;
        backdrop_path?: string;
        genres?: { id: number; name: string }[];
        credits?: { cast?: { name: string; character?: string; profile_path?: string }[]; crew?: { job?: string; name?: string }[] };
        videos?: { results?: { site?: string; type?: string; key?: string }[] };
      };
      const meta: MediaMetadata = {
        kind: 'vod',
        origin: store.has(id) ? 'merged' : 'tmdb',
        tmdb_id: d.id,
        title: d.title ?? null,
        plot: d.overview ?? null,
        genres: (d.genres ?? []).map((g) => g.name),
        genre_ids: (d.genres ?? []).map((g) => g.id),
        duration_secs: d.runtime ? d.runtime * 60 : null,
        release_date: d.release_date ?? null,
        year: d.release_date ? Number(d.release_date.slice(0, 4)) : null,
        tmdb_rating: d.vote_average ?? null,
        poster: d.poster_path ?? null,
        backdrop: d.backdrop_path ?? null,
        cast: (d.credits?.cast ?? []).map((c) => ({ name: c.name, character: c.character ?? null, photo: c.profile_path ?? null })),
        directors: (d.credits?.crew ?? []).filter((c) => c.job === 'Director').map((c) => c.name || '').filter(Boolean),
        trailer_youtube_key: d.videos?.results?.find((v) => v.site === 'YouTube')?.key ?? null,
        seasons: [],
      };
      store.set(id, meta);
      return JSON.stringify(meta);
    },
    metadata_season_plan: (id: string, season: number, lang: string) => {
      const cur = store.get(id);
      if (cur?.seasons?.some((s) => s.season === season && s.tmdb_loaded)) return undefined;
      if (!cur?.tmdb_id) return undefined;
      return `/tv/${cur.tmdb_id}/season/${season}?language=${lang}`;
    },
    metadata_apply_tmdb_season: (id: string, body: string) => {
      const s = JSON.parse(body) as {
        season_number: number;
        name?: string;
        overview?: string;
        episodes?: { episode_number: number; name?: string; overview?: string; vote_average?: number; still_path?: string }[];
      };
      const cur = store.get(id) ?? { kind: 'series' as const, origin: 'tmdb' as const, tmdb_id: 99, seasons: [] };
      const nextSeason = {
        season: s.season_number,
        name: s.name ?? null,
        overview: s.overview ?? null,
        tmdb_loaded: true,
        episodes: (s.episodes ?? []).map((e) => ({
          season: s.season_number,
          number: e.episode_number,
          name: e.name ?? null,
          overview: e.overview ?? null,
          rating: e.vote_average ?? null,
          still: e.still_path ?? null,
        })),
      };
      const seasons = [...(cur.seasons ?? []).filter((x) => x.season !== s.season_number), nextSeason];
      const next = { ...cur, seasons };
      store.set(id, next);
      return JSON.stringify(next);
    },
    metadata_cache_json: () => JSON.stringify(Array.from(store.entries())),
    metadata_load_cache: (json: string) => {
      const entries = JSON.parse(json) as [string, MediaMetadata][];
      for (const [k, v] of entries) store.set(k, v);
      return entries.length;
    },
    metadata_clear: () => store.clear(),
    metadata_mark_search_missed: (id: string, now: number) => {
      const cur = store.get(id) ?? { kind: 'vod' as const, origin: 'provider' as const };
      (cur as MediaMetadata & { tmdb_search_missed_at?: number }).tmdb_search_missed_at = now;
      store.set(id, cur);
    },
    remove_source_items: () => {},
    counts: () => '{}',
    categories: () => '[]',
    items_page: () => '{"total":0,"items":[]}',
    items_page_sorted: () => '{"total":0,"items":[]}',
    imdb_job: () => ({}),
    imdb_ratings_job: () => ({}),
    imdb_ratings_job_for: () => ({}),
    tmdb_queue_json: () => JSON.stringify([{ k: 1, key: 'm|grid|1999', title: 'Grid', year: 1999, poster: 'a.jpg' }]),
    tmdb_counts_json: () => JSON.stringify({ confirmed: 0, checked: 0, unapplied: 0 }),
    tmdb_merge: () => 0,
    tmdb_ids_without_rating_json: () => '[]',
    tmdb_apply: () => {},
    imdb_missing_json: () => '[]',
    imdb_stats_json: () => '{}',
    imdb_export_json: () => '[]',
    imdb_load_json: () => 0,
    channel_by_number: () => undefined,
    item: () => undefined,
    series_info: () => undefined,
    vod_info: () => undefined,
    epg_load: () => 0,
    epg_now_next: () => '{}',
    epg_grid: () => '[]',
    clear_epg: () => {},
    search: () => '[]',
    set_progress: () => {},
    toggle_favorite: () => true,
    favorites: () => '[]',
    resume_list: () => '[]',
    snapshot: () => '{}',
    dispatch: () => '{}',
    user_json: () => '{}',
    load_user_json: () => {},
    user_key: () => 'u',
    set_user_key: () => {},
    set_allowed_cleartext_hosts: () => {},
    set_prefer_https: () => {},
    set_user_agent: () => {},
  };
  return {
    raw: raw as unknown as EngineApi,
    core: new Core(raw as unknown as EngineApi, () => '', undefined, (() => ({ step: () => '', feed: () => {}, feed_missing: () => {}, requests: () => 0, result_json: () => '{"rec":{}}' }))),
    store,
  };
}

describe('chave embutida TMDb, prioridade do usuário, cache e falha de rede', () => {
  it('compartilha consultas entre sinais e cancela apenas quando todos saem', async () => {
    const { core } = makeMockCore();
    const tm = new TmdbManager({ core, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onChange: () => {},
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager, embeddedKey: 'embutida' });
    let finish!: (value: MediaMetadata | null) => void;
    let sharedSignal!: AbortSignal;
    const internal = tm as unknown as { loadItemMetadata(id: string, lang: string, signal: AbortSignal): Promise<MediaMetadata | null> };
    const load = vi.spyOn(internal, 'loadItemMetadata').mockImplementation((_id, _lang, signal) => {
      sharedSignal = signal;
      return new Promise(resolve => { finish = resolve; });
    });
    const a = new AbortController(), b = new AbortController();
    const one = tm.fetchItemMetadata('item', 'pt-BR', a.signal);
    const two = tm.fetchItemMetadata('item', 'pt-BR', b.signal);
    expect(load).toHaveBeenCalledTimes(1);
    a.abort();
    expect(await one).toBeNull();
    expect(sharedSignal.aborted).toBe(false);
    const value = { title: 'Filme' } as MediaMetadata;
    finish(value);
    expect(await two).toEqual(value);
    const c = new AbortController(), d = new AbortController();
    const three = tm.fetchItemMetadata('outro', 'pt-BR', c.signal);
    const four = tm.fetchItemMetadata('outro', 'pt-BR', d.signal);
    expect(load).toHaveBeenCalledTimes(2);
    c.abort(); expect(sharedSignal.aborted).toBe(false);
    d.abort(); expect(sharedSignal.aborted).toBe(true);
    expect(await Promise.all([three, four])).toEqual([null, null]);
    const again = tm.fetchItemMetadata('outro', 'pt-BR');
    expect(load).toHaveBeenCalledTimes(3);
    finish(null); await again;
  });

  it('compartilha temporada apenas com o mesmo número e idioma', async () => {
    const { core } = makeMockCore();
    const tm = new TmdbManager({ core, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onChange: () => {},
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager, embeddedKey: 'embutida' });
    const internal = tm as unknown as { loadSeasonMetadata(id: string, season: number, lang: string, signal: AbortSignal): Promise<MediaMetadata | null> };
    let release!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const load = vi.spyOn(internal, 'loadSeasonMetadata').mockImplementation(async () => { await gate; return null; });
    const a = new AbortController(), b = new AbortController();
    const calls = [tm.fetchSeasonMetadata('serie', 1, 'pt-BR', a.signal), tm.fetchSeasonMetadata('serie', 1, 'pt-BR', b.signal), tm.fetchSeasonMetadata('serie', 2, 'pt-BR')];
    expect(load).toHaveBeenCalledTimes(2);
    release();
    await Promise.all(calls);
  });

  it('isola chave e idioma e não conserva falhas em andamento', async () => {
    const { core } = makeMockCore();
    const tm = new TmdbManager({ core, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onChange: () => {},
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager, embeddedKey: 'embutida' });
    const internal = tm as unknown as { loadItemMetadata(id: string, lang: string, signal: AbortSignal): Promise<MediaMetadata | null> };
    const load = vi.spyOn(internal, 'loadItemMetadata').mockRejectedValue(new Error('falha'));
    const first = tm.fetchItemMetadata('item', 'pt-BR');
    const second = tm.fetchItemMetadata('item', 'en');
    tm.setKey('chave-nova');
    const third = tm.fetchItemMetadata('item', 'pt-BR');
    await Promise.all([expect(first).rejects.toThrow('falha'), expect(second).rejects.toThrow('falha'), expect(third).rejects.toThrow('falha')]);
    expect(load).toHaveBeenCalledTimes(3);
    await expect(tm.fetchItemMetadata('item', 'pt-BR')).rejects.toThrow('falha');
    expect(load).toHaveBeenCalledTimes(4);
  });

  it('prioriza chave do usuário sobre chave embutida e limpa segredos nos erros', async () => {
    const { core } = makeMockCore();
    const calls: string[] = [];
    const makeJsonRes = (obj: unknown): ResponseLike => {
      const bytes = new TextEncoder().encode(JSON.stringify(obj));
      return {
        ok: true,
        status: 200,
        headers: { get: () => null },
        async arrayBuffer() { return bytes.buffer; },
      };
    };
    const tm = new TmdbManager({
      core,
      net: new Net({
        async fetchImpl(url: string) {
          calls.push(url);
          if (url.includes('/search/movie')) {
            return makeJsonRes({ results: [{ id: 603 }] });
          }
          return makeJsonRes({
            id: 603,
            title: 'Grid',
            overview: 'Hacker descobre a verdade.',
            runtime: 136,
            release_date: '1999-03-31',
            vote_average: 8.7,
            genres: [{ id: 28, name: 'Ação' }, { id: 878, name: 'Ficção científica' }],
            credits: {
              cast: [{ name: 'Keanu Reeves', character: 'Neo', profile_path: '/neo.jpg' }],
              crew: [{ job: 'Director', name: 'Lana Wachowski' }],
            },
            videos: { results: [{ site: 'YouTube', type: 'Trailer', key: 'vKQi3bBA1y8' }] },
          });
        },
      }),
      store: new Store(new MemoryKV()),
      blobs: new MemoryBlobStore(),
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager,
      nowSec: () => 5000,
      onChange: () => {},
      embeddedKey: 'embedded-key-999',
    });

    expect(tm.hasKey()).toBe(false);
    expect(tm.hasDetailKey()).toBe(true);
    expect(tm.hasEmbeddedKey()).toBe(true);
    expect(tm.hasUserKey()).toBe(false);
    expect(tm.autoCheck()).toBe(false);
    await tm.run(false);
    expect(calls).toHaveLength(0);

    // Chave do usuário libera confirmação pela capa e tem prioridade sobre a embutida
    tm.setKey('user-key-abc12345');
    expect(tm.hasUserKey()).toBe(true);
    expect(tm.hasKey()).toBe(true);
    const [meta, concurrent] = await Promise.all([tm.fetchItemMetadata('vod:1', 'pt-BR'), tm.fetchItemMetadata('vod:1', 'pt-BR')]);
    expect(concurrent).toEqual(meta);
    expect(meta?.tmdb_id).toBe(603);
    expect(meta?.cast?.[0]?.name).toBe('Keanu Reeves');
    expect(calls).toHaveLength(2);
    expect(calls[0]).toContain('user-key-abc12345');

    // Segunda chamada usa cache e não faz novas requisições
    const cached = await tm.fetchItemMetadata('vod:1', 'pt-BR');
    expect(cached?.trailer_youtube_key).toBe('vKQi3bBA1y8');
    expect(calls).toHaveLength(2);

    // Remover chave do usuário desabilita confirmação pela capa e mantém detalhes com a embutida
    tm.setKey('');
    expect(tm.hasUserKey()).toBe(false);
    expect(tm.hasKey()).toBe(false);
    expect(tm.hasDetailKey()).toBe(true);
  });

  it('faz fallback para chave embutida quando chave do usuário recebe 401 e grava miss de busca', async () => {
    const { core, raw } = makeMockCore();
    const calls: string[] = [];
    const makeRes = (status: number, obj: unknown): ResponseLike => {
      const bytes = new TextEncoder().encode(JSON.stringify(obj));
      return {
        ok: status >= 200 && status < 300,
        status,
        headers: { get: () => null },
        async arrayBuffer() { return bytes.buffer; },
      };
    };
    const tm = new TmdbManager({
      core,
      net: new Net({
        async fetchImpl(url: string) {
          calls.push(url);
          if (url.includes('user-bad-key')) return makeRes(401, { status_code: 7 });
          if (url.includes('query=Grid')) return makeRes(200, { results: [] });
          return makeRes(200, { id: 99, title: 'Ok' });
        },
      }),
      store: new Store(new MemoryKV()),
      imdb: { meta: { updatedAt: 100 }, state: { running: false }, async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager,
      nowSec: () => 5000,
      onChange: () => {},
      embeddedKey: 'embedded-ok-key',
    });

    tm.setKey('user-bad-key');
    const spyMiss = vi.spyOn(raw, 'metadata_mark_search_missed');
    await tm.fetchItemMetadata('vod:miss', 'pt-BR');
    expect(tm.state.error).toBeTruthy();
    expect(tm.state.error).toContain('[auth]');
    expect(tm.state.error).not.toContain('user-bad-key');
    expect(tm.autoCheck()).toBe(false);
    expect(calls.some((u) => u.includes('user-bad-key'))).toBe(true);
    expect(calls.some((u) => u.includes('embedded-ok-key'))).toBe(true);
    expect(spyMiss).toHaveBeenCalledWith('vod:miss', 5000);
  });

  it('busca temporada inicial após fetchItemMetadata resolver o tmdb_id', async () => {
    const { core } = makeMockCore();
    const calls: string[] = [];
    const makeJson = (obj: unknown): ResponseLike => {
      const bytes = new TextEncoder().encode(JSON.stringify(obj));
      return { ok: true, status: 200, headers: { get: () => null }, async arrayBuffer() { return bytes.buffer; } };
    };
    const tm = new TmdbManager({
      core,
      net: new Net({
        async fetchImpl(url: string) {
          calls.push(url);
          if (url.includes('/search/')) return makeJson({ results: [{ id: 888 }] });
          if (url.includes('/season/1')) {
            return makeJson({
              season_number: 1,
              name: 'Temporada 1',
              overview: 'Sinopse S1',
              episodes: [{ episode_number: 1, name: 'Ep 1', overview: 'Resumo ep 1', vote_average: 8.7 }],
            });
          }
          return makeJson({ id: 888, title: 'Série Demo', credits: { cast: [], crew: [] }, videos: { results: [] } });
        },
      }),
      store: new Store(new MemoryKV()),
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager,
      nowSec: () => 5000,
      onChange: () => {},
      embeddedKey: 'emb-series',
    });

    // Antes do fetchItemMetadata não há tmdb_id e não há requisição
    const beforePlan = core.raw.metadata_season_plan?.('ser:1', 1, 'pt-BR', 5000);
    expect(beforePlan).toBeUndefined();
    await tm.fetchSeasonMetadata('ser:1', 1, 'pt-BR');
    expect(calls).toHaveLength(0);

    // Após fetchItemMetadata descobrir o tmdb_id, a temporada 1 é buscada sob demanda
    await tm.fetchItemMetadata('ser:1', 'pt-BR');
    const afterPlan = core.raw.metadata_season_plan?.('ser:1', 1, 'pt-BR', 5000);
    expect(afterPlan).toContain('/tv/888/season/1');
    const seasonMeta = await tm.fetchSeasonMetadata('ser:1', 1, 'pt-BR');
    expect(seasonMeta?.seasons?.[0]?.overview).toBe('Sinopse S1');
    expect(seasonMeta?.seasons?.[0]?.episodes?.[0]?.rating).toBe(8.7);
  });

  it('funciona sem chave e tolera erro de rede mantendo metadados locais', async () => {
    const { core, store } = makeMockCore();
    store.set('vod:2', {
      kind: 'vod',
      origin: 'provider',
      title: 'Filme Xtream',
      plot: 'Sinopse do provedor',
      genres: ['Drama'],
      directors: ['Diretor Local'],
      cast: [{ name: 'Ator Local', character: null, photo: null }],
    });

    // Sem chave
    const noKeyTm = new TmdbManager({
      core,
      net: new Net({ fetchImpl: vi.fn() }),
      store: new Store(new MemoryKV()),
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager,
      nowSec: () => 1000,
      onChange: () => {},
      embeddedKey: '',
    });
    expect(noKeyTm.hasKey()).toBe(false);
    const localOnly = await noKeyTm.fetchItemMetadata('vod:2', 'pt-BR');
    expect(localOnly?.plot).toBe('Sinopse do provedor');

    // Com chave mas sem rede: retorna o que já existe sem lançar exceção
    store.set('vod:3', {
      kind: 'vod',
      origin: 'provider',
      title: 'Offline',
      plot: 'Fallback local',
    });
    const offlineTm = new TmdbManager({
      core,
      net: new Net({ async fetchImpl() { throw new Error('network down key=secret-xyz'); } }),
      store: new Store(new MemoryKV()),
      imdb: { async ratingsFor() { return '[]'; }, async persist() {} } as unknown as ImdbManager,
      nowSec: () => 1000,
      onChange: () => {},
      embeddedKey: 'secret-xyz',
    });
    const offlineRes = await offlineTm.fetchItemMetadata('vod:3', 'pt-BR');
    expect(offlineRes?.plot).toBe('Fallback local');
  });
});

describe('trailer no Tizen e no navegador dev', () => {
  it('normaliza chaves e URLs do YouTube', () => {
    expect(normalizeYoutubeKey('dQw4w9WgXcQ')).toBe('dQw4w9WgXcQ');
    expect(normalizeYoutubeKey('https://www.youtube.com/watch?v=vKQi3bBA1y8&t=5s')).toBe('vKQi3bBA1y8');
    expect(normalizeYoutubeKey('https://youtu.be/abcXYZ123')).toBe('abcXYZ123');
    expect(normalizeYoutubeKey('')).toBeNull();
  });

  it('abre aplicativo oficial do YouTube (111299001912) com PAYLOAD no Tizen e falha como no_youtube sem abrir navegador', async () => {
    const captured: { ctrl: unknown; id: string | null }[] = [];
    const launchAppControl = vi.fn((ctrl: unknown, id: string | null, ok?: () => void) => {
      captured.push({ ctrl, id });
      ok?.();
    });
    const launch = vi.fn();
    const openTab = vi.fn();
    class MockCtrl {
      constructor(
        public op: string,
        public uri?: string | null,
        public mime?: string | null,
        public cat?: string | null,
        public data?: unknown[],
      ) {}
    }
    class MockData {
      constructor(public key: string, public value: string[]) {}
    }
    const okRes = await openTrailer('vKQi3bBA1y8', {
      isTizen: true,
      isDevBrowser: false,
      openTab,
      tizen: {
        ApplicationControl: MockCtrl,
        ApplicationControlData: MockData,
        application: { launchAppControl, launch },
      },
    });
    expect(okRes).toEqual({ ok: true, via: 'tizen' });
    expect(launchAppControl).toHaveBeenCalledTimes(1);
    expect(launch).not.toHaveBeenCalled();
    expect(openTab).not.toHaveBeenCalled();
    expect(captured[0].id).toBe(SAMSUNG_YOUTUBE_APP_ID);
    const ctrl = captured[0].ctrl as MockCtrl;
    expect(ctrl.uri).toBeNull();
    expect((ctrl.data?.[0] as MockData).key).toBe('PAYLOAD');
    expect((ctrl.data?.[0] as MockData).value).toEqual(['#play?v=vKQi3bBA1y8']);

    // Falha no launchAppControl devolve no_youtube sem cair para navegador nem para ID inexistente
    const failRes = await openTrailer('vKQi3bBA1y8', {
      isTizen: true,
      isDevBrowser: false,
      openTab,
      tizen: {
        ApplicationControl: MockCtrl,
        ApplicationControlData: MockData,
        application: {
          launchAppControl: (_c, _i, _ok, onErr) => onErr?.(new Error('NotFoundError')),
          launch,
        },
      },
    });
    expect(failRes).toEqual({ ok: false, reason: 'no_youtube' });
    expect(launch).not.toHaveBeenCalled();
    expect(openTab).not.toHaveBeenCalled();
  });

  it('abre em nova aba no navegador dev e bloqueia sem ambiente em produção', async () => {
    const openTab = vi.fn(() => ({ closed: false }));
    const devRes = await openTrailer('vKQi3bBA1y8', {
      isTizen: false,
      isDevBrowser: true,
      openTab,
    });
    expect(devRes).toEqual({ ok: true, via: 'browser' });
    expect(openTab).toHaveBeenCalledWith('https://www.youtube.com/watch?v=vKQi3bBA1y8');

    const prodNoTizen = await openTrailer('vKQi3bBA1y8', {
      isTizen: false,
      isDevBrowser: false,
    });
    expect(prodNoTizen).toEqual({ ok: false, reason: 'unavailable' });
  });
});

describe('formatação de detalhes e linha da Início', () => {
  it('exibe gêneros e duração no destaque da Início apenas quando existem', () => {
    setLang('pt-BR');
    expect(metaOf({
      id: '1',
      kind: 'vod',
      name: 'Filme X',
      dur: 6480,
      year: 2024,
      genres: ['Drama', 'Suspense', 'Policial', 'Extra'],
    })).toBe('Drama  ·  Suspense  ·  Policial  ·  1h 48m  ·  2024');

    // Sem gêneros mantém o comportamento anterior (duração · ano)
    expect(metaOf({ id: '2', kind: 'vod', name: 'Teste', dur: 60, year: 2024 })).toBe('1m  ·  2024');
  });

  it('formata metadados, iniciais do elenco, imagens e atribuição TMDb corretamente', () => {
    expect(initialsOf('Keanu Reeves')).toBe('KR');
    expect(initialsOf('Zendaya')).toBe('ZE');
    expect(tmdbImgUrl('/abc.jpg', 'w185')).toBe('https://image.tmdb.org/t/p/w185/abc.jpg');
    expect(tmdbImgUrl('http://img.test/p.jpg', 'w300')).toBe('http://img.test/p.jpg');
    expect(formatRuntimeLabel(6480)).toBe('1h 48m');
    expect(formatDetailMeta(
      { id: '1', kind: 'vod', name: 'Teste', year: 2024, dur: 6480 },
      { kind: 'vod', origin: 'merged', release_date: '2024-05-12', year: 2024, genres: ['Drama', 'Suspense'], duration_secs: 6480 },
    )).toBe('2024-05-12  ·  1h 48m  ·  Drama, Suspense');

    expect(shouldShowTmdbAttribution(null)).toBe(false);
    expect(shouldShowTmdbAttribution({ kind: 'vod', origin: 'provider' })).toBe(false);
    expect(shouldShowTmdbAttribution({ kind: 'vod', origin: 'tmdb' })).toBe(true);
    expect(shouldShowTmdbAttribution({ kind: 'vod', origin: 'merged' })).toBe(true);
  });
});


describe('resultados do ator', () => {
  it('mantém a ordem e distingue filme e série com o mesmo id', () => {
    const movie = { id: '42', kind: 'vod' as const, name: 'Filme' };
    const series = { id: '42', kind: 'series' as const, name: 'Série' };
    expect(uniqueActorItems([movie, series, movie, series])).toEqual([movie, series]);
  });
});
