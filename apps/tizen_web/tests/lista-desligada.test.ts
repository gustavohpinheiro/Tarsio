// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { EffectExecutor } from '../src/core/effects';
import { EpgManager } from '../src/core/epg';
import { enabledOnly, isListEnabled, nextVersion } from '../src/core/source-gate';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { SourceRecord } from '../src/types';

const source = (id: string): SourceRecord => ({ id, name: id, kind: 'm3u_url', url: 'http://x/' + id, username: null, secret_ref: null, user_agent: null, refresh_hours: 1 });

describe('lista desligada não fala com o provedor', () => {
  it('EffectExecutor.fetchSource ignora lista desligada e atualiza a ligada', async () => {
    const refresh = vi.fn(async () => ({ live: 0, vod: 0, series: 0 }));
    const enabled: Record<string, boolean> = { off: false, on: true };
    const ex = new EffectExecutor({ core: { raw: { source_enabled: (id: string) => enabled[id] }, snapshot: () => ({ screen: 'home' }), dispatch: () => [] } as never,
      loader: { refresh } as never, store: new Store(new MemoryKV()), player: { play: () => {}, stop: () => {} }, onChange: () => {}, toast: () => {}, failText: () => '' });
    await ex.fetchSource(source('off'), false);
    expect(refresh).not.toHaveBeenCalled();
    await ex.fetchSource(source('on'), false);
    expect(refresh).toHaveBeenCalledTimes(1);
  });

  it('enabledOnly (agenda automática, "ao abrir" e "Atualizar todas") filtra desligadas e tolera ponte sem a função', () => {
    const list = [source('a'), source('b'), source('c')];
    expect(enabledOnly(list, { source_enabled: id => id !== 'b' }).map(s => s.id)).toEqual(['a', 'c']);
    expect(enabledOnly(list, undefined)).toHaveLength(3);
    expect(isListEnabled({}, 'a')).toBe(true);
    expect(isListEnabled({ source_enabled: () => false }, 'a')).toBe(false);
  });

  it('EpgManager não sonda nem baixa o guia derivado de lista desligada e volta ao ligar', async () => {
    const store = new Store(new MemoryKV());
    const open = vi.fn(async () => ({ ok: true, body: { getReader: () => ({ cancel: async () => {} }) } }));
    const register = vi.fn((_url: string, _panel?: string) => '[]');
    const derived = { id: 'g1', name: 'Guia', url: 'epg-secret://epg-provider:k', origin: 'auto', enabled: true, offset_minutes: 0, channel_count: 0, programme_count: 0, last_error: null, panel: 'p' };
    const fetchStream = vi.fn(async (_url: string, opts: { onResponse: (v: unknown) => void }) => { opts.onResponse({ status: 304, headers: { get: () => null } }); return 0; });
    store.save('epg_pending_providers', { lista: 'epg-provider:k' });
    store.save('secrets', { 'epg-provider:k': 'https://p.invalid/xmltv.php?username=u&password=s' });
    store.save('epg_origin', { g1: 'lista' });
    let on = false;
    const manager = new EpgManager({ core: { raw: { epg_sources_json: () => JSON.stringify([derived]), epg_register_provider_source: register } } as never,
      net: { open, fetchStream } as never, store, blobs: new MemoryBlobStore(), nowSec: () => 100000, isPlaying: () => false,
      listEnabled: () => on, onUserDataChanged: () => {} });
    await manager.autoRefreshDue(true);
    expect(open).not.toHaveBeenCalled();
    expect(fetchStream).not.toHaveBeenCalled();
    on = true;
    await manager.autoRefreshDue(true).catch(() => {});
    expect(open.mock.calls.length + fetchStream.mock.calls.length).toBeGreaterThan(0);
  });
});

describe('origem inferida de guia derivado antigo', () => {
  it('grava a origem pela inferência e não sobrescreve a existente; a lista desligada passa a valer', async () => {
    const store = new Store(new MemoryKV());
    const open = vi.fn(async () => ({ ok: true, body: { getReader: () => ({ cancel: async () => {} }) } }));
    const fetchStream = vi.fn(async () => 0);
    const derived = (id: string) => ({ id, name: id, url: 'epg-secret://epg-provider:' + id, origin: 'auto', enabled: true, offset_minutes: 0, channel_count: 0, programme_count: 0, last_error: null, panel: 'p' });
    store.save('epg_origin', { g2: 'ja' });
    const infer = vi.fn(() => JSON.stringify({ g1: 'lista', g2: 'outra' }));
    const manager = new EpgManager({ core: { snapshot: () => ({ sources: [{ id: 'lista', kind: 'xtream', url: 'http://p.invalid', username: 'u' }] }), raw: { epg_sources_json: () => JSON.stringify([derived('g1'), derived('g2')]), epg_infer_origins: infer } } as never,
      net: { open, fetchStream } as never, store, blobs: new MemoryBlobStore(), nowSec: () => 100000, isPlaying: () => false,
      listEnabled: () => false, onUserDataChanged: () => {} });
    await manager.autoRefreshDue(true);
    expect(infer).toHaveBeenCalled();
    expect(store.load<Record<string, string>>('epg_origin', {})).toEqual({ g1: 'lista', g2: 'ja' });
    expect(open).not.toHaveBeenCalled();
    expect(fetchStream).not.toHaveBeenCalled();
  });
});

describe('troca de fonte do mesmo título', () => {
  const versions = [{ id: 'a:1' }, { id: 'b:1' }, { id: 'c:1' }];
  it('oferece a próxima sem repetir e termina quando acabam', () => {
    const tried = new Set<string>();
    expect(nextVersion(versions, tried, 'a:1')?.id).toBe('b:1');
    expect(nextVersion(versions, tried, 'b:1')?.id).toBe('c:1');
    expect(nextVersion(versions, tried, 'c:1')).toBeNull();
  });
  it('um título de fonte única nunca oferece troca e o mesmo id falhando de novo reoferece a próxima', () => {
    expect(nextVersion([{ id: 'a:1' }], new Set(), 'a:1')).toBeNull();
    const tried = new Set<string>();
    expect(nextVersion(versions, tried, 'a:1')?.id).toBe('b:1');
    tried.clear(); // nova reprodução do usuário
    expect(nextVersion(versions, tried, 'a:1')?.id).toBe('b:1');
  });
});
