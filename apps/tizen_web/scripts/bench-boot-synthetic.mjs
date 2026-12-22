// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Seed a synthetic offline playlist, then restore it twice under CDP CPU throttling.
// Clears the blobs for this origin. Use a disposable Chrome profile and local origin.
// Start Chrome with port 9333 and Vite; usage: node scripts/bench-boot-synthetic.mjs http://127.0.0.1:5178/
const url = process.argv[2] || 'http://127.0.0.1:5178/';
import { writeFile } from 'node:fs/promises';
import { createReadStream } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
if (!['127.0.0.1', 'localhost'].includes(new URL(url).hostname)) throw Error('Use apenas uma origem local descartável');
const cdp = `http://127.0.0.1:${process.env.BENCH_CDP_PORT || '9333'}`;
const tab = await (await fetch(cdp + '/json/new?about:blank', { method: 'PUT' })).json();
const ws = new WebSocket(tab.webSocketDebuggerUrl);
await new Promise(r => ws.onopen = r);
let playlistServer;
try {
let seq = 0; const pending = new Map();
ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id) { pending.get(m.id)?.(m); pending.delete(m.id); } };
const send = (method, params = {}) => new Promise(resolve => { const id = ++seq; pending.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const evaljs = async expression => { const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }); if (r.result?.exceptionDetails) throw Error(JSON.stringify(r.result.exceptionDetails)); return r.result?.result?.value; };
await send('Page.enable');
await send('Page.navigate', { url });
await new Promise(r => setTimeout(r, 5000));
const realPath = process.env.BENCH_PLAYLIST;
if (realPath) {
  playlistServer = createServer((req, res) => {
    res.setHeader('Access-Control-Allow-Origin', new URL(url).origin);
    createReadStream(realPath).on('error', () => { res.statusCode = 500; res.end(); }).pipe(res);
  });
  await new Promise(resolve => playlistServer.listen(0, '127.0.0.1', resolve));
}
const seedStats = await evaljs(`(async () => {
  const src = { id:'bench', name:'Synthetic', kind:${realPath && process.env.BENCH_REFRESH === '1' ? "'m3u_url'" : "'m3u_file'"}, url:${realPath && process.env.BENCH_REFRESH === '1' ? `'http://127.0.0.1:${playlistServer.address().port}/playlist.m3u'` : "'synthetic.m3u'"}, username:null, secret_ref:null, user_agent:null, refresh_hours:12 };
  for (const key of ['tarsio:user','tarsio:resume','tarsio:recentlive','tarsio:watched','tarsio:watchedat','bench:hot_id']) localStorage.removeItem(key);
  localStorage.setItem('tarsio:sources', JSON.stringify({v:1,data:[src]}));
  localStorage.setItem('tarsio:fetched', JSON.stringify({v:1,data:{bench:Math.floor(Date.now()/1000)}}));
  localStorage.setItem('tarsio:source_attempts', JSON.stringify({v:1,data:{}}));
  const rows=['#EXTM3U'];
  const totals = { name:0, url:0, cover:0, group:0, extinf:0 };
  function noise(seed, length) {
    let x = (seed + 1) >>> 0, out = '';
    const alphabet = 'abcdefghijklmnopqrstuvwxyz0123456789';
    for (let j = 0; j < length; j++) { x ^= x << 13; x ^= x >>> 17; x ^= x << 5; out += alphabet[(x >>> 0) % alphabet.length]; }
    return out;
  }
  function name(seed, value, length) { return value + noise(seed, length - value.length); }
  function synthetic(kind, id, title, seq) {
    const n = kind === 'live' ? 'LIVE' : kind === 'movie' ? 'FILMES' : 'SERIES';
    const group = (n + ' CAT ' + (id % 20)).padEnd(seq % 5 === 0 ? 16 : 17, 'G');
    const coverEnd = '/' + id + '.jpg';
    const cover = 'http://img.invalid/' + noise(id + 12345, (seq % 2 ? 77 : 76) - 19 - coverEnd.length) + coverEnd;
    const urlEnd = '/' + id + (kind === 'live' ? '.ts' : '.mp4');
    const prefix = 'http://example.invalid/' + kind + '/u/p/';
    const stream = prefix + noise(id + 98765, (seq % 10 === 0 ? 52 : 53) - prefix.length - urlEnd.length) + urlEnd;
    const before = '#EXTINF:-1 tvg-id="" tvg-logo="' + cover + '" group-title="' + group + '"';
    const after = ',' + title;
    const target = seq % 5 < 2 ? 219 : 218;
    const padding = ' tvg-name="' + noise(id + 54321, target - before.length - after.length - 12) + '"';
    const extinf = before + padding + after;
    totals.name += title.length; totals.url += stream.length; totals.cover += cover.length;
    totals.group += group.length; totals.extinf += extinf.length;
    rows.push(extinf + '\\n' + stream);
  }
  for(let i=0;i<3032;i++) synthetic('live', i, name(i, 'Channel '+i+' ', 37), i);
  for(let i=0;i<31449;i++) synthetic('movie', i, name(i, 'Movie '+i+' ', 30)+' (2020)', i + 3032);
  for(let i=0;i<261551;i++) {
    const series = i % 6917, episode = Math.floor(i / 6917) + 1;
    synthetic('series', i, name(series, 'Series '+series+' ', 30)+' S01E'+String(episode).padStart(2, '0'), i + 34481);
  }
  const bytes=${realPath ? `new Uint8Array(await (await fetch('http://127.0.0.1:${playlistServer.address().port}/')).arrayBuffer())` : `new TextEncoder().encode(rows.join('\\n')+'\\n')`};
  const db=await new Promise((resolve,reject)=>{const r=indexedDB.open('tarsio',1);r.onupgradeneeded=()=>r.result.createObjectStore('blobs');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});
  const seed=${process.env.BENCH_BLOB === '1' ? "new Blob([bytes])" : "bytes.buffer"};
  await new Promise((resolve,reject)=>{const t=db.transaction('blobs','readwrite');const store=t.objectStore('blobs');store.clear();store.put(seed,'upload:bench');t.oncomplete=resolve;t.onerror=()=>reject(t.error)});db.close();
  return ${realPath ? 'null' : `{entries: rows.length-1, bytes: bytes.length, means: Object.fromEntries(Object.entries(totals).map(([key, value])=>[key, value/(rows.length-1)]))}`};
})()`);
if (seedStats) console.log(JSON.stringify({ synthetic: seedStats }));
await send('Page.addScriptToEvaluateOnNewDocument', { source: `${process.env.BENCH_LEGACY === '1' ? 'WebAssembly.validate = () => false;' : ''} window.__longTasks=[]; new PerformanceObserver(l=>window.__longTasks.push(...l.getEntries().map(e=>({start:e.startTime,duration:e.duration})))).observe({entryTypes:['longtask']});` });
await send('Emulation.setCPUThrottlingRate', { rate: 6 });
await send('Profiler.enable');
await send('Performance.enable');
for (let run=1;run<=2;run++) {
  if (process.env.BENCH_TRACE === '1') {
    await send('Tracing.start', { categories: 'devtools.timeline,v8.execute,disabled-by-default-devtools.timeline.stack', transferMode: 'ReturnAsStream' });
  }
  await send('Profiler.start');
  await send('Page.navigate', {url});
  let summary=[]; let manifest=false; let movieOpen=null; let movieDataAt=null; let movieFullAt=null;
  for(let i=0;i<1440;i++) {
    await new Promise(r=>setTimeout(r,250));
    summary=await evaljs(`window.__bootSummary ? window.__bootSummary() : []`) || [];
    if (!movieOpen && summary.some(x=>x.stage==='primeiro desenho')) {
      movieOpen=await evaljs(`new Promise(resolve=>{const app=window.__tarsio;if(!app || document.querySelector('.boot-overlay:not(.finished)'))return resolve(null);const started=performance.now();const home={at:started,screen:app.snap().screen,focusable:!!document.querySelector('.focusable')};app.go('movies');requestAnimationFrame(()=>resolve({home,elapsed:performance.now()-started,screen:app.snap().screen}))})`);
    }
    if (movieOpen && movieDataAt === null) movieDataAt=await evaljs(`window.__tarsio?.snap()?.screen === 'movies' && !document.querySelector('.boot-overlay:not(.finished)') && document.querySelector('.poster .pc-cap') ? performance.now() : null`);
    if (movieOpen && movieFullAt === null) movieFullAt=await evaljs(`window.__tarsio?.snap()?.screen === 'movies' && window.__tarsio?.core?.page('vod', '', 0, 1)?.total === 31449 ? performance.now() : null`);
    if (i % 4 === 0) manifest=await evaljs(`new Promise(resolve=>{const r=indexedDB.open('tarsio',1);r.onsuccess=()=>{const d=r.result;const q=d.transaction('blobs').objectStore('blobs').get('parsed:bench:manifest');q.onsuccess=()=>{resolve(!!q.result);d.close()};q.onerror=()=>resolve(false)};r.onerror=()=>resolve(false)})`);
    if (summary.some(x=>x.stage==='cache e índices') && manifest && movieDataAt !== null && movieFullAt !== null) break;
  }
  if (!manifest || !summary.some(x=>x.stage==='cache e índices') || movieDataAt === null || movieFullAt === null) throw Error('O cache ou a lista completa de filmes não ficou pronta no prazo');
  const tasks=await evaljs('window.__longTasks || []');
  const counts=await evaljs('window.__tarsio?.core?.snapshot()?.counts || null');
  const partCount=await evaljs(`new Promise(resolve=>{const r=indexedDB.open('tarsio',1);r.onsuccess=()=>{const d=r.result;const q=d.transaction('blobs').objectStore('blobs').count(IDBKeyRange.bound('parsed:bench:part:', 'parsed:bench:part:\\uffff'));q.onsuccess=()=>{resolve(q.result);d.close()};q.onerror=()=>resolve(null)};r.onerror=()=>resolve(null)})`);
  const now=await evaljs('performance.now()');
  const metrics=await send('Performance.getMetrics');
  const timestamp=metrics.result.metrics.find(metric => metric.name === 'Timestamp').value;
  const profile = await send('Profiler.stop');
  if (process.env.BENCH_TRACE === '1') {
    // O fluxo é gravado em partes para não montar o trace inteiro na interface medida.
    const complete = new Promise(resolve => {
      const previous = ws.onmessage;
      ws.onmessage = e => {
        const message = JSON.parse(e.data);
        if (message.method === 'Tracing.tracingComplete') { ws.onmessage = previous; resolve(message.params.stream); }
        else previous(e);
      };
    });
    await send('Tracing.end');
    const stream = await complete;
    const { open } = await import('node:fs/promises');
    const file = await open(join(tmpdir(), `tarsio-boot-${run}.trace.json`), 'w');
    try {
      for (;;) {
        const response = await send('IO.read', { handle: stream, size: 1048576 });
        const part = response.result;
        await file.write(part.base64Encoded ? Buffer.from(part.data, 'base64') : part.data);
        if (part.eof) break;
      }
    } finally { await file.close(); await send('IO.close', { handle: stream }); }
  }
  await writeFile(join(tmpdir(), `tarsio-boot-${run}.cpuprofile`), JSON.stringify(profile.result.profile));
  await writeFile(join(tmpdir(), `tarsio-boot-${run}.tasks.json`), JSON.stringify({tasks, offset: timestamp - now / 1000}));
  const timings = await evaljs('window.__tnTimings || []');
  if (run === 2 && !realPath) {
    const home = timings.findIndex(t => t.stage === 'cache.home.ready');
    const firstPart = timings.findIndex(t => t.stage.startsWith('cache.blob.read.'));
    if (home < 0 || firstPart < 0 || home >= firstPart) throw Error('A Início não foi restaurada antes dos índices');
  }
  console.log(JSON.stringify({run,summary,counts,manifest,partCount,movieOpen,movieDataAt,movieFullAt,timings,longTasks:tasks.length,maxLongTask:Math.max(0,...tasks.map(task => task.duration))}));
  if (process.env.BENCH_ASSERT === '1' && run === 2 && (movieFullAt >= 5000 || (timings.find(t => t.stage === 'cache.restore')?.ms ?? Infinity) >= 20000)) throw Error('Metas de boot não atingidas');
  if (run === 1 && !realPath) {
    await evaljs(`(async () => {
      const app = window.__tarsio;
      const id = app.core.page('vod', '', 20000, 1).items[0].id;
      app.core.raw.toggle_favorite(id); app.persistUser();
      for (let n=0; n<360; n++) {
        const keys = await app.blobs.listKeys('parsed-home:bench:');
        for (const key of keys) {
          const b = await app.blobs.get(key);
          if (!b) continue;
          const home = JSON.parse(new TextDecoder().decode(b));
          if (JSON.parse(home.payload).vod.some(item => item.id === id)) return;
        }
        await new Promise(resolve => setTimeout(resolve, 250));
      }
      throw new Error('A cópia pessoal não foi atualizada');
    })()`);
  }
}
if (process.env.BENCH_REFRESH === '1') {
  await evaljs('window.__longTasks = []');
  await send('Profiler.start');
  const refresh = await evaljs(`(async () => {
    const app = window.__tarsio;
    const source = app.store.load('sources', []).find(s => s.id === 'bench');
    app.store.save('fetched', { bench: 1 });
    app.store.save('source_attempts', {});
    const start = performance.now();
    app.autoRefresh([source]);
    let started = false;
    while (performance.now() - start < 180000) {
      const attempts = app.store.load('source_attempts', {});
      if (attempts.bench) started = true;
      if (started && !app.exec.isLoading()) return { elapsed: performance.now() - start, failures: attempts.bench.failures, counts: app.core.snapshot().counts };
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw new Error('atualização automática não terminou');
  })()`);
  // Permite a entrega das notificações de longtask, inclusive a última do refresh.
  await evaljs('new Promise(resolve => setTimeout(resolve, 0))');
  const tasks = await evaljs('window.__longTasks || []');
  const now = await evaljs('performance.now()');
  const metrics = await send('Performance.getMetrics');
  const timestamp = metrics.result.metrics.find(metric => metric.name === 'Timestamp').value;
  const profile = await send('Profiler.stop');
  await writeFile(join(tmpdir(), 'tarsio-boot-3.cpuprofile'), JSON.stringify(profile.result.profile));
  await writeFile(join(tmpdir(), 'tarsio-boot-3.tasks.json'), JSON.stringify({tasks, offset: timestamp - now / 1000}));
  console.log(JSON.stringify({run:'refresh-automatic-path', refresh, longTasks:tasks.length, maxLongTask:Math.max(0,...tasks.map(task => task.duration))}));
}
} finally {
  ws.close();
  await fetch(cdp + '/json/close/' + tab.id).catch(() => {});
  playlistServer?.close();
}
