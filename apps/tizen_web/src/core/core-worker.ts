/** Núcleo isolado para a futura ligação assíncrona das telas. */
import type { Core } from './engine';
import { loadCore } from './wasm';
import { concatAsync, PackedBlobStore, tick } from './blobs';
import { Net, NetError } from './net';
import { SourceLoader } from './sources';
import { postPrepared } from './worker-publish';
import { IdbBlobStore, MemoryBlobStore, MemoryKV, Store, type Prefs } from './storage';
import { serveWorker, type HostPort } from './worker-host';
import type { SourceRecord } from '../types';
import { enableWorkerTimings, recordTiming, timeAsync, TimingSamples } from './timings';
import { ImdbManager, autoPlan, restoreImdbBytes, type ImdbMeta, type ImdbPlan } from './imdb';
import type { ResponseLike } from './net';

interface RestoreArgs { sources: SourceRecord[]; settings?: unknown; user?: unknown; prefs?: unknown; secrets?: unknown; news?: unknown; rejected?: unknown; http?: unknown; homeIds?: string[]; backgroundRefresh?: boolean }
let core: Core | null = null;
let loader: SourceLoader | null = null;
let sources: SourceRecord[] = [];
let statusSink: ((stage: string, percent: number) => void) | null = null;
let operationSignal: AbortSignal | null = null;
let workerStore: Store | null = null;
let lastDiff: unknown = null;
let lastM3u: { warnings: number; epg_urls: string[]; provider_epg_url?: string | null } | null = null;
let refreshEpgUrls: string[] = [];
let refreshProviderEpgUrl: string | null = null;
let shrinkId = 0;
const shrinkPending = new Map<number, (allowed: boolean) => void>();
if (typeof self.addEventListener === 'function') self.addEventListener('message', (event: MessageEvent) => {
  const m = event.data as { type?: string; id?: number; allowed?: boolean };
  if (m?.type !== 'shrink_response' || typeof m.id !== 'number') return;
  const resolve = shrinkPending.get(m.id); shrinkPending.delete(m.id); resolve?.(m.allowed === true);
});
function confirmShrink(oldCount: number, newCount: number): Promise<boolean> {
  const id = ++shrinkId;
  return new Promise(resolve => {
    const finish = (allowed: boolean) => { operationSignal?.removeEventListener('abort', cancel); shrinkPending.delete(id); resolve(allowed); };
    const cancel = () => finish(false);
    shrinkPending.set(id, finish);
    operationSignal?.addEventListener('abort', cancel, { once: true });
    self.postMessage({ type: 'shrink_request', id, oldCount, newCount });
  });
}
let refreshAutomatic = false;
let refreshPublishEarly = false;
let refreshPaused = false;
let refreshRate = 0;
let refreshDeadline = 0;
let epgMaintenance = false;
const matchSamples = new TimingSamples();
if (typeof self.addEventListener === 'function') self.addEventListener('message', (event: MessageEvent) => {
  const value = event.data as { type?: string; paused?: boolean; bytesPerSecond?: number };
  if (value?.type !== 'refresh_control') return;
  refreshPaused = value.paused === true;
  refreshRate = Math.max(0, Number(value.bytesPerSecond) || 0);
  if (!refreshRate) refreshDeadline = 0;
});
async function waitRefreshReady(): Promise<void> {
  const pausedAt = refreshPaused && epgMaintenance ? performance.now() : 0;
  while (refreshPaused) {
    if (operationSignal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  if (pausedAt) recordTiming('epg.pause', performance.now() - pausedAt);
}
async function limitRefreshChunk(bytes: number): Promise<void> {
  await waitRefreshReady();
  if (!refreshRate) return;
  refreshDeadline = Math.max(performance.now(), refreshDeadline) + bytes * 1000 / refreshRate;
  while (performance.now() < refreshDeadline) {
    if (operationSignal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    await new Promise(resolve => setTimeout(resolve, Math.min(100, Math.max(1, refreshDeadline - performance.now()))));
    await waitRefreshReady();
    if (!refreshRate) { refreshDeadline = 0; return; }
  }
}
class MaintenanceNet extends Net {
  private captured: Uint8Array[] = [];
  private capturedComplete = false;
  private capturedBytes = 0;
  private captureOverflow = false;
  useCachedRatings = false;
  constructor(private cached: Uint8Array | null, dev = false) { super({ dev }); }

  async capturedRatings(): Promise<Uint8Array | null> {
    if (!this.capturedComplete || this.captureOverflow) return null;
    this.cached = await concatAsync(this.captured);
    this.captured = [];
    return this.cached;
  }

  override async open(url: string, options: { signal?: AbortSignal; headers?: Record<string, string> } = {}): Promise<ResponseLike> {
    await waitRefreshReady();
    const ratingsFile = /title\.ratings\.tsv\.gz(?:[?#]|$)/.test(url);
    if (ratingsFile && this.useCachedRatings && this.cached) {
      const cached = this.cached; let pos = 0;
      return { ok: true, status: 200, headers: { get: name => name.toLowerCase() === 'content-length' ? String(cached.length) : null },
        arrayBuffer: async () => cached.buffer.slice(cached.byteOffset, cached.byteOffset + cached.byteLength) as ArrayBuffer,
        body: { getReader: () => ({ read: async () => {
          await waitRefreshReady();
          if (pos >= cached.length) return { done: true };
          const value = cached.subarray(pos, pos + 65536); pos += value.length; return { done: false, value };
        } }) } };
    }
    const response = await super.open(url, options);
    if (!response.body?.getReader) {
      if (response.status !== 304 && refreshRate > 0) throw new Error('fluxo necessário para limitar a rede');
      return response;
    }
    const record = ratingsFile && !this.useCachedRatings && response.ok;
    if (record) { this.captured = []; this.capturedComplete = false; this.capturedBytes = 0; this.captureOverflow = false; }
    return {
      ok: response.ok, status: response.status, headers: response.headers,
      arrayBuffer: () => response.arrayBuffer(),
      body: { getReader: () => {
        const reader = response.body!.getReader();
        return { read: async () => {
          await waitRefreshReady();
          const part = await reader.read();
          if (part.value?.length) {
            await limitRefreshChunk(part.value.length);
            if (record && !this.captureOverflow) {
              this.capturedBytes += part.value.length;
              if (this.capturedBytes > 16 * 1024 * 1024) { this.captured = []; this.captureOverflow = true; }
              else this.captured.push(part.value.slice());
            }
          }
          if (record && part.done) this.capturedComplete = true;
          return part;
        } };
      } },
    };
  }
}

const readable = new Set(['snapshot', 'page', 'pageSorted', 'categories', 'item', 'search', 'seriesInfo', 'vodInfo', 'channelByNumber', 'favorites', 'continueWatching', 'nowNext', 'epgWindow']);
const userMutations = new Set(['toggle_favorite', 'toggle_vote', 'set_progress', 'set_recommendation_watched', 'clear_recommendation_history']);
serveWorker(self as unknown as HostPort, {
  initialize: async (args) => {
    const options = args[0] as { forceLegacy?: boolean; diagnostics?: boolean } | undefined;
    if (options?.diagnostics) enableWorkerTimings();
    if (!core) core = await loadCore(options?.forceLegacy === true);
    return core.snapshot();
  },
  epgStream: async (args, signal, progress) => {
    if (!core) throw new Error('Núcleo não inicializado');
    const input = args[0] as { id: string; url: string; user: string; now: number; userAgent?: string; dev?: boolean; prior?: { etag?: string; modified?: string; size?: number }; cached?: boolean };
    const raw = core.raw;
    if (!raw.epg_stream_begin || !raw.epg_stream_push || !raw.epg_stream_end || !raw.epg_import_source_step || !raw.epg_import_source_finish) throw new Error('Importação incremental indisponível');
    raw.load_user_json(input.user);
    operationSignal = signal;
    epgMaintenance = true;
    const samples = new TimingSamples();
    const net = new Net({ dev: input.dev });
    let status = 0; let same = false; let received = 0; let peakWasm = raw.epg_memory_bytes?.() ?? 0;
    let meta: { etag?: string; modified?: string; size?: number } = {};
    const headers: Record<string, string> = {};
    if (input.cached && input.prior?.etag) headers['If-None-Match'] = input.prior.etag;
    else if (input.cached && input.prior?.modified) headers['If-Modified-Since'] = input.prior.modified;
    try {
      raw.epg_stream_begin(input.id, input.now - 6 * 3600, input.now + 3 * 86400, input.now);
      const start = performance.now();
      const opts = { signal, timeoutMs: 120_000, userAgent: input.userAgent, headers,
        allowNotModified: !!input.cached, beforeRead: waitRefreshReady, requireStream: () => true,
        onResponse: (res: ResponseLike) => { status = res.status; meta = { etag: res.headers.get('etag') || undefined, modified: res.headers.get('last-modified') || undefined, size: Number(res.headers.get('content-length')) || undefined }; },
        skipBody: () => { same = !!input.cached && !!input.prior && ((!!input.prior.etag && input.prior.etag === meta.etag) || (!!input.prior.modified && input.prior.modified === meta.modified && !!input.prior.size && input.prior.size === meta.size)); return same; },
        onProgress: (loaded: number, total: number) => progress('download', total ? 100 * loaded / total : 0),
      };
      const consume = async (chunk: Uint8Array) => {
        let sliceStarted = performance.now();
        for (let offset = 0; offset < chunk.length; offset += 4096) {
          if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
          await waitRefreshReady();
          const part = chunk.subarray(offset, offset + 4096);
          samples.sample(() => raw.epg_stream_push!(part));
          peakWasm = Math.max(peakWasm, raw.epg_memory_bytes?.() ?? 0);
          received += part.length;
          if (performance.now() - sliceStarted >= 4) { await tick(); sliceStarted = performance.now(); }
        }
      };
      try { await net.fetchStream(input.url, opts, consume); }
      catch (error) {
        if (!(error instanceof NetError) || error.message !== 'fluxo necessário para limitar a rede' || signal.aborted) throw error;
        await net.fetchRanges(input.url, opts, consume);
      }
      recordTiming('epg.download', performance.now() - start, received, 0);
      samples.flush('epg.parse');
      if ((status === 304 || same) && input.cached) { raw.epg_import_source_abort?.(); return { unchanged: true, meta }; }
      await waitRefreshReady();
      raw.epg_stream_end();
      let more = true;
      while (more) {
        if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
        await waitRefreshReady();
        const started = performance.now();
        do { more = samples.sample(() => raw.epg_import_source_step!(8)); } while (more && performance.now() - started < 4);
        if (more) await tick();
      }
      samples.flush('epg.index');
      peakWasm = Math.max(peakWasm, raw.epg_memory_bytes?.() ?? 0);
      recordTiming('epg.wasm_peak_bytes', peakWasm);
      const stats = JSON.parse(raw.epg_import_source_finish(input.now)) as { epg_channels: number; kept: number };
      const memory = (performance as unknown as { memory?: { usedJSHeapSize?: number } }).memory?.usedJSHeapSize;
      if (typeof memory === 'number') recordTiming('epg.js_heap_bytes', memory);
      return { unchanged: false, stats, meta, received };
    } catch (error) { raw.epg_import_source_abort?.(); throw error; }
    finally { operationSignal = null; epgMaintenance = false; }
  },
  epgPage: (args) => {
    if (!core?.raw.epg_source_page) throw new Error('Guia indisponível');
    return core.raw.epg_source_page(String(args[0]), Number(args[1]), Number(args[2]));
  },
  epgInit: (args) => {
    if (!core) throw new Error('Núcleo não inicializado');
    core.raw.load_user_json(String(args[0]));
  },
  epgOtherBegin: (args) => {
    if (!core?.raw.epg_stream_begin) throw new Error('Guia indisponível');
    const now = Number(args[1]);
    core.raw.epg_stream_begin(String(args[0]), now - 6 * 3600, now + 3 * 86400, now);
  },
  epgOtherPage: (args) => {
    if (!core?.raw.epg_adopt_page) throw new Error('Guia indisponível');
    core.raw.epg_adopt_page(String(args[0]));
  },
  epgOtherEnd: async (args, signal) => {
    const raw = core?.raw;
    if (!raw?.epg_adopt_end || !raw.epg_import_source_step || !raw.epg_import_source_finish) throw new Error('Guia indisponível');
    operationSignal = signal;
    try {
      raw.epg_adopt_end();
      let more = true;
      while (more) {
        await waitRefreshReady();
        if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
        const start = performance.now();
        do { more = raw.epg_import_source_step(8); } while (more && performance.now() - start < 4);
        if (more) await tick();
      }
      return raw.epg_import_source_finish(Number(args[0]));
    } finally { operationSignal = null; }
  },
  epgMatch: (args) => {
    if (!core?.raw.epg_match_channel_batch) throw new Error('Casamento indisponível');
    const value = matchSamples.sample(() => core!.raw.epg_match_channel_batch!(String(args[0])));
    return value;
  },
  epgMemory: () => {
    if (!core) throw new Error('Núcleo não inicializado');
    matchSamples.flush('epg.match');
    return { wasm: core.raw.epg_memory_bytes?.() ?? 0,
      js: (performance as unknown as { memory?: { usedJSHeapSize?: number } }).memory?.usedJSHeapSize ?? null };
  },
  restore: async (args, signal, progress) => {
    if (!core) throw new Error('Núcleo não inicializado');
    const current = core;
    const input = args[0] as RestoreArgs;
    if (!input || !Array.isArray(input.sources)) throw new Error('Fontes inválidas');
    operationSignal = signal;
    try {
      if (input.settings) current.dispatch({ type: 'settings_loaded', settings: input.settings });
      current.dispatch({ type: 'sources_loaded', sources: input.sources });
      if (input.user) current.raw.load_user_json(typeof input.user === 'string' ? input.user : JSON.stringify(input.user));
      const store = new Store(new MemoryKV());
      if (input.prefs) store.save('prefs', input.prefs);
      if (input.secrets) store.save('secrets', input.secrets);
      if (input.news) store.save('source_news', input.news);
      if (input.rejected) store.save('source_shrink_rejected', input.rejected);
      if (input.http) store.save('source_http', input.http);
      store.save('sources', input.sources);
      const blobs = new PackedBlobStore(new IdbBlobStore()); blobs.setCodec(current.codec ?? null);
      const ratings = input.backgroundRefresh ? null : await blobs.get('imdb-state');
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      if (ratings) await restoreImdbBytes(current.raw, ratings);
      progress('catalog', 0);
      const activeLoader = new SourceLoader({
        core: current, net: new Net(), blobs, store, nowSec: () => Math.floor(Date.now() / 1000),
        homeIds: () => input.homeIds ?? [],
        offThread: true,
        shouldPrepareCatalog: () => refreshPublishEarly,
        onCatalogPrepared: prepared => { postPrepared(self as unknown as { postMessage(message: unknown, transfer: Transferable[]): void }, prepared); },
        isPlaying: () => refreshPaused,
        beforeNetworkRead: waitRefreshReady,
        beforeNetworkChunk: limitRefreshChunk,
        requireNetworkStream: () => refreshAutomatic,
        onStatus: event => { if (event.diff) lastDiff = event.diff; statusSink?.(event.phase, event.total ? 100 * (event.loaded ?? 0) / event.total : 0); },
        ...(input.backgroundRefresh ? { onEpgUrls: (urls: string[]) => { refreshEpgUrls.push(...urls); } } : {}),
        ...(input.backgroundRefresh ? { onProviderEpgUrl: (url: string) => { refreshProviderEpgUrl = url; } } : {}),
        onM3uResult: result => { lastM3u = result; },
        confirmShrink: (_source, oldCount, newCount) => confirmShrink(oldCount, newCount),
        isCancelled: () => operationSignal?.aborted ?? false,
        cancelSignal: () => operationSignal ?? undefined,
      });
      await activeLoader.loadAllFromCache(input.sources, true, (_stage, done, total) => progress('catalog', total ? 100 * done / total : 100));
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      loader = activeLoader;
      workerStore = store;
      sources = input.sources;
      return current.snapshot();
    } catch (error) {
      current.raw.abort_source_staging?.();
      // O chamador deve descartar esta instância após interrupção ou falha.
      core = null;
      loader = null;
      workerStore = null;
      throw error;
    } finally {
      operationSignal = null;
    }
  },
  persist: async () => {
    if (!loader) throw new Error('Catálogo não restaurado');
    await loader.persistPendingParsed(sources);
  },
  dispatch: (args) => {
    if (!core) throw new Error('Núcleo não inicializado');
    const action = args[0];
    if (!action || typeof action !== 'object') throw new Error('Ação inválida');
    const effects = core.dispatch(action as Record<string, unknown>);
    return { effects, snapshot: core.snapshot(), user: core.raw.user_json() };
  },
  refresh: async (args, signal, progress) => {
    if (!core || !loader) throw new Error('Catálogo não restaurado');
    const source = args[0] as SourceRecord;
    if (!source || typeof source.id !== 'string') throw new Error('Fonte inválida');
    if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
    statusSink = progress;
    operationSignal = signal;
    refreshAutomatic = args[1] === false;
    refreshPublishEarly = args[2] === true;
    if (!refreshAutomatic) { refreshPaused = false; refreshRate = 0; refreshDeadline = 0; }
    loader.beginGeneration(source.id);
    let published = false;
    try {
      lastDiff = null; lastM3u = null; refreshEpgUrls = []; refreshProviderEpgUrl = null;
      const result = await loader.refresh(source, args[1] !== false);
      const unchanged = loader.wasUnchanged(source.id);
      if (!unchanged && !await timeAsync('worker.cache.wait', () => loader!.waitForParsed(source.id))) throw new Error('cache_gravacao_falhou');
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      await timeAsync('worker.generation.commit', () => loader!.finishGeneration(source.id, !unchanged));
      published = true;
      const metadata = lastM3u as { warnings: number; epg_urls: string[]; provider_epg_url?: string | null } | null;
      const epgUrls = Array.from(new Set([...(metadata?.epg_urls ?? []), ...refreshEpgUrls]));
      const provider = metadata?.provider_epg_url ?? refreshProviderEpgUrl;
      return { commitComplete: !unchanged, result, snapshot: core.snapshot(), diff: lastDiff, metadata: metadata || epgUrls.length || provider ? { warnings: metadata?.warnings ?? 0, epg_urls: epgUrls, ...(provider ? { provider_epg_url: provider } : {}) } : null, news: workerStore?.load('source_news', []) ?? [], hosts: workerStore?.load<Partial<Prefs>>('prefs', {}).srcHosts?.[source.id], unchanged: loader.wasUnchanged(source.id), http: workerStore?.load('source_http', {}) };
    }
    finally {
      if (!published) await loader.finishGeneration(source.id, false).catch(() => {});
      statusSink = null; operationSignal = null; refreshAutomatic = false; refreshPublishEarly = false;
    }
  },
  ratings: async (args, signal, progress) => {
    if (!core || !workerStore) throw new Error('Catálogo não restaurado');
    const meta = args[0] as ImdbMeta;
    const plan = args[1] as ImdbPlan;
    const localDir = String(args[2] ?? '');
    const dev = args[3] === true;
    if (!meta || !plan) throw new Error('plano de notas indisponível');
    workerStore.save('imdb', meta);
    operationSignal = signal; refreshAutomatic = args[4] === true;
    const abort = () => manager?.interrupt();
    let manager: ImdbManager | undefined;
    signal.addEventListener('abort', abort, { once: true });
    try {
      const archive = new IdbBlobStore();
      const savedSignature = await archive.get('imdb-ratings-data-signature');
      const cached = meta.signature && savedSignature && new TextDecoder().decode(savedSignature) === meta.signature
        ? await archive.get('imdb-ratings-data') : null;
      const net = new MaintenanceNet(cached, dev);
      manager = new ImdbManager({ core, net, store: workerStore, blobs: new MemoryBlobStore(),
        nowSec: () => Math.floor(Date.now() / 1000), localDir: () => localDir, beforeWork: waitRefreshReady, persistResults: false, checkpointStore: archive,
        onChange: () => { if (manager) progress('imdb', manager.state.fraction * 100); } });
      await manager.run(plan);
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      if (manager.state.error) throw new Error(manager.state.error);
      const unchanged = manager.state.upToDate;
      const captured = await net.capturedRatings();
      if (captured) {
        try {
          await archive.put('imdb-ratings-data', captured);
          await archive.put('imdb-ratings-data-signature', new TextEncoder().encode(manager.meta.signature));
        } catch {
          await archive.delete('imdb-ratings-data').catch(() => {});
          await archive.delete('imdb-ratings-data-signature').catch(() => {});
        }
      }
      const raw = core.raw;
      if (!plan.full && !plan.redo && raw.imdb_queue_begin && raw.imdb_queue_step && raw.imdb_queue_result) {
        if (raw.imdb_queue_begin_unrated) raw.imdb_queue_begin_unrated(manager.meta.updatedAt);
        else raw.imdb_queue_begin();
        let more: boolean;
        do {
          await waitRefreshReady();
          more = raw.imdb_queue_step(64);
          if (more) await tick();
        } while (more);
        const queue = raw.imdb_queue_result();
        if (autoPlan(raw, manager.meta, queue, raw.imdb_rating_count(), Math.floor(Date.now() / 1000)).full) {
          net.useCachedRatings = true;
          await manager.run({ redo: false, full: true, ratings: false }, queue);
          if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
          if (manager.state.error) throw new Error(manager.state.error);
          return { meta: manager.meta, unchanged: false };
        }
      }
      return { meta: manager.meta, unchanged };
    } finally { signal.removeEventListener('abort', abort); operationSignal = null; refreshAutomatic = false; }
  },
  ratingsPage: (args) => {
    if (!core?.raw.imdb_state_counts || !core.raw.imdb_state_page) throw new Error('paginação de notas indisponível');
    const info = JSON.parse(core.raw.imdb_state_counts()) as { revision: number };
    const page = JSON.parse(core.raw.imdb_state_page(Number(args[0]), 64, info.revision)) as { records: unknown[]; seen: unknown[]; next: number; more: boolean };
    return { records: page.records, seen: page.seen, next: page.next, more: page.more };
  },
  cachedEpg: async () => {
    if (!core || !loader) throw new Error('Catálogo não restaurado');
    await loader.loadCachedEpg();
    return core.snapshot();
  },
  recommendations: async (args, signal, progress) => {
    if (!core) throw new Error('Núcleo não inicializado');
    const raw = core.raw;
    if (!raw.recommendations_begin || !raw.recommendations_total || !raw.recommendations_step || !raw.recommendations_finish) throw new Error('Recomendações indisponíveis');
    if (!raw.recommendations_begin(Number(args[0]), JSON.stringify(args[1] ?? []))) return [];
    const total = raw.recommendations_total(); let offset = 0;
    while (offset < total) {
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      offset = raw.recommendations_step(offset, 100);
      progress('recommendations', total ? 100 * offset / total : 100);
      await tick();
    }
    return JSON.parse(raw.recommendations_finish());
  },
  query: (args) => {
    if (!core) throw new Error('Núcleo não inicializado');
    const [method, ...params] = args;
    if (typeof method !== 'string' || !readable.has(method)) throw new Error('Consulta desconhecida');
    const fn = (core as unknown as Record<string, (...params: unknown[]) => unknown>)[method];
    return fn.apply(core, params);
  },
  mutateUser: (args) => {
    if (!core) throw new Error('Núcleo não inicializado');
    const [method, ...params] = args;
    if (typeof method !== 'string' || !userMutations.has(method)) throw new Error('Mutação desconhecida');
    const raw = core.raw as unknown as Record<string, (...values: unknown[]) => unknown>;
    const fn = raw[method];
    if (typeof fn !== 'function') throw new Error('Mutação indisponível');
    const value = fn.apply(core.raw, params);
    return { value, user: core.raw.user_json() };
  },
});
