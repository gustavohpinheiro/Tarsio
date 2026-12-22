// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import path from 'node:path';
const { Engine, Packer, Unpacker } = createRequire(import.meta.url)(path.resolve('tests/wasm-node/iptv_wasm.js'));
const chunks = ['#EXTM3U\n'];
for (const [kind, count] of [['live', 3032], ['movie', 31449], ['series', 6917]]) {
  for (let i = 0; i < count; i++) {
    const title = kind === 'series' ? `Serie ${i} S01 E01` : `Item ${i}`;
    chunks.push(`#EXTINF:-1 tvg-id="${kind}${i}" group-title="${kind}",${title}\nhttp://example.invalid/${kind}/u/p/${i}.${kind === 'live' ? 'ts' : 'mp4'}\n`);
  }
}
const bytes = new TextEncoder().encode(chunks.join(''));
const engine = new Engine();
let start = performance.now();
engine.load_m3u('bench', bytes, null);
console.log(`M3U parse e commit: ${(performance.now() - start).toFixed(1)} ms`);
start = performance.now(); engine.prepare_search();
console.log(`Índice de busca: ${(performance.now() - start).toFixed(1)} ms`);
console.log(`Contagens: ${engine.counts()}`);
const pages = [];
start = performance.now();
let maxExport = 0;
for (const kind of ['live', 'vod', 'series', 'episodes', 'metadata']) {
  let offset = 0, done = false;
  while (!done) {
    const t = performance.now();
    const data = engine.parsed_cache_page('bench', kind, offset, 64);
    maxExport = Math.max(maxExport, performance.now() - t);
    pages.push([kind, data]);
    const p = kind === 'metadata' ? null : JSON.parse(data);
    done = p ? p.done : true; offset = p?.next ?? 0;
  }
}
console.log(`Exportar cache: ${(performance.now()-start).toFixed(1)} ms; maior chamada ${maxExport.toFixed(1)} ms`);
const restored = new Engine(); restored.parsed_cache_begin('bench');
start = performance.now(); let maxPage = 0;
for (const [kind, data] of pages) { const t = performance.now(); restored.parsed_cache_push(kind, data); maxPage = Math.max(maxPage, performance.now()-t); }
console.log(`Importar cache: ${(performance.now()-start).toFixed(1)} ms; maior chamada ${maxPage.toFixed(1)} ms`);
start = performance.now(); restored.parsed_cache_commit();
console.log(`Commit cache e índices: ${(performance.now()-start).toFixed(1)} ms`);
console.log(`Contagens restauradas: ${restored.counts()}`);

const packer = new Packer(1); const first = packer.push(bytes); const tail = packer.finish(); const packed = new Uint8Array(first.length + tail.length); packed.set(first); packed.set(tail, first.length);
const streaming = new Engine(); streaming.load_m3u_begin('stream'); streaming.trust_current_m3u();
const unpacker = new Unpacker(packed); let maxChunk = 0, chunksTime = 0;
while (true) { const t = performance.now(); const chunk = unpacker.next(16384); if (!chunk.length) break; streaming.load_m3u_push(chunk); const d = performance.now()-t; chunksTime += d; maxChunk = Math.max(maxChunk, d); }
console.log(`M3U comprimido em blocos: ${chunksTime.toFixed(1)} ms; maior chamada ${maxChunk.toFixed(1)} ms`);
start = performance.now(); streaming.load_m3u_end(); console.log(`M3U comprimido finalização: ${(performance.now()-start).toFixed(1)} ms`);
