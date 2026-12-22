// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Benchmark manual no Chrome: não imprime nomes, conteúdo ou endereços dos itens.
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(process.argv[2] || '.');
const profile = process.env.TN_BENCH_PROFILE;
if (!profile) throw Error('TN_BENCH_PROFILE deve apontar para um perfil com cache preenchido');
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const server = await createServer({ root, configFile: false, define: { __TN_TEST__: 'null', __TN_TMDB_KEY__: '""' }, server: { host:'127.0.0.1', port:5197, strictPort:true } });
await server.listen();
rmSync(join(profile, 'DevToolsActivePort'), { force: true });
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe', ['--headless=new','--disable-gpu','--remote-debugging-port=0','--user-data-dir=' + profile,'about:blank'], { stdio:'ignore' });
let ws;
try {
  let port;
  for (let i=0; i<100; i++) { try { port=Number(readFileSync(join(profile,'DevToolsActivePort'),'utf8').split('\n')[0]); break; } catch { await wait(200); } }
  if (!port) throw Error('Chrome indisponível');
  const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws = new WebSocket(pages[0].webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen=resolve; ws.onerror=reject; });
  let id=0; const pending=new Map();
  ws.onmessage=e=>{const m=JSON.parse(e.data); if(m.id && pending.has(m.id)){pending.get(m.id)(m); pending.delete(m.id);}};
  const send=(method,params={})=>new Promise(resolve=>{const n=++id; pending.set(n,resolve); ws.send(JSON.stringify({id:n,method,params}));});
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true}); if(r.error || r.result.exceptionDetails) throw Error('Falha no cenário de navegação'); return r.result.result.value;};
  await send('Page.enable');
  await send('Emulation.setCPUThrottlingRate',{rate:6});
  await send('Page.addScriptToEvaluateOnNewDocument',{source:`WebAssembly.validate=()=>false; localStorage.setItem('tarsio:sources',JSON.stringify({v:1,data:[{id:'benchmark',name:'Teste',kind:'m3u_url',url:'http://127.0.0.1:8765/playlist.m3u',username:null,secret_ref:null,user_agent:null,refresh_hours:8760}]})); localStorage.setItem('tarsio:fetched',JSON.stringify({v:1,data:{benchmark:Math.floor(Date.now()/1000)}}));`});
  await send('Page.navigate',{url:'http://127.0.0.1:5197/'});
  const deadline=Date.now()+240000;
  while(Date.now()<deadline) { if(await evaluate(`!!window.__tarsio && !window.__tarsio.isBootLoading()`)) break; await wait(500); }
  const counts=await evaluate('window.__tarsio?.snap().counts');
  if (!counts || counts.vod < 30000 || counts.series < 6000) throw Error('Cache real não foi carregado');
  const result=await evaluate(`(async()=>{
    const a=window.__tarsio, frame=()=>new Promise(r=>requestAnimationFrame(()=>r())), until=async f=>{const end=performance.now()+30000; while(!f()){if(performance.now()>end) throw Error('tempo esgotado'); await frame();} await frame();};
    const open=async route=>{a.go('home'); await until(()=>a.screenKey==='home'); const start=performance.now(); a.go(route); await until(()=>a.screenKey===route && !a.navigationOverlay); return performance.now()-start;};
    const times={movies:[],series:[],focus20:[],detail:[]};
    for(let n=0;n<5;n++) {
      times.movies.push(await open('movies'));
      const screen=a.screen, start=performance.now(); let moves=0;
      for(let i=0;i<20;i++){const before=screen.grid.focusIndex, right=i%2===0; window.dispatchEvent(new KeyboardEvent('keydown',{key:right?'ArrowRight':'ArrowLeft',keyCode:right?39:37,bubbles:true})); await frame(); if(screen.grid.focusIndex!==before) moves++;}
      times.focus20.push(performance.now()-start);
      if(moves!==20) throw Error('foco não se moveu 20 vezes');
      const item=screen.item(screen.grid.focusIndex); if(!item) throw Error('item ausente');
      const detailStart=performance.now(); a.openDetail(item); await until(()=>!!a.overlay); times.detail.push(performance.now()-detailStart);
      times.series.push(await open('series'));
    }
    return times;
  })()`);
  console.log(JSON.stringify({counts, times:result}));
} finally { ws?.close(); chrome.kill(); await server.close(); }
