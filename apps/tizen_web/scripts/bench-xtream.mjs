// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import path from 'node:path';
const req = createRequire(import.meta.url);
const { Engine } = req(path.resolve('tests/wasm-node/iptv_wasm.js'));
const e = new Engine();
e.xtream_stage_begin('bench');
let maxRss = process.memoryUsage().rss;
const start = performance.now();
for (const kind of ['live', 'vod', 'series']) {
  const list = [];
  for (let i = 1; i <= 100000; i++) {
    list.push(kind === 'series' ? { series_id: i, name: `Serie ${i}` } : { stream_id: i, name: `Item ${i}`, container_extension: 'mp4' });
  }
  const body = JSON.stringify(list);
  list.length = 0;
  maxRss = Math.max(maxRss, process.memoryUsage().rss);
  const t = performance.now();
  e.xtream_stage_part('http://127.0.0.1', 'u', 'p', kind, '[]', body);
  const ms = performance.now() - t;
  maxRss = Math.max(maxRss, process.memoryUsage().rss);
  console.log(`${kind}: parse ${ms.toFixed(1)} ms, rss ${(maxRss / 1048576).toFixed(1)} MiB`);
  global.gc?.();
}
console.log(`300k: total ${(performance.now() - start).toFixed(1)} ms, rss amostrado ${(maxRss / 1048576).toFixed(1)} MiB, maxRSS SO ${process.resourceUsage().maxRSS}`);
