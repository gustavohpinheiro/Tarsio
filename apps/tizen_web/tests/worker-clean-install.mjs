// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Instalação limpa real: IndexedDB vazio, importação pelo Worker e reabertura.
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const playlist = '#EXTM3U\n' + Array.from({length: 40}, (_, i) => `#EXTINF:-1 group-title="Séries",Série ${i} S01E01\nhttp://example.invalid/series/u/p/${i}.mp4\n`).join('');
let workerPatched=0;
const server = await createServer({configFile:false,define:{__TN_TEST__:JSON.stringify({}),__TN_TMDB_KEY__:JSON.stringify('')},plugins:[{name:'worker-install-test',enforce:'pre',transform(code,id){if(id.includes('/src/core/core-worker.ts')){workerPatched++;return "for(const n of ['arrayBuffer','text','stream'])Object.defineProperty(Blob.prototype,n,{value:undefined,configurable:true});Object.defineProperty(Response.prototype,'body',{get(){return null},configurable:true});\n"+code;}},configureServer(s){s.middlewares.use('/__worker-test',(_req,res)=>{res.setHeader('Content-Type','text/html');res.end('<!doctype html><title>Worker test</title>');});s.middlewares.use('/__playlist',(_req,res)=>{res.setHeader('Content-Type','audio/x-mpegurl');res.end(playlist);});}}],server:{host:'127.0.0.1',port:5199,strictPort:true}});
await server.listen();
const profile = mkdtempSync(join(tmpdir(),'tarsio-install-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe',['--headless=new','--disable-gpu','--remote-debugging-port=0','--user-data-dir='+profile,'about:blank'],{stdio:'ignore'});
let ws;
try {
  let port;for(let i=0;i<100;i++){try{port=Number(readFileSync(join(profile,'DevToolsActivePort'),'utf8').split('\n')[0]);break;}catch{await wait(200);}}
  if(!port)throw Error('Chrome indisponível');
  const tabs=await(await fetch(`http://127.0.0.1:${port}/json`)).json();ws=new WebSocket(tabs[0].webSocketDebuggerUrl);await new Promise((resolve,reject)=>{ws.onopen=resolve;ws.onerror=reject;});
  let id=0;const pending=new Map();ws.onmessage=e=>{const m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){pending.get(m.id)(m);pending.delete(m.id);}};
  const send=(method,params={})=>new Promise(resolve=>{const n=++id;pending.set(n,resolve);ws.send(JSON.stringify({id:n,method,params}));});
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});if(r.error||r.result.exceptionDetails)throw Error(JSON.stringify(r.error||r.result.exceptionDetails));return r.result.result.value;};
  await send('Page.enable');await send('Page.navigate',{url:'http://127.0.0.1:5199/__worker-test'});await wait(1000);
  const result=await evaluate(`(async()=>{
    const {loadCore}=await import('/src/core/wasm.ts');
    const {SourceLoader}=await import('/src/core/sources.ts');
    const {PackedBlobStore}=await import('/src/core/blobs.ts');
    const {IdbBlobStore,MemoryKV,Store}=await import('/src/core/storage.ts');
    const {Net}=await import('/src/core/net.ts');
    // Chrome 69 não possui Blob.prototype.arrayBuffer.
    for (const name of ['arrayBuffer','text','stream']) Object.defineProperty(Blob.prototype,name,{value:undefined,configurable:true});
    window.__workerCalls=[];window.__prepared=0;window.__earlyPublished=false;const OriginalWorker=window.Worker;
    window.Worker=class extends OriginalWorker {
      constructor(url, options) { super(url,options);this.core=String(url).includes('core-worker');if(this.core)this.addEventListener('message',event=>{if(event.data?.type==='catalog_prepared')window.__prepared++;}); }
      postMessage(message,...args) { if(this.core&&message.method)window.__workerCalls.push(message.method);return super.postMessage(message,...args); }
    };
    const source={id:'instalacao',name:'Teste',kind:'m3u_url',url:'http://127.0.0.1:5199/__playlist',username:null,secret_ref:null,user_agent:null,refresh_hours:null};
    const store=new Store(new MemoryKV());store.save('sources',[source]);store.save('fetched',{instalacao:50});
    const status=[];
    const make=async()=>{const core=await loadCore(true);core.dispatch({type:'sources_loaded',sources:store.load('sources',[])});const blobs=new PackedBlobStore(new IdbBlobStore());blobs.setCodec(core.codec);const loader=new SourceLoader({core,blobs,store,net:new Net(),nowSec:()=>100,onDetailsReady:()=>{if(core.page('series','',0,1).total)window.__earlyPublished=true;},onStatus:e=>{status.push(e);if(e.phase==='done'){const f=store.load('fetched',{});f[e.sourceId]=100;store.save('fetched',f);}},sourceExists:()=>true,onEpgUrls:()=>{},backgroundCore:true,backgroundTestLegacy:true});return {core,blobs,loader};};
    const a=await make(); await a.loader.loadAllFromCache([source],true);
    if(a.core.page('series','',0,2).total!==0)throw Error('IndexedDB inicial não estava vazio');
    if(store.load('fetched',{}).instalacao!==undefined)throw Error('Sucesso antigo sem cache não foi descartado');
    let refreshError=null;try{await a.loader.refresh(source,true);}catch(e){refreshError=String(e);}
    const first=a.core.page('series','',0,2).total; const early=window.__earlyPublished; const prepared=window.__prepared;
    const keys=await a.blobs.listKeys('parsed:');
    const pointer=await a.blobs.get('parsed-generation:instalacao');
    const b=await make();await b.loader.loadAllFromCache([source],true);
    const workerCalls=window.__workerCalls.slice();
    const bad={...source,id:'falha'}; store.save('sources',[source,bad]);
    const get=a.blobs.get.bind(a.blobs);
    a.blobs.get=async key=>{if(key==='parsed-generation:falha')throw Error('falha simulada');return get(key);};
    let failure='';try{await a.loader.refresh(bad,true);}catch(e){failure=String(e);}
    const marked=store.load('fetched',{}).falha;
    const failedStatus=status.filter(e=>e.sourceId==='falha');
    a.blobs.get=get;
    await a.loader.refresh(bad,true);
    return {first,reopened:b.core.page('series','',0,2).total,prepared,early,refreshError,status,keys,pointer:pointer&&new TextDecoder().decode(pointer),workerCalls,failure,marked,failedStatus,retried:a.core.page('series','',0,2).total};
  })()`);
  console.log(JSON.stringify(result));
  if(!workerPatched)throw Error('Simulação de Blob legado não entrou no Worker');
  if(!result.prepared || !result.early || result.refreshError || result.first!==40 || result.reopened!==40 || !result.pointer || !result.workerCalls.includes('refresh'))throw Error('Catálogo não foi publicado e restaurado pelo Worker');
  if(!result.failure.includes('cache_adocao_falhou') || result.marked!==undefined || result.failedStatus.some(e=>e.phase==='done') || !result.failedStatus.some(e=>e.phase==='error'&&e.message==='cache_adocao_falhou') || result.retried!==80)throw Error('Falha de adoção não preservou erro e tentativa');
} finally {ws?.close();chrome.kill();await server.close();try{rmSync(profile,{recursive:true,force:true});}catch{}}
