// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Benchmark (catálogo sintético de 300 mil itens) do caminho de dados que cada tecla/consulta usa:
 * paginação por categoria, índice de busca do núcleo e filtro de categoria em TS.
 * Requer `npm run wasm:node` (pulado se `tests/wasm-node` não existir). Os números saem no console.
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { loadGroup, ScopedSearch } from '../src/core/catsearch';
import type { Item, Kind } from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface Eng {
  load_m3u(id: string, bytes: Uint8Array, base?: string | null): string;
  prepare_search(): void;
  toggle_vote(id: string, vote: number, now: number): number;
  recommendations_begin(now: number, watched: string): boolean;
  recommendations_total(): number;
  recommendations_step(offset: number, limit: number): number;
  recommendations_finish(): string;
  counts(): string;
  categories(kind: string): string;
  items_page(kind: string, cat: string, off: number, lim: number): string;
  search(q: string, limit: number): string;
}

const WORDS = ['Casa', 'Grande', 'Noite', 'Ação', 'Amor', 'Verão', 'Mistério', 'Cidade', 'Família', 'Guerra', 'Sol', 'Lua', 'Rio', 'Sertão', 'Fuga', 'Herói', 'Tempo', 'Fogo'];
const name = (i: number) => `${WORDS[i % WORDS.length]} ${WORDS[(i * 7 + 3) % WORDS.length]} ${i}`;

/** 100k canais + 120k filmes + 80k séries (1 episódio cada) = 300k entradas. */
function synthetic(): Uint8Array {
  const parts: string[] = ['#EXTM3U\n'];
  for (let i = 1; i <= 100_000; i++) {
    parts.push(`#EXTINF:-1 tvg-id="c${i}" tvg-chno="${i}" tvg-logo="http://l.example/${i}.png" group-title="Canais ${i % 120}",${name(i)}\nhttp://p.example/live/u/p/${i}.ts\n`);
  }
  for (let i = 1; i <= 120_000; i++) {
    // um grupo gigante (~20 mil) e vários pequenos
    const g = i % 6 === 0 ? 'Todos os filmes' : `Filmes ${i % 300}`;
    parts.push(`#EXTINF:-1 tvg-id="m${i}" tvg-logo="http://l.example/m${i}.jpg" group-title="${g}",${name(i)} (${1990 + (i % 35)})\nhttp://p.example/movie/u/p/${i}.mp4\n`);
  }
  for (let s = 1; s <= 80_000; s++) {
    parts.push(`#EXTINF:-1 tvg-id="s${s}" tvg-logo="http://l.example/s${s}.jpg" group-title="Séries ${s % 80}",${name(s)} S01 E01
http://p.example/series/u/p/${s}.mp4
`);
  }
  return new TextEncoder().encode(parts.join(''));
}

const ms = (t0: number) => Number((performance.now() - t0).toFixed(2));

function stats(samples: number[]) {
  const s = [...samples].sort((a, b) => a - b);
  const avg = s.reduce((a, b) => a + b, 0) / s.length;
  return { avg: Number(avg.toFixed(2)), p95: s[Math.floor(s.length * 0.95)], max: s[s.length - 1] };
}

describe.skipIf(!available)('benchmark: catálogo sintético de 300 mil itens', () => {
  it('categoria, índice de busca e filtro de categoria dentro do orçamento', () => {
    const req = createRequire(import.meta.url);
    const { Engine } = req(glue) as { Engine: new () => Eng };
    const e = new Engine();
    const bytes = synthetic();
    let t = performance.now();
    const res = JSON.parse(e.load_m3u('b', bytes, null)) as { live: number; vod: number; series?: number };
    const loadMs = ms(t);
    t = performance.now();
    e.prepare_search();
    const indexMs = ms(t);
    const c = JSON.parse(e.counts()) as { live: number; vod: number; series: number };
    const total = c.live + c.vod + c.series;
    expect(total).toBeGreaterThanOrEqual(295_000);

    const page = (kind: Kind) => (cat: string, o: number, l: number) => JSON.parse(e.items_page(kind, cat, o, l)) as { total: number; items: Item[] };
    const cats = JSON.parse(e.categories('vod')) as { id: string; name: string; count: number }[];
    const big = cats.reduce((a, b) => (b.count > a.count ? b : a));
    const small = cats.find((x) => x.count > 100 && x.count < 600) ?? cats[1];

    // O cálculo usa janelas pequenas para ceder a thread entre chamadas.
    const seeds = page('vod')('', 0, 64).items;
    for (const seed of seeds) e.toggle_vote(seed.id, 1, 1_700_000_000);
    const recStart = performance.now();
    const hasRecommendations = e.recommendations_begin(1_700_000_000, '[]');
    const beginMs = ms(recStart);
    expect(hasRecommendations).toBe(true);
    const candidateCount = e.recommendations_total();
    expect(candidateCount).toBeLessThanOrEqual(3000);
    const slices: number[] = [];
    for (let offset = 0; offset < candidateCount;) {
      const started = performance.now();
      do { offset = e.recommendations_step(offset, 100); } while (offset < candidateCount && performance.now() - started < 10);
      slices.push(ms(started));
    }
    const recommendations = JSON.parse(e.recommendations_finish()) as Item[];
    const totalMs = ms(recStart);
    const beginRepeats: number[] = [];
    for (let i = 0; i < 10; i++) {
      const started = performance.now();
      e.recommendations_begin(1_700_000_000, '[]');
      beginRepeats.push(ms(started));
    }
    console.log('BENCH_RECOMMENDATIONS', JSON.stringify({ total_ms: totalMs, begin_ms: beginMs, begin_repeats_ms: stats(beginRepeats), candidates: candidateCount, slice_ms: stats(slices), count: recommendations.length }));
    expect(recommendations.length).toBeGreaterThan(0);
    expect(Math.max(...slices)).toBeLessThan(16);

    // 1) tecla: pedir uma página do núcleo (100 itens) — ocorre ao rolar para fora do cache
    const pageT: number[] = [];
    for (let i = 0; i < 60; i++) {
      t = performance.now();
      page('vod')(big.id, (i * 137) % Math.max(1, big.count - 100), 100);
      pageT.push(ms(t));
    }

    // 2) índice global do núcleo (digitação na Busca)
    const queries = ['casa', 'noite gr', 'amor 77', 'fogo', 'sertao', 'herói tempo', 'verão', 'mistério 12'];
    const searchT: number[] = [];
    for (let r = 0; r < 4; r++) {
      for (const q of queries) {
        t = performance.now();
        JSON.parse(e.search(q, 200));
        searchT.push(ms(t));
      }
    }

    // 3) filtro dentro da categoria (varredura única + filtro por consulta)
    t = performance.now();
    const gSmall = loadGroup((o, l) => page('vod')(small.id, o, l));
    const loadSmall = ms(t);
    t = performance.now();
    const gBig = loadGroup((o, l) => page('vod')(big.id, o, l));
    const loadBig = ms(t);
    const filterSmallT: number[] = [];
    const filterBigT: number[] = [];
    for (let r = 0; r < 5; r++) {
      for (const q of queries) {
        t = performance.now();
        gSmall.filter(q);
        filterSmallT.push(ms(t));
        t = performance.now();
        gBig.filter(q);
        filterBigT.push(ms(t));
      }
    }

    // 4) ScopedSearch ponta a ponta (digitação "casa gr" letra a letra, grupo grande já varrido)
    const scoped = new ScopedSearch({ page: (k, cat, o, l) => page(k)(cat, o, l), search: (q, l) => JSON.parse(e.search(q, l)) as Item[] }, 'vod');
    scoped.run('ca', big.id, false); // primeira consulta paga a varredura
    const typeT: number[] = [];
    for (const q of ['c', 'ca', 'cas', 'casa', 'casa ', 'casa g', 'casa gr', 'casa gra']) {
      t = performance.now();
      scoped.run(q, big.id, false);
      typeT.push(ms(t));
    }
    const allCatsT: number[] = [];
    for (const q of ['casa', 'noite', 'amor 7']) {
      t = performance.now();
      scoped.run(q, big.id, true);
      allCatsT.push(ms(t));
    }

    const report = {
      itens: { total, ...c, vodGrupoGrande: big.count, vodGrupoPequeno: small.count },
      carga_ms: { 'load_m3u(300k)': loadMs, 'prepare_search': indexMs },
      pagina_100_itens_ms: stats(pageT),
      busca_indice_global_ms: stats(searchT),
      varredura_unica_ms: { [`grupo ${small.count}`]: loadSmall, [`grupo ${big.count}`]: loadBig },
      filtro_categoria_pequena_ms: stats(filterSmallT),
      filtro_categoria_grande_ms: stats(filterBigT),
      digitando_na_categoria_grande_ms: stats(typeT),
      todas_as_categorias_ms: stats(allCatsT),
    };
    console.log('BENCH ' + JSON.stringify(report, null, 1));

    // orçamentos folgados (a TV é mais lenta; no PC o objetivo é bem abaixo de 16 ms por interação)
    expect(res.live).toBe(100_000);
    expect(stats(pageT).p95).toBeLessThan(40);
    expect(stats(searchT).p95).toBeLessThan(120);
    expect(stats(filterSmallT).p95).toBeLessThan(8);
    expect(stats(filterBigT).p95).toBeLessThan(40);
    expect(stats(typeT).p95).toBeLessThan(40);
  }, 240_000);
});
