// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Blobs compactos no IndexedDB (formato `TNZ`+gzip) e a carga de playlists em fluxo/comprimida,
 * com o wasm real (alvo Node). Requer `npm run wasm:node` (pulado se faltar).
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it, vi } from 'vitest';
import { isPackedBlob, packBytes, PackedBlobStore, type BlobCodec } from '../src/core/blobs';
import { Core } from '../src/core/engine';
import { Net, type FetchLike } from '../src/core/net';
import { postPrepared } from '../src/core/worker-publish';
import { drainDeferredParts, SourceLoader } from '../src/core/sources';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import { ParsedBundleWriter, readParsedBundle } from '../src/core/parsed-bundle';
import type { EngineApi, SourceRecord } from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface Glue {
  Engine: new () => EngineApi;
  Packer: new (level: number) => { push(c: Uint8Array): Uint8Array; finish(): Uint8Array };
  Unpacker: new (data: Uint8Array) => { next(limit: number): Uint8Array; free(): void };
  blob_unpack(b: Uint8Array): Uint8Array;
}

const enc = (s: string) => new TextEncoder().encode(s);

function playlist(): string {
  const p = ['#EXTM3U\n'];
  for (let i = 1; i <= 400; i++) {
    p.push(`#EXTINF:-1 tvg-id="c${i}" group-title="Canais",Canal ${i}\nhttp://srv.invalid/live/u/p/${i}.ts\n`);
  }
  for (let t = 1; t <= 3; t++) {
    for (let e = 1; e <= 40; e++) {
      p.push(`#EXTINF:-1 group-title="Séries",Série Boa S0${t}E${String(e).padStart(2, '0')}\nhttp://srv.invalid/series/u/p/${t * 100 + e}.mkv\n`);
    }
  }
  p.push('#EXTINF:-1 group-title="Filmes",Um Filme\nhttp://srv.invalid/movie/u/p/7.mp4\n');
  return p.join('');
}

function stack() {
  const g = createRequire(import.meta.url)(glue) as Glue;
  const codec: BlobCodec = { packer: (l) => new g.Packer(l), unpack: (b) => g.blob_unpack(b), unpacker: (b) => new g.Unpacker(b) };
  const engine = new g.Engine();
  const core = new Core(engine, () => '', codec);
  const inner = new MemoryBlobStore();
  const blobs = new PackedBlobStore(inner);
  blobs.setCodec(codec);
  return { codec, core, inner, blobs, engine };
}

describe.skipIf(!available)('blobs comprimidos', () => {
  it('ida e volta, formato com cabeçalho e blob antigo legível', async () => {
    const { codec, inner, blobs } = stack();
    const text = enc(playlist());
    await blobs.put('playlist:a', text);
    const stored = (await inner.get('playlist:a')) as Uint8Array;
    expect(isPackedBlob(stored)).toBe(true);
    expect(stored.length).toBeLessThan(text.length / 4);
    expect(await blobs.get('playlist:a')).toEqual(text);
    // blob antigo (sem cabeçalho) continua legível
    await inner.put('playlist:old', text);
    expect(await blobs.get('playlist:old')).toEqual(text);
    expect(await blobs.get('nada')).toBeNull();
    // já em gzip: guardado como veio
    const gz = await packBytes(codec, enc('<tv/>'));
    expect(isPackedBlob(gz)).toBe(true);
    await blobs.put('epg', gz);
    expect(await inner.get('epg')).toEqual(gz);
  });

  it('reabre cache analisado sem reexecutar o parser e cai para M3U se incompatível', async () => {
    const first = stack(); const text = enc(playlist());
    const src: SourceRecord = { id: 'cache', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } });
    const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:cache', text);
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await loader.loadFromCache(src)).toBe(true);
    await loader.persistPendingParsed([src]);
    expect(await first.blobs.get('parsed:cache:manifest')).not.toBeNull();
    expect((await first.inner.listKeys('parsed:cache:part:')).length).toBe(6);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reads = vi.spyOn(first.inner, 'get');
    const parse = vi.spyOn(next.engine, 'load_m3u_begin');
    const indexed = vi.spyOn(next.engine, 'parsed_cache_commit_indexed');
    const read = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await read.loadFromCache(src)).toBe(true);
    expect(reads.mock.calls.filter(([key]) => key.startsWith('parsed:cache:part:'))).toHaveLength(5);
    expect(parse).not.toHaveBeenCalled();
    expect(indexed).toHaveBeenCalledOnce();
    expect(next.engine.counts()).toBe(first.engine.counts());
    expect(next.core.search('Canal 39')).toEqual(first.core.search('Canal 39'));
    expect(next.core.channelByNumber(3)).toEqual(first.core.channelByNumber(3));
    expect(next.core.categories('vod')).toEqual(first.core.categories('vod'));
    const item = first.core.page('series', '', 0, 1).items[0];
    expect(next.core.seriesInfo(item.id)?.loaded).toBe(false);
    await read.ensureSeriesInfo(item.id);
    expect(next.core.seriesInfo(item.id)).toEqual(first.core.seriesInfo(item.id));
    const manifest = JSON.parse(new TextDecoder().decode((await blobs.get('parsed:cache:manifest'))!));
    manifest.version = 999; await blobs.put('parsed:cache:manifest', enc(JSON.stringify(manifest)));
    const fallback = stack(); const fallbackBlobs = new PackedBlobStore(first.inner); fallbackBlobs.setCodec(fallback.codec);
    const fallbackParser = vi.spyOn(fallback.engine, 'load_m3u_begin');
    const legacy = new SourceLoader({ core: fallback.core, blobs: fallbackBlobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await legacy.loadFromCache(src)).toBe(true); expect(fallbackParser).toHaveBeenCalledOnce();
    expect(fallback.engine.counts()).toBe(first.engine.counts());
  });

  it('expõe metadados e prévias de canais, filmes e séries nessa ordem', async () => {
    const first = stack(); const src: SourceRecord = { id: 'preview', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:preview', enc(playlist()));
    const initial = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await initial.loadFromCache(src); await initial.persistPendingParsed([src]);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const observed: { counts: { live: number; vod: number; series: number }; categories: number; title: string | undefined; lateChannel: string | undefined }[] = [];
    const published: string[] = [];
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined, onCacheProgress: (kind, percent) => {
      if (kind === 'vod' && percent > 0 && !observed.length) observed.push({ counts: JSON.parse(next.engine.counts()), categories: next.core.categories('vod').length, title: next.core.page('vod', '', 0, 1).items[0]?.name, lateChannel: next.core.page('live', '', 300, 1).items[0]?.name });
      if (percent > 0 && !published.includes(kind)) {
        published.push(kind);
        expect(next.core.page(kind, '', 0, 1).items).toHaveLength(1);
        expect(next.core.categories(kind).length).toBeGreaterThan(0);
      }
    } });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(observed).toHaveLength(1);
    expect(observed[0].counts).toMatchObject({ live: 400, vod: 1, series: 0 });
    expect(observed[0].categories).toBeGreaterThan(0);
    expect(observed[0].title).toBe('Um Filme');
    expect(observed[0].lateChannel).toBeTruthy();
    expect(published).toEqual(['live', 'vod', 'series']);
    expect(next.engine.counts()).toBe(first.engine.counts());
  });

  it('espera antes de tentar novamente a gravação do cache após falta de cota', async () => {
    const first = stack();
    const src: SourceRecord = { id: 'quota', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    first.engine.load_m3u(src.id, enc(playlist()));
    const store = new Store(new MemoryKV());
    const quota = Object.assign(new Error('sem espaço'), { name: 'QuotaExceededError' });
    const write = vi.spyOn(first.blobs, 'putStored').mockRejectedValue(quota);
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net: new Net(), store, nowSec: () => 1, onStatus: () => undefined });
    const writeParsed = (loader as unknown as { writeParsed(source: SourceRecord): Promise<void> }).writeParsed.bind(loader);
    await writeParsed(src);
    expect(write).toHaveBeenCalledOnce();
    await writeParsed(src);
    expect(write).toHaveBeenCalledOnce();
  });

  it('remove partes órfãs e invalida cache quando muda a versão do analisador ou a fonte', async () => {
    const first = stack(); const text = enc(playlist());
    const src: SourceRecord = { id: 'versao', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:versao', text);
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const valid = await first.inner.listKeys('parsed:versao:part:'); expect(valid.length).toBeGreaterThan(1);
    await first.inner.put('parsed:versao:part:interrompida:0', enc('lixo'));
    const second = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(second.codec);
    const parse = vi.spyOn(second.engine, 'load_m3u_begin');
    const versioned = second.engine as EngineApi & { parsed_cache_version(): number };
    const version = versioned.parsed_cache_version();
    vi.spyOn(versioned, 'parsed_cache_version').mockReturnValue(version + 1);
    const reader = new SourceLoader({ core: second.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await reader.loadFromCache(src); expect(parse).toHaveBeenCalledOnce();
    expect(await first.inner.get('parsed:versao:part:interrompida:0')).toBeNull();
    expect(await first.inner.listKeys('parsed:versao:part:')).toEqual(valid);
    const changed = stack(); const blobs2 = new PackedBlobStore(first.inner); blobs2.setCodec(changed.codec);
    const changedParse = vi.spyOn(changed.engine, 'load_m3u_begin');
    await new SourceLoader({ core: changed.core, blobs: blobs2, net, store, nowSec: () => 1, onStatus: () => undefined }).loadFromCache({ ...src, url: 'http://outra.invalid/lista' });
    expect(changedParse).toHaveBeenCalledOnce();
  });

  it('migra um manifesto v2 válido para os grupos atuais depois da restauração', async () => {
    const first = stack(); const text = enc(playlist());
    const src: SourceRecord = { id: 'migrar', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:migrar', text);
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await first.blobs.get('parsed:migrar:manifest'))!));
    const parts: { key: string; kind: string }[] = [];
    for (const kind of ['live', 'vod', 'series', 'episodes', 'metadata']) {
      let offset = 0;
      for (;;) {
        const page = first.engine.parsed_cache_page!('migrar', kind, offset, 64);
        const key = `parsed:migrar:part:legacy:${parts.length}`;
        await first.blobs.put(key, enc(page)); parts.push({ key, kind });
        if (kind === 'metadata') break;
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
    }
    await first.blobs.put('parsed:migrar:manifest', enc(JSON.stringify({ ...manifest, version: 2, parts })));
    const second = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(second.codec);
    const reader = new SourceLoader({ core: second.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    await reader.persistPendingParsed([src]);
    const upgraded = JSON.parse(new TextDecoder().decode((await blobs.get('parsed:migrar:manifest'))!));
    expect(upgraded.version).toBe(7);
    expect(upgraded.parts).toHaveLength(6);
    expect(second.engine.counts()).toBe(first.engine.counts());
  });

  it('restaura e migra os quatro grupos v3 anteriores', async () => {
    const first = stack(); const text = enc(playlist());
    const src: SourceRecord = { id: 'v3', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:v3', text);
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await first.blobs.get('parsed:v3:manifest'))!));
    const parts: { key: string; kind: string }[] = [];
    let bundle = new ParsedBundleWriter(first.codec);
    for (const kind of ['live', 'vod', 'series', 'episodes', 'metadata']) {
      let offset = 0;
      for (;;) {
        const page = first.engine.parsed_cache_page!('v3', kind, offset, 64);
        await bundle.push(kind, enc(page));
        if (kind === 'metadata') break;
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
      if (kind !== 'episodes') {
        const key = `parsed:v3:part:old:${parts.length}`;
        await first.inner.put(key, await bundle.finish());
        parts.push({ key, kind }); bundle = new ParsedBundleWriter(first.codec);
      }
    }
    await first.blobs.put('parsed:v3:manifest', enc(JSON.stringify({ ...manifest, version: 3, parts })));
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const parse = vi.spyOn(next.engine, 'load_m3u_begin');
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(parse).not.toHaveBeenCalled();
    expect(next.engine.counts()).toBe(first.engine.counts());
    await reader.persistPendingParsed([src]);
    expect(JSON.parse(new TextDecoder().decode((await blobs.get('parsed:v3:manifest'))!)).version).toBe(7);
  });

  it('separa séries de episódios e migra o grupo misturado v4 sem perder dados', async () => {
    const first = stack(); const src: SourceRecord = { id: 'v4', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:v4', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await first.blobs.get('parsed:v4:manifest'))!)) as { version: number; signature: string; counts: Record<string, number>; parts: { key: string; kind: string }[] };
    for (const kind of ['series', 'episodes']) {
      const part = manifest.parts.find(p => p.kind === kind)!;
      const found = new Set<string>();
      await readParsedBundle((await first.inner.get(part.key))!, first.codec, k => found.add(k));
      expect([...found]).toEqual([kind]);
    }
    const mixed = new ParsedBundleWriter(first.codec);
    for (const kind of ['series', 'episodes']) {
      let offset = 0;
      for (;;) {
        const page = first.engine.parsed_cache_page!('v4', kind, offset, 64);
        await mixed.push(kind, enc(page));
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
    }
    const key = 'parsed:v4:part:old-mixed';
    await first.inner.put(key, await mixed.finish());
    const parts: { key: string; kind: string }[] = [];
    let oldBundle = new ParsedBundleWriter(first.codec);
    for (const kind of ['meta_live', 'meta_vod', 'meta_series', 'live', 'vod']) {
      let offset = 0;
      for (;;) {
        const page = first.engine.parsed_cache_page!('v4', kind, offset, 64);
        await oldBundle.push(kind, enc(page));
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
      if (kind === 'meta_series' || kind === 'live' || kind === 'vod') {
        const oldKey = `parsed:v4:part:old-${kind}`;
        await first.inner.put(oldKey, await oldBundle.finish());
        parts.push({ key: oldKey, kind: kind === 'meta_series' ? 'metadata' : kind });
        oldBundle = new ParsedBundleWriter(first.codec);
      }
    }
    parts.push({ key, kind: 'episodes' });
    await first.blobs.put('parsed:v4:manifest', enc(JSON.stringify({ ...manifest, version: 4, parts })));
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(next.engine.counts()).toBe(first.engine.counts());
    await reader.persistPendingParsed([src]);
    const migrated = JSON.parse(new TextDecoder().decode((await blobs.get('parsed:v4:manifest'))!));
    expect(migrated.version).toBe(7);
    expect(migrated.parts.map((p: {kind: string}) => p.kind)).toContain('series');
    const series = first.core.page('series', '', 0, 1).items[0];
    expect(next.core.seriesInfo(series.id)).toEqual(first.core.seriesInfo(series.id));
  });

  it('migra páginas v5 para o formato com modelo e dicionário', async () => {
    const first = stack(); const src: SourceRecord = { id: 'v5', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:v5', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await first.blobs.get('parsed:v5:manifest'))!));
    const parts: { key: string; kind: string }[] = [];
    let bundle = new ParsedBundleWriter(first.codec);
    for (const kind of ['meta_live', 'meta_vod', 'meta_series', 'live', 'vod', 'series', 'episodes']) {
      let offset = 0;
      for (;;) {
        const page = first.engine.parsed_cache_page!('v5', kind, offset, 64);
        await bundle.push(kind, enc(page));
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
      if (kind === 'meta_series' || ['live', 'vod', 'series', 'episodes'].includes(kind)) {
        const key = `parsed:v5:part:legacy:${parts.length}`;
        await first.inner.put(key, await bundle.finish());
        parts.push({ key, kind: kind === 'meta_series' ? 'metadata' : kind }); bundle = new ParsedBundleWriter(first.codec);
      }
    }
    await first.blobs.put('parsed:v5:manifest', enc(JSON.stringify({ ...manifest, version: 5, parts })));
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(next.engine.counts()).toBe(first.engine.counts());
    await reader.persistPendingParsed([src]);
    const upgraded = JSON.parse(new TextDecoder().decode((await blobs.get('parsed:v5:manifest'))!));
    expect(upgraded.version).toBe(7);
    expect(upgraded.template).toBe('http://srv.invalid/');
    const metadata = upgraded.parts.find((part: { kind: string }) => part.kind === 'metadata');
    const pages: { compact?: number; strings?: string[] }[] = [];
    await readParsedBundle((await first.inner.get(metadata.key))!, next.codec, (_kind, json) => { pages.push(JSON.parse(json)); });
    expect(pages[0].compact).toBe(1);
    expect(pages[0].strings).toBeInstanceOf(Array);
    const series = first.core.page('series', '', 0, 1).items[0];
    expect(next.core.seriesInfo(series.id)).toEqual(first.core.seriesInfo(series.id));
  });

  it('migra v6 compacto para o bloco secundário de detalhes', async () => {
    const first = stack(); const src: SourceRecord = { id: 'v6', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:v6', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await first.blobs.get('parsed:v6:manifest'))!));
    const template = first.engine.parsed_cache_template!('v6');
    const parts: { key: string; kind: string }[] = [];
    let bundle = new ParsedBundleWriter(first.codec);
    for (const kind of ['meta_live', 'meta_vod', 'meta_series', 'live', 'vod', 'series', 'episodes']) {
      let offset = 0;
      for (;;) {
        const page = first.engine.parsed_cache_page_legacy_compact!('v6', kind, offset, 64, template);
        await bundle.push(kind, enc(page));
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
      if (kind === 'meta_series' || ['live', 'vod', 'series', 'episodes'].includes(kind)) {
        const key = `parsed:v6:part:legacy:${parts.length}`;
        await first.inner.put(key, await bundle.finish());
        parts.push({ key, kind: kind === 'meta_series' ? 'metadata' : kind }); bundle = new ParsedBundleWriter(first.codec);
      }
    }
    await first.blobs.put('parsed:v6:manifest', enc(JSON.stringify({ ...manifest, version: 6, template, parts })));
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const parser = vi.spyOn(next.engine, 'load_m3u_begin');
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(parser).not.toHaveBeenCalled();
    expect(next.engine.counts()).toBe(first.engine.counts());
    await reader.persistPendingParsed([src]);
    const upgraded = JSON.parse(new TextDecoder().decode((await blobs.get('parsed:v6:manifest'))!));
    expect(upgraded.version).toBe(7);
    expect(upgraded.parts.map((p: { kind: string }) => p.kind)).toContain('details');
  });

  it('antecipa o tipo solicitado durante a leitura de outro bloco', async () => {
    const first = stack(); const src: SourceRecord = { id: 'prioridade', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:prioridade', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    let screen: 'home' | 'series' = 'home'; const snapshot = next.core.snapshot.bind(next.core);
    vi.spyOn(next.core, 'snapshot').mockImplementation(() => ({ ...snapshot(), screen }));
    next.engine.cache_requested_kind = () => screen === 'series' ? 'series' : '';
    const observed: string[] = [];
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined, onCacheProgress: (kind, percent) => {
      if (percent <= 0) return;
      observed.push(kind);
      if (kind === 'live') screen = 'series';
    } });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(observed[0]).toBe('live');
    expect(observed[1]).toBe('series');
    expect(observed.filter(k => k === 'live').length).toBeGreaterThan(1);
    expect(next.engine.counts()).toBe(first.engine.counts());
  });

  it('usa a ordem informada pelo núcleo quando não há tela de tipo aberta', async () => {
    const first = stack(); const src: SourceRecord = { id: 'ordem', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:ordem', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    next.engine.cache_kind_order = () => '["series","vod","live"]';
    const seen: string[] = [];
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined, onCacheProgress: (kind, percent) => { if (percent > 0 && !seen.includes(kind)) seen.push(kind); } });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(seen).toEqual(['series', 'vod', 'live']);
  });

  it.each([2, 3])('ordena %i fontes por perfil e antecipa o tipo aberto na atual e nas seguintes', async (count) => {
    const first = stack(); const net = new Net(); const store = new Store(new MemoryKV());
    const sources: SourceRecord[] = Array.from({ length: count }, (_, i) => ({ id: `fonte${i}`, name: `Fonte ${i}`, kind: 'm3u_url', url: `http://lista.invalid/${i}`, username: null, secret_ref: null, user_agent: null, refresh_hours: null }));
    const writer = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 103, onStatus: () => undefined });
    for (const source of sources) {
      await first.blobs.put(`playlist:${source.id}`, enc(playlist().replace(/srv\.invalid/g, `${source.id}.invalid`)));
      expect(await writer.loadFromCache(source)).toBe(true);
    }
    const preferred = first.core.page('vod', '', 0, count).items[count - 1];
    expect(preferred).toBeDefined();
    expect(first.engine.cache_record_use!(preferred.id, 100)).toBe(true);
    await writer.persistPendingParsed(sources);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    next.engine.load_user_json(first.engine.user_json());
    const reads = vi.spyOn(first.inner, 'get');
    const sourceOrder = vi.spyOn(next.engine, 'cache_source_order');
    next.engine.cache_kind_order = () => '["live","vod","series"]';
    let screen: 'home' | 'series' = 'home';
    next.engine.cache_requested_kind = () => screen === 'series' ? 'series' : '';
    let current = ''; const begun: string[] = []; const pages: string[] = [];
    const begin = next.engine.parsed_cache_begin!.bind(next.engine);
    vi.spyOn(next.engine as Required<EngineApi>, 'parsed_cache_begin').mockImplementation(source => { current = source; begun.push(source); return begin(source); });
    const push = next.engine.parsed_cache_push_compact!.bind(next.engine);
    vi.spyOn(next.engine as Required<EngineApi>, 'parsed_cache_push_compact').mockImplementation((kind, json, template) => {
      if (['live', 'vod', 'series'].includes(kind)) pages.push(`${current}:${kind}`);
      const result = push(kind, json, template);
      if (current === sources[count - 1].id && kind === 'live') screen = 'series';
      return result;
    });
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 103, onStatus: () => undefined });
    await reader.loadAllFromCache(sources, true);
    const keys = reads.mock.calls.map(([key]) => key);
    const firstPart = keys.findIndex(key => key.includes(':part:'));
    for (const source of sources) {
      const home = keys.findIndex(key => key.startsWith(`parsed-home:${source.id}:`));
      expect(home).toBeGreaterThanOrEqual(0);
      expect(home).toBeLessThan(firstPart);
    }
    expect(begun).toEqual([sources[count - 1].id, ...sources.slice(0, -1).map(source => source.id)]);
    expect(sourceOrder).toHaveBeenCalledTimes(count);
    const firstId = sources[count - 1].id;
    expect(pages.indexOf(`${firstId}:series`)).toBeLessThan(pages.lastIndexOf(`${firstId}:live`));
    for (const source of sources.slice(0, -1)) expect(pages.find(page => page.startsWith(`${source.id}:`))).toBe(`${source.id}:series`);
    expect(JSON.parse(next.engine.counts())).toMatchObject({ live: 400 * count, vod: count, series: count });
  });

  it('antecipa detalhes pedidos e aplica sinopse mesmo antes do índice do tipo', async () => {
    const first = stack(); const src: SourceRecord = { id: 'detalhes', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    first.engine.load_m3u(src.id, enc(playlist()));
    const pages: { kind: string; json: string }[] = [];
    for (const kind of ['meta_live', 'meta_vod', 'meta_series', 'live', 'vod', 'series', 'episodes']) {
      let offset = 0;
      for (;;) {
        const info = JSON.parse(first.engine.parsed_cache_page!(src.id, kind, offset, 256)) as { next: number; done: boolean; rows: Record<string, unknown>[] };
        if (kind === 'vod') for (const row of info.rows) row.plot = 'Sinopse guardada separadamente';
        pages.push({ kind, json: JSON.stringify(info) });
        if (info.done) break;
        offset = info.next;
      }
    }
    first.engine.parsed_cache_begin!(src.id);
    for (const page of pages) first.engine.parsed_cache_push!(page.kind, page.json);
    first.engine.parsed_cache_commit!();
    const movie = first.core.page('vod', '', 0, 1).items[0];
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await (loader as unknown as { queueParsedWrite(s: SourceRecord): Promise<boolean> }).queueParsedWrite(src);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const events: string[] = [];
    let reader!: SourceLoader;
    reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined,
      onCacheProgress: (kind, percent) => { if (kind === 'live' && percent > 0) { events.push('live'); if (events.length === 1) reader.prioritizeDetails(); } },
      onDetailsReady: () => events.push('details'),
    });
    await reader.loadAllFromCache([src], true);
    expect(events.slice(0, 2)).toEqual(['live', 'details']);
    expect(next.core.item(movie.id)?.plot).toBe('Sinopse guardada separadamente');
  });

  it('publica catálogo provisório antes dos episódios sem trocar a geração durável', async () => {
    const first = stack();
    const src: SourceRecord = { id: 'precoce', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    first.engine.load_m3u(src.id, enc(playlist()));
    const store = new Store(new MemoryKV());
    const net = new Net();
    let prepared!: { generation: string; manifest: string; buffers?: Record<string, ArrayBuffer> };
    let notify!: () => void, release!: () => void, entered!: () => void;
    let releasePart!: () => void, enteredPart!: () => void;
    const partBlocked = new Promise<void>(resolve => { enteredPart = resolve; });
    const partGate = new Promise<void>(resolve => { releasePart = resolve; });
    const ready = new Promise<void>(resolve => { notify = resolve; });
    const blocked = new Promise<void>(resolve => { entered = resolve; });
    const gate = new Promise<void>(resolve => { release = resolve; });
    const put = first.inner.put.bind(first.inner);
    vi.spyOn(first.inner, 'put').mockImplementation(async (key, bytes, signal) => {
      if (key.startsWith('parsed:precoce:part:') && key.endsWith(':0')) { enteredPart(); await partGate; }
      if (key.includes('parsed-episodes:precoce:') && key.endsWith(':page:0')) { entered(); await gate; }
      return put(key, bytes, signal);
    });
    const writer = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined,
      offThread: true, onCatalogPrepared: value => { prepared = value; notify(); } });
    writer.beginGeneration(src.id);
    const write = (writer as unknown as { queueParsedWrite(s: SourceRecord): Promise<boolean> }).queueParsedWrite(src);
    try {
      await ready; await partBlocked;
      expect(await first.inner.get(Object.keys(prepared.buffers!)[0])).toBeNull();
      releasePart();
      await blocked;
      expect(await first.inner.get('parsed-generation:precoce')).toBeNull();
      expect(Object.keys(prepared.buffers ?? {})).toHaveLength(5);
      const transferred = { ...prepared, buffers: Object.fromEntries(Object.entries(prepared.buffers ?? {}).map(([key, value]) => [key, value.slice(0)])) };
      const cancelled = stack(); const cancelledBlobs = new PackedBlobStore(first.inner); cancelledBlobs.setCodec(cancelled.codec);
      const abort = new AbortController();
      const cancelledReader = new SourceLoader({ core: cancelled.core, blobs: cancelledBlobs, net, store, nowSec: () => 1, onStatus: () => undefined,
        onCacheProgress: (_kind, percent) => { if (percent > 0) abort.abort(); } });
      expect(await (cancelledReader as unknown as { readParsed(s: SourceRecord, p: typeof prepared, epoch: undefined, signal: AbortSignal): Promise<boolean> }).readParsed(src, transferred, undefined, abort.signal)).toBe(false);
      expect(cancelled.core.page('series', '', 0, 10).total).toBe(0);
      const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
      const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
      (reader as unknown as { records: Map<string, SourceRecord> }).records.set(src.id, src);
      const reads = vi.spyOn(first.inner, 'get');
      expect(await (reader as unknown as { readParsed(s: SourceRecord, p: typeof prepared): Promise<boolean> }).readParsed(src, prepared)).toBe(true);
      expect(reads.mock.calls.filter(([key]) => key.startsWith('parsed:precoce:part:'))).toHaveLength(0);
      reads.mockRestore();
      expect(next.core.page('series', '', 0, 10).items.length).toBeGreaterThan(0);
      const firstSeries = next.core.page('series', '', 0, 1).items[0];
      expect(next.core.seriesInfo(firstSeries.id)?.loaded).toBe(false);
      let releaseEpisodes!: () => void;
      const episodeWait = new Promise<void>(resolve => { releaseEpisodes = resolve; });
      (reader as unknown as { earlyEpisodeWait: Map<string, Promise<void>> }).earlyEpisodeWait.set(src.id, episodeWait);
      let opened = false;
      const opening = reader.ensureSeriesInfo(firstSeries.id).then(() => { opened = true; });
      await Promise.resolve();
      expect(opened).toBe(false);
      release();
      expect(await write).toBe(true);
      await writer.finishGeneration(src.id, true);
      expect(await (reader as unknown as { readParsed(s: SourceRecord): Promise<boolean> }).readParsed(src)).toBe(true);
      releaseEpisodes();
      await opening;
      expect(next.core.seriesInfo(firstSeries.id)).toEqual(first.core.seriesInfo(firstSeries.id));
    } finally { releasePart(); release(); }
  }, 15000);

  it('retira cada parte adiada antes de gravar a seguinte e preserva as restantes em erro', async () => {
    const parts = [1, 2, 3];
    const remaining: number[][] = [];
    await expect(drainDeferredParts(parts, async part => {
      remaining.push(parts.slice());
      if (part === 2) throw new Error('falha');
    })).rejects.toThrow('falha');
    expect(remaining).toEqual([[2, 3], [3]]);
    expect(parts).toEqual([3]);
    await drainDeferredParts(parts, async () => {});
    expect(parts).toEqual([]);
  });

  it('grava todas as partes mesmo quando a transferência falha', async () => {
    const first = stack();
    const src: SourceRecord = { id: 'falha-post', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    first.engine.load_m3u(src.id, enc(playlist()));
    const put = vi.spyOn(first.inner, 'put');
    const writer = new SourceLoader({ core: first.core, blobs: first.blobs, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined,
      offThread: true, onCatalogPrepared: prepared => { expect(postPrepared({ postMessage: () => { throw new Error('falha'); } }, prepared)).toBe(false); } });
    writer.beginGeneration(src.id);
    expect(await (writer as unknown as { queueParsedWrite(s: SourceRecord): Promise<boolean> }).queueParsedWrite(src)).toBe(true);
    const keys = put.mock.calls.map(([key]) => key);
    const partPositions = keys.map((key, i) => key.startsWith('parsed:falha-post:part:') ? i : -1).filter(i => i >= 0);
    expect(partPositions).toHaveLength(6);
    expect(keys.findIndex(key => key.includes(':manifest:'))).toBeGreaterThan(Math.max(...partPositions));
  });

  it('grava por parte sem anunciar quando a interface não adota antecipadamente', async () => {
    const first = stack();
    const src: SourceRecord = { id: 'normal', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    first.engine.load_m3u(src.id, enc(playlist()));
    const callback = vi.fn();
    const put = vi.spyOn(first.inner, 'put');
    const writer = new SourceLoader({ core: first.core, blobs: first.blobs, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined,
      offThread: true, onCatalogPrepared: callback, shouldPrepareCatalog: () => false });
    writer.beginGeneration(src.id);
    expect(await (writer as unknown as { queueParsedWrite(s: SourceRecord): Promise<boolean> }).queueParsedWrite(src)).toBe(true);
    expect(callback).not.toHaveBeenCalled();
    const calls = put.mock.calls.map(([key]) => key);
    expect(calls.filter(key => key.startsWith('parsed:normal:part:'))).toHaveLength(6);
    expect(calls.findIndex(key => key.includes(':manifest:'))).toBeGreaterThan(calls.findIndex(key => key.startsWith('parsed:normal:part:')));
  });

  it('agrupa os episódios no worker e os restaura por série', async () => {
    const first = stack();
    const src: SourceRecord = { id: 'lotes', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const lines = ['#EXTM3U\n'];
    for (let i = 1; i <= 4100; i++) lines.push(`#EXTINF:-1,Série S01E${i}\nhttp://srv.invalid/series/u/p/${i}.mkv\n`);
    first.engine.load_m3u(src.id, enc(lines.join('')));
    const store = new Store(new MemoryKV()); const net = new Net();
    const writer = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined, offThread: true });
    expect(await (writer as unknown as { queueParsedWrite(s: SourceRecord): Promise<boolean> }).queueParsedWrite(src)).toBe(true);
    const keys = await first.inner.listKeys('parsed-episodes:lotes:');
    expect(keys.filter(key => key.includes(':page:'))).toHaveLength(3);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    const series = next.core.page('series', '', 0, 1).items[0];
    await reader.ensureSeriesInfo(series.id);
    expect(next.core.seriesInfo(series.id)).toEqual(first.core.seriesInfo(series.id));
  }, 30000);

  it('libera uma série durante a migração antes das demais páginas', async () => {
    const first = stack();
    const src: SourceRecord = { id: 'migracao-parcial', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    let text = playlist();
    for (let i = 1; i <= 300; i++) text += `#EXTINF:-1,Outra Série S01E${i}\nhttp://srv.invalid/series/u/p/outra${i}.mkv\n`;
    await first.blobs.put('playlist:migracao-parcial', enc(text));
    const writer = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await writer.loadFromCache(src); await writer.persistPendingParsed([src]);
    for (const key of await first.inner.listKeys('parsed-episodes:migracao-parcial:')) await first.inner.delete(key);
    const firstSeries = first.core.page('series', '', 0, 10).items.find(item => (first.core.seriesInfo(item.id)?.seasons?.length ?? 0) === 3)!;
    const originalPut = first.inner.put.bind(first.inner);
    let release!: () => void, entered!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const blocked = new Promise<void>(resolve => { entered = resolve; });
    vi.spyOn(first.inner, 'put').mockImplementation(async (key, bytes, signal) => {
      if (key.endsWith(':page:1')) { entered(); await gate; }
      return originalPut(key, bytes, signal);
    });
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    try {
      await reader.loadAllFromCache([src], true);
      await blocked;
      const loaded = await Promise.race([reader.ensureSeriesInfo(firstSeries.id).then(() => true), new Promise<boolean>(resolve => setTimeout(() => resolve(false), 2000))]);
      expect(loaded).toBe(true);
      expect(next.core.seriesInfo(firstSeries.id)).toEqual(first.core.seriesInfo(firstSeries.id));
    } finally { release(); }
  }, 15000);

  it('não restaura episódios no boot e carrega somente a série pedida', async () => {
    const first = stack(); const src: SourceRecord = { id: 'episodios-prioridade', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    const text = playlist() + '#EXTINF:-1,Outra Série S01E01\nhttp://srv.invalid/series/u/p/extra.mkv\n';
    await first.blobs.put('playlist:episodios-prioridade', enc(text));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    // Simula um cache v7 gerado por versão anterior, sem o índice secundário.
    for (const key of await first.inner.listKeys('parsed-episodes:episodios-prioridade:')) await first.inner.delete(key);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const pushed = vi.spyOn(next.engine as Required<EngineApi>, 'parsed_cache_push_compact');
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await reader.loadAllFromCache([src], true);
    const series = next.core.page('series', '', 0, 10).items;
    expect(series).toHaveLength(2);
    expect(pushed.mock.calls.filter(([kind]) => kind === 'episodes')).toHaveLength(0);
    expect(next.core.seriesInfo(series[0].id)?.loaded).toBe(false);
    await reader.ensureSeriesInfo(series[0].id);
    expect(next.core.seriesInfo(series[0].id)).toEqual(first.core.seriesInfo(series[0].id));
    expect(next.core.seriesInfo(series[1].id)?.loaded).toBe(false);
    await (reader as unknown as { episodeIndexes: Map<string, Promise<unknown>> }).episodeIndexes.get(src.id);
    const indexedKeys = await first.inner.listKeys('parsed-episodes:episodios-prioridade:');
    expect(indexedKeys.some(key => key.endsWith(':index'))).toBe(true);
    // Uma página desaparecida invalida o índice e é reconstruída a partir do cache original.
    const page = indexedKeys.find(key => key.endsWith(':page:0'))!;
    await first.inner.delete(page);
    const third = stack(); const thirdBlobs = new PackedBlobStore(first.inner); thirdBlobs.setCodec(third.codec);
    const retry = new SourceLoader({ core: third.core, blobs: thirdBlobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await retry.loadFromCache(src);
    await retry.ensureSeriesInfo(series[0].id);
    expect(third.core.seriesInfo(series[0].id)).toEqual(first.core.seriesInfo(series[0].id));
    expect(await first.inner.get(page)).not.toBeNull();
  });

  it('cai para o M3U quando uma parte publicada está corrompida e preserva o manifesto no upload', async () => {
    const first = stack(); const text = enc(playlist());
    const src: SourceRecord = { id: 'corr', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:corr', text);
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await first.blobs.get('parsed:corr:manifest'))!)) as { parts: { key: string }[] };
    await first.blobs.put(manifest.parts[0].key, enc('{'));
    const other = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(other.codec);
    const parser = vi.spyOn(other.engine, 'load_m3u_begin');
    const reader = new SourceLoader({ core: other.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true); expect(parser).toHaveBeenCalledOnce();
    const before = await blobs.get('parsed:corr:manifest');
    await reader.storeUpload('corr', text); expect(await blobs.get('parsed:corr:manifest')).toEqual(before);
  });

  it('remove manifesto e todas as partes após remoção de fonte', async () => {
    const first = stack(); const src: SourceRecord = { id: 'remover', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:remover', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    await first.inner.put('parsed:remover:part:incompleta:0', enc('incompleta'));
    loader.forget(src.id);
    for (let i = 0; i < 100 && (await first.inner.listKeys('parsed:remover:')).length; i++) await new Promise(resolve => setTimeout(resolve, 1));
    expect(await first.inner.listKeys('parsed:remover:')).toEqual([]);
  });

  it('preserva a playlist anterior se a atualização é interrompida após gravar a nova', async () => {
    const a = stack(); let text = enc(playlist());
    const src: SourceRecord = { id: 'refreshcache', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net({ fetchImpl: async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer }) });
    const loader = new SourceLoader({ core: a.core, blobs: a.blobs, net, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await a.blobs.put('playlist:refreshcache', text); await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    expect(await a.blobs.get('parsed:refreshcache:manifest')).not.toBeNull();
    const oldManifest = await a.blobs.get('parsed:refreshcache:manifest');
    const oldParts = await a.inner.listKeys('parsed:refreshcache:part:');
    text = enc(playlist() + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n');
    const put = vi.spyOn(a.blobs, 'putStored');
    put.mockImplementation(async (key, bytes) => {
      if (key.startsWith('playlist:refreshcache:generation:')) { await a.inner.put(key, bytes); throw new Error('interrompida'); }
      return a.inner.put(key, bytes);
    });
    await expect(loader.refresh(src)).rejects.toThrow('interrompida');
    expect(await a.blobs.get('parsed:refreshcache:manifest')).toEqual(oldManifest);
    expect(await a.inner.listKeys('parsed:refreshcache:part:')).toEqual(oldParts);
    const reopened = stack(); const blobs = new PackedBlobStore(a.inner); blobs.setCodec(reopened.codec);
    const parser = vi.spyOn(reopened.engine, 'load_m3u_begin');
    const reader = new SourceLoader({ core: reopened.core, blobs, net, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(parser).not.toHaveBeenCalled();
    expect(JSON.parse(reopened.engine.counts()).live).toBe(400);
    await reader.persistPendingParsed([src]);
    const again = stack(); const againBlobs = new PackedBlobStore(a.inner); againBlobs.setCodec(again.codec);
    const againParser = vi.spyOn(again.engine, 'load_m3u_begin');
    const againReader = new SourceLoader({ core: again.core, blobs: againBlobs, net, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    expect(await againReader.loadFromCache(src)).toBe(true);
    expect(againParser).not.toHaveBeenCalled();
    expect(JSON.parse(again.engine.counts()).live).toBe(400);
    put.mockRestore();
    await loader.refresh(src);
    expect(await loader.waitForParsed(src.id)).toBe(true);
    const generation = new TextDecoder().decode((await a.blobs.get('parsed-generation:refreshcache'))!);
    expect(await a.blobs.get(`parsed:refreshcache:manifest:${generation}`)).not.toEqual(oldManifest);
    expect(JSON.parse(a.engine.counts()).live).toBe(401);
  });

  it.each(['playlist', 'playlist-depois', 'parte', 'parte-depois', 'manifesto', 'manifesto-depois', 'ponteiro'])('descarta geração cancelada em %s', async (point) => {
    const a = stack(); const old = enc(playlist()); let text = old;
    const src: SourceRecord = { id:'atomica', name:'teste', kind:'m3u_url', url:'http://lista.invalid/p',
      username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const store = new Store(new MemoryKV()); const ctl = new AbortController();
    const net = new Net({ fetchImpl: async () => ({ ok:true, status:200, headers:{get:()=>null}, arrayBuffer:async()=>text.buffer as ArrayBuffer }) });
    const loader = new SourceLoader({ core:a.core, blobs:a.blobs, net, store, nowSec:()=>1, onStatus:()=>{},
      offThread:true, isCancelled:()=>ctl.signal.aborted, cancelSignal:()=>ctl.signal });
    await a.blobs.put('playlist:atomica', old); await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const previous = await a.inner.get('playlist:atomica');
    const oldManifest = await a.blobs.get('parsed:atomica:manifest');
    const put = a.inner.put.bind(a.inner);
    vi.spyOn(a.inner, 'put').mockImplementation(async (key, bytes, signal) => {
      const target = point.replace('-depois', '');
      const hit = target === 'playlist' ? key.startsWith('playlist:atomica:generation:') :
        target === 'parte' ? key.startsWith('parsed:atomica:part:') :
        target === 'manifesto' ? key.startsWith('parsed:atomica:manifest:') : key === 'parsed-generation:atomica';
      if (hit && !point.endsWith('-depois')) ctl.abort();
      await put(key, bytes, signal);
      if (hit && point.endsWith('-depois')) ctl.abort();
    });
    text = enc(playlist() + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n');
    loader.beginGeneration(src.id);
    try {
      await loader.refresh(src);
      if (!await loader.waitForParsed(src.id)) throw new Error('cache incompleto');
      await loader.finishGeneration(src.id, true);
    } catch { await loader.finishGeneration(src.id, false); }
    expect(ctl.signal.aborted).toBe(true);
    expect(await a.inner.get('playlist:atomica')).toEqual(previous);
    expect(await a.blobs.get('parsed:atomica:manifest')).toEqual(oldManifest);
    expect(await a.blobs.get('parsed-generation:atomica')).toBeNull();
    expect(await a.inner.listKeys('playlist:atomica:generation:')).toEqual([]);
  });
  it('publica playlist e catálogo juntos pela nova geração e reabre após boot', async () => {
    const a = stack(); const old = enc(playlist()); let text = old;
    const src: SourceRecord = { id:'publicada', name:'teste', kind:'m3u_url', url:'http://lista.invalid/p',
      username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const store = new Store(new MemoryKV());
    const net = new Net({ fetchImpl: async () => ({ ok:true, status:200, headers:{get:()=>null}, arrayBuffer:async()=>text.buffer as ArrayBuffer }) });
    const loader = new SourceLoader({ core:a.core, blobs:a.blobs, net, store, nowSec:()=>1, onStatus:()=>{}, offThread:true });
    await a.blobs.put('playlist:publicada', old); await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    text = enc(playlist() + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n');
    loader.beginGeneration(src.id); await loader.refresh(src);
    expect(await loader.waitForParsed(src.id)).toBe(true);
    expect(await a.blobs.get('parsed-generation:publicada')).toBeNull();
    await loader.finishGeneration(src.id, true);
    expect(await a.blobs.get('parsed-generation:publicada')).not.toBeNull();
    const next = stack(); const blobs = new PackedBlobStore(a.inner); blobs.setCodec(next.codec);
    const reloaded = new SourceLoader({ core:next.core, blobs, net, store, nowSec:()=>1, onStatus:()=>{} });
    expect(await reloaded.loadFromCache(src)).toBe(true);
    expect(JSON.parse(next.engine.counts()).live).toBe(401);
  });
  it('cancelamento antes do commit preserva ponteiro e episódios sob demanda', async () => {
    const first = stack(); const text = enc(playlist());
    const src: SourceRecord = { id:'cancelar-episodios', name:'teste', kind:'m3u_url', url:'http://lista.invalid/p', username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const store = new Store(new MemoryKV());
    const net = new Net({ fetchImpl: async () => ({ ok:true, status:200, headers:{get:()=>null}, arrayBuffer:async()=>text.buffer as ArrayBuffer }) });
    await first.blobs.put('playlist:cancelar-episodios', text);
    const writer = new SourceLoader({core:first.core, blobs:first.blobs, net, store, nowSec:()=>1, onStatus:()=>{}});
    await writer.loadFromCache(src); await writer.persistPendingParsed([src]);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    let cancelled = false;
    const reader = new SourceLoader({core:next.core, blobs, net, store, nowSec:()=>1, onStatus:()=>{}, isCancelled:()=>cancelled});
    await reader.loadFromCache(src);
    const series = next.core.page('series','',0,1).items[0];
    const original = first.inner.put.bind(first.inner);
    vi.spyOn(first.inner, 'put').mockImplementation(async (key, data, signal) => {
      await original(key, data, signal);
      if (key.startsWith('playlist:cancelar-episodios:generation:')) cancelled = true;
    });
    await expect(reader.refresh(src)).rejects.toMatchObject({name:'AbortError'});
    cancelled = false;
    expect(await blobs.get('parsed-generation:cancelar-episodios')).toBeNull();
    await reader.ensureSeriesInfo(series.id);
    expect(next.core.seriesInfo(series.id)).toEqual(first.core.seriesInfo(series.id));
    const reloaded = stack(); const again = new PackedBlobStore(first.inner); again.setCodec(reloaded.codec);
    expect(await new SourceLoader({core:reloaded.core, blobs:again, net, store, nowSec:()=>1, onStatus:()=>{}}).loadFromCache(src)).toBe(true);
  });

  it('preserva séries abertas durante a adoção usando episódios da geração nova', async () => {
    const first = stack(); let text = enc(playlist());
    const src: SourceRecord = { id:'adocao-series', name:'teste', kind:'m3u_url', url:'http://lista.invalid/p', username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const store = new Store(new MemoryKV());
    const net = new Net({ fetchImpl: async () => ({ ok:true, status:200, headers:{get:()=>null}, arrayBuffer:async()=>text.buffer as ArrayBuffer }) });
    const writer = new SourceLoader({core:first.core, blobs:first.blobs, net, store, nowSec:()=>1, onStatus:()=>{}, offThread:true});
    await first.blobs.put('playlist:adocao-series', text); await writer.loadFromCache(src); await writer.persistPendingParsed([src]);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reader = new SourceLoader({core:next.core, blobs, net, store, nowSec:()=>1, onStatus:()=>{}});
    expect(await reader.loadFromCache(src)).toBe(true);
    const series = next.core.page('series','',0,1).items[0];
    await reader.ensureSeriesInfo(series.id);
    expect(next.core.seriesInfo(series.id)?.loaded).toBe(true);
    text = enc(playlist().replace('/series/u/p/101.mkv', '/series/u/p/991.mkv') + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n');
    writer.beginGeneration(src.id); await writer.refresh(src); expect(await writer.waitForParsed(src.id)).toBe(true); await writer.finishGeneration(src.id, true);
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(next.core.seriesInfo(series.id)).toEqual(first.core.seriesInfo(series.id));
    expect(next.core.seriesInfo(series.id)?.loaded).toBe(true);
  });

  it('descarta índices antigos de episódios após três atualizações adotadas', async () => {
    const first = stack(); let text = enc(playlist());
    const src: SourceRecord = { id:'limpeza-episodios', name:'teste', kind:'m3u_url', url:'http://lista.invalid/p', username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const store = new Store(new MemoryKV());
    const net = new Net({ fetchImpl: async () => ({ ok:true, status:200, headers:{get:()=>null}, arrayBuffer:async()=>text.buffer as ArrayBuffer }) });
    const writer = new SourceLoader({ core:first.core, blobs:first.blobs, net, store, nowSec:()=>1, onStatus:()=>{}, offThread:true });
    await first.blobs.put('playlist:limpeza-episodios', text); await writer.loadFromCache(src); await writer.persistPendingParsed([src]);
    const sizes: number[] = [];
    for (let n = 0; n < 3; n++) {
      text = enc(playlist() + `#EXTINF:-1,Canal novo ${n}\nhttp://srv.invalid/live/u/p/novo${n}.ts\n`);
      writer.beginGeneration(src.id); await writer.refresh(src); expect(await writer.waitForParsed(src.id)).toBe(true); await writer.finishGeneration(src.id, true);
      const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
      const adopter = new SourceLoader({core:next.core, blobs, net, store, nowSec:()=>1, onStatus:()=>{}});
      expect(await adopter.loadFromCache(src)).toBe(true);
      const keys = await first.inner.listKeys('parsed-episodes:limpeza-episodios:');
      expect(keys.filter(key => key.endsWith(':index'))).toHaveLength(1);
      sizes.push(keys.length);
    }
    expect(sizes).toEqual([sizes[0], sizes[0], sizes[0]]);
  });

  it('aceita geração vinculada ao manifesto e à playlist em chaves legadas', async () => {
    const a = stack(); const src: SourceRecord = { id:'compat', name:'teste', kind:'m3u_url',
      url:'http://lista.invalid/p', username:null, secret_ref:null, user_agent:null, refresh_hours:null };
    const store = new Store(new MemoryKV()); const net = new Net({ fetchImpl: async () => { throw new Error('sem rede'); } });
    const loader = new SourceLoader({ core:a.core, blobs:a.blobs, net, store, nowSec:()=>1, onStatus:()=>{} });
    await a.blobs.put('playlist:compat', enc(playlist())); await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = JSON.parse(new TextDecoder().decode((await a.blobs.get('parsed:compat:manifest'))!));
    manifest.generation = 'geracao-antiga';
    await a.blobs.put('parsed:compat:manifest', enc(JSON.stringify(manifest)));
    await a.blobs.put('parsed-generation:compat', enc('geracao-antiga'));
    const b = stack(); const blobs = new PackedBlobStore(a.inner); blobs.setCodec(b.codec);
    const parser = vi.spyOn(b.engine, 'load_m3u_begin');
    const restored = new SourceLoader({ core:b.core, blobs, net, store, nowSec:()=>1, onStatus:()=>{} });
    expect(await restored.loadFromCache(src)).toBe(true);
    expect(parser).not.toHaveBeenCalled();
    expect(JSON.parse(b.engine.counts()).live).toBe(400);
  });
  it('aguarda reprodução terminar antes de regravar o cache após fallback', async () => {
    const first = stack(); const src: SourceRecord = { id: 'fallback', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    await first.blobs.put('playlist:fallback', enc(playlist()));
    let playing = true;
    const deps = { core: first.core, blobs: first.blobs, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, isPlaying: () => playing };
    const loader = new SourceLoader(deps);
    await loader.loadAllFromCache([src], true);
    expect(await first.blobs.get('parsed:fallback:manifest')).toBeNull();
    playing = false;
    expect(await loader.waitForParsed(src.id)).toBe(true);
    const next = stack(); const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const parser = vi.spyOn(next.engine, 'load_m3u_begin');
    const reader = new SourceLoader({ ...deps, core: next.core, blobs, isPlaying: () => false });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(parser).not.toHaveBeenCalled();
    expect(next.engine.counts()).toBe(first.engine.counts());
  });

  it('um upload novo invalida também a prévia pessoal e vence a playlist anterior', async () => {
    const first = stack(); const src: SourceRecord = { id: 'arquivo', name: 'Arquivo', kind: 'm3u_file', url: 'arquivo.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:arquivo', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src);
    first.engine.toggle_favorite(first.core.page('live', '', 0, 1).items[0].id);
    await loader.persistPendingParsed([src]);
    await loader.storeUpload(src.id, enc(playlist() + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n'));
    const next = stack(); next.engine.load_user_json(first.engine.user_json());
    const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const home = vi.spyOn(next.engine, 'cache_home_load');
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await reader.loadAllFromCache([src], true);
    expect(home).not.toHaveBeenCalled();
    expect(JSON.parse(next.engine.counts()).live).toBe(401);
  });

  it('restaura itens pessoais por ID antes de ler os índices e descarta cópia de outra geração', async () => {
    const first = stack(); const src: SourceRecord = { id: 'inicio', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const net = new Net(); const store = new Store(new MemoryKV());
    await first.blobs.put('playlist:inicio', enc(playlist()));
    const loader = new SourceLoader({ core: first.core, blobs: first.blobs, net, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src);
    const selected = first.core.page('live', '', 350, 1).items[0];
    expect(first.engine.toggle_favorite(selected.id)).toBe(true);
    await loader.persistPendingParsed([src]);
    const [homeKey] = await first.inner.listKeys('parsed-home:inicio:');
    expect(homeKey).toBeTruthy();
    const next = stack(); next.engine.load_user_json(first.engine.user_json());
    const blobs = new PackedBlobStore(first.inner); blobs.setCodec(next.codec);
    const reads = vi.spyOn(first.inner, 'get');
    let observed = false;
    const reader = new SourceLoader({ core: next.core, blobs, net, store, nowSec: () => 1, onStatus: () => undefined, onHomeReady: () => {
      observed = true;
      expect(next.core.item(selected.id)?.id).toBe(selected.id);
      expect(next.core.favorites(12).map(item => item.id)).toContain(selected.id);
      expect(reads.mock.calls.filter(([key]) => key.startsWith('parsed:inicio:part:'))).toHaveLength(0);
    } });
    await reader.loadAllFromCache([src], true);
    expect(observed).toBe(true);
    expect(next.core.item(selected.id)?.id).toBe(selected.id);
    const home = JSON.parse(new TextDecoder().decode((await blobs.get(homeKey))!));
    home.anchor = 'parsed:inicio:part:outra-geracao';
    await blobs.put(homeKey, enc(JSON.stringify(home)));
    const third = stack(); third.engine.load_user_json(first.engine.user_json());
    const thirdBlobs = new PackedBlobStore(first.inner); thirdBlobs.setCodec(third.codec);
    const ready = vi.fn();
    await new SourceLoader({ core: third.core, blobs: thirdBlobs, net, store, nowSec: () => 1, onStatus: () => undefined, onHomeReady: ready }).loadAllFromCache([src], true);
    expect(ready).not.toHaveBeenCalled();
  });

  it('não anuncia geração nova se a gravação das partes falhar', async () => {
    const a = stack(); const src: SourceRecord = { id: 'falha-parte', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    let text = enc(playlist());
    const net = new Net({ fetchImpl: async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer }) });
    const loader = new SourceLoader({ core: a.core, blobs: a.blobs, net, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await a.blobs.put('playlist:falha-parte', text); await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const manifest = await a.blobs.get('parsed:falha-parte:manifest');
    const put = vi.spyOn(a.blobs, 'putStored');
    put.mockImplementation(async (key, bytes) => {
      if (key.startsWith('parsed:falha-parte:part:')) throw new Error('gravação interrompida');
      return a.inner.put(key, bytes);
    });
    text = enc(playlist() + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n');
    await loader.refresh(src);
    expect(await loader.waitForParsed(src.id)).toBe(false);
    expect(await a.blobs.get('parsed:falha-parte:manifest')).toEqual(manifest);
  });

  it('restaura o manifesto anterior se a geração mudar durante a troca', async () => {
    const a = stack(); const src: SourceRecord = { id: 'troca', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const text = enc(playlist()); await a.blobs.put('playlist:troca', text);
    const loader = new SourceLoader({ core: a.core, blobs: a.blobs, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await loader.loadFromCache(src); await loader.persistPendingParsed([src]);
    const old = await a.blobs.get('parsed:troca:manifest');
    let announce!: () => void; let release!: () => void;
    const started = new Promise<void>(resolve => { announce = resolve; });
    const gate = new Promise<void>(resolve => { release = resolve; });
    const originalPut = a.blobs.put.bind(a.blobs);
    let intercepted = false;
    vi.spyOn(a.blobs, 'put').mockImplementation(async (key, bytes) => {
      await originalPut(key, bytes);
      if (key === 'parsed:troca:manifest' && !intercepted) { intercepted = true; announce(); await gate; }
    });
    const writer = loader as unknown as { queueParsedWrite(s: SourceRecord): Promise<boolean> };
    const write = writer.queueParsedWrite(src);
    await started;
    const upload = loader.storeUpload(src.id, text);
    release();
    expect(await write).toBe(false); await upload;
    expect(await a.blobs.get('parsed:troca:manifest')).toEqual(old);
  });

  it('JSON e texto pequeno', async () => {
    const { blobs } = stack();
    const json = enc(JSON.stringify({ cats: '[]', items: '[{"a":1}]' }));
    await blobs.put('xtream:a:live', json);
    expect(await blobs.get('xtream:a:live')).toEqual(json);
    await blobs.put('vazio', new Uint8Array(0));
    expect((await blobs.get('vazio'))?.length).toBe(0);
  });

  it('refresh baixa em fluxo, grava comprimido e o cache carrega em outra sessão', async () => {
    const { core, inner, blobs } = stack();
    const text = enc(playlist());
    const fetchImpl: FetchLike = async () => ({
      ok: true,
      status: 200,
      headers: { get: (n: string) => (n === 'content-length' ? String(text.length) : null) },
      arrayBuffer: async () => text.buffer as ArrayBuffer,
      body: {
        getReader() {
          let off = 0;
          return {
            async read() {
              if (off >= text.length) return { done: true };
              const v = text.subarray(off, off + 700);
              off += 700;
              return { done: false, value: v };
            },
          };
        },
      },
    });
    const src: SourceRecord = {
      id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u',
      username: null, secret_ref: null, user_agent: null, refresh_hours: null,
    };
    const store = new Store(new MemoryKV());
    const deps = { core, net: new Net({ fetchImpl }), blobs, store, nowSec: () => 1000, onStatus: () => undefined };
    const loader = new SourceLoader(deps);
    const r = await loader.refresh(src);
    expect(r).toEqual({ live: 400, vod: 1, series: 1 });
    const generation = new TextDecoder().decode((await blobs.get('parsed-generation:s1'))!);
    const stored = (await inner.get(`playlist:s1:generation:${generation}`)) as Uint8Array;
    expect(isPackedBlob(stored)).toBe(true);
    expect(stored.length).toBeLessThan(text.length / 4);
    expect(store.load<{ srcHosts?: Record<string, string[]> }>('prefs', {}).srcHosts?.s1).toEqual(['srv.invalid']);

    // outra sessão: núcleo novo, mesmo IndexedDB
    const other = stack();
    const blobs2 = new PackedBlobStore(inner);
    blobs2.setCodec((other.core.codec as BlobCodec));
    const loader2 = new SourceLoader({ ...deps, core: other.core, blobs: blobs2, net: new Net({ fetchImpl }) });
    await loader2.loadAllFromCache([src]);
    expect(JSON.parse(other.engine.counts())).toMatchObject({ live: 400, vod: 1, series: 1 });
    const series = core.page('series', '', 0, 5).items[0];
    await loader2.ensureSeriesInfo(series.id);
    const info = other.core.seriesInfo(series.id);
    expect(info?.loaded).toBe(true);
    expect(info?.seasons).toHaveLength(3);
    expect(other.core.playbackRequest(info?.seasons?.[0].episodes[0].id as string).url).toBe(
      'http://srv.invalid/series/u/p/101.mkv',
    );
  });

  it('identifica hosts em linhas divididas entre fatias de bytes', async () => {
    const { core, blobs } = stack();
    const store = new Store(new MemoryKV());
    const loader = new SourceLoader({ core, net: new Net(), blobs, store, nowSec: () => 1, onStatus: () => undefined });
    const probe = loader as unknown as { rememberHosts(id: string, bytes: Uint8Array): Promise<void> };
    const text = '#'.repeat(16370) + '\nhttps://first.invalid/stream\nhttps://second.invalid/stream\n';
    await probe.rememberHosts('s1', enc(text));
    expect(store.load<{ srcHosts?: Record<string, string[]> }>('prefs', {}).srcHosts?.s1).toEqual(['first.invalid', 'second.invalid']);
  });

  it('preserva catálogo e cache quando a resposta é truncada ou vazia', async () => {
    const { core, inner, blobs, engine } = stack();
    let text = enc(playlist());
    const fetchImpl: FetchLike = async () => ({
      ok: true, status: 200, headers: { get: () => null },
      arrayBuffer: async () => text.buffer as ArrayBuffer,
    });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const events: string[] = [];
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: (e) => events.push(e.phase) });
    await loader.refresh(src);
    const old = await inner.get('playlist:s1');
    const counts = engine.counts();
    for (const bad of ['#EXTM3U\n', '#EXTM3U\n#EXTINF:-1,truncado\n']) {
      text = enc(bad);
      await expect(loader.refresh(src)).rejects.toThrow();
      expect(engine.counts()).toEqual(counts);
      expect(await inner.get('playlist:s1')).toEqual(old);
      expect(events[events.length - 1]).toBe('error');
    }
  });

  it('interrupção de rede após o início da resposta não altera a geração anterior', async () => {
    const { core, inner, blobs, engine } = stack();
    const text = enc(playlist());
    let fail = false;
    const fetchImpl: FetchLike = async () => ({
      ok: true, status: 200, headers: { get: () => null },
      arrayBuffer: async () => text.buffer as ArrayBuffer,
      body: { getReader: () => { let read = false; return { read: async () => {
        if (!read) { read = true; return { done: false, value: text.subarray(0, 1000) }; }
        if (fail) throw new Error('conexão interrompida');
        return { done: false, value: text.subarray(1000) };
      } }; } },
    });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    // A primeira versão é semeada diretamente para que o leitor falhe só na segunda.
    await blobs.put('playlist:s1', text);
    engine.load_m3u('s1', text);
    const old = await inner.get('playlist:s1');
    const counts = engine.counts();
    fail = true;
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await expect(loader.refresh(src)).rejects.toThrow();
    expect(engine.counts()).toEqual(counts);
    expect(await inner.get('playlist:s1')).toEqual(old);
  });

  it('falha ao gravar cache não publica a geração preparada', async () => {
    const { core, inner, blobs, engine } = stack();
    const text = enc(playlist());
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    await blobs.put('playlist:s1', text);
    engine.load_m3u('s1', text);
    const old = await inner.get('playlist:s1');
    const counts = engine.counts();
    vi.spyOn(inner, 'put').mockRejectedValue(new Error('disco cheio'));
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await expect(loader.refresh(src)).rejects.toThrow('disco cheio');
    expect(engine.counts()).toEqual(counts);
    expect(await inner.get('playlist:s1')).toEqual(old);
  });

  it('pausa análise e publicação quando player abre durante download', async () => {
    const { core, blobs, engine } = stack();
    const old = enc(playlist());
    const next = enc(playlist() + '#EXTINF:-1,Novo\nhttp://srv.invalid/live/u/p/novo.ts\n');
    engine.load_m3u('s1', old);
    let playing = false;
    let notify: (() => void) | undefined;
    const playerOpened = new Promise<void>((resolve) => { notify = resolve; });
    const fetchImpl: FetchLike = async () => ({
      ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => next.buffer as ArrayBuffer,
      body: { getReader: () => { let phase = 0; return { read: async () => {
        if (phase++ === 0) return { done: false, value: next.subarray(0, 1000) };
        if (phase === 2) { playing = true; notify?.(); return { done: false, value: next.subarray(1000) }; }
        return { done: true };
      } }; } },
    });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, isPlaying: () => playing });
    const refresh = loader.refresh(src);
    await playerOpened;
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(JSON.parse(engine.counts()).live).toBe(400);
    playing = false;
    await refresh;
    expect(JSON.parse(engine.counts()).live).toBe(401);
  });

  it('não relata falha se o cancelamento chega depois do commit', async () => {
    const { core, blobs, engine } = stack();
    const old = enc('#EXTM3U\n#EXTINF:-1,Filme Antigo\nhttp://srv.invalid/movie/a.mp4\n');
    const next = enc('#EXTM3U\n#EXTINF:-1,Filme Novo\nhttp://srv.invalid/movie/b.mp4\n');
    engine.load_m3u('s1', old);
    let cancelled = false;
    const cleanup = engine.retired_cleanup_step!.bind(engine);
    vi.spyOn(engine as Required<EngineApi>, 'retired_cleanup_step').mockImplementation((budget: number) => { cancelled = true; return cleanup(budget); });
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => next.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const statuses: string[] = [];
    const dispatch = vi.spyOn(core, 'dispatch');
    const loader = new SourceLoader({ core, blobs, net: new Net({ fetchImpl }), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: (s) => statuses.push(s.phase), isCancelled: () => cancelled, sourceExists: () => true });
    await expect(loader.refresh(src)).resolves.toMatchObject({ vod: 1 });
    expect(core.page('vod', '', 0, 10).items[0].name).toBe('Filme Novo');
    expect(statuses).toContain('done');
    expect(dispatch.mock.calls.some(([action]) => action.type === 'playlist_parsed')).toBe(true);
    expect((await loader.recentNews()).map(item => item.name)).toContain('Filme Novo');
    const writes = (loader as unknown as { parsedWrites: Map<string, Promise<void>> }).parsedWrites;
    await writes.get('s1');
    expect(await loader.waitForParsed('s1')).toBe(true);
  });

  it('pausa os passos do índice quando o player abre durante a atualização', async () => {
    const { core, blobs, engine } = stack();
    const text = enc(playlist());
    engine.load_m3u('s1', text);
    let playing = false;
    let notify: (() => void) | undefined;
    const playerOpened = new Promise<void>(resolve => { notify = resolve; });
    const step = engine.parsed_cache_index_step!.bind(engine);
    const spy = vi.spyOn(engine as Required<EngineApi>, 'parsed_cache_index_step').mockImplementation((budget: number) => {
      const done = step(budget);
      if (!playing) { playing = true; notify?.(); }
      return done;
    });
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, blobs, net: new Net({ fetchImpl }), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, isPlaying: () => playing });
    const refresh = loader.refresh(src);
    await playerOpened;
    const calls = spy.mock.calls.length;
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(spy.mock.calls.length).toBe(calls);
    spy.mockImplementation(step);
    playing = false;
    await expect(refresh).resolves.toMatchObject({ live: 400 });
  });

  it('reconhece cache já publicado se o cancelamento chega durante limpeza', async () => {
    const first = stack();
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_file', url: 'arquivo.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    await first.blobs.put('upload:s1', enc(playlist()));
    const deps = { net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined };
    const initial = new SourceLoader({ ...deps, core: first.core, blobs: first.blobs });
    expect(await initial.loadFromCache(src)).toBe(true);
    await initial.persistPendingParsed([src]);
    const second = stack();
    const shared = new PackedBlobStore(first.inner);
    shared.setCodec(second.codec);
    let cancelled = false;
    const cleanup = second.engine.retired_cleanup_step!.bind(second.engine);
    vi.spyOn(second.engine as Required<EngineApi>, 'retired_cleanup_step').mockImplementation((budget: number) => { cancelled = true; return cleanup(budget); });
    const loader = new SourceLoader({ ...deps, core: second.core, blobs: shared, isCancelled: () => cancelled, sourceExists: () => !cancelled });
    const read = loader as unknown as { readParsed(source: SourceRecord): Promise<boolean> };
    await expect(read.readParsed(src)).resolves.toBe(true);
    expect(JSON.parse(second.engine.counts()).live).toBe(400);
  });

  it('pausa a limpeza da geração anterior enquanto o player está aberto', async () => {
    const { core, blobs, engine } = stack();
    const text = enc(playlist());
    engine.load_m3u('s1', text);
    let playing = false;
    let notify: (() => void) | undefined;
    const playerOpened = new Promise<void>(resolve => { notify = resolve; });
    const cleanup = engine.retired_cleanup_step!.bind(engine);
    const spy = vi.spyOn(engine as Required<EngineApi>, 'retired_cleanup_step').mockImplementation((budget: number) => {
      if (!playing) { playing = true; notify?.(); return false; }
      return cleanup(budget);
    });
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, blobs, net: new Net({ fetchImpl }), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, isPlaying: () => playing });
    const refresh = loader.refresh(src);
    await playerOpened;
    const calls = spy.mock.calls.length;
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(spy.mock.calls.length).toBe(calls);
    spy.mockImplementation(cleanup);
    playing = false;
    await expect(refresh).resolves.toMatchObject({ live: 400 });
  });

  it('revalida ETag e dispensa publicação para resposta ou conteúdo idêntico', async () => {
    const { core, blobs, engine } = stack();
    const bytes = enc(playlist());
    let status = 200;
    let headers: Record<string, string> | undefined;
    const fetchImpl: FetchLike = async (_url, init) => {
      headers = init?.headers;
      return { ok: status === 200, status, headers: { get: name => name.toLowerCase() === 'etag' ? '"abc"' : null }, arrayBuffer: async () => bytes.buffer as ArrayBuffer };
    };
    const store = new Store(new MemoryKV());
    const src: SourceRecord = { id: 'cond', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, blobs, net: new Net({ fetchImpl }), store, nowSec: () => 1, onStatus: () => undefined });
    const first = await loader.refresh(src);
    await (loader as unknown as { parsedWrites: Map<string, Promise<void>> }).parsedWrites.get(src.id);
    const prepare = vi.spyOn(engine as Required<EngineApi>, 'load_m3u_prepare');
    const push = vi.spyOn(engine as Required<EngineApi>, 'load_m3u_push');
    status = 304;
    expect(await loader.refresh(src)).toEqual(first);
    expect(headers?.['If-None-Match']).toBe('"abc"');
    expect(loader.wasUnchanged(src.id)).toBe(true);
    expect(prepare).not.toHaveBeenCalled();
    status = 200;
    expect(await loader.refresh(src)).toEqual(first);
    expect(loader.wasUnchanged(src.id)).toBe(true);
    expect(prepare).not.toHaveBeenCalled();
    expect(push).not.toHaveBeenCalled();
  });

  it('calcula contagens e mostra novidades que permanecem por até 72 horas', async () => {
    const { core, blobs } = stack();
    let now = 1000;
    let text = enc('#EXTM3U\n#EXTINF:-1,Filme A\nhttp://srv.invalid/movie/u/p/a.mp4\n#EXTINF:-1,Filme B\nhttp://srv.invalid/movie/u/p/b.mp4\n');
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const events: { phase: string; diff?: { added: number[]; removed: number[] } }[] = [];
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => now, onStatus: (e) => events.push(e) });
    await loader.refresh(src);
    expect(await loader.recentNews()).toEqual([]);
    text = enc('#EXTM3U\n#EXTINF:-1,Filme B\nhttp://srv.invalid/movie/u/p/b.mp4\n#EXTINF:-1,Filme C\nhttp://srv.invalid/movie/u/p/c.mp4\n');
    now += 30;
    await loader.refresh(src);
    expect(events.filter((e) => e.phase === 'done').slice(-1)[0]?.diff).toEqual({ added: [0, 1, 0], removed: [0, 1, 0], previous: 2 });
    expect((await loader.recentNews()).map((i) => i.name)).toEqual(['Filme C']);
    now += 72 * 3600;
    expect(await loader.recentNews()).toEqual([]);
  });

  it('não publica uma geração se o player abriu durante a gravação do cache', async () => {
    const { core, inner, blobs, engine } = stack();
    const old = enc('#EXTM3U\n#EXTINF:-1,Canal Um\nhttp://srv.invalid/1.ts\n');
    const next = enc('#EXTM3U\n#EXTINF:-1,Canal Dois\nhttp://srv.invalid/2.ts\n');
    engine.load_m3u('s1', old);
    let playing = false;
    let notify: (() => void) | undefined;
    const playerOpened = new Promise<void>((resolve) => { notify = resolve; });
    const put = inner.put.bind(inner);
    vi.spyOn(inner, 'put').mockImplementation(async (key, value) => {
      await put(key, value);
      if (key.startsWith('playlist:s1:generation:')) { playing = true; notify?.(); }
    });
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => next.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, isPlaying: () => playing });
    const refresh = loader.refresh(src);
    await playerOpened;
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(core.page('live', '', 0, 10).items[0].name).toBe('Canal Um');
    playing = false;
    await refresh;
    expect(core.page('live', '', 0, 10).items[0].name).toBe('Canal Dois');
  });

  it('cache já aceito abre com órfão final sem aplicar qualidade novamente', async () => {
    const { core, blobs, engine } = stack();
    const text = enc('#EXTM3U\n#EXTINF:-1,Canal\nhttp://srv.invalid/1.ts\n#EXTINF:-1,sem URL\n');
    await blobs.put('playlist:s1', text);
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await loader.loadAllFromCache([src]);
    expect(JSON.parse(engine.counts()).live).toBe(1);
  });

  it('interrompe a restauração antes de publicar uma fonte cancelada', async () => {
    const { core, blobs, engine } = stack();
    const src: SourceRecord = { id: 'cancel', name: 'Teste', kind: 'm3u_file', url: 'arquivo.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    await blobs.put('upload:cancel', enc(playlist()));
    let cancelled = false;
    const push = engine.load_m3u_push.bind(engine);
    vi.spyOn(engine, 'load_m3u_push').mockImplementation((bytes) => { push(bytes); cancelled = true; });
    const loader = new SourceLoader({ core, blobs, net: new Net(), store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, isCancelled: () => cancelled });
    await expect(loader.loadAllFromCache([src], true)).rejects.toMatchObject({ name: 'AbortError' });
    expect(JSON.parse(engine.counts()).live).toBe(0);
  });

  it('recusa redução, não repete automaticamente e permite confirmação manual', async () => {
    const { core, blobs, engine } = stack();
    let text = enc('#EXTM3U\n' + [1,2,3,4,5,6].map((i) => `#EXTINF:-1,Canal ${i}\nhttp://srv.invalid/${i}.ts\n`).join(''));
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    let accept = false;
    const confirmShrink = vi.fn(async () => accept);
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined, confirmShrink });
    await loader.refresh(src);
    text = enc('#EXTM3U\n#EXTINF:-1,Canal 1\nhttp://srv.invalid/1.ts\n');
    await expect(loader.refresh(src, false)).rejects.toThrow('source_shrink_rejected');
    expect(JSON.parse(engine.counts()).live).toBe(6);
    await expect(loader.refresh(src, false)).rejects.toThrow('source_shrink_rejected');
    expect(confirmShrink).toHaveBeenCalledTimes(1);
    text = enc('#EXTM3U\n#EXTINF:-1,Canal 1\nhttp://srv.invalid/1.ts\n#EXTINF:-1,Canal 2\nhttp://srv.invalid/2.ts\n');
    await expect(loader.refresh(src, false)).rejects.toThrow('source_shrink_rejected');
    expect(confirmShrink).toHaveBeenCalledTimes(2);
    accept = true;
    await loader.refresh(src, true);
    expect(confirmShrink).toHaveBeenCalledTimes(3);
    expect(JSON.parse(engine.counts()).live).toBe(2);
  });

  it('remover fonte durante atualização impede que os itens voltem', async () => {
    const { core, inner, blobs, engine } = stack();
    const old = enc('#EXTM3U\n#EXTINF:-1,Canal Um\nhttp://srv.invalid/1.ts\n');
    const next = enc('#EXTM3U\n#EXTINF:-1,Canal Dois\nhttp://srv.invalid/2.ts\n');
    engine.load_m3u('s1', old);
    const put = inner.put.bind(inner);
    let loader: SourceLoader;
    vi.spyOn(inner, 'put').mockImplementation(async (key, bytes) => {
      await put(key, bytes);
      if (key.startsWith('playlist:s1:generation:')) { engine.remove_source_items('s1'); loader.forget('s1'); }
    });
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => next.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await expect(loader.refresh(src)).rejects.toThrow('source_removed');
    expect(JSON.parse(engine.counts()).live).toBe(0);
  });

  it('não conta o tempo que o consumidor espera como timeout de rede', async () => {
    let signal: AbortSignal | undefined;
    const fetchImpl: FetchLike = async (_url, init) => {
      signal = init?.signal;
      let read = 0;
      return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => new ArrayBuffer(0),
        body: { getReader: () => ({ read: async () => read++ === 0 ? { done: false, value: enc('parte') } : { done: true } }) } };
    };
    const net = new Net({ fetchImpl });
    await net.fetchStream('http://local.invalid/lista', { timeoutMs: 20 }, async () => { await new Promise((resolve) => setTimeout(resolve, 60)); });
    expect(signal?.aborted).toBe(false);
  });

  it('classifica expiração e desativação Xtream e registra o limite informado', async () => {
    const { codec, engine, blobs } = stack(); const core = new Core(engine, (base, _u, _p, action) => `${base}?action=${action ?? 'auth'}`, codec);
    const store = new Store(new MemoryKV()); store.save('secrets', { secret: 'segredo' });
    let status = 'Active', expires = '50';
    const fetchImpl: FetchLike = async () => {
      const bytes = enc(JSON.stringify({ user_info: { auth: 0, status, exp_date: expires, max_connections: '2', active_cons: '2' } }));
      return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => bytes.buffer as ArrayBuffer };
    };
    const source: SourceRecord = { id: 'acc', name: 'Teste', kind: 'xtream', url: 'http://example.invalid', username: 'u', secret_ref: 'secret', user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, blobs, net: new Net({ fetchImpl }), store, nowSec: () => 100, isSourcePlaying: id => id === 'acc', onStatus: () => undefined });
    await expect(loader.refresh(source)).rejects.toThrow('account_expired');
    expect(store.load<Record<string, { max: number; active: number }>>('xtream_account_info', {}).acc).toMatchObject({ max: 2, active: 1 });
    status = 'Disabled'; expires = '999'; await expect(loader.refresh(source)).rejects.toThrow('account_disabled');
  });

  it('Xtream publica as três partes por manifesto e preserva cache anterior em erro', async () => {
    const { codec, engine, inner, blobs } = stack();
    const core = new Core(engine, (base, _user, _pass, action) => `${base}?action=${action ?? 'auth'}`, codec);
    const store = new Store(new MemoryKV());
    store.save('secrets', { secret: 'senha-local' });
    let broken = false;
    const fetchImpl: FetchLike = async (url) => {
      const action = new URL(url).searchParams.get('action');
      let body = '[]';
      if (action === 'auth') body = '{"user_info":{"auth":1}}';
      if (action === 'get_live_streams') body = '[{"name":"Canal","stream_id":1}]';
      if (action === 'get_series' && broken) body = '{inválido';
      const bytes = enc(body);
      return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => bytes.buffer as ArrayBuffer };
    };
    const src: SourceRecord = { id: 'sx', name: 'Teste', kind: 'xtream', url: 'http://lista.invalid', username: 'u', secret_ref: 'secret', user_agent: null, refresh_hours: 12 };
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.refresh(src);
    const manifest = await inner.get('xtream:sx:manifest');
    expect(manifest).not.toBeNull();
    expect(JSON.parse(engine.counts()).live).toBe(1);
    broken = true;
    await expect(loader.refresh(src)).rejects.toThrow();
    expect(await inner.get('xtream:sx:manifest')).toEqual(manifest);
    expect(JSON.parse(engine.counts()).live).toBe(1);
    const other = stack();
    const cached = new PackedBlobStore(inner);
    cached.setCodec(codec);
    const otherCore = new Core(other.engine, () => '', codec);
    const reader = new SourceLoader({ core: otherCore, net: new Net({ fetchImpl }), blobs: cached, store, nowSec: () => 1, onStatus: () => undefined });
    expect(await reader.loadFromCache(src)).toBe(true);
    expect(JSON.parse(other.engine.counts()).live).toBe(1);
  });

  it('a fileira limita a quarenta itens e não consulta o catálogo inteiro', async () => {
    const { core, blobs } = stack();
    let text = enc('#EXTM3U\n#EXTINF:-1,Inicial\nhttp://srv.invalid/movie/u/p/0.mp4\n');
    const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => text.buffer as ArrayBuffer });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: () => undefined });
    await loader.refresh(src);
    let expanded = '#EXTM3U\n#EXTINF:-1,Inicial\nhttp://srv.invalid/movie/u/p/0.mp4\n';
    for (let i = 1; i <= 100; i++) expanded += `#EXTINF:-1,Filme ${i}\nhttp://srv.invalid/movie/u/p/${i}.mp4\n`;
    text = enc(expanded);
    await loader.refresh(src);
    const item = vi.spyOn(core, 'item');
    expect(await loader.recentNews()).toHaveLength(40);
    expect(item).toHaveBeenCalledTimes(40);
  });

  it('adia a notificação de erro de rede enquanto há vídeo', async () => {
    const { core, blobs } = stack();
    let playing = false;
    let rejectFetch: ((error: Error) => void) | undefined;
    const fetchImpl: FetchLike = () => new Promise((_resolve, reject) => { rejectFetch = reject; });
    const src: SourceRecord = { id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: null };
    const events: string[] = [];
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store: new Store(new MemoryKV()), nowSec: () => 1, onStatus: (e) => events.push(e.phase), isPlaying: () => playing });
    // O pedido já está no ar quando o vídeo abre (sem passar pela interrupção).
    const xtream = { ...src, kind: 'xtream' as const, username: 'u', secret_ref: null };
    const refresh = loader.refresh(xtream);
    for (let i = 0; i < 20 && !rejectFetch; i++) await new Promise((resolve) => setTimeout(resolve, 5));
    playing = true;
    rejectFetch?.(new Error('rede indisponível'));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(events).not.toContain('error');
    playing = false;
    await expect(refresh).rejects.toThrow();
    expect(events).toContain('error');
  });

  it('cache antigo (texto puro) carrega e é regravado comprimido', async () => {
    const { core, inner, blobs, engine } = stack();
    const text = enc(playlist());
    await inner.put('playlist:s1', text); // como a versão anterior gravava
    const src: SourceRecord = {
      id: 's1', name: 'Teste', kind: 'm3u_url', url: 'http://lista.invalid/p.m3u',
      username: null, secret_ref: null, user_agent: null, refresh_hours: null,
    };
    const store = new Store(new MemoryKV());
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl: async () => { throw new Error('sem rede'); } }), blobs, store, nowSec: () => 1, onStatus: () => undefined });
    await loader.loadAllFromCache([src]);
    expect(JSON.parse(engine.counts())).toMatchObject({ live: 400, vod: 1, series: 1 });
    for (let i = 0; i < 50 && !isPackedBlob((await inner.get('playlist:s1')) as Uint8Array); i++) {
      await new Promise((r) => setTimeout(r, 20));
    }
    const stored = (await inner.get('playlist:s1')) as Uint8Array;
    expect(isPackedBlob(stored)).toBe(true);
    expect(stored.length).toBeLessThan(text.length / 4);
  });

  it('sem codec (núcleo simulado) grava e lê bytes puros como antes', async () => {
    const inner = new MemoryBlobStore();
    const blobs = new PackedBlobStore(inner);
    await blobs.put('k', enc('abc'));
    expect(await inner.get('k')).toEqual(enc('abc'));
    expect(await blobs.get('k')).toEqual(enc('abc'));
  });

  it('falha no meio do stream Xtream remove todas as páginas staged sem deixar órfãos', async () => {
    const { codec, engine, inner, blobs } = stack();
    const core = new Core(engine, (base, _user, _pass, action) => `${base}?action=${action ?? 'auth'}`, codec);
    const store = new Store(new MemoryKV());
    store.save('secrets', { secret: 'senha-local' });
    const bigRows = Array.from({ length: 3000 }, (_, i) => ({
      stream_id: i + 1,
      name: `Canal ${i + 1}`,
      category_id: '1',
      stream_icon: 'http://img.invalid/i.png',
      description: 'x'.repeat(220),
    }));
    const fullLive = enc(JSON.stringify(bigRows));
    let vodStarted = false;
    const fetchImpl: FetchLike = async (url, init) => {
      if (url.includes('action=get_live_streams')) {
        let off = 0;
        const step = 32 * 1024;
        const stream = new ReadableStream<Uint8Array>({
          pull(ctrl) {
            if (off >= fullLive.length) { ctrl.close(); return; }
            ctrl.enqueue(fullLive.subarray(off, off + step));
            off += step;
          },
        });
        return { ok: true, status: 200, headers: { get: () => null }, body: stream, arrayBuffer: async () => fullLive.buffer as ArrayBuffer } as unknown as Awaited<ReturnType<FetchLike>>;
      }
      if (url.includes('action=get_vod_categories')) {
        vodStarted = true;
        return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => enc('[]').buffer as ArrayBuffer };
      }
      if (url.includes('action=get_vod_streams')) {
        const half = enc('[{"stream_id":1,"name":"Filme Quebrado"');
        let sent = false;
        const stream = new ReadableStream<Uint8Array>({
          pull(ctrl) {
            if (!sent) { sent = true; ctrl.enqueue(half); return; }
            ctrl.error(new Error('queda no meio do vod'));
          },
        });
        return { ok: true, status: 200, headers: { get: () => null }, body: stream, arrayBuffer: async () => half.buffer as ArrayBuffer } as unknown as Awaited<ReturnType<FetchLike>>;
      }
      void init;
      if (url.includes('action=get_live_categories')) {
        return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => enc('[{"category_id":"1","category_name":"Geral"}]').buffer as ArrayBuffer };
      }
      return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => enc('{"user_info":{"auth":1,"status":"Active"}}').buffer as ArrayBuffer };
    };
    const putSpy = vi.spyOn(blobs, 'put');
    const loader = new SourceLoader({ core, net: new Net({ fetchImpl }), blobs, store, nowSec: () => 1, onStatus: () => undefined });
    const xtream: SourceRecord = { id: 'xt1', name: 'Xtream', kind: 'xtream', url: 'http://xt.invalid', username: 'u', secret_ref: 'secret', user_agent: null, refresh_hours: null };
    await expect(loader.refresh(xtream)).rejects.toThrow();
    expect(vodStarted).toBe(true);
    expect(putSpy.mock.calls.some(([k]) => k.includes(':p:'))).toBe(true);
    expect(await inner.listKeys('xtream:xt1:stage:')).toEqual([]);
  });
});
