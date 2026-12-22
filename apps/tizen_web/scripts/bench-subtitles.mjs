// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
const { Engine } = createRequire(import.meta.url)('../tests/wasm-node/iptv_wasm.js');
const engine = new Engine();
const queue = engine.subtitle_queue();
const cues = Array.from({ length: 200 }, (_, i) => ({ text: `Fala ${i} com uma frase de legenda`, startMs: i * 3000, endMs: i * 3000 + 2000 }));
for (const c of cues) queue.add(c.text, c.startMs, c.endMs);
let checksum = 0;
function tickJs(i) {
  const cue = cues[i % cues.length];
  if (!cues.some(c => c.startMs === cue.startMs && c.endMs === cue.endMs && c.text === cue.text)) cues.push(cue);
  const t = cue.startMs + 500;
  return cues.filter(c => c.startMs <= t && t < c.endMs).map(c => c.text).join('\n');
}
function tickWasm(i) {
  const cue = cues[i % cues.length];
  queue.add(cue.text, cue.startMs, cue.endMs);
  return queue.text_at(cue.startMs + 500, 0);
}
for (let i = 0; i < 10000; i++) { checksum += tickJs(i).length + tickWasm(i).length; }
const measure = fn => {
  const samples = [];
  for (let sample = 0; sample < 7; sample++) {
    const start = performance.now();
    for (let i = 0; i < 50000; i++) checksum += fn(i).length;
    samples.push((performance.now() - start) / 50000);
  }
  return samples.sort((a, b) => a - b)[3];
};
const js = measure(tickJs), wasm = measure(tickWasm);
console.log(JSON.stringify({ cues: cues.length, ticks_per_sample: 50000, samples: 7, js_ms: js, wasm_ms: wasm, ratio: wasm / js, checksum }));
queue.free(); engine.free();
