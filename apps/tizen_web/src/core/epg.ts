import type {
  ChannelEpgBinding,
  EpgChannelCandidate,
  EpgSourceConfig,
  EpgTopicId,
  TopicGuideResult,
  WishlistMatch,
} from '../types';
import { loadPrefs, type BlobStore, type Prefs, type Secrets, type Store } from './storage';
import type { Core } from './engine';
import { cancellation, type Net } from './net';
import { recordTiming, timeSync, timingsEnabled, TimingSamples } from './timings';
import { concatAsync } from './blobs';
import { createCoreWorker, openWorkerOrFallback } from './worker-rpc';
import { importGuideStream } from './epg-stream';

const EPG_RETENTION_PAST_SECS = 6 * 3600;
const EPG_RETENTION_FUTURE_SECS = 3 * 86400;
const SLICE_BUDGET_MS = 4;
const XMLTV_STEP_LIMIT = 8;
const REMATCH_STEP_LIMIT = 8;
const TOPIC_STEP_LIMIT = 8;
const EPG_PAGE_SIZE = 8;
const enc = new TextEncoder();
const dec = new TextDecoder();
type WindowManifest = { generation: string; pages: number };
type BindingManifest = WindowManifest & { signature: string };
type EpgHttpState = { etag?: string; modified?: string; size?: number; checkedAt?: number };

export interface EpgManagerDeps {
  core: Core;
  net: Net;
  store: Store;
  blobs: BlobStore;
  nowSec: () => number;
  isPlaying: () => boolean;
  onUserDataChanged: () => void;
  /** Falso desativa o Worker de guia (testes e medi\u00e7\u00f5es da thread principal); o padr\u00e3o usa Worker quando existe. */
  useWorker?: boolean;
  onUpdated?: (reason: 'sources' | 'bindings' | 'topics') => void;
  status?: (ev: { phase: 'epg' | 'done' | 'error'; sourceId: string; message: string }) => void;
}

/**
 * Coordena múltiplas fontes de EPG (auto/manual), importação em fatias sem bloquear a TV,
 * remoção de grades redundantes de menor prioridade, índice temático de 6h e lista de desejos.
 */
export class EpgManager {
  private serial: Promise<void> = Promise.resolve();
  private refreshing = new Set<string>();
  private readonly cancels = new Map<string, { signal: AbortSignal; abort(): void }>();
  private readonly probing = new Set<string>();
  private readonly pendingProvider = new Set<string>();
  private topicReady = false;
  private topicTimer: ReturnType<typeof setTimeout> | null = null;
  private topicEpoch = 0;

  constructor(private readonly d: EpgManagerDeps) {}

  dispose(): void {
    this.topicEpoch += 1;
    if (this.topicTimer !== null) {
      clearTimeout(this.topicTimer);
      this.topicTimer = null;
    }
  }

  private prefs(): Prefs {
    return loadPrefs(this.d.store);
  }

  private raw() {
    return this.d.core.raw;
  }

  private enqueue<T>(fn: () => Promise<T>): Promise<T> {
    const p = this.serial.then(fn, fn);
    this.serial = p.then(
      () => undefined,
      () => undefined,
    );
    return p;
  }

  sources(): EpgSourceConfig[] {
    const fn = this.raw().epg_sources_json;
    if (!fn) return [];
    try {
      return JSON.parse(fn.call(this.raw())) as EpgSourceConfig[];
    } catch {
      return [];
    }
  }

  prunedSources(): Set<string> {
    const fn = this.raw().epg_pruned_sources_json;
    if (!fn) return new Set();
    try {
      return new Set(JSON.parse(fn.call(this.raw())) as string[]);
    } catch {
      return new Set();
    }
  }

  isRefreshing(id?: string): boolean {
    if (id) return this.refreshing.has(id);
    return this.refreshing.size > 0;
  }

  private secretKey(url: string): string {
    let hash = 2166136261; let hash2 = 2246822519;
    for (let i = 0; i < url.length; i++) { hash = Math.imul(hash ^ url.charCodeAt(i), 16777619); hash2 = Math.imul(hash2 ^ url.charCodeAt(i), 3266489917); }
    return 'epg-provider:' + (hash >>> 0).toString(16) + (hash2 >>> 0).toString(16);
  }

  private protectUrl(url: string): string {
    let sensitive = false;
    try {
      const parsed = new URL(url);
      sensitive = !!parsed.username || !!parsed.password;
      parsed.searchParams.forEach((_value, key) => { if (/^(username|password|token|auth|key)$/i.test(key)) sensitive = true; });
    } catch { return url; }
    if (!sensitive) return url;
    const key = this.secretKey(url);
    const secrets = this.d.store.load<Secrets>('secrets', {});
    secrets[key] = url; this.d.store.save('secrets', secrets);
    return 'epg-secret://' + key;
  }

  registerAutoSources(urls: string[]): EpgSourceConfig[] {
    const clean = urls.map((u) => u.trim()).filter(Boolean).map(url => this.protectUrl(url));
    if (clean.length === 0) return this.sources();
    const fn = this.raw().epg_register_auto_sources;
    if (!fn) return [];
    const out = JSON.parse(fn.call(this.raw(), JSON.stringify(clean))) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    this.d.onUpdated?.('sources');
    return out;
  }

  /** Só registra o guia inferido após uma resposta limitada do mesmo servidor. */
  forgetProviderCandidate(sourceId: string): void {
    const pending = this.d.store.load<Record<string, string>>('epg_pending_providers', {});
    const key = pending[sourceId];
    if (!key) return;
    delete pending[sourceId];
    this.d.store.save('epg_pending_providers', pending);
    const secrets = this.d.store.load<Secrets>('secrets', {});
    if (!this.sources().some(s => s.url === 'epg-secret://' + key)) { delete secrets[key]; this.d.store.save('secrets', secrets); }
  }

  async registerProviderSource(url: string, sourceId?: string): Promise<void> {
    const secretKey = this.secretKey(url);
    const key = secretKey.slice('epg-provider:'.length);
    const storedUrl = 'epg-secret://' + secretKey;
    if (this.sources().some(s => s.url === url || s.url === storedUrl)) {
      if (sourceId) this.forgetProviderCandidate(sourceId);
      return;
    }
    if (this.probing.has(url)) return;
    const register = this.raw().epg_register_provider_source;
    if (!register) return;
    if (sourceId) {
      const pending = this.d.store.load<Record<string, string>>('epg_pending_providers', {});
      const secrets = this.d.store.load<Secrets>('secrets', {});
      pending[sourceId] = secretKey;
      secrets[secretKey] = url;
      this.d.store.save('secrets', secrets);
      this.d.store.save('epg_pending_providers', pending);
    }
    const failures = this.d.store.load<Record<string, number>>('epg_probe_backoff', {});
    if ((failures[key] ?? 0) > this.d.nowSec()) return;
    if (this.d.isPlaying()) { this.pendingProvider.add(url); return; }
    this.pendingProvider.delete(url);
    this.probing.add(url);
    const ctl = cancellation();
    const timer = setTimeout(() => ctl.abort(), 15000);
    try {
      const response = await this.d.net.open(url, { signal: ctl.signal, headers: { Range: 'bytes=0-1023' }, redirect: 'error' });
      if (!response.ok) throw new Error('sondagem indisponível');
      const reader = response.body?.getReader?.();
      if (!reader?.cancel) throw new Error('sondagem em fluxo indisponível');
      await reader.cancel();
      if (sourceId && this.d.store.load<Record<string, string>>('epg_pending_providers', {})[sourceId] !== secretKey) return;
      delete failures[key];
      this.d.store.save('epg_probe_backoff', failures);
      const secrets = this.d.store.load<Secrets>('secrets', {});
      secrets[secretKey] = url;
      this.d.store.save('secrets', secrets);
      register.call(this.raw(), storedUrl);
      if (sourceId) this.forgetProviderCandidate(sourceId);
      this.d.onUserDataChanged();
      this.d.onUpdated?.('sources');
      if (!this.d.isPlaying()) void this.autoRefreshDue(false);
    } catch {
      failures[key] = this.d.nowSec() + 24 * 3600;
      this.d.store.save('epg_probe_backoff', failures);
    } finally {
      clearTimeout(timer);
      ctl.abort();
      this.probing.delete(url);
    }
  }

  async addSource(name: string, url: string, autoLoad = true): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_add_source;
    if (!fn) return [];
    const before = new Set(this.sources().map((s) => s.id));
    const storedUrl = this.protectUrl(url.trim());
    const list = JSON.parse(fn.call(this.raw(), name, storedUrl)) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    this.d.onUpdated?.('sources');
    if (autoLoad) {
      const target = list.find((s) => s.url === storedUrl || !before.has(s.id));
      if (target) {
        await this.refreshSource(target.id);
      }
    }
    return this.sources();
  }

  async setSourceEnabled(id: string, enabled: boolean): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_set_source_enabled;
    if (!fn) return [];
    JSON.parse(fn.call(this.raw(), id, enabled)) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    return this.enqueue(async () => {
      if (enabled && (this.prunedSources().has(id) || !this.hasLoadedSchedule(id))) {
        await this.rehydrateFromBlob(id);
      }
      await this.rematchSliced();
      this.d.onUpdated?.('sources');
      return this.sources();
    });
  }

  async moveSource(id: string, delta: number): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_move_source;
    if (!fn) return [];
    JSON.parse(fn.call(this.raw(), id, delta)) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    return this.enqueue(async () => {
      // Se uma fonte podada subiu de prioridade, restaura sua grade completa antes de recasar.
      const pruned = this.prunedSources();
      for (const s of this.sources()) {
        if (s.enabled && pruned.has(s.id)) {
          await this.rehydrateFromBlob(s.id);
        }
      }
      await this.rematchSliced();
      this.d.onUpdated?.('sources');
      return this.sources();
    });
  }

  async setSourceOffset(id: string, offsetMinutes: number): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_set_source_offset;
    if (!fn) return [];
    JSON.parse(fn.call(this.raw(), id, offsetMinutes)) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    return this.enqueue(async () => {
      await this.rehydrateFromBlob(id);
      await this.rematchSliced();
      this.d.onUpdated?.('sources');
      return this.sources();
    });
  }

  async removeSource(id: string): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_remove_source;
    if (!fn) return [];
    const removed = this.sources().find(s => s.id === id);
    fn.call(this.raw(), id);
    if (removed?.url.indexOf('epg-secret://') === 0) {
      const secrets = this.d.store.load<Secrets>('secrets', {});
      delete secrets[removed.url.slice('epg-secret://'.length)];
      this.d.store.save('secrets', secrets);
    }
    await this.d.blobs.delete(`epg:${id}`);
    await this.deleteWindow(id);
    this.d.onUserDataChanged();
    return this.enqueue(async () => {
      const pruned = this.prunedSources();
      for (const s of this.sources()) {
        if (s.enabled && pruned.has(s.id)) {
          await this.rehydrateFromBlob(s.id);
        }
      }
      await this.rematchSliced();
      this.d.onUpdated?.('sources');
      return this.sources();
    });
  }

  async clearSourceCache(id: string): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_clear_source_cache;
    if (!fn) return [];
    fn.call(this.raw(), id);
    await this.d.blobs.delete(`epg:${id}`);
    await this.deleteWindow(id);
    this.d.onUserDataChanged();
    return this.enqueue(async () => {
      await this.rematchSliced();
      this.d.onUpdated?.('sources');
      return this.sources();
    });
  }

  /**
   * Migra o formato legado (`prefs.epgUrl` / `prefs.epgAutoUrl` / blob `'epg'`) para a lista de
   * fontes, move o blob para `epg:<id>` e apaga o blob `'epg'` antigo (Audit #6).
   */
  async migrateLegacyIfNeeded(): Promise<void> {
    const p = this.prefs();
    const legacyUrls = [p.epgUrl, p.epgAutoUrl].map((u) => u?.trim()).filter(Boolean) as string[];
    const sources = this.sources();

    if (legacyUrls.length > 0 && sources.length === 0) {
      this.registerAutoSources(legacyUrls);
      const created = this.sources();
      if (created.length > 0 && p.epgUrl) {
        const match = created.find((s) => s.url === p.epgUrl.trim());
        if (match) {
          this.raw().epg_add_source?.(match.name || 'Manual', match.url);
        }
      }
    }

    const legacyBlob = await this.d.blobs.get('epg');
    if (legacyBlob && legacyBlob.byteLength > 0) {
      const first = this.sources()[0];
      if (first) {
        const existing = await this.d.blobs.get(`epg:${first.id}`);
        if (!existing) {
          await this.d.blobs.put(`epg:${first.id}`, legacyBlob);
        }
      }
      await this.d.blobs.delete('epg');
    }

    if (p.epgUrl || p.epgAutoUrl) {
      this.d.store.save('prefs', { ...p, epgUrl: '', epgAutoUrl: '' });
      this.d.onUserDataChanged();
    }
  }

  /** Carrega os blobs salvos de todas as fontes habilitadas (em fatias <= 16 ms). */
  async loadCachedAll(): Promise<void> {
    await this.migrateLegacyIfNeeded();
    return this.enqueue(async () => {
      const list = this.sources();
      let loadedAny = false;
      for (const s of list) {
        if (!s.enabled) continue;
        const manifest = await this.windowManifest(s.id);
        if (manifest) {
          try { await this.adoptWindow(s.id, manifest, undefined, undefined, s.last_loaded_at ?? this.d.nowSec()); loadedAny = true; continue; }
          catch { /* tenta o cache legado */ }
        }
        const bytes = await this.d.blobs.get(`epg:${s.id}`);
        if (!bytes || bytes.byteLength === 0) continue;
        try {
          await this.importSourceBytesSliced(s.id, bytes);
          loadedAny = true;
        } catch (err) {
          this.raw().epg_set_source_error?.(s.id, err instanceof Error ? err.message : String(err));
        }
      }
      if (loadedAny) {
        const restored = await this.restoreBindingCache();
        await this.rematchSliced(restored);
        this.d.onUserDataChanged();
        this.d.onUpdated?.('sources');
      }
    });
  }

  cancelRefresh(id: string): void { this.cancels.get(id)?.abort(); }

  private windowKey(id: string): string { return `epg-window:${id}:manifest`; }
  private pageKey(id: string, generation: string, page: number): string { return `epg-window:${id}:${generation}:${page}`; }

  private async deleteWindow(id: string): Promise<void> {
    const prefix = `epg-window:${id}:`;
    if (this.d.blobs.listKeys) {
      for (const key of await this.d.blobs.listKeys(prefix)) await this.d.blobs.delete(key);
    } else {
      const manifest = await this.windowManifest(id);
      if (manifest) for (let i = 0; i < manifest.pages; i++) await this.d.blobs.delete(this.pageKey(id, manifest.generation, i));
      await this.d.blobs.delete(this.windowKey(id));
    }
  }

  private async bindingSignature(): Promise<string | null> {
    const sources = this.sources().filter(source => source.enabled);
    const parts: unknown[] = [this.d.store.load<number>('epg_binding_revision', 0)];
    for (const source of sources) {
      const manifest = await this.windowManifest(source.id);
      if (!manifest) return null;
      parts.push([source.id, source.name, source.offset_minutes, source.last_loaded_at, manifest.generation]);
    }
    return JSON.stringify(parts);
  }

  private async restoreBindingCache(): Promise<boolean> {
    const raw = this.raw();
    if (!raw.epg_restore_binding_page || !raw.epg_clear_bindings) return false;
    const signature = await this.bindingSignature();
    if (!signature) return false;
    const bytes = await this.d.blobs.get('epg-bindings:manifest');
    if (!bytes) return false;
    try {
      const manifest = JSON.parse(dec.decode(bytes)) as BindingManifest;
      if (manifest.signature !== signature || typeof manifest.generation !== 'string' || !Number.isSafeInteger(manifest.pages) || manifest.pages < 0) return false;
      raw.epg_clear_bindings();
      for (let page = 0; page < manifest.pages; page++) {
        const data = await this.d.blobs.get(`epg-bindings:${manifest.generation}:${page}`);
        if (!data) throw new Error('cache de vínculos incompleto');
        raw.epg_restore_binding_page(dec.decode(data));
        await nextFrame();
      }
      return true;
    } catch { raw.epg_clear_bindings(); return false; }
  }

  private async saveBindingCache(pause?: () => Promise<void>): Promise<void> {
    const raw = this.raw();
    if (!raw.epg_binding_page) return;
    const signature = await this.bindingSignature();
    if (!signature) return;
    const epoch = raw.parsed_cache_epoch?.();
    const generation = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    let offset = 0; let pages = 0; let more = true;
    try {
      while (more) {
        await pause?.();
        while (this.d.isPlaying()) await new Promise(resolve => setTimeout(resolve, 250));
        const result = JSON.parse(raw.epg_binding_page(offset, 256)) as { rows: unknown[]; next: number; more: boolean };
        if (!Array.isArray(result.rows) || !Number.isSafeInteger(result.next) || result.next < offset || (result.more && result.next === offset)) throw new Error('página de vínculos inválida');
        await this.d.blobs.put(`epg-bindings:${generation}:${pages}`, enc.encode(JSON.stringify(result.rows)));
        pages++; offset = result.next; more = result.more;
        await nextFrame();
      }
      if (epoch !== raw.parsed_cache_epoch?.() || signature !== await this.bindingSignature()) throw new Error('catálogo alterado');
      const oldBytes = await this.d.blobs.get('epg-bindings:manifest');
      await this.d.blobs.put('epg-bindings:manifest', enc.encode(JSON.stringify({ generation, pages, signature })));
      if (oldBytes) {
        try {
          const old = JSON.parse(dec.decode(oldBytes)) as BindingManifest;
          if (old.generation !== generation && Number.isSafeInteger(old.pages) && old.pages >= 0) for (let i = 0; i < old.pages; i++) void this.d.blobs.delete(`epg-bindings:${old.generation}:${i}`);
        } catch { /* limpeza posterior */ }
      }
    } catch {
      for (let i = 0; i < pages; i++) void this.d.blobs.delete(`epg-bindings:${generation}:${i}`);
    }
  }

  private async windowManifest(id: string): Promise<WindowManifest | null> {
    const bytes = await this.d.blobs.get(this.windowKey(id));
    if (!bytes) return null;
    try {
      const value = JSON.parse(dec.decode(bytes)) as WindowManifest;
      if (typeof value.generation !== 'string' || !/^\d+-[a-z0-9]+$/.test(value.generation) || !Number.isSafeInteger(value.pages) || value.pages < 0 || value.pages > 1_000_000) return null;
      if (this.d.blobs.listKeys) {
        const keys = new Set(await this.d.blobs.listKeys(`epg-window:${id}:${value.generation}:`));
        for (let i = 0; i < value.pages; i++) if (!keys.has(this.pageKey(id, value.generation, i))) return null;
      } else {
        for (let i = 0; i < value.pages; i++) if (!await this.d.blobs.get(this.pageKey(id, value.generation, i))) return null;
      }
      return value;
    } catch { return null; }
  }

  private async adoptWindow(id: string, manifest: WindowManifest, signal?: AbortSignal, pause?: () => Promise<void>, loadedAt = this.d.nowSec()): Promise<void> {
    const raw = this.raw(); const now = this.d.nowSec();
    if (!raw.epg_stream_begin || !raw.epg_adopt_page || !raw.epg_adopt_end || !raw.epg_import_source_step || !raw.epg_import_source_finish) throw new Error('Publicação de guia indisponível');
    await pause?.();
    raw.epg_stream_begin(id, now - EPG_RETENTION_PAST_SECS, now + EPG_RETENTION_FUTURE_SECS, now);
    try {
      const started = performance.now();
      const adopts = new TimingSamples(); const steps = new TimingSamples();
      for (let i = 0; i < manifest.pages; i++) {
        if (signal?.aborted) throw new Error('cancelado');
        await pause?.();
        const bytes = await this.d.blobs.get(this.pageKey(id, manifest.generation, i));
        if (!bytes) throw new Error('cache de guia incompleto');
        const text = dec.decode(bytes);
        adopts.sample(() => raw.epg_adopt_page!(text));
        await nextFrame();
      }
      adopts.flush('background.epg.adopt_page');
      raw.epg_adopt_end();
      let more = true;
      while (more) {
        if (signal?.aborted) throw new Error('cancelado');
        await pause?.();
        const slice = performance.now();
        do { more = steps.sample(() => raw.epg_import_source_step!(8)); } while (more && performance.now() - slice < SLICE_BUDGET_MS);
        if (more) await nextFrame();
      }
      steps.flush('background.epg.adopt_step');
      timeSync('background.epg.adopt_finish', () => raw.epg_import_source_finish!(loadedAt));
      recordTiming('background.epg.publish', performance.now() - started);
    } catch (error) { raw.epg_import_source_abort?.(); throw error; }
  }

  /** Sem Worker: o mesmo download em fluxo, mas alimentando o núcleo desta thread em fatias (sem acumular o XMLTV). */
  private async refreshStreamInMain(id: string, url: string, prior: EpgHttpState | undefined, manifest: WindowManifest | null,
    signal: AbortSignal, pause: () => Promise<void>): Promise<{ unchanged: boolean; meta: EpgHttpState; received?: number } | null> {
    const raw = this.raw();
    if (!raw.epg_stream_begin || !raw.epg_source_page || typeof this.d.net.fetchStream !== 'function') return null;
    return this.enqueue(async () => {
      const result = await importGuideStream(raw, this.d.net, { id, url, now: this.d.nowSec(), userAgent: this.prefs().userAgent || undefined,
        prior, cached: !!manifest }, { signal, prefix: 'background.epg.', beforeRead: pause });
      if (result.unchanged) return result;
      const count = result.stats?.epg_channels ?? 0;
      const generated: WindowManifest = { generation: `${Date.now()}-${Math.random().toString(36).slice(2)}`, pages: Math.ceil(count / EPG_PAGE_SIZE) };
      try {
        for (let page = 0; page < generated.pages; page++) {
          if (signal.aborted) throw new Error('cancelado');
          await pause();
          await this.d.blobs.put(this.pageKey(id, generated.generation, page), enc.encode(raw.epg_source_page!(id, page * EPG_PAGE_SIZE, EPG_PAGE_SIZE)), signal);
          await nextFrame();
        }
        await this.d.blobs.put(this.windowKey(id), enc.encode(JSON.stringify(generated)), signal);
      } catch (error) {
        for (let i = 0; i < generated.pages; i++) void this.d.blobs.delete(this.pageKey(id, generated.generation, i));
        throw error;
      }
      if (manifest && manifest.generation !== generated.generation) for (let i = 0; i < manifest.pages; i++) void this.d.blobs.delete(this.pageKey(id, manifest.generation, i));
      try { await this.d.blobs.delete(`epg:${id}`); } catch { /* limpeza posterior */ }
      await this.rematchSliced(false, pause);
      return result;
    });
  }

  private async refreshInWorker(id: string, url: string, prior: EpgHttpState | undefined, manifest: WindowManifest | null,
    signal: AbortSignal, background: boolean, pause: () => Promise<void>): Promise<{ unchanged: boolean; meta: EpgHttpState; received?: number } | null> {
    if (typeof Worker === 'undefined' || this.d.useWorker === false || !this.raw().epg_stream_begin || !this.raw().epg_adopt_page) return null;
    const worker = await openWorkerOrFallback(() => createCoreWorker(true), async () => null, 60_000, [{ diagnostics: timingsEnabled() }], signal);
    if (!worker) return null;
    const control = () => worker.setRefreshControl(background && this.d.isPlaying(), 0);
    control(); const timer = setInterval(control, 250);
    let generated: WindowManifest | null = null;
    let matchedPages = 0;
    let published = false;
    const revision = this.d.store.load<number>('epg_binding_revision', 0);
    const sourceConfig = () => JSON.stringify(this.sources().map(s => [s.id, s.enabled, s.offset_minutes, s.last_loaded_at]));
    const originalConfig = sourceConfig();
    const checkConfig = () => {
      if (revision !== this.d.store.load<number>('epg_binding_revision', 0) || originalConfig !== sourceConfig()) throw new Error('configuração de guia alterada');
    };
    try {
      const result = await worker.call<{ unchanged: boolean; meta: EpgHttpState; received?: number; stats?: { epg_channels: number } }>('epgStream', [{ id, url,
        user: this.raw().user_json(), now: this.d.nowSec(), userAgent: this.prefs().userAgent || undefined, dev: this.d.net.dev,
        prior, cached: !!manifest }], { signal, waitForCancel: true });
      if (result.unchanged) return result;
      const count = result.stats?.epg_channels;
      if (!Number.isSafeInteger(count) || count! < 0) throw new Error('resultado de guia inválido');
      generated = { generation: `${Date.now()}-${Math.random().toString(36).slice(2)}`, pages: Math.ceil(count! / EPG_PAGE_SIZE) };
      const start = performance.now();
      for (let page = 0; page < generated.pages; page++) {
        if (signal.aborted) throw new Error('cancelado');
        await pause();
        const json = await worker.call<string>('epgPage', [id, page * EPG_PAGE_SIZE, EPG_PAGE_SIZE], { signal });
        await this.d.blobs.put(this.pageKey(id, generated.generation, page), enc.encode(json), signal);
      }
      recordTiming('background.epg.window_store', performance.now() - start);
      const raw = this.raw();
      if (!raw.epg_channels_for_match || !raw.epg_restore_binding_page || !raw.epg_clear_bindings || !raw.epg_source_page) throw new Error('Casamento em worker indisponível');
      for (const other of this.sources()) {
        if (!other.enabled || other.id === id || !other.channel_count) continue;
        await pause(); checkConfig();
        await worker.call('epgOtherBegin', [other.id, this.d.nowSec()], { signal });
        for (let offset = 0; offset < other.channel_count; offset += EPG_PAGE_SIZE) {
          await pause();
          const json = raw.epg_source_page(other.id, offset, EPG_PAGE_SIZE);
          await worker.call('epgOtherPage', [json], { signal });
          await nextFrame();
        }
        await worker.call('epgOtherEnd', [other.last_loaded_at ?? this.d.nowSec()], { signal });
      }
      const epoch = raw.parsed_cache_epoch?.();
      let offset = 0; let more = true; let matchedChannels = 0;
      const matchStart = performance.now();
      while (more) {
        await pause();
        if (signal.aborted || epoch !== raw.parsed_cache_epoch?.()) throw new Error('catálogo alterado');
        checkConfig();
        const page = JSON.parse(raw.epg_channels_for_match(offset, 128, false)) as { channels: unknown[]; next: number; more: boolean };
        if (!Array.isArray(page.channels) || !Number.isSafeInteger(page.next) || page.next < offset || (page.more && page.next === offset)) throw new Error('página de canais inválida');
        matchedChannels += page.channels.length;
        const bindings = await worker.call<string>('epgMatch', [JSON.stringify(page.channels)], { signal });
        await this.d.blobs.put(`epg-match:${generated.generation}:${matchedPages}`, enc.encode(bindings), signal);
        matchedPages++; offset = page.next; more = page.more;
        await nextFrame();
      }
      recordTiming('background.epg.match', performance.now() - matchStart, matchedChannels, 0);
      const memory = await worker.call<{ wasm: number; js: number | null }>('epgMemory', [], { signal });
      recordTiming('background.epg.worker_wasm_peak_bytes', memory.wasm);
      if (memory.js !== null) recordTiming('background.epg.worker_js_heap_bytes', memory.js);
      worker.close();
      await this.enqueue(async () => {
        if (epoch !== raw.parsed_cache_epoch?.()) throw new Error('catálogo alterado');
        checkConfig();
        await this.adoptWindow(id, generated!, signal, pause);
        const publishedConfig = sourceConfig();
        raw.epg_clear_bindings!();
        for (let page = 0; page < matchedPages; page++) {
          await pause();
          const bindings = await this.d.blobs.get(`epg-match:${generated!.generation}:${page}`);
          if (!bindings || epoch !== raw.parsed_cache_epoch?.() || revision !== this.d.store.load<number>('epg_binding_revision', 0) || sourceConfig() !== publishedConfig) throw new Error('cache de vínculos incompleto');
          raw.epg_restore_binding_page!(dec.decode(bindings));
          await nextFrame();
        }
        this.d.onUpdated?.('bindings');
        this.scheduleTopicReindex();
      });
      await this.d.blobs.put(this.windowKey(id), enc.encode(JSON.stringify(generated)), signal);
      published = true;
      await this.saveBindingCache(pause);
      const old = manifest;
      if (old && old.generation !== generated.generation) for (let i = 0; i < old.pages; i++) void this.d.blobs.delete(this.pageKey(id, old.generation, i));
      try { await this.d.blobs.delete(`epg:${id}`); } catch { /* limpeza posterior */ }
      return result;
    } catch (error) {
      if (generated && !published) for (let i = 0; i < generated.pages; i++) void this.d.blobs.delete(this.pageKey(id, generated.generation, i));
      throw error;
    } finally {
      clearInterval(timer); worker.close();
      if (generated) for (let page = 0; page < matchedPages; page++) void this.d.blobs.delete(`epg-match:${generated.generation}:${page}`);
    }
  }

  private async matchExistingInWorker(incremental: boolean, pause?: () => Promise<void>): Promise<boolean> {
    const raw = this.raw();
    if (typeof Worker === 'undefined' || this.d.useWorker === false || !raw.epg_channels_for_match || !raw.epg_restore_binding_page || !raw.epg_clear_bindings || !raw.epg_source_page) return false;
    const worker = await openWorkerOrFallback(() => createCoreWorker(true), async () => null, 60_000, [{ diagnostics: timingsEnabled() }]);
    if (!worker) return false;
    const control = () => worker.setRefreshControl(this.d.isPlaying(), 0);
    control(); const timer = setInterval(control, 250);
    const generation = `match-${Date.now()}-${Math.random().toString(36).slice(2)}`;
    let pages = 0;
    const epoch = raw.parsed_cache_epoch?.();
    const revision = this.d.store.load<number>('epg_binding_revision', 0);
    const sourceConfig = JSON.stringify(this.sources().map(s => [s.id, s.enabled, s.offset_minutes, s.last_loaded_at]));
    const check = () => {
      if (epoch !== raw.parsed_cache_epoch?.() || revision !== this.d.store.load<number>('epg_binding_revision', 0) || sourceConfig !== JSON.stringify(this.sources().map(s => [s.id, s.enabled, s.offset_minutes, s.last_loaded_at]))) throw new Error('catálogo ou guia alterado');
    };
    const wait = async () => {
      await pause?.();
      while (this.d.isPlaying()) await new Promise(resolve => setTimeout(resolve, 250));
      check();
    };
    try {
      await worker.call('epgInit', [raw.user_json()]);
      for (const source of this.sources()) {
        if (!source.enabled || !source.channel_count) continue;
        await wait();
        await worker.call('epgOtherBegin', [source.id, this.d.nowSec()]);
        for (let offset = 0; offset < source.channel_count; offset += EPG_PAGE_SIZE) {
          await wait();
          const json = raw.epg_source_page(source.id, offset, EPG_PAGE_SIZE);
          await worker.call('epgOtherPage', [json]);
          await nextFrame();
        }
        await worker.call('epgOtherEnd', [source.last_loaded_at ?? this.d.nowSec()]);
      }
      let offset = 0; let more = true; let matchedChannels = 0;
      const start = performance.now();
      while (more) {
        await wait();
        const page = JSON.parse(raw.epg_channels_for_match(offset, 128, incremental)) as { channels: unknown[]; next: number; more: boolean };
        if (!Array.isArray(page.channels) || !Number.isSafeInteger(page.next) || page.next < offset || (page.more && page.next === offset)) throw new Error('página de canais inválida');
        matchedChannels += page.channels.length;
        const rows = await worker.call<string>('epgMatch', [JSON.stringify(page.channels)]);
        await this.d.blobs.put(`epg-match:${generation}:${pages}`, enc.encode(rows));
        pages++; offset = page.next; more = page.more;
        await nextFrame();
      }
      recordTiming('background.epg.match', performance.now() - start, matchedChannels, 0);
      const memory = await worker.call<{ wasm: number; js: number | null }>('epgMemory');
      recordTiming('background.epg.worker_wasm_peak_bytes', memory.wasm);
      if (memory.js !== null) recordTiming('background.epg.worker_js_heap_bytes', memory.js);
      worker.close();
      await wait();
      if (!incremental) raw.epg_clear_bindings();
      for (let page = 0; page < pages; page++) {
        await wait();
        const bytes = await this.d.blobs.get(`epg-match:${generation}:${page}`);
        if (!bytes) throw new Error('cache de vínculos incompleto');
        raw.epg_restore_binding_page(dec.decode(bytes));
        await nextFrame();
      }
      return true;
    } finally {
      clearInterval(timer); worker.close();
      for (let page = 0; page < pages; page++) void this.d.blobs.delete(`epg-match:${generation}:${page}`);
    }
  }

  /** Baixa e importa uma fonte específica em fatias, sem travar a UI/vídeo. */
  async refreshSource(id: string, background = false): Promise<void> {
    const src = this.sources().find((s) => s.id === id);
    if (!src || !src.enabled) return;
    const url = src.url.indexOf('epg-secret://') === 0 ? this.d.store.load<Secrets>('secrets', {})[src.url.slice('epg-secret://'.length)] : src.url;
    if (!url) return;
    if (this.refreshing.has(id)) return;
    const ctl = cancellation();
    this.cancels.set(id, ctl);
    this.refreshing.add(id);
    this.d.status?.({ phase: 'epg', sourceId: id, message: `EPG: ${src.name}` });
    try {
      type HttpState = { etag?: string; modified?: string; size?: number; checkedAt?: number };
      const states = this.d.store.load<Record<string, HttpState>>('epg_http', {});
      const prior = states[id];
      const cacheKey = `epg:${id}`;
      const cached = !!prior && (this.d.blobs.listKeys ? (await this.d.blobs.listKeys(cacheKey)).includes(cacheKey) : !!(await this.d.blobs.get(cacheKey)));
      const headers: Record<string, string> = {};
      if (cached && prior?.etag) headers['If-None-Match'] = prior.etag;
      else if (cached && prior?.modified) headers['If-Modified-Since'] = prior.modified;
      let status = 0; let next: HttpState = {}; let unchanged = false;
      const opts = { timeoutMs: 120_000, signal: ctl.signal, userAgent: this.prefs().userAgent || undefined,
        headers, allowNotModified: !!cached,
        onResponse: (res: import('./net').ResponseLike) => {
          status = res.status;
          next = { etag: res.headers.get('etag') || undefined, modified: res.headers.get('last-modified') || undefined,
            size: Number(res.headers.get('content-length')) || undefined };
        },
        skipBody: () => {
          unchanged = !!cached && !!prior && ((!!prior.etag && prior.etag === next.etag) ||
            (!!prior.modified && prior.modified === next.modified && !!prior.size && prior.size === next.size));
          return unchanged;
        },
        beforeRead: async () => {
          while (background && this.d.isPlaying()) {
            if (ctl.signal.aborted) throw new Error('cancelado');
            await new Promise(resolve => setTimeout(resolve, 250));
          }
        }, requireStream: () => background };
      const manifest = await this.windowManifest(id);
      const workerResult = await this.refreshInWorker(id, url, prior, manifest, ctl.signal, background, opts.beforeRead)
        ?? await this.refreshStreamInMain(id, url, prior, manifest, ctl.signal, opts.beforeRead);
      if (workerResult) {
        states[id] = workerResult.unchanged ? { ...prior, checkedAt: this.d.nowSec() } :
          { ...workerResult.meta, size: workerResult.meta.size ?? workerResult.received, checkedAt: this.d.nowSec() };
        this.d.store.save('epg_http', states);
        if (!workerResult.unchanged) { this.d.onUserDataChanged(); this.d.onUpdated?.('sources'); }
        this.d.status?.({ phase: 'done', sourceId: id, message: `EPG ${this.sources().find(s => s.id === id)?.programme_count ?? 0}` });
        return;
      }
      let bytes: Uint8Array;
      if (this.d.net.fetchStream) {
        const chunks: Uint8Array[] = [];
        await this.d.net.fetchStream(url, opts, chunk => { chunks.push(chunk); });
        if ((status === 304 || unchanged) && cached) {
          states[id] = { ...prior, checkedAt: this.d.nowSec() };
          this.d.store.save('epg_http', states);
          return;
        }
        bytes = await concatAsync(chunks);
      } else {
        bytes = await this.d.net.fetchBytes(url, opts);
        if (status === 304 && cached) {
          states[id] = { ...prior, checkedAt: this.d.nowSec() };
          this.d.store.save('epg_http', states);
          return;
        }
      }
      await this.enqueue(async () => {
        await this.importSourceBytesSliced(id, bytes, ctl.signal, opts.beforeRead);
        await this.rematchSliced(false, opts.beforeRead);
      });
      await this.d.blobs.put(`epg:${id}`, bytes);
      states[id] = { ...next, size: bytes.length, checkedAt: this.d.nowSec() };
      this.d.store.save('epg_http', states);
      this.d.onUserDataChanged();
      this.d.onUpdated?.('sources');
      const updated = this.sources().find((s) => s.id === id);
      this.d.status?.({
        phase: 'done',
        sourceId: id,
        message: `EPG ${updated?.programme_count ?? 0}`,
      });
    } catch (err) {
      if (ctl.signal.aborted) return;
      const rawMessage = err instanceof Error ? err.message : String(err);
      const msg = /https?:|username|password/i.test(rawMessage) ? 'erro ao atualizar guia' : rawMessage;
      this.raw().epg_set_source_error?.(id, msg);
      this.d.onUserDataChanged();
      this.d.onUpdated?.('sources');
      this.d.status?.({ phase: 'error', sourceId: id, message: msg });
      throw err;
    } finally {
      if (this.cancels.get(id) === ctl) this.cancels.delete(id);
      this.refreshing.delete(id);
    }
  }

  /** Baixa as fontes vencidas (nunca durante reprodução ativa, a menos que `force = true`). */
  async autoRefreshDue(force = false): Promise<void> {
    if (!force && this.d.isPlaying()) return;
    const pending = this.d.store.load<Record<string, string>>('epg_pending_providers', {});
    const secrets = this.d.store.load<Secrets>('secrets', {});
    for (const sourceId of Object.keys(pending)) {
      const url = secrets[pending[sourceId]];
      if (url) await this.registerProviderSource(url, sourceId);
    }
    for (const url of this.pendingProvider) {
      this.pendingProvider.delete(url);
      await this.registerProviderSource(url);
    }
    const p = this.prefs();
    const maxAgeSec = Math.max(1, p.epgRefreshHours) * 3600;
    const now = this.d.nowSec();
    for (const s of this.sources()) {
      if (!s.enabled) continue;
      const checked = this.d.store.load<Record<string, { checkedAt?: number }>>('epg_http', {})[s.id]?.checkedAt;
      const last = Math.max(s.last_loaded_at ?? 0, checked ?? 0);
      const stale = !last || now - last > maxAgeSec;
      if (!force && !stale) continue;
      const backoff = this.d.store.load<Record<string, { until: number; fails: number }>>('epg_refresh_backoff', {});
      if (!force && (backoff[s.id]?.until ?? 0) > now) continue;
      try {
        await this.refreshSource(s.id, !force);
        if (backoff[s.id]) { delete backoff[s.id]; this.d.store.save('epg_refresh_backoff', backoff); }
      } catch {
        // O erro já foi gravado em `last_error` na própria fonte; o recuo evita insistir a cada abertura.
        const fails = Math.min((backoff[s.id]?.fails ?? 0) + 1, 6);
        backoff[s.id] = { fails, until: now + Math.min(15 * 60 * 2 ** (fails - 1), 6 * 3600) };
        this.d.store.save('epg_refresh_backoff', backoff);
      }
    }
  }

  async refreshAllEnabled(): Promise<void> {
    await this.autoRefreshDue(true);
  }

  /** Reexecuta o casamento em fatias (recarregando antes fontes podadas para cobrir canais novos). */
  async rematch(): Promise<void> {
    return this.enqueue(async () => {
      const pruned = this.prunedSources();
      for (const s of this.sources()) {
        if (s.enabled && pruned.has(s.id)) {
          await this.rehydrateFromBlob(s.id);
        }
      }
      await this.rematchSliced(true);
    });
  }

  private hasLoadedSchedule(id: string): boolean {
    const s = this.sources().find((x) => x.id === id);
    return Boolean(s && s.programme_count > 0 && !this.prunedSources().has(id));
  }

  private async rehydrateFromBlob(id: string): Promise<void> {
    const manifest = await this.windowManifest(id);
    if (manifest) {
      const source = this.sources().find(s => s.id === id);
      await this.adoptWindow(id, manifest, undefined, undefined, source?.last_loaded_at ?? this.d.nowSec());
      return;
    }
    const bytes = await this.d.blobs.get(`epg:${id}`);
    if (!bytes || bytes.byteLength === 0) return;
    await this.importSourceBytesSliced(id, bytes);
  }

  private async importSourceBytesSliced(id: string, bytes: Uint8Array, signal?: AbortSignal, pause?: () => Promise<void>): Promise<void> {
    const raw = this.raw();
    const now = this.d.nowSec();
    const from = now - EPG_RETENTION_PAST_SECS;
    const to = now + EPG_RETENTION_FUTURE_SECS;

    if (raw.epg_import_source_begin && raw.epg_import_source_step && raw.epg_import_source_finish) {
      await pause?.();
      timeSync('background.epg.import.begin', () => raw.epg_import_source_begin!(id, bytes, from, to, now));
      let more = true;
      const samples = new TimingSamples();
      try {
      while (more) {
        await pause?.();
        if (signal?.aborted) throw new Error('cancelado');
        const t0 = perfNow();
        do {
          more = samples.sample(() => raw.epg_import_source_step!(XMLTV_STEP_LIMIT));
          if (signal?.aborted) throw new Error('cancelado');
        } while (more && perfNow() - t0 < SLICE_BUDGET_MS);
        if (more) await nextFrame();
      }
      samples.flush('background.epg.import.step');
      timeSync('background.epg.import.finish', () => raw.epg_import_source_finish!(now));
      } catch (err) { raw.epg_import_source_abort?.(); throw err; }
      return;
    }

    if (raw.import_xmltv_source) {
      raw.import_xmltv_source(id, bytes, from, to, now);
    }
  }

  private async rematchSliced(incremental = false, pause?: () => Promise<void>, persist = true): Promise<void> {
    const raw = this.raw();
    await pause?.();
    const workerMatched = await this.matchExistingInWorker(incremental, pause);
    if (!workerMatched && raw.epg_rematch_begin && raw.epg_rematch_step && raw.epg_rematch_finish) {
      const moreStart = timeSync('background.epg.rematch.begin', () => incremental && raw.epg_rematch_incremental_begin ? raw.epg_rematch_incremental_begin(true) : raw.epg_rematch_begin!(true));
      let more = moreStart;
      const samples = new TimingSamples();
      while (more) {
        await pause?.();
        const t0 = perfNow();
        do {
          more = samples.sample(() => raw.epg_rematch_step!(REMATCH_STEP_LIMIT));
        } while (more && perfNow() - t0 < SLICE_BUDGET_MS);
        if (more) await nextFrame();
      }
      samples.flush('background.epg.rematch.step');
      timeSync('background.epg.rematch.finish', () => raw.epg_rematch_finish!());
    } else if (!workerMatched) {
      raw.epg_rematch?.();
    }
    this.d.onUpdated?.('bindings');
    if (persist) await this.saveBindingCache(pause);
    this.scheduleTopicReindex();
  }

  // ---------------------------------------------------------------- Vínculo manual

  channelBinding(channelId: string): ChannelEpgBinding | null {
    const fn = this.raw().epg_channel_binding;
    if (!fn) return null;
    try {
      return JSON.parse(fn.call(this.raw(), channelId)) as ChannelEpgBinding | null;
    } catch {
      return null;
    }
  }

  channelCandidates(channelId: string, query: string, limit = 30): EpgChannelCandidate[] {
    const fn = this.raw().epg_channel_candidates;
    if (!fn) return [];
    return JSON.parse(fn.call(this.raw(), channelId, query, limit)) as EpgChannelCandidate[];
  }

  async setChannelOverride(channelId: string, epgId: string, sourceId?: string | null): Promise<void> {
    if (sourceId && this.prunedSources().has(sourceId)) {
      await this.enqueue(async () => {
        await this.rehydrateFromBlob(sourceId);
      });
    }
    this.raw().set_channel_epg_override?.(channelId, epgId, sourceId ?? null);
    this.d.store.save('epg_binding_revision', this.d.store.load<number>('epg_binding_revision', 0) + 1);
    void this.enqueue(() => this.saveBindingCache());
    this.d.onUserDataChanged();
    this.d.onUpdated?.('bindings');
    this.scheduleTopicReindex();
  }

  clearChannelOverride(channelId: string): void {
    this.raw().clear_channel_epg_override?.(channelId);
    this.d.store.save('epg_binding_revision', this.d.store.load<number>('epg_binding_revision', 0) + 1);
    void this.enqueue(() => this.saveBindingCache());
    this.d.onUserDataChanged();
    this.d.onUpdated?.('bindings');
    this.scheduleTopicReindex();
  }

  // ---------------------------------------------------------------- Temas (6 horas)

  isTopicIndexReady(): boolean {
    if (this.raw().epg_is_topic_index_ready) {
      return Boolean(this.raw().epg_is_topic_index_ready!());
    }
    return this.topicReady;
  }

  scheduleTopicReindex(): void {
    if (this.topicTimer !== null) {
      clearTimeout(this.topicTimer);
      this.topicTimer = null;
    }
    this.topicEpoch += 1;
    const epoch = this.topicEpoch;
    const raw = this.raw();
    if (!raw.epg_topic_index_begin || !raw.epg_topic_index_step) {
      this.topicReady = true;
      return;
    }
    this.topicReady = false;
    timeSync('background.epg.topic.begin', () => raw.epg_topic_index_begin!(this.d.nowSec()));
    const samples = new TimingSamples();
    const pump = () => {
      if (epoch !== this.topicEpoch) { samples.flush('background.epg.topic.step'); return; }
      const t0 = perfNow();
      let more = false;
      do {
        more = samples.sample(() => raw.epg_topic_index_step!(TOPIC_STEP_LIMIT));
      } while (more && perfNow() - t0 < SLICE_BUDGET_MS);
      if (more) {
        this.topicTimer = setTimeout(pump, 16);
      } else {
        this.topicTimer = null;
        samples.flush('background.epg.topic.step');
        this.topicReady = true;
        this.d.onUpdated?.('topics');
      }
    };
    this.topicTimer = setTimeout(pump, 0);
  }

  topicNow(
    topic: EpgTopicId,
    modality: string | null | undefined,
    offset = 0,
    limit = 40,
  ): TopicGuideResult {
    const fn = this.raw().epg_topic_now;
    if (!fn) {
      return {
        total: 0,
        ready: true,
        index_ready: true,
        topic_counts: {},
        sport_modalities: [],
        items: [],
      };
    }
    return JSON.parse(fn.call(this.raw(), topic, modality ?? null, this.d.nowSec(), offset, limit)) as TopicGuideResult;
  }

  // ---------------------------------------------------------------- Lista de desejos

  wishlist(): string[] {
    const fn = this.raw().epg_wishlist_json;
    if (!fn) return [];
    try {
      return JSON.parse(fn.call(this.raw())) as string[];
    } catch {
      return [];
    }
  }

  addWishlist(keyword: string): string[] {
    const fn = this.raw().epg_add_wishlist;
    if (!fn) return [];
    const out = JSON.parse(fn.call(this.raw(), keyword)) as string[];
    this.d.onUserDataChanged();
    return out;
  }

  removeWishlist(keyword: string): string[] {
    const fn = this.raw().epg_remove_wishlist;
    if (!fn) return [];
    const out = JSON.parse(fn.call(this.raw(), keyword)) as string[];
    this.d.onUserDataChanged();
    return out;
  }

  markWishlistSeen(alertKey: string): void {
    this.raw().epg_mark_wishlist_seen?.(alertKey, this.d.nowSec());
    this.d.onUserDataChanged();
  }

  wishlistMatches(): WishlistMatch[] {
    const fn = this.raw().epg_wishlist_matches;
    if (!fn) return [];
    try {
      return JSON.parse(fn.call(this.raw(), this.d.nowSec())) as WishlistMatch[];
    } catch {
      return [];
    }
  }
}

function perfNow(): number {
  return typeof performance !== 'undefined' && typeof performance.now === 'function'
    ? performance.now()
    : Date.now();
}

function nextFrame(): Promise<void> {
  return new Promise((r) => setTimeout(r, 16));
}
