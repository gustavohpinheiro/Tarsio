// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Integração local opcional: node tests/boot-browser.mjs (Chrome instalado). */
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const server = await createServer({ configFile: false, define: { __TN_TEST__: 'null' }, plugins: [{
  name: 'isolated-boot-test', configureServer(s) {
    s.middlewares.use('/__dev/config', (_req, res) => { res.statusCode = 404; res.end(); });
    s.middlewares.use('/__dev/playlist', (_req, res) => { res.statusCode = 404; res.end(); });
  },
}], server: { host: '127.0.0.1', port: 5194, strictPort: true, watch: { ignored: ['**/.capturas/**'] } } });
await server.listen();
const chromePath = process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe';

async function browser(setup) {
  const profile = mkdtempSync(join(tmpdir(), 'tarsio-boot-test-'));
  const processChrome = spawn(chromePath, ['--headless=new', '--disable-gpu', '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'], { stdio: 'ignore' });
  let ws;
  try {
    let port;
    for (let i = 0; i < 100; i++) { try { port = Number(readFileSync(join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]); break; } catch { await wait(200); } }
    if (!port) throw Error('Chrome não abriu a porta de depuração');
    const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    ws = new WebSocket(pages[0].webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
    let id = 0; const pending = new Map();
    ws.onmessage = event => { const m = JSON.parse(event.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
    const send = (method, params = {}) => new Promise(resolve => { const n = ++id; pending.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
    const evaluate = async expression => {
      const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
      if (r.error || r.result.exceptionDetails) throw Error('Falha ao avaliar cenário de boot');
      return r.result.result.value;
    };
    await send('Page.enable');
    if (setup) await send('Page.addScriptToEvaluateOnNewDocument', { source: setup });
    await send('Page.navigate', { url: 'http://127.0.0.1:5194/' });
    return { evaluate, send, close: () => { ws.close(); processChrome.kill(); } };
  } catch (error) { ws?.close(); processChrome.kill(); throw error; }
}

async function until(evaluate, expression, timeout = 45_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) { if (await evaluate(expression)) return; await wait(250); }
  throw Error('Tempo esgotado aguardando cenário de boot');
}

try {
  const stalledCore = await browser(`(() => { const open = XMLHttpRequest.prototype.open, send = XMLHttpRequest.prototype.send; XMLHttpRequest.prototype.open = function(method, url, ...rest) { this.__stall = String(url).includes('.wasm'); return open.call(this, method, url, ...rest); }; XMLHttpRequest.prototype.send = function(...args) { if (!this.__stall) return send.apply(this, args); }; })()`);
  try {
    await until(stalledCore.evaluate, `!!document.querySelector('.splash .loading-label') && !document.querySelector('.splash .loading-ring')`, 65_000);
    if (!(await stalledCore.evaluate(`!window.__tarsio && document.querySelector('.splash .loading-label').textContent.length > 0`))) throw Error('Falha não ficou visível');
    console.log('OK: núcleo parado exibe erro em vez de tela infinita');
  } finally { stalledCore.close(); }

  const normal = await browser();
  try {
    await until(normal.evaluate, `!!window.__tarsio && window.__tarsio.snap().screen === 'onboarding' && window.__tarsio.snap().onboarding.step === 'welcome' && document.querySelector('.screen .center-box h1')?.textContent === window.__tarsio.snap().onboarding.title && !document.querySelector('.boot-overlay')`);
    console.log('OK: sem fontes, overlay sai e boas-vindas aparecem');
    await normal.evaluate(`(async () => { const a = window.__tarsio; const id = 'boot-test'; const m = '#EXTM3U\\n#EXTINF:-1 group-title="Filmes",Filme de teste\\nhttp://example.invalid/movie/1.mp4\\n'; await a.loader.storeUpload(id, new TextEncoder().encode(m)); a.dispatch({type:'add_source',source:{id,name:'Sintética',kind:'m3u_file',url:'synthetic.m3u',username:null,secret_ref:null,user_agent:null,refresh_hours:null}}); })()`);
    await until(normal.evaluate, `window.__tarsio.snap().counts.vod > 0 && !window.__tarsio.isLoading()`);
    await normal.evaluate(`window.__beforeBootReload = true`);
    await sendReload(normal);
    await until(normal.evaluate, `!window.__beforeBootReload && !!window.__tarsio && window.__tarsio.snap().counts.vod > 0 && !document.querySelector('.boot-overlay')`);
    console.log('OK: com fonte, catálogo restaura e overlay sai');
  } finally { normal.close(); }

  const stalledCache = await browser(`indexedDB.open = () => ({});`);
  try {
    await until(stalledCache.evaluate, `!!document.querySelector('.boot-overlay.stalled .boot-continue')`, 65_000);
    const stageVisible = await stalledCache.evaluate(`/catálogo|catalog/i.test(document.querySelector('.boot-overlay .loading-label').textContent)`);
    if (!stageVisible) throw Error('Etapa parada não informada');
    await stalledCache.evaluate(`document.querySelector('.boot-continue').click()`);
    await until(stalledCache.evaluate, `!document.querySelector('.boot-overlay')`);
    console.log('OK: cache parado oferece continuação');
  } finally { stalledCache.close(); }
} finally { await server.close(); }

async function sendReload(b) { await b.send('Page.reload', { ignoreCache: true }); await wait(250); }
