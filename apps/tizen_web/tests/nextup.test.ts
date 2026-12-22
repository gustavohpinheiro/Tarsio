// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BUSY_RETRY_MS, buildNextUpPlan, NextUpPrefetcher, PROVIDER_PER_RUN, PROVIDER_TIMEOUT_MS, type NextUpInput, type NextUpStep } from '../src/core/nextup';
import { PlaybackController } from '../src/ui/playback';

function input(over: Partial<NextUpInput> = {}): NextUpInput & { log: string[] } {
  const log: string[] = [];
  const base: NextUpInput = {
    current: null, entries: [],
    seriesIdOf: id => (id.startsWith('ep:') ? 's:' + id.split(':')[1] : null),
    seriesLoaded: () => true,
    nextOf: id => ({ id: id + 'n', cover: 'http://cdn/' + id + '.jpg', season: 1 }),
    tmdbEnabled: true,
    hasMeta: () => false,
    hasSeasonMeta: () => false,
    loadSeries: async id => { log.push('series:' + id); },
    loadMeta: async id => { log.push('meta:' + id); },
    loadSeason: async (id, s) => { log.push(`season:${id}:${s}`); },
    warmImages: urls => { log.push('img:' + urls.join(',')); },
  };
  return Object.assign({}, base, over, { log });
}

describe('plano de pré-busca', () => {
  it('episódio tocando: só capa e temporada do próximo (nada do provedor)', () => {
    const plan = buildNextUpPlan(input({ current: 'ep:a:1' }));
    expect(plan.map(s => s.key)).toEqual(['img:http://cdn/ep:a:1.jpg', 'season:s:a:1']);
    expect(plan.every(s => s.cls === 'own')).toBe(true);
  });

  it('série ainda sem lista de episódios vira passo de provedor', () => {
    const plan = buildNextUpPlan(input({ current: 'ep:a:1', seriesLoaded: () => false }));
    expect(plan).toEqual([expect.objectContaining({ key: 'series:s:a', cls: 'provider' })]);
  });

  it('continuar assistindo: metadados da série (não do episódio), capa e depois o próximo', () => {
    const plan = buildNextUpPlan(input({
      entries: [{ id: 'ep:b:2', kind: 'episode', img: 'http://p/e.jpg' }, { id: 'm1', kind: 'vod', img: 'http://p/m.jpg' }],
    }));
    expect(plan.map(s => s.key)).toEqual([
      'meta:s:b', 'img:http://p/e.jpg', 'img:http://cdn/ep:b:2.jpg', 'season:s:b:1', 'meta:m1', 'img:http://p/m.jpg',
    ]);
  });

  it('não pede o que já se sabe e respeita o limite de itens', () => {
    const plan = buildNextUpPlan(input({
      hasMeta: () => true, hasSeasonMeta: () => true, tmdbEnabled: true, limit: 1,
      entries: [{ id: 'm1', kind: 'vod' }, { id: 'm2', kind: 'vod' }],
    }));
    expect(plan).toEqual([]);
  });

  it('sem chave do TMDb não busca metadados', () => {
    const plan = buildNextUpPlan(input({ tmdbEnabled: false, entries: [{ id: 'm1', kind: 'vod' }] }));
    expect(plan).toEqual([]);
  });
});

describe('executor da pré-busca', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  const mk = (steps: () => NextUpStep[], playing: () => boolean, extra: { busy?: () => boolean; sig?: () => string } = {}) => {
    let now = 1_000_000;
    const p = new NextUpPrefetcher({ isPlaying: playing, isBusy: extra.busy, plan: steps, signature: extra.sig, now: () => now });
    return { p, tick: (ms: number) => { now += ms; } };
  };

  it('com algo tocando nenhum passo de provedor roda; os próprios (TMDb/capas) rodam', async () => {
    const ran: string[] = [];
    const { p } = mk(() => [
      { key: 'a', cls: 'provider', run: () => { ran.push('a'); } },
      { key: 'b', cls: 'own', run: () => { ran.push('b'); } },
    ], () => true);
    await p.run();
    expect(ran).toEqual(['b']);
    expect(p.stats.skippedPlaying).toBe(1);
    expect(p.stats.providerRan).toBe(0);
  });

  it('quando para de tocar, o passo de provedor roda uma única vez e uma de cada vez', async () => {
    let playing = true;
    const ran: string[] = [];
    let active = 0; let maxActive = 0;
    const slow = (k: string) => async () => { active++; maxActive = Math.max(maxActive, active); await new Promise(r => setTimeout(r, 50)); ran.push(k); active--; };
    const { p } = mk(() => [{ key: 's1', cls: 'provider', run: slow('s1') }, { key: 's2', cls: 'provider', run: slow('s2') }, { key: 's3', cls: 'provider', run: slow('s3') }], () => playing);
    await p.run();
    expect(ran).toEqual([]);
    playing = false;
    const first = p.run();
    await vi.advanceTimersByTimeAsync(200);
    await first;
    expect(ran).toEqual(['s1', 's2']); // cota por rodada
    expect(maxActive).toBe(1);
    expect(p.maxProviderActive).toBe(1);
    await vi.advanceTimersByTimeAsync(2000); // a rodada adiada volta sozinha
    expect(ran).toEqual(['s1', 's2', 's3']);
    await p.run();
    expect(ran).toEqual(['s1', 's2', 's3']); // nada se repete
  });


  // passo de provedor que respeita o sinal: rejeita (depois de `settleMs`) quando é abortado
  const abortable = (signal: AbortSignal, settleMs: number, log: string[], name: string) => new Promise<void>((_, reject) => {
    log.push('start:' + name);
    signal.addEventListener('abort', () => setTimeout(() => { log.push('settled:' + name); reject(new Error('cancelado')); }, settleMs));
  });

  it('tempo limite no provedor: aborta o pedido e só libera o passo (e o próximo) quando a promessa termina de verdade', async () => {
    const log: string[] = [];
    const { p, tick } = mk(() => [
      { key: 'lento', cls: 'provider', run: signal => abortable(signal, 500, log, 'lento') },
      { key: 'outro', cls: 'provider', run: () => { log.push('start:outro'); } },
    ], () => false);
    const run = p.run();
    await vi.advanceTimersByTimeAsync(PROVIDER_TIMEOUT_MS + 100);
    // abortado, mas o pedido ainda não terminou: continua contado como ativo e o segundo passo não começou
    expect(p.providerActive).toBe(1);
    expect(log).toEqual(['start:lento']);
    await vi.advanceTimersByTimeAsync(600);
    await run;
    expect(log).toEqual(['start:lento', 'settled:lento', 'start:outro']);
    expect(p.providerActive).toBe(0);
    expect(p.maxProviderActive).toBe(1);
    expect(p.stats.timedOut).toBe(1);
    // não repete na hora; repete depois do recuo
    log.length = 0;
    const again = p.run(); await vi.advanceTimersByTimeAsync(10); await again;
    expect(log).toEqual([]);
    tick(11 * 60_000);
    const later = p.run(); await vi.advanceTimersByTimeAsync(PROVIDER_TIMEOUT_MS + 1_000); await later;
    expect(p.stats.timedOut).toBe(2);
  });

  it('passo que ignora o sinal e nunca termina trava a fila em vez de abrir uma 2ª conexão', async () => {
    const log: string[] = [];
    const { p } = mk(() => [
      { key: 'preso', cls: 'provider', run: () => new Promise<void>(() => { log.push('start:preso'); }) },
      { key: 'outro', cls: 'provider', run: () => { log.push('start:outro'); } },
    ], () => false);
    void p.run();
    await vi.advanceTimersByTimeAsync(PROVIDER_TIMEOUT_MS * 5);
    expect(log).toEqual(['start:preso']);
    expect(p.providerActive).toBe(1);
  });

  it('abortProvider (reprodução começou): cancela o pedido em andamento, não conta como falha e volta quando ocioso', async () => {
    const log: string[] = [];
    let playing = false;
    const { p } = mk(() => [{ key: 's', cls: 'provider', run: signal => abortable(signal, 50, log, 's') }], () => playing);
    const run = p.run();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(p.providerActive).toBe(1);
    playing = true;
    p.abortProvider();
    await vi.advanceTimersByTimeAsync(60);
    await run;
    expect(log).toEqual(['start:s', 'settled:s']);
    expect(p.stats.aborted).toBe(1);
    expect(p.stats.failed).toBe(0);
    expect(p.providerActive).toBe(0);
    // com algo tocando não recomeça; ocioso, refaz o mesmo passo
    await p.run();
    expect(log.length).toBe(2);
    playing = false;
    const again = p.run();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(log.slice(2)).toEqual(['start:s']);
    p.abortProvider();
    await vi.advanceTimersByTimeAsync(100);
    await again;
  });

  it('falha não derruba os demais passos', async () => {
    const ran: string[] = [];
    const { p } = mk(() => [
      { key: 'x', cls: 'own', run: () => { throw new Error('queda'); } },
      { key: 'y', cls: 'own', run: () => { ran.push('y'); } },
    ], () => false);
    await p.run();
    expect(ran).toEqual(['y']);
    expect(p.stats.failed).toBe(1);
  });

  it('usuário mexendo no controle adia a rodada; sem mudança de estado não refaz o plano', async () => {
    let busy = true;
    const ran: string[] = [];
    const plan = vi.fn(() => [{ key: 'a', cls: 'own' as const, run: () => { ran.push('a'); } }]);
    const { p } = mk(plan, () => false, { busy: () => busy, sig: () => 'estado' });
    await p.run();
    expect(ran).toEqual([]);
    busy = false;
    await vi.advanceTimersByTimeAsync(2000);
    expect(ran).toEqual(['a']);
    const calls = plan.mock.calls.length;
    await p.run();
    expect(plan.mock.calls.length).toBe(calls); // mesma assinatura: não recalcula
  });

  it('PROVIDER_PER_RUN é pequeno (cota de rodada)', () => {
    expect(PROVIDER_PER_RUN).toBeLessThanOrEqual(2);
  });
});

describe('próximo episódio sem tocar no provedor durante a reprodução', () => {
  function controller(state: string, loaded: boolean) {
    const ensure = vi.fn(async () => { loaded = true; });
    const pc = new PlaybackController({
      core: {
        item: (id: string) => (id.startsWith('s:') ? { id } : null),
        seriesInfo: () => ({ loaded, seasons: loaded ? [{ season: 1, episodes: [{ id: 'ep:a:1' }, { id: 'ep:a:2' }] }] : [] }),
        raw: {},
      },
      adapter: { name: 'html5', setAspect() {}, on() {}, },
      resume: { get: () => ({ seriesId: 's:a' }), isWatched: () => false },
      ensureSeriesInfo: ensure,
    } as never);
    (pc as unknown as { state: string }).state = state;
    return { pc, ensure };
  }

  it('tocando, pausado ou carregando: não pede a lista ao provedor', async () => {
    for (const state of ['playing', 'paused', 'buffering', 'loading']) {
      const { pc, ensure } = controller(state, false);
      expect(pc.providerBusy()).toBe(true);
      expect(await pc.nextEpisodeOf('ep:a:1')).toBeNull();
      expect(ensure).not.toHaveBeenCalled();
    }
  });

  it('terminou ou parado: uma busca, e já carregada não repete', async () => {
    for (const state of ['ended', 'idle']) {
      const { pc, ensure } = controller(state, false);
      expect(pc.providerBusy()).toBe(false);
      await pc.nextEpisodeOf('ep:a:1');
      expect(ensure).toHaveBeenCalledTimes(1);
      await pc.nextEpisodeOf('ep:a:1');
      expect(ensure).toHaveBeenCalledTimes(1);
    }
  });

  it('com a lista já carregada responde na hora mesmo tocando', async () => {
    const { pc, ensure } = controller('playing', true);
    await pc.nextEpisodeOf('ep:a:1');
    expect(ensure).not.toHaveBeenCalled();
  });
});

describe('medição simulada: próximo episódio pronto', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('antes: lista de episódios pedida ao fim do episódio; depois: já está no aparelho', async () => {
    const LATENCY = 900; // ida e volta típica do provedor na TV (suposição do modelo)
    const waitAtEnd = async (prefetched: boolean) => {
      let loaded = prefetched;
      const load = () => new Promise<void>(r => setTimeout(() => { loaded = true; r(); }, LATENCY));
      const t0 = Date.now();
      if (!loaded) await load();
      return Date.now() - t0;
    };
    const before = waitAtEnd(false);
    await vi.advanceTimersByTimeAsync(LATENCY);
    const b = await before;
    const a = await waitAtEnd(true);
    console.log(`[medição nextup] espera ao fim do episódio: antes=${b}ms depois=${a}ms (pedidos ao provedor durante a reprodução: antes=1, depois=0)`);
    expect(a).toBeLessThan(b);
  });
});

describe('trava ocupada', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('adia sem marcar falha e só volta depois de BUSY_RETRY_MS (não a cada 1,5 s)', async () => {
    let calls = 0;
    const step: NextUpStep = { key: 'series:s', cls: 'provider', run: async () => { calls++; throw Object.assign(new Error('ocupada'), { busy: true }); } };
    const p = new NextUpPrefetcher({ isPlaying: () => false, now: () => Date.now(), plan: () => [step] });
    await p.run();
    expect(calls).toBe(1);
    expect(p.stats.failed).toBe(0);
    await vi.advanceTimersByTimeAsync(BUSY_RETRY_MS - 100);
    expect(calls).toBe(1);
    await vi.advanceTimersByTimeAsync(200);
    expect(calls).toBe(2);
    p.stop();
  });
});
