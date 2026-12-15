import { describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { EpgManager } from '../src/core/epg';
import { Core } from '../src/core/engine';
import type { Net } from '../src/core/net';
import { MemoryKV, Store, type BlobStore } from '../src/core/storage';
import { epgErrorText, setLang } from '../src/ui/strings';
import type { EngineApi } from '../src/types';

const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as {
  Engine: new () => EngineApi & { free(): void };
};

class MemBlobs implements BlobStore {
  readonly map = new Map<string, Uint8Array>();
  async get(key: string): Promise<Uint8Array | null> {
    return this.map.get(key) ?? null;
  }
  async put(key: string, bytes: Uint8Array): Promise<void> {
    this.map.set(key, bytes);
  }
  async delete(key: string): Promise<void> {
    this.map.delete(key);
  }
}

function xmltvTs(sec: number): string {
  const d = new Date(sec * 1000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getUTCFullYear()}${pad(d.getUTCMonth() + 1)}${pad(d.getUTCDate())}${pad(d.getUTCHours())}${pad(d.getUTCMinutes())}${pad(d.getUTCSeconds())} +0000`;
}

describe('EPG robusto v2 (wasm + EpgManager)', () => {
  it('descobre guia do painel e associa XMLTV sintético sem tvg-id', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const now = 1_750_000_000;
    const parsed = JSON.parse(raw.load_m3u('painel', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Canal Exemplo FHD [L]\nhttps://painel.invalid/live/usuario/senha/123.ts\n'), null)) as { epg_urls: string[]; provider_epg_url: string };
    expect(parsed.epg_urls).toEqual([]);
    expect(parsed.provider_epg_url).toBe('https://painel.invalid/xmltv.php?username=usuario&password=senha');
    const xml = `<tv><channel id="guia"><display-name>Canal Exemplo</display-name></channel><programme channel="guia" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Jornal</title></programme></tv>`;
    const store = new Store(new MemoryKV());
    const mgr = new EpgManager({ core, store, blobs: new MemBlobs(), nowSec: () => now, isPlaying: () => false,
      onUserDataChanged: () => {}, net: { open: async () => ({ ok: true, body: { getReader: () => ({ cancel: async () => {} }) } }), fetchBytes: async () => new TextEncoder().encode(xml) } as unknown as Net });
    vi.spyOn(mgr, 'autoRefreshDue').mockResolvedValue();
    await mgr.registerProviderSource(parsed.provider_epg_url);
    const source = mgr.sources()[0];
    expect(source.name).toBe('Automático do provedor');
    expect(source.url).not.toContain('senha');
    await mgr.refreshSource(source.id);
    const id = core.page('live', '', 0, 1).items[0].id;
    expect(core.nowNext([id], now)[id]?.now?.t).toBe('Jornal');
    mgr.dispose(); raw.free();
  });
  it('importa itens completos de XMLTV sem fechamento e conserva aviso', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    const store = new Store(new MemoryKV()); const blobs = new MemBlobs(); const now = 1_750_000_000;
    raw.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 tvg-id="a",Canal\nhttp://srv.invalid/1.ts\n'), null);
    const xml = `<tv><channel id="a"><display-name>Canal</display-name></channel><programme channel="a" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Disponível</title></programme>`;
    const mgr = new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => false,
      onUserDataChanged: () => {}, net: { fetchBytes: async () => new TextEncoder().encode(xml) } as unknown as Net });
    const [source] = await mgr.addSource('Guia', 'http://example.invalid/epg', true);
    const id = core.page('live', '', 0, 1).items[0].id;
    expect(core.nowNext([id], now)[id]?.now?.t).toBe('Disponível');
    expect(mgr.sources().find(s => s.id === source.id)?.last_error).toBe('epg_incomplete');
    expect(await blobs.get(`epg:${source.id}`)).not.toBeNull();
    mgr.dispose(); raw.free();
  });
  it('preserva o cache e a grade quando o XML de atualização é inválido', async () => {
    const raw = new wasm.Engine();
    const core = new Core(raw, () => '');
    const store = new Store(new MemoryKV());
    const blobs = new MemBlobs();
    const now = 1_750_000_000;
    raw.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 tvg-id="a",Canal\nhttp://srv.invalid/1.ts\n'), null);
    const valid = `<tv><channel id="a"><display-name>Canal</display-name></channel><programme channel="a" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Programa anterior</title></programme></tv>`;
    let response = valid;
    const mgr = new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => false,
      onUserDataChanged: () => {}, net: { fetchBytes: async () => new TextEncoder().encode(response) } as unknown as Net });
    const [source] = await mgr.addSource('Guia', 'http://example.invalid/epg', true);
    const oldBytes = await blobs.get(`epg:${source.id}`);
    const id = core.page('live', '', 0, 1).items[0].id;
    expect(core.nowNext([id], now)[id]?.now?.t).toBe('Programa anterior');
    response = '<tv><channel';
    await expect(mgr.refreshSource(source.id)).rejects.toThrow();
    expect(await blobs.get(`epg:${source.id}`)).toEqual(oldBytes);
    expect(core.nowNext([id], now)[id]?.now?.t).toBe('Programa anterior');
    mgr.dispose(); raw.free();
  });
  it('importa em fatias, poda fonte inferior, migra e apaga blob legado', async () => {
    const raw = new wasm.Engine();
    const core = new Core(raw, () => '');
    const store = new Store(new MemoryKV());
    const blobs = new MemBlobs();
    let now = 1_750_000_000;

    const m3u =
      '#EXTM3U\n' +
      '#EXTINF:-1 tvg-id="Canal Exemplo.sp",SP - Canal Exemplo\nhttp://srv.invalid/1.ts\n' +
      '#EXTINF:-1,Canal Exemplo +1\nhttp://srv.invalid/2.ts\n' +
      '#EXTINF:-1,BR | Canal Exemplo | 2\nhttp://srv.invalid/3.ts\n' +
      '#EXTINF:-1,Canal Desconhecido\nhttp://srv.invalid/4.ts\n' +
      '#EXTINF:-1,Extra Mix\nhttp://srv.invalid/5.ts\n';
    raw.load_m3u('s1', new TextEncoder().encode(m3u), null);

    // Simula blob legado antes da migração
    const xmlLegacy = `<tv>
      <channel id="Canal Exemplo.sp"><display-name>Canal Exemplo SP</display-name></channel>
      <channel id="Canal Exemplo.base"><display-name>Canal Exemplo</display-name></channel>
      <channel id="espn2"><display-name>Canal Exemplo 2</display-name></channel>
      <channel id="conhecido"><display-name>Canal Conhecido</display-name></channel>
      <programme channel="Canal Exemplo.sp" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>SP TV</title><category>Noticias</category></programme>
      <programme channel="Canal Exemplo.base" start="${xmltvTs(now - 3900)}" stop="${xmltvTs(now - 300)}"><title>Novela Base</title></programme>
      <programme channel="espn2" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Basquete NBA</title><category>Basquete</category></programme>
      <programme channel="conhecido" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Falso Positivo Jamais</title></programme>
    </tv>`;
    await blobs.put('epg', new TextEncoder().encode(xmlLegacy));
    store.save('prefs', { epgUrl: 'http://legacy.invalid/epg.xml' });

    let stepCalls = 0;
    const origStep = raw.epg_import_source_step?.bind(raw);
    if (origStep) {
      raw.epg_import_source_step = (limit: number) => {
        stepCalls += 1;
        return origStep(limit);
      };
    }

    const fakeNet = {
      dev: false,
      fetchBytes: async () => new TextEncoder().encode(xmlLegacy),
    } as unknown as Net;

    const mgr = new EpgManager({
      core,
      net: fakeNet,
      store,
      blobs,
      nowSec: () => now,
      isPlaying: () => false,
      onUserDataChanged: () => {},
    });

    await mgr.loadCachedAll();
    // Blob legado migrado para fonte e excluído do cache antigo
    expect(await blobs.get('epg')).toBeNull();
    expect(stepCalls).toBeGreaterThan(0);

    const items = core.page('live', '', 0, 20).items;
    const nn = core.nowNext(
      items.map((x) => x.id),
      now,
    );
    expect(nn[items[0].id]?.now?.t).toBe('SP TV');
    expect(nn[items[1].id]?.now?.t).toBe('Novela Base');
    expect(nn[items[2].id]?.now?.t).toBe('Basquete NBA');
    // Canal Desconhecido NÃO casa com Canal Conhecido
    expect(nn[items[3].id]).toBeUndefined();

    // Segunda fonte de menor prioridade: Canal Exemplo SP redundante é podada, Extra Mix é mantida
    const xmlLow = `<tv>
      <channel id="Canal Exemplo.sp"><display-name>Canal Exemplo SP</display-name></channel>
      <channel id="extra"><display-name>Extra Mix</display-name></channel>
      <programme channel="Canal Exemplo.sp" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Duplicada</title></programme>
      <programme channel="extra" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Documentario Cosmos</title></programme>
    </tv>`;
    const netLow = {
      dev: false,
      fetchBytes: async () => new TextEncoder().encode(xmlLow),
    } as unknown as Net;
    const mgr2 = new EpgManager({
      core,
      net: netLow,
      store,
      blobs,
      nowSec: () => now,
      isPlaying: () => false,
      onUserDataChanged: () => {},
    });
    const listAfterAdd = await mgr2.addSource('Secundaria', 'http://sec.invalid/epg.xml', true);
    expect(listAfterAdd.length).toBe(2);
    expect(mgr2.prunedSources().has(listAfterAdd[1].id)).toBe(true);
    const nnExtra = core.nowNext([items[4].id], now);
    expect(nnExtra[items[4].id]?.now?.t).toBe('Documentario Cosmos');

    // Temas com janela de 6 h + lista de desejos agrupada e já-avisado persistido
    raw.epg_topic_index_begin?.(now);
    while (raw.epg_topic_index_step?.(2)) {}
    expect(mgr2.isTopicIndexReady()).toBe(true);
    const sports = mgr2.topicNow('sports', 'basketball', 0, 20);
    expect(sports.total).toBe(1);

    mgr2.addWishlist('NBA');
    const matches1 = mgr2.wishlistMatches();
    expect(matches1.length).toBe(1);
    mgr2.markWishlistSeen(matches1[0].alert_key);
    expect(mgr2.wishlistMatches().length).toBe(0);

    mgr.dispose();
    mgr2.dispose();
    raw.free();
  });

  it('recarrega fontes podadas ao rodar rematch apos atualizar playlist com canal novo', async () => {
    const raw = new wasm.Engine();
    const core = new Core(raw, () => '');
    const store = new Store(new MemoryKV());
    const blobs = new MemBlobs();
    const now = 1_750_000_000;

    // Playlist v1 tem apenas Canal Exemplo; Extra Low ainda nao esta na playlist
    const m3u1 = '#EXTM3U\n#EXTINF:-1,Canal Exemplo\nhttp://srv.invalid/1.ts\n';
    raw.load_m3u('s1', new TextEncoder().encode(m3u1), null);

    const xmlHigh = `<tv>
      <channel id="Canal Exemplo"><display-name>Canal Exemplo</display-name></channel>
      <programme channel="Canal Exemplo" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Grade Alta Canal Exemplo</title></programme>
    </tv>`;
    const xmlLow = `<tv>
      <channel id="Canal Exemplo"><display-name>Canal Exemplo</display-name></channel>
      <channel id="extra.low"><display-name>Extra Low</display-name></channel>
      <programme channel="Canal Exemplo" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Duplicado Baixo</title></programme>
      <programme channel="extra.low" start="${xmltvTs(now - 300)}" stop="${xmltvTs(now + 3300)}"><title>Programa Exclusivo Secundaria</title></programme>
    </tv>`;

    const net = {
      dev: false,
      fetchBytes: async (url: string) =>
        new TextEncoder().encode(url.includes('high') ? xmlHigh : xmlLow),
    } as unknown as Net;

    const mgr = new EpgManager({
      core,
      net,
      store,
      blobs,
      nowSec: () => now,
      isPlaying: () => false,
      onUserDataChanged: () => {},
    });

    await mgr.addSource('Alta', 'http://high.invalid/epg.xml', true);
    const afterB = await mgr.addSource('Baixa', 'http://low.invalid/epg.xml', true);
    // Extra Low foi podado inicialmente porque nao havia nenhum canal para ele
    expect(mgr.prunedSources().has(afterB[1].id)).toBe(true);

    // Playlist atualizada passa a incluir Extra Low -> rematch() recarrega a fonte podada do blob
    const m3u2 =
      '#EXTM3U\n#EXTINF:-1,Canal Exemplo\nhttp://srv.invalid/1.ts\n#EXTINF:-1,Extra Low\nhttp://srv.invalid/2.ts\n';
    raw.load_m3u('s1', new TextEncoder().encode(m3u2), null);
    await mgr.rematch();

    const items = core.page('live', '', 0, 10).items;
    expect(items.length).toBe(2);
    const nn = core.nowNext(
      items.map((x) => x.id),
      now,
    );
    expect(nn[items[0].id]?.now?.t).toBe('Grade Alta Canal Exemplo');
    expect(nn[items[1].id]?.now?.t).toBe('Programa Exclusivo Secundaria');

    mgr.dispose();
    raw.free();
  });

  it('traduz codigos de erro de EPG nos 3 idiomas', () => {
    setLang('pt-BR');
    const pt = epgErrorText('epg_invalid_url');
    setLang('en');
    const en = epgErrorText('epg_invalid_url');
    setLang('es');
    const es = epgErrorText('epg_invalid_url');
    expect(pt).not.toBe('epg_invalid_url');
    expect(en).not.toBe(pt);
    expect(es).not.toBe(en);
    expect(epgErrorText('epg_invalid_xml: parse error')).toBe(epgErrorText('epg_invalid_xml'));
    setLang('pt-BR');
  });
});
