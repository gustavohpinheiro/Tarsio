// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Compara compilação e restauração do mesmo cache no Chromium com CPU 6x.
// TN_WASM_Z, TN_WASM_S e TN_WASM_3 apontam para binários MVP de cada perfil.
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);
const { Engine } = require('./wasm-node/iptv_wasm.js');
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const profiles = process.env.TN_WASM_MODES ? process.env.TN_WASM_MODES.split(',') : ['z', 's', '3'];
const deferEpisodes = process.argv.includes('--sem-episodios');
const paths = Object.fromEntries(profiles.map(x => [x, process.env['TN_WASM_' + x.toUpperCase()]]));
if (profiles.some(x => !paths[x])) throw Error('Informe TN_WASM_Z, TN_WASM_S e TN_WASM_3');
const lines = ['#EXTM3U\n'];
for (let i = 0; i < 300000; i++) {
  const kind = i < 10000 ? 'live' : i < 50000 ? 'movie' : 'series';
  const title = kind === 'series' ? `Serie ${i % 8000} S01E${1 + Math.floor((i - 50000) / 8000)}` : `Item ${i}`;
  lines.push(`#EXTINF:-1 group-title="Grupo ${i % 100}",${title}\nhttp://example.invalid/${kind}/u/p/${i}.mp4\n`);
}
const engine = new Engine();
engine.load_m3u('bench', new TextEncoder().encode(lines.join('')));
const template = engine.parsed_cache_template('bench');
const pages = [];
for (const kind of ['meta_live','meta_vod','meta_series','live','vod','series','detail_vod','detail_series','episodes']) {
  let offset = 0;
  for (;;) {
    const detail = kind.startsWith('detail_');
    const page = detail ? engine.parsed_cache_plot_page('bench', kind, offset, 128) : engine.parsed_cache_page_light('bench', kind, offset, 128, template);
    const info = JSON.parse(page); pages.push({kind, page});
    if (info.done) break;
    if (info.next <= offset) throw Error('página sem progresso');
    offset = info.next;
  }
}
engine.free();
const fixture = Buffer.from(JSON.stringify({template, pages}));
const glue = readFileSync(join(root, 'src/wasm-legacy/iptv_wasm.js'));
const binaries = Object.fromEntries(profiles.map(x => [x, readFileSync(paths[x])]));
const server = createServer((req, res) => {
  res.setHeader('Cache-Control', 'no-store');
  if (req.url === '/glue.js') { res.setHeader('Content-Type', 'text/javascript'); res.end(glue); }
  else if (req.url === '/fixture') { res.setHeader('Content-Type', 'application/json'); res.end(fixture); }
  else if (req.url?.startsWith('/wasm/')) { const b = binaries[req.url.slice(6)]; if (b) res.end(b); else { res.statusCode = 404; res.end(); } }
  else { res.setHeader('Content-Type', 'text/html'); res.end('<!doctype html><title>Wasm benchmark</title>'); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const base = `http://127.0.0.1:${server.address().port}`;
const profileDir = mkdtempSync(join(tmpdir(), 'tarsio-wasm-bench-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe', ['--headless=new','--disable-gpu','--remote-debugging-port=0','--user-data-dir=' + profileDir,'about:blank'], {stdio:'ignore'});
let ws;
try {
  let port;
  for (let i=0;i<100;i++) { try { port = Number(readFileSync(join(profileDir,'DevToolsActivePort'),'utf8').split('\n')[0]); break; } catch { await wait(200); } }
  if (!port) throw Error('Chrome indisponível');
  const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws = new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject) => { ws.onopen=resolve; ws.onerror=reject; });
  let id=0; const pending=new Map();
  ws.onmessage = e => { const m=JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
  const send = (method,params={}) => new Promise(resolve => { const n=++id; pending.set(n,resolve); ws.send(JSON.stringify({id:n,method,params})); });
  await send('Page.enable');
  await send('Emulation.setCPUThrottlingRate',{rate:6});
  // Inverte a ordem na segunda rodada para reduzir viés de aquecimento.
  for (const mode of [...profiles, ...profiles.slice().reverse()]) {
    await send('Page.navigate',{url:base + '/?mode=' + mode});
    await wait(1000);
    const expression = `(async () => {
      const fixture=await (await fetch('/fixture')).json();
      const bytes=await (await fetch('/wasm/${mode}')).arrayBuffer();
      const glue=await import('/glue.js');
      const start=performance.now();
      const module=await WebAssembly.compile(bytes);
      await glue.default({module_or_path:module});
      const core=new glue.Engine();
      const compiled=performance.now();
      core.parsed_cache_begin('bench');
      let finished=false;
      for (const p of fixture.pages) {
        if (${deferEpisodes} && p.kind === 'episodes') continue;
        if (p.kind.startsWith('detail_')) core.parsed_cache_push_plots(p.kind,p.page);
        else core.parsed_cache_push_compact(p.kind,p.page,fixture.template);
        if (p.kind==='episodes') finished=true;
      }
      if (finished) while (!core.parsed_cache_finish_episodes_step(128)) {}
      const restored=performance.now();
      if (core.parsed_cache_index_begin()) while (!core.parsed_cache_index_step(16)) {}
      core.parsed_cache_commit_indexed();
      const indexed=performance.now();
      const counts=core.counts(); core.free();
      return {bytes:bytes.byteLength, compile:compiled-start, restore:restored-compiled, index:indexed-restored, total:indexed-start, counts};
    })()`;
    const result = await send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});
    if (result.error || result.result.exceptionDetails) throw Error(JSON.stringify(result.error || result.result.exceptionDetails));
    console.log(mode, JSON.stringify(result.result.result.value));
  }
} finally { ws?.close(); chrome.kill(); await new Promise(resolve => server.close(resolve)); try { rmSync(profileDir,{recursive:true,force:true}); } catch {} }
