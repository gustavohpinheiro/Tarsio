import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import https from 'node:https';
import { lookupFor, proxyErrorKind } from './devtools/dev-dns';

/** Extensões que a rota de arquivo local (somente DEV) aceita servir. */
const DEV_FILE_EXT = new Set(['.m3u', '.m3u8', '.xml', '.gz']);

/**
 * Middleware exclusivo de desenvolvimento:
 *  - `/__proxy?url=...&ua=...&dns=...` repassa GET http/https (contorna CORS no navegador; `dns` escolhe o resolvedor);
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
        // `dns`: '' (sistema) | google | cloudflare | ip:<ipv4> | doh:<url>; vale para o 1º pedido e TODOS os redirecionamentos
        const dnsParam = u.searchParams.get('dns') || '';
        const lookup = lookupFor(dnsParam);
        // log sem credenciais: só host e tipo de erro (o caminho carrega usuário/senha em listas Xtream)
        const hostOf = (s: string) => {
          try {
            return new URL(s).host;
          } catch {
            return '?';
          }
        };
        const fail = (urlStr: string, e: unknown) => {
          const kind = proxyErrorKind(e);
          const code = (e as { code?: string }).code ?? (e as Error).message;
          console.warn(`[proxy] 502 ${kind} host=${hostOf(urlStr)} err=${code} dns=${dnsParam || 'sistema'}`);
          if (!res.headersSent) {
            res.statusCode = 502;
            res.setHeader('x-tn-error', kind);
            res.setHeader('access-control-allow-origin', '*');
            res.setHeader('access-control-expose-headers', 'x-tn-error');
          }
          res.end(`erro ao acessar ${hostOf(urlStr)}: ${kind}`);
        };
        const doGet = (urlStr: string, hops: number) => {
          const lib = urlStr.startsWith('https:') ? https : http;
          const headers: Record<string, string> = { 'user-agent': ua, accept: '*/*' };
          if (req.headers.range) headers.range = String(req.headers.range);
          // requisição condicional (notas do IMDb: ETag / Last-Modified)
          if (req.headers['if-none-match']) headers['if-none-match'] = String(req.headers['if-none-match']);
          if (req.headers['if-modified-since']) headers['if-modified-since'] = String(req.headers['if-modified-since']);
          const opts: http.RequestOptions = { headers, timeout: 25_000 };
          if (lookup) opts.lookup = lookup;
          const up = lib.get(urlStr, opts, (r) => {
            const loc = r.headers.location;
            if (r.statusCode && r.statusCode >= 300 && r.statusCode < 400 && loc && hops < 8) {
              r.resume();
              doGet(new URL(loc, urlStr).toString(), hops + 1);
              return;
            }
            if ((r.statusCode ?? 200) >= 400) console.warn(`[proxy] ${r.statusCode} host=${hostOf(urlStr)} dns=${dnsParam || 'sistema'}`);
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
            // manifesto HLS: reescreve URIs relativas/absolutas para continuarem passando pelo proxy (mantendo ua e dns)
            const chunks: Buffer[] = [];
            r.on('data', (c: Buffer) => chunks.push(c));
            r.on('end', () => {
              const toProxy = (x: string) =>
                '/__proxy?url=' +
                encodeURIComponent(new URL(x, urlStr).toString()) +
                '&ua=' +
                encodeURIComponent(ua) +
                (dnsParam ? '&dns=' + encodeURIComponent(dnsParam) : '');
              const text = Buffer.concat(chunks).toString('utf8');
              const body = text
                .split(/\r?\n/)
                .map((line) => {
                  if (!line.trim()) return line;
                  if (line.startsWith('#')) return line.replace(/URI="([^"]+)"/g, (_m, x: string) => `URI="${toProxy(x)}"`);
                  return toProxy(line.trim());
                })
                .join('\n');
              delete h['content-length'];
              delete h['content-encoding'];
              res.writeHead(r.statusCode ?? 200, h as http.OutgoingHttpHeaders);
              res.end(body);
            });
          });
          up.on('timeout', () => up.destroy(Object.assign(new Error('timeout'), { code: 'ETIMEDOUT' })));
          up.on('error', (e) => fail(urlStr, e));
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
