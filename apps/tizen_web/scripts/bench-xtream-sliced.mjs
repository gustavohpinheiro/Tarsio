// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import path from 'node:path';
const { Engine } = createRequire(import.meta.url)(path.resolve('tests/wasm-node/iptv_wasm.js'));
const engine = new Engine(); engine.xtream_stage_begin('bench');
let max = 0, total = 0;
for (const kind of ['live', 'vod', 'series']) {
  for (let base = 0; base < 100000; base += 100) {
    const rows = Array.from({ length: 100 }, (_, i) => kind === 'series' ? { series_id: base + i + 1, name: `Serie ${base + i + 1}` } : { stream_id: base + i + 1, name: `Item ${base + i + 1}`, container_extension: 'mp4' });
    const t = performance.now();
    engine.xtream_stage_chunk('http://example.invalid', 'u', 'p', kind, '[]', JSON.stringify(rows), base === 99900);
    const elapsed = performance.now() - t; max = Math.max(max, elapsed); total += elapsed;
  }
}
console.log(`Xtream 300 mil: análise em fatias ${total.toFixed(1)} ms; maior chamada ${max.toFixed(1)} ms`);
const t = performance.now(); engine.xtream_stage_commit();
console.log(`Xtream 300 mil: commit ${(performance.now() - t).toFixed(1)} ms`);
console.log(`Contagens ${engine.counts()}`);
