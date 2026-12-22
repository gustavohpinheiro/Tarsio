// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { createServer, type Server } from 'node:http';
import { createServer as createTcpServer, type AddressInfo, type Socket } from 'node:net';
import { cancellation, Net, NetError } from '../src/core/net';

// Sockets reais permitem exercitar o abort do fetch também durante a leitura do corpo.
describe('falhas de rede com servidor local', () => {
  let server: Server;
  let base: string;
  const sockets = new Set<Socket>();
  const net = new Net({ defaultTimeoutMs: 1500 });

  beforeAll(async () => {
    server = createServer((req, res) => {
      const path = req.url ?? '';
      if (path === '/silencio') return;
      if (path === '/cabecalhos') { res.writeHead(200); res.flushHeaders(); return; }
      if (path === '/corpo') { res.writeHead(200); res.write('parte'); return; }
      if (path === '/truncado') { res.writeHead(200, { 'Content-Length': '100' }); res.end('curto'); return; }
      if (path === '/reset') { res.writeHead(200); res.write('parte'); setTimeout(() => res.destroy(), 10); return; }
      if (path === '/loop') { res.writeHead(302, { Location: '/loop' }); res.end(); return; }
      if (path === '/enorme') { res.writeHead(200, { 'Content-Length': String(512 * 1024 * 1024 + 1) }); res.flushHeaders(); return; }
      if (path === '/gotejo') {
        res.writeHead(200); res.write(Buffer.alloc(1024));
        let remaining = 2;
        const timer = setInterval(() => { res.write(Buffer.alloc(1024)); if (--remaining === 0) { clearInterval(timer); res.end(); } }, 1000);
        res.on('close', () => clearInterval(timer)); return;
      }
      const code = Number(path.slice(1));
      res.writeHead(code || 200); res.end('resposta');
    });
    server.on('connection', socket => { sockets.add(socket); socket.on('close', () => sockets.delete(socket)); });
    await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
    base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  }, 30000);

  afterAll(async () => {
    for (const socket of sockets) socket.destroy();
    await new Promise<void>(resolve => server.close(() => resolve()));
  });

  it.each([401, 403, 404, 429, 500, 503])('preserva o código HTTP %i', async code => {
    await expect(net.fetchBytes(`${base}/${code}`)).rejects.toMatchObject({ kind: 'http', status: code });
  });

  it.each(['/silencio', '/cabecalhos', '/corpo'])('encerra inatividade em %s', async path => {
    const start = performance.now();
    await expect(net.fetchBytes(base + path)).rejects.toMatchObject({ kind: 'timeout' });
    expect(performance.now() - start).toBeLessThan(20000);
  }, 30000);

  it.each(['/truncado', '/reset', '/loop'])('não devolve corpo parcial em %s', async path => {
    await expect(net.fetchBytes(base + path)).rejects.toBeInstanceOf(NetError);
  });

  it('classifica conexão recusada sem bloquear', async () => {
    const listener = createTcpServer();
    await new Promise<void>(resolve => listener.listen(0, '127.0.0.1', resolve));
    const port = (listener.address() as AddressInfo).port;
    await new Promise<void>(resolve => listener.close(() => resolve()));
    await expect(net.fetchBytes(`http://127.0.0.1:${port}/`)).rejects.toMatchObject({ kind: 'network' });
  });

  it('preserva evidência DNS sem incluir credenciais', async () => {
    const dns = new Net({ fetchImpl: async () => { throw new Error('ENOTFOUND http://user:SENHA@host.invalid/'); } });
    await expect(dns.fetchBytes('http://host.invalid/')).rejects.toMatchObject({ kind: 'network', message: 'falha de DNS' });
  });

  it('cancelamento não depende de o transporte respeitar AbortController', async () => {
    const ctl = new AbortController();
    vi.stubGlobal('AbortController', undefined);
    try {
      const hanging = new Net({ fetchImpl: () => new Promise(() => {}) });
      const result = expect(hanging.fetchBytes('http://local.invalid', { signal: ctl.signal })).rejects.toThrow('cancelado');
      ctl.abort(); await result;
    } finally { vi.unstubAllGlobals(); }
  });

  it('cancelamento de fonte funciona sem AbortController nativo', async () => {
    vi.stubGlobal('AbortController', undefined);
    try {
      const ctl = cancellation(); const fetchImpl = vi.fn(() => new Promise<never>(() => {}));
      const hanging = new Net({ fetchImpl });
      const result = expect(hanging.fetchStream('http://local.invalid', { signal: ctl.signal }, () => {})).rejects.toThrow('cancelado');
      ctl.abort(); await result;
      expect(fetchImpl).not.toHaveBeenCalled();
    } finally { vi.unstubAllGlobals(); }
  });

  it.each([['bytes', 'conexao'], ['bytes', 'corpo'], ['stream', 'conexao'], ['stream', 'corpo']])('limita %s: %s sem AbortController', async (method, phase) => {
    vi.useFakeTimers(); vi.stubGlobal('AbortController', undefined);
    try {
      const hanging = new Net({ defaultTimeoutMs: 100, fetchImpl: () => phase === 'conexao' ? new Promise(() => {}) : Promise.resolve({
        ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => new ArrayBuffer(0),
        body: { getReader: () => ({ read: () => new Promise(() => {}) }) },
      }) });
      const request = method === 'bytes' ? hanging.fetchBytes('http://local.invalid') : hanging.fetchStream('http://local.invalid', {}, () => {});
      const result = expect(request).rejects.toMatchObject({ kind: 'timeout' });
      await vi.advanceTimersByTimeAsync(100); await result;
    } finally { vi.unstubAllGlobals(); vi.useRealTimers(); }
  });

  it.each(['bytes', 'stream'])('não expõe credenciais no erro de rede (%s)', async method => {
    const unsafe = new Net({ fetchImpl: async () => { throw new Error('falha em http://user:SENHA@host/lista?password=SENHA'); } });
    const request = method === 'bytes' ? unsafe.fetchBytes('http://host') : unsafe.fetchStream('http://host', {}, () => {});
    await expect(request).rejects.toMatchObject({ kind: 'network', message: expect.not.stringContaining('SENHA') });
  });

  it('não expõe mensagem arbitrária devolvida pelo transporte', async () => {
    const unsafe = new Net({ fetchImpl: async () => { throw new Error('SENHA'); } });
    await expect(unsafe.fetchBytes('http://host')).rejects.toMatchObject({ kind: 'network', message: expect.not.stringContaining('SENHA') });
    await expect(unsafe.open('http://host')).rejects.toThrow('erro de rede');
  });

  it.each(['bytes', 'stream'])('não expõe credenciais em falha de leitura (%s)', async method => {
    const unsafe = new Net({ fetchImpl: async () => ({ ok: true, status: 200, headers: { get: () => null },
      arrayBuffer: async () => new ArrayBuffer(0), body: { getReader: () => ({ read: async () => { throw new Error('SENHA'); } }) } }) });
    const request = method === 'bytes' ? unsafe.fetchBytes('http://host') : unsafe.fetchStream('http://host', {}, () => {});
    await expect(request).rejects.toMatchObject({ kind: 'network', message: expect.not.stringContaining('SENHA') });
  });

  it.each(['bytes', 'stream'])('recusa tamanho anunciado acima do limite antes de alocar (%s)', async method => {
    const request = method === 'bytes' ? net.fetchBytes(base + '/enorme') : net.fetchStream(base + '/enorme', {}, () => {});
    await expect(request).rejects.toThrow('limite');
  });

  it('aceita gotejamento de 1 KiB/s quando cada pedaço chega antes da inatividade', async () => {
    const progress: number[] = [];
    const bytes = await net.fetchBytes(base + '/gotejo', { timeoutMs: 3000, onProgress: n => progress.push(n) });
    expect(bytes.length).toBe(3072);
    expect(progress.at(-1)).toBe(3072);
  }, 60000);
});
