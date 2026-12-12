/**
 * Blobs compactos no IndexedDB (formato `TNZ`+gzip) e a carga de playlists em fluxo/comprimida,
 * com o wasm real (alvo Node). Requer `npm run wasm:node` (pulado se faltar).
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { isPackedBlob, packBytes, PackedBlobStore, type BlobCodec } from '../src/core/blobs';
import { Core } from '../src/core/engine';
import { Net, type FetchLike } from '../src/core/net';
import { SourceLoader } from '../src/core/sources';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import type { EngineApi, SourceRecord } from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface Glue {
  Engine: new () => EngineApi;
  Packer: new (level: number) => { push(c: Uint8Array): Uint8Array; finish(): Uint8Array };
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
  const codec: BlobCodec = { packer: (l) => new g.Packer(l), unpack: (b) => g.blob_unpack(b) };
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
    const stored = (await inner.get('playlist:s1')) as Uint8Array;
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
    const info = other.core.seriesInfo(series.id);
    expect(info?.loaded).toBe(true);
    expect(info?.seasons).toHaveLength(3);
    expect(other.core.playbackRequest(info?.seasons?.[0].episodes[0].id as string).url).toBe(
      'http://srv.invalid/series/u/p/101.mkv',
    );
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
});
