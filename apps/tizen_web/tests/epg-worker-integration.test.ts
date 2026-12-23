// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import type { HostHandler } from '../src/core/worker-host';
import type { EngineApi } from '../src/types';
import { EpgManager } from '../src/core/epg';
import { Core } from '../src/core/engine';
import { Net } from '../src/core/net';
import { MemoryKV, Store, type BlobStore } from '../src/core/storage';
import type { WorkerRpc } from '../src/core/worker-rpc';

type NodeEngine = EngineApi & { free(): void };
const require = createRequire(import.meta.url);
const wasm = require('./wasm-node/iptv_wasm.js') as { Engine: new () => NodeEngine };
const state = vi.hoisted(() => ({ handlers: {} as Record<string, HostHandler>, raw: null as unknown, store: null as unknown }));
vi.mock('../src/core/worker-host', () => ({ serveWorker: (_port: unknown, handlers: Record<string, HostHandler>) => { state.handlers = handlers; } }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({ raw: state.raw, snapshot: () => ({}) }) }));
vi.mock('../src/core/storage', async (original) => {
  const actual = await original<typeof import('../src/core/storage')>();
  const shared = new actual.MemoryBlobStore();
  state.store = shared;
  class SharedBlobs { constructor() { return shared as unknown as SharedBlobs; } }
  return { ...actual, IdbBlobStore: SharedBlobs };
});

const ts = (sec: number) => new Date(sec * 1000).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000';
const now = 1_750_000_000;
const xml = `<tv><channel id="42"><display-name>Aurora</display-name></channel><channel id="99"><display-name>VEGA</display-name></channel>`
  + `<programme channel="42" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Jornal</title></programme>`
  + `<programme channel="99" start="${ts(now - 300)}" stop="${ts(now + 3300)}"><title>Novela</title></programme></tv>`;
const playlist = '#EXTM3U\n#EXTINF:-1,Aurora FHD [L]\nhttps://painel.invalid/live/usuario/senha/42.ts\n#EXTINF:-1,VEGA HD\nhttps://painel.invalid/live/usuario/senha/99.ts\n';
const guideUrl = 'https://guia.invalid/xmltv.xml';

/** Worker de mentira que executa os handlers reais do core worker no mesmo processo. */
function fakeWorkers(onCall?: (method: string) => void) {
  const controller = new AbortController();
  const worker = { call: async (method: string, args: unknown[] = [], options: { signal?: AbortSignal } = {}) => {
    onCall?.(method);
    return state.handlers[method](args, options.signal ?? controller.signal, () => undefined);
  }, setRefreshControl: () => undefined } as unknown as WorkerRpc;
  let uses = 0;
  return { uses: () => uses, pool: { use: async <T,>(run: (w: WorkerRpc) => Promise<T>) => { uses++; return run(worker); }, close: () => undefined } };
}

async function boot() {
  state.raw = new wasm.Engine();
  vi.stubGlobal('self', {});
  vi.stubGlobal('Worker', class {});
  await import('../src/core/core-worker');
  await state.handlers.initialize([], new AbortController().signal, () => undefined);
}

afterEach(() => { vi.unstubAllGlobals(); });

describe('guia com worker: casamento durante a reprodução e publicação resistente', () => {
  it('B3: depois do boot com algo tocando o guia aparece (o casamento não espera a reprodução)', async () => {
    await boot();
    vi.stubGlobal('fetch', async () => new Response(xml, { status: 200, headers: { ETag: '"v1"' } }));
    const blobs = state.store as BlobStore; const store = new Store(new MemoryKV());
    const make = (playing: boolean, workers = fakeWorkers()) => {
      const raw = new wasm.Engine(); const core = new Core(raw, () => '');
      raw.load_m3u('painel', new TextEncoder().encode(playlist), null);
      return { raw, core, workers, mgr: new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => playing, onUserDataChanged: () => {}, net: new Net(), guideWorkers: workers.pool }) };
    };
    const first = make(false);
    const [source] = await first.mgr.addSource('Guia', guideUrl);
    const user = first.raw.user_json();
    const ids = first.core.page('live', '', 0, 2).items.map(item => item.id);
    expect(ids.map(id => first.core.nowNext([id], now)[id]?.now?.t)).toEqual(['Jornal', 'Novela']);
    expect(first.workers.uses()).toBeGreaterThan(0);
    first.mgr.dispose();
    // Reinício com reprodução retomada: nada de esperar o fim da reprodução.
    const second = make(true);
    second.raw.load_user_json(user);
    const finished = await Promise.race([second.mgr.loadCachedAll().then(() => true), new Promise<boolean>(resolve => setTimeout(() => resolve(false), 5000))]);
    expect(finished).toBe(true);
    const again = second.core.page('live', '', 0, 2).items.map(item => item.id);
    expect(again.map(id => second.core.nowNext([id], now)[id]?.now?.t)).toEqual(['Jornal', 'Novela']);
    expect(source.id).toBeTruthy();
    second.mgr.dispose();
  }, 30000);

  it('item 4: catálogo que muda durante a publicação mantém a janela baixada, sem erro nem recuo', async () => {
    await boot();
    vi.stubGlobal('fetch', async () => new Response(xml, { status: 200, headers: { ETag: '"v1"' } }));
    const blobs = state.store as BlobStore; const store = new Store(new MemoryKV());
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('painel', new TextEncoder().encode(playlist), null);
    let changed = false;
    const workers = fakeWorkers(method => {
      // A playlist é recarregada exatamente enquanto o worker prepara o casamento.
      if (method === 'epgEnsure' && !changed) { changed = true; raw.load_m3u('painel', new TextEncoder().encode(playlist + '#EXTINF:-1,Canal Novo\nhttps://painel.invalid/live/usuario/senha/7.ts\n'), null); }
    });
    const mgr = new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {}, net: new Net(), guideWorkers: workers.pool });
    const [source] = await mgr.addSource('Guia', guideUrl, false);
    await mgr.autoRefreshDue(true);
    const fonte = mgr.sources().find(s => s.id === source.id)!;
    expect(changed).toBe(true);
    expect(fonte.programme_count).toBe(2);
    expect(fonte.last_error).toBeNull();
    expect(store.load('epg_refresh_backoff', {})).toEqual({});
    // O recasamento pedido por quem mudou o catálogo cobre o catálogo novo.
    await mgr.rematch();
    const ids = core.page('live', '', 0, 3).items.map(item => item.id);
    expect(ids.slice(0, 2).map(id => core.nowNext([id], now)[id]?.now?.t)).toEqual(['Jornal', 'Novela']);
    mgr.dispose();
  }, 30000);
});

describe('atualização do guia: sem mudança, guia vazio, pausa manual e casamento interrompido', () => {
  const setup = (opts: { playing?: () => boolean; onCall?: (method: string) => void; status?: (e: { phase: string; sourceId: string }) => void } = {}) => {
    const blobs = state.store as BlobStore; const store = new Store(new MemoryKV());
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('painel', new TextEncoder().encode(playlist), null);
    const workers = fakeWorkers(opts.onCall);
    const mgr = new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: opts.playing ?? (() => false), onUserDataChanged: () => {}, net: new Net(), guideWorkers: workers.pool, status: opts.status });
    return { raw, core, store, mgr, workers };
  };

  it('M3: validação igual (304) não emite "done" nem reabre o worker', async () => {
    await boot();
    let fetches = 0;
    vi.stubGlobal('fetch', async (_url: string, init?: { headers?: Record<string, string> }) => {
      fetches++;
      return init?.headers?.['If-None-Match'] === '"v1"' ? new Response(null, { status: 304, headers: { ETag: '"v1"' } }) : new Response(xml, { status: 200, headers: { ETag: '"v1"' } });
    });
    const events: string[] = [];
    const t = setup({ status: e => events.push(e.phase) });
    const [source] = await t.mgr.addSource('Guia', guideUrl);
    expect(events).toContain('done');
    events.length = 0;
    const uses = t.workers.uses();
    await t.mgr.refreshSource(source.id);
    expect(fetches).toBe(2);
    expect(events).not.toContain('done');
    expect(events.at(-1)).toBe('idle');
    expect(t.workers.uses()).toBe(uses + 1); // só a validação; nenhum casamento nem readoção
    t.mgr.dispose();
  }, 30000);

  it('<tv></tv> vazio não substitui uma janela boa', async () => {
    await boot();
    let body = xml; let etag = '"v1"';
    vi.stubGlobal('fetch', async () => new Response(body, { status: 200, headers: { ETag: etag } }));
    const t = setup();
    const [source] = await t.mgr.addSource('Guia', guideUrl);
    expect(t.mgr.sources()[0].programme_count).toBe(2);
    body = '<tv></tv>'; etag = '"v2"';
    await t.mgr.refreshSource(source.id);
    expect(t.mgr.sources()[0].programme_count).toBe(2);
    const id = t.core.page('live', '', 0, 1).items[0].id;
    expect(t.core.nowNext([id], now)[id]?.now?.t).toBe('Jornal');
    t.mgr.dispose();
  }, 30000);

  it('atualização manual também espera a reprodução', async () => {
    await boot();
    let fetches = 0; let playing = false;
    vi.stubGlobal('fetch', async () => { fetches++; return new Response(xml, { status: 200, headers: { ETag: '"v1"' } }); });
    const t = setup({ playing: () => playing });
    const [source] = await t.mgr.addSource('Guia', guideUrl, false);
    playing = true;
    const manual = t.mgr.refreshSource(source.id, false);
    await new Promise(resolve => setTimeout(resolve, 700));
    expect(fetches).toBe(0);
    playing = false;
    await manual;
    expect(fetches).toBe(1);
    expect(t.mgr.sources()[0].programme_count).toBe(2);
    t.mgr.dispose();
  }, 30000);

  it('casamento interrompido por mudança de vínculo manual é reagendado', async () => {
    await boot();
    vi.stubGlobal('fetch', async () => new Response(xml, { status: 200, headers: { ETag: '"v1"' } }));
    let bump = false; let ensures = 0;
    const t = setup({ onCall: method => {
      if (method !== 'epgEnsure') return;
      ensures++;
      if (bump) { bump = false; t.store.save('epg_binding_revision', t.store.load<number>('epg_binding_revision', 0) + 1); }
    } });
    await t.mgr.addSource('Guia', guideUrl);
    ensures = 0; bump = true;
    await t.mgr.rematch(); // interrompido no meio pela mudança de revisão
    await t.mgr.rematch(); // o reagendado entra na fila antes deste
    expect(ensures).toBe(3);
    t.mgr.dispose();
  }, 30000);

  it('fonte antiga já existente recebe o painel (casamento por id de stream) sem ser sondada', async () => {
    await boot();
    const t = setup();
    const url = 'https://painel.invalid/xmltv.php?username=usuario&password=senha';
    t.raw.epg_add_source!('Antigo', url);
    expect(t.mgr.sources()[0].panel).toBeUndefined();
    const fetch = vi.fn(); vi.stubGlobal('fetch', fetch);
    await t.mgr.registerProviderSource(url);
    expect(t.mgr.sources()[0].panel).toMatch(/^painel\.invalid\|/);
    expect(fetch).not.toHaveBeenCalled();
    t.mgr.dispose();
  }, 30000);
});

describe('credenciais e fontes dispensadas', () => {
  it('migra URLs em texto claro (fontes e lista de dispensadas) para o cofre ao abrir', () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => ''); const store = new Store(new MemoryKV());
    raw.epg_add_source!('Antigo', 'https://painel.invalid/xmltv.php?username=u&password=p');
    raw.epg_register_auto_sources!(JSON.stringify(['https://auto.invalid/guia?token=abc']));
    const auto = (JSON.parse(raw.epg_sources_json!()) as Array<{ id: string; origin: string }>).find(s => s.origin === 'auto_playlist')!;
    raw.epg_remove_source!(auto.id);
    const changed = vi.fn();
    const mgr = new EpgManager({ core, store, blobs: state.store as BlobStore ?? undefined as never, nowSec: () => now, isPlaying: () => false, onUserDataChanged: changed, net: new Net() });
    mgr.migratePlainCredentials();
    const json = raw.user_json();
    expect(json).not.toContain('password=p');
    expect(json).not.toContain('token=abc');
    expect(mgr.sources()[0].url).toMatch(/^epg-secret:\/\//);
    expect(Object.values(store.load<Record<string, string>>('secrets', {}))).toContain('https://painel.invalid/xmltv.php?username=u&password=p');
    expect(JSON.parse(raw.epg_dismissed_json!())).toEqual([expect.stringMatching(/^epg-secret:\/\//)]);
    expect(changed).toHaveBeenCalled();
    mgr.migratePlainCredentials();
    expect(changed).toHaveBeenCalledTimes(1);
  });

  it('não sonda de novo o guia automático que a pessoa removeu', async () => {
    const raw = new wasm.Engine(); const core = new Core(raw, () => ''); const store = new Store(new MemoryKV());
    const open = vi.fn(async () => ({ ok: true, body: { getReader: () => ({ cancel: async () => {} }) } }));
    const mgr = new EpgManager({ core, store, blobs: state.store as BlobStore, nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {}, net: { open, dev: false } as never });
    const url = 'https://painel.invalid/xmltv.php?username=u&password=p';
    await mgr.registerProviderSource(url);
    expect(open).toHaveBeenCalledTimes(1);
    const source = mgr.sources().find(s => s.name === 'Automático do provedor')!;
    expect(source).toBeTruthy();
    raw.epg_remove_source!(source.id);
    await mgr.registerProviderSource(url);
    expect(open).toHaveBeenCalledTimes(1);
    expect(mgr.sources()).toHaveLength(0);
  });
});

describe('janela que a página não consegue carregar', () => {
  it('não vira a guardada: a anterior continua valendo e as páginas novas saem', async () => {
    await boot();
    let title = 'Jornal';
    vi.stubGlobal('fetch', async () => new Response(xml.replace('Jornal', title), { status: 200, headers: { ETag: `"${title}"` } }));
    const blobs = state.store as BlobStore; const store = new Store(new MemoryKV());
    const raw = new wasm.Engine(); const core = new Core(raw, () => '');
    raw.load_m3u('painel', new TextEncoder().encode(playlist), null);
    const mgr = new EpgManager({ core, store, blobs, nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {}, net: new Net(), guideWorkers: fakeWorkers().pool });
    const [source] = await mgr.addSource('Guia', guideUrl);
    const stored = async () => new TextDecoder().decode((await blobs.get(`epg-window:${source.id}:manifest`))!);
    const before = await stored();
    const keys = async () => (await blobs.listKeys!(`epg-window:${source.id}:`)).sort();
    const pages = await keys();

    raw.epg_adopt_page = () => { throw new Error('epg_too_large: more than the page can hold'); };
    title = 'Plantão';
    await mgr.refreshSource(source.id).catch(() => undefined);

    expect(await stored()).toBe(before);
    expect(await keys()).toEqual(pages);
    expect(mgr.sources().find(s => s.id === source.id)!.last_error).toContain('epg_too_large');
    const first = core.page('live', '', 0, 1).items[0].id;
    expect(core.nowNext([first], now)[first]?.now?.t).toBe('Jornal');
    mgr.dispose();
  }, 30000);
});
