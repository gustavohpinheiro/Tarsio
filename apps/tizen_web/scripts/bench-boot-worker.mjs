// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Compara um protótipo que restaura o cache dentro de um Worker com wasm legado.
const base = process.argv[2] || 'http://127.0.0.1:5178/';
if (!['127.0.0.1', 'localhost'].includes(new URL(base).hostname)) throw Error('Use origem local');
const cdp = `http://127.0.0.1:${process.env.BENCH_CDP_PORT || '9333'}`;
const tab = await (await fetch(cdp + '/json/new?about:blank', { method: 'PUT' })).json();
const ws = new WebSocket(tab.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
let seq=0; const pending=new Map(); let workerThrottled=false; let workerThrottleError=null; let workerAttached=false;
const send=(method,params={},sessionId)=>new Promise(resolve=>{const id=++seq;pending.set(id,resolve);ws.send(JSON.stringify({id,method,params,...(sessionId ? {sessionId} : {})}))});
ws.onmessage=async e=>{const m=JSON.parse(e.data);if(m.id){pending.get(m.id)?.(m);pending.delete(m.id)} else if(m.method==='Target.attachedToTarget') { workerAttached=true; const session=m.params.sessionId; const r=await send('Emulation.setCPUThrottlingRate',{rate:6},session); workerThrottled=!r.error; workerThrottleError=r.error || null; await send('Runtime.runIfWaitingForDebugger',{},session); }};
await send('Emulation.setCPUThrottlingRate',{rate:6});
await send('Page.navigate',{url:new URL('/icon.png',base).href});
await new Promise(r=>setTimeout(r,2000));
const attached=await send('Target.setAutoAttach',{autoAttach:true,waitForDebuggerOnStart:true,flatten:true});
if (attached.error) throw Error(JSON.stringify(attached.error));
const result=await send('Runtime.evaluate',{expression:`new Promise((resolve,reject)=>{const worker=new Worker('/scripts/boot-worker-bench.ts',{type:'module'});const timer=setTimeout(()=>{worker.terminate();reject(Error('tempo esgotado'))},180000);worker.onmessage=e=>{clearTimeout(timer);worker.terminate();resolve(e.data)};worker.onerror=e=>{clearTimeout(timer);worker.terminate();reject(Error(e.message))};worker.postMessage(0)})`,returnByValue:true,awaitPromise:true});
console.log(JSON.stringify({workerAttached,workerThrottled,workerThrottleError,result:result.result})); ws.close(); await fetch(cdp+'/json/close/'+tab.id);

