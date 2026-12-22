// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Notas do IMDb: baixa em fluxo as bases públicas não comerciais (https://datasets.imdbws.com/),
 * entrega os bytes ao núcleo wasm (que descompacta o gzip e casa com o catálogo) e guarda só o
 * resultado pequeno (notas + cache negativo). Os arquivos grandes não são guardados no aparelho.
 *
 * Custos (do menor ao maior): atualização das notas (só `title.ratings`, ~9 MB; `If-None-Match`
 * evita até isso), passagem completa só sobre a fila de itens novos (~770 MB em fluxo). Na
 * Samsung não há índice local: itens novos esperam a passagem completa (pedido do usuário, ou
 * automática no máximo a cada 30 dias e só com 25+ itens na fila).
 *
 * Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.
 */

import ratingsImportWorkerUrl from './ratings-import-worker.ts?worker&url';
import type { BlobStore, Store } from './storage';
import { recordTiming, timeSync, TimingSamples } from './timings';
import { concatAsync } from './blobs';
import { abortable, cancellation, type Net, type ResponseLike } from './net';
import type { AutoOutcome, EngineApi, ImdbJobApi } from '../types';

export const IMDB_BASE = 'https://datasets.imdbws.com';
export const IMDB_FILES = ['title.akas.tsv.gz', 'title.basics.tsv.gz', 'title.ratings.tsv.gz'] as const;
/** Tamanhos aproximados (bytes comprimidos), para a barra de progresso sem Content-Length. */
export const IMDB_APPROX = [530_000_000, 232_000_000, 9_000_000];
export const ATTRIBUTION = 'Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.';
export const AUTO_INTERVAL_SECS = 24 * 3600;
export const AUTO_NEW_ITEMS = 25;
export const AUTO_FULL_GAP_SECS = 30 * 24 * 3600;
/** Tamanho de cada pedido de faixa (Range) quando a TV não tem fluxo (ReadableStream). */
export const RANGE_CHUNK = 8 * 1024 * 1024;

export interface ImdbMeta {
  /** Última verificação das notas (Unix s). */
  checkedAt: number;
  /** Última passagem completa. */
  fullAt: number;
  /** Última vez que as notas foram gravadas. */
  updatedAt: number;
  /** `etag|last-modified` do title.ratings da última vez. */
  signature: string;
  auto: boolean;
}

export const DEFAULT_META: ImdbMeta = { checkedAt: 0, fullAt: 0, updatedAt: 0, signature: '', auto: true };

export type ImdbMode = 'idle' | 'full' | 'ratings';

export interface ImdbState {
  running: boolean;
  mode: ImdbMode;
  /** 0..1 */
  fraction: number;
  /** Prévia de itens da fila que já encontraram título compatível no IMDb (`null` se indisponível). */
  matched: number | null;
  /** Total de itens da fila na execução atual. */
  needed: number;
  error: string | null;
  upToDate: boolean;
}

export interface ImdbPlan {
  redo: boolean;
  full: boolean;
  ratings: boolean;
}

export const EMPTY_PLAN: ImdbPlan = { redo: false, full: false, ratings: false };

/** O núcleo decide os planos; a casca só converte o resultado. */
export function userPlan(core: EngineApi, redo: boolean, queue: number, known: number): ImdbPlan {
  return JSON.parse(core.ratings_user_plan(redo, queue, known));
}
export function autoPlan(core: EngineApi, meta: ImdbMeta, queue: number, known: number, now: number): ImdbPlan {
  return JSON.parse(core.ratings_auto_plan(meta.auto, meta.updatedAt, meta.checkedAt, meta.fullAt, queue, known, now));
}

export function planIsEmpty(core: EngineApi, p: ImdbPlan): boolean {
  return core.ratings_plan_is_empty(p.redo, p.full, p.ratings);
}

/** Download estimado (MB) do plano: 770 na passagem completa, 9 só nas notas, 0 nada. */
export function estimateMb(core: EngineApi, p: ImdbPlan): number {
  return core.ratings_estimated_mb(p.full, p.ratings);
}

/** "7.8" (nota com uma casa, ponto decimal como no IMDb). */
export function ratingText(r: number): string {
  return r.toFixed(1);
}

/** "151 mil votos" / "1,2 mi de votos" (pt-BR). */
export function votesText(v: number, lang: 'pt-BR' | 'en' | 'es' = 'pt-BR'): string {
  const dec = (n: number) => (lang === 'en' ? n.toFixed(1) : n.toFixed(1).replace('.', ','));
  const trim = (s: string) => s.replace(/[.,]0$/, '');
  if (lang === 'en') {
    if (v >= 1_000_000) return `${trim(dec(v / 1e6))}M votes`;
    if (v >= 1000) return `${Math.round(v / 1000)}K votes`;
    return `${v} votes`;
  }
  if (lang === 'es') {
    if (v >= 1_000_000) return `${trim(dec(v / 1e6))} M de votos`;
    if (v >= 1000) return `${Math.round(v / 1000)} mil votos`;
    return `${v} votos`;
  }
  if (v >= 1_000_000) return `${trim(dec(v / 1e6))} mi de votos`;
  if (v >= 1000) return `${Math.round(v / 1000)} mil votos`;
  return v === 1 ? '1 voto' : `${v} votos`;
}

export interface RangeResult {
  bytes: Uint8Array;
  /** Tamanho total do recurso (do `Content-Range`). */
  total: number;
  status: number;
  start?: number;
  validator?: string;
  /** Cabeçalhos originais (o fluxo segmentado os repassa como se fosse a resposta única). */
  etag?: string;
  lastModified?: string;
}

/** onProgress avisa que chegaram dados: o prazo de 30 s é de silêncio na rede, não do pedido inteiro. */
export type RangeFn = (url: string, from: number, to: number, signal?: AbortSignal, onProgress?: () => void) => Promise<RangeResult>;

export class RangeUnsupportedError extends Error {
  constructor() { super('servidor não aceita pedidos por faixa'); this.name = 'RangeUnsupportedError'; }
}

export class NetworkTimeoutError extends Error {
  constructor() { super('tempo esgotado'); this.name = 'NetworkTimeoutError'; }
}

const NETWORK_IDLE_MS = 30_000;

/**
 * Cada espera de rede tem prazo próprio e cancela também o transporte. Com watch, o prazo reinicia a cada
 * watch.touch() (progresso do download): faixas grandes em link lento não estouram enquanto chegam dados.
 */
async function networkWait<T>(work: Promise<T>, abort: () => void, signal?: AbortSignal, watch?: { touch?: () => void }): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([abortable(work, signal), new Promise<never>((_, reject) => {
      const arm = (): void => {
        if (timer !== undefined) clearTimeout(timer);
        timer = setTimeout(() => { reject(new NetworkTimeoutError()); abort(); }, NETWORK_IDLE_MS);
      };
      arm();
      if (watch) watch.touch = arm;
    })]);
  } finally { if (timer !== undefined) clearTimeout(timer); if (watch) watch.touch = undefined; }
}

function networkScope(parent?: AbortSignal) {
  const ctl = cancellation();
  const abort = () => ctl.abort();
  if (parent?.aborted) abort();
  else parent?.addEventListener('abort', abort);
  return { signal: ctl.signal, abort, close: () => parent?.removeEventListener('abort', abort) };
}

/** Pedido de faixa por XMLHttpRequest (TVs antigas sem fluxo de resposta). */
export const xhrRange: RangeFn = (url, from, to, signal, onProgress) =>
  new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('GET', url, true);
    xhr.responseType = 'arraybuffer';
    // Prazo de silêncio (reinicia a cada pedaço recebido), e não de duração total do pedido.
    let idle: ReturnType<typeof setTimeout> | undefined;
    const clearIdle = (): void => { if (idle !== undefined) clearTimeout(idle); idle = undefined; };
    const armIdle = (): void => {
      clearIdle();
      idle = setTimeout(() => { signal?.removeEventListener('abort', onAbort); xhr.onabort = null; xhr.abort(); reject(new NetworkTimeoutError()); }, NETWORK_IDLE_MS);
    };
    xhr.onprogress = () => { armIdle(); onProgress?.(); };
    xhr.setRequestHeader('Range', `bytes=${from}-${to}`);
    const onAbort = () => xhr.abort();
    signal?.addEventListener('abort', onAbort);
    let rejectedWhole = false;
    xhr.onreadystatechange = () => {
      armIdle();
      if (xhr.readyState === 2 && xhr.status === 200) {
        rejectedWhole = true;
        signal?.removeEventListener('abort', onAbort);
        xhr.abort();
        reject(new RangeUnsupportedError());
      }
    };
    xhr.onload = () => {
      clearIdle();
      signal?.removeEventListener('abort', onAbort);
      if (xhr.status !== 200 && xhr.status !== 206) return reject(new Error(`HTTP ${xhr.status}`));
      const cr = xhr.getResponseHeader('Content-Range') ?? '';
      const m = /^bytes\s+(\d+)-\d+\/(\d+)\s*$/i.exec(cr);
      const bytes = new Uint8Array(xhr.response as ArrayBuffer);
      const etag = xhr.getResponseHeader('etag');
      const validator = etag && !/^W\//i.test(etag) ? etag : xhr.getResponseHeader('last-modified');
      resolve({ bytes, total: m ? Number(m[2]) : xhr.status === 200 ? bytes.length : 0, status: xhr.status, start: m ? Number(m[1]) : undefined, validator: validator || undefined, etag: etag || undefined, lastModified: xhr.getResponseHeader('last-modified') || undefined });
    };
    xhr.onerror = () => { clearIdle(); signal?.removeEventListener('abort', onAbort); reject(new Error('falha de rede')); };
    xhr.onabort = () => { clearIdle(); signal?.removeEventListener('abort', onAbort); if (!rejectedWhole) reject(new Error('cancelado')); };
    xhr.send();
    armIdle();
  });

/** Maior pedaço entregue ao núcleo de uma vez (uma faixa de 8 MB travaria a TV por segundos). */
export const FEED_SLICE = 4 * 1024;
/** Tempo máximo de trabalho seguido antes de devolver a vez à interface (ms). */
export const FEED_BUDGET_MS = 8;

const nowMs = (): number => (typeof performance !== 'undefined' ? performance.now() : Date.now());

/** Devolve a vez ao laço de eventos (tarefa nova, não microtarefa: a interface e o controle respondem). */
export function yieldToUi(): Promise<void> {
  return new Promise((r) => setTimeout(r, 0));
}

/**
 * Embrulha o `sink` em fatias de `FEED_SLICE` bytes, cedendo a vez à interface a cada `FEED_BUDGET_MS`.
 * Sem isto a descompressão e a leitura das bases (vários GB descompactados) rodavam de uma vez na
 * thread da interface: na TV o app congelava e as notas pareciam não funcionar.
 */
export function slicedFeeder(sink: (c: Uint8Array) => void, slice = FEED_SLICE, budgetMs = FEED_BUDGET_MS): (c: Uint8Array) => Promise<void> {
  let since = nowMs();
  const samples = new TimingSamples();
  return async (c) => {
    for (let off = 0; off < c.length; off += slice) {
      samples.sample(() => sink(off === 0 && c.length <= slice ? c : c.subarray(off, Math.min(c.length, off + slice))));
      if (nowMs() - since >= budgetMs) {
        await yieldToUi();
        since = nowMs();
      }
    }
    samples.flush('background.imdb.push');
  };
}

/**
 * Lê todo o recurso por pedaços de `chunk` bytes (Range) e entrega cada um a `sink`. Se o servidor
 * ignorar Range (200 com corpo inteiro), entrega o corpo todo de uma vez.
 */
export async function pumpRanges(
  url: string,
  sink: (c: Uint8Array) => void,
  o: { range: RangeFn; chunk?: number; signal?: AbortSignal; onBytes?: (n: number, total: number) => void; abort?: () => void },
): Promise<void> {
  const chunk = o.chunk ?? RANGE_CHUNK;
  const feed = slicedFeeder(sink);
  let from = 0;
  let total = 0;
  let validator: string | undefined;
  for (;;) {
    if (o.signal?.aborted) throw new Error('cancelado');
    // Uma falha transitória retoma no próximo byte ainda não entregue ao descompressor.
    let r: RangeResult | undefined;
    for (let attempt = 0; attempt < 3; attempt++) {
      try {
        const watch: { touch?: () => void } = {};
        r = await networkWait(o.range(url, from, from + chunk - 1, o.signal, () => watch.touch?.()), () => o.abort?.(), o.signal, watch);
        break;
      } catch (error) {
        if (o.signal?.aborted || error instanceof RangeUnsupportedError || attempt === 2) throw error;
        await abortable(new Promise<void>(resolve => setTimeout(resolve, 250 * (attempt + 1))), o.signal);
      }
    }
    if (!r) throw new Error('falha de rede');
    if (r.status !== 206 || r.start !== from || !r.total) throw new Error('servidor não aceita pedidos por faixa');
    if (from > 0 && ((total && total !== r.total) || (validator && validator !== r.validator))) throw new Error('arquivo do IMDb mudou durante o download');
    validator = validator || r.validator;
    total = r.total || total;
    if (r.bytes.length === 0) return;
    await feed(r.bytes);
    from += r.bytes.length;
    o.onBytes?.(from, total);
    if (total > 0 && from >= total) return;
    if (r.bytes.length < chunk && total === 0) return;
  }
}

/** Faixas simultâneas por arquivo grande (CDN do IMDb). 1 desliga; a TV antiga usa 2. */
export const DEFAULT_SEGMENTS = 2;
export const MAX_SEGMENTS = 3;
const SEGMENTS_KEY = 'imdb-segments';
const CHUNK_KEY = 'imdb-chunk-mb';

export function clampSegments(n: unknown): number {
  const v = Math.floor(Number(n));
  return Number.isFinite(v) ? Math.max(1, Math.min(MAX_SEGMENTS, v)) : DEFAULT_SEGMENTS;
}

/** A primeira faixa não serviu para segmentar: quem chamou volta ao fluxo único. */
export class SegmentedFallbackError extends Error {
  /** `true` = o servidor não entende Range (não adianta tentar de novo); `false` = falha de rede passageira. */
  constructor(readonly definitive: boolean, message: string) { super(message); this.name = 'SegmentedFallbackError'; }
}

/** O arquivo mudou no meio do download: não adianta repetir a faixa. */
export class RangeChangedError extends Error {
  constructor() { super('arquivo do IMDb mudou durante o download'); this.name = 'RangeChangedError'; }
}

export interface SegmentHead { total: number; etag: string; lastModified: string; validator: string }

/** Cabeçalhos da primeira faixa no formato de uma resposta única (para assinatura e validação por arquivo). */
function headResponse(h: SegmentHead): ResponseLike {
  const etag = h.etag || (h.lastModified ? '' : h.validator);
  const values: Record<string, string> = { etag, 'last-modified': h.lastModified, 'content-length': String(h.total) };
  return { ok: true, status: 200, headers: { get: (n: string) => values[n.toLowerCase()] || null }, arrayBuffer: async () => new ArrayBuffer(0) };
}

/**
 * Download segmentado (ideia dos gerenciadores de download): o arquivo é cortado em faixas de `chunk`
 * bytes, até `concurrency` faixas vêm ao mesmo tempo, e os bytes chegam ao `sink` sempre em ordem.
 *
 * - Memória limitada: faixas em voo + faixas prontas esperando a vez nunca passam de `concurrency + 1`
 *   (a faixa que o consumidor está processando conta; com 2 faixas e 8 MB são ~24 MB no máximo).
 * - Cada faixa tem a própria retomada (3 tentativas) e é validada: 206, início, tamanho do arquivo,
 *   ETag/Last-Modified iguais ao da primeira e quantidade de bytes esperada.
 * - A primeira faixa é a sondagem: se o servidor ignorar Range, limitar a resposta ou falhar, lança
 *   `SegmentedFallbackError` antes de entregar qualquer byte e o chamador usa o fluxo único.
 *
 * Só para CDNs públicas (IMDb). Nunca use com o servidor do provedor de IPTV.
 */
export async function pumpSegmented(
  url: string,
  sink: (c: Uint8Array) => void,
  o: {
    range: RangeFn; chunk?: number; concurrency?: number; signal?: AbortSignal;
    onBytes?: (n: number, total: number) => void; onHead?: (h: SegmentHead) => void;
  },
): Promise<void> {
  const chunk = o.chunk ?? RANGE_CHUNK;
  const concurrency = clampSegments(o.concurrency ?? DEFAULT_SEGMENTS);
  const scope = networkScope(o.signal);
  const feed = slicedFeeder(sink);
  let total = 0;
  let validator: string | undefined;
  let inFlight = 0;
  let started = 1;
  let consumed = 0;
  let pieces = 1;
  const promises = new Map<number, Promise<RangeResult>>();

  const fetchPiece = async (idx: number): Promise<RangeResult> => {
    const from = idx * chunk;
    for (let attempt = 0; ; attempt++) {
      const piece = networkScope(scope.signal);
      try {
        const watch: { touch?: () => void } = {};
        const r = await networkWait(o.range(url, from, from + chunk - 1, piece.signal, () => watch.touch?.()), piece.abort, piece.signal, watch);
        if (r.status !== 206 || r.start !== from || !r.total) throw new RangeUnsupportedError();
        if (idx > 0 && (r.total !== total || validator !== r.validator)) throw new RangeChangedError();
        const expected = Math.min(chunk, r.total - from);
        if (r.bytes.length !== expected) throw new Error('faixa incompleta');
        return r;
      } catch (error) {
        if (scope.signal.aborted || error instanceof RangeUnsupportedError || error instanceof RangeChangedError || attempt >= 2) throw error;
        await abortable(new Promise<void>(resolve => setTimeout(resolve, 250 * (attempt + 1))), scope.signal);
      } finally { piece.close(); }
    }
  };

  const launch = (): void => {
    while (started < pieces && inFlight < concurrency && started - consumed < concurrency + 1) {
      const idx = started++;
      inFlight++;
      const p = fetchPiece(idx);
      const done = (): void => { inFlight--; launch(); };
      p.then(done, done);
      p.catch(() => {});
      promises.set(idx, p);
    }
  };

  const t0 = nowMs();
  let waited = 0;
  let fed = 0;
  let from = 0;
  try {
    let first: RangeResult;
    try {
      first = await fetchPiece(0);
    } catch (error) {
      if (scope.signal.aborted) throw new Error('cancelado');
      throw new SegmentedFallbackError(error instanceof RangeUnsupportedError || (error instanceof Error && error.message === 'faixa incompleta'), error instanceof Error ? error.message : 'falha de rede');
    }
    total = first.total;
    validator = first.validator;
    pieces = Math.max(1, Math.ceil(total / chunk));
    o.onHead?.({ total, etag: first.etag ?? '', lastModified: first.lastModified ?? '', validator: first.validator ?? '' });
    promises.set(0, Promise.resolve(first));
    launch();
    for (let i = 0; i < pieces; i++) {
      if (scope.signal.aborted) throw new Error('cancelado');
      const w0 = nowMs();
      const r = await promises.get(i)!;
      waited += nowMs() - w0;
      promises.delete(i);
      const f0 = nowMs();
      await feed(r.bytes);
      fed += nowMs() - f0;
      from += r.bytes.length;
      consumed++;
      o.onBytes?.(from, total);
      launch();
    }
  } finally {
    scope.abort();
    scope.close();
    recordTiming('background.imdb.range.wait', waited, pieces, 0);
    recordTiming('background.imdb.range.feed', fed, pieces, 0);
    recordTiming('background.imdb.range.total', nowMs() - t0, concurrency, 0);
  }
}

const RESUME_PREFIX = 'imdb-download-v1:';
const JOB_CHECKPOINT_KEY = 'imdb-job-checkpoint-v1';
const CHECKPOINT_LIMIT = 8 * 1024 * 1024;

/** Remove arquivos de versões anteriores, inclusive blocos órfãos após interrupção. */
export async function clearLegacyImdbDownloads(store: BlobStore): Promise<void> {
  if (!store.listKeys) return;
  for (const key of await store.listKeys(RESUME_PREFIX)) await store.delete(key);
}

async function clearImdbTemporaryData(store: BlobStore): Promise<void> {
  await clearLegacyImdbDownloads(store);
  for (const key of [JOB_CHECKPOINT_KEY, 'imdb-ratings-data', 'imdb-ratings-data-signature']) await store.delete(key);
}

/** Lê o corpo de uma resposta em fluxo (ReadableStream) e entrega cada pedaço. */
export async function pumpStream(
  res: ResponseLike,
  sink: (c: Uint8Array) => void,
  o: { signal?: AbortSignal; onBytes?: (n: number, total: number) => void; abort?: () => void },
): Promise<void> {
  const total = Number(res.headers.get('content-length') ?? 0) || 0;
  const reader = res.body?.getReader ? res.body.getReader() : null;
  if (!reader) throw new Error('sem fluxo');
  const feed = slicedFeeder(sink);
  let n = 0;
  for (;;) {
    if (o.signal?.aborted) throw new Error('cancelado');
    const { done, value } = await networkWait(reader.read(), () => { o.abort?.(); void reader.cancel?.().catch(() => {}); }, o.signal);
    if (done) return;
    if (value && value.length) {
      await feed(value);
      n += value.length;
      o.onBytes?.(n, total);
    }
  }
}

export function signatureOf(res: { headers: { get(n: string): string | null } }): string {
  return `${res.headers.get('etag') ?? ''}|${res.headers.get('last-modified') ?? ''}`;
}

const IMDB_PAGED_PREFIX = 'TNIMDB2 ';

/** Descarta o estado anterior sem concentrar a liberação em uma única tarefa. */
async function clearImdbForRestore(raw: EngineApi): Promise<void> {
  if (!raw.imdb_import_clear_step) return;
  const samples = new TimingSamples();
  let more: boolean;
  try {
    do {
      more = samples.sample(() => raw.imdb_import_clear_step!(64));
      if (more) await yieldToUi();
    } while (more);
  } finally { samples.flush('background.imdb.clear.step'); }
}
/** Converte o formato legado em páginas num Worker; o buffer original permite fallback. */
async function restoreLegacyInWorker(raw: EngineApi, bytes: Uint8Array): Promise<number | null> {
  if (typeof window === 'undefined' || typeof Worker === 'undefined' || !raw.imdb_import_begin || !raw.imdb_import_page) return null;
  let worker: Worker | undefined;
  let sequence = 0;
  try {
    worker = import.meta.env.DEV ? new Worker(ratingsImportWorkerUrl, { type: 'module' }) : new Worker(ratingsImportWorkerUrl);
    const active = worker;
    const call = (method: string, extra: Record<string, unknown>, transfer: Transferable[] = []): Promise<unknown> => new Promise((resolve, reject) => {
      const id = ++sequence;
      const timer = setTimeout(() => { cleanup(); reject(new Error('Worker de notas não respondeu')); }, 60_000);
      const receive = (event: MessageEvent) => {
        if (event.data?.id !== id) return;
        cleanup();
        if (event.data.error) reject(new Error('estado de notas inválido')); else resolve(event.data.value);
      };
      const fail = () => { cleanup(); reject(new Error('Worker de notas indisponível')); };
      const cleanup = () => { clearTimeout(timer); active.removeEventListener('message', receive); active.removeEventListener('error', fail); active.removeEventListener('messageerror', fail); };
      active.addEventListener('message', receive); active.addEventListener('error', fail); active.addEventListener('messageerror', fail);
      try { active.postMessage({ id, method, ...extra }, transfer); } catch { fail(); }
    });
    const copy = await concatAsync([bytes]);
    const counts = await call('begin', { bytes: copy.buffer }, [copy.buffer as ArrayBuffer]) as { seen: number; tmdb: number };
    await clearImdbForRestore(raw);
    timeSync('background.imdb.legacy.begin', () => raw.imdb_import_begin!(counts.seen, counts.tmdb));
    const samples = new TimingSamples();
    let offset = 0, more = true;
    try {
      while (more) {
        const page = await call('page', { offset, limit: 64 }) as { next: number; more: boolean };
        samples.sample(() => raw.imdb_import_page!(JSON.stringify(page)));
        offset = page.next; more = page.more;
        if (more) await yieldToUi();
      }
    } finally { samples.flush('background.imdb.legacy.step'); }
    return raw.imdb_rating_count();
  } catch { return null; }
  finally { worker?.terminate(); }
}

/** Restaura tanto o estado antigo quanto páginas incrementais gravadas pela versão atual. */
export async function restoreImdbBytes(raw: EngineApi, bytes: Uint8Array): Promise<number> {
  const decoder = new TextDecoder('utf-8');
  const firstEnd = bytes.indexOf(10);
  const first = firstEnd >= 0 ? decoder.decode(bytes.subarray(0, firstEnd)) : '';
  if (!first.startsWith(IMDB_PAGED_PREFIX) || !raw.imdb_import_begin || !raw.imdb_import_page) {
    const restored = await restoreLegacyInWorker(raw, bytes);
    if (restored !== null) return restored;
    return timeSync('background.imdb.restore', () => raw.imdb_set_state(decoder.decode(bytes)));
  }
  const counts = JSON.parse(first.slice(IMDB_PAGED_PREFIX.length)) as { seen: number; tmdb: number };
  await clearImdbForRestore(raw);
  timeSync('background.imdb.restore.begin', () => raw.imdb_import_begin!(counts.seen, counts.tmdb));
  const samples = new TimingSamples();
  let pos = firstEnd + 1;
  try {
    while (pos < bytes.length) {
      samples.sample(() => {
        const start = nowMs();
        do {
          const end = bytes.indexOf(10, pos);
          if (end < 0) throw new Error('estado de notas truncado');
          if (end > pos) raw.imdb_import_page!(decoder.decode(bytes.subarray(pos, end)));
          pos = end + 1;
        } while (pos < bytes.length && nowMs() - start < 4);
      });
      if (pos < bytes.length) await yieldToUi();
    }
  } finally { samples.flush('background.imdb.restore.step'); }
  return raw.imdb_rating_count();
}

async function encodeImdbState(raw: EngineApi): Promise<Uint8Array> {
  if (!raw.imdb_state_counts || !raw.imdb_state_page) {
    return timeSync('background.imdb.serialize', () => new TextEncoder().encode(raw.imdb_state_json()));
  }
  const encoder = new TextEncoder();
  const counts = JSON.parse(timeSync('background.imdb.serialize.begin', () => raw.imdb_state_counts!())) as { seen: number; tmdb: number; revision: number };
  const parts = [encoder.encode(IMDB_PAGED_PREFIX + JSON.stringify(counts) + '\n')];
  const samples = new TimingSamples();
  let offset = 0; let more = true;
  try {
    while (more) {
      samples.sample(() => {
        const start = nowMs();
        do {
          const json = raw.imdb_state_page!(offset, 64, counts.revision);
          const page = JSON.parse(json) as { next: number; more: boolean };
          parts.push(encoder.encode(json + '\n'));
          offset = page.next; more = page.more;
        } while (more && nowMs() - start < 4);
      });
      if (more) await yieldToUi();
    }
  } finally { samples.flush('background.imdb.serialize.step'); }
  return concatAsync(parts);
}

export interface ImdbDeps {
  core: { raw: EngineApi };
  net: Net;
  store: Store;
  blobs: BlobStore;
  nowSec: () => number;
  /** Pasta local com os .gz (somente DEV no PC). */
  localDir: () => string;
  /** Modo leve ativo? false libera 3 faixas e faixas de 4 MB; ausente/true mantém 2 faixas de 8 MB. */
  light?: () => boolean;
  /** Pedido de faixa (substituível nos testes). */
  range?: RangeFn;
  onChange?: () => void;
  beforeWork?: () => Promise<void>;
  autoAllowed?: () => boolean;
  persistResults?: boolean;
  checkpointStore?: BlobStore;
  runWorker?: (plan: ImdbPlan, meta: ImdbMeta, signal: AbortSignal, progress: (fraction: number) => void, automatic: boolean) => Promise<{ meta: ImdbMeta; unchanged: boolean }>;
}

const META_KEY = 'imdb';
const BLOB_KEY = 'imdb-state';
const RESUME_PLAN_KEY = 'imdb-resume-plan';
const CANCEL_UNTIL_KEY = 'imdb-cancel-until';
const STOP_DELAY_SECS = 3600;

export interface ImdbAttempt { last: number; failures: number }
export function finishImdbAttempt(previous: ImdbAttempt, current: ImdbAttempt, paused: boolean, completed: boolean, now: number): ImdbAttempt {
  if (paused && !completed) return previous;
  return completed ? { last: now, failures: 0 } : current;
}

/** Orquestra os trabalhos de notas na casca. */
export class ImdbManager {
  state: ImdbState = { running: false, mode: 'idle', fraction: 0, matched: null, needed: 0, error: null, upToDate: false };
  meta: ImdbMeta;
  private ctl: { signal: AbortSignal; abort(): void } | null = null;
  private autoQueuePending = false;
  private automatic = false;
  private paused = false;

  constructor(private readonly d: ImdbDeps) {
    this.meta = { ...DEFAULT_META, ...d.store.load<Partial<ImdbMeta>>(META_KEY, {}) };
  }

  private get raw(): EngineApi {
    return this.d.core.raw;
  }

  /** Instala as notas guardadas no núcleo (chamar depois de criar o núcleo). */
  async restore(onProgress?: (done: number, total: number) => void): Promise<number> {
    try {
      await clearLegacyImdbDownloads(this.d.blobs).catch(() => {});
      const b = await this.d.blobs.get(BLOB_KEY, onProgress);
      if (!b) return 0;
      const restored = await restoreImdbBytes(this.raw, b);
      await yieldToUi();
      return restored;
    } catch {
      return 0;
    }
  }

  /** Grava metas e o estado do núcleo (notas + conferências do TMDb) no IndexedDB. */
  async persist(): Promise<boolean> {
    try {
      const bytes = await encodeImdbState(this.raw);
      await this.d.blobs.put(BLOB_KEY, bytes);
      if (!this.d.store.save(META_KEY, this.meta)) return false;
      return true;
    } catch {
      /* Conserva o download para uma tentativa posterior de salvar as notas. */
      return false;
    }
  }

  queue(): number {
    return timeSync('background.imdb.queue', () => this.raw.imdb_queue_count());
  }

  known(): number {
    const count = this.raw.imdb_rating_count();
    if (count > 0 || !this.raw.tmdb_counts_json) return count;
    try { return (JSON.parse(this.raw.tmdb_counts_json()) as { confirmed: number }).confirmed; }
    catch { return count; }
  }

  setAuto(on: boolean): void {
    this.meta.auto = on;
    this.d.store.save(META_KEY, this.meta);
    if (!on) {
      this.cancelAutomatic();
    }
  }

  userPlan(redo: boolean): ImdbPlan {
    return userPlan(this.raw, redo, this.queue(), this.known());
  }

  hasResume(): boolean { return this.d.store.load<ImdbPlan | null>(RESUME_PLAN_KEY, null) !== null; }
  pausedByPlayer(): boolean { return this.paused; }
  stopUntil(): number { return this.d.store.load(CANCEL_UNTIL_KEY, 0); }
  private retryAllowed(): boolean {
    const attempt = this.d.store.load<{ last: number; failures: number }>('imdb_attempt', { last: 0, failures: 0 });
    return !this.raw.refresh_retry_due || this.raw.refresh_retry_due(24, attempt.last || undefined, attempt.failures, this.d.nowSec() * 1000);
  }

  schedule(plan: ImdbPlan): void {
    if (this.meta.auto && !this.hasResume()) {
      this.d.store.save(RESUME_PLAN_KEY, plan);
      this.emit();
    }
  }

  /** Política automática (chamar em momentos ociosos). Devolve `true` se iniciou. */
  autoOutcome: AutoOutcome = 'empty';
  isAutoPending(): boolean { return this.autoQueuePending; }

  autoCheck(allowFull = true, minInitial = 0): boolean {
    this.autoOutcome = 'blocked';
    if (!this.meta.auto) { this.autoOutcome = 'empty'; return false; }
    if (this.state.running || this.autoQueuePending || this.d.store.load(CANCEL_UNTIL_KEY, 0) > this.d.nowSec() || this.d.autoAllowed?.() === false) return false;
    if (!this.retryAllowed()) return false;
    const resume = this.d.store.load<ImdbPlan | null>(RESUME_PLAN_KEY, null);
    if (resume) { if (resume.full && !allowFull) return false; this.automatic = true; this.autoOutcome = 'started'; void this.run(resume); return true; }
    const now = this.d.nowSec();
    const known = this.known();
    // Consulte a política com uma fila suficiente antes de percorrer o catálogo.
    // Se nem essa fila dispararia a passagem completa, seu tamanho real é irrelevante.
    const possible = autoPlan(this.raw, this.meta, allowFull ? AUTO_NEW_ITEMS : 0, known, now);
    if (possible.full && this.raw.imdb_queue_begin && this.raw.imdb_queue_step && this.raw.imdb_queue_result) {
      this.autoQueuePending = true;
      this.autoOutcome = 'pending';
      void this.checkAutoQueue(minInitial);
      return true;
    }
    const queue = possible.full ? this.queue() : 0;
    const p = possible.full ? autoPlan(this.raw, this.meta, this.meta.updatedAt <= 0 && queue < minInitial ? 0 : queue, known, now) : possible;
    if (planIsEmpty(this.raw, p)) { this.autoOutcome = possible.full && !allowFull ? 'blocked' : 'empty'; return false; }
    this.automatic = true;
    this.autoOutcome = 'started';
    void this.run(p);
    return true;
  }

  private async countQueueSliced(all = false): Promise<number> {
    if (!this.raw.imdb_queue_begin || !this.raw.imdb_queue_step || !this.raw.imdb_queue_result) return this.queue();
    const samples = new TimingSamples();
    try {
      timeSync('background.imdb.queue.begin', () => all && this.raw.imdb_queue_begin_all ? this.raw.imdb_queue_begin_all() : this.raw.imdb_queue_begin!());
      let more: boolean;
      do {
        if (this.ctl?.signal.aborted) throw new Error('cancelado');
        more = samples.sample(() => {
          const start = nowMs();
          let pending: boolean;
          do { pending = this.raw.imdb_queue_step!(8); } while (pending && nowMs() - start < 4);
          return pending;
        });
        if (more) await yieldToUi();
      } while (more);
      return timeSync('background.imdb.queue.result', () => this.raw.imdb_queue_result!());
    } finally { samples.flush('background.imdb.queue.step'); }
  }

  private async checkAutoQueue(minInitial: number): Promise<void> {
    try {
      const queue = await this.countQueueSliced();
      if (this.state.running || !this.meta.auto || this.stopUntil() > this.d.nowSec() || !this.retryAllowed() || this.d.autoAllowed?.() === false) { this.autoOutcome = 'blocked'; return; }
      const p = autoPlan(this.raw, this.meta, this.meta.updatedAt <= 0 && queue < minInitial ? 0 : queue, this.known(), this.d.nowSec());
      if (!planIsEmpty(this.raw, p)) { this.automatic = true; this.autoOutcome = 'started'; void this.run(p, queue); }
      else this.autoOutcome = this.meta.updatedAt <= 0 && queue > 0 && queue < minInitial ? 'blocked' : 'empty';
    } catch {
      this.autoOutcome = 'blocked';
      // Um catálogo ou estado alterado invalida a contagem: a próxima verificação recomeça.
    } finally { this.autoQueuePending = false; }
  }

  private async prepareFullJob(year: number): Promise<ImdbJobApi> {
    if (!this.raw.imdb_job_prepare_begin || !this.raw.imdb_job_prepare_step || !this.raw.imdb_job_prepare_finish) {
      return timeSync('background.imdb.job', () => this.raw.imdb_job(year));
    }
    const samples = new TimingSamples();
    try {
      timeSync('background.imdb.job.begin', () => this.raw.imdb_job_prepare_begin!(year));
      let more: boolean;
      do {
        if (this.ctl?.signal.aborted) throw new Error('cancelado');
        more = samples.sample(() => {
          const start = nowMs();
          let pending: boolean;
          do { pending = this.raw.imdb_job_prepare_step!(8); } while (pending && nowMs() - start < 4);
          return pending;
        });
        if (more) await yieldToUi();
      } while (more);
      return timeSync('background.imdb.job.finish', () => this.raw.imdb_job_prepare_finish!());
    } finally { samples.flush('background.imdb.job.step'); }
  }

  cancel(): void {
    this.paused = false;
    this.d.store.save(CANCEL_UNTIL_KEY, this.d.nowSec() + STOP_DELAY_SECS);
    this.ctl?.abort();
  }

  /** Interrupção da janela automática preserva o último arquivo processado. */
  interrupt(): void { if (this.state.running && this.stopUntil() <= this.d.nowSec()) { this.paused = true; this.ctl?.abort(); } }

  isAutomatic(): boolean { return this.automatic; }

  cancelAutomatic(): void {
    if (this.automatic) this.ctl?.abort();
  }

  private emit(): void {
    this.d.onChange?.();
  }

  private urlOf(i: number): string {
    const dir = this.d.localDir().trim();
    if (dir && this.d.net.dev) return this.d.net.devFileUrl(dir.replace(/[\\/]+$/, '') + '/' + IMDB_FILES[i]);
    return `${IMDB_BASE}/${IMDB_FILES[i]}`;
  }

  /** Executa um plano; os erros ficam em `state.error`. */
  async run(plan: ImdbPlan, queued?: number): Promise<void> {
    if (this.state.running) return;
    this.paused = false;
    if (!this.automatic) this.d.store.save(CANCEL_UNTIL_KEY, 0);
    this.ctl = cancellation();
    this.lastEmit = { at: 0, f: -1, m: -1 };
    this.state = { running: true, mode: plan.full ? 'full' : 'ratings', fraction: 0, matched: null, needed: 0, error: null, upToDate: false };
    if (this.d.persistResults !== false && (this.d.range || typeof XMLHttpRequest !== 'undefined')) this.d.store.save(RESUME_PLAN_KEY, plan);
    this.emit();
    try {
      if (this.d.runWorker) {
        const result = await this.d.runWorker(plan, { ...this.meta }, this.ctl.signal, fraction => this.setFraction(fraction), this.automatic);
        if (this.ctl.signal.aborted) throw new Error('cancelado');
        this.meta = { ...result.meta, auto: this.meta.auto };
        this.state.upToDate = result.unchanged;
        this.state.fraction = 1;
      } else {
        const now = this.d.nowSec();
        let didFull = false;
        const queue = plan.full ? (queued ?? await this.countQueueSliced(plan.redo)) : 0;
        if (plan.full && queue > 0) {
          await this.runFull(now, plan.redo);
          didFull = true;
        }
        if (plan.ratings && !didFull && (this.known() > 0 || this.d.persistResults === false)) await this.runRatings(now);
        else if (!didFull && !plan.ratings) this.state.upToDate = true;
      }
      await this.d.beforeWork?.();
      if (this.d.persistResults !== false) {
        const saved = this.state.upToDate ? this.d.store.save(META_KEY, this.meta) : await this.persist();
        if (!saved) throw new Error('Não foi possível guardar as notas; verifique o espaço disponível');
        this.d.store.save(RESUME_PLAN_KEY, null);
        await clearLegacyImdbDownloads(this.d.blobs);
        await this.d.blobs.delete(JOB_CHECKPOINT_KEY);
      }
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      this.state.error = msg.toLowerCase().includes('cancelado') ? null : msg;
      if (/guardar as notas|quota|cota/i.test(msg)) await clearImdbTemporaryData(this.d.blobs).catch(() => {});
      else await clearLegacyImdbDownloads(this.d.blobs).catch(() => {});
    } finally {
      this.state.running = false;
      this.state.mode = 'idle';
      this.ctl = null;
      this.automatic = false;
      this.emit();
    }
  }

  private lastEmit = { at: 0, f: -1, m: -1 };

  /** Progresso: avisa a interface só a cada 0,5% ou 500 ms (repintar a cada pedaço pesava na TV). */
  private setFraction(f: number, matched?: number | null, needed?: number): void {
    this.state.fraction = Math.max(0, Math.min(1, f));
    if (matched !== undefined) this.state.matched = matched;
    if (needed !== undefined) this.state.needed = needed;
    const matchFrac = this.state.matched !== null && this.state.needed > 0 ? this.state.matched / this.state.needed : 0;
    const t = nowMs();
    if (
      this.state.fraction < 1 &&
      this.state.fraction - this.lastEmit.f < 0.005 &&
      matchFrac - this.lastEmit.m < 0.005 &&
      t - this.lastEmit.at < 500
    ) {
      return;
    }
    this.lastEmit = { at: t, f: this.state.fraction, m: matchFrac };
    this.emit();
  }

  /** Faixas simultâneas (chave `imdb-segments` do armazenamento; padrão 2, máximo 3, 1 desliga). */
  private segments(): number {
    const n = clampSegments(this.d.store.load<number>(SEGMENTS_KEY, DEFAULT_SEGMENTS));
    // 3 faixas só fora do Modo leve (e quando o chamador informa isso): sem a informação, vale o padrão conservador.
    return this.d.light?.() === false ? n : Math.min(n, DEFAULT_SEGMENTS);
  }

  /** Faixas de 4 MB (chave imdb-chunk-mb = 4) também só fora do Modo leve; o padrão são 8 MB. */
  private chunkBytes(): number {
    return this.d.light?.() === false && Number(this.d.store.load<number>(CHUNK_KEY, 8)) === 4 ? 4 * 1024 * 1024 : RANGE_CHUNK;
  }

  /** `false` depois que o servidor mostrou não aceitar Range: não repete a sondagem a cada arquivo. */
  private segmentsOk: boolean | undefined;

  /**
   * Tenta o download segmentado só para o IMDb (nunca provedor de IPTV). Devolve `true` se baixou tudo;
   * `false` se o servidor não serve (nada foi entregue) e o fluxo único deve assumir.
   */
  private async pumpSegments(
    url: string,
    sink: (c: Uint8Array) => void,
    onBytes: (n: number, total: number) => void,
    onRes: ((r: ResponseLike) => void) | undefined,
    signal: AbortSignal,
  ): Promise<boolean> {
    const concurrency = this.segments();
    if (concurrency < 2 || this.segmentsOk === false || this.d.localDir().trim() || !(this.d.range || typeof XMLHttpRequest !== 'undefined')) return false;
    try {
      await pumpSegmented(this.d.net.resolve(url), sink, {
        range: this.d.range ?? xhrRange, concurrency, chunk: this.chunkBytes(), signal, onBytes,
        onHead: h => onRes?.(headResponse(h)),
      });
      this.segmentsOk = true;
      return true;
    } catch (error) {
      if (!(error instanceof SegmentedFallbackError)) {
        // Falha numa faixa além da primeira (prazo ou erro de rede): a rede não sustenta as conexões simultâneas. Esta
        // execução falha (já entregou bytes) e a nova tentativa usa o fluxo único. Cancelamento não conta.
        if (!signal.aborted) this.segmentsOk = false;
        throw error;
      }
      if (error.definitive) this.segmentsOk = false;
      return false;
    }
  }

  /** Entrega o recurso `url` ao `sink`: por faixas simultâneas quando a CDN deixa; senão por fluxo ou faixas de 8 MB. */
  private async pump(
    url: string,
    sink: (c: Uint8Array) => void,
    onBytes: (n: number, total: number) => void,
    onRes?: (r: ResponseLike) => void,
    sig?: AbortSignal,
    allowSegments = true,
  ): Promise<void> {
    const scope = networkScope(sig ?? this.ctl?.signal);
    const { signal, abort } = scope;
    try {
      if (allowSegments && await this.pumpSegments(url, sink, onBytes, onRes, signal)) return;
      const res = await networkWait(this.d.net.open(url, { signal }), abort, signal);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      onRes?.(res);
      if (res.body?.getReader) return await pumpStream(res, sink, { signal, onBytes, abort });
      const range = this.d.range ?? xhrRange;
      return await pumpRanges(this.d.net.resolve(url), sink, { range, signal, onBytes, abort });
    } finally { scope.close(); }
  }

  /**
   * Baixa `title.ratings` (~9 MB, em fluxo) só para os ids dados e devolve o JSON de atualizações
   * (para `tmdb_apply`). Usada pela confirmação pela capa; respeita a pasta local de DEV.
   */
  async ratingsFor(ids: string[], o: { signal?: AbortSignal; onFraction?: (f: number) => void } = {}): Promise<string> {
    const job = this.raw.imdb_ratings_job_for(JSON.stringify(ids));
    try {
      job.begin();
      await this.pump(
        this.urlOf(2),
        (c) => job.push(c),
        (n, total) => o.onFraction?.(Math.min(1, n / (total || IMDB_APPROX[2]))),
        undefined,
        o.signal,
        false, // ~9 MB: uma sondagem a mais não compensa
      );
      job.end();
      return job.finish();
    } finally {
      job.free?.();
    }
  }

  private async runFull(now: number, redo = false): Promise<void> {
    let signature = this.meta.signature;
    const job = await this.prepareFullJob(new Date(now * 1000).getFullYear());
    try {
      const hasMatched = typeof job.matched === 'function';
      const needed = typeof job.needed === 'function' ? job.needed() : this.queue();
      this.state.needed = needed;
      this.state.matched = hasMatched ? 0 : null;
      const totals = [...IMDB_APPROX];
      const sum = () => totals.reduce((a, b) => a + b, 0);
      const savedFiles: { validator: string; total: number }[] = [];
      let start = 0;
      const checkpoint = this.d.checkpointStore;
      if (checkpoint && job.restore_checkpoint && !this.d.localDir().trim() && (this.d.range || typeof XMLHttpRequest !== 'undefined')) {
        let restored = false;
        try {
          const raw = await checkpoint.get(JOB_CHECKPOINT_KEY);
          if (raw && raw.length <= CHECKPOINT_LIMIT) {
            const saved = JSON.parse(new TextDecoder().decode(raw)) as { job: string; files: { validator: string; total: number }[] };
            if (!Array.isArray(saved.files) || saved.files.length < 1 || saved.files.length > 2) throw new Error('checkpoint inválido');
            for (let i = 0; i < saved.files.length; i++) {
              if (this.ctl?.signal.aborted) throw new Error('cancelado');
              const expected = saved.files[i];
              if (!expected.validator || !Number.isSafeInteger(expected.total) || expected.total <= 0) throw new Error('checkpoint sem versão');
              const probe = await (this.d.range ?? xhrRange)(this.d.net.resolve(this.urlOf(i)), 0, 0, this.ctl?.signal);
              if (probe.status !== 206 || probe.start !== 0 || probe.validator !== expected.validator || probe.total !== expected.total) throw new Error('arquivo alterado');
            }
            start = job.restore_checkpoint(saved.job);
            restored = true;
            if (start !== saved.files.length) throw new Error('checkpoint incompatível');
            savedFiles.push(...saved.files);
          }
        } catch (error) {
          if (this.ctl?.signal.aborted) throw error;
          await checkpoint.delete(JOB_CHECKPOINT_KEY).catch(() => {});
          if (restored) throw error;
        }
      }
      for (let i = start; i < 3; i++) {
        job.begin(i);
        const before = totals.slice(0, i).reduce((a, b) => a + b, 0);
        const onBytes = (n: number, total: number) => {
          if (total > 0) totals[i] = total;
          const matched = hasMatched ? job.matched!() : null;
          this.setFraction((before + Math.min(n, totals[i])) / sum(), matched, needed);
        };
        let fileSignature = '';
        let fileValidator = '';
        let fileTotal = 0;
        await this.pump(this.urlOf(i), c => job.push(c), onBytes, r => {
          fileSignature = signatureOf(r);
          const etag = r.headers.get('etag') ?? '';
          fileValidator = etag && !/^W\//i.test(etag) ? etag : (r.headers.get('last-modified') ?? '');
          fileTotal = Number(r.headers.get('content-length') ?? 0) || 0;
        });
        if (i === 2) signature = fileSignature;
        if (this.ctl?.signal.aborted) throw new Error('cancelado');
        timeSync('background.imdb.end', () => job.end());
        if (checkpoint && !this.d.localDir().trim() && i < 2 && job.checkpoint && fileValidator && fileTotal > 0 && savedFiles.length === i) {
          savedFiles[i] = { validator: fileValidator, total: fileTotal };
          try {
            const json = JSON.stringify({ files: savedFiles, job: job.checkpoint() });
            const bytes = new TextEncoder().encode(json);
            if (bytes.length > CHECKPOINT_LIMIT) throw new Error('checkpoint excede o limite');
            await checkpoint.put(JOB_CHECKPOINT_KEY, bytes);
          } catch { await checkpoint.delete(JOB_CHECKPOINT_KEY).catch(() => {}); }
        }
        await yieldToUi();
        const matched = hasMatched ? job.matched!() : null;
        this.setFraction((before + totals[i]) / sum(), matched, needed);
      }
      await yieldToUi();
      if (this.ctl?.signal.aborted) throw new Error('cancelado');
      if (job.finish_begin && job.finish_step && this.raw.imdb_reserve_seen) {
        timeSync('background.imdb.resolve.begin', () => job.finish_begin!(now));
        const batches: string[] = [];
        const samples = new TimingSamples();
        let more: boolean;
        do {
          more = samples.sample(() => {
            const start = nowMs();
            let pending: boolean;
            do {
              const part = JSON.parse(job.finish_step!(8)) as { more: boolean; result: { records: unknown[]; processed: unknown[] } };
              if (part.result.records.length || part.result.processed.length) batches.push(JSON.stringify(part.result));
              pending = part.more;
            } while (pending && nowMs() - start < 4);
            return pending;
          });
          if (more) await yieldToUi();
        } while (more);
        samples.flush('background.imdb.resolve.step');
        if (redo) this.raw.imdb_clear();
        timeSync('background.imdb.merge.reserve', () => this.raw.imdb_reserve_seen!(needed));
        const merges = new TimingSamples();
        let offset = 0;
        while (offset < batches.length) {
          if (this.ctl?.signal.aborted) throw new Error('cancelado');
          merges.sample(() => {
            const start = nowMs();
            do { const batch = batches[offset++]; if (this.raw.imdb_merge_at) this.raw.imdb_merge_at(batch, now); else this.raw.imdb_merge(batch); } while (offset < batches.length && nowMs() - start < 4);
          });
          if (offset < batches.length) await yieldToUi();
        }
        merges.flush('background.imdb.merge.step');
      } else {
        const json = timeSync('background.imdb.resolve', () => job.finish(now));
        if (redo) this.raw.imdb_clear();
        timeSync('background.imdb.merge', () => this.raw.imdb_merge_at ? this.raw.imdb_merge_at(json, now) : this.raw.imdb_merge(json));
      }
    } finally {
      job.free?.();
    }
    this.meta.signature = signature;
    this.meta.fullAt = now;
    this.meta.checkedAt = now;
    this.meta.updatedAt = now;
    this.state.fraction = 1;
  }

  private async runRatings(now: number): Promise<void> {
    this.state.mode = 'ratings';
    const scope = networkScope(this.ctl?.signal);
    const { signal, abort } = scope;
    try {
    const local = !!this.d.localDir().trim() && this.d.net.dev;
    const headers: Record<string, string> = {};
    const [etag, lm] = this.meta.signature.split('|');
    if (!local && etag) headers['If-None-Match'] = etag;
    else if (!local && lm) headers['If-Modified-Since'] = lm;
    const url = this.urlOf(2);
    const res = await networkWait(this.d.net.open(url, { signal, headers }), abort, signal);
    if (res.status === 304) {
      this.meta.checkedAt = now;
      this.state.upToDate = true;
      this.state.fraction = 1;
      return;
    }
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const job = this.raw.imdb_ratings_job();
    try {
      job.begin();
      const onBytes = (n: number, total: number) => this.setFraction(n / (total || IMDB_APPROX[2]));
      if (res.body?.getReader) await pumpStream(res, (c) => job.push(c), { signal, onBytes, abort });
      else await pumpRanges(this.d.net.resolve(url), (c) => job.push(c), { range: this.d.range ?? xhrRange, signal, onBytes, abort });
      await this.d.beforeWork?.();
      job.end();
      await this.d.beforeWork?.();
      timeSync('background.imdb.apply', () => this.raw.imdb_apply_updates(job.finish()));
    } finally {
      job.free?.();
    }
    this.meta.signature = signatureOf(res);
    this.meta.checkedAt = now;
    this.meta.updatedAt = now;
    this.state.fraction = 1;
    } finally { scope.close(); }
  }
}
