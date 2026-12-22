// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Medição local: não registra a playlist nem seus endereços internos.
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const synthetic = process.argv.includes('--synthetic');
const assertLatency = process.argv.includes('--assert-latency');
const fallback = process.argv.includes('--fallback');
const background = process.argv.includes('--background');
const fakeRatings = ['titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n', 'tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n', 'tconst\taverageRating\tnumVotes\n'].map(text => gzipSync(text).toString('base64'));
let playlist = '';
if (synthetic) {
  const lines = ['#EXTM3U\n'];
  for (let i = 0; i < 150_000; i++) {
    const path = i < 20_000 ? 'live' : i < 120_000 ? 'movie' : 'series';
    const title = path === 'series' ? `Serie ${i % 8000} S01E${1 + Math.floor((i - 120000) / 8000)}` : `Item ${i}`;
    const logo = background && i % 10 === 0 ? ` tvg-logo="https://image.tmdb.org/t/p/w300/${i}.jpg"` : '';
    lines.push(`#EXTINF:-1${logo} group-title="Grupo ${i % 100}",${title}\nhttp://example.invalid/${path}/u/p/${i}.mp4\n`);
  }
  playlist = lines.join('');
}
const sourceUrl = synthetic ? 'http://127.0.0.1:5197/__playlist' : 'http://127.0.0.1:8765/playlist.m3u';
let playlistRequest = 0;
const server = await createServer({ configFile: false, define: { __TN_TEST__: JSON.stringify({ playlistUrl: '', playlistName: '', tmdbKey: '' }) }, plugins: [{ name: 'bench-blank', configureServer(s) { s.middlewares.use('/__bench', (_req, res) => { res.setHeader('content-type', 'text/html'); res.end('<!doctype html><title>Benchmark</title>'); }); s.middlewares.use('/__playlist', (_req, res) => { res.setHeader('content-type', 'audio/x-mpegurl'); res.end(playlist + `#EXTINF:-1,Atualização ${++playlistRequest}\nhttp://example.invalid/movie/u/p/atualizacao-${playlistRequest}.mp4\n`); }); } }], server: { host: '127.0.0.1', port: 5197, strictPort: true } });
await server.listen();
const profile = process.env.TN_BENCH_PROFILE || mkdtempSync(join(tmpdir(), 'tarsio-refresh-'));
rmSync(join(profile, 'DevToolsActivePort'), { force: true });
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe', ['--headless=new', '--disable-gpu', '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'], { stdio: 'ignore' });
let ws;
try {
  let port;
  for (let i = 0; i < 100; i++) { try { port = Number(readFileSync(join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]); break; } catch { await wait(200); } }
  if (!port) throw Error('Chrome indisponível');
  const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws = new WebSocket(pages[0].webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  let id = 0; const pending = new Map(); const traceEvents = []; let traceDone;
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } else if (m.method === 'Tracing.dataCollected') traceEvents.push(...m.params.value); else if (m.method === 'Tracing.tracingComplete') traceDone?.(); };
  const send = (method, params = {}) => new Promise(resolve => { const n = ++id; pending.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async expression => { const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.error || r.result.exceptionDetails) throw Error(JSON.stringify(r.error || r.result.exceptionDetails)); return r.result.result.value; };
  await send('Page.enable');
  await send('Emulation.setCPUThrottlingRate', { rate: 6 });
  await send('Page.navigate', { url: 'http://127.0.0.1:5197/__bench' });
  await wait(3000);
  const setup = `(async () => {
    window.__TN_TEST__ = { playlistUrl:'', playlistName:'', tmdbKey:'' };
    if (${fallback}) {
      const OriginalWorker = window.Worker;
      window.Worker = class extends OriginalWorker { constructor(url, options) { if (String(url).includes('core-worker')) throw Error('Worker simulado indisponível'); super(url, options); } };
    }
    const validate = WebAssembly.validate; WebAssembly.validate = () => false;
    const { loadCore } = await import('/src/core/wasm.ts');
    const { SourceLoader } = await import('/src/core/sources.ts');
    const { PackedBlobStore } = await import('/src/core/blobs.ts');
    const { IdbBlobStore, MemoryKV, Store } = await import('/src/core/storage.ts');
    const { Net } = await import('/src/core/net.ts');
    const core = await loadCore(); WebAssembly.validate = validate;
    const blobs = new PackedBlobStore(new IdbBlobStore()); blobs.setCodec(core.codec);
    const store = new Store(new MemoryKV());
    const source = { id:'benchmark', name:'Teste', kind:'m3u_url', url:${JSON.stringify(sourceUrl)}, username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const events = []; const loader = new SourceLoader({core, blobs, store, net:new Net(), nowSec:()=>Date.now()/1000, onStatus:e=>events.push({phase:e.phase, at:performance.now()}), sourceExists:()=>true, onEpgUrls:()=>{}, backgroundCore:${!!process.env.TN_BENCH_WORKER || synthetic}, backgroundTestLegacy:true});
    const timings = {}; const wrap = (obj, name) => { const fn = obj[name]; if (!fn) return; obj[name] = function(...args) { const start = performance.now(); try { const result = fn.apply(this,args); if (result && typeof result.then === 'function') return result.finally(()=>{ const x=timings[name] ||= {count:0,total:0,max:0}; const d=performance.now()-start; x.count++; x.total+=d; x.max=Math.max(x.max,d); }); return result; } finally { if (!(fn.constructor.name === 'AsyncFunction')) { const x=timings[name] ||= {count:0,total:0,max:0}; const d=performance.now()-start; x.count++; x.total+=d; x.max=Math.max(x.max,d); } } }; };
    for (const n of ['prepareWithConfirmation','diffStaging','prepareNews','invalidateParsed','commitPreparedM3u']) wrap(loader,n);
    for (const n of ['load_m3u_reserve_begin','load_m3u_reserve_step','load_m3u_push','load_m3u_prepare','source_diff_begin','source_diff_step','parsed_cache_push','parsed_cache_index_begin','parsed_cache_index_step','parsed_cache_commit_indexed','retired_cleanup_step']) wrap(core.raw,n);
    const long = [], longDetails = []; new PerformanceObserver(list=>{for(const e of list.getEntries()) { if (e.startTime < (window.bench?.observeFrom ?? 0)) continue; long.push(e.duration); longDetails.push({ start:e.startTime, duration:e.duration }); }}).observe({entryTypes:['longtask']});
    window.bench = { core, blobs, store, loader, source, events, timings, long, longDetails, state:'ready', restore: async () => {
      WebAssembly.validate = () => false;
      const next = ${background} ? core : await loadCore(); WebAssembly.validate = validate;
      const nextBlobs = ${background} ? blobs : new PackedBlobStore(new IdbBlobStore()); nextBlobs.setCodec(next.codec);
      const nextLoader = ${background} ? loader : new SourceLoader({core:next, blobs:nextBlobs, store, net:new Net(), nowSec:()=>Date.now()/1000, onStatus:()=>{}, sourceExists:()=>true, onEpgUrls:()=>{}});
      await nextLoader.loadAllFromCache([source], true);
      window.bench.restored = { core: next, blobs: nextBlobs, store };
      return next.snapshot().counts;
    } };
  })()`;
  await evaluate(setup);
  if (process.env.TN_WORKER_ONCE) {
    await evaluate(`window.bench.loader.loadAllFromCache([window.bench.source], true)`);
    await evaluate(`window.bench.events.length=0; window.bench.long.length=0; window.bench.longDetails.length=0; for(const k of Object.keys(window.bench.timings)) delete window.bench.timings[k]`);
  }
  for (const phase of process.env.TN_CACHE_ONLY ? [] : process.env.TN_WORKER_ONCE ? ['update'] : background ? ['first'] : ['first', 'update']) {
    await evaluate(`if (window.__tnTimings) window.__tnTimings.length = 0`);
    if (phase === 'update' && process.env.TN_TRACE) await send('Tracing.start', { categories: 'toplevel,devtools.timeline,v8', transferMode: 'ReportEvents' });
    if (phase === 'update' && process.env.TN_PROFILE) { await send('Profiler.enable'); await send('Profiler.start'); }
    await evaluate(`window.bench.state='${phase}'; window.bench.started=performance.now(); void window.bench.loader.refresh(window.bench.source, true).then(r=>{window.bench.result=r;window.bench.state='done'}, e=>{window.bench.error=String(e);window.bench.state='error'}); null`);
    for (;;) {
      await wait(10000);
      const status = await evaluate(`({state:window.bench.state, elapsed:Math.round((performance.now()-window.bench.started)/1000), events:window.bench.events.map(x=>x.phase), timings:window.bench.timings, trace:window.__tnTimings, long:window.bench.long.length, longDetails:window.bench.longDetails.map(x=>({start:x.start-window.bench.started,duration:x.duration})), longest:Math.max(0,...window.bench.long), error:window.bench.error})`);
      console.log(phase, JSON.stringify(status));
      if (status.state === 'error') throw Error(status.error);
      if (status.state === 'done') {
        await wait(300);
        if (phase === 'update' && process.env.TN_PROFILE) {
          const reply = await send('Profiler.stop');
          const profile = reply.result.profile;
          const nodes = new Map(profile.nodes.map(node => [node.id, node]));
          const totals = new Map();
          for (let i = 0; i < profile.samples.length; i++) {
            const frame = nodes.get(profile.samples[i])?.callFrame;
            if (!frame) continue;
            const key = frame.functionName || '(sem nome)';
            totals.set(key, (totals.get(key) || 0) + profile.timeDeltas[i]);
          }
          console.log('cpu_functions', JSON.stringify([...totals].sort((a,b)=>b[1]-a[1]).slice(0,20).map(([name,us])=>({name,ms:us/1000}))));
        }
        if (phase === 'update' && process.env.TN_TRACE) {
          const done = new Promise(resolve => { traceDone = resolve; });
          await send('Tracing.end'); await done;
          const tasks = traceEvents.filter(e => (e.name === 'RunTask' || e.name === 'ThreadControllerImpl::RunTask') && e.dur >= 50000).sort((a, b) => b.dur - a.dur).slice(0, 10);
          console.log('trace_tasks', JSON.stringify(tasks.map(t => ({ ms: t.dur / 1000, children: traceEvents.filter(e => e.pid === t.pid && e.tid === t.tid && e.ts >= t.ts && e.ts + (e.dur || 0) <= t.ts + t.dur && e.dur > 1000).sort((a, b) => b.dur - a.dur).slice(0, 10).map(e => ({ name: e.name, ms: e.dur / 1000, fn: e.args?.data?.functionName, line: e.args?.data?.lineNumber })) }))));
          console.log('trace_long', JSON.stringify(traceEvents.filter(e => e.dur >= 50000).sort((a, b) => b.dur - a.dur).slice(0, 15).map(e => ({ name:e.name, ms:e.dur / 1000 }))));
        }
        if (phase === 'update' && assertLatency) {
          const observed = await evaluate(`({durations:window.bench.long, stages:window.__tnTimings.map(entry=>entry.stage), mainPushes:window.bench.timings.load_m3u_push?.count ?? 0, timings:window.bench.timings})`);
          if (fallback) {
            if (!observed.stages.includes('worker.fallback') || !observed.mainPushes) throw Error('Fallback não foi exercitado');
            const maxPush = await evaluate('window.bench.timings.load_m3u_push.max');
            if (maxPush > 30) throw Error(`Parser local ultrapassou 30 ms: ${maxPush.toFixed(1)} ms`);
          } else if (!observed.stages.includes('worker.refresh') || observed.stages.includes('worker.fallback') || observed.stages.includes('worker.restore_fallback') || observed.mainPushes) throw Error('Atualização não executou no Worker');
          const limit = fallback ? 30 : 50;
          const nativeStages = ['load_m3u_reserve_begin','load_m3u_reserve_step','load_m3u_push','load_m3u_prepare','source_diff_begin','source_diff_step','parsed_cache_push','parsed_cache_index_begin','parsed_cache_index_step','parsed_cache_commit_indexed','retired_cleanup_step'];
          for (const name of nativeStages) if (observed.timings[name]?.max > limit) throw Error(`${name} ultrapassou ${limit} ms: ${observed.timings[name].max.toFixed(1)} ms`);
          const durations = observed.durations;
          if (durations.length) throw Error(`Atualização bloqueou a thread: ${durations.length} tarefas longas, máxima ${Math.max(...durations).toFixed(1)} ms`);
        }
        break;
      }
      if (status.elapsed > 900) throw Error('Tempo esgotado');
    }
    if (phase === 'first') await evaluate(`window.bench.loader.parsedWrites.get('benchmark') || Promise.resolve()`);
    await evaluate(`window.bench.events.length=0; window.bench.long.length=0; window.bench.longDetails.length=0; for(const k of Object.keys(window.bench.timings)) delete window.bench.timings[k]`);
  }
  if (background) {
    // Prepara notas persistidas antes do boot observado, como numa instalação já usada.
    await evaluate(`(async () => {
      const {ImdbManager} = await import('/src/core/imdb.ts');
      const {core, blobs, store} = window.bench;
      const seen = Array.from({length: 100000}, (_, i) => ['m', 'anterior|' + i]);
      core.raw.imdb_set_state(JSON.stringify({records:[], seen, tmdb:[]}));
      await new ImdbManager({core, blobs, store, net:{}, nowSec:()=>1797206400, localDir:()=>''}).persist();
    })()`);
    // Reinicia a página para simular boot real e não manter duas gerações na memória.
    await send('Page.reload');
    await wait(3000);
    await evaluate(setup);
    // A geração e a primeira gravação são preparação; o trecho observado começa na restauração.
    await evaluate(`(async () => {
      const lines = ['<tv>'];
      for (let i = 0; i < 3000; i++) {
        lines.push('<channel id="c' + i + '"><display-name>Item ' + i + '</display-name></channel>');
        for (let j = 0; j < 4; j++) lines.push('<programme channel="c' + i + '" start="20261214000000 +0000" stop="20261215000000 +0000"><title>Programa ' + j + '</title></programme>');
      }
      lines.push('</tv>');
      window.bench.epgBytes = new TextEncoder().encode(lines.join(''));
      window.bench.ratingBytes = ${JSON.stringify(fakeRatings)}.map(x => Uint8Array.from(atob(x), c => c.charCodeAt(0)));
      await new Promise(resolve => setTimeout(resolve, 50));
      window.bench.observeFrom = performance.now();
      window.bench.long.length = 0; window.bench.longDetails.length = 0;
    })()`);
    const restored = await evaluate(`window.bench.restore()`);
    const result = await evaluate(`(async () => {
      const {core, blobs, store} = window.bench.restored;
      const {ImdbManager} = await import('/src/core/imdb.ts');
      const {EpgManager} = await import('/src/core/epg.ts');
      const {TmdbManager} = await import('/src/core/tmdb.ts');
      const ratings = window.bench.ratingBytes; let request = 0;
      const net = { dev:false, open:async () => new Response(ratings[request++ % 3], {status:200}), fetchBytes:async () => window.bench.epgBytes, fetchStream:async (_url, o, onChunk) => { o.onResponse?.({ status:200, ok:true, headers:{ get:() => null } }); await onChunk(window.bench.epgBytes); return window.bench.epgBytes.length; } };
      const imdb = new ImdbManager({core, blobs, store, net, nowSec:()=>1797206400, localDir:()=>''});
      const epg = new EpgManager({core, blobs, store, net, nowSec:()=>1797206400, isPlaying:()=>false, onUserDataChanged:()=>{}, useWorker:false});
      const list = await epg.addSource('Teste', 'http://example.invalid/epg', false);
      // A restauração de notas acontece no boot, antes do casamento de novos títulos.
      await imdb.restore();
      await imdb.run({redo:false, full:true, ratings:false});
      if (imdb.state.error) throw Error(imdb.state.error);
      const { restoreImdbBytes } = await import('/src/core/imdb.ts');
      const legacy = new TextEncoder().encode(JSON.stringify({records:[],seen:[['m','sintetico|0']],tmdb:[]}));
      let legacyPages = 0;
      const legacyRaw = { imdb_import_begin:()=>{}, imdb_import_page:()=>{ legacyPages++; }, imdb_rating_count:()=>0 };
      await restoreImdbBytes(legacyRaw, legacy);
      if (legacyPages !== 1) throw Error('restauração legada não executou no Worker');
      const tmdb = new TmdbManager({core, blobs, store, net, imdb, nowSec:()=>1797206400});
      await tmdb.queueItemsSliced(true);
      await epg.refreshSource(list[0].id);
      await new Promise(resolve=>setTimeout(resolve,100));
      return {durations:window.bench.long, details:window.bench.longDetails, trace:window.__tnTimings};
    })()`);
    console.log('background', JSON.stringify({counts:restored, long:result.durations.length, longest:Math.max(0,...result.durations), details:result.details, trace:result.trace}));
    if (result.durations.length) throw Error('Boot e tarefas de fundo bloquearam a interface');
    for (const name of ['background.imdb.queue.step', 'background.imdb.job.step', 'background.imdb.resolve.step', 'background.imdb.merge.step', 'background.imdb.serialize.step', 'background.imdb.restore.step', 'background.imdb.legacy.step', 'background.tmdb.queue.step', 'background.epg.parse', 'background.epg.rematch.step']) {
      const item = result.trace.find(entry => entry.stage === name);
      if (!item || item.maxMs >= 50) throw Error('Etapa ausente ou acima do limite: ' + name);
    }
  }
  if (!synthetic) {
    if (!process.env.TN_CACHE_ONLY) await evaluate(`window.bench.loader.parsedWrites.get('benchmark') || Promise.resolve()`);
    const restored = await evaluate(`(async () => { const start=performance.now(); const counts=await window.bench.restore(); return { ms:performance.now()-start, counts, long:window.bench.long.length, longest:Math.max(0,...window.bench.long) }; })()`);
    console.log('cache', JSON.stringify(restored));
  }
} finally { ws?.close(); chrome.kill(); await server.close(); }
