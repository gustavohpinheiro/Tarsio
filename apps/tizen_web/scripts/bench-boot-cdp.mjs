// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Opens the app in headless Chrome (CDP 9333) with CPU throttling and prints boot stages over time.
// Usage: node bootthrottle.mjs <url> <rate> <seconds>
const [url, rate, secs] = process.argv.slice(2);
const t = await (await fetch('http://127.0.0.1:9333/json/new?about:blank', { method: 'PUT' })).json();
const ws = new WebSocket(t.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const p = new Map();
ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) p.get(d.id)?.(d); };
const send = (method, params = {}) => new Promise((r) => { const i = ++id; p.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const ev = async (e) => (await send('Runtime.evaluate', { expression: e, returnByValue: true, awaitPromise: true })).result?.result?.value;
await send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
await send('Emulation.setCPUThrottlingRate', { rate: Number(rate) });
const t0 = Date.now();
await send('Page.navigate', { url });
let last = '';
while (Date.now() - t0 < Number(secs) * 1000) {
  await new Promise((r) => setTimeout(r, 2000));
  const s = await ev('JSON.stringify((window.__bootSummary && window.__bootSummary()) || []) + " | " + (document.body ? document.body.innerText.slice(0, 80).replace(/\\n/g, " ") : "")');
  if (s && s !== last) { console.log(Math.round((Date.now() - t0) / 1000) + 's', s); last = s; }
  if (s && s.includes('EPG autom')) break;
}
ws.close();
