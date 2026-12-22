// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Teste na TV do desenvolvedor: serve SÓ a playlist de `.tarsio-local/teste.env` na rede local e gera o
// build de teste que já abre com ela. Uso: `node scripts/teste-tv.mjs [ip-do-pc] [porta]`.
// Fica rodando (o servidor precisa estar no ar enquanto a TV baixa a lista). Nunca imprime a chave.
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const envFile = path.resolve(root, '../../../.tarsio-local/teste.env');
const env = Object.fromEntries(
  fs
    .readFileSync(envFile, 'utf8')
    .split(/\r?\n/)
    .filter((l) => l.includes('=') && !l.trim().startsWith('#'))
    .map((l) => [l.slice(0, l.indexOf('=')).trim(), l.slice(l.indexOf('=') + 1).trim()]),
);
const file = env.TEST_PLAYLIST;
if (!file || !fs.existsSync(file)) {
  console.error('TEST_PLAYLIST ausente ou inexistente em .tarsio-local/teste.env');
  process.exit(1);
}
const lanIp =
  process.argv[2] ||
  Object.values(os.networkInterfaces())
    .flat()
    .find((a) => a && a.family === 'IPv4' && !a.internal && a.address.startsWith('192.168.'))?.address;
const port = Number(process.argv[3] || 8765);
const url = `http://${lanIp}:${port}/playlist.m3u`;

if (!process.env.TN_SKIP_BUILD) {
  execSync('npx vite build --mode teste', { cwd: root, stdio: 'inherit', env: { ...process.env, TN_TEST_PLAYLIST_URL: url } });
  execSync('node scripts/package-tizen.mjs', { cwd: root, stdio: 'inherit' });
}

http
  .createServer((req, res) => {
    const who = req.socket.remoteAddress;
    if ((req.url || '').split('?')[0] !== '/playlist.m3u') {
      res.writeHead(404).end();
      return;
    }
    console.log(`[playlist] ${req.method} de ${who}`);
    res.writeHead(200, {
      'content-type': 'audio/x-mpegurl; charset=utf-8',
      'content-length': fs.statSync(file).size,
      'access-control-allow-origin': '*',
      'cache-control': 'no-store',
    });
    if (req.method === 'HEAD') res.end();
    else fs.createReadStream(file).pipe(res);
  })
  .listen(port, '0.0.0.0', () => console.log(`Playlist de teste em ${url} (Ctrl+C para parar)`));
