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
  const src = { id:'bench', name:'Synthetic', kind:${realPath && process.env.BENCH_REFRESH === '1' ? "'m3u_url'" : "'m3u_file'"}, url:${realPath && process.env.BENCH_REFRESH === '1' ? `'http://127.0.0.1:${playlistServer.address().port}/playlist.m3u'` : "'synthetic.m3u'"}, username:null, secret_ref:null, user_agent:null, refresh_hours:12 };
  localStorage.setItem('tarsio:sources', JSON.stringify({v:1,data:[src]}));
  localStorage.setItem('tarsio:fetched', JSON.stringify({v:1,data:{bench:Math.floor(Date.now()/1000)}}));
  localStorage.setItem('tarsio:source_attempts', JSON.stringify({v:1,data:{}}));
  const rows=['#EXTM3U'];
  for(let i=0;i<3032;i++) rows.push('#EXTINF:-1 group-title="LIVE",Channel '+i+'\\nhttp://example.invalid/live/u/p/'+i+'.ts');
  for(let i=0;i<31449;i++) rows.push('#EXTINF:-1 group-title="FILMES | CAT '+(i%20)+'",Movie '+i+' (2020)\\nhttp://example.invalid/movie/u/p/'+i+'.mp4');
  for(let i=0;i<6917;i++) rows.push('#EXTINF:-1 group-title="SÉRIES | CAT '+(i%20)+'",Series '+i+' S01E01\\nhttp://example.invalid/series/u/p/'+i+'.mkv');
  const bytes=${realPath ? `new Uint8Array(await (await fetch('http://127.0.0.1:${playlistServer.address().port}/')).arrayBuffer())` : `new TextEncoder().encode(rows.join('\\n')+'\\n')`};
  const db=await new Promise((resolve,reject)=>{const r=indexedDB.open('tarsio',1);r.onupgradeneeded=()=>r.result.createObjectStore('blobs');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});
  const seed=${process.env.BENCH_BLOB === '1' ? "new Blob([bytes])" : "bytes.buffer"};
  await new Promise((resolve,reject)=>{const t=db.transaction('blobs','readwrite');const store=t.objectStore('blobs');store.clear();store.put(seed,'upload:bench');t.oncomplete=resolve;t.onerror=()=>reject(t.error)});db.close();
})()`);
await send('Page.addScriptToEvaluateOnNewDocument', { source: `WebAssembly.validate = () => false;` });
await send('Emulation.setCPUThrottlingRate', { rate: 6 });
await send('Page.navigate', { url });
for(let i=0;i<480;i++) {
  await new Promise(r=>setTimeout(r,500));
  if(await evaljs(`!!window.__tarsio && !document.querySelector('.boot-overlay:not(.finished)') && !!document.querySelector('.pcard') && (window.__bootSummary?.() || []).some(x=>x.stage==='cache e índices')`)) break;
  if(i===479) throw Error('Inicialização não terminou');
}
await new Promise(r=>setTimeout(r,3000));
const result = await evaljs(`(async () => {
 const app=window.__tarsio;
 const sleep=ms=>new Promise(r=>setTimeout(r,ms));
 const key=(name)=>new Promise(resolve=>{let start=performance.now(); window.dispatchEvent(new KeyboardEvent('keydown',{key:name,keyCode:39,which:39,bubbles:true}));requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(performance.now()-start)))});
 const sample=async(name,n)=>{const a=[];for(let i=0;i<n;i++){a.push(await key(name));await sleep(50)}return a};
 const open=async(route,selector)=>{const start=performance.now();app.go(route);while(!document.querySelector(selector)){if(performance.now()-start>15000)throw Error('Tela '+route+' não pronta');await sleep(20)};await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));return performance.now()-start};
 const initial = {counts:app.snap().counts, wasm:performance.getEntriesByType('resource').filter(x=>x.name.includes('wasm_bg')).map(x=>x.name)};
 const before=document.querySelector('.hero-title')?.textContent;
 const home=await sample('ArrowRight',8);await sleep(250);
 const after=document.querySelector('.hero-title')?.textContent;
 const movies=await open('movies','.screen.compact-menu:not(.navigation-exit) .poster .pc-cap');
 const grid=await sample('ArrowRight',4);
 const series=await open('series','.screen.compact-menu:not(.navigation-exit) .poster .pc-cap');
 const live=await open('live','.screen-live:not(.navigation-exit) .row .name');
 return {initial,home,hero:{before,after},movies,grid,series,live};
})()`);
console.log(JSON.stringify(result));
ws.close();
await fetch(cdp + '/json/close/' + tab.id);
playlistServer?.close();
