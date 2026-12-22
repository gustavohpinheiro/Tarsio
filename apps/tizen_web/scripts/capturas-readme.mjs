// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Generates the README screenshots (1920x1080, WebP) with the free demo playlist.
//
// Needs the web app packaged with the demo URL and Google Chrome (headless, driven through the DevTools
// protocol, no extra dependency; Node 22+ for the global WebSocket):
//
//   npm run wasm
//   VITE_RELAY_URL=https://relay.example VITE_DEMO_PLAYLIST_URL=http://127.0.0.1:8765/lista-demo.m3u npm run build
//   node scripts/package-tizen.mjs --no-legacy
//   node scripts/capturas-readme.mjs            (CHROME_BIN overrides the Chrome path)
//
// The relay address is a reserved name that never resolves: it only makes the account section visible.
// TMDb stays off (no key), so no third-party cover art is ever fetched; posters come from demo/covers.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { iniciarDemo } from '../demo/servir-demo.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const wgt = join(root, 'build', 'wgt');
const out = resolve(root, '../../docs/images');
const delay = (ms) => new Promise((r) => setTimeout(r, ms));
if (!existsSync(join(wgt, 'index.html'))) throw Error('build/wgt not found: see the steps at the top of this file');
mkdirSync(out, { recursive: true });

const mime = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.wasm': 'application/wasm', '.ttf': 'font/ttf', '.svg': 'image/svg+xml', '.json': 'application/json', '.xml': 'application/xml' };
const demo = await iniciarDemo(8765);
const web = createServer(async (q, r) => {
  try {
    let p = decodeURIComponent(q.url.split('?')[0]);
    if (p === '/') p = '/index.html';
    const body = await readFile(join(wgt, p));
    r.writeHead(200, { 'Content-Type': mime[extname(p)] || 'application/octet-stream' }).end(body);
  } catch { r.writeHead(404).end(); }
}).listen(5190, '127.0.0.1');

const profile = mkdtempSync(join(tmpdir(), 'tarsio-shots-'));
const chrome = spawn(process.env.CHROME_BIN || 'C:/Program Files/Google/Chrome/Application/chrome.exe',
  ['--headless=new', '--disable-gpu', '--hide-scrollbars', '--lang=en-US', '--accept-lang=en-US', '--force-device-scale-factor=1',
    '--remote-debugging-port=0', '--user-data-dir=' + profile, '--window-size=1920,1080', 'about:blank'], { stdio: 'ignore', windowsHide: true });
let ws;
try {
  let port;
  for (let i = 0; i < 600 && !port; i++) { try { port = Number(readFileSync(join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]); } catch { await delay(200); } }
  if (!port) throw Error('Chrome unavailable');
  const tab = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
  ws = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
  let id = 0; const pending = new Map();
  ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } };
  const send = (method, params = {}) => new Promise((res) => { const n = ++id; pending.set(n, res); ws.send(JSON.stringify({ id: n, method, params })); });
  const run = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.result.exceptionDetails) throw Error(JSON.stringify(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails));
    return r.result.result.value;
  };
  await send('Page.enable');
  await send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });

  const KEYS = { up: 38, down: 40, left: 37, right: 39, ok: 13, back: 27 };
  const press = async (name) => {
    const code = KEYS[name];
    await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, key: name });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, key: name });
    await delay(150);
  };
  const keys = async (list, wait = 700) => { for (const k of list.split(',')) { const m = /^(\w+)\*(\d+)$/.exec(k); for (let i = 0; i < (m ? +m[2] : 1); i++) await press(m ? m[1] : k); } await delay(wait); };
  const FIND = `const find = (t, scope) => [...(scope || document).querySelectorAll('*')].reverse().find((e) => e.children.length === 0 && e.textContent.trim() === t);`;
  const click = async (text, scope = 'null') => { await run(`(() => { ${FIND} const e = find(${JSON.stringify(text)}, ${scope}); if (!e) throw Error('not found: ' + ${JSON.stringify(text)}); e.click(); })()`); await delay(800); };
  const typeName = async (name) => { await run(`(() => { const i = document.querySelector('input'); i.focus(); i.select(); i.value = ${JSON.stringify(name)}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`); };
  const waitFor = async (expr, what, ms = 30000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await run(expr).catch(() => false)) return; await delay(250); } throw Error('timeout: ' + what); };
  const load = async () => { await send('Page.navigate', { url: 'http://127.0.0.1:5190/' }); await waitFor(`document.body.innerText.includes(' movies')`, 'catalogue'); await delay(2500); };
  const shot = async (name) => {
    await delay(900);
    const r = await send('Page.captureScreenshot', { format: 'webp', quality: 88 });
    writeFileSync(join(out, name + '.webp'), Buffer.from(r.result.data, 'base64'));
    console.log('captured', name);
  };

  // 1. First run: add the demo playlist from the welcome screen, then skip the tour.
  await send('Page.navigate', { url: 'http://127.0.0.1:5190/' });
  await waitFor(`document.body.innerText.includes('View demo playlist')`, 'onboarding');
  await delay(800);
  await keys('ok', 500);
  await waitFor(`document.body.innerText.includes('Skip') || document.body.innerText.includes(' movies')`, 'source');
  await delay(5000);
  await keys('right,right,ok', 1500);
  await waitFor(`document.body.innerText.includes(' movies')`, 'catalogue');

  // 2. Profiles with avatars (names are invented).
  await click('Settings');
  await click('Padrão', `document.querySelector('.screen')`);
  await click('Rename profile');
  await typeName('Lena');
  await click('Save');
  for (const n of ['Alex', 'Maria', 'Sam', 'Kids']) {
    await click('+ Create profile');
    await typeName(n);
    await click('Save');
  }

  // 3. "Continue watching": invented progress for four demo titles.
  await run(`(() => {
    const items = JSON.parse(__tarsio.core.raw.items_page('vod', '', 0, 20)).items;
    const now = Math.floor(Date.now() / 1000);
    const mk = (n, ratio, dur, ago) => { const i = items.find((x) => x.name.startsWith(n)); return [i.id, { id: i.id, kind: 'vod', name: i.name, img: i.cover || null, pos: Math.round(dur * ratio), dur, at: now - ago }]; };
    const entries = Object.fromEntries([mk('Sintel', 0.38, 888, 600), mk('Tears of Steel', 0.64, 734, 7200), mk('Spring', 0.22, 464, 86400), mk('Elephants', 0.81, 654, 172800)]);
    localStorage.setItem('tarsio:resume', JSON.stringify({ v: 1, data: { entries } }));
  })()`);
  await load();
  await shot('home');

  // Pages open from the menu by name, so a new menu entry does not break this script.
  const open = async (label) => { await click(label, `[...document.querySelectorAll('.screen .menu')].pop()`); await delay(1700); };
  await open('Movies');
  await shot('movies');
  await keys('right,ok', 3000);
  await shot('movie-detail');

  await load();
  await open('Series');
  await keys('right,right,ok', 3000);
  await shot('series-detail');

  await load();
  await open('Guide');
  await delay(1500);
  await shot('guide');

  await load();
  await open('Settings');
  await shot('profiles');
  await click('Tarsio Account', `document.querySelector('.screen')`);
  await run(`(() => { ${FIND} find('Tarsio Account').scrollIntoView({ block: 'center' }); })()`);
  await shot('account');

  // Recordings: invented entries of the fictional demo channels (no file behind them). The desktop browser has
  // no recording storage, so the space summary is filled in as a TV with a USB drive would show it.
  await load();
  await run(`(() => {
    const raw = __tarsio.core.raw;
    const pid = JSON.parse(raw.profiles()).active;
    raw.accept_recording_notice(pid);
    raw.set_recording_prefs(pid, JSON.stringify({ ...JSON.parse(raw.recording_prefs(pid)), enabled: true }));
    const live = JSON.parse(raw.items_page('live', '', 0, 20)).items;
    const day = new Date(); day.setHours(21, 0, 0, 0);
    const at = Math.floor(day.getTime() / 1000);
    const mk = (n, title, start, dur, mb, status) => {
      const c = live.find((x) => x.name.startsWith(n));
      raw.recording_create(JSON.stringify({ id: 'demo-' + title, source_id: c.id.split(':')[0], channel_id: c.id, channel_name: c.name, program_title: title,
        started_at: start, scheduled_end_at: status === 'scheduled' ? start + dur : undefined, duration_secs: status === 'scheduled' ? 0 : dur,
        file_path: status === 'scheduled' ? '' : 'demo/' + title + '.ts', size_bytes: mb * 1048576, status, format: 'ts', created_at: start, updated_at: start }));
    };
    mk('Nature', 'Ocean Currents', at + 86400 + 5400, 5400, 0, 'scheduled');
    mk('Open Cinema', 'Silent Classics', at - 86400 + 3600, 7200, 3480, 'completed');
    mk('Tarsio Music', 'Acoustic Afternoon', at - 2 * 86400, 5400, 2210, 'completed');
    mk('Tech Today', 'Rust in Practice', at - 3 * 86400 + 3600, 2520, 1090, 'stopped');
    const total = (3480 + 2210 + 1090) * 1048576;
    __tarsio.recorder.storageSummary = async () => ({ used_bytes: total, limit_mb: 20480, free_bytes: 48 * 1073741824 });
  })()`);
  await open('Recordings');
  await shot('recordings');

  // 4. Anonymous mode (lilac theme).
  await load();
  await click('Lena');
  await click('Anonymous mode: Off');
  await click('OK');
  await delay(1500);
  await shot('anonymous');
  console.log('done:', out);
} finally {
  ws?.close(); chrome.kill(); web.close(); demo.close();
  await delay(500);
  try { rmSync(profile, { recursive: true, force: true }); } catch {}
}
process.exit(0);
