import { describe, expect, it } from 'vitest';
import { createRequire } from 'node:module';
import { EpgManager } from '../src/core/epg';
import { Core } from '../src/core/engine';
import { Net, type FetchLike } from '../src/core/net';
import { MemoryKV, Store, type BlobStore } from '../src/core/storage';
import type { EngineApi } from '../src/types';

const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => EngineApi & { free(): void } };

class MemBlobs implements BlobStore {
  readonly map = new Map<string, Uint8Array>();
  async get(key: string): Promise<Uint8Array | null> { return this.map.get(key) ?? null; }
  async put(key: string, bytes: Uint8Array): Promise<void> { this.map.set(key, bytes); }
  async delete(key: string): Promise<void> { this.map.delete(key); }
}
const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';

describe('guia em fluxo sem Worker (fallback na thread principal)', () => {
  it('importa sem acumular o XMLTV, guarda a janela e reaproveita vínculos após reiniciar', async () => {
    const now = 1_750_000_000;
    const playlist = '#EXTM3U\n#EXTINF:-1,Canal Exemplo FHD [L]\nhttps://painel.invalid/live/usuario/senha/42.ts\n#EXTINF:-1,Canal Exemplo HD\nhttps://painel.invalid/live/usuario/senha/99.ts\n';
    const xml = `<tv><channel id="42"><display-name>Canal Exemplo</display-name></channel><channel id="99"><display-name>Canal Exemplo</display-name></channel>`
      + `<programme channel="42" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Jornal</title></programme>`
      + `<programme channel="99" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Novela</title></programme></tv>`;
    const bytes = new TextEncoder().encode(xml);
    const seen: Array<Record<string, string> | undefined> = [];
    let chunks = 0;
    const fetchImpl: FetchLike = async (_url, init) => {
      seen.push(init?.headers);
      if (init?.headers?.['If-None-Match'] === '"g1"') return new Response(null, { status: 304 }) as never;
      const body = new ReadableStream<Uint8Array>({ start(c) { for (let i = 0; i < bytes.length; i += 40) { c.enqueue(bytes.slice(i, i + 40)); chunks++; } c.close(); } });
      return new Response(body, { status: 200, headers: { ETag: '"g1"' } }) as never;
    };
    const store = new Store(new MemoryKV()); const blobs = new MemBlobs();
    const make = () => {
      const raw = new wasm.Engine(); const core = new Core(raw, () => '');
      raw.load_m3u('painel', new TextEncoder().encode(playlist), null);
      return { raw, core, mgr: new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {}, net: new Net({ fetchImpl }) }) };
    };
    const first = make();
    const [source] = await first.mgr.addSource('Guia', 'http://guia.invalid/xmltv.php?x=1', false);
    await first.mgr.refreshSource(source.id);
    expect(chunks).toBeGreaterThan(5);
    const ids = first.core.page('live', '', 0, 2).items.map(item => item.id);
    expect(ids.map(id => first.core.nowNext([id], now)[id]?.now?.t)).toEqual(['Jornal', 'Novela']);
    expect([...blobs.map.keys()].some(key => key.startsWith('epg-window:'))).toBe(true);
    expect(blobs.map.has(`epg:${source.id}`)).toBe(false);
    expect(blobs.map.has('epg-bindings:manifest')).toBe(true);
    const user = first.raw.user_json();
    first.mgr.dispose(); first.raw.free();

    // Reinício: a janela e os vínculos voltam do armazenamento; a revalidação usa ETag e não baixa de novo.
    const second = make();
    second.raw.load_user_json(user);
    await second.mgr.loadCachedAll();
    const again = second.core.page('live', '', 0, 2).items.map(item => item.id);
    expect(again.map(id => second.core.nowNext([id], now)[id]?.now?.t)).toEqual(['Jornal', 'Novela']);
    const before = chunks;
    await second.mgr.refreshSource(source.id);
    expect(seen[seen.length - 1]).toMatchObject({ 'If-None-Match': '"g1"' });
    expect(chunks).toBe(before);
    expect(again.map(id => second.core.nowNext([id], now)[id]?.now?.t)).toEqual(['Jornal', 'Novela']);
    second.mgr.dispose(); second.raw.free();
  }, 30000);
});
