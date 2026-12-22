// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Mede a primeira chamada de `recommendations_begin` em catálogo grande, com e sem o
// pré-aquecimento. Roda em processo separado (cada processo tem o wasm "frio"):
//   node tests/recommendation-warmup-bench.mjs cold|warm
// Imprime uma linha JSON: { mode, first_ms, second_ms, candidates }.
// Requer `npm run wasm:node`; o Node 22.18+ lê o .ts sem compilar (só há tipos no módulo).
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const req = createRequire(import.meta.url);
const { Engine } = req(path.join(here, 'wasm-node', 'iptv_wasm.js'));
const { warmRecommendations } = await import('../src/core/recommendation-warmup.ts');

const mode = process.argv[2] === 'warm' ? 'warm' : 'cold';
const MOVIES = Number(process.env.WARMUP_BENCH_MOVIES ?? 120_000);
const WORDS = ['Casa', 'Grande', 'Noite', 'Ação', 'Amor', 'Verão', 'Mistério', 'Cidade', 'Família', 'Guerra', 'Sol', 'Lua', 'Rio', 'Sertão', 'Fuga', 'Herói', 'Tempo', 'Fogo'];
const name = (i) => `${WORDS[i % WORDS.length]} ${WORDS[(i * 7 + 3) % WORDS.length]} ${i}`;

const parts = ['#EXTM3U\n'];
for (let i = 1; i <= MOVIES; i++) {
  const g = i % 6 === 0 ? 'Todos os filmes' : `Filmes ${i % 300}`;
  parts.push(`#EXTINF:-1 tvg-id="m${i}" group-title="${g}",${name(i)} (${1990 + (i % 35)})\nhttp://p.example/movie/u/p/${i}.mp4\n`);
}
for (let s = 1; s <= MOVIES / 2; s++) {
  parts.push(`#EXTINF:-1 tvg-id="s${s}" group-title="Séries ${s % 80}",${name(s)} S01 E01\nhttp://p.example/series/u/p/${s}.mp4\n`);
}
const bytes = new TextEncoder().encode(parts.join(''));

if (mode === 'warm') warmRecommendations(() => new Engine());

const e = new Engine();
e.load_m3u('b', bytes, null);
e.prepare_search();
const seeds = JSON.parse(e.items_page('vod', '', 0, 64)).items;
for (const seed of seeds) e.toggle_vote(seed.id, 1, 1_700_000_000);

const t0 = performance.now();
const has = e.recommendations_begin(1_700_000_000, '[]');
const first = performance.now() - t0;
const t1 = performance.now();
e.recommendations_begin(1_700_000_000, '[]');
const second = performance.now() - t1;
console.log(JSON.stringify({ mode, first_ms: Number(first.toFixed(3)), second_ms: Number(second.toFixed(3)), has, candidates: e.recommendations_total() }));
