import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import https from 'node:https';
import { lookupFor, proxyErrorKind } from './devtools/dev-dns';

/** Extensões que a rota de arquivo local (somente DEV) aceita servir. */
const DEV_FILE_EXT = new Set(['.m3u', '.m3u8', '.xml', '.gz']);

/** Raiz do repositório (este arquivo fica em apps/tizen_web). */
const REPO_ROOT = path.resolve(__dirname, '../../..');
const DEV_ENV_FILE = path.join(REPO_ROOT, '.tarsio-local', 'teste.env');

/** Lê `CHAVE=valor` (com `#` de comentário e aspas opcionais) de um arquivo `.env`; `null` se não existir. */
function parseEnvFile(filePath: string): Record<string, string> | null {
  let txt: string;
  try {
    txt = fs.readFileSync(filePath, 'utf8');
  } catch {
    return null;
  }
  const out: Record<string, string> = {};
  for (const raw of txt.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith('#')) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    let v = line.slice(eq + 1).trim();
    if ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("'") && v.endsWith("'"))) v = v.slice(1, -1);
    out[line.slice(0, eq).trim()] = v;
  }
  return out;
}

function readDevEnv(): Record<string, string> | null {
  return parseEnvFile(DEV_ENV_FILE);
}

/**
 * Lê a chave embutida do TMDb (`TARSIO_TMDB_KEY`) do ambiente de build ou de `.tarsio-local/*.env`.
 * Nunca imprime nem versiona o valor. Nos testes (Vitest), fica vazia por padrão.
 */
function readEmbeddedTmdbKey(): string {
  if (process.env.VITEST) return '';
  const direct = (process.env.TARSIO_TMDB_KEY ?? '').trim();
  if (direct) return direct;
  const dir = path.join(REPO_ROOT, '.tarsio-local');
  try {
    const files = fs.readdirSync(dir).filter((f) => f.endsWith('.env')).sort();
    for (const f of files) {
      const env = parseEnvFile(path.join(dir, f));
      const v = (env?.TARSIO_TMDB_KEY ?? '').trim();
      if (v) return v;
    }
  } catch {
    /* sem .tarsio-local: segue sem chave embutida */
  }
  return '';
}

/** Só aceita pedidos vindos do próprio computador (socket local e cabeçalho Host local). */
function isLocalRequest(req: http.IncomingMessage): boolean {
  const addr = req.socket.remoteAddress ?? '';
  if (!(addr === '127.0.0.1' || addr === '::1' || addr === '::ffff:127.0.0.1')) return false;
  const host = String(req.headers.host ?? '').replace(/:\d+$/, '').replace(/^\[|\]$/g, '');
  return host === 'localhost' || host === '127.0.0.1' || host === '::1';
}

/**
 * Middleware exclusivo de desenvolvimento:
 *  - `/__proxy?url=...&ua=...&dns=...` repassa GET http/https (contorna CORS no navegador; `dns` escolhe o resolvedor);
 *  - `/__dev/file?path=...` serve um arquivo local do desenvolvedor (.m3u/.m3u8/.xml/.gz);
 *  - `/__dev/config` e `/__dev/playlist`: configuração local de testes (`.tarsio-local/teste.env`: chave do TMDb e
 *    playlist de teste). Só localhost; 404 se o arquivo não existir. Nunca registram o conteúdo.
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
          // API do TMDb com token v4 (Authorization: Bearer): só repassa para esse host
          if (req.headers.authorization && hostOf(urlStr) === 'api.themoviedb.org') headers.authorization = String(req.headers.authorization);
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

      server.middlewares.use('/__dev/config', (req, res) => {
        const env = isLocalRequest(req) ? readDevEnv() : null;
        if (!env) {
          res.statusCode = 404;
          res.end();
          return;
        }
        const pl = env.TEST_PLAYLIST ?? '';
        const hasPlaylist = !!pl && DEV_FILE_EXT.has(path.extname(pl).toLowerCase()) && fs.existsSync(pl) && fs.statSync(pl).isFile();
        res.setHeader('content-type', 'application/json');
        res.setHeader('cache-control', 'no-store');
        res.end(JSON.stringify({ tmdbKey: env.TMDB_API_KEY ?? '', playlistName: pl ? path.basename(pl) : '', hasPlaylist }));
      });

      server.middlewares.use('/__dev/playlist', (req, res) => {
        const env = isLocalRequest(req) ? readDevEnv() : null;
        const p = env?.TEST_PLAYLIST ?? '';
        if (!env || !p || !DEV_FILE_EXT.has(path.extname(p).toLowerCase()) || !fs.existsSync(p) || !fs.statSync(p).isFile()) {
          res.statusCode = 404;
          res.end();
          return;
        }
        res.setHeader('content-type', 'application/octet-stream');
        res.setHeader('content-length', String(fs.statSync(p).size));
        res.setHeader('cache-control', 'no-store');
        fs.createReadStream(p).pipe(res);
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

/**
 * Build de teste para a TV do desenvolvedor (`vite build --mode teste`): embute a URL da playlist de
 * teste servida na rede local (`TN_TEST_PLAYLIST_URL`, posta por `scripts/teste-tv.mjs`) e a chave do
 * TMDb de `.tarsio-local/teste.env`. Só sai em `dist/` (ignorado pelo Git); nos demais modos é `null`.
 */
function testConfig(mode: string): { playlistUrl: string; playlistName: string; tmdbKey: string } | null {
  if (mode !== 'teste') return null;
  const env = readDevEnv() ?? {};
  return {
    playlistUrl: process.env.TN_TEST_PLAYLIST_URL ?? '',
    playlistName: env.TEST_PLAYLIST ? path.basename(env.TEST_PLAYLIST) : 'teste.m3u',
    tmdbKey: env.TMDB_API_KEY ?? '',
  };
}

export default defineConfig(({ mode }) => ({
  base: './',
  plugins: [devTools()],
  worker: { format: 'iife', rollupOptions: { output: { inlineDynamicImports: true } } },
  define: {
    __TN_TEST__: JSON.stringify(testConfig(mode)),
    __TN_TMDB_KEY__: JSON.stringify(readEmbeddedTmdbKey()),
  },
  // Capturas incluem perfis Chrome e cópias de referência: observá-las sobrecarrega o Vite
  // e pode manter a transferência do wasm aberta indefinidamente durante o desenvolvimento.
  server: { port: 5173, strictPort: false, host: '127.0.0.1', watch: { ignored: ['**/.capturas/**'] } },
  build: {
    target: 'es2017',
    // `es2017` não é alvo de CSS: sem isto o minificador junta top/right/bottom/left em `inset`, que o
    // Chromium 85 da Tizen 6.5 não entende (o player ficava 0x0 e a barra de controle saía da tela).
    // chrome56 = Tizen 4.0, a TV mais antiga suportada.
    cssTarget: 'chrome56',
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
    maxWorkers: 2,
    minWorkers: 1,
    testTimeout: 30_000,
    hookTimeout: 30_000,
  },
}));
