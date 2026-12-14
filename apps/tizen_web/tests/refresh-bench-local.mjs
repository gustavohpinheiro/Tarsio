// Medição local: não registra a playlist nem seus endereços internos.
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const server = await createServer({ configFile: false, define: { __TN_TEST__: 'null' }, server: { host: '127.0.0.1', port: 5197, strictPort: true } });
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
  let id = 0; const pending = new Map();
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
  const send = (method, params = {}) => new Promise(resolve => { const n = ++id; pending.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async expression => { const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.error || r.result.exceptionDetails) throw Error(JSON.stringify(r.error || r.result.exceptionDetails)); return r.result.result.value; };
  await send('Page.enable');
  await send('Emulation.setCPUThrottlingRate', { rate: 6 });
  await send('Page.navigate', { url: 'http://127.0.0.1:5197/' });
  await wait(3000);
  await evaluate(`(async () => {
    const validate = WebAssembly.validate; WebAssembly.validate = () => false;
    const { loadCore } = await import('/src/core/wasm.ts');
    const { SourceLoader } = await import('/src/core/sources.ts');
    const { PackedBlobStore } = await import('/src/core/blobs.ts');
    const { IdbBlobStore, MemoryKV, Store } = await import('/src/core/storage.ts');
    const { Net } = await import('/src/core/net.ts');
    const core = await loadCore(); WebAssembly.validate = validate;
    const blobs = new PackedBlobStore(new IdbBlobStore()); blobs.setCodec(core.codec);
    const store = new Store(new MemoryKV());
    const source = { id:'benchmark', name:'Teste', kind:'m3u_url', url:'http://127.0.0.1:8765/playlist.m3u', username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const events = []; const loader = new SourceLoader({core, blobs, store, net:new Net(), nowSec:()=>Date.now()/1000, onStatus:e=>events.push({phase:e.phase, at:performance.now()}), sourceExists:()=>true, onEpgUrls:()=>{}});
    const timings = {}; const wrap = (obj, name) => { const fn = obj[name]; if (!fn) return; obj[name] = function(...args) { const start = performance.now(); try { const result = fn.apply(this,args); if (result && typeof result.then === 'function') return result.finally(()=>{ const x=timings[name] ||= {count:0,total:0,max:0}; const d=performance.now()-start; x.count++; x.total+=d; x.max=Math.max(x.max,d); }); return result; } finally { if (!(fn.constructor.name === 'AsyncFunction')) { const x=timings[name] ||= {count:0,total:0,max:0}; const d=performance.now()-start; x.count++; x.total+=d; x.max=Math.max(x.max,d); } } }; };
    for (const n of ['prepareWithConfirmation','diffStaging','prepareNews','invalidateParsed','commitPreparedM3u']) wrap(loader,n);
    for (const n of ['load_m3u_push','load_m3u_prepare','source_diff_begin','source_diff_step','parsed_cache_index_begin','parsed_cache_index_step','parsed_cache_commit_indexed','retired_cleanup_step']) wrap(core.raw,n);
    const long = []; new PerformanceObserver(list=>{for(const e of list.getEntries()) long.push(e.duration)}).observe({entryTypes:['longtask']});
    window.bench = { loader, source, events, timings, long, state:'ready', restore: async () => {
      WebAssembly.validate = () => false;
      const next = await loadCore(); WebAssembly.validate = validate;
      const nextBlobs = new PackedBlobStore(new IdbBlobStore()); nextBlobs.setCodec(next.codec);
      const nextLoader = new SourceLoader({core:next, blobs:nextBlobs, store, net:new Net(), nowSec:()=>Date.now()/1000, onStatus:()=>{}, sourceExists:()=>true, onEpgUrls:()=>{}});
      await nextLoader.loadAllFromCache([source], true);
      return next.snapshot().counts;
    } };
  })()`);
  for (const phase of process.env.TN_CACHE_ONLY ? [] : ['first', 'update']) {
    await evaluate(`window.bench.state='${phase}'; window.bench.started=performance.now(); void window.bench.loader.refresh(window.bench.source, true).then(r=>{window.bench.result=r;window.bench.state='done'}, e=>{window.bench.error=String(e);window.bench.state='error'}); null`);
    for (;;) {
      await wait(10000);
      const status = await evaluate(`({state:window.bench.state, elapsed:Math.round((performance.now()-window.bench.started)/1000), events:window.bench.events.map(x=>x.phase), timings:window.bench.timings, long:window.bench.long.length, longest:Math.max(0,...window.bench.long), error:window.bench.error})`);
      console.log(phase, JSON.stringify(status));
      if (status.state === 'error') throw Error(status.error);
      if (status.state === 'done') break;
      if (status.elapsed > 900) throw Error('Tempo esgotado');
    }
    if (phase === 'first') await evaluate(`window.bench.loader.parsedWrites.get('benchmark') || Promise.resolve()`);
    await evaluate(`window.bench.events.length=0; window.bench.long.length=0; for(const k of Object.keys(window.bench.timings)) delete window.bench.timings[k]`);
  }
  if (!process.env.TN_CACHE_ONLY) await evaluate(`window.bench.loader.parsedWrites.get('benchmark') || Promise.resolve()`);
  const restored = await evaluate(`(async () => { const start=performance.now(); const counts=await window.bench.restore(); return { ms:performance.now()-start, counts, long:window.bench.long.length, longest:Math.max(0,...window.bench.long) }; })()`);
  console.log('cache', JSON.stringify(restored));
} finally { ws?.close(); chrome.kill(); await server.close(); }
