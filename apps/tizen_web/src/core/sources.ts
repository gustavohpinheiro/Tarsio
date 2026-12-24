// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Carga de fontes (M3U/Xtream) e EPG: rede/arquivo -> IndexedDB -> núcleo Rust. */

import type { Core } from './engine';
import { otherConnections } from './format-memory';
import { XtreamJsonBatchStream, xtreamJsonBatches } from './xtream-batches';
import { MAX_DECODED_JSON, MAX_DECODED_M3U, type Net } from './net';
import type { BlobStore, Prefs, Secrets, Store } from './storage';
import { isPackedBlob, isPackedStore, packBytes, StreamPacker, tick, type PackedBlobStore } from './blobs';
import { DEFAULT_PREFS, loadPrefs } from './storage';
import type { Item, SourceRecord } from '../types';
import { applyAltServer, playlistHosts } from './altserver';
import { ParsedBundleWorker, ParsedBundleWorkerPool, ParsedBundleWriter, readParsedBundle } from './parsed-bundle';
import { SourceFingerprint } from './source-fingerprint';
import type { ImdbMeta, ImdbPlan } from './imdb';
import { recordTiming, timeAsync, timeSync, timingsEnabled, TimingSamples } from './timings';
import { WorkerRpc } from './worker-rpc';
import { openExclusiveWorker } from './worker-gate';

export interface SourceDiffCounts { added: number[]; removed: number[]; previous: number }

export interface StatusEvent {
  phase: 'download' | 'parse' | 'epg' | 'idle' | 'done' | 'error';
  sourceId: string;
  message: string;
  loaded?: number;
  total?: number;
  diff?: SourceDiffCounts;
}

interface NewsBatch { sourceId: string; at: number; keys: string[] }
interface LazyEpisodeCache { anchor: string; part: string; template: string; count: number; generation: number; playlistGeneration: string }
export interface PreparedCatalog { generation: string; manifest: string; buffers?: Record<string, ArrayBuffer> }
export async function drainDeferredParts<T>(parts: T[], write: (part: T) => Promise<void>): Promise<void> {
  while (parts.length) await write(parts.shift()!);
}
interface EpisodeIndex { anchor: string; count: number; pages: number; series: Record<string, number[]> }
interface EpisodeIndexBuild { cache: LazyEpisodeCache; index: EpisodeIndex; closed: Set<string>; waiters: Map<string, Set<(index: EpisodeIndex) => void>>; last: string | null }

interface SourceHttpState { signature: string; etag: string; modified: string; fingerprint: string; counts: { live: number; vod: number; series: number } }

export interface LoaderDeps {
  core: Core;
  net: Net;
  blobs: BlobStore;
  store: Store;
  /** Relógio em segundos Unix (injetável). */
  nowSec: () => number;
  onStatus: (e: StatusEvent) => void;
  /** CPU e publicação aguardam quando houver reprodução em tela cheia. */
  isPlaying?: () => boolean;
  /** O usuário mexeu no controle há pouco: a pré-busca em fila espera. */
  isBusy?: () => boolean;
  /** Há pré-carga de capa em andamento num host de provedor (uma só conexão ao provedor no total). */
  providerImageBusy?: () => boolean;
  isSourcePlaying?: (sourceId: string) => boolean;
  confirmShrink?: (source: SourceRecord, oldCount: number, newCount: number) => Promise<boolean>;
  sourceExists?: (id: string) => boolean;
  /** Interrompe a restauração em pontos de cessão, antes da publicação. */
  isCancelled?: () => boolean;
  onCacheProgress?: (kind: 'live' | 'vod' | 'series', percent: number) => void;
  onBootBytes?: (done: number, total: number) => void;
  /** IDs pessoais mantidos pela casca (retomadas e canais recentes de todos os perfis). */
  homeIds?: () => string[];
  /** O que a casca guarda por id (`[id, série, temporada, número]`): segue os itens se a lista mudar os ids. */
  trackedIds?: () => [string, string, number, number][];
  /** As identidades anotadas antes de atualizar precisam ser gravadas. */
  saveUser?: () => void;
  onRebound?: (map: Record<string, string>) => void;
  onHomeReady?: () => void;
  onDetailsReady?: () => void;
  onEpgUrls?: (urls: string[], sourceId: string) => void;
  onProviderEpgUrl?: (url: string, sourceId: string) => void;
  onProviderEpgRemoved?: (sourceId: string) => void;
  onM3uResult?: (result: { warnings: number; epg_urls: string[]; provider_epg_url?: string | null }) => void;
  /** O núcleo isolado é opcional e só é ativado pela aplicação em Tizen. */
  backgroundCore?: boolean;
  cancelSignal?: () => AbortSignal | undefined;
  /** Seleção controlada pelo teste automatizado de compatibilidade MVP. */
  backgroundTestLegacy?: boolean;
  /** O parser já está isolado e pode usar blocos maiores. */
  offThread?: boolean;
  refreshControl?: () => { paused: boolean };
  beforeNetworkRead?: () => Promise<void>;
  onCatalogPrepared?: (prepared: PreparedCatalog) => void;
  shouldPrepareCatalog?: () => boolean;
}

const XTREAM_PARTS: { kind: 'live' | 'vod' | 'series'; cats: string; items: string }[] = [
  { kind: 'live', cats: 'get_live_categories', items: 'get_live_streams' },
  { kind: 'vod', cats: 'get_vod_categories', items: 'get_vod_streams' },
  { kind: 'series', cats: 'get_series_categories', items: 'get_series' },
];

const enc = (s: string) => new TextEncoder().encode(s);
const dec = (b: Uint8Array) => new TextDecoder('utf-8').decode(b);

/** A abertura de uma série não fica presa à manutenção nem expõe seu erro interno. */
export async function waitForPreparedEpisodes(pending: Promise<void>, timeoutMs = 15000): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    await Promise.race([pending, new Promise<void>((_, reject) => { timer = setTimeout(() => reject(new Error('tempo esgotado')), timeoutMs); })]);
  } catch {
    throw new Error('Os episódios ainda estão sendo preparados. Tente novamente em instantes.');
  } finally { if (timer !== undefined) clearTimeout(timer); }
}

/** Espera `work` mas devolve (rejeitando) assim que o sinal aborta: o trabalho local segue, quem espera não fica preso. */
function raceAbort<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  if (signal.aborted) return Promise.reject(new Error('cancelado'));
  return new Promise<T>((resolve, reject) => {
    const onAbort = (): void => reject(new Error('cancelado'));
    signal.addEventListener('abort', onAbort);
    work.then(v => { signal.removeEventListener('abort', onAbort); resolve(v); }, e => { signal.removeEventListener('abort', onAbort); reject(e); });
  });
}

/** One list update. Its network phase can be stopped so that a video gets the only connection to the provider. */
interface ListDownload {
  stop: AbortController;
  id: string;
  /** `revisions` of the list when this update began. */
  revision: number;
  /** Password read when this update began: a later one belongs to the edited list. */
  pass?: string;
  /** Nothing else will be requested: whatever is left is local work and is not interrupted. */
  done: boolean;
  worker?: WorkerRpc;
  /** Settles when the Worker that downloads this list has let go. */
  released?: Promise<void>;
}
const newDownload = (id: string, revision = 0): ListDownload => ({ stop: new AbortController(), id, revision, done: false });
/** How long the video waits for a Worker to confirm it stopped downloading before the Worker is terminated. */
const WORKER_STOP_MS = 1000;

export class SourceLoader {
  /** Fontes carregadas na sessão (para resolver credenciais ao buscar `get_series_info`). */
  private records = new Map<string, SourceRecord>();
  /** Versão de cada chave de blob gravada na sessão (a migração não sobrescreve dados novos). */
  private gen = new Map<string, number>();
  private removed = new Map<string, number>();
  /** How many times each list was edited while being updated. */
  private revisions = new Map<string, number>();
  private parsedGeneration = new Map<string, number>();
  private pendingParsed = new Set<string>();
  private parsedWrites = new Map<string, Promise<boolean>>();
  private parsedWriteSucceeded = new Map<string, boolean>();
  private homeWrites: Promise<void> = Promise.resolve();
  private homeTimer: ReturnType<typeof setTimeout> | null = null;
  private detailsRequested = false;
  private episodesRequested = false;
  private lazyEpisodes = new Map<string, LazyEpisodeCache>();
  private earlyEpisodeWait = new Map<string, Promise<void>>();
  private earlyRecoveryNeeded = new Set<string>();
  private episodeIndexes = new Map<string, Promise<EpisodeIndex>>();
  private episodeBuilds = new Map<string, EpisodeIndexBuild>();
  private cacheLoading: Promise<void> | null = null;
  private epgSerial: Promise<void> = Promise.resolve();
  private backgroundWorkers = new Map<string, WorkerRpc>();
  private backgroundCancels = new Map<string, AbortController>();
  private backgroundPreparing = new Set<string>();
  private stagedGeneration: { id: string; generation: string } | null = null;

  constructor(private readonly d: LoaderDeps) {}

  private checkCancelled(): void {
    if (this.d.isCancelled?.()) throw new DOMException('Cancelado', 'AbortError');
  }

  private async waitUntilIdle(current?: () => boolean, download?: ListDownload): Promise<void> {
    this.checkCancelled();
    // While a download is still needed the wait also covers a video that is about to connect.
    const network = download && !download.done ? download : undefined;
    for (;;) {
      if (network?.stop.signal.aborted) throw new Error('maintenance_deferred');
      if (!(this.d.isPlaying?.() || (network && Date.now() < this.holdUntil))) return;
      if (current && !current()) throw new Error('geração alterada');
      await new Promise<void>((resolve) => setTimeout(resolve, 250));
      this.checkCancelled();
    }
  }

  private downloads = new Set<ListDownload>();
  private holdUntil = 0;

  /**
   * Called before a video (or a recording) connects: stops every list still downloading, which then ends with
   * `maintenance_deferred`. Returns a promise only when there is a Worker to wait for.
   */
  interruptForPlayback(): Promise<void> | undefined {
    this.holdUntil = Date.now() + 3000;
    const workers: Promise<void>[] = [];
    for (const download of this.downloads) {
      if (download.done) continue;
      download.stop.abort();
      const { worker, released } = download;
      if (!worker || !released) continue;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const deadline = new Promise<void>(resolve => { timer = setTimeout(() => { worker.close(); resolve(); }, WORKER_STOP_MS); });
      workers.push(Promise.race([released, deadline]).then(() => clearTimeout(timer)));
    }
    return workers.length ? Promise.all(workers).then(() => undefined) : undefined;
  }

  /**
   * The list was edited while it updates: its requests stop now and nothing of it is published any more.
   * The update ends with `source_changed` (or `maintenance_deferred`).
   */
  supersede(sourceId: string): void {
    this.revisions.set(sourceId, (this.revisions.get(sourceId) ?? 0) + 1);
    for (const download of this.downloads) if (download.id === sourceId) download.stop.abort();
  }

  private superseded(download: ListDownload): boolean {
    return (this.revisions.get(download.id) ?? 0) !== download.revision;
  }

  /** Compara em lotes pequenos e cede o navegador antes de continuar. */
  private async diffStaging(checkCurrent: () => void): Promise<SourceDiffCounts> {
    const raw = this.d.core.raw;
    if (!raw.source_diff_begin || !raw.source_diff_step || !raw.source_diff_counts) throw new Error('núcleo sem comparação incremental');
    await this.waitUntilIdle();
    raw.source_diff_begin();
    let done = false;
    while (!done) {
      await this.waitUntilIdle();
      checkCurrent();
      const started = performance.now();
      do { done = raw.source_diff_step(128); } while (!done && performance.now() - started < 8);
      if (!done) await tick();
    }
    return JSON.parse(raw.source_diff_counts()) as SourceDiffCounts;
  }

  private async clearDiff(published = false): Promise<void> {
    const raw = this.d.core.raw;
    if (!raw.source_diff_clear_step) { raw.source_diff_clear?.(); return; }
    let done = false;
    while (!done) {
      if (published) await this.waitUntilIdleAfterCommit(); else await this.waitUntilIdle();
      const started = performance.now();
      do { done = raw.source_diff_clear_step(256); } while (!done && !this.d.isPlaying?.() && performance.now() - started < 8);
      if (!done) await tick();
    }
  }

  /** Prepara blocos pequenos para não serializar uma lista inteira em um único quadro. */
  private async prepareNews(sourceId: string, diff: SourceDiffCounts, checkCurrent: () => void): Promise<string[]> {
    if (diff.previous === 0) return [];
    const page = this.d.core.raw.source_diff_added_page;
    if (!page) throw new Error('núcleo sem páginas de novidades');
    const keys: string[] = [];
    const nonce = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    try {
      for (const kind of [1, 2]) {
        for (let offset = 0; offset < diff.added[kind]; offset += 200) {
          await this.waitUntilIdle();
          checkCurrent();
          const ids = JSON.parse(page.call(this.d.core.raw, kind, offset, 200)) as string[];
          const key = `news:${sourceId}:${nonce}:${kind}:${offset}`;
          await this.d.blobs.put(key, enc(JSON.stringify(ids)));
          keys.push(key);
          await tick();
        }
      }
      return keys;
    } catch (e) {
      for (const key of keys) void this.d.blobs.delete(key);
      throw e;
    }
  }

  private publishNews(sourceId: string, keys: string[]): void {
    const now = this.d.nowSec();
    const old = this.d.store.load<NewsBatch[]>('source_news', []);
    const keep = old.filter((batch) => now - batch.at < 72 * 3600);
    if (keys.length) keep.push({ sourceId, at: now, keys });
    if (this.d.store.save('source_news', keep)) {
      this.d.store.save('source_news_revision', this.d.store.load<number>('source_news_revision', 0) + 1);
      for (const batch of old) if (!keep.includes(batch)) for (const key of batch.keys) void this.d.blobs.delete(key);
    }
  }

  /** Itens adicionados nas últimas 72 h ainda presentes no catálogo, em blocos. */
  async recentNews(): Promise<Item[]> {
    const now = this.d.nowSec();
    const batches = this.d.store.load<NewsBatch[]>('source_news', []).filter((b) => now - b.at < 72 * 3600).reverse();
    const seen = new Set<string>();
    const items: Item[] = [];
    let examined = 0;
    for (const batch of batches) for (const key of batch.keys) {
      const bytes = await this.d.blobs.get(key);
      if (!bytes) continue;
      const ids = JSON.parse(dec(bytes)) as string[];
      for (const id of ids) {
        if (seen.has(id)) continue;
        seen.add(id);
        if (++examined > 400) return items;
        const item = this.d.core.item(id);
        if (item && (item.kind === 'vod' || item.kind === 'series')) items.push(item);
        if (items.length >= 40) return items;
      }
      await tick();
    }
    return items;
  }

  private async prepareWithConfirmation(source: SourceRecord, manual: boolean, prepare: () => void, accept: (() => void) | undefined): Promise<void> {
    try { prepare(); return; } catch (error) {
      const match = /source_shrunk:(\d+):(\d+)/.exec(error instanceof Error ? error.message : String(error));
      if (!match) throw error;
      const oldCount = Number(match[1]);
      const newCount = Number(match[2]);
      const signature = `${oldCount}:${newCount}`;
      const rejected = this.d.store.load<Record<string, string>>('source_shrink_rejected', {});
      if ((!manual && rejected[source.id] === signature) || !this.d.confirmShrink || !accept) throw new Error('source_shrink_rejected');
      await this.waitUntilIdle();
      const allowed = await this.d.confirmShrink(source, oldCount, newCount);
      if (this.d.sourceExists?.(source.id) === false) throw new Error('source_removed');
      if (!allowed) {
        rejected[source.id] = signature;
        this.d.store.save('source_shrink_rejected', rejected);
        throw new Error('source_shrink_rejected');
      }
      delete rejected[source.id];
      this.d.store.save('source_shrink_rejected', rejected);
      accept();
    }
  }

  private secrets(): Secrets {
    return this.d.store.load<Secrets>('secrets', {});
  }

  private prefs(): Prefs {
    return loadPrefs(this.d.store);
  }

  private status(e: StatusEvent) {
    this.d.onStatus(e);
  }

  private dailyRatings: Promise<ImdbMeta | null> | null = null;
  private readonly unchangedSources = new Set<string>();
  private readonly loadedSources = new Set<string>();
  wasUnchanged(id: string): boolean { return this.unchangedSources.has(id); }

  private httpState(id: string): SourceHttpState | undefined {
    return this.d.store.load<Record<string, SourceHttpState>>('source_http', {})[id];
  }

  private saveHttpState(id: string, state: SourceHttpState): void {
    const all = this.d.store.load<Record<string, SourceHttpState>>('source_http', {});
    all[id] = state;
    this.d.store.save('source_http', all);
  }

  private parsedSignature(s: SourceRecord): string {
    const value = [this.d.core.raw.parsed_cache_version?.() ?? 'unsupported', s.kind, s.url, s.username, s.secret_ref, this.baseOf(s)].join('\n');
    let hash = 2166136261;
    for (let i = 0; i < value.length; i++) hash = Math.imul(hash ^ value.charCodeAt(i), 16777619);
    return (hash >>> 0).toString(16);
  }

  private async playlistGeneration(id: string): Promise<string> {
    if (this.stagedGeneration?.id === id) return this.stagedGeneration.generation;
    const value = await this.d.blobs.get(`parsed-generation:${id}`);
    return value ? dec(value) : '';
  }

  private manifestKey(id: string, generation: string): string {
    return generation ? `parsed:${id}:manifest:${generation}` : `parsed:${id}:manifest`;
  }

  private playlistKey(id: string, generation: string): string {
    return generation ? `playlist:${id}:generation:${generation}` : `playlist:${id}`;
  }

  private async readManifest(id: string, generation: string): Promise<Uint8Array | null> {
    const current = await this.d.blobs.get(this.manifestKey(id, generation));
    if (current || !generation) return current;
    const legacy = await this.d.blobs.get(`parsed:${id}:manifest`);
    if (!legacy) return null;
    try { return (JSON.parse(dec(legacy)) as { generation?: string }).generation === generation ? legacy : null; }
    catch { return null; }
  }

  beginGeneration(id: string): void {
    this.stagedGeneration = { id, generation: `${Date.now()}-${Math.random().toString(36).slice(2)}` };
  }

  async finishGeneration(id: string, publish: boolean): Promise<void> {
    const stage = this.stagedGeneration;
    if (!stage || stage.id !== id) throw new Error('geração não iniciada');
    if (publish) {
      this.checkCancelled();
      await this.d.blobs.put(`parsed-generation:${id}`, enc(stage.generation), this.d.cancelSignal?.());
      this.stagedGeneration = null;
    } else {
      try {
        await this.d.blobs.delete(this.playlistKey(id, stage.generation));
        const data = await this.d.blobs.get(this.manifestKey(id, stage.generation));
        if (data) {
          try {
            const manifest = JSON.parse(dec(data)) as { parts?: { key: string }[] };
            for (const part of manifest.parts ?? []) if (part.key.startsWith(`parsed:${id}:part:${stage.generation}:`)) await this.d.blobs.delete(part.key);
          } catch { /* também tenta listar partes abaixo */ }
        }
        await this.d.blobs.delete(this.manifestKey(id, stage.generation));
        for (const key of await this.d.blobs.listKeys?.(`parsed:${id}:part:${stage.generation}:`) ?? []) await this.d.blobs.delete(key);
        for (const key of await this.d.blobs.listKeys?.(`parsed-home:${id}:${stage.generation}:`) ?? []) await this.d.blobs.delete(key);
        for (const key of await this.d.blobs.listKeys?.(`parsed-episodes:${id}:${stage.generation}:`) ?? []) await this.d.blobs.delete(key);
      } finally { this.stagedGeneration = null; }
    }
  }

  private async advancePlaylistGeneration(id: string): Promise<void> {
    await this.d.blobs.put(`parsed-generation:${id}`, enc(`${Date.now()}-${Math.random().toString(36).slice(2)}`));
  }

  private async invalidateParsed(id: string, remove = false, keepPointer = false): Promise<void> {
    await this.cancelParsedWrite(id);
    if (this.stagedGeneration?.id === id) return;
    if (!remove) { if (!keepPointer) await this.advancePlaylistGeneration(id); return; }
    const prefix = `parsed:${id}:part:`;
    const generation = await this.playlistGeneration(id);
    if (generation) {
      await this.d.blobs.delete(this.manifestKey(id, generation));
      await this.d.blobs.delete(`parsed-generation:${id}`);
      await this.d.blobs.delete(this.playlistKey(id, generation));
    }
    const old = await this.d.blobs.get(`parsed:${id}:manifest`);
    await this.d.blobs.delete(`parsed:${id}:manifest`);
    if (this.d.blobs.listKeys) {
      for (const key of await this.d.blobs.listKeys(prefix)) await this.d.blobs.delete(key);
    } else if (old) {
      try { const m = JSON.parse(dec(old)) as { parts?: { key: string }[] }; for (const part of m.parts ?? []) if (part.key.startsWith(prefix)) await this.d.blobs.delete(part.key); } catch { /* manifesto inválido */ }
    }
  }

  /** Interrompe escritores antigos sem apagar a geração publicada. */
  private async cancelParsedWrite(id: string): Promise<void> {
    this.parsedGeneration.set(id, (this.parsedGeneration.get(id) ?? 0) + 1);
    const existing = this.lazyEpisodes.get(id);
    if (existing) existing.generation = this.parsedGeneration.get(id)!;
    await this.parsedWrites.get(id);
  }

  /** Recupera espaço de gravações interrompidas sem tocar nas partes publicadas. */
  private async cleanParsedOrphans(id: string): Promise<void> {
    if (!this.d.blobs.listKeys) return;
    const prefix = `parsed:${id}:part:`;
    const generation = await this.playlistGeneration(id);
    const activeManifest = this.manifestKey(id, generation);
    const manifest = await this.readManifest(id, generation);
    const keep = new Set<string>();
    let episodePrefix = '';
    if (manifest) {
      try {
        const parsed = JSON.parse(dec(manifest)) as { parts?: { key?: unknown }[] };
        if (Array.isArray(parsed.parts)) {
          for (const part of parsed.parts) if (typeof part.key === 'string' && part.key.startsWith(prefix)) keep.add(part.key);
          const anchor = parsed.parts[0]?.key;
          if (typeof anchor === 'string' && anchor.startsWith(prefix)) episodePrefix = `parsed-episodes:${id}:${anchor.slice(prefix.length)}:`;
        }
      } catch { /* manifesto danificado: nenhuma parte é publicada */ }
    }
    let started = performance.now();
    for (const key of await this.d.blobs.listKeys(prefix)) {
      if (!keep.has(key)) await this.d.blobs.delete(key);
      if (performance.now() - started >= 8) { await tick(); started = performance.now(); }
    }
    for (const key of await this.d.blobs.listKeys(`parsed:${id}:manifest:`)) if (key !== activeManifest) await this.d.blobs.delete(key);
    for (const key of await this.d.blobs.listKeys(`playlist:${id}:generation:`)) if (key !== this.playlistKey(id, generation)) await this.d.blobs.delete(key);
    // Só apaga índices após conferir novamente o manifesto publicado; uma geração
    // em preparação pertence ao Worker e ainda não pode ser recolhida.
    if (!this.stagedGeneration && !this.backgroundPreparing.has(id)) {
      let checked = 0;
      for (const key of await this.d.blobs.listKeys(`parsed-episodes:${id}:`)) {
        if ((checked++ % 32) === 0) {
          if (await this.playlistGeneration(id) !== generation) break;
          const now = await this.readManifest(id, generation);
          if (!!now !== !!manifest || (now && manifest && dec(now) !== dec(manifest))) break;
        }
        if (!episodePrefix || !key.startsWith(episodePrefix)) await this.d.blobs.delete(key);
        if (performance.now() - started >= 8) { await tick(); started = performance.now(); }
      }
    }
  }

  /** Uma cópia pequena por fonte, vinculada ao manifesto publicado. */
  private async writeHome(s: SourceRecord): Promise<void> {
    const raw = this.d.core.raw;
    if (!raw.cache_home_page || !raw.parsed_cache_epoch) return;
    const epoch = raw.parsed_cache_epoch();
    const generation = await this.playlistGeneration(s.id);
    const manifestBytes = await this.readManifest(s.id, generation);
    if (!manifestBytes) return;
    const manifest = JSON.parse(dec(manifestBytes)) as { signature?: string; generation?: string; parts?: { key?: string }[] };
    if ((manifest.generation ?? '') !== await this.playlistGeneration(s.id)) return;
    const anchor = manifest.parts?.[0]?.key;
    if (manifest.signature !== this.parsedSignature(s) || !anchor?.startsWith(`parsed:${s.id}:part:`)) return;
    const payload = raw.cache_home_page(s.id, JSON.stringify((this.d.homeIds?.() ?? []).slice(0, 4096)));
    if (raw.parsed_cache_epoch() !== epoch || this.d.sourceExists?.(s.id) === false) return;
    const current = await this.readManifest(s.id, generation);
    if (!current || dec(current) !== dec(manifestBytes) || raw.parsed_cache_epoch() !== epoch || this.d.sourceExists?.(s.id) === false) return;
    const homeKey = `parsed-home:${s.id}:${anchor.slice(`parsed:${s.id}:part:`.length)}`;
    await this.d.blobs.put(homeKey, enc(JSON.stringify({ signature: manifest.signature, anchor, payload })));
    if (this.d.blobs.listKeys && this.stagedGeneration?.id !== s.id) {
      const keys = await this.d.blobs.listKeys(`parsed-home:${s.id}:`);
      const published = await this.readManifest(s.id, generation);
      if (published && dec(published) === dec(manifestBytes)) {
        for (const key of keys) if (key !== homeKey) await this.d.blobs.delete(key);
      }
    }
  }

  private queueHomeWrite(s: SourceRecord): Promise<void> {
    this.homeWrites = this.homeWrites.then(() => this.writeHome(s)).catch(() => undefined);
    return this.homeWrites;
  }

  scheduleHomeWrite(): void {
    if (this.homeTimer !== null || !this.d.core.raw.cache_home_page) return;
    this.homeTimer = setTimeout(() => {
      this.homeTimer = null;
      for (const source of this.records.values()) if (source.kind !== 'xtream') void this.queueHomeWrite(source);
    }, 1000);
  }

  prioritizeDetails(series = false): void {
    if (this.cacheLoading) { this.detailsRequested = true; if (series) this.episodesRequested = true; }
  }

  private async loadHome(s: SourceRecord): Promise<boolean> {
    const raw = this.d.core.raw;
    if (!raw.cache_home_load || s.kind === 'xtream') return false;
    try {
      const generation = await this.playlistGeneration(s.id);
      const manifestBytes = await this.readManifest(s.id, generation);
      if (!manifestBytes) return false;
      const manifest = JSON.parse(dec(manifestBytes)) as { signature?: string; generation?: string; parts?: { key?: string }[] };
      if ((manifest.generation ?? '') !== await this.playlistGeneration(s.id)) return false;
      const anchor = manifest.parts?.[0]?.key;
      if (!anchor?.startsWith(`parsed:${s.id}:part:`)) return false;
      const homeBytes = await this.d.blobs.get(`parsed-home:${s.id}:${anchor.slice(`parsed:${s.id}:part:`.length)}`);
      if (!homeBytes || homeBytes.length > 2 * 1024 * 1024) return false;
      const home = JSON.parse(dec(homeBytes)) as { signature?: string; anchor?: string; payload?: string };
      if (home.signature !== this.parsedSignature(s) || home.signature !== manifest.signature || !home.anchor?.startsWith(`parsed:${s.id}:part:`) || home.anchor !== manifest.parts?.[0]?.key || typeof home.payload !== 'string') return false;
      return raw.cache_home_load(s.id, home.payload) > 0;
    } catch { return false; }
  }

  private async readParsed(s: SourceRecord, prepared?: PreparedCatalog, expectedEpoch?: number, signal?: AbortSignal): Promise<boolean> {
    const raw = this.d.core.raw;
    if (!raw.parsed_cache_version || !raw.parsed_cache_begin || !raw.parsed_cache_push || !raw.parsed_cache_commit) return false;
    const generation = prepared ? prepared.generation : await this.playlistGeneration(s.id);
    const data = prepared ? enc(prepared.manifest) : await this.readManifest(s.id, generation);
    if (!data) { recordTiming('cache.parsed.missing', 0); return false; }
    const checkRead = () => { this.checkCancelled(); if (signal?.aborted) throw new DOMException('Cancelado', 'AbortError'); };
    let begun = false;
    const pushSamples = new TimingSamples();
    const indexSamples = new TimingSamples();
    const readers = new ParsedBundleWorkerPool(() => timeAsync('cache.parsed.reader_open', () => ParsedBundleWorker.open(this.d.backgroundTestLegacy)));
    try {
      const m = JSON.parse(dec(data)) as { version: number; signature: string; generation?: string; template?: string; counts: Record<string, number>; parts: { key: string; kind: string }[] };
      if ((m.generation ?? '') !== generation) return false;
      const expectedKinds = m.version === 3 ? ['live', 'vod', 'series', 'metadata'] : m.version === 4 ? ['metadata', 'vod', 'live', 'episodes'] : m.version === 7 ? ['metadata', 'vod', 'live', 'series', 'details', 'episodes'] : ['metadata', 'vod', 'live', 'series', 'episodes'];
      if (!m.counts || ['live', 'vod', 'series', 'episodes'].some(k => !Number.isSafeInteger(m.counts[k]) || m.counts[k] < 0) || ![2, 3, 4, 5, 6, 7].includes(m.version) || (m.version >= 6 && (typeof m.template !== 'string' || !raw.parsed_cache_push_compact)) || (m.version === 7 && !raw.parsed_cache_push_plots) || m.signature !== this.parsedSignature(s) || !Array.isArray(m.parts) || !m.parts.length || m.parts.length > (m.version === 7 ? 6 : m.version >= 5 ? 5 : m.version >= 3 ? 4 : 100000) || m.parts.some(p => !p.key.startsWith(`parsed:${s.id}:part:`) || !['live', 'vod', 'series', 'episodes', 'metadata', 'details'].includes(p.kind)) || (m.version === 2 && m.parts.filter(p => p.kind === 'metadata').length !== 1) || (m.version >= 3 && (m.parts.length !== expectedKinds.length || expectedKinds.some(k => m.parts.filter(p => p.kind === k).length !== 1)))) return false;
      const gen = this.parsedGeneration.get(s.id) ?? 0;
      const lazy = m.version === 7 && !!raw.load_cached_series_episodes;
      const episodePart = lazy ? m.parts.find(p => p.kind === 'episodes') : undefined;
      timeSync('cache.parsed.begin', () => raw.parsed_cache_begin!(s.id)); begun = true;
      if (raw.parsed_cache_reserve) {
        for (const [kind, count] of [
          ['live', m.counts.live], ['vod', m.counts.vod], ['series', m.counts.series],
          ['episodes', lazy ? 0 : m.counts.episodes], ['episode_series', lazy ? 0 : m.counts.series], ['episode_arena', lazy ? 0 : m.counts.episodes],
        ] as [string, number][]) {
          checkRead();
          timeSync('cache.parsed.reserve.' + kind, () => raw.parsed_cache_reserve!(kind, count));
          await tick();
        }
      }
      const counts: Record<string, number> = { live: 0, vod: 0, series: 0, episodes: 0 };
      let metadata = 0;
      const metadataKinds = new Set<string>();
      const detailKinds = new Set<string>();
      let sliceStart = performance.now();
      const order = m.version >= 4 ? ['metadata', 'live', 'vod', 'series', 'details', 'episodes'] : ['vod', 'live', 'series', 'metadata'];
      const parts = m.version >= 3 ? m.parts.filter(p => !lazy || p.kind !== 'episodes').sort((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind)) : m.parts;
      const requested = () => {
        if (raw.cache_requested_kind) {
          const kind = raw.cache_requested_kind();
          return kind === 'live' || kind === 'vod' || kind === 'series' ? kind : null;
        }
        const screen = this.d.core.snapshot().screen;
        return screen === 'movies' ? 'vod' : screen === 'live' ? 'live' : screen === 'series' ? 'series' : null;
      };
      const readPart = async (part: { key: string; kind: string }): Promise<void> => {
        checkRead();
        const ps = this.packedStore();
        const readStart = performance.now();
        const transferred = prepared?.buffers?.[part.key];
        const bytes = transferred ? new Uint8Array(transferred) : m.version >= 3 && ps ? await ps.getStored(part.key) : await this.d.blobs.get(part.key);
        if (transferred) { delete prepared!.buffers![part.key]; recordTiming('cache.parsed.transfer.' + part.kind, performance.now() - readStart, bytes!.length); }
        else recordTiming('cache.blob.read.' + part.kind, performance.now() - readStart, bytes?.length ?? 0);
        if (!bytes || (this.parsedGeneration.get(s.id) ?? 0) !== gen) throw new Error('cache incompleto');
        const push = (kind: string, json: string) => {
          checkRead();
          if ((this.parsedGeneration.get(s.id) ?? 0) !== gen || this.d.sourceExists?.(s.id) === false) throw new Error('geração alterada');
          if (m.version === 3 && (part.kind === 'metadata' ? !['episodes', 'metadata'].includes(kind) : kind !== part.kind)) throw new Error('página inválida');
          if (m.version === 4 && (part.kind === 'metadata' ? !['meta_live', 'meta_vod', 'meta_series'].includes(kind) : part.kind === 'episodes' ? !['series', 'episodes'].includes(kind) : kind !== part.kind)) throw new Error('página inválida');
          if (m.version >= 5 && (part.kind === 'metadata' ? !['meta_live', 'meta_vod', 'meta_series'].includes(kind) : part.kind === 'details' ? !['detail_vod', 'detail_series'].includes(kind) : kind !== part.kind)) throw new Error('página inválida');
          const count = pushSamples.sample(() => part.kind === 'details' ? raw.parsed_cache_push_plots!(kind, json) : m.version === 6 && raw.parsed_cache_push_legacy_compact ? raw.parsed_cache_push_legacy_compact(kind, json, m.template!) : m.version >= 6 ? raw.parsed_cache_push_compact!(kind, json, m.template!) : raw.parsed_cache_push!(kind, json));
          if (kind === 'metadata') metadata++;
          else if (kind.startsWith('meta_')) metadataKinds.add(kind);
          else if (kind.startsWith('detail_')) detailKinds.add(kind);
          else counts[kind] += count;
          if (kind === 'live' || kind === 'vod' || kind === 'series') {
            this.d.onCacheProgress?.(kind, m.counts[kind] ? Math.min(99, 100 * counts[kind] / m.counts[kind]) : 99);
          }
        };
        const prioritize = async () => {
          if (m.version < 5 || part.kind === 'metadata') return;
          if (this.detailsRequested) {
            const details = parts.findIndex(p => p.kind === 'details');
            if (details >= 0) { await readPart(parts.splice(details, 1)[0]); return; }
          }
          if (this.episodesRequested && part.kind !== 'details' && part.kind !== 'episodes') {
            const episodes = parts.findIndex(p => p.kind === 'episodes');
            if (episodes >= 0) { await readPart(parts.splice(episodes, 1)[0]); return; }
          }
          if (!parts.some(p => p.kind === 'live' || p.kind === 'vod' || p.kind === 'series')) return;
          const kind = requested();
          const index = parts.findIndex(p => p.kind === kind);
          if (index >= 0) await readPart(parts.splice(index, 1)[0]);
        };
        if (m.version >= 3) await timeAsync('cache.parsed.read.' + part.kind, async () => {
          const partReader = await readers.acquire();
          let completed = false;
          try {
            if (partReader) await partReader.read(bytes, push, checkRead, m.version >= 5 ? prioritize : undefined);
            else await readParsedBundle(bytes, this.d.core.codec ?? null, push, checkRead, m.version >= 5 ? prioritize : undefined);
            completed = true;
          } finally { if (partReader) readers.release(partReader, completed); }
        });
        else push(part.kind, dec(bytes));
        if (part.kind === 'details') { this.detailsRequested = false; this.d.onDetailsReady?.(); }
        if (part.kind === 'episodes' && m.version === 7 && raw.parsed_cache_finish_episodes_step) {
          let done = false;
          while (!done) { checkRead(); done = raw.parsed_cache_finish_episodes_step(128); if (!done) await tick(); }
          this.episodesRequested = false;
          this.d.onDetailsReady?.();
        }
        if (performance.now() - sliceStart >= 8) { await tick(); sliceStart = performance.now(); }
      };
      while (parts.length) {
        if (m.version >= 5 && parts[0].kind !== 'metadata') {
          const selected = requested();
          let preferred: string[] = [];
          try { const result: unknown = JSON.parse(raw.cache_kind_order?.(this.d.nowSec()) ?? '[]'); if (Array.isArray(result)) preferred = result.filter((x): x is string => typeof x === 'string'); } catch { /* ordem padrão */ }
          const priority = [this.detailsRequested ? 'details' : null, this.episodesRequested ? 'episodes' : null, selected, ...preferred, 'live', 'vod', 'series', 'details', 'episodes'];
          parts.sort((a, b) => priority.indexOf(a.kind) - priority.indexOf(b.kind));
        }
        await readPart(parts.shift()!);
      }
      if ((m.version >= 4 ? metadataKinds.size !== 3 : metadata !== 1) || (m.version === 7 && detailKinds.size !== 2) || ['live', 'vod', 'series', ...(lazy ? [] : ['episodes'])].some(k => counts[k] !== m.counts[k])) throw new Error('cache incompleto');
      // Materializa apenas as séries já abertas a partir das páginas da nova geração.
      // Assim o merge nunca publica episódios antigos quando a fonte mudou.
      if (!prepared && lazy && episodePart && raw.cached_loaded_series && raw.parsed_cache_stage_series) {
        const ids = JSON.parse(raw.cached_loaded_series(s.id)) as string[];
        if (ids.length) {
          const nextCache: LazyEpisodeCache = { anchor: m.parts[0].key, part: episodePart.key, template: m.template!, count: m.counts.episodes, generation: gen, playlistGeneration: generation };
          const bytes = await this.d.blobs.get(this.episodePrefix(s.id, nextCache) + 'index');
          if (bytes) {
            const index = JSON.parse(dec(bytes)) as EpisodeIndex;
            if (index.anchor === nextCache.anchor && index.count === nextCache.count && index.series && Number.isSafeInteger(index.pages)) {
              for (const id of ids) {
                const nums = index.series[id];
                if (!Array.isArray(nums) || nums.some(n => !Number.isSafeInteger(n) || n < 0 || n >= index.pages)) continue;
                const pages: string[] = [];
                for (const n of nums) {
                  const page = await this.d.blobs.get(this.episodePageKey(s.id, nextCache, n));
                  if (!page) throw new Error('página de episódios ausente');
                  pages.push(dec(page));
                }
                raw.parsed_cache_stage_series(id, JSON.stringify(pages), m.template!);
              }
            }
          }
        }
      }
      if (expectedEpoch !== undefined && raw.parsed_cache_epoch?.() !== expectedEpoch) throw new Error('catálogo alterado');
      if (raw.parsed_cache_index_begin && raw.parsed_cache_index_step && raw.parsed_cache_commit_indexed && raw.parsed_cache_index_begin()) {
        const indexStart = performance.now();
        let done = false;
        while (!done) {
          checkRead();
          const start = performance.now();
          do { done = indexSamples.sample(() => raw.parsed_cache_index_step!(16)); } while (!done && performance.now() - start < 4);
          if ((this.parsedGeneration.get(s.id) ?? 0) !== gen) throw new Error('geração alterada');
          if (!done) await tick();
        }
        checkRead();
        if ((this.parsedGeneration.get(s.id) ?? 0) !== gen || this.d.sourceExists?.(s.id) === false) throw new Error('geração alterada');
        if (expectedEpoch !== undefined && raw.parsed_cache_epoch?.() !== expectedEpoch) throw new Error('catálogo alterado');
        timeSync('cache.parsed.commit', () => this.publishCatalog(() => raw.parsed_cache_commit_indexed!()));
        recordTiming('cache.index', performance.now() - indexStart);
        try { await this.cleanupRetired(); } catch { /* catálogo já publicado */ }
      } else this.publishCatalog(() => raw.parsed_cache_commit!());
      const latest = raw.parsed_cache_template && raw.parsed_cache_page_compact && raw.parsed_cache_push_compact ? raw.parsed_cache_page_light && raw.parsed_cache_plot_page && raw.parsed_cache_push_plots ? 7 : 6 : 5;
      if (m.version < latest) this.pendingParsed.add(s.id);
      this.episodeIndexes.delete(s.id);
      this.episodeBuilds.delete(s.id);
      if (lazy && episodePart) this.lazyEpisodes.set(s.id, { anchor: m.parts[0].key, part: episodePart.key, template: m.template!, count: m.counts.episodes, generation: gen, playlistGeneration: generation });
      else this.lazyEpisodes.delete(s.id);
      this.loadedSources.add(s.id);
      return true;
    } catch (error) {
      recordTiming('cache.parsed.failed', 0);
      if (begun) raw.abort_source_staging?.();
      if (this.d.isCancelled?.()) throw error;
      for (const kind of ['vod', 'live', 'series'] as const) this.d.onCacheProgress?.(kind, 0);
      return false;
    } finally {
      readers.close();
      pushSamples.flush('cache.parsed.push');
      indexSamples.flush('cache.parsed.index');
    }
  }

  private queueParsedWrite(s: SourceRecord, published = false): Promise<boolean> {
    if (this.backgroundPreparing.has(s.id)) { this.pendingParsed.add(s.id); return Promise.resolve(false); }
    const previous = this.parsedWrites.get(s.id) ?? Promise.resolve(false);
    const work = previous.then(() => timeAsync('cache.parsed.write', () => this.writeParsed(s, published))).then(success => {
      this.parsedWriteSucceeded.set(s.id, success);
      return success;
    });
    this.parsedWrites.set(s.id, work);
    void work.finally(() => { if (this.parsedWrites.get(s.id) === work) this.parsedWrites.delete(s.id); });
    return work;
  }

  private async writeParsed(s: SourceRecord, published = false): Promise<boolean> {
    const backoffKey = 'parsed_quota_backoff:' + s.id;
    if (this.d.store.load<number>(backoffKey, 0) > this.d.nowSec()) return false;
    const raw = this.d.core.raw;
    if (!raw.parsed_cache_version || !raw.parsed_cache_epoch || !raw.parsed_cache_page) return false;
    const epoch = raw.parsed_cache_epoch();
    const compact = !!(raw.parsed_cache_template && raw.parsed_cache_page_compact && raw.parsed_cache_push_compact);
    const sidecar = !!(compact && raw.parsed_cache_page_light && raw.parsed_cache_plot_page && raw.parsed_cache_push_plots);
    const template = compact ? raw.parsed_cache_template!(s.id) : '';
    const gen = this.parsedGeneration.get(s.id) ?? 0;
    const generation = await this.playlistGeneration(s.id);
    const nonce = this.stagedGeneration?.id === s.id ? generation : `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    const manifestKey = this.manifestKey(s.id, generation);
    const playlistGeneration = generation;
    const parts: { key: string; kind: string }[] = [];
    const preparedBuffers: Record<string, ArrayBuffer> = Object.create(null) as Record<string, ArrayBuffer>;
    const deferredParts: { key: string; kind: string; bytes: Uint8Array }[] = [];
    const prepareEarly = sidecar && this.stagedGeneration?.id === s.id && !!this.d.onCatalogPrepared && (this.d.shouldPrepareCatalog?.() ?? true);
    const counts: Record<string, number> = { live: 0, vod: 0, series: 0, episodes: 0 };
    const lazyCache: LazyEpisodeCache = { anchor: `parsed:${s.id}:part:${nonce}:0`, part: '', template, count: 0, generation: gen, playlistGeneration: generation };
    const lazyIndex: EpisodeIndex = { anchor: lazyCache.anchor, count: 0, pages: 0, series: Object.create(null) as Record<string, number[]> };
    let writeEpisodeIndex = sidecar && !!raw.load_cached_series_episodes;
    const current = () => !this.d.cancelSignal?.()?.aborted && raw.parsed_cache_epoch?.() === epoch && (this.parsedGeneration.get(s.id) ?? 0) === gen && this.d.sourceExists?.(s.id) !== false;
    const episodePageSamples = new TimingSamples();
    const episodeParseSamples = new TimingSamples();
    const episodeBytesSamples = new TimingSamples();
    let episodeBundleMs = 0, episodeBundleCount = 0, episodeBundleMax = 0;
    let episodeStoreMs = 0, episodeStoreCount = 0, episodeStoreMax = 0;
    const drainDeferred = async () => {
      await drainDeferredParts(deferredParts, async pending => {
        if (!current()) throw new Error('geração alterada');
        const ps = this.packedStore();
        await timeAsync('cache.parsed.store.' + pending.kind, () => ps ? ps.putStored(pending.key, pending.bytes, this.d.cancelSignal?.()) : this.d.blobs.put(pending.key, pending.bytes, this.d.cancelSignal?.()));
      });
    };
    try {
      let bundle = new ParsedBundleWriter(this.d.core.codec ?? null, !this.d.offThread);
      for (const kind of ['meta_live', 'meta_vod', 'meta_series', 'live', 'vod', 'series', ...(sidecar ? ['detail_vod', 'detail_series'] : []), 'episodes']) {
        let offset = 0, done = false, emitted = false, sliceStart = performance.now();
        while (!done) {
          if (!this.d.offThread || offset === 0 || performance.now() - sliceStart >= 24) {
            if (published) await this.waitUntilIdleAfterCommit(current); else await this.waitUntilIdle(current);
            sliceStart = performance.now();
          }
          if (!published) this.checkCancelled();
          if (!current()) throw new Error('geração alterada');
          // Episódios têm representação tipada compacta; índices visíveis usam fatias menores.
          const detail = kind.startsWith('detail_');
          const limit = kind === 'episodes' && this.d.offThread ? 2048 : compact && (kind === 'episodes' || kind === 'vod' || detail) ? 128 : 64;
          const getPage = () => detail ? raw.parsed_cache_plot_page!(s.id, kind, offset, limit) : sidecar ? raw.parsed_cache_page_light!(s.id, kind, offset, limit, template) : compact ? raw.parsed_cache_page_compact!(s.id, kind, offset, limit, template) : raw.parsed_cache_page!(s.id, kind, offset, limit);
          const page = kind === 'episodes' ? episodePageSamples.sample(getPage) : getPage();
          const parse = () => JSON.parse(page) as { next: number; done: boolean; rows: unknown[]; series?: string[] };
          const info = kind === 'episodes' ? episodeParseSamples.sample(parse) : parse();
          const pageBytes = kind === 'episodes' ? episodeBytesSamples.sample(() => enc(page)) : enc(page);
          if (['live', 'vod', 'series', 'episodes'].includes(kind)) counts[kind] += info.rows.length;
          if (kind === 'episodes' && writeEpisodeIndex) {
            try {
              if (!Array.isArray(info.series) || info.series.some(id => typeof id !== 'string' || !id.startsWith(s.id + ':'))) throw new Error('página inválida');
              const number = lazyIndex.pages++;
              for (const id of info.series) (lazyIndex.series[id] ??= []).push(number);
              lazyIndex.count += info.rows.length;
              const started = performance.now();
              try { await this.d.blobs.put(this.episodePageKey(s.id, lazyCache, number), pageBytes, this.d.cancelSignal?.()); }
              finally { const ms = performance.now() - started; episodeStoreMs += ms; episodeStoreCount++; episodeStoreMax = Math.max(episodeStoreMax, ms); }
            } catch { writeEpisodeIndex = false; }
          }
          if (!detail || info.rows.length || (info.done && !emitted)) {
            if (kind === 'episodes') {
              const started = performance.now();
              try { await bundle.push(kind, pageBytes); }
              finally { const ms = performance.now() - started; episodeBundleMs += ms; episodeBundleCount++; episodeBundleMax = Math.max(episodeBundleMax, ms); }
            } else await bundle.push(kind, pageBytes);
            emitted = true;
          }
          if (!Number.isInteger(info.next) || info.next < offset || (!info.done && info.next === offset)) throw new Error('página inválida');
          done = info.done; offset = info.next;
          if (!this.d.offThread || performance.now() - sliceStart >= 24) {
            await tick();
            if (published) await this.waitUntilIdleAfterCommit(current); else await this.waitUntilIdle(current);
            sliceStart = performance.now();
          }
        }
        if (kind === 'meta_series' || kind === 'vod' || kind === 'live' || kind === 'series' || kind === 'detail_series' || kind === 'episodes') {
          if (published) await this.waitUntilIdleAfterCommit(current); else await this.waitUntilIdle(current);
          if (!current()) throw new Error('geração alterada');
          const key = `parsed:${s.id}:part:${nonce}:${parts.length}`;
          const bytes = await timeAsync('cache.parsed.encode.' + kind, () => bundle.finish());
          const ps = this.packedStore();
          const early = prepareEarly && kind !== 'episodes';
          if (early) {
            // A cópia preserva os bytes para persistência após a transferência de propriedade.
            deferredParts.push({ key, kind, bytes: bytes.slice() });
            preparedBuffers[key] = bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes.buffer as ArrayBuffer : bytes.slice().buffer as ArrayBuffer;
          } else {
            await timeAsync('cache.parsed.store.' + kind, () => ps ? ps.putStored(key, bytes, this.d.cancelSignal?.()) : this.d.blobs.put(key, bytes, this.d.cancelSignal?.()));
          }
          parts.push({ key, kind: kind === 'meta_series' ? 'metadata' : kind === 'detail_series' ? 'details' : kind });
          bundle = new ParsedBundleWriter(this.d.core.codec ?? null, !this.d.offThread);
          if (kind === 'detail_series' && early && this.d.onCatalogPrepared) {
            const provisional = { version: 7, template, signature: this.parsedSignature(s), generation: playlistGeneration, counts: { ...counts, episodes: 0 }, parts: [...parts, { key: `parsed:${s.id}:part:${nonce}:${parts.length}`, kind: 'episodes' }] };
            this.d.onCatalogPrepared({ generation: playlistGeneration, manifest: JSON.stringify(provisional), buffers: { ...preparedBuffers } });
            for (const key of Object.keys(preparedBuffers)) delete preparedBuffers[key];
            await drainDeferred();
          }
        }
      }
      await drainDeferred();
      if (!current() || await this.playlistGeneration(s.id) !== playlistGeneration) throw new Error('geração alterada');
      const previous = await this.d.blobs.get(manifestKey);
      if (!current() || await this.playlistGeneration(s.id) !== playlistGeneration) throw new Error('geração alterada');
      await this.d.blobs.put(manifestKey, enc(JSON.stringify({ version: sidecar ? 7 : compact ? 6 : 5, ...(compact ? { template } : {}), signature: this.parsedSignature(s), generation: playlistGeneration, counts, parts })), this.d.cancelSignal?.());
      if (!current()) {
        const saved = await this.d.blobs.get(manifestKey);
        if (saved) { try { const m = JSON.parse(dec(saved)) as { parts?: { key: string }[] }; if (m.parts?.[0]?.key === parts[0]?.key) { if (previous) await this.d.blobs.put(manifestKey, previous); else await this.d.blobs.delete(manifestKey); } } catch { /* manifesto inválido */ } }
        throw new Error('geração alterada');
      }
      if (writeEpisodeIndex && lazyIndex.count === counts.episodes && parts[0]?.key === lazyCache.anchor) {
        try { await this.d.blobs.put(this.episodePrefix(s.id, lazyCache) + 'index', enc(JSON.stringify(lazyIndex)), this.d.cancelSignal?.()); } catch { /* índice será refeito após o boot */ }
      }
      this.d.store.save(backoffKey, 0);
      if (previous) { try { const old = JSON.parse(dec(previous)) as { parts?: { key: string }[] }; for (const p of old.parts ?? []) if (p.key.startsWith(`parsed:${s.id}:part:`)) { await this.d.blobs.delete(p.key); await tick(); } } catch { /* manifesto antigo inválido */ } }
      if (current()) await timeAsync('cache.home.write', () => this.queueHomeWrite(s));
      if (current() && !this.stagedGeneration && !this.backgroundPreparing.has(s.id)) {
        try { await this.cleanParsedOrphans(s.id); } catch { /* limpeza posterior */ }
      }
      return true;
    } catch (error) {
      if ((error as { name?: string } | null)?.name === 'QuotaExceededError') this.d.store.save(backoffKey, this.d.nowSec() + 24 * 3600);
      for (const p of parts) { try { await this.d.blobs.delete(p.key); } catch { /* limpeza posterior */ } await tick(); }
      return false;
    } finally {
      episodePageSamples.flush('cache.episodes.page');
      episodeParseSamples.flush('cache.episodes.parse');
      episodeBytesSamples.flush('cache.episodes.utf8');
      if (episodeBundleCount) recordTiming('cache.episodes.bundle', episodeBundleMs, episodeBundleCount, episodeBundleMax);
      if (episodeStoreCount) recordTiming('cache.episodes.sidecar', episodeStoreMs, episodeStoreCount, episodeStoreMax);
    }
  }

  /** Lê o cache offline de todas as fontes (inicialização rápida, sem rede). */
  async loadAllFromCache(sources: SourceRecord[], deferExtras = false, onStage?: (stage: 'catalog' | 'search', done: number, total: number) => void): Promise<void> {
    const timingStart = performance.now();
    recordTiming('cache.restore.start', 0);
    let release!: () => void;
    this.cacheLoading = new Promise<void>(resolve => { release = resolve; });
    try {
    if (this.d.blobs.listKeys) {
      const entries = sources.map(s => ({ manifest: `parsed:${s.id}:manifest`, part: `parsed:${s.id}:part:` }));
      let started = performance.now();
      for (const key of await this.d.blobs.listKeys('parsed:')) {
        if (!entries.some(entry => key === entry.manifest || key.startsWith(entry.manifest + ':') || key.startsWith(entry.part))) await this.d.blobs.delete(key);
        if (performance.now() - started >= 8) { await tick(); started = performance.now(); }
      }
    }
    let homeReady = false;
    for (const source of sources) { this.checkCancelled(); homeReady = await this.loadHome(source) || homeReady; }
    if (homeReady) { recordTiming('cache.home.ready', performance.now() - timingStart); this.d.onHomeReady?.(); }
    let remaining = sources.slice();
    let loaded = 0;
    while (remaining.length) {
      try {
        const ids = remaining.map(source => source.id);
        const result: unknown = JSON.parse(this.d.core.raw.cache_source_order?.(JSON.stringify(ids), this.d.nowSec()) ?? 'null');
        if (Array.isArray(result) && result.length === ids.length && new Set(result).size === ids.length && result.every(id => typeof id === 'string' && ids.includes(id))) {
          const byId = new Map(remaining.map(source => [source.id, source]));
          remaining = result.map(id => byId.get(id)!);
        }
      } catch { /* mantém a ordem das fontes se o núcleo for antigo */ }
      const s = remaining.shift()!;
      this.checkCancelled();
      onStage?.('catalog', loaded, sources.length);
      this.records.set(s.id, s);
      let restored = false;
      try { restored = await this.loadFromCache(s); }
      catch { this.checkCancelled(); }
      if (!restored) {
        // Um sucesso antigo sem cache não pode adiar a recuperação por 24 horas.
        const fetched = this.d.store.load<Record<string, number>>('fetched', {});
        if (fetched[s.id] !== undefined) {
          delete fetched[s.id];
          this.d.store.save('fetched', fetched);
          this.status({ phase: 'error', sourceId: s.id, message: 'cache_ausente' });
        }
      }
      loaded++;
    }
    onStage?.('search', loaded, sources.length);
    if (onStage) await tick();
    this.d.core.raw.prepare_search();
    this.d.core.raw.cache_seed_history?.();
    // Após um fallback, comece a gravação fatiada sem esperar EPG ou reprodução terminar.
    void this.persistPendingParsed(sources);
    if (!deferExtras) {
      await this.loadCachedEpg();
    }
    } finally { this.detailsRequested = false; this.episodesRequested = false; this.d.core.raw.cache_home_clear?.(); release(); this.cacheLoading = null; recordTiming('cache.restore', performance.now() - timingStart); }
    for (const [source, cache] of this.lazyEpisodes) void this.episodeIndex(source, cache).catch(() => undefined);
    this.prefetchHomeEpisodes();
    // o app pode ter fechado entre a gravação da lista nova e a adoção dela
    void this.followReboundIds().catch(() => undefined);
  }

  async persistPendingParsed(sources: SourceRecord[]): Promise<void> {
    const pending = sources.filter(s => this.pendingParsed.has(s.id));
    this.pendingParsed.clear();
    for (const source of pending) await this.queueParsedWrite(source);
  }

  private queueEpg<T>(run: () => Promise<T>): Promise<T> {
    const task = this.epgSerial.then(run, run);
    this.epgSerial = task.then(() => undefined, () => undefined);
    return task;
  }

  async loadCachedEpg(): Promise<void> {
    return this.queueEpg(() => this.loadCachedEpgNow());
  }

  private async loadCachedEpgNow(): Promise<void> {
    if (this.d.onEpgUrls) return;
    // EPG legado (fallback quando EpgManager multi-fonte não está acoplado)
    const ps = this.packedStore();
    const epg = ps ? await ps.getStored('epg') : await this.d.blobs.get('epg');
    if (epg) await this.importEpg(epg);
  }

  async loadFromCache(s: SourceRecord): Promise<boolean> {
    this.records.set(s.id, s);
    await this.cleanParsedOrphans(s.id);
    if (s.kind === 'xtream') {
      const acc = this.account(s);
      const manifestBytes = await this.d.blobs.get(`xtream:${s.id}:manifest`);
      const manifest = manifestBytes ? JSON.parse(dec(manifestBytes)) as Record<string, string | string[]> : null;
      const complete = manifest ? null : await this.d.blobs.get(`xtream:${s.id}:complete`);
      const data: Record<string, { cats: string; items: string }> = complete
        ? JSON.parse(dec(complete)) as Record<string, { cats: string; items: string }> : {};
      if (!complete && !manifest) {
        for (const part of XTREAM_PARTS) {
          const blob = await this.d.blobs.get(`xtream:${s.id}:${part.kind}`);
          if (!blob) return false;
          data[part.kind] = JSON.parse(dec(blob)) as { cats: string; items: string };
        }
      }
      const raw = this.d.core.raw;
      if (!raw.xtream_stage_begin || !raw.xtream_stage_part || !raw.xtream_stage_validate || !raw.xtream_stage_commit)
        throw new Error('núcleo sem staging Xtream');
      raw.xtream_stage_begin(s.id);
      for (const part of XTREAM_PARTS) {
        const partKey = manifest ? manifest[part.kind] : null;
        const pageKeys = manifest ? manifest[`${part.kind}_pages`] : null;
        const blob = typeof partKey === 'string' ? await this.d.blobs.get(partKey) : null;
        if (manifest && Array.isArray(pageKeys) && raw.xtream_stage_chunk) {
          const meta = blob ? JSON.parse(dec(blob)) as { cats: string } : null;
          if (!meta) throw new Error('cache Xtream incompleto');
          if (!pageKeys.length) {
            raw.xtream_stage_chunk(acc.base, acc.user, acc.pass, part.kind, meta.cats, '[]', true);
          } else {
            for (let i = 0; i < pageKeys.length; i++) {
              const pageBlob = await this.d.blobs.get(pageKeys[i]);
              if (!pageBlob) throw new Error('cache Xtream incompleto');
              raw.xtream_stage_chunk(
                acc.base,
                acc.user,
                acc.pass,
                part.kind,
                i === 0 ? meta.cats : '[]',
                dec(pageBlob),
                i === pageKeys.length - 1,
              );
              await tick();
            }
          }
          continue;
        }
        const entry = manifest ? (blob ? JSON.parse(dec(blob)) as { cats: string; items: string } : null) : data[part.kind];
        if (!entry) throw new Error('cache Xtream incompleto');
        await this.stageXtreamPart(acc, part.kind, entry.cats, entry.items, () => undefined);
      }
      if (!raw.xtream_trust_cache) throw new Error('núcleo sem modo de cache Xtream');
      raw.xtream_trust_cache();
      raw.xtream_stage_validate();
      raw.xtream_stage_commit();
      return true;
    }
    if (await this.readParsed(s)) return true;
    recordTiming('cache.playlist.fallback', 0);
    const found = await timeAsync('cache.playlist.read', () => this.readPlaylist(s.id, s.kind === 'm3u_file'));
    if (!found) return false;
    const { key, bytes } = found;
    const ps = this.packedStore();
    if (ps && isPackedBlob(bytes)) {
      // descomprime em fluxo dentro do núcleo: o texto de 80 MB nunca existe inteiro
      const raw = this.d.core.raw;
      if (this.d.core.codec?.unpacker && raw.trust_current_m3u) {
        const unpacker = this.d.core.codec.unpacker(bytes);
        let unpacked = 0;
        let reported = 0;
        const decompress = new TimingSamples();
        const parse = new TimingSamples();
        try {
          raw.load_m3u_begin(s.id, this.baseOf(s));
          raw.trust_current_m3u();
          for (;;) {
            this.checkCancelled();
            const chunk = decompress.sample(() => unpacker.next(16 * 1024));
            if (!chunk.length) break;
            parse.sample(() => raw.load_m3u_push(chunk));
            unpacked += chunk.length;
            if (unpacked - reported >= 256 * 1024) { reported = unpacked; this.d.onBootBytes?.(unpacked, 0); }
            await tick();
          }
          decompress.flush('cache.playlist.decompress');
          parse.flush('cache.playlist.parse');
          await timeAsync('cache.playlist.index', () => this.finishCachedM3u());
        } catch (e) { raw.abort_source_staging?.(); throw e; }
        finally { unpacker.free?.(); }
      } else {
        if (!raw.load_m3u_packed_cache) throw new Error('núcleo sem modo de cache M3U');
        raw.load_m3u_packed_cache(s.id, bytes, this.baseOf(s));
      }
    } else {
      // blob antigo (sem compressão): carrega em pedaços e regrava comprimido em segundo plano
      await this.rememberHosts(s.id, bytes);
      await this.loadPlain(s.id, bytes, this.baseOf(s));
      if (ps) void this.migrate(key, bytes);
    }
    this.pendingParsed.add(s.id);
    this.loadedSources.add(s.id);
    return true;
  }

  /** Núcleo + armazenamento prontos para gravar comprimido? */
  private packedStore(): PackedBlobStore | null {
    const b = this.d.blobs;
    return isPackedStore(b) && b.hasCodec ? b : null;
  }

  /** Bytes da playlist como gravados: `playlist:` (baixada) ou `upload:` (arquivo escolhido). */
  private async readPlaylist(id: string, preferUpload = false): Promise<{ key: string; bytes: Uint8Array } | null> {
    const ps = this.packedStore();
    const generation = await this.playlistGeneration(id);
    const legacy = generation && await this.d.blobs.get(`parsed:${id}:manifest`);
    let legacyMatches = false;
    if (legacy) { try { legacyMatches = (JSON.parse(dec(legacy)) as { generation?: string }).generation === generation; } catch { /* inválido */ } }
    for (const key of generation ? [...(preferUpload ? [`upload:${id}`] : []), this.playlistKey(id, generation), ...(legacyMatches || !preferUpload ? [`playlist:${id}`] : [])] : preferUpload ? [`upload:${id}`, `playlist:${id}`] : [`playlist:${id}`, `upload:${id}`]) {
      const bytes = ps ? await ps.getStored(key) : await this.d.blobs.get(key);
      if (bytes) return { key, bytes };
    }
    return null;
  }

  /** Texto puro em blocos, preservando a geração anterior até a publicação. */
  private async finishCachedM3u(): Promise<string> {
    const raw = this.d.core.raw;
    if (!raw.load_m3u_prepare || !raw.load_m3u_commit || !raw.parsed_cache_index_begin || !raw.parsed_cache_index_step || !raw.parsed_cache_commit_indexed) return this.publishCatalog(() => raw.load_m3u_end());
    raw.load_m3u_prepare();
    return this.commitPreparedM3u();
  }

  private async commitPreparedM3u(check: () => void = () => this.checkCancelled(), waitIdle = false): Promise<string> {
    const raw = this.d.core.raw;
    if (!raw.load_m3u_commit) throw new Error('núcleo sem commit M3U');
    if (!raw.parsed_cache_index_begin || !raw.parsed_cache_index_step || !raw.parsed_cache_commit_indexed) return this.publishCatalog(() => raw.load_m3u_commit!());
    if (!raw.parsed_cache_index_begin()) return this.publishCatalog(() => raw.load_m3u_commit!());
    let done = false;
    while (!done) {
      if (waitIdle) await this.waitUntilIdle();
      check();
      const start = performance.now();
      do { done = raw.parsed_cache_index_step(32); } while (!done && (!waitIdle || !this.d.isPlaying?.()) && performance.now() - start < 8);
      if (!done) await tick();
    }
    if (waitIdle) await this.waitUntilIdle();
    check();
    const result = this.publishCatalog(() => raw.parsed_cache_commit_indexed!());
    try { await this.cleanupRetired(waitIdle); await tick(); } catch { /* catálogo já publicado */ }
    return result;
  }

  private async waitUntilIdleAfterCommit(current?: () => boolean): Promise<void> {
    while (this.d.isPlaying?.()) {
      if (current && !current()) throw new Error('geração alterada');
      await new Promise<void>(resolve => setTimeout(resolve, 250));
    }
  }

  private async cleanupRetired(waitIdle = false): Promise<void> {
    const raw = this.d.core.raw;
    if (!raw.retired_cleanup_step) return;
    let done = false;
    while (!done) {
      if (waitIdle) await this.waitUntilIdleAfterCommit();
      const start = performance.now();
      do { done = raw.retired_cleanup_step(128); } while (!done && (!waitIdle || !this.d.isPlaying?.()) && performance.now() - start < 8);
      if (!done) await tick();
    }
  }

  private async loadPlain(id: string, bytes: Uint8Array, base: string | null): Promise<string> {
    const raw = this.d.core.raw;
    if (typeof raw.load_m3u_begin !== 'function') return raw.load_m3u(id, bytes, base);
    raw.load_m3u_begin(id, base);
    if (!raw.trust_current_m3u) throw new Error('núcleo sem modo de cache M3U');
    raw.trust_current_m3u();
    try {
      for (let o = 0; o < bytes.length; o += 16 * 1024) {
        this.checkCancelled();
        raw.load_m3u_push(bytes.subarray(o, o + 16 * 1024));
        if (o % (256 * 1024) === 0 || o + 16 * 1024 >= bytes.length) this.d.onBootBytes?.(Math.min(o + 16 * 1024, bytes.length), bytes.length);
        await tick();
      }
      return await this.finishCachedM3u();
    } catch (e) { raw.abort_source_staging?.(); throw e; }
  }

  /** Regrava um blob antigo comprimido (só se ninguém gravou a mesma chave nesse meio-tempo). */
  private async migrate(key: string, plain: Uint8Array): Promise<void> {
    const ps = this.packedStore();
    const codec = this.d.core.codec;
    if (!ps || !codec) return;
    const backoffKey = 'blob_quota_backoff:' + key;
    if (this.d.store.load<number>(backoffKey, 0) > this.d.nowSec()) return;
    const gen = this.gen.get(key) ?? 0;
    try {
      await tick();
      const packed = await packBytes(codec, plain);
      if ((this.gen.get(key) ?? 0) === gen) { await ps.putStored(key, packed); this.d.store.save(backoffKey, 0); }
    } catch (error) {
      if ((error as { name?: string } | null)?.name === 'QuotaExceededError') this.d.store.save(backoffKey, this.d.nowSec() + 24 * 3600);
      /* continua com o blob antigo */
    }
  }

  private touch(key: string): void {
    this.gen.set(key, (this.gen.get(key) ?? 0) + 1);
  }

  /** Guarda os hosts dos streams da playlist (o servidor alternativo é escolhido pelo host do item). */
  private async rememberHosts(sourceId: string, bytes: Uint8Array): Promise<void> {
    if (bytes.length === 0) return;
    const hosts: string[] = [];
    const decoder = new TextDecoder('utf-8');
    const end = Math.min(bytes.length, 262144);
    let carry = '';
    for (let offset = 0; offset < end && hosts.length < 8; offset += 16384) {
      const last = Math.min(offset + 16384, end);
      carry += decoder.decode(bytes.subarray(offset, last), { stream: last < end });
      const cut = last === end ? carry.length : carry.lastIndexOf('\n') + 1;
      if (cut) {
        for (const host of playlistHosts(carry.slice(0, cut))) {
          if (!hosts.includes(host)) hosts.push(host);
          if (hosts.length === 8) break;
        }
        carry = carry.slice(cut);
      }
      if (last < end && hosts.length < 8) await tick();
    }
    const p = this.prefs();
    const cur = p.srcHosts?.[sourceId];
    if (cur && cur.join() === hosts.join()) return;
    this.d.store.save('prefs', { ...DEFAULT_PREFS, ...p, srcHosts: { ...(p.srcHosts ?? {}), [sourceId]: hosts } });
  }

  /** Servidor alternativo da fonte (preferências da casca; o núcleo não conhece este campo). */
  private alt(s: SourceRecord): string | undefined {
    return this.altBypass.has(s.id) ? undefined : this.prefs().altServers?.[s.id];
  }

  private baseOf(s: SourceRecord): string | null {
    return /^https?:\/\//i.test(s.url) ? applyAltServer(s.url, this.alt(s)) : null;
  }

  private passwordOf(s: SourceRecord): string {
    return s.secret_ref ? (this.secrets()[s.secret_ref] ?? '') : '';
  }

  private account(s: SourceRecord, pass = this.passwordOf(s)): { base: string; user: string; pass: string } {
    return { base: applyAltServer(s.url.replace(/\/+$/, ''), this.alt(s)), user: s.username ?? '', pass };
  }

  /** Guarda bytes de um arquivo escolhido pelo usuário (M3U local) como se fosse a playlist. */
  async storeUpload(sourceId: string, bytes: Uint8Array): Promise<void> {
    await this.cancelParsedWrite(sourceId);
    await this.advancePlaylistGeneration(sourceId);
    this.touch(`upload:${sourceId}`);
    await this.d.blobs.put(`upload:${sourceId}`, bytes);
  }

  /** O Worker prepara e persiste a geração; esta instância só a adota após o manifesto completo. */
  private async refreshInWorker(source: SourceRecord, manual: boolean, checkCurrent: () => void, download: ListDownload): Promise<{ live: number; vod: number; series: number } | null> {
    if (!this.d.backgroundCore || source.kind !== 'm3u_url') return null;
    this.backgroundPreparing.add(source.id);
    let release!: () => void;
    download.released = new Promise<void>(resolve => { release = resolve; });
    try { return await this.prepareInWorker(source, manual, checkCurrent, download); }
    finally { download.worker = undefined; download.released = undefined; this.backgroundPreparing.delete(source.id); release(); }
  }

  private async prepareInWorker(source: SourceRecord, manual: boolean, checkCurrent: () => void, download: ListDownload = newDownload(source.id)): Promise<{ live: number; vod: number; series: number } | null> {
    await this.waitUntilIdle(undefined, download);
    const pendingWrite = this.pendingParsed.delete(source.id);
    await this.parsedWrites.get(source.id);
    checkCurrent();
    const cancel = new AbortController();
    let deferred = false;
    const interrupt = () => { deferred = true; cancel.abort(); };
    download.stop.signal.addEventListener('abort', interrupt, { once: true });
    if (download.stop.signal.aborted) interrupt();
    const pauseDuringInit = () => { if (!manual && this.d.refreshControl?.().paused) cancel.abort(); };
    pauseDuringInit();
    const initTimer = !manual && this.d.refreshControl ? setInterval(pauseDuringInit, 200) : undefined;
    let worker: WorkerRpc | null;
    try {
      worker = await timeAsync('worker.initialize', () => openExclusiveWorker([{ diagnostics: timingsEnabled(), forceLegacy: this.d.backgroundTestLegacy === true }], 60_000, cancel.signal));
    } catch (error) {
      if (pendingWrite) this.pendingParsed.add(source.id);
      if (cancel.signal.aborted) throw new Error('maintenance_deferred');
      throw error;
    } finally { if (initTimer !== undefined) clearInterval(initTimer); }
    if (!worker) { if (pendingWrite) this.pendingParsed.add(source.id); recordTiming('worker.fallback', 0); return null; }
    download.worker = worker;
    this.backgroundWorkers.set(source.id, worker);
    this.backgroundCancels.set(source.id, cancel);
    let earlyPublished = false;
    const updateControl = () => {
      const control = this.d.refreshControl?.();
      if (!control) return;
      if (earlyPublished) worker.setRefreshControl(control.paused || !!this.d.isPlaying?.());
      else if (!manual) {
        if (control.paused) { deferred = true; cancel.abort(); }
        else worker.setRefreshControl(false);
      }
    };
    const controlTimer = this.d.refreshControl ? setInterval(updateControl, 200) : undefined;
    updateControl();
    const baseline = this.d.core.raw.parsed_cache_epoch?.();
    const initialSnapshot = this.d.core.snapshot();
    const initialCounts = initialSnapshot.counts;
    const mayPublishEarly = initialSnapshot.sources.length === 1 && initialCounts.live === 0 && initialCounts.vod === 0 && initialCounts.series === 0;
    let earlyAdoption: Promise<boolean> | null = null;
    let resolveEpisodes: (() => void) | undefined;
    let rejectEpisodes: ((error: unknown) => void) | undefined;
    let episodeWait: Promise<void> | undefined;
    worker.onCatalogPrepared(prepared => {
      if (!mayPublishEarly || earlyAdoption || cancel.signal.aborted) return;
      episodeWait = new Promise<void>((resolve, reject) => { resolveEpisodes = resolve; rejectEpisodes = reject; });
      void episodeWait.catch(() => undefined);
      this.earlyEpisodeWait.set(source.id, episodeWait);
      earlyAdoption = (async () => {
        checkCurrent();
        if (baseline !== undefined && this.d.core.raw.parsed_cache_epoch?.() !== baseline) return false;
        const accepted = await timeAsync('worker.publish_early', () => this.readParsed(source, prepared, baseline, cancel.signal));
        if (accepted) {
          earlyPublished = true;
          const manifest = JSON.parse(prepared.manifest) as { counts: { live: number } };
          this.d.core.dispatch({ type: 'playlist_parsed', source_id: source.id, channels: manifest.counts.live, warnings: 0 });
          this.d.onDetailsReady?.();
        }
        return accepted;
      })().catch(() => false);
    });
    try {
      const rejected = this.d.store.load<Record<string, string>>('source_shrink_rejected', {});
      worker.confirmShrink(async (oldCount, newCount) => {
        checkCurrent();
        const signature = `${oldCount}:${newCount}`;
        if ((!manual && rejected[source.id] === signature) || !this.d.confirmShrink) return false;
        const allowed = await this.d.confirmShrink(source, oldCount, newCount);
        checkCurrent();
        if (allowed) delete rejected[source.id]; else rejected[source.id] = signature;
        this.d.store.save('source_shrink_rejected', rejected);
        return allowed;
      });
      worker.subscribeProgress(event => {
        // parse: the part arrived and only local work is left, until another download starts
        if (event.stage === 'parse') download.done = true;
        else if (event.stage === 'download') download.done = false;
        if (event.stage === 'download' || event.stage === 'parse') this.status({ phase: event.stage, sourceId: source.id, message: source.name, ...(event.percent > 0 ? { loaded: event.percent, total: 100 } : event.percent < 0 ? { loaded: -event.percent } : {}) });
      });
      try {
        const restored = await timeAsync('worker.restore', () => worker.call<{ counts: { live: number; vod: number; series: number } }>('restore', [{
          sources: this.d.store.load<SourceRecord[]>('sources', [source]),
          settings: this.d.store.load<unknown>('settings', null),
          user: this.d.core.raw.user_json(), prefs: this.prefs(), secrets: this.secrets(), rejected,
          http: this.d.store.load('source_http', {}), backgroundRefresh: true, homeIds: this.d.homeIds?.() ?? [],
        }], { signal: cancel.signal, waitForCancel: true }));
        const current = this.d.core.snapshot().counts;
        if ((['live', 'vod', 'series'] as const).some(kind => restored.counts[kind] !== current[kind])) {
          if (pendingWrite) this.pendingParsed.add(source.id);
          recordTiming('worker.restore_fallback', 0);
          return null;
        }
      } catch {
        checkCurrent();
        if (pendingWrite) this.pendingParsed.add(source.id);
        if (deferred) throw new Error('maintenance_deferred');
        recordTiming('worker.restore_fallback', 0);
        return null; // não houve download nem publicação pelo Worker
      }
      checkCurrent();
      updateControl();
      const output = await timeAsync('worker.refresh', () => worker.call<{
        result: { live: number; vod: number; series: number };
        diff: SourceDiffCounts | null;
        metadata: { warnings: number; epg_urls: string[]; provider_epg_url?: string | null } | null;
        news: NewsBatch[]; hosts?: string[]; unchanged?: boolean; http?: Record<string, SourceHttpState>;
      }>('refresh', [source, manual, mayPublishEarly], { signal: cancel.signal, waitForCancel: true }));
      download.done = true;
      checkCurrent();
      if (earlyAdoption) await earlyAdoption;
      if (!earlyPublished && baseline !== undefined && this.d.core.raw.parsed_cache_epoch?.() !== baseline) throw new Error('catálogo alterado durante atualização');
      if (output.unchanged) {
        if (pendingWrite) this.pendingParsed.add(source.id);
        if (output.http?.[source.id]) this.saveHttpState(source.id, output.http[source.id]);
        this.unchangedSources.add(source.id);
        this.status({ phase: 'done', sourceId: source.id, message: `${output.result.live}/${output.result.vod}/${output.result.series}` });
        return output.result;
      }
      if (!output.metadata || !output.diff || !Array.isArray(output.news)) throw new Error('cache_adocao_falhou');
      // O ponteiro só muda após a gravação completa; a publicação provisória não o altera.
      this.backgroundWorkers.delete(source.id);
      worker.close();
      if (earlyPublished) {
        const generation = await this.playlistGeneration(source.id);
        const bytes = await this.readManifest(source.id, generation);
        if (!bytes) throw new Error('cache_adocao_falhou');
        const manifest = JSON.parse(dec(bytes)) as { generation?: string; template?: string; counts?: { episodes?: number }; parts?: { key: string; kind: string }[] };
        const episode = manifest.parts?.find(part => part.kind === 'episodes');
        const old = this.lazyEpisodes.get(source.id);
        if (!old || manifest.generation !== generation || manifest.parts?.[0]?.key !== old.anchor || !episode || typeof manifest.template !== 'string' || !Number.isSafeInteger(manifest.counts?.episodes)) throw new Error('cache_adocao_falhou');
        this.lazyEpisodes.set(source.id, { ...old, part: episode.key, template: manifest.template, count: manifest.counts!.episodes!, playlistGeneration: generation });
        resolveEpisodes?.();
        if (this.earlyEpisodeWait.get(source.id) === episodeWait) this.earlyEpisodeWait.delete(source.id);
      } else {
        await this.waitUntilIdle();
        let adopted = false;
        try { adopted = await timeAsync('worker.publish_catalog', () => this.readParsed(source)); }
        catch { throw new Error('cache_adocao_falhou'); }
        if (!adopted) throw new Error('cache_adocao_falhou');
        resolveEpisodes?.();
        if (this.earlyEpisodeWait.get(source.id) === episodeWait) this.earlyEpisodeWait.delete(source.id);
      }
      // A preparação terminou: agora é seguro remover os índices de gerações antigas.
      this.backgroundPreparing.delete(source.id);
      try { await this.cleanParsedOrphans(source.id); } catch { /* limpeza posterior */ }
      this.pendingParsed.delete(source.id);
      this.loadedSources.add(source.id);
      this.prefetchHomeEpisodes();
      if (output.http?.[source.id]) this.saveHttpState(source.id, output.http[source.id]);
      this.touch(`playlist:${source.id}`);
      const metadata = output.metadata;
      const publishStart = performance.now();
      if (output.hosts) {
        const prefs = this.prefs();
        this.d.store.save('prefs', { ...prefs, srcHosts: { ...(prefs.srcHosts ?? {}), [source.id]: output.hosts } });
      }
      this.d.core.dispatch({ type: 'playlist_parsed', source_id: source.id, channels: output.result.live, warnings: metadata.warnings });
      this.rememberEpgUrls(metadata.epg_urls, source.id);
      if (!metadata.epg_urls.length && metadata.provider_epg_url) this.d.onProviderEpgUrl?.(metadata.provider_epg_url, source.id);
      this.publishNews(source.id, output.news.flatMap(batch => batch.keys));
      recordTiming('update.publish', performance.now() - publishStart);
      this.status({ phase: 'done', sourceId: source.id, message: `${output.result.live}/${output.result.vod}/${output.result.series}`, ...(output.diff ? { diff: output.diff } : {}) });
      if (!this.d.onEpgUrls) void this.autoEpg().catch(() => {}); // a falha já vai para o estado da atualização
      return output.result;
    } catch (error) {
      cancel.abort();
      if (earlyAdoption) await earlyAdoption;
      if (earlyPublished && this.d.sourceExists?.(source.id) !== false && !this.superseded(download)) {
        this.earlyRecoveryNeeded.add(source.id);
        const recovery = this.retryEarlyCatalog(source);
        void recovery.then(() => resolveEpisodes?.(), retryError => rejectEpisodes?.(retryError));
        void episodeWait?.then(() => {
          if (this.earlyEpisodeWait.get(source.id) === episodeWait) this.earlyEpisodeWait.delete(source.id);
        }, () => {
          if (this.earlyEpisodeWait.get(source.id) === episodeWait) this.earlyEpisodeWait.delete(source.id);
        });
      } else {
        rejectEpisodes?.(error);
        if (this.earlyEpisodeWait.get(source.id) === episodeWait) this.earlyEpisodeWait.delete(source.id);
      }
      checkCurrent();
      if (deferred) { if (pendingWrite) this.pendingParsed.add(source.id); throw new Error('maintenance_deferred'); }
      throw error;
    } finally {
      if (controlTimer !== undefined) clearInterval(controlTimer);
      if (this.backgroundWorkers.get(source.id) === worker) this.backgroundWorkers.delete(source.id);
      if (this.backgroundCancels.get(source.id) === cancel) this.backgroundCancels.delete(source.id);
      worker.close();
    }
  }

  /** Executa o casamento no núcleo isolado e publica somente páginas pequenas. */
  async runRatingsInWorker(plan: ImdbPlan, meta: ImdbMeta, parent: AbortSignal, onProgress: (fraction: number) => void, automatic: boolean): Promise<{ meta: ImdbMeta; unchanged: boolean }> {
    if (this.dailyRatings) throw new Error('notas já em atualização');
    const task = this.performRatingsInWorker(plan, meta, parent, onProgress, automatic);
    const barrier = task.then(result => result.meta, () => null);
    this.dailyRatings = barrier;
    try { return await task; } finally { if (this.dailyRatings === barrier) this.dailyRatings = null; }
  }

  private async performRatingsInWorker(plan: ImdbPlan, meta: ImdbMeta, parent: AbortSignal, onProgress: (fraction: number) => void, automatic: boolean): Promise<{ meta: ImdbMeta; unchanged: boolean }> {
    const raw = this.d.core.raw;
    if (!this.d.backgroundCore || !raw.imdb_state_counts || !raw.imdb_apply_records) throw new Error('Worker de notas indisponível');
    const initial = JSON.parse(raw.imdb_state_counts()) as { revision: number };
    const worker = await timeAsync('worker.ratings.initialize', () => openExclusiveWorker([{ diagnostics: timingsEnabled(), forceLegacy: this.d.backgroundTestLegacy === true }], 60_000, parent));
    if (!worker) throw new Error('Worker de notas indisponível');
    const cancel = new AbortController();
    const abort = () => cancel.abort();
    if (parent.aborted) cancel.abort(); else parent.addEventListener('abort', abort);
    const unsubscribe = worker.subscribeProgress(event => { if (event.stage === 'imdb') onProgress(event.percent / 100); });
    const updateControl = () => {
      const control = this.d.refreshControl?.();
      if (control) {
        if (control.paused) cancel.abort();
        else worker.setRefreshControl(false);
      }
    };
    const controlTimer = this.d.refreshControl ? setInterval(updateControl, 200) : undefined;
    updateControl();
    try {
      await worker.call('restore', [{
        sources: this.d.store.load<SourceRecord[]>('sources', []),
        settings: this.d.store.load<unknown>('settings', null), user: raw.user_json(),
        prefs: this.prefs(), secrets: this.secrets(), http: this.d.store.load('source_http', {}),
      }], { signal: cancel.signal, waitForCancel: true });
      updateControl();
      const result = await timeAsync('worker.ratings.run', () => worker.call<{ meta: ImdbMeta; unchanged: boolean }>('ratings', [meta, plan, this.prefs().imdbDir ?? '', this.d.net.dev, automatic], { signal: cancel.signal, waitForCancel: true }));
      if (result.unchanged) return result;
      if ((JSON.parse(raw.imdb_state_counts()) as { revision: number }).revision !== initial.revision) throw new Error('notas alteradas durante a manutenção');
      if (plan.redo) raw.imdb_clear();
      let offset = 0, more = true, revision = (JSON.parse(raw.imdb_state_counts()) as { revision: number }).revision;
      const samples = new TimingSamples();
      try {
        while (more) {
          if (cancel.signal.aborted) throw new DOMException('Cancelado', 'AbortError');
          if ((JSON.parse(raw.imdb_state_counts()) as { revision: number }).revision !== revision) throw new Error('notas alteradas durante a manutenção');
          const page = await worker.call<{ records: unknown[]; seen: unknown[]; next: number; more: boolean }>('ratingsPage', [offset], { signal: cancel.signal, waitForCancel: true });
          if (cancel.signal.aborted) throw new DOMException('Cancelado', 'AbortError');
          if ((JSON.parse(raw.imdb_state_counts()) as { revision: number }).revision !== revision) throw new Error('notas alteradas durante a manutenção');
          if (page.records.length || page.seen.length) {
            const json = JSON.stringify({ records: page.records, seen: page.seen });
            samples.sample(() => raw.imdb_apply_records!(json));
            revision = (JSON.parse(raw.imdb_state_counts()) as { revision: number }).revision;
          }
          offset = page.next; more = page.more;
          await tick();
        }
      } finally { samples.flush('background.imdb.apply_records'); }
      return result;
    } finally {
      parent.removeEventListener('abort', abort);
      unsubscribe();
      if (controlTimer !== undefined) clearInterval(controlTimer);
      worker.close();
    }
  }

  /** Baixa/lê a fonte, atualiza o núcleo e (se houver) o EPG. */
  async refresh(source: SourceRecord, manual = true): Promise<{ live: number; vod: number; series: number }> {
    return this.counted(async () => {
      // Antes de qualquer espera: uma edição daqui em diante interrompe esta tentativa, e a senha é a do registro.
      const download = newDownload(source.id, this.revisions.get(source.id) ?? 0);
      download.pass = this.passwordOf(source);
      // A file chosen by the user is read from storage: there is no connection to stop.
      download.done = source.kind === 'm3u_file';
      this.downloads.add(download);
      try {
        await this.rememberIdentities(download);
        return await this.refreshWithFallback(source, manual, download);
      } catch (e) {
        if (this.superseded(download)) throw new Error('source_changed');
        throw e;
      } finally {
        this.downloads.delete(download);
        // filmes e canais seguem mesmo que o resto da atualização falhe; episódios, depois, sem segurar quem chamou
        this.deliverRebound();
        void this.followReboundIds().catch(() => undefined);
      }
    });
  }

  private pushTrackedIds(): void {
    this.d.core.raw.set_tracked_ids?.(JSON.stringify(this.d.trackedIds?.() ?? []));
  }

  /** Antes de baixar: anota quem é cada item com histórico, para religar mesmo que o app feche no meio. */
  private async rememberIdentities(download: ListDownload): Promise<void> {
    const raw = this.d.core.raw;
    this.pushTrackedIds();
    await this.loadSeries(raw.history_series?.() ?? '[]', download);
    if (this.superseded(download)) throw new Error('source_changed');
    if (raw.remember_identities?.()) this.d.saveUser?.();
  }

  /** Episódios guardados neste aparelho (M3U não consulta o provedor), e só com a TV sem vídeo nem gravação. */
  private async loadSeries(json: string, download?: ListDownload): Promise<void> {
    for (const series of JSON.parse(json) as string[]) {
      await this.waitUntilIdle(undefined, download);
      // o que não carregar agora é religado quando a série for aberta
      try { await this.ensureSeriesInfo(series, undefined, true); } catch { /* sem os episódios agora */ }
    }
  }

  private deliverRebound(): void {
    const map = JSON.parse(this.d.core.raw.take_rebound_ids?.() || '{}') as Record<string, string>;
    if (Object.keys(map).length) this.d.onRebound?.(map);
  }

  /** Publica um catálogo: o que a casca guarda vai junto antes, e os ids trocados voltam em seguida. */
  private publishCatalog<T>(commit: () => T): T {
    this.pushTrackedIds();
    const result = commit();
    this.deliverRebound();
    return result;
  }

  /** Depois da troca do catálogo: carrega só as séries com episódio a religar e entrega os ids trocados. */
  private async followReboundIds(): Promise<void> {
    this.deliverRebound();
    await this.loadSeries(this.d.core.raw.pending_episode_series?.() ?? '[]');
    this.deliverRebound();
  }

  /** Fontes cujo servidor alternativo foi ignorado nesta tentativa (cai para o principal, em sequência). */
  private altBypass = new Set<string>();

  /** Tenta o alternativo; se falhar (e não foi cancelamento/remoção), tenta o principal depois, nunca em paralelo. */
  private async refreshWithFallback(source: SourceRecord, manual: boolean, download: ListDownload): Promise<{ live: number; vod: number; series: number }> {
    try { return await this.refreshCatalog(source, manual, download); }
    catch (e) {
      if (this.superseded(download)) throw new Error('source_changed');
      const stop = this.d.isCancelled?.() || (e instanceof Error && (e.message === 'source_removed' || e.message === 'maintenance_deferred' || e.name === 'AbortError'));
      if (stop || !this.alt(source) || this.altBypass.has(source.id)) throw e;
      this.altBypass.add(source.id);
      // The first server may have delivered its whole answer: this attempt connects again.
      download.done = false;
      try { return await this.refreshCatalog(source, manual, download); }
      finally { this.altBypass.delete(source.id); }
    }
  }

  private async refreshCatalog(source: SourceRecord, manual: boolean, download: ListDownload): Promise<{ live: number; vod: number; series: number }> {
    if (this.cacheLoading) await this.cacheLoading;
    if (this.dailyRatings) await this.dailyRatings;
    const generation = this.removed.get(source.id) ?? 0;
    const checkCurrent = () => {
      this.checkCancelled();
      if ((this.removed.get(source.id) ?? 0) !== generation || this.d.sourceExists?.(source.id) === false) throw new Error('source_removed');
      if (this.superseded(download)) throw new Error('source_changed');
    };
    checkCurrent();
    this.records.set(source.id, source);
    this.unchangedSources.delete(source.id);
    const ua = source.user_agent || this.prefs().userAgent || undefined;
    const id = source.id;
    let pendingNews: string[] = [];
    let provisionalGeneration = '';
    let committed = false;
    const refreshStart = performance.now();
    recordTiming('update.total.start', 0);
    const pushes = new TimingSamples();
    const compression = new TimingSamples();
    let networkWait = 0;
    try {
      if (source.kind === 'xtream') return await this.refreshXtream(source, ua, manual, checkCurrent, download);

      const backgroundResult = await this.refreshInWorker(source, manual, checkCurrent, download);
      if (backgroundResult) return backgroundResult;
      this.status({ phase: 'download', sourceId: id, message: source.name });
      const engine = this.d.core.raw;
      if (!engine.load_m3u_prepare || !engine.load_m3u_commit) throw new Error('núcleo sem staging M3U');
      const ps = this.packedStore();
      const existing = source.kind === 'm3u_url' ? this.httpState(id) : undefined;
      const activeGeneration = this.stagedGeneration?.id === id ? this.stagedGeneration : null;
      this.stagedGeneration = null;
      const existingGeneration = await this.playlistGeneration(id);
      this.stagedGeneration = activeGeneration;
      const valid = this.loadedSources.has(id) && existing?.signature === this.parsedSignature(source) && !!(await this.readManifest(id, existingGeneration)) ? existing : undefined;
      const headers: Record<string, string> = {};
      if (valid?.etag) headers['If-None-Match'] = valid.etag;
      if (valid?.modified) headers['If-Modified-Since'] = valid.modified;
      let status = 0, etag = '', modified = '';
      const response = (r: import('./net').ResponseLike) => {
        status = r.status; etag = r.headers.get('etag') ?? ''; modified = r.headers.get('last-modified') ?? '';
      };
      const fingerprint = new SourceFingerprint();
      const unchanged = () => {
        if (!valid) throw new Error('resposta condicional sem cache');
        this.unchangedSources.add(id);
        this.saveHttpState(id, { ...valid, etag: etag || valid.etag, modified: modified || valid.modified });
        this.status({ phase: 'done', sourceId: id, message: `${valid.counts.live}/${valid.counts.vod}/${valid.counts.series}` });
        return valid.counts;
      };
      let raw: string;
      let diff: SourceDiffCounts;
      let newsKeys: string[];
      const slice = this.d.offThread ? 16 * 1024 : 4 * 1024;
      const begin = () => {
        if (!this.d.offThread && engine.load_m3u_begin_bounded) engine.load_m3u_begin_bounded(id, this.baseOf(source), slice);
        else engine.load_m3u_begin(id, this.baseOf(source));
      };
      const idle = () => this.waitUntilIdle(undefined, download);
      const signal = this.d.cancelSignal?.() ?? download.stop.signal;
      const reserve = async () => {
        if (this.d.offThread || !engine.load_m3u_reserve_begin || !engine.load_m3u_reserve_step) return;
        engine.load_m3u_reserve_begin();
        let done = false;
        while (!done) {
          await idle();
          checkCurrent();
          done = engine.load_m3u_reserve_step(256);
          if (!done) await tick();
        }
      };
      if (ps && this.d.core.codec && source.kind !== 'm3u_file') {
        // Rede, compactação e análise avançam juntas em fatias; nenhum catálogo é publicado ainda.
        const packer = new StreamPacker(this.d.core.codec);
        let finished = false;
        let begun = false;
        const deferredParse = !!this.d.core.codec.unpacker;
        let packed: Uint8Array | undefined;
        const head = new Uint8Array(262144);
        let hn = 0;
        try {
          await idle();
          await timeAsync('update.download_and_parse', () => this.d.net.fetchStream(applyAltServer(source.url, this.alt(source)), {
            timeoutMs: 60_000, signal, userAgent: ua, headers, onResponse: response, allowNotModified: !!valid,
            maxBytes: MAX_DECODED_M3U,
            beforeRead: this.d.beforeNetworkRead,
            onNetworkWait: timingsEnabled() ? ms => { networkWait += ms; } : undefined,
            onProgress: (loaded, total) => this.status({ phase: 'download', sourceId: id, message: source.name, loaded, total }),
          }, async (chunk) => {
            if (!deferredParse && !begun) {
              begin(); begun = true;
              await timeAsync('update.reserve', reserve);
            }
            const n = Math.min(head.length - hn, chunk.length);
            if (n > 0) { head.set(chunk.subarray(0, n), hn); hn += n; }
            for (let offset = 0; offset < chunk.length; offset += slice) {
              await idle();
              checkCurrent();
              const part = chunk.subarray(offset, offset + slice);
              fingerprint.push(part);
              if (!deferredParse) pushes.sample(() => engine.load_m3u_push(part));
              compression.sample(() => packer.push(part));
              await tick();
            }
          }));
          download.done = true;
          if (valid && (status === 304 || fingerprint.value() === valid.fingerprint)) {
            packer.abort(); finished = true; engine.abort_source_staging?.();
            return unchanged();
          }
          this.status({ phase: 'parse', sourceId: id, message: source.name });
          await this.waitUntilIdle();
          checkCurrent();
          if (deferredParse) {
            packed = await timeAsync('update.packer_finish', () => packer.finishAsync());
            finished = true;
          }
          if (!begun) { begin(); begun = true; await timeAsync('update.reserve', reserve); }
          if (packed && this.d.core.codec.unpacker) {
            const unpacker = this.d.core.codec.unpacker(packed);
            try {
              for (;;) {
                await this.waitUntilIdle(); checkCurrent();
                const part = unpacker.next(slice);
                if (!part.length) break;
                pushes.sample(() => engine.load_m3u_push(part));
                await tick();
              }
            } finally { unpacker.free?.(); }
          }
          await timeAsync('update.prepare', () => this.prepareWithConfirmation(source, manual, () => engine.load_m3u_prepare?.(), engine.accept_m3u_shrink?.bind(engine)));
          diff = await timeAsync('update.diff', () => this.diffStaging(checkCurrent));
          newsKeys = await timeAsync('update.news', () => this.prepareNews(id, diff, checkCurrent));
          pendingNews = newsKeys;
          if (!packed) { packed = await timeAsync('update.packer_finish', () => packer.finishAsync()); finished = true; }
          checkCurrent();
          await timeAsync('update.invalidate_parsed', () => this.invalidateParsed(id, false, true));
          provisionalGeneration = this.stagedGeneration?.id === id ? this.stagedGeneration.generation : `${Date.now()}-${Math.random().toString(36).slice(2)}`;
          checkCurrent();
          await timeAsync('update.put_stored', () => ps.putStored(this.playlistKey(id, provisionalGeneration), packed!, this.d.cancelSignal?.()));
          this.touch(`playlist:${id}`);
          await this.waitUntilIdle();
          checkCurrent();
          raw = await timeAsync('update.commit', () => this.commitPreparedM3u(checkCurrent, true));
          committed = true;
          try { await this.rememberHosts(id, head.subarray(0, hn)); } catch { /* catálogo já publicado */ }
        } catch (err) {
          if (!finished) packer.abort();
          throw err;
        }
      } else {
        let bytes: Uint8Array;
        let fromUpload = false;
        if (source.kind === 'm3u_file') {
          const up = await this.d.blobs.get(`upload:${id}`);
          fromUpload = !!up;
          bytes = up ?? await this.d.net.fetchBytes(this.d.net.devFileUrl(source.url), { timeoutMs: 120_000 });
        } else {
          await idle();
          bytes = await timeAsync('update.download', () => this.d.net.fetchBytes(applyAltServer(source.url, this.alt(source)), {
            timeoutMs: 60_000, signal, userAgent: ua, headers, onResponse: response, allowNotModified: !!valid,
            maxBytes: MAX_DECODED_M3U,
            onProgress: (loaded, total) => this.status({ phase: 'download', sourceId: id, message: source.name, loaded, total }),
          }));
        }
        download.done = true;
        if (source.kind === 'm3u_url') {
          for (let offset = 0; offset < bytes.length; offset += slice) {
            fingerprint.push(bytes.subarray(offset, offset + slice));
            await tick();
          }
          if (valid && (status === 304 || fingerprint.value() === valid.fingerprint)) return unchanged();
        }
        this.status({ phase: 'parse', sourceId: id, message: source.name });
        await this.waitUntilIdle();
        begin();
        await timeAsync('update.reserve', reserve);
        for (let offset = 0; offset < bytes.length; offset += slice) {
          await this.waitUntilIdle();
          checkCurrent();
          pushes.sample(() => engine.load_m3u_push(bytes.subarray(offset, offset + slice)));
          await tick();
        }
        await this.waitUntilIdle();
        checkCurrent();
        await timeAsync('update.prepare', () => this.prepareWithConfirmation(source, manual, () => engine.load_m3u_prepare?.(), engine.accept_m3u_shrink?.bind(engine)));
        diff = await timeAsync('update.diff', () => this.diffStaging(checkCurrent));
        newsKeys = await timeAsync('update.news', () => this.prepareNews(id, diff, checkCurrent));
        pendingNews = newsKeys;
        checkCurrent();
        await timeAsync('update.invalidate_parsed', () => this.invalidateParsed(id, false, true));
        provisionalGeneration = this.stagedGeneration?.id === id ? this.stagedGeneration.generation : `${Date.now()}-${Math.random().toString(36).slice(2)}`;
        checkCurrent();
        if (!fromUpload) await timeAsync('update.put_stored', () => this.d.blobs.put(this.playlistKey(id, provisionalGeneration), bytes, this.d.cancelSignal?.()));
        await this.waitUntilIdle();
        checkCurrent();
        raw = await timeAsync('update.commit', () => this.commitPreparedM3u(checkCurrent, true));
        committed = true;
        if (fromUpload) void this.d.blobs.delete(`playlist:${id}`);
        try { await this.rememberHosts(id, bytes); } catch { /* catálogo já publicado */ }
      }
      const res = JSON.parse(raw) as {
        live: number;
        vod: number;
        series?: number;
        warnings: number;
        epg_urls: string[];
        provider_epg_url?: string | null;
      };
      if (provisionalGeneration && !this.stagedGeneration) {
        await this.d.blobs.put(`parsed-generation:${id}`, enc(provisionalGeneration));
        this.lazyEpisodes.delete(id);
        this.episodeIndexes.delete(id);
      }
      if (source.kind === 'm3u_url') this.saveHttpState(id, {
        signature: this.parsedSignature(source), etag, modified, fingerprint: fingerprint.value(),
        counts: { live: res.live, vod: res.vod, series: res.series ?? 0 },
      });
      this.loadedSources.add(id);
      this.d.onM3uResult?.({ warnings: res.warnings, epg_urls: res.epg_urls, provider_epg_url: res.provider_epg_url });
      const publishStart = performance.now();
      this.d.core.dispatch({ type: 'playlist_parsed', source_id: id, channels: res.live, warnings: res.warnings });
      this.rememberEpgUrls(res.epg_urls, id);
      if (!res.epg_urls.length && res.provider_epg_url) this.d.onProviderEpgUrl?.(res.provider_epg_url, id);
      this.publishNews(id, newsKeys);
      recordTiming('update.publish', performance.now() - publishStart);
      pendingNews = [];
      try { await this.clearDiff(true); } catch { /* catálogo já publicado */ }
      this.status({ phase: 'done', sourceId: id, message: `${res.live}/${res.vod}/${res.series ?? 0}`, diff });
      void this.queueParsedWrite(source, true);
      if (!this.d.onEpgUrls) void this.autoEpg().catch(() => {}); // a falha já vai para o estado da atualização
      return { live: res.live, vod: res.vod, series: res.series ?? 0 };
    } catch (e) {
      if (!committed && provisionalGeneration && !this.stagedGeneration) {
        try { await this.d.blobs.delete(this.playlistKey(id, provisionalGeneration)); } catch { /* limpeza posterior */ }
      }
      for (const key of pendingNews) void this.d.blobs.delete(key);
      this.d.core.raw.abort_source_staging?.();
      // Edited meanwhile: not a failure either, the new record is fetched next.
      if (this.superseded(download)) {
        this.status({ phase: 'idle', sourceId: id, message: source.name });
        throw new Error('source_changed');
      }
      // Stopped for a video: nothing failed, the whole update runs again later.
      const interrupted = !(e instanceof Error && e.message === 'source_removed')
        && ((download.stop.signal.aborted && !download.done) || (e instanceof Error && e.message === 'maintenance_deferred'));
      if (interrupted) {
        this.status({ phase: 'idle', sourceId: id, message: source.name });
        throw new Error('maintenance_deferred');
      }
      if (!this.d.isCancelled?.() && !(e instanceof Error && e.message === 'source_removed')) await this.waitUntilIdle();
      if (e instanceof Error && e.message === 'source_removed') {
        void this.d.blobs.delete(`playlist:${id}`);
        throw e;
      }
      this.status({ phase: 'error', sourceId: id, message: e instanceof Error ? e.message : String(e) });
      throw e;
    } finally { pushes.flush('update.push_parse'); compression.flush('update.packer_push'); if (networkWait) recordTiming('update.download_wait', networkWait); recordTiming('update.total', performance.now() - refreshStart); }
  }

  /** Aguarda o manifesto completo antes de outra instância adotar a geração. */
  async waitForParsed(sourceId: string): Promise<boolean> {
    const write = this.parsedWrites.get(sourceId);
    if (write ? !await write : this.parsedWriteSucceeded.get(sourceId) === false) return false;
    return !!(await this.d.blobs.get(this.manifestKey(sourceId, await this.playlistGeneration(sourceId))));
  }

  private async stageXtreamPart(acc: { base: string; user: string; pass: string }, kind: string, cats: string, items: string, checkCurrent: () => void): Promise<number> {
    const raw = this.d.core.raw;
    if (!raw.xtream_stage_chunk) return (JSON.parse(raw.xtream_stage_part!(acc.base, acc.user, acc.pass, kind, cats, items)) as { items: number }).items;
    let first = true, count = 0;
    await xtreamJsonBatches(items, async (batch, last) => {
      await this.waitUntilIdle(); checkCurrent();
      const result = JSON.parse(raw.xtream_stage_chunk!(acc.base, acc.user, acc.pass, kind, first ? cats : '[]', batch, last)) as { items: number };
      first = false; count += result.items;
    });
    return count;
  }

  private async refreshXtream(s: SourceRecord, ua?: string, manual = true, checkCurrent: () => void = () => undefined, download: ListDownload = newDownload(s.id)) {
    const idle = () => this.waitUntilIdle(undefined, download);
    const signal = this.d.cancelSignal?.() ?? download.stop.signal;
    const acc = this.account(s, download.pass);
    await idle();
    checkCurrent();
    const url = (action: string | null, extra: Record<string, string> = {}) =>
      this.d.core.xtreamUrl(acc.base, acc.user, acc.pass, action, extra);
    this.status({ phase: 'download', sourceId: s.id, message: s.name });
    const auth = await this.d.net.fetchJson<{ user_info?: { auth?: number | string | boolean; status?: string; exp_date?: string | number | null; active_cons?: string | number; max_connections?: string | number } }>(url(null), {
      userAgent: ua,
      timeoutMs: 30_000,
      signal,
    });
    const info = auth.user_info;
    const number = (value: unknown): number | undefined => { const n = Number(value); return value !== null && value !== undefined && value !== '' && Number.isFinite(n) ? n : undefined; };
    const max = number(info?.max_connections), active = number(info?.active_cons);
    const accounts = this.d.store.load<Record<string, { max: number; active: number; checkedAt: number }>>('xtream_account_info', {});
    if (max !== undefined && active !== undefined && max > 0) accounts[s.id] = { max, active: otherConnections(this.d.core.raw, active, this.d.isSourcePlaying?.(s.id) === true), checkedAt: this.d.nowSec() };
    else delete accounts[s.id];
    this.d.store.save('xtream_account_info', accounts);
    const diagnostic = this.d.core.raw.diagnostic_key?.(JSON.stringify({ account_status: info?.status, expires_at: number(info?.exp_date), now: this.d.nowSec() }));
    if (diagnostic === 'account_expired' || diagnostic === 'account_disabled') throw new Error(diagnostic);
    const a = info?.auth;
    if (!(a === 1 || a === '1' || a === true)) throw new Error('account_auth');
    const totals = { live: 0, vod: 0, series: 0 };
    const raw = this.d.core.raw;
    if (!raw.xtream_stage_begin || !raw.xtream_stage_part || !raw.xtream_stage_validate || !raw.xtream_stage_commit)
      throw new Error('núcleo sem staging Xtream');
    const nonce = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    const manifest: Record<string, string | string[]> = {};
    const deleteManifest = (m: Record<string, string | string[]>) => {
      for (const val of Object.values(m)) {
        if (typeof val === 'string') void this.d.blobs.delete(val);
        else if (Array.isArray(val)) for (const k of val) void this.d.blobs.delete(k);
      }
    };
    let newsKeys: string[] = [];
    let oldManifestBytes: Uint8Array | null = null;
    let manifestPublished = false;
    let committed = false;
    raw.xtream_stage_begin(s.id);
    try {
      for (const part of XTREAM_PARTS) {
        checkCurrent();
        this.status({ phase: 'download', sourceId: s.id, message: `${s.name} (${part.kind})` });
        const lastPart = part === XTREAM_PARTS[XTREAM_PARTS.length - 1];
        await idle();
        const cats = await this.d.net.fetchText(url(part.cats), { userAgent: ua, timeoutMs: 60_000, maxBytes: MAX_DECODED_JSON, signal });
        const key = `xtream:${s.id}:stage:${nonce}:${part.kind}`;
        if (typeof this.d.net.fetchStream === 'function' && raw.xtream_stage_chunk) {
          const pageKeys: string[] = [];
          manifest[part.kind] = key;
          manifest[`${part.kind}_pages`] = pageKeys;
          let first = true;
          let cacheBuf: string[] = [];
          let cacheBytes = 0;
          const flushCachePage = async () => {
            if (!cacheBuf.length) return;
            const pageKey = `${key}:p:${pageKeys.length}`;
            pageKeys.push(pageKey);
            await this.d.blobs.put(pageKey, enc('[' + cacheBuf.join(',') + ']'));
            cacheBuf = [];
            cacheBytes = 0;
          };
          const stream = new XtreamJsonBatchStream(async (batch, last) => {
            await idle(); checkCurrent();
            const result = JSON.parse(raw.xtream_stage_chunk!(acc.base, acc.user, acc.pass, part.kind, first ? cats : '[]', batch, last)) as { items: number };
            first = false;
            totals[part.kind] += result.items;
            if (batch.length > 2) {
              cacheBuf.push(batch.slice(1, -1));
              cacheBytes += batch.length;
              if (cacheBytes >= 512 * 1024) await flushCachePage();
            }
            if (last) await flushCachePage();
          });
          await idle();
          await this.d.net.fetchStream(url(part.items), {
            userAgent: ua,
            timeoutMs: 120_000,
            maxBytes: MAX_DECODED_JSON,
            signal,
            onProgress: (loaded, total) => this.status({ phase: 'download', sourceId: s.id, message: `${s.name} (${part.kind})`, loaded, total }),
          }, async (chunk) => {
            checkCurrent();
            await stream.push(chunk);
          });
          if (lastPart) download.done = true;
          this.status({ phase: 'parse', sourceId: s.id, message: `${s.name} (${part.kind})` });
          await idle();
          checkCurrent();
          await stream.finish();
          await this.d.blobs.put(key, enc(JSON.stringify({ cats })));
        } else {
          manifest[part.kind] = key;
          await idle();
          const items = await this.d.net.fetchText(url(part.items), { userAgent: ua, timeoutMs: 120_000, maxBytes: MAX_DECODED_JSON, signal });
          if (lastPart) download.done = true;
          this.status({ phase: 'parse', sourceId: s.id, message: `${s.name} (${part.kind})` });
          await nextFrame();
          await idle();
          checkCurrent();
          totals[part.kind] = await this.stageXtreamPart(acc, part.kind, cats, items, checkCurrent);
          await this.d.blobs.put(key, enc(JSON.stringify({ cats, items })));
        }
      }
      await this.waitUntilIdle();
      checkCurrent();
      await this.prepareWithConfirmation(s, manual, () => raw.xtream_stage_validate?.(), raw.xtream_accept_shrink?.bind(raw));
      const diff = await this.diffStaging(checkCurrent);
      newsKeys = await this.prepareNews(s.id, diff, checkCurrent);
      oldManifestBytes = await this.d.blobs.get(`xtream:${s.id}:manifest`);
      checkCurrent();
      await this.d.blobs.put(`xtream:${s.id}:manifest`, enc(JSON.stringify(manifest)));
      manifestPublished = true;
      await this.waitUntilIdle();
      checkCurrent();
      raw.xtream_stage_commit();
      committed = true;
      if (oldManifestBytes) {
        deleteManifest(JSON.parse(dec(oldManifestBytes)) as Record<string, string | string[]>);
      }
      for (const part of XTREAM_PARTS) void this.d.blobs.delete(`xtream:${s.id}:${part.kind}`);
      void this.d.blobs.delete(`xtream:${s.id}:complete`);
      this.d.core.dispatch({ type: 'playlist_parsed', source_id: s.id, channels: totals.live, warnings: 0 });
      const providerEpgUrl = `${acc.base}/xmltv.php?username=${encodeURIComponent(acc.user)}&password=${encodeURIComponent(acc.pass)}`;
      if (this.d.onProviderEpgUrl) this.d.onProviderEpgUrl(providerEpgUrl, s.id);
      this.publishNews(s.id, newsKeys);
      await this.clearDiff();
      this.status({ phase: 'done', sourceId: s.id, message: `${totals.live}/${totals.vod}/${totals.series}`, diff });
      if (!this.d.onEpgUrls) void this.autoEpg().catch(() => {}); // a falha já vai para o estado da atualização
      return totals;
    } catch (error) {
      if (committed) throw error;
      if (manifestPublished && error instanceof Error && error.message === 'source_removed') {
        await this.d.blobs.delete(`xtream:${s.id}:manifest`);
      } else if (manifestPublished) {
        if (oldManifestBytes) await this.d.blobs.put(`xtream:${s.id}:manifest`, oldManifestBytes);
        else await this.d.blobs.delete(`xtream:${s.id}:manifest`);
      }
      deleteManifest(manifest);
      for (const key of newsKeys) void this.d.blobs.delete(key);
      throw error;
    }
  }

  private async fetchXtreamDetail(itemId: string, action: 'get_vod_info' | 'get_series_info', param: 'vod_id' | 'series_id', signal?: AbortSignal): Promise<string> {
    const sep = itemId.indexOf(':');
    const sourceId = sep > 0 ? itemId.slice(0, sep) : '';
    const s = this.records.get(sourceId);
    if (!s) throw new Error('fonte desconhecida');
    const acc = this.account(s);
    const raw = itemId.slice(sep + 1);
    return this.d.net.fetchText(this.d.core.xtreamUrl(acc.base, acc.user, acc.pass, action, { [param]: raw }), {
      userAgent: s.user_agent || undefined,
      timeoutMs: 30_000,
      signal,
    });
  }

  private episodePrefix(source: string, cache: LazyEpisodeCache): string {
    return `parsed-episodes:${source}:${cache.anchor.slice(`parsed:${source}:part:`.length)}:`;
  }

  private episodePageKey(source: string, cache: LazyEpisodeCache, page: number): string {
    return this.episodePrefix(source, cache) + 'page:' + page;
  }

  /** Cria índice durável do cache anterior em segundo plano sem publicar episódios no núcleo. */
  private episodeIndex(source: string, cache: LazyEpisodeCache): Promise<EpisodeIndex> {
    const active = this.episodeIndexes.get(source);
    if (active) return active;
    const build: EpisodeIndexBuild = { cache, index: { anchor: cache.anchor, count: 0, pages: 0, series: Object.create(null) as Record<string, number[]> }, closed: new Set(), waiters: new Map(), last: null };
    this.episodeBuilds.set(source, build);
    const work = (async () => {
      const prefix = this.episodePrefix(source, cache);
      const key = prefix + 'index';
      const stored = await this.d.blobs.get(key);
      if (stored) {
        try {
          const index = JSON.parse(dec(stored)) as EpisodeIndex;
          if (index.anchor === cache.anchor && index.count === cache.count && Number.isSafeInteger(index.pages) && index.pages >= 0 && index.series && typeof index.series === 'object' && Object.keys(index.series).every(id => id.startsWith(source + ':') && Array.isArray(index.series[id]) && index.series[id].every(n => Number.isSafeInteger(n) && n >= 0 && n < index.pages))) return index;
        } catch { /* reconstrói índice danificado */ }
      }
      const ps = this.packedStore();
      const bytes = ps ? await ps.getStored(cache.part) : await this.d.blobs.get(cache.part);
      if (!bytes) throw new Error('cache de episódios ausente');
      const index = build.index;
      const closeSeries = (id: string) => {
        build.closed.add(id);
        const listeners = build.waiters.get(id);
        if (listeners) { build.waiters.delete(id); for (const resolve of listeners) resolve(index); }
      };
      const current = () => this.lazyEpisodes.get(source) === cache && (this.parsedGeneration.get(source) ?? 0) === cache.generation;
      const reader = await ParsedBundleWorker.open(this.d.backgroundTestLegacy);
      try {
        const accept = async (kind: string, json: string) => {
          if (!current()) throw new Error('fonte alterada');
          if (kind !== 'episodes') throw new Error('tipo de episódio inválido');
          const page = JSON.parse(json) as { series?: unknown; rows?: unknown };
          if (!Array.isArray(page.series) || !Array.isArray(page.rows) || page.series.some(id => typeof id !== 'string' || !id.startsWith(source + ':'))) throw new Error('página de episódios inválida');
          const pageNo = index.pages++;
          for (const id of page.series as string[]) (index.series[id] ??= []).push(pageNo);
          index.count += page.rows.length;
          await this.d.blobs.put(this.episodePageKey(source, cache, pageNo), enc(json));
          const ids = page.series as string[];
          if (build.last && !ids.includes(build.last)) closeSeries(build.last);
          for (let i = 0; i + 1 < ids.length; i++) closeSeries(ids[i]);
          build.last = ids.length ? ids[ids.length - 1] : null;
        };
        const check = () => { if (!current()) throw new Error('fonte alterada'); };
        const yieldForPlayback = () => this.waitUntilIdleAfterCommit(current);
        if (reader) await reader.read(bytes, accept, check, yieldForPlayback);
        else await readParsedBundle(bytes, this.d.core.codec ?? null, accept, check, yieldForPlayback);
        check();
        if (index.count !== cache.count) throw new Error('cache de episódios incompleto');
        if (build.last) closeSeries(build.last);
        await this.d.blobs.put(key, enc(JSON.stringify(index)));
        check();
        if (this.d.blobs.listKeys) {
          for (const old of await this.d.blobs.listKeys(`parsed-episodes:${source}:`)) {
            check();
            if (!old.startsWith(prefix)) await this.d.blobs.delete(old);
          }
        }
        return index;
      } finally { reader?.close(); }
    })();
    void work.finally(() => { if (this.episodeBuilds.get(source) === build) this.episodeBuilds.delete(source); }).catch(() => undefined);
    this.episodeIndexes.set(source, work);
    void work.catch(() => { if (this.episodeIndexes.get(source) === work) this.episodeIndexes.delete(source); });
    return work;
  }

  /** Durante a migração, libera a série assim que suas páginas ordenadas estão disponíveis. */
  private async indexForSeries(source: string, cache: LazyEpisodeCache, series: string): Promise<EpisodeIndex> {
    const complete = this.episodeIndex(source, cache);
    const build = this.episodeBuilds.get(source);
    if (!build || build.cache !== cache) return complete;
    if (build.closed.has(series)) return build.index;
    let resolve!: (index: EpisodeIndex) => void;
    const partial = new Promise<EpisodeIndex>(done => { resolve = done; });
    const listeners = build.waiters.get(series) ?? new Set<(index: EpisodeIndex) => void>();
    listeners.add(resolve);
    build.waiters.set(series, listeners);
    try { return await Promise.race([complete, partial]); }
    finally { listeners.delete(resolve); if (!listeners.size) build.waiters.delete(series); }
  }

  /** Reimporta a fonte provisória numa janela sem reprodução, se o worker falhou. */
  private async retryEarlyCatalog(source: SourceRecord): Promise<void> {
    await tick(); // permite ao refresh anterior liberar a geração antes de recomeçar
    await this.waitUntilIdleAfterCommit(() => this.d.sourceExists?.(source.id) !== false);
    if (this.d.sourceExists?.(source.id) === false) throw new Error('source_removed');
    await this.refresh(source, true);
    this.earlyRecoveryNeeded.delete(source.id);
  }

  /** Séries da casa ainda sem lista de episódios, esperando a vez (uma de cada vez, nunca tocando). */
  private homeQueue: string[] = [];
  private homeDraining = false;
  private homeAbort: AbortController | null = null;
  private homePrefetchTimer: ReturnType<typeof setTimeout> | undefined;
  /** Máximo de listas pedidas por rodada, tempo limite de cada uma e espera quando algo toca. */
  static readonly HOME_PREFETCH_PER_ROUND = 6;
  static readonly HOME_PREFETCH_TIMEOUT_MS = 8_000;
  static readonly HOME_PREFETCH_RETRY_MS = 5_000;
  /** Pedido compartilhado por série; `prefetch` marca os que a pré-busca tocou (abortados quando a reprodução começa). */
  private seriesPending = new Map<string, { promise: Promise<void>; ctl: AbortController; waiters: number; prefetchWaiters: number }>();
  /** Pedidos do usuário (lista de episódios / info de filme) em curso e até quando a pré-busca ainda cede depois deles. */
  private userInFlight = 0;
  private userActiveUntil = 0;
  static readonly USER_GRACE_MS = 3_000;
  /** Refresh de catálogo e download de EPG em andamento: a pré-busca cede (uma só conexão ao provedor). */
  private providerWork = 0;
  private preemptListeners = new Set<() => void>();
  /** Teto de vida de um pedido de lista de episódios (mesmo com interessados sem sinal). */
  static readonly SERIES_INFO_CAP_MS = 30_000;
  /** TRAVA GLOBAL de pré-busca ao provedor: no máximo um pedido em segundo plano, liberada só quando ele realmente termina. */
  private prefetchHeld = false;

  /**
   * Pré-busca em fila serial das listas de episódios da casa: uma por vez, adiada enquanto algo toca, com teto por
   * rodada, tempo limite curto e sinal abortado quando a reprodução começa (`abortHomePrefetch`). Provedores limitam
   * conexões por conta: nunca pedidos em paralelo nem durante a reprodução.
   */
  private prefetchHomeEpisodes(): void {
    for (const id of this.d.homeIds?.() ?? []) {
      if (this.d.core.item(id)?.kind !== 'series' || this.d.core.seriesInfo(id)?.loaded || this.homeQueue.includes(id)) continue;
      this.homeQueue.push(id);
    }
    void this.drainHomeEpisodes();
  }

  /** A reprodução começou: cancela a lista em andamento (a fila espera a reprodução acabar). */
  abortHomePrefetch(): void {
    this.homeAbort?.abort();
    this.abortPrefetchEntries();
  }

  /** Aborta e esquece os pedidos compartilhados que SÓ a pré-busca espera (um pedido que o usuário espera continua). */
  private abortPrefetchEntries(except?: string): void {
    for (const [id, entry] of [...this.seriesPending]) {
      if (id === except || entry.prefetchWaiters === 0 || entry.waiters > entry.prefetchWaiters) continue;
      entry.ctl.abort();
      if (this.seriesPending.get(id) === entry) this.seriesPending.delete(id);
    }
  }

  /** Quem quiser ser avisado quando um pedido do usuário toma a vez da pré-busca (o NextUp aborta o passo ativo). */
  onPreempt(listener: () => void): () => void {
    this.preemptListeners.add(listener);
    return () => { this.preemptListeners.delete(listener); };
  }

  /** O usuário pediu algo ao provedor: a pré-busca em curso é abortada e fica quieta durante o pedido e uma folga depois. */
  preemptPrefetch(exceptSeriesId?: string): void {
    this.userActiveUntil = Date.now() + SourceLoader.USER_GRACE_MS;
    this.homeAbort?.abort();
    this.abortPrefetchEntries(exceptSeriesId);
    for (const listener of [...this.preemptListeners]) listener();
  }

  private userRequest<T>(work: () => Promise<T>, seriesId?: string): Promise<T> {
    this.preemptPrefetch(seriesId);
    this.userInFlight++;
    const end = (): void => { this.userInFlight--; this.userActiveUntil = Date.now() + SourceLoader.USER_GRACE_MS; };
    const promise = work();
    promise.then(end, end);
    return promise;
  }

  /** Pré-busca precisa ceder: reprodução, trava ocupada, pedido do usuário (ou folga), refresh/EPG, interação ou capa do provedor. */
  prefetchBusy(): boolean {
    return this.prefetchHeld || !!this.d.isPlaying?.() || this.userInFlight > 0 || Date.now() < this.userActiveUntil
      || this.providerWork > 0 || !!this.d.providerImageBusy?.();
  }

  /** `url` é do mesmo servidor de alguma fonte (painéis Xtream servem capas pelo mesmo host do provedor). */
  isProviderUrl(url: string): boolean {
    const hostOf = (u: string): string | undefined => /^[a-z][a-z0-9+.-]*:\/\/([^/?#]+)/i.exec(u)?.[1]?.toLowerCase();
    const host = hostOf(url);
    if (!host) return false;
    for (const r of this.records.values()) if (hostOf(r.url ?? '') === host) return true;
    return false;
  }

  private async counted<T>(work: () => Promise<T>): Promise<T> {
    this.providerWork++;
    try { return await work(); } finally { this.providerWork--; }
  }

  /**
   * Pré-busca ociosa da lista de episódios (NextUp e fila da Início). Uma única trava global: só um pedido de
   * pré-busca ao provedor por vez e nenhum com algo tocando. Devolve só quando o pedido compartilhado realmente
   * terminou (mesmo após abortar), então a trava nunca é solta com a conexão ainda aberta. Trava ocupada ou
   * reprodução em curso: rejeita com `busy` (quem chama adia, sem contar como falha).
   */
  async prefetchSeriesInfo(seriesId: string, signal: AbortSignal): Promise<void> {
    if (this.prefetchBusy()) throw Object.assign(new Error('pré-busca ocupada'), { busy: true });
    if (this.d.core.seriesInfo(seriesId)?.loaded) return;
    this.prefetchHeld = true;
    try {
      const request = this.ensureSeriesInfo(seriesId, signal, true);
      const shared = this.seriesPending.get(seriesId);
      try { await request; } catch (error) {
        if (shared) await shared.promise.catch(() => undefined); // espera o pedido real assentar antes de soltar a trava
        throw error;
      }
    } finally { this.prefetchHeld = false; }
  }

  private async drainHomeEpisodes(): Promise<void> {
    if (this.homeDraining) return;
    this.homeDraining = true;
    let done = 0;
    try {
      while (this.homeQueue.length && done < SourceLoader.HOME_PREFETCH_PER_ROUND) {
        if (this.d.isPlaying?.() || this.d.isBusy?.()) break;
        const id = this.homeQueue.shift() as string;
        if (this.d.core.seriesInfo(id)?.loaded) continue;
        if (this.prefetchBusy()) { this.homeQueue.unshift(id); break; } // trava do NextUp, pedido do usuário, refresh...: tenta depois
        const ctl = new AbortController();
        this.homeAbort = ctl;
        const timer = setTimeout(() => ctl.abort(), SourceLoader.HOME_PREFETCH_TIMEOUT_MS);
        try { await this.prefetchSeriesInfo(id, ctl.signal); } catch { /* a próxima rodada tenta de novo */ } finally { clearTimeout(timer); if (this.homeAbort === ctl) this.homeAbort = null; }
        done++;
      }
    } finally {
      this.homeDraining = false;
      if (this.homeQueue.length && !this.homePrefetchTimer) {
        // Sobrou fila (algo tocando ou teto da rodada): volta quando der, sem acumular relógios.
        this.homePrefetchTimer = setTimeout(() => { this.homePrefetchTimer = undefined; void this.drainHomeEpisodes(); }, SourceLoader.HOME_PREFETCH_RETRY_MS);
      }
    }
  }

  /**
   * Busca temporadas/episódios e metadados de uma série Xtream sob demanda. Pedidos simultâneos da mesma série
   * compartilham um único pedido; `signal` cancela só este interessado e, se ninguém mais espera, o pedido de rede.
   */
  ensureSeriesInfo(seriesId: string, signal?: AbortSignal, prefetch = false): Promise<void> {
    const info = this.d.core.seriesInfo(seriesId);
    if (!info || info.loaded) return Promise.resolve();
    if (signal?.aborted) return Promise.reject(new Error('cancelado'));
    if (prefetch) return this.joinSeriesInfo(seriesId, signal, true);
    return this.userRequest(() => this.joinSeriesInfo(seriesId, signal, false), seriesId);
  }

  private joinSeriesInfo(seriesId: string, signal: AbortSignal | undefined, prefetch: boolean): Promise<void> {
    let entry = this.seriesPending.get(seriesId);
    if (!entry) {
      const ctl = new AbortController();
      const created = { promise: undefined as unknown as Promise<void>, ctl, waiters: 0, prefetchWaiters: 0 };
      const cap = setTimeout(() => ctl.abort(), SourceLoader.SERIES_INFO_CAP_MS);
      created.promise = this.loadSeriesInfo(seriesId, ctl.signal, prefetch).finally(() => { clearTimeout(cap); if (this.seriesPending.get(seriesId) === created) this.seriesPending.delete(seriesId); });
      this.seriesPending.set(seriesId, created);
      entry = created;
    }
    const shared = entry;
    shared.waiters++;
    if (prefetch) shared.prefetchWaiters++;
    if (!signal) return shared.promise;
    return new Promise<void>((resolve, reject) => {
      let settled = false;
      const release = (): void => { if (!settled) { settled = true; signal.removeEventListener('abort', onAbort); if (prefetch) shared.prefetchWaiters--; if (--shared.waiters <= 0) { shared.ctl.abort(); if (this.seriesPending.get(seriesId) === shared) this.seriesPending.delete(seriesId); } } };
      const onAbort = (): void => { const wasSettled = settled; release(); if (!wasSettled) reject(new Error('cancelado')); };
      signal.addEventListener('abort', onAbort);
      shared.promise.then(() => { if (!settled) { settled = true; signal.removeEventListener('abort', onAbort); resolve(); } }, error => { if (!settled) { settled = true; signal.removeEventListener('abort', onAbort); reject(error); } });
    });
  }

  private async loadSeriesInfo(seriesId: string, signal: AbortSignal, prefetch = false): Promise<void> {
    const info = this.d.core.seriesInfo(seriesId);
    if (!info || info.loaded) return;
    const sep = seriesId.indexOf(':');
    const sourceId = sep > 0 ? seriesId.slice(0, sep) : '';
    const source = this.records.get(sourceId);
    if (source && source.kind !== 'xtream') {
      const live = <T>(work: Promise<T>): Promise<T> => raceAbort(work, signal);
      if (this.cacheLoading) await live(this.cacheLoading);
      let pending = this.earlyEpisodeWait.get(sourceId);
      if (!pending && this.earlyRecoveryNeeded.has(sourceId)) {
        // Pré-busca nunca refaz o catálogo (download inteiro da playlist, fora da trava): desiste e tenta só mais tarde.
        if (prefetch) throw new Error('catálogo precisa de recuperação: fica para o pedido do usuário');
        pending = this.retryEarlyCatalog(source);
        this.earlyEpisodeWait.set(sourceId, pending);
        void pending.then(() => { if (this.earlyEpisodeWait.get(sourceId) === pending) this.earlyEpisodeWait.delete(sourceId); },
          () => { if (this.earlyEpisodeWait.get(sourceId) === pending) this.earlyEpisodeWait.delete(sourceId); });
      }
      if (pending) await live(waitForPreparedEpisodes(pending));
      if (this.d.core.seriesInfo(seriesId)?.loaded) return;
      const cache = this.lazyEpisodes.get(sourceId);
      if (!cache || !this.d.core.raw.load_cached_series_episodes) return;
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          const index = await live(this.indexForSeries(sourceId, cache, seriesId));
          const nums = index.series[seriesId] ?? [];
          const pages: string[] = [];
          for (const num of nums) {
            if (signal.aborted) throw new Error('cancelado');
            const bytes = await live(this.d.blobs.get(this.episodePageKey(sourceId, cache, num)));
            if (!bytes) throw new Error('página de episódios ausente');
            pages.push(dec(bytes));
          }
          if (this.lazyEpisodes.get(sourceId) !== cache || (this.parsedGeneration.get(sourceId) ?? 0) !== cache.generation || await this.playlistGeneration(sourceId) !== cache.playlistGeneration) throw new Error('fonte alterada');
          this.d.core.raw.load_cached_series_episodes(seriesId, JSON.stringify(pages), cache.template);
          this.deliverRebound();
          return;
        } catch (error) {
          if (attempt || this.lazyEpisodes.get(sourceId) !== cache || (error instanceof Error && error.message !== 'página de episódios ausente') || await this.playlistGeneration(sourceId) !== cache.playlistGeneration) throw error;
          this.episodeIndexes.delete(sourceId);
          await this.d.blobs.delete(this.episodePrefix(sourceId, cache) + 'index');
        }
      }
      return;
    }
    const json = await this.fetchXtreamDetail(seriesId, 'get_series_info', 'series_id', signal);
    if (signal.aborted) throw new Error('cancelado');
    this.d.core.raw.load_series_info(seriesId, json);
  }

  /** Busca metadados ricos de um filme Xtream (`get_vod_info`) sob demanda. */
  async ensureVodInfo(vodId: string, signal?: AbortSignal): Promise<void> {
    if (!this.d.core.raw.load_vod_info) return;
    const sep = vodId.indexOf(':');
    if (sep <= 0) return;
    const s = this.records.get(vodId.slice(0, sep));
    if (!s || s.kind !== 'xtream') return;
    await this.userRequest(() => this.fetchVodInfo(vodId, signal));
  }

  private async fetchVodInfo(vodId: string, signal?: AbortSignal): Promise<void> {
    const json = await this.fetchXtreamDetail(vodId, 'get_vod_info', 'vod_id', signal);
    if (signal?.aborted) throw new Error('cancelado');
    this.d.core.raw.load_vod_info?.(vodId, json, this.d.nowSec());
  }

  // -------------------------------------------------------------------- EPG

  private rememberEpgUrls(urls: string[] | undefined, sourceId: string) {
    if (!urls || urls.length === 0) return;
    if (this.d.onEpgUrls) {
      this.d.onEpgUrls(urls, sourceId);
      return;
    }
    this.rememberEpgUrl(urls[0]);
  }

  private rememberEpgUrl(url?: string) {
    if (!url) return;
    const p = this.prefs();
    if (p.epgAutoUrl !== url) this.d.store.save('prefs', { ...p, epgAutoUrl: url });
  }

  /** Atualiza o EPG se houver URL e o último download estiver vencido. */
  async autoEpg(force = false): Promise<void> {
    if (this.d.onEpgUrls) return;
    const p = this.prefs();
    const url = p.epgUrl || p.epgAutoUrl;
    if (!url) return;
    const stale = this.d.nowSec() - p.lastEpgAt > Math.max(1, p.epgRefreshHours) * 3600;
    if (!force && !stale) return;
    await this.refreshEpg(url);
  }

  async refreshEpg(url: string): Promise<{ matched: number; kept: number }> {
    return this.queueEpg(() => this.counted(() => this.refreshEpgNow(url)));
  }

  private async refreshEpgNow(url: string): Promise<{ matched: number; kept: number }> {
    this.status({ phase: 'epg', sourceId: '', message: 'EPG' });
    try {
      const bytes = await this.d.net.fetchBytes(url, {
        timeoutMs: 120_000,
        userAgent: this.prefs().userAgent || undefined,
      });
      await this.d.blobs.put('epg', bytes);
      const st = await this.importEpg(bytes);
      const p = this.prefs();
      this.d.store.save('prefs', { ...DEFAULT_PREFS, ...p, lastEpgAt: this.d.nowSec() });
      this.status({ phase: 'done', sourceId: '', message: `EPG ${st.kept}` });
      return st;
    } catch (e) {
      this.status({ phase: 'error', sourceId: '', message: 'EPG: ' + (e instanceof Error ? e.message : String(e)) });
      throw e;
    }
  }

  private async importEpg(bytes: Uint8Array): Promise<{ matched: number; kept: number }> {
    const now = this.d.nowSec();
    const raw = this.d.core.raw;
    if (raw.epg_import_begin && raw.epg_import_step && raw.epg_import_finish) {
      raw.epg_import_begin(bytes, now - 6 * 3600, now + 3 * 86400);
      let done = false;
      while (!done) {
        await this.waitUntilIdle();
        const started = performance.now();
        do { done = raw.epg_import_step(16); } while (!done && performance.now() - started < 8);
        await tick();
      }
      return JSON.parse(raw.epg_import_finish()) as { matched: number; kept: number };
    }
    return JSON.parse(raw.import_xmltv(bytes, now - 6 * 3600, now + 3 * 86400)) as { matched: number; kept: number };
  }

  forget(sourceId: string): void {
    this.d.onProviderEpgRemoved?.(sourceId);
    this.backgroundCancels.get(sourceId)?.abort();
    this.pendingParsed.delete(sourceId);
    this.loadedSources.delete(sourceId);
    this.unchangedSources.delete(sourceId);
    void this.invalidateParsed(sourceId, true).then(() => this.homeWrites).then(async () => {
      for (const key of await this.d.blobs.listKeys?.(`parsed-home:${sourceId}:`) ?? []) await this.d.blobs.delete(key);
      await this.d.blobs.delete(`parsed-generation:${sourceId}`);
    });
    this.d.core.raw.cache_home_clear?.();
    this.removed.set(sourceId, (this.removed.get(sourceId) ?? 0) + 1);
    this.records.delete(sourceId);
    this.lazyEpisodes.delete(sourceId);
    this.episodeIndexes.delete(sourceId);
    void (async () => { for (const key of await this.d.blobs.listKeys?.(`parsed-episodes:${sourceId}:`) ?? []) await this.d.blobs.delete(key); })();
    const batches = this.d.store.load<NewsBatch[]>('source_news', []);
    const keep = batches.filter((batch) => batch.sourceId !== sourceId);
    if (keep.length !== batches.length && this.d.store.save('source_news', keep)) {
      this.d.store.save('source_news_revision', this.d.store.load<number>('source_news_revision', 0) + 1);
      for (const batch of batches) if (batch.sourceId === sourceId) for (const key of batch.keys) void this.d.blobs.delete(key);
    }
    for (const key of ['fetched', 'source_errors', 'source_results', 'source_attempts', 'source_shrink_rejected', 'xtream_account_info', 'source_http']) {
      const values = this.d.store.load<Record<string, unknown>>(key, {});
      delete values[sourceId];
      this.d.store.save(key, values);
    }
    void this.d.blobs.delete(`playlist:${sourceId}`);
    void this.d.blobs.delete(`upload:${sourceId}`);
    void this.d.blobs.get(`xtream:${sourceId}:manifest`).then((bytes) => {
      if (bytes) {
        try {
          for (const val of Object.values(JSON.parse(dec(bytes)) as Record<string, string | string[]>)) {
            if (typeof val === 'string') void this.d.blobs.delete(val);
            else if (Array.isArray(val)) for (const k of val) void this.d.blobs.delete(k);
          }
        } catch { /* cache antigo inválido */ }
      }
      void this.d.blobs.delete(`xtream:${sourceId}:manifest`);
    });
    for (const k of ['live', 'vod', 'series', 'complete']) void this.d.blobs.delete(`xtream:${sourceId}:${k}`);
  }
}

function nextFrame(): Promise<void> {
  return new Promise((r) => setTimeout(r, 16));
}

