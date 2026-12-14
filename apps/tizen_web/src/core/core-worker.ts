/** Núcleo isolado para a futura ligação assíncrona das telas. */
import type { Core } from './engine';
import { loadCore } from './wasm';
import { PackedBlobStore, tick } from './blobs';
import { Net } from './net';
import { SourceLoader } from './sources';
import { IdbBlobStore, MemoryKV, Store } from './storage';
import { serveWorker, type HostPort } from './worker-host';
import type { SourceRecord } from '../types';

interface RestoreArgs { sources: SourceRecord[]; settings?: unknown; user?: unknown; prefs?: unknown; secrets?: unknown }
let core: Core | null = null;
let loader: SourceLoader | null = null;
let sources: SourceRecord[] = [];
let statusSink: ((stage: string, percent: number) => void) | null = null;
let operationSignal: AbortSignal | null = null;
const readable = new Set(['snapshot', 'page', 'pageSorted', 'categories', 'item', 'search', 'seriesInfo', 'vodInfo', 'channelByNumber', 'favorites', 'continueWatching', 'nowNext', 'epgWindow']);
const userMutations = new Set(['toggle_favorite', 'toggle_vote', 'set_progress', 'set_recommendation_watched', 'clear_recommendation_history']);
serveWorker(self as unknown as HostPort, {
  initialize: async () => {
    if (!core) core = await loadCore();
    return core.snapshot();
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
      store.save('sources', input.sources);
      const blobs = new PackedBlobStore(new IdbBlobStore()); blobs.setCodec(current.codec ?? null);
      const ratings = await blobs.get('imdb-state');
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      if (ratings) current.raw.imdb_set_state(new TextDecoder().decode(ratings));
      progress('catalog', 0);
      const activeLoader = new SourceLoader({
        core: current, net: new Net(), blobs, store, nowSec: () => Math.floor(Date.now() / 1000),
        onStatus: event => statusSink?.(event.phase, event.total ? 100 * (event.loaded ?? 0) / event.total : 0),
        isCancelled: () => operationSignal?.aborted ?? false,
      });
      await activeLoader.loadAllFromCache(input.sources, true, (_stage, done, total) => progress('catalog', total ? 100 * done / total : 100));
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      loader = activeLoader;
      sources = input.sources;
      return current.snapshot();
    } catch (error) {
      current.raw.abort_source_staging?.();
      // O chamador deve descartar esta instância após interrupção ou falha.
      core = null;
      loader = null;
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
    try { const result = await loader.refresh(source, true); return { result, snapshot: core.snapshot() }; }
    finally { statusSink = null; operationSignal = null; }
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
