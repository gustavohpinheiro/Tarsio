// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { EpgManager } from '../src/core/epg';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import { Net } from '../src/core/net';

it('sonda o guia inferido, limita tentativas e não armazena credenciais no recuo', async () => {
  let now = 100; let fail = true;
  const store = new Store(new MemoryKV());
  const register = vi.fn((_url: string, _panel?: string) => '[]');
  const open = vi.fn(async (_url: string, _options: unknown) => {
    if (fail) throw new Error('erro');
    return { ok: true, body: { getReader: () => ({ cancel: async () => {} }) } };
  });
  const manager = new EpgManager({ core: { raw: { epg_sources_json: () => '[]', epg_register_provider_source: register } } as never,
    net: { open } as never, store, blobs: new MemoryBlobStore(), nowSec: () => now,
    isPlaying: () => false, onUserDataChanged: () => {} });
  vi.spyOn(manager, 'autoRefreshDue').mockResolvedValue();
  const url = 'https://provider.invalid/xmltv.php?username=user&password=secret';
  await manager.registerProviderSource(url);
  await manager.registerProviderSource(url);
  expect(open).toHaveBeenCalledTimes(1);
  expect(JSON.stringify(store.load('epg_probe_backoff', {}))).not.toContain('secret');
  fail = false; now += 86401;
  await manager.registerProviderSource(url);
  expect(open).toHaveBeenCalledTimes(2);
  expect(open.mock.calls[0][1]).toMatchObject({ headers: { Range: 'bytes=0-1023' } });
  // Mesma política do download (fetchStream): segue redirecionamento, pois painéis com balanceador respondem 302.
  expect(open.mock.calls[0][1]).not.toHaveProperty('redirect');
  expect(register.mock.calls[0][0]).toMatch(/^epg-secret:\/\//);
  expect(register.mock.calls[0][0]).not.toContain('secret&');
  expect(register.mock.calls[0][1]).toBe(url);
});

it('usa ETag e não importa novamente uma resposta 304 com cache', async () => {
  const store = new Store(new MemoryKV());
  const blobs = new MemoryBlobStore();
  const src = { id: 'epg:1', url: 'https://provider.invalid/xmltv', enabled: true, last_loaded_at: 1, name: 'Guia' };
  await blobs.put('epg:epg:1', new Uint8Array([1]));
  store.save('epg_http', { 'epg:1': { etag: '"v1"', checkedAt: 1 } });
  const importBegin = vi.fn();
  const fetchStream = vi.fn(async (_url: string, opts: { onResponse: (v: unknown) => void }) => {
    opts.onResponse({ status: 304, headers: { get: () => null } }); return 0;
  });
  const manager = new EpgManager({ core: { raw: { epg_sources_json: () => JSON.stringify([src]), epg_import_source_begin: importBegin } } as never,
    net: { fetchStream } as never, store, blobs, nowSec: () => 100, isPlaying: () => false, onUserDataChanged: () => {} });
  await manager.refreshSource(src.id);
  expect(fetchStream.mock.calls[0][1]).toMatchObject({ headers: { 'If-None-Match': '"v1"' }, allowNotModified: true });
  expect(importBegin).not.toHaveBeenCalled();
  expect(store.load<Record<string, { checkedAt: number }>>('epg_http', {})[src.id].checkedAt).toBe(100);
});

it('retoma a sondagem depois do recuo usando a referência no cofre', async () => {
  let now = 1; let fail = true;
  const store = new Store(new MemoryKV()); const register = vi.fn((_url: string, _panel?: string) => '[]');
  const open = vi.fn(async () => { if (fail) throw new Error('falha'); return { ok: true, body: { getReader: () => ({ cancel: async () => {} }) } }; });
  const deps = { core: { raw: { epg_sources_json: () => '[]', epg_register_provider_source: register } } as never,
    net: { open } as never, store, blobs: new MemoryBlobStore(), nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {} };
  const url = 'https://provider.invalid/xmltv.php?username=user&password=secret';
  await new EpgManager(deps).registerProviderSource(url, 'lista');
  expect(JSON.stringify(store.load('epg_pending_providers', {}))).not.toContain('secret');
  fail = false; now += 86401;
  const reopened = new EpgManager(deps);
  await reopened.autoRefreshDue();
  expect(open).toHaveBeenCalledTimes(2);
  expect(register).toHaveBeenCalledTimes(1);
});

it('cancela o corpo quando o servidor repete o mesmo ETag com status 200', async () => {
  const read = vi.fn(async () => ({ done: true })); const cancel = vi.fn(async () => {});
  const net = new Net({ fetchImpl: async () => ({ ok: true, status: 200, headers: { get: (key: string) => key === 'etag' ? '"v1"' : null },
    arrayBuffer: async () => new ArrayBuffer(0), body: { getReader: () => ({ read, cancel }) } }) });
  const store = new Store(new MemoryKV()); const blobs = new MemoryBlobStore();
  await blobs.put('epg:e', new Uint8Array([1]));
  store.save('epg_http', { e: { etag: '"v1"', size: 1, checkedAt: 1 } });
  const src = { id: 'e', url: 'https://provider.invalid/xmltv', enabled: true, last_loaded_at: 1, name: 'Guia' };
  const manager = new EpgManager({ core: { raw: { epg_sources_json: () => JSON.stringify([src]) } } as never,
    net, store, blobs, nowSec: () => 100, isPlaying: () => false, onUserDataChanged: () => {} });
  await manager.refreshSource('e');
  expect(cancel).toHaveBeenCalledOnce();
  expect(read).not.toHaveBeenCalled();
});

it('guarda credenciais do cabeçalho no cofre em vez do estado de fontes', () => {
  const store = new Store(new MemoryKV()); const register = vi.fn((_json: string) => '[]');
  const manager = new EpgManager({ core: { raw: { epg_register_auto_sources: register } } as never,
    net: {} as never, store, blobs: new MemoryBlobStore(), nowSec: () => 0, isPlaying: () => false, onUserDataChanged: () => {} });
  const url = 'https://provider.invalid/guide?username=user&password=secret';
  manager.registerAutoSources([url]);
  expect(register.mock.calls[0][0]).not.toContain('secret&');
  expect(register.mock.calls[0][0]).not.toContain('password');
  expect(Object.values(store.load<Record<string, string>>('secrets', {}))).toContain(url);
});

it('recua após falha ao atualizar o guia e não insiste a cada abertura', async () => {
  let now = 200_000;
  const store = new Store(new MemoryKV());
  const src = { id: 'epg:2', url: 'https://provider.invalid/xmltv', enabled: true, last_loaded_at: 1, name: 'Guia' };
  const fetchStream = vi.fn(async () => { throw new Error('erro de rede'); });
  const manager = new EpgManager({ core: { raw: { epg_sources_json: () => JSON.stringify([src]), epg_set_source_error: () => {} } } as never,
    net: { fetchStream } as never, store, blobs: new MemoryBlobStore(), nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {},
  } as never);
  await manager.autoRefreshDue();
  await manager.autoRefreshDue();
  expect(fetchStream).toHaveBeenCalledTimes(1);
  now += 15 * 60 + 1;
  await manager.autoRefreshDue();
  expect(fetchStream).toHaveBeenCalledTimes(2);
  now += 15 * 60 + 1;
  await manager.autoRefreshDue();
  expect(fetchStream).toHaveBeenCalledTimes(2);
  await manager.autoRefreshDue(true);
  expect(fetchStream).toHaveBeenCalledTimes(3);
  expect(JSON.stringify(store.load('epg_refresh_backoff', {}))).not.toContain('provider');
});

it('a atualização automática também varre parciais de fontes removidas e vencidos', async () => {
  const blobs = new MemoryBlobStore();
  const src = { id: 'epg:vivo', url: 'https://provider.invalid/xmltv', enabled: true, last_loaded_at: 1, name: 'Guia' };
  const meta = (savedAt: number) => new TextEncoder().encode(JSON.stringify({ urlHash: 'x', validator: 'v', bytes: 1, segments: 1, savedAt }));
  await blobs.put('epg-partial:epg:removido:meta', meta(Date.now() - 10 * 60_000));
  await blobs.put('epg-partial:epg:removido:seg:0', new Uint8Array(1));
  await blobs.put('epg-partial:epg:vivo:meta', meta(Date.now() - 9 * 3600 * 1000));
  await blobs.put('epg-partial:epg:vivo:seg:0', new Uint8Array(1));
  const manager = new EpgManager({ core: { raw: { epg_sources_json: () => JSON.stringify([src]) } } as never,
    net: {} as never, store: new Store(new MemoryKV()), blobs, nowSec: () => 1, isPlaying: () => true, onUserDataChanged: () => {} } as never);
  await manager.autoRefreshDue();
  expect(await blobs.listKeys('epg-partial:')).toEqual([]);
});

it('a atualização automática não varre parciais quando a lista de fontes não pôde ser lida', async () => {
  const blobs = new MemoryBlobStore();
  const meta = new TextEncoder().encode(JSON.stringify({ urlHash: 'x', validator: 'v', bytes: 1, segments: 1, savedAt: 1 }));
  await blobs.put('epg-partial:epg:a:meta', meta);
  await blobs.put('epg-partial:epg:a:seg:0', new Uint8Array(1));
  const manager = new EpgManager({ core: { raw: { epg_sources_json: () => { throw new Error('núcleo indisponível'); } } } as never,
    net: {} as never, store: new Store(new MemoryKV()), blobs, nowSec: () => 1, isPlaying: () => true, onUserDataChanged: () => {} } as never);
  await manager.autoRefreshDue();
  expect((await blobs.listKeys('epg-partial:')).length).toBe(2);
});
