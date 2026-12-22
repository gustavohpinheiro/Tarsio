// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Tecla até o próximo requestAnimationFrame, com CPU 6x e wasm MVP real.
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const server = await createServer({plugins:[{name:'focus-blank',configureServer(s){s.middlewares.use('/__focus',(_req,res)=>{res.setHeader('Content-Type','text/html');res.end('<!doctype html><title>Focus benchmark</title>');});}}],server:{host:'127.0.0.1',port:5198,strictPort:true}});
await server.listen();
const profile = mkdtempSync(join(tmpdir(),'tarsio-focus-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe', ['--headless=new','--disable-gpu','--remote-debugging-port=0','--user-data-dir='+profile,'about:blank'], {stdio:'ignore'});
let ws;
try {
  let port;
  for (let i=0;i<100;i++) { try { port=Number(readFileSync(join(profile,'DevToolsActivePort'),'utf8').split('\n')[0]); break; } catch { await wait(200); } }
  if (!port) throw Error('Chrome indisponível');
  const tabs=await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws=new WebSocket(tabs[0].webSocketDebuggerUrl); await new Promise((resolve,reject)=>{ws.onopen=resolve;ws.onerror=reject;});
  let id=0;const pending=new Map();let layers=[];ws.onmessage=e=>{const m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){pending.get(m.id)(m);pending.delete(m.id);}else if(m.method==='LayerTree.layerTreeDidChange')layers=m.params.layers;};
  const send=(method,params={})=>new Promise(resolve=>{const n=++id;pending.set(n,resolve);ws.send(JSON.stringify({id:n,method,params}));});
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});if(r.error||r.result.exceptionDetails)throw Error(JSON.stringify(r.error||r.result.exceptionDetails));return r.result.result.value;};
  await send('Page.enable');await send('Emulation.setDeviceMetricsOverride',{width:1920,height:1080,deviceScaleFactor:1,mobile:false});await send('Emulation.setCPUThrottlingRate',{rate:6});
  await send('Page.navigate',{url:'http://127.0.0.1:5198/__focus'});await wait(2000);
  await evaluate(`(async()=>{
    const {VirtualView}=await import('/src/ui/virtual.ts');
    const {HRail}=await import('/src/ui/rail.ts');
    const {fillCard}=await import('/src/ui/cards.ts');
    const {setLight}=await import('/src/ui/perfstate.ts');
    const {loadCore}=await import('/src/core/wasm.ts');
    window.__focusCore=await loadCore(true);
    document.body.innerHTML='';document.body.className='light';setLight(true);
    const css=document.createElement('link');css.rel='stylesheet';css.href='/src/ui/styles.css';document.head.appendChild(css);
    const items=Array.from({length:600},(_,i)=>({id:'item:'+i,name:'Série de exemplo '+i,img:'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=='}));
    let grid;grid=new VirtualView({rowH:420,cellW:220,cols:6,viewportH:848,overscan:0,cellClass:'poster focusable',showPosition:true,render:(el,item)=>fillCard(el,item,{w:196,imgH:336})});
    const rail=new HRail({cardW:220,cardH:360,gap:22,viewportW:1450,render:(el,item)=>fillCard(el,item,{w:220,imgH:300})});
    const stage=document.createElement('div');stage.id='stage';const screen=document.createElement('div');screen.className='screen';stage.appendChild(screen);screen.append(grid.el,rail.el);document.body.appendChild(stage);await new Promise(resolve=>{if(css.sheet)resolve();else css.onload=resolve;});grid.setData(items.length,i=>items[i]);rail.setItems(items);
    const bg=getComputedStyle(stage,'::before').backgroundImage, screenBg=getComputedStyle(screen).backgroundColor;if(!bg.includes('gradient')||screenBg!=='rgba(0, 0, 0, 0)')throw Error('Degradê encoberto: '+bg+' '+screenBg);
    document.body.classList.add('native-video');if(!getComputedStyle(stage,'::before').backgroundImage.includes('gradient'))throw Error('Degradê ausente no Tizen sem vídeo');
    document.body.classList.add('native-video-visible');if(getComputedStyle(stage,'::before').content!=='none')throw Error('Degradê cobre vídeo nativo');
    document.body.classList.remove('native-video-visible');document.body.classList.add('has-player');if(getComputedStyle(stage,'::before').content!=='none')throw Error('Degradê cobre player');
    document.body.classList.remove('has-player','native-video');
    window.__focusBench={grid,rail,samples:[],mode:'grid',setMode(mode){this.mode=mode;this.samples=[];grid.el.style.display=mode==='grid'?'':'none';rail.el.style.display=mode==='rail'?'':'none';grid.setActive(mode==='grid');rail.setActive(mode==='rail');grid.setFocus(0);rail.setFocus(0);}};
    window.addEventListener('keydown', e=>{const b=window.__focusBench;const start=e.timeStamp;const handler=performance.now();if(b.mode==='grid'){const d=e.key==='ArrowDown'?6:1;b.grid.setFocus(b.grid.focusIndex+d);}else b.rail.setFocus(b.rail.focusIndex+1);const work=performance.now()-handler;const index=b.mode==='grid'?b.grid.focusIndex:b.rail.focusIndex;requestAnimationFrame(()=>b.samples.push({index,frame:performance.now()-start,work}));});
    window.__focusBench.setMode('grid');
  })()`);
  await send('DOM.enable');await send('LayerTree.enable');await wait(500);
  const root=await send('DOM.getDocument',{depth:0});const stage=await send('DOM.querySelector',{nodeId:root.result.root.nodeId,selector:'#stage'});const desc=await send('DOM.describeNode',{nodeId:stage.result.nodeId,depth:1,pierce:true});
  const gradientNode=desc.result.node.pseudoElements?.find(node=>node.pseudoType==='before')?.backendNodeId;
  if(!gradientNode)throw Error('Camada do degradê ausente');
  for (const mode of ['grid','rail']) {
    await evaluate(`window.__focusBench.setMode('${mode}')`); await wait(300);
    const gradientLayer=layers.find(layer=>layer.backendNodeId===gradientNode && layer.drawsContent);
    if(!gradientLayer)throw Error('Degradê não está em camada própria');
    const paintBefore=gradientLayer.paintCount;
    for(let i=0;i<35;i++){
      const key=mode==='grid'?(i%3===2?'ArrowDown':'ArrowRight'):'ArrowRight';
      await send('Input.dispatchKeyEvent',{type:'keyDown',key,code:key,windowsVirtualKeyCode:key==='ArrowDown'?40:39});
      await send('Input.dispatchKeyEvent',{type:'keyUp',key,code:key,windowsVirtualKeyCode:key==='ArrowDown'?40:39});
      await wait(75);
    }
    await wait(300);
    const after=layers.find(layer=>layer.layerId===gradientLayer.layerId);
    if(!after || after.paintCount!==paintBefore)throw Error('Camada do degradê repintada durante a navegação');
    const state=await evaluate(`(()=>{const b=window.__focusBench,v=b.mode==='grid'?b.grid:b.rail,items=Array.from(v.el.querySelectorAll('[data-i]')),focused=v.el.querySelector('.focus');return {focus:v.focusIndex,visible:items.length,unique:new Set(items.map(x=>x.getAttribute('data-i'))).size,painted:focused&&Number(focused.getAttribute('data-i'))};})()`);
    if(state.visible!==state.unique || state.painted!==state.focus)throw Error('Foco ou reciclagem inconsistente: '+JSON.stringify(state));
    const samples=await evaluate('window.__focusBench.samples');samples.sort((a,b)=>a.frame-b.frame);
    console.log(mode,JSON.stringify({gradientPaints:after.paintCount-paintBefore,count:samples.length,p50:samples[Math.floor(samples.length*.5)].frame,p95:samples[Math.floor(samples.length*.95)].frame,max:samples[samples.length-1],over50:samples.filter(x=>x.frame>=50)}));
  }
} finally {ws?.close();chrome.kill();await server.close();try{rmSync(profile,{recursive:true,force:true});}catch{}}
