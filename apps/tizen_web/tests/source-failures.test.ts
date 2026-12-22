// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { createServer, type Server } from 'node:http';
import { createSocket, type Socket as DatagramSocket } from 'node:dgram';
import { Resolver } from 'node:dns/promises';
import { createRequire } from 'node:module';
import { gzipSync } from 'node:zlib';
import type { AddressInfo, Socket } from 'node:net';
import { Core } from '../src/core/engine';
import { Net, type FetchOpts } from '../src/core/net';
import { SourceLoader, type StatusEvent } from '../src/core/sources';
import { EpgManager } from '../src/core/epg';
import { TmdbManager } from '../src/core/tmdb';
import { ImdbManager } from '../src/core/imdb';
import { EffectExecutor } from '../src/core/effects';
import { diagnosticKey } from '../src/core/errors';
import { epgErrorText, setLang, sourceFailureText } from '../src/ui/strings';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { EngineApi, SourceRecord } from '../src/types';

const wasm = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };
const valid = '#EXTM3U\n#EXTINF:-1,Canal anterior\nhttp://example.invalid/1.ts\n';

class FastNet extends Net {
  timeoutMs = 10_000;
  override fetchBytes(url: string, options: FetchOpts = {}): Promise<Uint8Array> {
    return super.fetchBytes(url, { ...options, timeoutMs: this.timeoutMs });
  }
  override fetchStream(url: string, options: FetchOpts, onChunk: (chunk: Uint8Array) => void | Promise<void>): Promise<number> {
    return super.fetchStream(url, { ...options, timeoutMs: this.timeoutMs }, onChunk);
  }
}

describe('atualização de fonte com servidor HTTP real e núcleo WASM', () => {
  let server: Server;
  let base: string;
  let refused: string;
  let dnsServer: DatagramSocket;
  let resolver: Resolver;
  let mode = 'ok';
  let accepted: (() => void) | undefined;
  let stageAccepted: (() => void) | undefined;
  const sockets = new Set<Socket>();
  let logs: string[] = [];
  beforeEach(() => {
    logs = [];
    for (const method of ['log', 'info', 'warn', 'error', 'debug'] as const) {
      const original = console[method].bind(console);
      vi.spyOn(console, method).mockImplementation((...args: unknown[]) => {
        logs.push(args.map(value => {
          if (value instanceof Error) return value.stack ?? value.message;
          try { return typeof value === 'string' ? value : JSON.stringify(value) ?? String(value); }
          catch { return String(value); }
        }).join(' '));
        original(...args);
      });
    }
  });
  afterEach(() => {
    vi.restoreAllMocks();
    expect(logs.join('\n')).not.toContain('SEGREDO');
  });
  beforeAll(async () => {
    server = createServer((req, res) => {
      accepted?.(); accepted = undefined;
      if (mode === 'silencio') return;
      if (mode === 'cabecalhos') { res.writeHead(200); res.flushHeaders(); return; }
      if (mode === 'corpo') { res.writeHead(200); res.write('#EXTM3U\n'); return; }
      if (mode === 'enorme') { res.writeHead(200, { 'Content-Length': String(512 * 1024 * 1024 + 1) }); res.flushHeaders(); return; }
      if (mode === 'reset') { res.writeHead(200); res.write('#EXTM3U\n'); setTimeout(() => res.destroy(), 10); return; }
      if (mode === 'truncado') { res.writeHead(200, { 'Content-Length': '200' }); res.end('#EXTM3U\n'); return; }
      if (mode === 'loop') { res.writeHead(302, { Location: '/lista' }); res.end(); return; }
      if (/^\d+$/.test(mode)) { res.writeHead(Number(mode)); res.end(); return; }
      if (mode === 'bom') { res.writeHead(200); res.end(Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from(valid)])); return; }
      if (mode === 'epg-bom') { res.writeHead(200); res.end(Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from('<tv><channel id="a"><display-name>Canal</display-name></channel></tv>')])); return; }
      if (mode === 'epg-latin1') { res.writeHead(200); res.end(Buffer.from('<tv><channel id="a"><display-name>Notícias</display-name></channel></tv>', 'latin1')); return; }
      if (mode === 'latin1') { res.writeHead(200); res.end(Buffer.from('#EXTM3U\n#EXTINF:-1,Notícias\nhttp://example.invalid/1.ts\n', 'latin1')); return; }
      if (mode === 'gzip-truncado') { const gz = gzipSync('<tv><channel id="a"/></tv>'); res.writeHead(200); res.end(gz.subarray(0, gz.length - 8)); return; }
      if (mode.startsWith('lento-')) {
        const params = new URL(req.url ?? '/', 'http://localhost').searchParams;
        const action = params.get('action');
        const file = params.get('arquivo') ?? '';
        const body = mode === 'lento-m3u' ? valid : mode === 'lento-epg' ? '<tv><channel id="a"><display-name>Canal</display-name></channel></tv>'
          : mode === 'lento-tmdb' ? '{"images":{}}'
          : mode === 'lento-imdb' ? (file.includes('akas') ? 'titleId\tordering\ttitle\tregion\tlanguage\n'
            : file.includes('basics') ? 'tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\ntt0000001\tmovie\tFilme\tFilme\t0\t2020\n'
            : 'tconst\taverageRating\tnumVotes\ntt0000001\t7.0\t100\n')
          : action === 'auth' ? '{"user_info":{"auth":1}}' : action === 'get_live_streams' ? '[{"name":"Canal","stream_id":1}]' : '[]';
        const bytes = Buffer.from(body.padEnd(2048, ' '));
        res.writeHead(200, { 'Content-Length': bytes.length }); res.write(bytes.subarray(0, 1024));
        setTimeout(() => res.end(bytes.subarray(1024)), 1000); return;
      }
      if (mode.startsWith('xtream-')) {
        const action = new URL(req.url ?? '/', 'http://localhost').searchParams.get('action');
        if (mode === 'xtream-stage-stall' && action === 'get_series') {
          res.writeHead(200); res.write('['); stageAccepted?.(); stageAccepted = undefined; return;
        }
        const body = action === 'auth' ? (mode === 'xtream-incompleto' ? '{}' : '{"user_info":{"auth":1}}')
          : action === 'get_series' && mode === 'xtream-invalido' ? '{inválido'
          : action === 'get_live_streams' ? '[{"name":"Canal","stream_id":1}]' : '[]';
        res.writeHead(200); res.end(body); return;
      }
      res.writeHead(200); res.end(mode === 'ok' ? valid : mode === 'ok-new' ? valid.replace('Canal anterior', 'Canal novo') : mode === 'epg-ok' || mode === 'epg-new' ? `<tv><channel id="a"><display-name>Canal</display-name></channel><programme channel="a" start="20250101000000 +0000" stop="20300101000000 +0000"><title>${mode === 'epg-ok' ? 'Anterior' : 'Novo'}</title></programme></tv>` : mode === 'html' ? '<html>Erro</html>' : mode === 'vazio' ? '' : '#EXTM3U\n#EXTINF:-1,sem URL\n');
    });
    server.on('connection', socket => { sockets.add(socket); socket.on('close', () => sockets.delete(socket)); });
    await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
    base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    const closed = createServer();
    await new Promise<void>(resolve => closed.listen(0, '127.0.0.1', resolve));
    refused = `http://127.0.0.1:${(closed.address() as AddressInfo).port}/lista`;
    await new Promise<void>(resolve => closed.close(() => resolve()));
    dnsServer = createSocket('udp4');
    dnsServer.on('message', (query, remote) => {
      if (query.length < 12) return;
      const answer = Buffer.from(query);
      answer.writeUInt16BE(0x8183, 2); // resposta NXDOMAIN, mesma pergunta
      answer.writeUInt16BE(0, 6); answer.writeUInt16BE(0, 8);
      dnsServer.send(answer, remote.port, remote.address);
    });
    await new Promise<void>(resolve => dnsServer.bind(0, '127.0.0.1', resolve));
    resolver = new Resolver(); resolver.setServers([`127.0.0.1:${dnsServer.address().port}`]);
  });
  afterAll(async () => {
    for (const socket of sockets) socket.destroy();
    await new Promise<void>(resolve => server.close(() => resolve()));
    await new Promise<void>(resolve => dnsServer.close(() => resolve()));
  });

  function nonexistentDns(): Promise<never> {
    return resolver.resolve4('fonte.invalid').then(() => { throw new Error('DNS respondeu indevidamente'); });
  }

  function faultNet(): FastNet {
    return new FastNet({ fetchImpl: (url, init) => {
      if (mode === 'dns') return nonexistentDns();
      return fetch(mode === 'recusado' ? refused : url, init as RequestInit) as never;
    } });
  }

  function measure(flow: string, failure: string, start: number): void {
    if (process.env.FALHAS_MEDIR === '1') console.log(`TEMPO ${flow} ${failure} ${(performance.now() - start).toFixed(1)}`);
  }

  it.each(['auth', 'forbidden', 'removed', 'rate_limited', 'provider_down', 'dns', 'timeout', 'network', 'playlist_invalid', 'unknown'])
  ('localiza o aviso %s e conserva o código nos três idiomas', code => {
    const messages = (['pt-BR', 'en', 'es'] as const).map(lang => {
      setLang(lang); return sourceFailureText('Lista', 'HTTP 500', code);
    });
    setLang('pt-BR');
    expect(new Set(messages).size).toBe(3);
    for (const text of messages) expect(text).toContain(`[${code}]`);
  });

  it.each(['epg_invalid_xml', 'epg_io_error', 'HTTP 500', 'falha de DNS', 'tempo esgotado'])
  ('localiza o erro EPG %s nos três idiomas com código', error => {
    const raw = new wasm.Engine();
    const messages = (['pt-BR', 'en', 'es'] as const).map(lang => { setLang(lang); return epgErrorText(error, raw); });
    setLang('pt-BR'); raw.free();
    expect(new Set(messages).size).toBe(3);
    for (const text of messages) expect(text).toMatch(/\[[a-z_]+\]$/);
  });

  it.each([401, 403, 404, 429, 500, 503])('teste de chave TMDb não relata sucesso em HTTP %i', async code => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const net = new Net({ fetchImpl: (_url, init) => fetch(`${base}/lista`, init as RequestInit) as never });
    const tmdb = new TmdbManager({ core, net, store: new Store(new MemoryKV()), imdb: {} as ImdbManager, nowSec: () => 100, embeddedKey: '' });
    mode = String(code);
    const start = performance.now(); const result = await tmdb.testKey('SEGREDO'); measure('tmdb', String(code), start);
    expect(result.ok).toBe(false);
    expect(result.error).toBeTruthy(); expect(result.error).not.toContain('SEGREDO');
    expect(result.error).toContain(`[${({ 401: 'auth', 403: 'forbidden', 404: 'removed', 429: 'rate_limited', 500: 'provider_down', 503: 'provider_down' } as Record<number, string>)[code]}]`);
    raw.free();
  });

  it('teste de chave TMDb rejeita HTML com status 200', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const net = new Net({ fetchImpl: (_url, init) => fetch(`${base}/lista`, init as RequestInit) as never });
    const tmdb = new TmdbManager({ core, net, store: new Store(new MemoryKV()), imdb: {} as ImdbManager, nowSec: () => 100, embeddedKey: '' });
    mode = 'html'; const start = performance.now();
    expect((await tmdb.testKey('SEGREDO')).ok).toBe(false); measure('tmdb', 'html', start);
    raw.free();
  });

  it.each(['dns', 'recusado', 'reset', 'truncado', 'loop', 'enorme'])('teste de chave TMDb termina sem sucesso em %s', async failure => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const net = new Net({ fetchImpl: (_url, init) => mode === 'dns'
      ? nonexistentDns()
      : fetch(mode === 'recusado' ? refused : `${base}/lista`, init as RequestInit) as never });
    const tmdb = new TmdbManager({ core, net, store: new Store(new MemoryKV()), imdb: {} as ImdbManager, nowSec: () => 100, embeddedKey: '' });
    mode = failure;
    const start = performance.now(); const result = await tmdb.testKey('SEGREDO'); measure('tmdb', failure, start);
    expect(result.ok).toBe(false); expect(result.error).toBeTruthy(); expect(result.error).not.toContain('SEGREDO');
    expect(result.error).toMatch(/\[[a-z_]+\]$/);
    if (failure === 'dns') expect(result.error).toContain('[dns]');
    if (failure === 'recusado') expect(result.error).toContain('[network]');
    raw.free();
  }, 120000);

  it.each([401, 403, 404, 429, 500, 503])('falha HTTP %i nas notas não publica dados parciais', async code => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('i', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Filme\nhttp://example.invalid/movie/u/p/1.mp4\n'), null);
    const blobs = new MemoryBlobStore(); const store = new Store(new MemoryKV());
    const net = new Net({ fetchImpl: (_url, init) => fetch(`${base}/lista`, init as RequestInit) as never });
    const imdb = new ImdbManager({ core, net, blobs, store, nowSec: () => 100, localDir: () => '' });
    const before = raw.counts(); mode = String(code);
    const start = performance.now(); await imdb.run({ redo: false, full: true, ratings: false }); measure('imdb', String(code), start);
    expect(imdb.state.running).toBe(false); expect(imdb.state.error).toBe(`HTTP ${code}`);
    expect(imdb.meta.updatedAt).toBe(0); expect(raw.counts()).toEqual(before);
    const text = sourceFailureText('IMDb', imdb.state.error!, diagnosticKey(raw, imdb.state.error!));
    expect(text).toContain('IMDb'); expect(text).toMatch(/\[[a-z_]+\]$/);
    raw.free();
  });

  it.each(['gzip-truncado', 'html', 'dns', 'recusado', 'reset', 'truncado', 'loop'])('%s nas notas falha sem publicar resultado parcial', async failure => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('i', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Filme\nhttp://example.invalid/movie/u/p/1.mp4\n'), null);
    const net = new Net({ fetchImpl: (_url, init) => mode === 'dns'
      ? nonexistentDns()
      : fetch(mode === 'recusado' ? refused : `${base}/lista`, init as RequestInit) as never });
    const imdb = new ImdbManager({ core, net, blobs: new MemoryBlobStore(), store: new Store(new MemoryKV()), nowSec: () => 100, localDir: () => '' });
    const before = raw.counts(); mode = failure;
    const start = performance.now(); await imdb.run({ redo: false, full: true, ratings: false }); measure('imdb', failure, start);
    expect(imdb.state.running).toBe(false); expect(imdb.state.error).toBeTruthy();
    expect(imdb.meta.updatedAt).toBe(0); expect(raw.counts()).toEqual(before);
    raw.free();
  }, 120000);

  it('TMDb e notas encerram espera por cabeçalhos ou corpo no prazo de produção', async () => {
    const connections = new Set<Socket>();
    const stalled = createServer((req, res) => {
      if (req.url === '/silencio') return;
      res.writeHead(200); res.flushHeaders();
      if (req.url === '/corpo') res.write('x');
    });
    stalled.on('connection', socket => { connections.add(socket); socket.on('close', () => connections.delete(socket)); });
    await new Promise<void>(resolve => stalled.listen(0, '127.0.0.1', resolve));
    const url = `http://127.0.0.1:${(stalled.address() as AddressInfo).port}`;
    try {
      await Promise.all(['silencio', 'cabecalhos', 'corpo'].flatMap(failure => ['tmdb', 'imdb'].map(async flow => {
        const raw = new wasm.Engine();
        try {
          const core = new Core(raw, () => '');
          raw.load_m3u('i', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Filme\nhttp://example.invalid/movie/u/p/1.mp4\n'), null);
          const before = raw.counts();
          const net = new Net({ fetchImpl: (_url, init) => fetch(`${url}/${failure}`, init as RequestInit) as never });
          const start = performance.now();
          if (flow === 'tmdb') {
            const manager = new TmdbManager({ core, net, store: new Store(new MemoryKV()), imdb: {} as ImdbManager, nowSec: () => 100, embeddedKey: '' });
            const result = await manager.testKey('SEGREDO');
            expect(result.ok).toBe(false); expect(result.error).not.toContain('SEGREDO');
          } else {
            const manager = new ImdbManager({ core, net, blobs: new MemoryBlobStore(), store: new Store(new MemoryKV()), nowSec: () => 100, localDir: () => '' });
            await manager.run({ redo: false, full: true, ratings: false });
            expect(manager.state.error).toBeTruthy(); expect(manager.meta.updatedAt).toBe(0);
          }
          measure(flow, failure, start);
                              expect(raw.counts()).toEqual(before);
        } finally { raw.free(); }
      })));
    } finally {
      for (const socket of connections) socket.destroy();
      await new Promise<void>(resolve => stalled.close(() => resolve()));
    }
  }, 120000);

  it.each(['bom', 'latin1'])('aceita lista com %s sem perder canais', async encoding => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const loader = new SourceLoader({ core, blobs: new MemoryBlobStore(), net: new FastNet(), store: new Store(new MemoryKV()),
      nowSec: () => 100, onStatus: () => {}, onEpgUrls: () => {} });
    const source: SourceRecord = { id: 'enc', name: 'Teste', kind: 'm3u_url', url: `${base}/lista`, username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    mode = encoding;
    await expect(loader.refresh(source)).resolves.toMatchObject({ live: 1 });
    expect(core.page('live', '', 0, 1).items).toHaveLength(1);
    raw.free();
  });

  it('servidor alternativo que falha: tenta o principal em sequência e a atualização dá certo', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const store = new Store(new MemoryKV());
    const hits: string[] = [];
    const net = new Net({ fetchImpl: (url, init) => { hits.push(url); return fetch(url.startsWith('http://127.0.0.1:1/') ? refused : url, init as RequestInit) as never; } });
    store.save('prefs', { altServers: { alt: '127.0.0.1:1' } });
    const loader = new SourceLoader({ core, blobs: new MemoryBlobStore(), net, store, nowSec: () => 100, onStatus: () => {}, onEpgUrls: () => {} });
    const source: SourceRecord = { id: 'alt', name: 'Teste', kind: 'm3u_url', url: `${base}/lista`, username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    mode = 'ok';
    await expect(loader.refresh(source)).resolves.toMatchObject({ live: 1 });
    expect(hits[0].startsWith('http://127.0.0.1:1/')).toBe(true);
    expect(hits[hits.length - 1]).toBe(`${base}/lista`);
    expect(hits.filter(u => u === `${base}/lista`)).toHaveLength(1);
    raw.free();
  }, 120000);

  it('aceita XMLTV com BOM preservando o cache válido', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const blobs = new MemoryBlobStore(); mode = 'epg-bom';
    const manager = new EpgManager({ core, blobs, net: new FastNet(), store: new Store(new MemoryKV()), nowSec: () => 1_750_000_000,
      isPlaying: () => false, onUserDataChanged: () => {}, status: () => {} });
    const [source] = await manager.addSource('Guia', `${base}/lista`);
    expect(await blobs.listKeys!(`epg-window:${source.id}:`)).not.toHaveLength(0);
    manager.dispose(); raw.free();
  });

  it.each(['m3u', 'xtream', 'epg', 'tmdb', 'imdb'])('aceita gotejamento de 1 KiB/s no fluxo %s', async flow => {
    const raw = new wasm.Engine();
    const core = new Core(raw, (base, _user, _pass, action) => `${base}/lista?action=${action ?? 'auth'}`);
    const blobs = new MemoryBlobStore(); const store = new Store(new MemoryKV()); const net = new FastNet();
    net.timeoutMs = 10000; mode = `lento-${flow}`;
    const start = performance.now();
    if (flow === 'tmdb' || flow === 'imdb') {
      const rewritten = new Net({ fetchImpl: (url, init) => fetch(`${base}/lista?arquivo=${encodeURIComponent(new URL(url).pathname)}`, init as RequestInit) as never });
      if (flow === 'tmdb') {
        const manager = new TmdbManager({ core, net: rewritten, store, imdb: {} as ImdbManager, nowSec: () => 100, embeddedKey: '' });
        expect((await manager.testKey('SEGREDO')).ok).toBe(true);
      } else {
        raw.load_m3u('i', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Filme\nhttp://example.invalid/movie/u/p/1.mp4\n'), null);
        const manager = new ImdbManager({ core, net: rewritten, blobs, store, nowSec: () => 1_750_000_000, localDir: () => '' });
        await manager.run({ redo: false, full: true, ratings: false });
        expect(manager.state.error).toBeNull(); expect(manager.meta.updatedAt).toBeGreaterThan(0);
      }
    } else if (flow === 'epg') {
      const manager = new EpgManager({ core, blobs, net, store, nowSec: () => 1_750_000_000,
        isPlaying: () => false, onUserDataChanged: () => {}, status: () => {} });
      const sources = await manager.addSource('Guia', `${base}/lista`);
      expect(await blobs.listKeys!(`epg-window:${sources[0].id}:`)).not.toHaveLength(0);
      manager.dispose();
    } else {
      store.save('secrets', { secret: 'SEGREDO' });
      const loader = new SourceLoader({ core, blobs, store, net, nowSec: () => 100, onStatus: () => {}, onEpgUrls: () => {} });
      const source: SourceRecord = { id: flow, name: 'Teste', kind: flow === 'xtream' ? 'xtream' : 'm3u_url', url: flow === 'xtream' ? base : `${base}/lista`,
        username: flow === 'xtream' ? 'usuario' : null, secret_ref: flow === 'xtream' ? 'secret' : null, user_agent: null, refresh_hours: null };
      await expect(loader.refresh(source)).resolves.toMatchObject({ live: 1 });
    }
    measure(`lento-${flow}`, 'sucesso', start); raw.free();
  }, 120000);

  it('falha automática chega ao aviso traduzido e respeita o atraso do núcleo', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const blobs = new MemoryBlobStore(); const store = new Store(new MemoryKV());
    const net = new FastNet(); const toasts: string[] = [];
    const loader = new SourceLoader({ core, blobs, net, store, nowSec: () => 100, onStatus: () => {}, onEpgUrls: () => {} });
    const source: SourceRecord = { id: 'agenda', name: 'Lista', kind: 'm3u_url', url: `${base}/lista?password=SEGREDO`, username: null, secret_ref: null, user_agent: null, refresh_hours: 12 };
    mode = 'ok'; await loader.refresh(source); mode = '500';
    const ex = new EffectExecutor({ core, loader, store, player: { play: () => {}, stop: () => {} }, onChange: () => {}, toast: s => toasts.push(s),
      failText: (name, err) => sourceFailureText(name, err, diagnosticKey(raw, err)) });
    const before = performance.now(); await ex.fetchSource(source, false);
    expect(performance.now() - before).toBeLessThan(20000);
    expect(toasts).toHaveLength(1);
    expect(toasts[0]).toContain('Lista'); expect(toasts[0]).not.toContain('SEGREDO');
    expect(toasts[0]).toContain('[provider_down]');
    const attempt = store.load<Record<string, { last: number; failures: number }>>('source_attempts', {}).agenda;
    expect(attempt.failures).toBe(1);
    expect(raw.refresh_retry_due?.(12, attempt.last, 1, attempt.last + 899_999)).toBe(false);
    expect(raw.refresh_retry_due?.(12, attempt.last, 1, attempt.last + 900_000)).toBe(true);
    expect(core.page('live', '', 0, 1).items).toHaveLength(1);
    raw.free();
  });

  it.each(['silencio', 'corpo', 'xtream-stage-stall'])('cancelamento interrompe %s e preserva a geração anterior', async failure => {
    const raw = new wasm.Engine();
    const core = new Core(raw, (base, _user, _pass, action) => `${base}/lista?action=${action ?? 'auth'}`);
    const blobs = new MemoryBlobStore(); const store = new Store(new MemoryKV());
    store.save('secrets', { secret: 'SEGREDO' });
    const ctl = new AbortController();
    const loader = new SourceLoader({ core, blobs, store, net: new FastNet(), nowSec: () => 100, onStatus: () => {}, onEpgUrls: () => {},
      offThread: true, isCancelled: () => ctl.signal.aborted, cancelSignal: () => ctl.signal });
    const xtream = failure.startsWith('xtream');
    const source: SourceRecord = { id: 'cancel', name: 'Lista', kind: xtream ? 'xtream' : 'm3u_url', url: xtream ? base : `${base}/lista`, username: xtream ? 'u' : null, secret_ref: xtream ? 'secret' : null, user_agent: null, refresh_hours: 12 };
    mode = xtream ? 'xtream-ok' : 'ok'; await loader.refresh(source);
    const counts = raw.counts();
    mode = failure; const ready = new Promise<void>(resolve => { if (xtream) stageAccepted = resolve; else accepted = resolve; });
    const work = loader.refresh(source); await ready; ctl.abort();
    await expect(work).rejects.toThrow();
    expect(raw.counts()).toEqual(counts);
    raw.free();
  }, 120000);

  it.each(['401', '403', '404', '429', '500', '503', 'dns', 'recusado', 'silencio', 'cabecalhos', 'corpo', 'reset', 'truncado', 'loop', 'enorme', 'html', 'vazio', 'malformado', 'gzip-truncado'])
  ('adicionar fonte preserva catálogo existente diante de %s', async failure => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('anterior', new TextEncoder().encode(valid), null);
    const counts = raw.counts(); const store = new Store(new MemoryKV()); const blobs = new MemoryBlobStore();
    const net = faultNet(); net.timeoutMs = 1500;
    const loader = new SourceLoader({ core, store, blobs, net, nowSec: () => 100, onStatus: () => {}, onEpgUrls: () => {} });
    const source: SourceRecord = { id: 'nova', name: 'Nova', kind: 'm3u_url', url: `${base}/lista?password=SEGREDO`, username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const toasts: string[] = [];
    let done!: () => void; const finished = new Promise<void>(resolve => { done = resolve; });
    const ex = new EffectExecutor({ core, loader, store, player: { play: () => {}, stop: () => {} }, onChange: () => {},
      toast: s => toasts.push(s), failText: (name, err) => sourceFailureText(name, err, diagnosticKey(raw, err)),
      onSourceTask: (_source, state) => { if (state === 'done') done(); } });
    mode = failure; const start = performance.now(); ex.execute(core.dispatch({ type: 'add_source', source }));
    await finished; measure('adicionar', failure, start);
    expect(raw.counts()).toEqual(counts); expect(await blobs.get('playlist:nova')).toBeNull();
    expect(toasts.at(-1)).toMatch(/\[[a-z_]+\]$/); expect(toasts.at(-1)).not.toContain('SEGREDO');
    raw.free();
  }, 120000);

  it.each(['401', '403', '404', '429', '500', '503', 'dns', 'recusado', 'silencio', 'cabecalhos', 'corpo', 'reset', 'truncado', 'loop', 'enorme', 'html', 'vazio', 'malformado', 'gzip-truncado'])
  ('preserva catálogo e cache na atualização manual e automática: %s', async failure => {
    const raw = new wasm.Engine();
    const core = new Core(raw, () => '');
    const blobs = new MemoryBlobStore();
    const statuses: StatusEvent[] = [];
    const net = faultNet();
    const loader = new SourceLoader({ core, blobs, net, store: new Store(new MemoryKV()), nowSec: () => 100,
      onStatus: status => statuses.push(status), onEpgUrls: () => {} });
    const source: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: `${base}/lista?password=SEGREDO`, username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    mode = 'ok';
    await loader.refresh(source);
    net.timeoutMs = 1500;
    const oldCounts = raw.counts();
    const oldBlob = await blobs.get('playlist:s1');
    const toasts: string[] = [];
    const ex = new EffectExecutor({ core, loader, store: new Store(new MemoryKV()), player: { play: () => {}, stop: () => {} },
      onChange: () => {}, toast: s => toasts.push(s), failText: (name, err) => sourceFailureText(name, err, diagnosticKey(raw, err)) });
    for (const manual of [true, false]) {
      mode = failure;
      const start = performance.now();
      await ex.fetchSource(source, manual);
      measure(manual ? 'manual' : 'automatico', failure, start);
      expect(performance.now() - start).toBeLessThan(20000);
      expect(raw.counts()).toEqual(oldCounts);
      expect(await blobs.get('playlist:s1')).toEqual(oldBlob);
      expect(statuses.at(-1)?.phase).toBe('error');
      expect(statuses.at(-1)?.message).not.toContain('SEGREDO');
      expect(toasts.at(-1)).toContain('Teste');
      expect(toasts.at(-1)).not.toContain('SEGREDO');
      expect(toasts.at(-1)).toMatch(/\[[a-z_]+\]$/);
      if (failure === '429') expect(toasts.at(-1)).toContain('[rate_limited]');
    }
    raw.free();
  }, 120000);

  it.each(['401', '403', '404', '429', '500', '503', 'dns', 'recusado', 'silencio', 'cabecalhos', 'corpo', 'reset', 'truncado', 'loop', 'enorme', 'xtream-invalido', 'xtream-incompleto'])
  ('preserva manifesto Xtream após falha: %s', async failure => {
    const raw = new wasm.Engine();
    const core = new Core(raw, (base, _user, _pass, action) => `${base}/lista?action=${action ?? 'auth'}&password=SEGREDO`);
    const blobs = new MemoryBlobStore();
    const store = new Store(new MemoryKV()); store.save('secrets', { secret: 'SEGREDO' });
    const statuses: StatusEvent[] = [];
    const net = faultNet();
    const loader = new SourceLoader({ core, blobs, store, net, nowSec: () => 100,
      onStatus: e => statuses.push(e), onEpgUrls: () => {} });
    const source: SourceRecord = { id: 'sx', name: 'Teste', kind: 'xtream', url: base, username: 'usuario', secret_ref: 'secret', user_agent: null, refresh_hours: 12 };
    mode = 'xtream-ok'; await loader.refresh(source); net.timeoutMs = 1500;
    const manifest = await blobs.get('xtream:sx:manifest');
    const counts = raw.counts();
    mode = failure;
    const start = performance.now();
    await expect(loader.refresh(source)).rejects.toThrow();
    measure('xtream', failure, start);
    expect(raw.counts()).toEqual(counts);
    expect(await blobs.get('xtream:sx:manifest')).toEqual(manifest);
    expect(statuses.at(-1)?.phase).toBe('error');
    expect(statuses.at(-1)?.message).not.toContain('SEGREDO');
    raw.free();
  }, 120000);

  it.each(['401', '403', '404', '429', '500', '503', 'dns', 'recusado', 'silencio', 'cabecalhos', 'corpo', 'reset', 'truncado', 'loop', 'enorme', 'malformado', 'epg-latin1', 'gzip-truncado'])
  ('preserva a grade EPG anterior após falha: %s', async failure => {
    const raw = new wasm.Engine();
    const core = new Core(raw, () => '');
    raw.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 tvg-id="a",Canal\nhttp://example.invalid/1.ts\n'), null);
    const blobs = new MemoryBlobStore();
    const statuses: { phase: string; message: string }[] = [];
    const now = 1_750_000_000;
    const net = faultNet();
    const manager = new EpgManager({ core, blobs, net, store: new Store(new MemoryKV()), nowSec: () => now,
      isPlaying: () => false, onUserDataChanged: () => {}, status: e => statuses.push(e) });
    mode = 'epg-ok';
    const [source] = await manager.addSource('Guia', `${base}/lista?password=SEGREDO`);
    net.timeoutMs = 1500;
    const previous = await blobs.get(`epg:${source.id}`);
    const channel = core.page('live', '', 0, 1).items[0].id;
    expect(core.nowNext([channel], now)[channel]?.now?.t).toBe('Anterior');
    mode = failure;
    const start = performance.now();
    await expect(manager.refreshSource(source.id)).rejects.toThrow();
    measure('epg', failure, start);
    expect(performance.now() - start).toBeLessThan(20000);
    expect(await blobs.get(`epg:${source.id}`)).toEqual(previous);
    expect(core.nowNext([channel], now)[channel]?.now?.t).toBe('Anterior');
    expect(statuses.at(-1)?.phase).toBe('error');
    expect(statuses.at(-1)?.message).not.toContain('SEGREDO');
    const message = epgErrorText(statuses.at(-1)!.message, raw);
    expect(message).toMatch(/\[[a-z_]+\]$/);
    expect(message).not.toContain('SEGREDO');
    manager.dispose(); raw.free();
  }, 120000);

  it.each(['silencio', 'corpo'])('cancelamento de EPG em %s preserva a grade anterior', async failure => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 tvg-id="a",Canal\nhttp://example.invalid/1.ts\n'), null);
    const blobs = new MemoryBlobStore(); const statuses: { phase: string; message: string }[] = []; const now = 1_750_000_000;
    const manager = new EpgManager({ core, blobs, net: new FastNet(), store: new Store(new MemoryKV()), nowSec: () => now,
      isPlaying: () => false, onUserDataChanged: () => {}, status: e => statuses.push(e) });
    mode = 'epg-ok'; const [source] = await manager.addSource('Guia', `${base}/lista`);
    const old = await blobs.get(`epg:${source.id}`); const channel = core.page('live', '', 0, 1).items[0].id;
    mode = failure; const ready = new Promise<void>(resolve => { accepted = resolve; });
    const work = manager.refreshSource(source.id); await ready;
    expect(manager.isRefreshing(source.id)).toBe(true);
    const start = performance.now(); manager.cancelRefresh(source.id); await work;
    expect(performance.now() - start).toBeLessThan(20000);
    expect(manager.isRefreshing(source.id)).toBe(false); expect(await blobs.get(`epg:${source.id}`)).toEqual(old);
    expect(core.nowNext([channel], now)[channel]?.now?.t).toBe('Anterior');
    expect(statuses.at(-1)?.phase).not.toBe('error'); manager.dispose(); raw.free();
  });

  it('cancelamento durante análise do EPG não publica a nova grade', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => ''); const now = 1_750_000_000;
    raw.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 tvg-id="a",Canal\nhttp://example.invalid/1.ts\n'), null);
    const blobs = new MemoryBlobStore();
    const manager = new EpgManager({ core, blobs, net: new FastNet(), store: new Store(new MemoryKV()), nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {} });
    mode = 'epg-ok'; const [source] = await manager.addSource('Guia', `${base}/lista`);
    const old = await blobs.get(`epg:${source.id}`); const channel = core.page('live', '', 0, 1).items[0].id;
    const step = raw.epg_import_source_step!.bind(raw);
    raw.epg_import_source_step = limit => { const more = step(limit); manager.cancelRefresh(source.id); return more; };
    mode = 'epg-new'; await manager.refreshSource(source.id);
    expect(await blobs.get(`epg:${source.id}`)).toEqual(old);
    expect(core.nowNext([channel], now)[channel]?.now?.t).toBe('Anterior');
    expect(() => raw.epg_import_source_step!(1)).toThrow('epg_import_not_started');
    manager.dispose(); raw.free();
  });
});
