import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import https from 'node:https';

/** Extensões que a rota de arquivo local (somente DEV) aceita servir. */
const DEV_FILE_EXT = new Set(['.m3u', '.m3u8', '.xml', '.gz']);

/**
 * Middleware exclusivo de desenvolvimento:
 *  - `/__proxy?url=...&ua=...` repassa GET http/https (contorna CORS no navegador);
 *  - `/__dev/file?path=...` serve um arquivo local do desenvolvedor (.m3u/.m3u8/.xml/.gz).
 * `apply: 'serve'` garante que nada disso exista no build de produção.
 */
function devTools(): Plugin {
  return {
    name: 'tarsio-dev-tools',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/__proxy', (req, res) => {
        const u = new URL(req.url ?? '', 'http://localhost');
        const target = u.searchParams.get('url');
        if (!target || !/^https?:\/\//i.test(target)) {
          res.statusCode = 400;
          res.end('url inválida');
          return;
        }
        const ua = u.searchParams.get('ua') || 'Tarsio-Dev/0.1';
        const doGet = (urlStr: string, hops: number) => {
          const lib = urlStr.startsWith('https:') ? https : http;
          const headers: Record<string, string> = { 'user-agent': ua, accept: '*/*' };
          if (req.headers.range) headers.range = String(req.headers.range);
          const up = lib.get(urlStr, { headers }, (r) => {
            const loc = r.headers.location;
            if (r.statusCode && r.statusCode >= 300 && r.statusCode < 400 && loc && hops < 5) {
              r.resume();
              doGet(new URL(loc, urlStr).toString(), hops + 1);
              return;
            }
            const h = { ...r.headers } as Record<string, string | string[] | undefined>;
            h['access-control-allow-origin'] = '*';
            delete h['content-security-policy'];
            const ctype = String(r.headers['content-type'] ?? '').toLowerCase();
            const isManifest = /mpegurl/.test(ctype) || /\.m3u8(\?|$)/i.test(urlStr);
            if (!isManifest) {
              res.writeHead(r.statusCode ?? 502, h as http.OutgoingHttpHeaders);
              r.pipe(res);
              return;
            }
            // manifesto HLS: reescreve URIs relativas/absolutas para continuarem passando pelo proxy
            const chunks: Buffer[] = [];
            r.on('data', (c: Buffer) => chunks.push(c));
            r.on('end', () => {
              const toProxy = (u: string) =>
                '/__proxy?url=' + encodeURIComponent(new URL(u, urlStr).toString()) + '&ua=' + encodeURIComponent(ua);
              const text = Buffer.concat(chunks).toString('utf8');
              const body = text
                .split(/\r?\n/)
                .map((line) => {
                  if (!line.trim()) return line;
                  if (line.startsWith('#')) return line.replace(/URI="([^"]+)"/g, (_m, u: string) => `URI="${toProxy(u)}"`);
                  return toProxy(line.trim());
                })
                .join('\n');
              delete h['content-length'];
              delete h['content-encoding'];
              res.writeHead(r.statusCode ?? 200, h as http.OutgoingHttpHeaders);
              res.end(body);
            });
          });
          up.on('error', (e) => {
            if (!res.headersSent) res.statusCode = 502;
            res.end(String(e.message));
          });
          res.on('close', () => up.destroy());
        };
        doGet(target, 0);
      });

      server.middlewares.use('/__dev/file', (req, res) => {
        const u = new URL(req.url ?? '', 'http://localhost');
        const p = u.searchParams.get('path') ?? '';
        const ext = path.extname(p).toLowerCase();
        if (!p || !DEV_FILE_EXT.has(ext) || !fs.existsSync(p) || !fs.statSync(p).isFile()) {
          res.statusCode = 404;
          res.end('arquivo não encontrado ou extensão não permitida');
          return;
        }
        res.setHeader('content-type', 'application/octet-stream');
        res.setHeader('content-length', String(fs.statSync(p).size));
        fs.createReadStream(p).pipe(res);
      });
    },
  };
}

export default defineConfig({
  base: './',
  plugins: [devTools()],
  server: { port: 5173, strictPort: false, host: '127.0.0.1' },
  build: {
    target: 'es2017',
    outDir: 'dist',
    assetsInlineLimit: 0,
    chunkSizeWarningLimit: 2500,
    rollupOptions: {
      output: {
        // Tizen carrega por file://, onde <script type="module"> é bloqueado: saída clássica (IIFE).
        format: 'iife',
        inlineDynamicImports: true,
      },
    },
  },
  test: {
    include: ['tests/**/*.test.ts'],
    environment: 'node',
  },
});
