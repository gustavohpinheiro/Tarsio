// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Confirmação pela capa (TMDb), opcional: itens com capa do TMDb (`image.tmdb.org/t/p/<tam>/<arquivo>`)
 * cujo casamento só pelo IMDb é incerto são conferidos: busca no TMDb pelo título, compara o arquivo
 * da capa e, achando, pega o `imdb_id` (`/movie/{id}?append_to_response=external_ids`). A NOTA continua
 * vindo dos dados do IMDb. Sem chave nada muda.
 *
 * A lógica de cada item (que caminho consultar, como comparar) fica no núcleo (`TmdbSession`); aqui
 * só há rede (mesma camada `Net` do app: DNS/proxy), limite de taxa, tentativas e persistência.
 *
 * Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.
 */

import type { BlobStore, Secrets, Store } from './storage';
import type { ImdbManager } from './imdb';
import { abortable, cancellation, type Net } from './net';
import type { Core } from './engine';
import type { AutoOutcome, EngineApi, MediaMetadata } from '../types';
import { tr } from '../ui/strings';
import { diagnosticKey } from './errors';
import { recordTiming, timeSync, TimingSamples } from './timings';
import { yieldToUi } from './imdb';
import { isRelayConfigured } from './relay';

const SERVER_KEY = '__tarsio_server__';

export const TMDB_API = 'https://api.themoviedb.org/3';
export const TMDB_SITE = 'https://www.themoviedb.org';
export const TMDB_ATTRIBUTION = 'Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.';
export function avatarSearchPath(query: string): string { return '/search/multi?query=' + encodeURIComponent(query); }
export function personCreditsPath(id: number, lang: string): string { return `/person/${id}/combined_credits?language=${encodeURIComponent(lang)}`; }
/** Chave no armazenamento de segredos (o mesmo das senhas Xtream; nunca nas preferências). */
export const SECRET_REF = 'tmdb:key';
const METADATA_BLOB_KEY = 'metadata-cache';
/** Segundos por item na primeira conferência (≈ pedidos por item ÷ limite de taxa). */

export interface TmdbMeta {
  /** Conferir sozinho depois de atualizar as notas. */
  auto: boolean;
  /** Verificar todos pela capa (inclui casamentos `ano`/`único`). */
  all: boolean;
}

export const DEFAULT_TMDB_META: TmdbMeta = { auto: true, all: false };

export type TmdbPhase = 'idle' | 'checking' | 'ratings';

export interface TmdbState {
  running: boolean;
  phase: TmdbPhase;
  done: number;
  total: number;
  confirmed: number;
  error: string | null;
}

export interface TmdbCounts {
  confirmed: number;
  checked: number;
  unapplied: number;
}

export interface TmdbQueueItem {
  k: string;
  key: string;
  title: string;
  year?: number | null;
  poster: string;
}

type TmdbRules = Pick<EngineApi, 'tmdb_estimate_secs' | 'tmdb_retry_secs' | 'tmdb_rate_step'>;
export function estimateSecs(core: TmdbRules, n: number): number { return core.tmdb_estimate_secs(n); }
/** A casca interpreta a data HTTP; o núcleo calcula o atraso limitado. */
export function retryDelaySecs(core: TmdbRules, header: string | null, attempt: number): number {
  const n = header == null ? NaN : Number(header);
  let after: number | null = Number.isFinite(n) && n >= 0 ? n : null;
  if (after === null && header) {
    const t = Date.parse(header);
    if (Number.isFinite(t)) after = (t - Date.now()) / 1000;
  }
  return core.tmdb_retry_secs(after, attempt, true);
}

export type SleepFn = (ms: number, signal?: AbortSignal) => Promise<void>;

export const realSleep: SleepFn = (ms, signal) =>
  new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(new Error('cancelado'));
    const onAbort = () => {
      clearTimeout(t);
      reject(new Error('cancelado'));
    };
    const t = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', onAbort);
  });

/** Balde de fichas: no máximo `perSec` pedidos por segundo, somando todos os trabalhadores. */
export class RateLimiter {
  private tokens: number;
  private last: number;
  private nextSlow = 0;

  constructor(
    private readonly core: TmdbRules,
    private readonly perSec: number,
    private readonly now: () => number = () => Date.now(),
    private readonly sleep: SleepFn = realSleep,
  ) {
    this.tokens = perSec;
    this.last = now();
  }

  async take(signal?: AbortSignal): Promise<void> {
    for (;;) {
      if (signal?.aborted) throw new Error('cancelado');
      const t = this.now();
      if (this.perSec < 1) {
        if (t >= this.nextSlow) { this.nextSlow = t + 1000 / this.perSec; return; }
        await this.sleep(this.nextSlow - t, signal);
        continue;
      }
      const step = JSON.parse(this.core.tmdb_rate_step(this.perSec, this.tokens, this.last, t)) as { tokens: number; wait_ms: number };
      this.tokens = step.tokens;
      this.last = t;
      if (step.wait_ms === 0) return;
      await this.sleep(step.wait_ms, signal);
    }
  }
}

/** A chave foi recusada (401): aborta a execução inteira. */
class TmdbAuthError extends Error { constructor(message: string, readonly code = 'unknown') { super(message); } }
/** Esgotou as tentativas deste item: ele é pulado (não é gravado, tenta de novo na próxima vez). */
class TmdbSkip extends Error { constructor(message: string, readonly code = 'unknown', readonly transient = false) { super(message); } }

type Reply = { status: 'ok'; body: string } | { status: 'missing'; code: string };

export interface TmdbDeps {
  core: Core;
  net: Net;
  store: Store;
  imdb: ImdbManager;
  blobs?: BlobStore;
  nowSec: () => number;
  onChange?: () => void;
  /** Chave embutida no build (menor prioridade que a chave do usuário). */
  embeddedKey?: string;
  relayUrl?: string;
  /** Substituíveis nos testes. */
  sleep?: SleepFn;
  ratePerSec?: number;
  workers?: number;
  autoAllowed?: () => boolean;
}

const META_KEY = 'tmdb';
const RESUME_KEY = 'tmdb-resume';
const RESUME_FORCE_KEY = 'tmdb-resume-force';
const CANCEL_UNTIL_KEY = 'tmdb-cancel-until';
const READY_KEY = 'tmdb-ready-at';
const RETRY_KEY = 'tmdb-retry-at';
const OUTAGE_KEY = 'tmdb-outage-since';
const OUTAGE_COUNT_KEY = 'tmdb-outage-count';
const OUTAGE_LAST_KEY = 'tmdb-outage-last';
const RETRY_COUNT_KEY = 'tmdb-retry-count';
const RETRY_STEPS = [900, 3600, 21600, 86400];
const OUTAGE_FALLBACK_SECS = 3 * 86400;

/** Tira URLs e a chave de um texto de erro (nada disso vai para a tela nem para o console). */
export function scrub(msg: string, key: string): string {
  let s = msg;
  if (key) s = s.split(key).join('…');
  return s.replace(/https?:\/\/\S+/gi, '…').replace(/api_key=[^&\s]*/gi, 'api_key=…');
}

export class TmdbManager {
  state: TmdbState = { running: false, phase: 'idle', done: 0, total: 0, confirmed: 0, error: null };
  meta: TmdbMeta;
  private ctl: { signal: AbortSignal; abort(): void } | null = null;
  private autoQueuePending = false;
  private paused = false;
  private flushInFlight: Promise<void> = Promise.resolve();
  /** `rec` já em JSON (texto): o `ph` é um i64 de 64 bits e perderia precisão num JSON.parse/stringify. */
  private pending: string[] = [];
  /** A chave foi recusada nesta sessão: a conferência automática não insiste. */
  private authFailed = false;
  private userAuthFailed = false;
  private embeddedAuthFailed = false;
  private readonly sleep: SleepFn;
  private scanSuccess = 0;
  private transientFailures = 0;
  private readonly embeddedKey: string;
  private readonly relayUrl: string;
  private readonly serverLimiter: RateLimiter;
  private readonly detailLimiter: RateLimiter;
  private readonly personCredits = new Map<string, string>();
  private readonly pendingDetails = new Map<string, { controller: AbortController; promise: Promise<MediaMetadata | null>; users: number }>();
  private readonly limits: { workers: number; rate: number; detail_rate: number; flush: number; tries: number; steps: number };

  constructor(private readonly d: TmdbDeps) {
    this.limits = JSON.parse(d.core.raw.tmdb_default_limits());
    this.meta = { ...DEFAULT_TMDB_META, ...d.store.load<Partial<TmdbMeta>>(META_KEY, {}) };
    this.sleep = d.sleep ?? realSleep;
    this.embeddedKey = (d.embeddedKey ?? '').trim();
    const relay = d.relayUrl ?? ((import.meta.env.VITE_RELAY_URL as string | undefined) || '');
    this.relayUrl = isRelayConfigured(relay) ? relay.replace(/\/$/, '') : '';
    this.serverLimiter = new RateLimiter(d.core.raw, d.ratePerSec ?? 0.4, undefined, this.sleep);
    this.detailLimiter = new RateLimiter(d.core.raw, d.ratePerSec ?? this.limits.detail_rate, undefined, this.sleep);
  }

  private get raw(): EngineApi {
    return this.d.core.raw;
  }

  /** O núcleo carregado sabe conferir pela capa (builds antigos do wasm não sabem). */
  get supported(): boolean {
    return typeof this.d.core.tmdbSession === 'function' && typeof this.raw.tmdb_queue_json === 'function';
  }

  // ------------------------------------------------------------------ chave

  private secrets(): Secrets {
    return this.d.store.load<Secrets>('secrets', {});
  }

  private userKey(): string {
    return (this.secrets()[SECRET_REF] ?? '').trim();
  }

  private detailKey(): string {
    const uk = this.userKey();
    if (uk && !this.userAuthFailed) return uk;
    if (this.relayUrl) return SERVER_KEY;
    if (this.embeddedKey && !this.embeddedAuthFailed) return this.embeddedKey;
    return '';
  }

  hasUserKey(): boolean {
    return this.userKey() !== '';
  }

  hasEmbeddedKey(): boolean {
    return this.embeddedKey !== '';
  }

  /** A varredura usa a chave pessoal ou o servidor configurado. */
  hasKey(): boolean {
    return this.hasUserKey() || !!this.relayUrl;
  }

  async searchAvatar(query: string): Promise<{ label: string; path: string }[]> {
    const key = this.detailKey();
    if (!key) return [];
    if (this.userAuthFailed) throw new Error(tr('tmdb.key_rejected'));
    try {
      const result = await this.request(avatarSearchPath(query), key, undefined, 1, this.detailLimiter);
      if (result.status !== 'ok') return [];
      return (JSON.parse(this.raw.avatar_search_results(result.body)) as [string, string][]).map(([label, path]) => ({ label, path }));
    } catch (e) {
      if (e instanceof TmdbAuthError) this.userAuthFailed = true;
      throw e;
    }
  }

  /** Detalhes sob demanda podem usar a chave do usuário ou a embutida. */
  hasDetailKey(): boolean {
    return this.detailKey() !== '';
  }

  private scrubSafe(msg: string, activeKey: string): string {
    let s = scrub(msg, activeKey);
    if (this.embeddedKey) s = scrub(s, this.embeddedKey);
    const uk = this.userKey();
    if (uk) s = scrub(s, uk);
    return s;
  }

  setKey(key: string): void {
    const k = key.trim();
    if (!k) return this.clearKey();
    const s = this.secrets();
    s[SECRET_REF] = k;
    this.d.store.save('secrets', s);
    this.userAuthFailed = false;
    this.authFailed = false;
    this.state.error = null;
    this.emit();
  }

  clearKey(): void {
    const s = this.secrets();
    delete s[SECRET_REF];
    this.d.store.save('secrets', s);
    this.userAuthFailed = false;
    this.authFailed = false;
    this.emit();
  }

  /** `GET /configuration` com a chave dada (ou a do usuário/embutida); não grava nada. */
  async testKey(key?: string): Promise<{ ok: boolean; error?: string }> {
    const k = (key ?? this.detailKey()).trim();
    if (!k) return { ok: false, error: tr('tmdb.key_empty') };
    try {
      const result = await this.request('/configuration', k, undefined, 1);
      if (result.status !== 'ok') return { ok: false, error: `${tr('tmdb.net_error')} [${result.code}]` };
      const data: unknown = JSON.parse(result.body);
      if (!data || typeof data !== 'object' || Array.isArray(data)) throw new Error('invalid');
      return { ok: true };
    } catch (e) {
      if (e instanceof TmdbAuthError) return { ok: false, error: `${tr('tmdb.key_rejected')} [${e.code}]` };
      return { ok: false, error: `${tr('tmdb.net_error')} [${e instanceof TmdbSkip ? e.code : 'unknown'}]` };
    }
  }

  // ---------------------------------------------------------- estado/contagens

  setAuto(on: boolean): void {
    this.meta.auto = on;
    this.d.store.save(META_KEY, this.meta);
  }

  setAll(on: boolean): void {
    this.meta.all = on;
    this.d.store.save(META_KEY, this.meta);
  }

  queueItems(all: boolean): TmdbQueueItem[] {
    if (!this.supported) return [];
    try {
      return timeSync('background.tmdb.queue', () => JSON.parse(this.raw.tmdb_queue_json(all))) as TmdbQueueItem[];
    } catch {
      return [];
    }
  }

  queueCount(all: boolean = this.meta.all): number {
    return this.queueItems(all).length;
  }

  estimateSecs(n: number): number {
    return estimateSecs(this.raw, n);
  }

  get counts(): TmdbCounts {
    if (!this.supported) return { confirmed: 0, checked: 0, unapplied: 0 };
    try {
      return JSON.parse(this.raw.tmdb_counts_json()) as TmdbCounts;
    } catch {
      return { confirmed: 0, checked: 0, unapplied: 0 };
    }
  }

  cancel(): void {
    this.paused = false;
    this.d.store.save(CANCEL_UNTIL_KEY, this.d.nowSec() + 3600);
    this.ctl?.abort();
  }

  interrupt(): void { if (this.state.running && this.stopUntil() <= this.d.nowSec()) { this.paused = true; this.ctl?.abort(); } }
  schedule(): void {
    if (this.meta.auto && this.hasKey() && !this.state.running) {
      this.d.store.save(RESUME_KEY, true);
      this.emit();
    }
  }
  hasResume(): boolean { return this.d.store.load(RESUME_KEY, false); }
  pausedByPlayer(): boolean { return this.paused; }
  stopUntil(): number { return this.d.store.load(CANCEL_UNTIL_KEY, 0); }
  readyAt(): number { return this.d.store.load(READY_KEY, 0); }

  /** A reserva grande só pode antecipar a política depois de indisponibilidade persistente. */
  canUseImdbFallback(): boolean {
    if (!this.meta.auto || !this.hasKey()) return true;
    const since = this.d.store.load(OUTAGE_KEY, 0);
    return since ? this.d.store.load(OUTAGE_COUNT_KEY, 0) >= 2 && this.d.store.load(OUTAGE_LAST_KEY, 0) - since >= OUTAGE_FALLBACK_SECS : !this.state.error;
  }

  private emit(): void {
    this.d.onChange?.();
  }

  /** Política automática (momentos ociosos): só com chave do usuário. Devolve `true` se iniciou. */
  autoCheck(): boolean {
    this.autoOutcome = 'blocked';
    if (this.d.autoAllowed?.() === false || this.d.store.load(CANCEL_UNTIL_KEY, 0) > this.d.nowSec() || this.d.store.load(RETRY_KEY, 0) > this.d.nowSec()) return false;
    // sem chave, desligado ou sem suporte: não há o que conferir (a chave de manutenção muda se isso mudar)
    if (!this.supported || !this.hasKey() || !this.meta.auto) { this.autoOutcome = 'empty'; return false; }
    const preflight = this.raw.tmdb_auto_eligible(this.supported, this.state.running || this.autoQueuePending, this.authFailed || this.userAuthFailed, this.hasKey(), this.meta.auto, true, false, 1, 0);
    if (!preflight) return false;
    const im = this.d.imdb;
    const eligible = (queue: number, unapplied: number) => this.raw.tmdb_auto_eligible(this.supported, this.state.running, this.authFailed || this.userAuthFailed, this.hasKey(), this.meta.auto, true, im.state.running, queue, unapplied);
    // Não calcula fila nem contagens enquanto o IMDb impede a varredura.
    if (!eligible(1, 0)) return false;
    if (this.raw.tmdb_queue_begin && this.raw.tmdb_queue_step) {
      this.autoQueuePending = true;
      this.autoOutcome = 'pending';
      void this.checkAutoQueue();
      return true;
    }
    const queue = this.queueCount(this.meta.all);
    // A fila não vazia já basta: consultar contagens pode percorrer todo o catálogo.
    const unapplied = queue > 0 ? 0 : this.counts.unapplied;
    if (!eligible(queue || (this.hasResume() ? 1 : 0), unapplied)) { this.autoOutcome = 'empty'; return false; }
    this.autoOutcome = 'started';
    void this.run(false);
    return true;
  }

  /** Resultado da última avaliação automática (`pending` enquanto a fila é medida). */
  autoOutcome: AutoOutcome = 'empty';

  /** Identificador estável da chave usada (nunca a chave em si), para invalidar a marca de manutenção. */
  keyId(): string {
    const uk = this.userKey();
    let hash = 2166136261;
    const value = uk + '|' + (this.relayUrl ? 'relay' : '');
    for (let i = 0; i < value.length; i++) hash = Math.imul(hash ^ value.charCodeAt(i), 16777619);
    return (uk || this.relayUrl ? (hash >>> 0).toString(16) : '');
  }

  isAutoPending(): boolean { return this.autoQueuePending; }

  /** Refaz a identificação pelo TMDb quando há acesso configurado. */
  async redoForImdb(): Promise<boolean> {
    if (!this.supported || !this.hasKey() || this.state.running) return false;
    await this.run(true);
    if (this.state.error && this.authFailed && this.relayUrl) await this.run(false, undefined, SERVER_KEY);
    return true;
  }

  /** Tenta identificar primeiro os itens novos, antes de baixar as bases grandes do IMDb. */
  async startBeforeImdb(wait = false): Promise<boolean> {
    this.autoOutcome = 'blocked';
    if (!this.supported || !this.hasKey() || !this.meta.auto) { this.autoOutcome = 'empty'; return false; }
    if (this.state.running || this.autoQueuePending || this.d.imdb.state.running || this.authFailed || this.userAuthFailed || this.d.autoAllowed?.() === false || this.stopUntil() > this.d.nowSec() || this.d.store.load(RETRY_KEY, 0) > this.d.nowSec()) return false;
    this.autoQueuePending = true;
    this.autoOutcome = 'pending';
    try {
      const queue = await this.queueItemsSliced(this.meta.all || this.d.store.load(RESUME_FORCE_KEY, false));
      if (!queue.length && !this.counts.unapplied) { this.autoOutcome = this.hasResume() ? 'blocked' : 'empty'; return false; }
      if (this.d.autoAllowed?.() === false) { this.autoOutcome = 'blocked'; return false; }
      this.autoOutcome = 'started';
      if (wait) await this.run(false, queue);
      else void this.run(false, queue);
      return true;
    } catch (e) {
      this.autoOutcome = 'blocked';
      throw e;
    } finally { this.autoQueuePending = false; }
  }

  private async queueItemsSliced(all: boolean): Promise<TmdbQueueItem[]> {
    if (!this.raw.tmdb_queue_begin || !this.raw.tmdb_queue_step) return this.queueItems(all);
    timeSync('background.tmdb.queue.begin', () => this.raw.tmdb_queue_begin!(all));
    const samples = new TimingSamples();
    const items: TmdbQueueItem[] = [];
    try {
      let more: boolean;
      do {
        more = samples.sample(() => {
          const start = performance.now();
          let pending: boolean;
          do {
            const part = JSON.parse(this.raw.tmdb_queue_step!(8)) as { more: boolean; items: TmdbQueueItem[] };
            items.push(...part.items);
            pending = part.more;
          } while (pending && performance.now() - start < 4);
          return pending;
        });
        if (more) await yieldToUi();
      } while (more);
      return items;
    } finally { samples.flush('background.tmdb.queue.step'); }
  }

  private async checkAutoQueue(): Promise<void> {
    try {
      const all = this.meta.all || this.d.store.load(RESUME_FORCE_KEY, false);
      const queue = await this.queueItemsSliced(all);
      const im = this.d.imdb;
      const unapplied = queue.length > 0 ? 0 : this.counts.unapplied;
      if (this.d.autoAllowed?.() === false || this.d.store.load(CANCEL_UNTIL_KEY, 0) > this.d.nowSec() || this.d.store.load(RETRY_KEY, 0) > this.d.nowSec() || all !== (this.meta.all || this.d.store.load(RESUME_FORCE_KEY, false)) || this.state.running || im.state.running || this.authFailed || this.userAuthFailed) { this.autoOutcome = 'blocked'; return; }
      if (!this.raw.tmdb_auto_eligible(this.supported, this.state.running, this.authFailed || this.userAuthFailed, this.hasKey(), this.meta.auto, true, im.state.running, queue.length || (this.hasResume() ? 1 : 0), unapplied)) { this.autoOutcome = 'empty'; return; }
      this.autoOutcome = 'started';
      void this.run(false, queue);
    } catch {
      this.autoOutcome = 'blocked';
      // O catálogo ou as notas podem mudar durante a contagem; tenta no próximo ciclo.
    } finally { this.autoQueuePending = false; }
  }

  // ------------------------------------------------------------------ rede

  /**
   * GET na API do TMDb com a chave (parâmetro `api_key`, ou `Authorization: Bearer` se a chave for um
   * token v4 `eyJ…`). 200 devolve o texto; 404 `missing`; 401 aborta tudo; 429 espera `Retry-After`;
   * o resto tem recuo exponencial e, esgotado, `TmdbSkip`. Nenhuma mensagem leva URL ou chave.
   */
  private async request(path: string, key: string, signal: AbortSignal | undefined, tries: number = this.limits.tries, limiter?: RateLimiter): Promise<Reply> {
    const server = key === SERVER_KEY;
    const bearer = key.startsWith('eyJ');
    const scan = server && !!limiter && limiter !== this.detailLimiter;
    const url = server ? this.relayUrl + '/tmdb' + path + (scan ? (path.indexOf('?') >= 0 ? '&' : '?') + 'tarsio_class=scan' : '') : TMDB_API + path + (bearer ? '' : (path.indexOf('?') >= 0 ? '&' : '?') + 'api_key=' + encodeURIComponent(key));
    const headers: Record<string, string> = bearer ? { Authorization: 'Bearer ' + key, Accept: 'application/json' } : { Accept: 'application/json' };
    let code = 'unknown';
    let status = 0;
    for (let attempt = 0; attempt < tries; attempt++) {
      if (signal?.aborted) throw new Error('cancelado');
      if (scan) await this.serverLimiter.take(signal);
      else if (limiter) await limiter.take(signal);
      status = 0;
      let retryAfter: string | null = null;
      let body = '';
      try {
        const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
        const abort = () => ctl?.abort();
        signal?.addEventListener('abort', abort);
        let timer: ReturnType<typeof setTimeout> | undefined;
        try {
          const work = async () => {
            const res = await this.d.net.open(url, { signal: ctl?.signal ?? signal, headers });
            status = res.status;
            retryAfter = res.headers.get('retry-after');
            if (status === 200 || res.ok) {
              const limit = 8 * 1024 * 1024;
              if (Number(res.headers.get('content-length')) > limit) throw new Error('resposta grande demais');
              const reader = res.body?.getReader?.();
              if (reader) {
                const parts: Uint8Array[] = [];
                let size = 0;
                for (;;) {
                  const part = await reader.read();
                  if (part.done) break;
                  if (part.value) { size += part.value.length; if (size > limit) throw new Error('resposta grande demais'); parts.push(part.value); }
                }
                const bytes = new Uint8Array(size);
                let offset = 0;
                for (const part of parts) { bytes.set(part, offset); offset += part.length; }
                body = new TextDecoder('utf-8').decode(bytes);
              } else {
                const bytes = await res.arrayBuffer();
                if (bytes.byteLength > limit) throw new Error('resposta grande demais');
                body = new TextDecoder('utf-8').decode(bytes);
              }
            }
          };
          await Promise.race([abortable(work(), signal), new Promise<never>((_, reject) => {
            timer = setTimeout(() => { reject(new Error('tempo esgotado')); abort(); }, 30_000);
          })]);
        } catch (error) { abort(); throw error;
        } finally {
          if (timer !== undefined) clearTimeout(timer);
          signal?.removeEventListener('abort', abort);
        }
      } catch (error) {
        if (signal?.aborted) throw new Error('cancelado');
        code = diagnosticKey(this.raw, error instanceof Error ? error.message : String(error)) ?? 'unknown';
        status = 0; // falha de rede: tenta de novo com recuo
      }
      if (status) code = diagnosticKey(this.raw, `HTTP ${status}`) ?? (status === 401 ? 'auth' : 'unknown');
      const decision = this.raw.tmdb_response(status, false, attempt, tries);
      if (decision === 'ok') return { status: 'ok', body };
      if (decision === 'missing' || (server && (status === 400 || status === 422))) return { status: 'missing', code };
      if (decision === 'auth') throw new TmdbAuthError(tr('tmdb.key_rejected'), code);
      if (decision === 'skip') break;
      const secs = decision === 'throttle' ? retryDelaySecs(this.raw, retryAfter, attempt) : this.raw.tmdb_retry_secs(null, attempt, false);
      await this.sleep(secs * 1000, signal);
    }
    throw new TmdbSkip('falha', code, status === 0 || status === 429 || status >= 500);
  }

  // ------------------------------------------------------------------- run

  /** Confere os itens da fila (somente chave do usuário; `force` esquece as conferências antes). */
  async run(force = false, preparedQueue?: TmdbQueueItem[], keyOverride?: string): Promise<void> {
    if (this.state.running) return;
    const key = keyOverride ?? (this.userKey() || (this.relayUrl ? SERVER_KEY : ''));
    if (!this.supported || !key) return;
    this.paused = false;
    this.d.store.save(CANCEL_UNTIL_KEY, 0);
    this.d.store.save(RETRY_KEY, 0);
    this.d.store.save(RESUME_KEY, true);
    if (force) this.d.store.save(RESUME_FORCE_KEY, true);
    this.ctl = cancellation();
    this.state = { running: true, phase: 'checking', done: 0, total: 0, confirmed: 0, error: null };
    this.pending = [];
    this.scanSuccess = 0;
    this.transientFailures = 0;
    this.emit();
    let err: unknown = null;
    try {
      if (force) this.raw.tmdb_clear();
      const queue = preparedQueue ?? await this.queueItemsSliced(force || this.meta.all || this.d.store.load(RESUME_FORCE_KEY, false));
      this.state.total = queue.length;
      this.emit();
      await this.checkAll(queue, key);
    } catch (e) {
      err = e;
    }
    // o que já foi conferido fica guardado mesmo se a execução parou no meio
    try {
      await this.flush();
    } catch (e) {
      err = err ?? e;
    }
    if (!err && this.ctl.signal.aborted) err = new Error('cancelado');
    const cancelled = err instanceof Error && err.message === 'cancelado';
    if (err && !cancelled && this.scanSuccess === 0 && this.transientFailures > 0) {
      try {
        const path = key === SERVER_KEY ? '/configuration?tarsio_probe=1' : '/configuration';
        const probe = await this.request(path, key, this.ctl.signal, 1, this.serverLimiter);
        if (probe.status === 'ok') this.scanSuccess++;
      } catch { /* a indisponibilidade continua sem confirmação de serviço */ }
    }
    if (!err || !this.paused) {
      try {
        await this.ratingsPhase(!!err);
      } catch (e) {
        err = err ?? e;
      }
    }
    if (err) {
      if (err instanceof TmdbAuthError) {
        this.authFailed = true;
        this.state.error = `${tr('tmdb.key_rejected')} [${err.code}]`;
      } else {
        const msg = err instanceof Error ? err.message : String(err);
        this.state.error = msg === 'cancelado' ? null : this.scrubSafe(msg, key);
      }
      if (!cancelled) {
        const attempts = this.d.store.load(RETRY_COUNT_KEY, 0) + 1;
        this.d.store.save(RETRY_COUNT_KEY, attempts);
        this.d.store.save(RETRY_KEY, this.d.nowSec() + RETRY_STEPS[Math.min(attempts - 1, RETRY_STEPS.length - 1)]);
        if (this.scanSuccess > 0) {
          this.d.store.save(OUTAGE_KEY, 0);
          this.d.store.save(OUTAGE_COUNT_KEY, 0);
          this.d.store.save(OUTAGE_LAST_KEY, 0);
        } else if (this.transientFailures > 0) {
          if (!this.d.store.load(OUTAGE_KEY, 0)) this.d.store.save(OUTAGE_KEY, this.d.nowSec());
          this.d.store.save(OUTAGE_COUNT_KEY, this.d.store.load(OUTAGE_COUNT_KEY, 0) + 1);
          this.d.store.save(OUTAGE_LAST_KEY, this.d.nowSec());
        }
      }
    }
    if (!err && !cancelled) {
      this.d.store.save(RETRY_KEY, 0);
      this.d.store.save(OUTAGE_KEY, 0);
      this.d.store.save(OUTAGE_COUNT_KEY, 0);
      this.d.store.save(OUTAGE_LAST_KEY, 0);
      this.d.store.save(RETRY_COUNT_KEY, 0);
      this.d.store.save(RESUME_KEY, false);
      this.d.store.save(RESUME_FORCE_KEY, false);
      this.d.store.save(READY_KEY, this.d.nowSec());
    }
    this.state.running = false;
    this.state.phase = 'idle';
    this.state.confirmed = this.counts.confirmed;
    this.ctl = null;
    this.emit();
  }

  private async checkAll(queue: TmdbQueueItem[], key: string): Promise<void> {
    const signal = this.ctl?.signal;
    const limiter = new RateLimiter(this.raw, this.d.ratePerSec ?? this.limits.rate, undefined, this.sleep);
    let next = 0;
    let stop: unknown = null;
    let fails = 0;
    let skipped = 0;
    let oks = 0;
    const worker = async () => {
      while (stop === null) {
        if (signal?.aborted) {
          stop = new Error('cancelado');
          return;
        }
        const i = next++;
        if (i >= queue.length) return;
        try {
          const rec = await this.checkOne(queue[i], key, signal, limiter);
          fails = 0;
          oks++;
          this.scanSuccess++;
          this.pending.push(rec);
          if (/"tmdb_id":[1-9]/.test(rec) && /"imdb_id":"tt/.test(rec)) this.state.confirmed++;
          if (this.pending.length >= this.limits.flush) await this.flush();
        } catch (e) {
          if (e instanceof TmdbSkip) {
            skipped++;
            if (e.transient) this.transientFailures++;
            // sem acesso nenhum depois de vários itens seguidos: não adianta insistir
            if (this.raw.tmdb_stop_failures(++fails, oks)) {
              stop = new Error(`${tr('tmdb.net_error')} [${e.code}]`);
              return;
            }
          } else {
            stop = e;
            return;
          }
        }
        this.state.done++;
        this.emit();
      }
    };
    const n = this.raw.tmdb_worker_count(this.d.workers ?? this.limits.workers, queue.length);
    const all: Promise<void>[] = [];
    for (let i = 0; i < n; i++) all.push(worker());
    await Promise.all(all);
    if (stop !== null) throw stop;
    if (skipped > 0) throw new Error(tr('tmdb.net_error'));
  }

  /** Conduz a `TmdbSession` de um item até terminar e devolve o `rec`. */
  private async checkOne(item: TmdbQueueItem, key: string, signal: AbortSignal | undefined, limiter: RateLimiter): Promise<string> {
    const make = this.d.core.tmdbSession;
    if (!make) throw new TmdbSkip('sem suporte');
    const session = make(JSON.stringify(item));
    try {
      for (let guard = 0; guard < this.limits.steps; guard++) {
        const path = session.step();
        if (path === '') {
          // `{"rec":{...},"title":...}`: extrai o `rec` como texto, sem passar por número JS
          const m = /^\{"rec":(\{.*?\}),"title":/.exec(session.result_json(this.d.nowSec()));
          if (!m) throw new TmdbSkip('resposta inesperada');
          return m[1];
        }
        const r = await this.request(path, key, signal, this.limits.tries, limiter);
        if (r.status === 'missing') session.feed_missing();
        else session.feed(r.body);
      }
      throw new TmdbSkip('muitos pedidos');
    } finally {
      session.free?.();
    }
  }

  /** Entrega as conferências pendentes ao núcleo e grava o estado. */
  private async flush(): Promise<void> {
    if (this.pending.length === 0) return;
    const previous = this.flushInFlight;
    const task = previous.then(async () => {
      if (this.pending.length === 0) return;
      const recs = this.pending;
      this.pending = [];
      timeSync('background.tmdb.merge', () => this.raw.tmdb_merge('[' + recs.join(',') + ']'));
      this.raw.tmdb_apply_known?.(this.d.nowSec());
      await this.d.imdb.persist();
    });
    this.flushInFlight = task.catch(() => {});
    await task;
  }

  /** Baixa `title.ratings` só dos ids confirmados que ainda não têm nota, aplica e grava. */
  private async ratingsPhase(ignoreCancel = false): Promise<void> {
    const signal = ignoreCancel ? undefined : this.ctl?.signal;
    this.state.phase = 'ratings';
    this.emit();
    const ids = timeSync('background.tmdb.ids', () => JSON.parse(this.raw.tmdb_ids_without_rating_json())) as string[];
    let updates = '[]';
    if (ids.length > 0) updates = await this.d.imdb.ratingsFor(ids, { signal });
    timeSync('background.tmdb.apply', () => this.raw.tmdb_apply(updates, this.d.nowSec()));
    if (ids.length && !this.d.imdb.meta.updatedAt) this.d.imdb.meta.updatedAt = this.d.nowSec();
    await this.d.imdb.persist();
  }

  // -------------------------------------------------- metadados sob demanda

  async restoreMetadataCache(): Promise<number> {
    if (!this.d.blobs || !this.raw.metadata_load_cache) return 0;
    try {
      const b = await this.d.blobs.get(METADATA_BLOB_KEY);
      if (!b) return 0;
      return timeSync('background.tmdb.restore', () => this.raw.metadata_load_cache!(new TextDecoder('utf-8').decode(b), this.d.nowSec()));
    } catch {
      return 0;
    }
  }

  async persistMetadataCache(): Promise<void> {
    if (!this.d.blobs || !this.raw.metadata_cache_json) return;
    try {
      await this.d.blobs.put(METADATA_BLOB_KEY, new TextEncoder().encode(this.raw.metadata_cache_json()));
    } catch {
      /* sem IndexedDB: cache vale só nesta sessão */
    }
  }

  /** Faz GET para detalhes sob demanda usando chave do usuário e fallback na embutida em caso de 401. */
  private async detailRequest(path: string, signal?: AbortSignal): Promise<Reply> {
    const uk = this.userKey();
    if (uk && !this.userAuthFailed) {
      try {
        return await this.request(path, uk, signal, 2, this.detailLimiter);
      } catch (e) {
        if (e instanceof TmdbAuthError) {
          this.userAuthFailed = true;
          this.authFailed = true;
          this.state.error = `${tr('tmdb.key_rejected')} [${e.code}]`;
          this.emit();
          if (this.relayUrl) return this.request(path, SERVER_KEY, signal, 2, this.detailLimiter);
          if (this.embeddedKey && !this.embeddedAuthFailed) {
            try {
              return await this.request(path, this.embeddedKey, signal, 2, this.detailLimiter);
            } catch (e2) {
              if (e2 instanceof TmdbAuthError) this.embeddedAuthFailed = true;
              throw e2;
            }
          }
        }
        throw e;
      }
    }
    if (this.relayUrl) return this.request(path, SERVER_KEY, signal, 2, this.detailLimiter);
    if (this.embeddedKey && !this.embeddedAuthFailed) {
      try {
        return await this.request(path, this.embeddedKey, signal, 2, this.detailLimiter);
      } catch (e) {
        if (e instanceof TmdbAuthError) this.embeddedAuthFailed = true;
        throw e;
      }
    }
    throw new TmdbSkip('sem chave');
  }

  /** Uma consulta por pessoa e idioma, somente quando o usuário abre o elenco. */
  async fetchPersonCredits(id: number, lang: string, signal?: AbortSignal): Promise<string> {
    if (!this.hasDetailKey()) throw new Error(tr('actor.no_key'));
    if (!Number.isSafeInteger(id) || id <= 0) throw new Error(tr('actor.no_id'));
    const key = `${id}:${lang}`;
    const cached = this.personCredits.get(key);
    if (cached) return cached;
    try {
      const reply = await this.detailRequest(personCreditsPath(id, lang), signal);
      if (reply.status !== 'ok') throw new Error('missing');
      const data = JSON.parse(reply.body) as { cast?: unknown };
      if (!Array.isArray(data.cast)) throw new Error('invalid');
      this.personCredits.set(key, reply.body);
      return reply.body;
    } catch (e) {
      if (signal?.aborted) throw e;
      throw new Error(tr('actor.network'));
    }
  }

  /**
   * Busca metadados ricos sob demanda ao abrir Detalhes (1 requisição se já houver `tmdb_id`,
   * no máximo 2 se precisar buscar por título+ano). Nunca faz busca em massa. Tolerante a falhas.
   */
  fetchItemMetadata(id: string, lang = 'pt-BR', signal?: AbortSignal): Promise<MediaMetadata | null> {
    return this.shareDetails(JSON.stringify(['item', id, lang, this.userKey(), this.embeddedKey]), signal, shared => this.loadItemMetadata(id, lang, shared));
  }

  private shareDetails(key: string, signal: AbortSignal | undefined, load: (signal: AbortSignal) => Promise<MediaMetadata | null>): Promise<MediaMetadata | null> {
    if (signal?.aborted) return Promise.resolve(null);
    let entry = this.pendingDetails.get(key);
    if (!entry) {
      const controller = new AbortController();
      const promise = load(controller.signal);
      entry = { controller, promise, users: 0 };
      this.pendingDetails.set(key, entry);
      const current = entry;
      void promise.then(() => { if (this.pendingDetails.get(key) === current) this.pendingDetails.delete(key); },
        () => { if (this.pendingDetails.get(key) === current) this.pendingDetails.delete(key); });
    } else recordTiming('background.tmdb.inflight_reuse', 0);
    const shared = entry;
    shared.users++;
    return new Promise((resolve, reject) => {
      let finished = false;
      const finish = () => {
        if (finished) return false;
        finished = true;
        signal?.removeEventListener('abort', cancel);
        shared.users--;
        return true;
      };
      const cancel = () => {
        if (!finish()) return;
        if (!shared.users) {
          if (this.pendingDetails.get(key) === shared) this.pendingDetails.delete(key);
          shared.controller.abort();
        }
        resolve(null);
      };
      signal?.addEventListener('abort', cancel, { once: true });
      if (signal?.aborted) { cancel(); return; }
      void shared.promise.then(value => { if (finish()) resolve(value); }, error => { if (finish()) reject(error); });
    });
  }

  private async loadItemMetadata(id: string, lang: string, signal?: AbortSignal): Promise<MediaMetadata | null> {
    const now = this.d.nowSec();
    const current = () => this.d.core.metadataGet(id, now);
    if (!this.raw.metadata_tmdb_plan || !this.raw.metadata_apply_tmdb) return current();
    let plan: {
      needed: boolean;
      kind?: string;
      details_path?: string | null;
      search_path?: string | null;
      title?: string;
      year?: number | null;
      poster_file?: string | null;
    };
    try {
      plan = JSON.parse(this.raw.metadata_tmdb_plan(id, lang, now));
    } catch {
      return current();
    }
    if (!plan.needed) return current();
    if (!this.hasDetailKey()) return current();

    try {
      let detailsPath = plan.details_path ?? null;
      if (!detailsPath && plan.search_path && this.raw.metadata_pick_search_hit) {
        const sr = await this.detailRequest(plan.search_path, signal);
        if (sr.status === 'ok') {
          const hit = JSON.parse(
            this.raw.metadata_pick_search_hit(plan.kind ?? 'movie', sr.body, plan.title ?? '', plan.year, plan.poster_file, lang),
          ) as { tmdb_id?: number | null; details_path?: string | null };
          detailsPath = hit.details_path ?? null;
          if (!detailsPath) {
            this.raw.metadata_mark_search_missed?.(id, now);
            void this.persistMetadataCache();
          }
        } else if (sr.status === 'missing') {
          this.raw.metadata_mark_search_missed?.(id, now);
          void this.persistMetadataCache();
        }
      }
      if (!detailsPath) return current();
      const dr = await this.detailRequest(detailsPath, signal);
      if (dr.status !== 'ok') return current();
      const applied = JSON.parse(this.raw.metadata_apply_tmdb(id, dr.body, now)) as MediaMetadata;
      void this.persistMetadataCache();
      return applied;
    } catch {
      return current();
    }
  }

  /** Busca detalhes de uma temporada (`/tv/{id}/season/{n}`) sob demanda (1 requisição). */
  fetchSeasonMetadata(id: string, season: number, lang = 'pt-BR', signal?: AbortSignal): Promise<MediaMetadata | null> {
    return this.shareDetails(JSON.stringify(['season', id, season, lang, this.userKey(), this.embeddedKey]), signal, shared => this.loadSeasonMetadata(id, season, lang, shared));
  }

  private async loadSeasonMetadata(id: string, season: number, lang: string, signal?: AbortSignal): Promise<MediaMetadata | null> {
    const now = this.d.nowSec();
    const current = () => this.d.core.metadataGet(id, now);
    if (!this.raw.metadata_season_plan || !this.raw.metadata_apply_tmdb_season) return current();
    const path = this.raw.metadata_season_plan(id, season, lang, now);
    if (!path) return current();
    if (!this.hasDetailKey()) return current();

    try {
      const r = await this.detailRequest(path, signal);
      if (r.status !== 'ok') return current();
      const applied = JSON.parse(this.raw.metadata_apply_tmdb_season(id, r.body, now)) as MediaMetadata;
      void this.persistMetadataCache();
      return applied;
    } catch {
      return current();
    }
  }
}
