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
let seq = 0; const pending = new Map();
ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id) { pending.get(m.id)?.(m); pending.delete(m.id); } };
const send = (method, params = {}) => new Promise(resolve => { const id = ++seq; pending.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const evaljs = async expression => { const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }); if (r.result?.exceptionDetails) throw Error(JSON.stringify(r.result.exceptionDetails)); return r.result?.result?.value; };
await send('Page.enable');
await send('Page.navigate', { url });
await new Promise(r => setTimeout(r, 5000));
const realPath = process.env.BENCH_PLAYLIST;
let playlistServer;
if (realPath) {
  playlistServer = createServer((req, res) => {
    res.setHeader('Access-Control-Allow-Origin', new URL(url).origin);
    createReadStream(realPath).on('error', () => { res.statusCode = 500; res.end(); }).pipe(res);
  });
  await new Promise(resolve => playlistServer.listen(0, '127.0.0.1', resolve));
}
await evaljs(`(async () => {
  const src = { id:'bench', name:'Synthetic', kind:'m3u_file', url:'synthetic.m3u', username:null, secret_ref:null, user_agent:null, refresh_hours:12 };
  localStorage.setItem('tn:sources', JSON.stringify({v:1,data:[src]}));
  const rows=['#EXTM3U'];
  for(let i=0;i<3032;i++) rows.push('#EXTINF:-1 group-title="LIVE",Channel '+i+'\\nhttp://example.invalid/live/u/p/'+i+'.ts');
  for(let i=0;i<31449;i++) rows.push('#EXTINF:-1 group-title="FILMES | CAT '+(i%20)+'",Movie '+i+' (2020)\\nhttp://example.invalid/movie/u/p/'+i+'.mp4');
  for(let i=0;i<6917;i++) rows.push('#EXTINF:-1 group-title="SÉRIES | CAT '+(i%20)+'",Series '+i+' S01E01\\nhttp://example.invalid/series/u/p/'+i+'.mkv');
  const bytes=${realPath ? `new Uint8Array(await (await fetch('http://127.0.0.1:${playlistServer.address().port}/')).arrayBuffer())` : `new TextEncoder().encode(rows.join('\\n')+'\\n')`};
  const db=await new Promise((resolve,reject)=>{const r=indexedDB.open('tarsio',1);r.onupgradeneeded=()=>r.result.createObjectStore('blobs');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});
  const seed=${process.env.BENCH_BLOB === '1' ? "new Blob([bytes])" : "bytes.buffer"};
  await new Promise((resolve,reject)=>{const t=db.transaction('blobs','readwrite');const store=t.objectStore('blobs');store.clear();store.put(seed,'upload:bench');t.oncomplete=resolve;t.onerror=()=>reject(t.error)});db.close();
})()`);
await send('Page.addScriptToEvaluateOnNewDocument', { source: `window.__longTasks=[]; new PerformanceObserver(l=>window.__longTasks.push(...l.getEntries().map(e=>({start:e.startTime,duration:e.duration})))).observe({entryTypes:['longtask']});` });
await send('Emulation.setCPUThrottlingRate', { rate: 6 });
await send('Profiler.enable');
await send('Performance.enable');
for (let run=1;run<=2;run++) {
  if (process.env.BENCH_TRACE === '1') {
    await send('Tracing.start', { categories: 'devtools.timeline,v8.execute,disabled-by-default-devtools.timeline.stack', transferMode: 'ReturnAsStream' });
  }
  await send('Profiler.start');
  await send('Page.navigate', {url});
  let summary=[]; let manifest=false; let movieOpen=null; let movieDataAt=null;
  for(let i=0;i<1440;i++) {
    await new Promise(r=>setTimeout(r,250));
    summary=await evaljs(`window.__bootSummary ? window.__bootSummary() : []`) || [];
    if (!movieOpen && summary.some(x=>x.stage==='primeiro desenho')) {
      movieOpen=await evaljs(`new Promise(resolve=>{const app=window.__tarsio;if(!app || document.querySelector('.boot-overlay:not(.finished)'))return resolve(null);const started=performance.now();const home={at:started,screen:app.snap().screen,focusable:!!document.querySelector('.focusable')};app.go('movies');requestAnimationFrame(()=>resolve({home,elapsed:performance.now()-started,screen:app.snap().screen}))})`);
    }
    if (movieOpen && movieDataAt === null) movieDataAt=await evaljs(`window.__tarsio?.snap()?.screen === 'movies' && !document.querySelector('.boot-overlay:not(.finished)') && document.querySelector('.poster .pc-cap') ? performance.now() : null`);
    if (i % 4 === 0) manifest=await evaljs(`new Promise(resolve=>{const r=indexedDB.open('tarsio',1);r.onsuccess=()=>{const d=r.result;const q=d.transaction('blobs').objectStore('blobs').get('parsed:bench:manifest');q.onsuccess=()=>{resolve(!!q.result);d.close()};q.onerror=()=>resolve(false)};r.onerror=()=>resolve(false)})`);
    if (summary.some(x=>x.stage==='cache e índices') && manifest && movieDataAt !== null) break;
  }
  if (!manifest || !summary.some(x=>x.stage==='cache e índices') || movieDataAt === null) throw Error('O cache ou o primeiro cartão não ficou pronto no prazo');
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
  console.log(JSON.stringify({run,summary,counts,manifest,partCount,movieOpen,movieDataAt,longTasks:tasks.length,maxLongTask:Math.max(0,...tasks.map(task => task.duration))}));
}
ws.close();
await fetch(cdp + '/json/close/' + tab.id);
playlistServer?.close();
