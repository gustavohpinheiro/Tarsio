// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Reconexão num Chromium headless com o <video> de verdade: um servidor local (127.0.0.1) com mídia sintética
// corta, responde 503/403, pendura e volta. Conta as conexões de mídia simultâneas.
// Uso: node tests/recovery-browser.mjs (depois de `npm run wasm`)
import { createServer } from 'vite';
import { createServer as httpServer } from 'node:http';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';

const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

// 20 minutos de silêncio em WAV (8 kHz, 8 bits, mono): o navegador busca por Range como num filme
const RATE = 8000, SECONDS = 1200, BURST = 96 * 1024;
const media = Buffer.alloc(44 + RATE * SECONDS, 128);
media.write('RIFF', 0); media.writeUInt32LE(media.length - 8, 4); media.write('WAVEfmt ', 8);
media.writeUInt32LE(16, 16); media.writeUInt16LE(1, 20); media.writeUInt16LE(1, 22);
media.writeUInt32LE(RATE, 24); media.writeUInt32LE(RATE, 28); media.writeUInt16LE(1, 32); media.writeUInt16LE(8, 34);
media.write('data', 36); media.writeUInt32LE(RATE * SECONDS, 40);

let mode = 'ok';
let requests = 0, active = 0, maxActive = 0;
const log = [];
const open = new Set();
const origin = httpServer((req, res) => {
  requests++; active++; maxActive = Math.max(maxActive, active);
  log.push(`${mode} ${req.headers.range ?? '-'} active=${active}`);
  let timer;
  open.add(res);
  res.on('close', () => { active--; open.delete(res); clearInterval(timer); });
  if (mode === 'hang') return;
  if (mode !== 'ok') { res.writeHead(Number(mode), { connection: 'close' }); res.end(); return; }
  const range = /bytes=(\d+)-(\d*)/.exec(req.headers.range ?? '');
  let at = range ? Number(range[1]) : 0;
  const end = range?.[2] ? Math.min(Number(range[2]) + 1, media.length) : media.length;
  res.writeHead(range ? 206 : 200, {
    'content-type': 'audio/wav', 'content-length': end - at, 'accept-ranges': 'bytes', 'cache-control': 'no-store', connection: 'close',
    ...(range ? { 'content-range': `bytes ${at}-${end - 1}/${media.length}` } : {}),
  });
  // um pouco mais rápido que o tempo real, para a queda aparecer logo
  const push = () => { const next = Math.min(at + 900, end); res.write(media.subarray(at, next)); at = next; if (at >= end) res.end(); };
  res.write(media.subarray(at, Math.min(at + BURST, end))); at = Math.min(at + BURST, end);
  timer = setInterval(push, 100);
});
await new Promise(resolve => origin.listen(0, '127.0.0.1', resolve));
const movie = `http://127.0.0.1:${origin.address().port}/movie.wav`;
const setMode = next => { mode = next; if (next !== 'ok') for (const res of open) res.socket.destroy(); };

const root = fileURLToPath(new URL('..', import.meta.url));
const app = await createServer({
  configFile: false, root, logLevel: 'error', server: { host: '127.0.0.1', port: 0 },
  plugins: [{ name: 'recovery-test', configureServer(s) { s.middlewares.use('/__recovery', (_q, r) => { r.setHeader('Content-Type', 'text/html'); r.end('<!doctype html><title>Reconexão</title><div id="host"></div>'); }); } }],
});
await app.listen();
const page = `http://127.0.0.1:${app.httpServer.address().port}/__recovery`;

const profile = mkdtempSync(join(tmpdir(), 'tarsio-recovery-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe', ['--headless=new', '--disable-gpu', '--mute-audio', '--autoplay-policy=no-user-gesture-required', '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'], { stdio: 'ignore', windowsHide: true });
let ws, failed = false;
const started = Date.now();
try {
  let port;
  for (let i = 0; i < 100; i++) { try { port = Number(readFileSync(join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]); if (port) break; } catch { /* ainda não */ } await delay(200); }
  if (!port) throw Error('Chrome indisponível');
  const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  ws = new WebSocket(tabs.find(t => t.type === 'page').webSocketDebuggerUrl); await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  let id = 0; const pending = new Map();
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
  const send = (method, params = {}) => new Promise(resolve => { const n = ++id; pending.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async expression => { const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.error || r.result.exceptionDetails) throw Error(JSON.stringify(r.error || r.result.exceptionDetails)); return r.result.result.value; };
  await send('Page.enable');
  await send('Page.navigate', { url: page }); await delay(1500);
  await evaluate(`(async () => {
    const wasm = await import('/src/wasm/iptv_wasm.js');
    await wasm.default();
    const { PlaybackController } = await import('/src/ui/playback.ts');
    const { Html5Adapter } = await import('/src/player/html5.ts');
    const { ResumeStore } = await import('/src/core/resume.ts');
    const { MemoryKV, Store } = await import('/src/core/storage.ts');
    const engine = new wasm.Engine();
    const raw = new Proxy({ confirm_playback: () => true, access_revision: () => 1, set_progress() {}, cache_record_use: () => false, anonymous: () => false, xtream_live_format: () => undefined }, {
      get: (own, key) => key in own ? own[key] : typeof engine[key] === 'function' ? engine[key].bind(engine) : engine[key],
    });
    const adapter = new Html5Adapter(raw);
    adapter.init(document.getElementById('host'));
    const resume = new ResumeStore(new Store(new MemoryKV()), () => Math.floor(Date.now() / 1000));
    const p = new PlaybackController({
      adapter, resume, net: { playbackUrl: u => u }, toScreen: r => r, nowSec: () => Math.floor(Date.now() / 1000), onProgressSaved() {}, altServers: () => ({ servers: {}, hosts: {} }),
      core: { raw, item: () => ({ id: 'v1', kind: 'vod', name: 'Filme' }), snapshot: () => ({ screen: 'vod', session: { channel: { id: 'v1', name: 'Filme', live: false } }, settings: { buffer_ms: 1000, audio_passthrough: false } }) },
    });
    window.__t = { p, adapter, resume };
    resume.save({ id: 'v1', kind: 'vod', name: 'Filme' }, 300, ${SECONDS});
    p.choice = 'resume';
    p.play(1, ${JSON.stringify(movie)}, {}, 'v1', 1);
  })()`);
  const view = () => evaluate(`({ state: __t.p.state, attempt: __t.p.reconnecting, pos: __t.p.position(), saved: __t.resume.get('v1')?.pos ?? 0, error: __t.p.lastError })`);
  const waitFor = async (what, ok, limit) => {
    const until = Date.now() + limit;
    for (;;) {
      const now = await view();
      if (ok(now)) return now;
      if (Date.now() > until) throw Error(`${what}: ${JSON.stringify(now)}`);
      await delay(200);
    }
  };
  const playingPast = ms => now => now.state === 'playing' && now.attempt === 0 && now.pos > ms;
  let before = await waitFor('tocar', playingPast(303_000), 40_000);

  const scenario = async (name, broken, hold, limit, act) => {
    const count = requests;
    setMode(broken);
    if (act) await evaluate(act);
    const down = await waitFor(name + ': perceber a queda', now => now.attempt > 0, 40_000);
    await delay(hold);
    const during = await view();
    if (during.saved < Math.floor(before.pos / 1000) - 5) throw Error(`${name}: ponto perdido ${JSON.stringify({ before, during })}`);
    setMode('ok');
    before = await waitFor(name + ': voltar', playingPast(down.pos + 2000), limit);
    console.log(`OK ${name}: caiu em ${(down.pos / 1000).toFixed(0)} s, voltou em ${(before.pos / 1000).toFixed(0)} s, ${requests - count} pedidos`);
  };
  await scenario('corte com 503', '503', 5000, 25_000);
  await scenario('403 logo depois de tocar', '403', 1000, 25_000, '__t.p.seekBy(120000)');
  // o salto esvazia o buffer na hora: sem resposta, só a detecção de travamento (25 s) percebe
  await scenario('servidor pendurado', 'hang', 1000, 30_000, '__t.p.seekBy(120000)');

  // troca com o vídeo tocando: o servidor vê a conexão anterior fechar antes do pedido seguinte
  for (let n = 1; n <= 6; n++) {
    const count = requests;
    await evaluate(`__t.p.choice = 'start'; __t.p.play(${n + 1}, ${JSON.stringify(movie)} + '?channel=${n}', {}, 'v1', 1)`);
    await waitFor('troca ' + n, playingPast(500), 40_000);
    if (requests === count) throw Error('a troca não pediu nada');
  }
  if (maxActive > 1) throw Error(`troca abriu ${maxActive} conexões\n${log.join('\n')}`);
  console.log('OK seis trocas seguidas, uma conexão por vez');

  // sair durante a espera: nada mais é pedido e o ponto fica
  setMode('503');
  await evaluate('__t.p.seekBy(120000)');
  await waitFor('queda final', now => now.attempt > 0, 30_000);
  const saved = (await view()).saved;
  await evaluate('__t.p.saveProgress(true); __t.p.stopAll()');
  const count = requests;
  setMode('ok');
  await delay(4000);
  if (requests !== count || active !== 0) throw Error(`sair não cancelou: ${requests - count} pedidos, ${active} abertas`);
  if ((await evaluate(`__t.resume.get('v1').pos`)) !== saved) throw Error('o ponto mudou ao sair');
  console.log(`OK sair durante a espera: ponto ${saved} s, nenhuma conexão`);
  if (maxActive > 1) throw Error(`conexões simultâneas: ${maxActive}\n${log.join('\n')}`);
  console.log(`OK máximo de conexões simultâneas: ${maxActive}; total de pedidos: ${requests}; ${((Date.now() - started) / 1000).toFixed(0)} s`);
} catch (e) {
  failed = true;
  console.error(String(e?.stack || e));
  console.error(log.slice(-30).join('\n'));
} finally {
  ws?.close(); chrome.kill(); origin.closeAllConnections(); origin.close(); app.httpServer?.closeAllConnections();
  await Promise.race([app.close(), delay(2000)]);
  try { rmSync(profile, { recursive: true, force: true }); } catch { /* perfil em uso */ }
}
process.exit(failed ? 1 : 0);
