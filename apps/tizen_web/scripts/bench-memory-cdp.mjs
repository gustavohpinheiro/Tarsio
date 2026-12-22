// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Perfis independentes de pico de heap JS e capacidade da memória linear Wasm.
// BENCH_PLAYLIST aponta para o arquivo local; não imprime conteúdo ou caminho.
import { createReadStream } from 'node:fs';
import { createServer } from 'node:http';

const url = process.argv[2] || 'http://127.0.0.1:5287/';
const port = process.env.BENCH_CDP_PORT || '9344';
const path = process.env.BENCH_PLAYLIST;
if (!path || !['127.0.0.1', 'localhost'].includes(new URL(url).hostname)) throw Error('playlist local e origem descartável são obrigatórias');
const server = createServer((req, res) => {
  res.setHeader('Access-Control-Allow-Origin', new URL(url).origin);
  createReadStream(path).on('error', () => { res.statusCode = 500; res.end(); }).pipe(res);
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const tab = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(tab.webSocketDebuggerUrl);
await new Promise(resolve => ws.onopen = resolve);
let seq = 0; const pending = new Map();
ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id) { pending.get(m.id)?.(m); pending.delete(m.id); } };
const send = (method, params = {}) => new Promise(resolve => { const id = ++seq; pending.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const evaluate = async expression => {
  const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (r.result?.exceptionDetails) throw Error(r.result.exceptionDetails.text);
  return r.result?.result?.value;
};
await send('Page.enable');
await send('HeapProfiler.enable');
await send('Emulation.setCPUThrottlingRate', { rate: 6 });
for (const scenario of ['replace', 'second']) for (const method of ['sync', 'incremental']) {
  await send('Page.navigate', { url });
  await evaluate(`new Promise(resolve => setTimeout(resolve, 1500))`);
  await evaluate(`(async () => {
    const m = await import('/src/wasm/iptv_wasm.js');
    const wasm = await m.default();
    const bytes = new Uint8Array(await (await fetch('http://127.0.0.1:${server.address().port}/')).arrayBuffer());
    const engine = new m.Engine();
    engine.load_m3u('a', bytes, null);
    window.__memBench = { engine, bytes, wasm };
  })()`);
  await send('HeapProfiler.collectGarbage');
  const result = await evaluate(`(async () => {
    const {engine, bytes, wasm} = window.__memBench;
    const peek = () => ({ js: performance.memory.usedJSHeapSize, wasm: wasm.memory.buffer.byteLength });
    const baseline = peek(); let peak = {...baseline};
    const sample = () => { const now = peek(); peak.js = Math.max(peak.js, now.js); peak.wasm = Math.max(peak.wasm, now.wasm); };
    const yieldNow = () => new Promise(resolve => setTimeout(resolve, 0));
    engine.load_m3u_begin('${scenario === 'replace' ? 'a' : 'b'}', null);
    engine.trust_current_m3u();
    for (let i=0; i<bytes.length; i+=16384) {
      engine.load_m3u_push(bytes.subarray(i, i+16384));
      sample(); if (i % 65536 === 0) await yieldNow();
    }
    engine.load_m3u_prepare(); sample();
    if ('${method}' === 'sync') { engine.load_m3u_commit(); sample(); }
    else {
      engine.parsed_cache_index_begin();
      let done = false;
      while (!done) { const start = performance.now(); do { done = engine.parsed_cache_index_step(32); } while (!done && performance.now()-start < 8); sample(); if (!done) await yieldNow(); }
      engine.parsed_cache_commit_indexed(); sample();
      done = false;
      while (!done) { const start = performance.now(); do { done = engine.retired_cleanup_step(128); } while (!done && performance.now()-start < 8); sample(); if (!done) await yieldNow(); }
    }
    return {baseline, peak, end:peek(), counts:JSON.parse(engine.counts())};
  })()`);
  const heap = (await send('Runtime.getHeapUsage')).result;
  console.log(JSON.stringify({scenario, method, ...result, heap}));
}
ws.close();
await fetch(`http://127.0.0.1:${port}/json/close/${tab.id}`);
server.close();
