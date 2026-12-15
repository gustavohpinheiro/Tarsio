import { createServer } from 'vite';

const old = `<programme channel="guide" start="20200101000000 +0000" stop="20200101010000 +0000"><title>${'x'.repeat(970)}</title></programme>`;
const block = old.repeat(16);
const repeats = 3200;
const date = (n) => new Date(n * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const now = Math.floor(Date.now() / 1000);
const start = `<tv><channel id="guide"><display-name>Canal Teste</display-name></channel><programme channel="guide" start="${date(now - 600)}" stop="${date(now + 3600)}"><title>Programa atual</title></programme>`;
const end = '</tv>';
const server = await createServer({ configFile: false, define: { __TN_TEST__: JSON.stringify({}) },
  plugins: [{ name: 'epg-stream-test', configureServer(vite) {
    vite.middlewares.use('/__epg_bench', (_req, res) => { res.setHeader('content-type', 'text/html'); res.end('<!doctype html><title>EPG benchmark</title><body>iniciando<script>window.__TN_TEST__={}</script><script type="module" src="/tests/epg-stream-bench.ts"></script></body>'); });
    vite.middlewares.use('/__synthetic_epg', (req, res) => {
      if (req.headers['if-none-match'] === '"synthetic-v1"') { res.writeHead(304, { ETag: '"synthetic-v1"' }); res.end(); return; }
      const slow = (req.url ?? '').includes('slow=1');
      const count = slow ? 100 : repeats;
      res.writeHead(200, { 'Content-Type': 'application/xml', ETag: '"synthetic-v1"', 'Content-Length': Buffer.byteLength(start) + Buffer.byteLength(block) * count + Buffer.byteLength(end) });
      res.write(start); let sent = 0;
      const pump = () => { while (sent++ < count) { if (!res.write(block)) { res.once('drain', () => slow ? setTimeout(pump, 5) : pump()); return; } if (slow) { setTimeout(pump, 5); return; } } res.end(end); };
      pump();
    });
  } }], server: { host: '127.0.0.1', port: 5199, strictPort: true } });
await server.listen();
console.log(`EPG benchmark: http://127.0.0.1:5199/__epg_bench (${Buffer.byteLength(block) * repeats} bytes)`);
