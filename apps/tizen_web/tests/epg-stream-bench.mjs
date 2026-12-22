// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Medição local do guia em fluxo: XMLTV sintético de ~50 MB, sem rede externa nem dados reais.
// Uso: node tests/epg-stream-bench.mjs [--throttle=6] [--serve-only]
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const throttle = Number((process.argv.find(a => a.startsWith('--throttle=')) ?? '--throttle=6').split('=')[1]);
const old = `<programme channel="guide" start="20200101000000 +0000" stop="20200101010000 +0000"><title>${'x'.repeat(970)}</title></programme>`;
const block = old.repeat(16);
const repeats = 3200;
const date = n => new Date(n * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const now = Math.floor(Date.now() / 1000);
const start = `<tv><channel id="guide"><display-name>Canal Teste</display-name></channel><programme channel="guide" start="${date(now - 600)}" stop="${date(now + 3600)}"><title>Programa atual</title></programme>`;
const end = '</tv>';
const server = await createServer({ configFile: false, define: { __TN_TEST__: JSON.stringify({}) },
  plugins: [{ name: 'epg-stream-test', configureServer(vite) {
    vite.middlewares.use('/__epg_bench', (_req, res) => { res.setHeader('content-type', 'text/html'); res.end('<!doctype html><title>EPG benchmark</title><body>iniciando<script>window.__TN_TEST__={}</script><script type="module" src="/tests/epg-stream-bench.ts"></script></body>'); });
    vite.middlewares.use('/__synthetic_epg', (req, res) => {
      if (req.headers['if-none-match'] === '"synthetic-v1"') { res.writeHead(304, { ETag: '"synthetic-v1"' }); res.end(); return; }
      const slow = (req.url ?? '').includes('slow=1');
      if ((req.url ?? '').includes('real=1')) {
        // 2000 canais x 60 programas dentro da janela (~30 MB): guia de painel realista.
        res.writeHead(200, { 'Content-Type': 'application/xml', ETag: '"real-v1"' });
        let channel = 0; res.write('<tv>');
        const next = () => {
          while (channel < 2000) {
            const c = channel++; let part = `<channel id="real${c}"><display-name>Real ${c}</display-name></channel>`;
            for (let i = 0; i < 60; i++) part += `<programme channel="real${c}" start="${date(now - 3600 + i * 1800)}" stop="${date(now - 3600 + (i + 1) * 1800)}"><title>Programa ${c}-${i}</title><desc>${'d'.repeat(120)}</desc></programme>`;
            if (!res.write(part)) { res.once('drain', next); return; }
          }
          res.end('</tv>');
        };
        next(); return;
      }
      const count = slow ? 400 : repeats;
      res.writeHead(200, { 'Content-Type': 'application/xml', ETag: '"synthetic-v1"', 'Content-Length': Buffer.byteLength(start) + Buffer.byteLength(block) * count + Buffer.byteLength(end) });
      res.write(start); let sent = 0;
      const pump = () => { while (sent++ < count) { if (!res.write(block)) { res.once('drain', () => slow ? setTimeout(pump, 5) : pump()); return; } if (slow) { setTimeout(pump, 5); return; } } res.end(end); };
      pump();
    });
  } }], server: { host: '127.0.0.1', port: 5199, strictPort: true } });
await server.listen();
console.log(`EPG benchmark: http://127.0.0.1:5199/__epg_bench (${Buffer.byteLength(block) * repeats} bytes)`);
if (process.argv.includes('--serve-only')) { await new Promise(() => {}); }
const profile = mkdtempSync(join(tmpdir(), 'tarsio-epg-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe',
  ['--headless=new', '--disable-gpu', '--enable-precise-memory-info', '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'], { stdio: 'ignore' });
let ws; let failed = false;
try {
  let port;
  for (let i = 0; i < 100; i++) { try { port = Number(readFileSync(join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]); break; } catch { await wait(200); } }
  if (!port) throw Error('Chrome indisponível');
  const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws = new WebSocket(pages.find(p => p.type === 'page').webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  let id = 0; const pending = new Map();
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
  const send = (method, params = {}) => new Promise(resolve => { const n = ++id; pending.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async expression => { const r = await send('Runtime.evaluate', { expression, returnByValue: true }); if (r.error || r.result.exceptionDetails) throw Error(JSON.stringify(r.error || r.result.exceptionDetails)); return r.result.result.value; };
  await send('Page.enable');
  await send('Emulation.setCPUThrottlingRate', { rate: throttle });
  await send('Page.navigate', { url: 'http://127.0.0.1:5199/__epg_bench' });
  let text = '';
  for (let i = 0; i < 900; i++) {
    await wait(1000);
    text = await evaluate('document.body ? document.body.textContent : ""');
    if (/^(DONE|FAIL)/.test(text)) break;
  }
  console.log(text.slice(0, 6000));
  if (!text.startsWith('DONE')) failed = true;
} catch (error) { console.error(error); failed = true; }
finally { ws?.close(); chrome.kill(); await server.close(); try { rmSync(profile, { recursive: true, force: true }); } catch { /* perfil em uso */ } }
process.exit(failed ? 1 : 0);
