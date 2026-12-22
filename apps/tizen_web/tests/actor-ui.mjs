// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Exercita a tela real de detalhes em Chromium, sem TV ou dependências adicionais.
import { createServer } from 'vite';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const server = await createServer({ plugins: [{ name: 'actor-test', configureServer(s) { s.middlewares.use('/__actor_test', (_q, r) => { r.setHeader('Content-Type', 'text/html'); r.end('<!doctype html><title>Ator</title>'); }); } }], server: { host: '127.0.0.1', port: 5199, strictPort: true } });
await server.listen();
const profile = mkdtempSync(join(tmpdir(), 'tarsio-actor-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe', ['--headless=new', '--disable-gpu', '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'], { stdio: 'ignore', windowsHide: true });
let ws;
try {
  let port;
  for (let i = 0; i < 100; i++) { try { port = Number(readFileSync(join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]); break; } catch { await delay(200); } }
  if (!port) throw Error('Chrome indisponível');
  const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws = new WebSocket(tabs[0].webSocketDebuggerUrl); await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  let id = 0; const pending = new Map();
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
  const send = (method, params = {}) => new Promise(resolve => { const n = ++id; pending.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async expression => { const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.error || r.result.exceptionDetails) throw Error(JSON.stringify(r.error || r.result.exceptionDetails)); return r.result.result.value; };
  await send('Page.enable'); await send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
  await send('Page.navigate', { url: 'http://127.0.0.1:5199/__actor_test' }); await delay(1200);
  const result = await evaluate(`(async () => {
    const { DetailScreen } = await import('/src/ui/screens/detail.ts');
    const css = document.createElement('link'); css.rel = 'stylesheet'; css.href = '/src/ui/styles.css'; document.head.appendChild(css);
    await new Promise((resolve, reject) => { css.onload = resolve; css.onerror = reject; });
    const cast = Array.from({length: 15}, (_, i) => ({ name: 'Ator ' + i, tmdb_id: i + 1 }));
    const meta = { kind: 'vod', origin: 'tmdb', cast, directors: [], genres: [], seasons: [] };
    const initial = { id: 'original', kind: 'vod', name: 'Original' };
    const result = [{ id: '1', kind: 'vod', name: 'Filme', cover: '/capa.jpg' }, { id: '1', kind: 'series', name: 'Série', cover: '/serie.jpg' }];
    const opened = [];
    const ctx = {
      nowSec: () => 1, snap: () => ({settings:{logos:true}}), isLight: () => false, toast: () => {}, persistUser: () => {},
      core: { raw: { actor_credits_match: () => JSON.stringify(result) }, item: id => result.find(x => x.id === id), vodInfo: () => initial, metadataGet: () => meta },
      loader: {}, resume: { isWatched: () => false, get: () => null, watchedCount: () => 0, seriesTotal: () => 0 },
      tmdb: { hasDetailKey: () => true, fetchItemMetadata: async () => meta, fetchPersonCredits: async () => '{}' },
      openDetail: item => opened.push(item),
    };
    const stage = document.createElement('div'); stage.id = 'stage'; document.body.appendChild(stage);
    const screen = new DetailScreen(ctx, initial, () => {}); stage.appendChild(screen.el); screen.onShow();
    await new Promise(r => setTimeout(r, 100));
    screen.onKey('down');
    const frame = () => new Promise(r => setTimeout(r, 160));
    const check = () => {
      const list = screen.el.querySelector('.detail-cast-list'), card = list.querySelector('.detail-cast-card.focus');
      const a = list.getBoundingClientRect(), b = card.getBoundingClientRect();
      const s = getComputedStyle(card), extra = parseFloat(s.outlineWidth) + parseFloat(s.outlineOffset);
      if (s.borderTopWidth !== '3px' || s.borderTopColor !== getComputedStyle(document.body).getPropertyValue('--accent').trim() && s.borderTopColor !== 'rgb(0, 194, 255)') throw Error('foco do ator não usa borda azul');
      if (b.left - extra < a.left - 1 || b.right + extra > a.right + 1 || b.top - extra < a.top - 1 || b.bottom + extra > a.bottom + 1) throw Error('foco cortado ' + JSON.stringify({a:a.toJSON(), b:b.toJSON(), extra}));
    };
    await frame(); check();
    for (let i = 0; i < 14; i++) screen.onKey('right');
    await frame(); check();
    screen.onKey('ok'); await frame();
    if (screen.el.querySelectorAll('.poster').length !== 2) throw Error('a grade não tem dois cartões');
    if (screen.el.querySelectorAll('.poster img').length !== 2) throw Error('faltam capas');
    const focusStyle = getComputedStyle(screen.el.querySelector('.actor-results .poster.focus'));
    if (focusStyle.borderTopWidth !== '3px' || focusStyle.borderTopColor !== 'rgb(0, 194, 255)') throw Error('foco da grade não usa borda azul');
    screen.refresh(); await frame();
    screen.onKey('ok');
    if (opened.length !== 1 || opened[0].name !== 'Filme') throw Error('OK não abriu o filme');
    screen.onKey('right'); screen.onKey('ok');
    if (opened.length !== 2 || opened[1].name !== 'Série') throw Error('OK não abriu a série');
    screen.onKey('back');
    const focused = screen.el.querySelector('.detail-cast-card.focus .detail-cast-name');
    if (!focused || focused.textContent !== 'Ator 14') throw Error('Voltar não restaurou o ator');
    result.length = 0; screen.onKey('ok'); await frame();
    if (!screen.el.querySelector('.screen .muted') || screen.el.querySelector('.poster')) throw Error('resultado vazio sem mensagem');
    screen.onKey('back');
    return 'ok';
  })()`);
  if (result !== 'ok') throw Error(String(result));
  process.stdout.write('OK: foco inteiro nas pontas, capas, OK e retorno ao ator.\n');
} finally { ws?.close(); chrome.kill(); server.httpServer?.closeAllConnections(); await Promise.race([server.close(), delay(2000)]); try { rmSync(profile, { recursive: true, force: true }); } catch {} }
process.exit(0);
