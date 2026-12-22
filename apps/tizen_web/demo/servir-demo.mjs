// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Serves the free demo playlist locally so the app can load it (no dependencies, Node 20+).
//   npm run demo                 -> http://127.0.0.1:8765/lista-demo.m3u
//   npm run demo -- --port 9000
// The playlist uses relative paths (covers/, logos/, epg.xml); they are rewritten to absolute
// URLs of this server. The XMLTV guide is generated on the fly around the current time.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, join, normalize, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gerarEpg } from './epg-demo.mjs';

const root = dirname(fileURLToPath(import.meta.url));
const portArg = process.argv.indexOf('--port');
const port = portArg > 0 ? Number(process.argv[portArg + 1]) : Number(process.env.DEMO_PORT || 8765);
const types = { '.png': 'image/png', '.svg': 'image/svg+xml', '.xml': 'application/xml; charset=utf-8', '.m3u': 'audio/x-mpegurl; charset=utf-8' };

export function iniciarDemo(listenPort = port) {
  const server = createServer(async (req, res) => {
    const cors = { 'Access-Control-Allow-Origin': '*', 'Cache-Control': 'no-store' };
    const path = decodeURIComponent((req.url || '/').split('?')[0]);
    try {
      const base = `http://${req.headers.host || `127.0.0.1:${listenPort}`}`;
      if (path === '/lista-demo.m3u') {
        const text = (await readFile(join(root, 'lista-demo.m3u'), 'utf8'))
          .replace(/(tvg-logo=")((?:covers|logos)\/)/g, `$1${base}/$2`)
          .replace(/url-tvg="epg\.xml"/, `url-tvg="${base}/epg.xml"`);
        res.writeHead(200, { ...cors, 'Content-Type': types['.m3u'] }).end(text);
      } else if (path === '/epg.xml') {
        res.writeHead(200, { ...cors, 'Content-Type': types['.xml'] }).end(gerarEpg());
      } else if (/^\/(covers|logos)\/[\w.-]+\.png$/.test(path) && !normalize(path).includes('..' + sep)) {
        const body = await readFile(join(root, path));
        res.writeHead(200, { ...cors, 'Content-Type': types['.png'] }).end(body);
      } else {
        res.writeHead(404, cors).end('not found');
      }
    } catch {
      res.writeHead(404, cors).end('not found');
    }
  });
  return new Promise((resolve) => server.listen(listenPort, '127.0.0.1', () => resolve(server)));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  await iniciarDemo();
  console.log(`Tarsio demo playlist: http://127.0.0.1:${port}/lista-demo.m3u (guide: /epg.xml)`);
}
