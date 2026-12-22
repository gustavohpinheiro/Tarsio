// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Medição do núcleo em Worker; requer upload:bench pré-carregado em perfil descartável.
import { createReadStream } from 'node:fs';
import { createServer } from 'node:http';
const base = process.argv[2] || 'http://127.0.0.1:5178/';
if (!['127.0.0.1','localhost'].includes(new URL(base).hostname)) throw Error('Use origem local descartável');
const cdp = `http://127.0.0.1:${process.env.BENCH_CDP_PORT || '9333'}`;
const tab = await (await fetch(cdp+'/json/new?about:blank',{method:'PUT'})).json();
const ws = new WebSocket(tab.webSocketDebuggerUrl); await new Promise(r=>ws.onopen=r);
let seq=0;const pending=new Map();ws.onmessage=e=>{const m=JSON.parse(e.data);if(m.id){pending.get(m.id)?.(m);pending.delete(m.id)}};
const send=(method,params={})=>new Promise(resolve=>{const id=++seq;pending.set(id,resolve);ws.send(JSON.stringify({id,method,params}))});
const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.result?.exceptionDetails)throw Error(JSON.stringify(r.result.exceptionDetails));return r.result?.result?.value};
await send('Page.navigate',{url:new URL('/icon.png',base).href});await new Promise(r=>setTimeout(r,2000));
let server;
if (process.env.BENCH_PLAYLIST) {
  server=createServer((_req,res)=>{res.setHeader('Access-Control-Allow-Origin',new URL(base).origin);createReadStream(process.env.BENCH_PLAYLIST).on('error',()=>{res.statusCode=500;res.end()}).pipe(res)});
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  await evaluate(`(async()=>{const bytes=await(await fetch('http://127.0.0.1:${server.address().port}/')).arrayBuffer();const db=await new Promise((resolve,reject)=>{const r=indexedDB.open('tarsio',1);r.onupgradeneeded=()=>r.result.createObjectStore('blobs');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});await new Promise((resolve,reject)=>{const tx=db.transaction('blobs','readwrite');tx.objectStore('blobs').put(bytes,'upload:bench');tx.oncomplete=resolve;tx.onerror=()=>reject(tx.error)});db.close()})()`);
}
for (const rate of [1,6]) {
  await send('Emulation.setCPUThrottlingRate',{rate});
  const ok=await evaluate(`new Promise((resolve,reject)=>{const r=indexedDB.open('tarsio',1);r.onsuccess=()=>{const db=r.result;const tx=db.transaction('blobs','readwrite'),s=tx.objectStore('blobs');const upload=s.get('upload:bench');let exists=false;upload.onsuccess=()=>{exists=!!upload.result};const c=s.openCursor(IDBKeyRange.bound('parsed:bench:', 'parsed:bench:\\uffff'));c.onsuccess=()=>{const cursor=c.result;if(cursor){cursor.delete();cursor.continue()}};tx.oncomplete=()=>{db.close();resolve(exists)};tx.onerror=()=>reject(tx.error)};r.onerror=()=>reject(r.error)})`);
  if(!ok) throw Error('upload:bench ausente no perfil');
  for(const run of [1,2]) {
    const result=await evaluate(`new Promise((resolve,reject)=>{const tasks=[];const observer=new PerformanceObserver(l=>tasks.push(...l.getEntries().map(e=>e.duration)));observer.observe({entryTypes:['longtask']});const started=performance.now();const worker=new Worker('/src/core/core-worker.ts',{type:'module'});let request=0;const pending=new Map();const call=(method,args=[])=>new Promise((yes,no)=>{const id=++request;pending.set(id,{yes,no});worker.postMessage({type:'call',id,method,args})});worker.onmessage=e=>{const m=e.data;if(m.type==='progress')return;const p=pending.get(m.id);if(!p)return;pending.delete(m.id);if(m.type==='failure')p.no(Error(m.message));else p.yes(m.value)};worker.onerror=e=>reject(Error(e.message));(async()=>{await call('initialize');const initialized=performance.now();const source={id:'bench',name:'Benchmark',kind:'m3u_file',url:'synthetic.m3u',username:null,secret_ref:null,user_agent:null,refresh_hours:12};const snapshot=await call('restore',[{sources:[source]}]);const ready=performance.now();const page=await call('query',['page','vod','',0,5]);const pageReady=performance.now();await call('mutateUser',['toggle_favorite',page.items[0].id]);const favorites=await call('query',['favorites',5]);if(${run}===1)await call('persist');const finished=performance.now();worker.terminate();observer.disconnect();resolve({initialized:initialized-started,ready:ready-started,persist:finished-pageReady,pageMs:pageReady-ready,counts:snapshot.counts,pageItems:page.items.length,favoriteCount:favorites.length,longTasks:tasks.length,maxLongTask:Math.max(0,...tasks)})})().catch(e=>{worker.terminate();observer.disconnect();reject(e)})})`);
    console.log(JSON.stringify({rate,run,...result}));
  }
}
ws.close();await fetch(cdp+'/json/close/'+tab.id);
server?.close();
