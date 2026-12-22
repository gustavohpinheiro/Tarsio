// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import path from 'node:path';
const { Engine } = createRequire(import.meta.url)(path.resolve('tests/wasm-node/iptv_wasm.js'));
const chunks = ['<?xml version="1.0"?><tv>'];
for (let i = 0; i < 1000; i++) chunks.push(`<channel id="c${i}"><display-name>Canal ${i}</display-name></channel>`);
for (let i = 0; i < 100000; i++) chunks.push(`<programme channel="c${i % 1000}" start="20261213100000 +0000" stop="20261213110000 +0000"><title>Programa ${i}</title></programme>`);
chunks.push('</tv>');
const bytes = new TextEncoder().encode(chunks.join('')); const engine = new Engine();
const playlist = ['#EXTM3U\n']; for (let i = 0; i < 3032; i++) playlist.push(`#EXTINF:-1 tvg-id="c${i}",Canal ${i}\nhttp://example.invalid/live/u/p/${i}.ts\n`);
engine.load_m3u('bench', new TextEncoder().encode(playlist.join('')));
let t = performance.now(); engine.epg_import_begin(bytes, 0, 0); console.log(`EPG iniciar: ${(performance.now()-t).toFixed(1)} ms`);
let done = false, max = 0, elapsed = 0, steps = 0;
while (!done) { t = performance.now(); done = engine.epg_import_step(16); const dt = performance.now()-t; elapsed += dt; max = Math.max(max, dt); steps++; }
console.log(`EPG parse: ${elapsed.toFixed(1)} ms; maior chamada ${max.toFixed(1)} ms; passos ${steps}`);
t = performance.now(); const stats = engine.epg_import_finish(); console.log(`EPG finalizar: ${(performance.now()-t).toFixed(1)} ms; ${stats}`);
