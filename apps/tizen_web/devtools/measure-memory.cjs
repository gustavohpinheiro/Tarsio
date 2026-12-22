// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Mede memória e latência do núcleo wasm (alvo Node) com uma playlist local: `npm run wasm:node` antes.
// uso: node devtools/measure-memory.cjs tests/wasm-node <lista.m3u> [plain|stream|packed]
//   plain  = load_m3u com a lista inteira (copia tudo para a memória do wasm)
//   stream = load_m3u_begin/push/end em pedaços de 1 MB
//   packed = comprime com Packer e carrega com load_m3u_packed (fluxo do app)
const path = require('path'), fs = require('fs'), zlib = require('zlib'), os = require('os');
const dir = path.resolve(process.argv[2]);
const tmp = path.join(os.tmpdir(), 'wm_' + process.pid);
fs.mkdirSync(tmp, { recursive: true });
for (const f of ['iptv_wasm.js', 'iptv_wasm_bg.wasm']) fs.copyFileSync(path.join(dir, f), path.join(tmp, f));
fs.appendFileSync(path.join(tmp, 'iptv_wasm.js'), '\nexports.__memory = () => wasm.memory;\n');
const wasm = require(path.join(tmp, 'iptv_wasm.js'));
const mem = () => wasm.__memory().buffer.byteLength;
const file = process.argv[3];
let bytes = fs.readFileSync(file);
const mode = process.argv[4] || 'plain';
console.log('wasm mem inicial MB', (mem() / 1048576).toFixed(1));
const e = new wasm.Engine();
let t0 = performance.now();
let res;
if (mode === 'plain') res = e.load_m3u('s1', bytes, null);
else if (mode === 'stream') {
  const bs = bytes; bytes = null;
  e.load_m3u_begin('s1', undefined);
  for (let o = 0; o < bs.length; o += 1 << 20) e.load_m3u_push(bs.subarray(o, o + (1 << 20)));
  res = e.load_m3u_end();
} else {
  const bs = bytes; bytes = null;
  const p = new wasm.Packer(1); const parts = [];
  let t1 = performance.now();
  for (let o = 0; o < bs.length; o += 1 << 20) parts.push(p.push(bs.subarray(o, o + (1 << 20))));
  parts.push(p.finish());
  const gz = Buffer.concat(parts);
  console.log('pack ms', (performance.now() - t1).toFixed(0), 'gz MB', (gz.length / 1048576).toFixed(2), 'wasm mem após pack MB', (mem() / 1048576).toFixed(1));
  t0 = performance.now();
  res = e.load_m3u_packed('s1', gz, undefined);
}
console.log('load ms', (performance.now() - t0).toFixed(0), res.slice(0, 160));
console.log('wasm mem após load MB', (mem() / 1048576).toFixed(1));
const ts = [];
for (const q of ['aurora', 'the', 'filme acao', 'desert road', 'xyz', 'jornal local']) {
  const a = performance.now(); const r = e.search(q, 50);
  ts.push(q + ': ' + (performance.now() - a).toFixed(2) + 'ms n=' + JSON.parse(r).length);
}
console.log('search', ts.join(' | '));
let a = performance.now();
for (let i = 0; i < 20; i++) e.items_page('vod', '', i * 100, 100);
console.log('items_page vod x20 ms', ((performance.now() - a) / 20).toFixed(2));
const cats = JSON.parse(e.categories('vod'));
a = performance.now();
for (let i = 0; i < 20; i++) e.items_page('vod', cats[i % cats.length].id, 0, 100);
console.log('items_page cat x20 ms', ((performance.now() - a) / 20).toFixed(2));
const pj = e.items_page('vod', cats[0].id, 0, 2);
console.log('sample', pj.replace(/https?:\/\/[^"]*/g, 'URL').slice(0, 300));
console.log('wasm mem final MB', (mem() / 1048576).toFixed(1), 'rss MB', (process.memoryUsage().rss / 1048576).toFixed(0));
try { fs.rmSync(tmp, { recursive: true, force: true }); } catch { /* ignora */ }
