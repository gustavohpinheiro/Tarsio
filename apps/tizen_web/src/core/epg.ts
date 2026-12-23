// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
import { cancellation, MAX_DECODED_XMLTV, type Net } from './net';
import { recordTiming, timeSync, timingsEnabled, TimingSamples } from './timings';
import { concatAsync, isPackedStore } from './blobs';
import { isThinShell } from './thin';
import { GuideWorkerPool, type GuideWorkers } from './epg-worker';
import { clearNoRange, clearPartial, sweepPartials, type PartialStore } from './epg-partial';
import { importGuideStream, type GuideStats, isPausedForPlayback, windowPageKey, EPG_PAGE_SIZE, EPG_RETENTION_FUTURE_SECS, EPG_RETENTION_PAST_SECS } from './epg-stream';

/** O catálogo ou a configuração mudou durante um casamento: um novo casamento já foi (ou será) pedido por quem mudou. */
class StaleGuideError extends Error { constructor() { super('catálogo ou guia alterado'); this.name = 'StaleGuideError'; } }

const SLICE_BUDGET_MS = 4;
const XMLTV_STEP_LIMIT = 8;
const REMATCH_STEP_LIMIT = 8;
const TOPIC_STEP_LIMIT = 8;
const enc = new TextEncoder();
const dec = new TextDecoder();
type WindowManifest = { generation: string; pages: number };
type BindingManifest = WindowManifest & { signature: string };
/** `renewAt`: a shortened guide is downloaded whole again from this time on, before it runs out. */
type EpgHttpState = { etag?: string; modified?: string; size?: number; checkedAt?: number; renewAt?: number };

export interface EpgManagerDeps {
  core: Core;
  net: Net;
  store: Store;
  blobs: BlobStore;
  nowSec: () => number;
  isPlaying: () => boolean;
  /** Lista IPTV ligada? O guia derivado de uma lista desligada não é sondado nem baixado. */
  listEnabled?: (sourceId: string) => boolean;
  onUserDataChanged: () => void;
  /** Pedido do usuário (atualizar, cadastrar) feito durante reprodução ou gravação: fica para depois. */
  onDeferred?: () => void;
  /** Falso desativa o Worker de guia (testes e medições da thread principal); o padrão usa Worker quando existe. */
  useWorker?: boolean;
  /** Fornece o worker do guia (testes); o padrão é um único worker reaproveitado e encerrado quando ocioso. */
  guideWorkers?: GuideWorkers;
  onUpdated?: (reason: 'sources' | 'bindings' | 'topics') => void;
  /** Casco fino: quem baixa o guia e casa os canais é o núcleo nativo. O padrão detecta a ponte. */
  native?: boolean;
  status?: (ev: { phase: 'epg' | 'idle' | 'done' | 'error'; sourceId: string; message: string }) => void;
}

/**
 * Coordena múltiplas fontes de EPG (auto/manual), importação em fatias sem bloquear a TV,
 * remoção de grades redundantes de menor prioridade, índice temático de 6h e lista de desejos.
 */
const isCatalogChange = (error: unknown): boolean => /epg_catalog_changed/.test(error instanceof Error ? error.message : String(error));

export class EpgManager {
  private serial: Promise<void> = Promise.resolve();
  private refreshing = new Set<string>();
  private readonly cancels = new Map<string, { signal: AbortSignal; abort(): void }>();
  private readonly probing = new Set<string>();
  private readonly pendingProvider = new Set<string>();
  /** Fontes interrompidas ou pedidas durante a reprodução: baixadas depois, vencidas ou não. */
  private readonly deferred = new Set<string>();
  private readonly probes = new Set<{ abort(): void }>();
  private holdUntil = 0;
  private staleRetries = 0;
  private topicReady = false;
  private topicTimer: ReturnType<typeof setTimeout> | null = null;
  private topicEpoch = 0;
  private readonly pool: GuideWorkers;
  private readonly native: boolean;
  private heldAt = 0;

  constructor(private readonly d: EpgManagerDeps) {
    this.native = d.native ?? isThinShell();
    this.pool = d.guideWorkers ?? new GuideWorkerPool({ diagnostics: () => timingsEnabled() });
  }

  dispose(): void {
    this.pool.close();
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

  /** Como `sources()`, mas `null` quando a leitura falha (para quem não pode confundir erro com lista vazia). */
  private sourcesStrict(): EpgSourceConfig[] | null {
    const fn = this.raw().epg_sources_json;
    if (!fn) return null;
    try { return JSON.parse(fn.call(this.raw())) as EpgSourceConfig[]; } catch { return null; }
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

  /** Há reprodução ou gravação, ou uma está para abrir. */
  private busy(): boolean {
    return this.d.isPlaying() || Date.now() < this.holdUntil;
  }

  /**
   * Chamado antes de um vídeo (ou gravação) conectar: derruba os downloads do guia em andamento, mesmo parados à
   * espera dos cabeçalhos. O que foi interrompido volta quando nada mais tocar.
   */
  holdForPlayback(): void {
    this.holdUntil = Date.now() + 3000;
    if (this.native) {
      this.heldAt = Date.now();
      this.raw().epg_hold?.();
      return;
    }
    for (const [id, ctl] of this.cancels) { this.deferred.add(id); ctl.abort(); }
    for (const probe of this.probes) probe.abort();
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

  /** Ação sobre as fontes no núcleo nativo: a resposta é a lista atualizada. */
  private nativeSources(method: 'epg_add_source' | 'epg_set_source_enabled' | 'epg_move_source' | 'epg_set_source_offset' | 'epg_remove_source' | 'epg_clear_source_cache', ...args: unknown[]): EpgSourceConfig[] {
    const raw = this.raw() as unknown as Record<string, (...values: unknown[]) => string>;
    const reply = raw[method](...args);
    this.d.onUpdated?.('sources');
    return reply ? (JSON.parse(reply) as EpgSourceConfig[]) : this.sources();
  }

  /**
   * Casco fino, chamado sempre que o app está à toa ou o catálogo muda: o nativo baixa o que estiver vencido.
   * Com vídeo tocando, ao contrário, os downloads param (nenhuma rede de fundo durante a reprodução).
   */
  maintainNative(): void {
    if (!this.native) return;
    if (!this.busy()) {
      this.raw().epg_refresh_if_stale?.();
      return;
    }
    // o nativo segura por 5 s: renova antes disso
    if (Date.now() - this.heldAt < 3000) return;
    this.heldAt = Date.now();
    this.raw().epg_hold?.();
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

  private dismissedAuto(): string[] {
    try { return JSON.parse(this.raw().epg_dismissed_json?.() ?? '[]') as string[]; } catch { return []; }
  }

  /** Recuo exponencial da sondagem: 15 min, 30 min, 1 h ... no máximo 6 h (lê e grava na mesma etapa síncrona). */
  private recordProbeFailure(key: string): void {
    const until = this.d.store.load<Record<string, number>>('epg_probe_backoff', {});
    const fails = this.d.store.load<Record<string, number>>('epg_probe_fails', {});
    const count = Math.min((fails[key] ?? 0) + 1, 6);
    fails[key] = count; until[key] = this.d.nowSec() + Math.min(900 * 2 ** (count - 1), 6 * 3600);
    this.d.store.save('epg_probe_fails', fails); this.d.store.save('epg_probe_backoff', until);
  }

  private clearProbeBackoff(key: string): void {
    const until = this.d.store.load<Record<string, number>>('epg_probe_backoff', {});
    const fails = this.d.store.load<Record<string, number>>('epg_probe_fails', {});
    delete until[key]; delete fails[key];
    this.d.store.save('epg_probe_backoff', until); this.d.store.save('epg_probe_fails', fails);
  }

  async registerProviderSource(url: string, sourceId?: string): Promise<void> {
    const secretKey = this.secretKey(url);
    const key = secretKey.slice('epg-provider:'.length);
    const storedUrl = 'epg-secret://' + secretKey;
    const register = this.raw().epg_register_provider_source;
    const existing = this.sources().find(s => s.url === url || s.url === storedUrl);
    if (existing) {
      // Fonte de versão anterior (já migrada ou não): só falta o painel, que habilita o casamento por id de stream.
      if (register && !existing.panel) {
        register.call(this.raw(), existing.url, url);
        if (this.sources().find(s => s.id === existing.id)?.panel) { this.d.onUserDataChanged(); void this.rematch().catch(() => {}); }
      }
      if (sourceId) this.forgetProviderCandidate(sourceId);
      return;
    }
    if (this.probing.has(url)) return;
    if (!register) return;
    // Guia automático que a pessoa removeu não volta a ser sondado.
    if (this.dismissedAuto().some(dismissed => dismissed === storedUrl || dismissed === url)) {
      if (sourceId) this.forgetProviderCandidate(sourceId);
      return;
    }
    if (sourceId) {
      const pending = this.d.store.load<Record<string, string>>('epg_pending_providers', {});
      const secrets = this.d.store.load<Secrets>('secrets', {});
      pending[sourceId] = secretKey;
      secrets[secretKey] = url;
      this.d.store.save('secrets', secrets);
      this.d.store.save('epg_pending_providers', pending);
    }
    if ((this.d.store.load<Record<string, number>>('epg_probe_backoff', {})[key] ?? 0) > this.d.nowSec()) return;
    if (this.busy()) { this.pendingProvider.add(url); return; }
    this.pendingProvider.delete(url);
    this.probing.add(url);
    const ctl = cancellation();
    let held = false;
    const probe = { abort: () => { held = true; this.pendingProvider.add(url); ctl.abort(); } };
    this.probes.add(probe);
    const timer = setTimeout(() => ctl.abort(), 15000);
    try {
      const response = await this.d.net.open(url, { signal: ctl.signal, headers: { Range: 'bytes=0-1023' }, userAgent: this.prefs().userAgent || undefined });
      if (!response.ok) throw new Error('sondagem indisponível');
      const reader = response.body?.getReader?.();
      if (!reader?.cancel) throw new Error('sondagem em fluxo indisponível');
      await reader.cancel();
      if (sourceId && this.d.store.load<Record<string, string>>('epg_pending_providers', {})[sourceId] !== secretKey) return;
      this.clearProbeBackoff(key);
      const secrets = this.d.store.load<Secrets>('secrets', {});
      secrets[secretKey] = url;
      this.d.store.save('secrets', secrets);
      register.call(this.raw(), storedUrl, url);
      if (sourceId) {
        const created = this.sources().find(s => s.url === storedUrl);
        if (created) {
          const origins = this.d.store.load<Record<string, string>>('epg_origin', {});
          origins[created.id] = sourceId;
          this.d.store.save('epg_origin', origins);
        }
        this.forgetProviderCandidate(sourceId);
      }
      this.d.onUserDataChanged();
      this.d.onUpdated?.('sources');
      if (!this.busy()) void this.autoRefreshDue(false).catch(() => {});
    } catch {
      if (!held) this.recordProbeFailure(key);
    } finally {
      this.probes.delete(probe);
      clearTimeout(timer);
      ctl.abort();
      this.probing.delete(url);
    }
  }

  async addSource(name: string, url: string, autoLoad = true): Promise<EpgSourceConfig[]> {
    if (this.native) {
      const list = this.nativeSources('epg_add_source', name, url.trim());
      if (this.busy()) this.d.onDeferred?.();
      return list;
    }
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
    if (this.native) return this.nativeSources('epg_set_source_enabled', id, enabled);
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
    if (this.native) return this.nativeSources('epg_move_source', id, delta);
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
    if (this.native) return this.nativeSources('epg_set_source_offset', id, offsetMinutes);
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
    if (this.native) return this.nativeSources('epg_remove_source', id);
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
    await clearPartial(this.partialStore(), id).catch(() => undefined);
    await clearNoRange(this.partialStore(), id);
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
    if (this.native) return this.nativeSources('epg_clear_source_cache', id);
    const fn = this.raw().epg_clear_source_cache;
    if (!fn) return [];
    fn.call(this.raw(), id);
    await this.d.blobs.delete(`epg:${id}`);
    await this.deleteWindow(id);
    await clearPartial(this.partialStore(), id).catch(() => undefined);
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

  /** URLs de guia com usuário/senha gravadas em claro por versões antigas passam para o cofre (pg-secret://). */
  migratePlainCredentials(): void {
    const rewrite = this.raw().epg_rewrite_urls;
    if (!rewrite) return;
    const isPlainSensitive = (url: string) => {
      if (url.indexOf('epg-secret://') === 0) return false;
      try {
        const parsed = new URL(url);
        let sensitive = !!parsed.username || !!parsed.password;
        parsed.searchParams.forEach((_value, key) => { if (/^(username|password|token|auth|key)$/i.test(key)) sensitive = true; });
        return sensitive;
      } catch { return false; }
    };
    const urls = new Set<string>([...this.sources().map(s => s.url), ...this.dismissedAuto()].filter(isPlainSensitive));
    if (urls.size === 0) return;
    const map: Record<string, string> = {};
    urls.forEach(url => { map[url] = this.protectUrl(url); });
    rewrite.call(this.raw(), JSON.stringify(map));
    this.d.onUserDataChanged();
  }

  /** Carrega os blobs salvos de todas as fontes habilitadas (em fatias <= 16 ms). */
  async loadCachedAll(): Promise<void> {
    await this.migrateLegacyIfNeeded();
    this.migratePlainCredentials();
    return this.enqueue(async () => {
      const list = this.sources();
      let loadedAny = false;
      for (const s of list) {
        if (!s.enabled) continue;
        const manifest = await this.windowManifest(s.id);
        if (manifest) {
          try { await this.adoptWindow(s.id, manifest, s.last_loaded_at ?? this.d.nowSec()); loadedAny = true; continue; }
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
  private pageKey(id: string, generation: string, page: number): string { return windowPageKey(id, generation, page); }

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

  /** Gravação local (sem rede): roda também durante a reprodução. */
  private async saveBindingCache(): Promise<void> {
    const raw = this.raw();
    if (!raw.epg_binding_page) return;
    const signature = await this.bindingSignature();
    if (!signature) return;
    const epoch = raw.parsed_cache_epoch?.();
    const generation = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    let offset = 0; let pages = 0; let more = true;
    try {
      while (more) {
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

  private async adoptWindow(id: string, manifest: WindowManifest, loadedAt = this.d.nowSec()): Promise<void> {
    const raw = this.raw(); const now = this.d.nowSec();
    if (!raw.epg_stream_begin || !raw.epg_adopt_page || !raw.epg_adopt_end || !raw.epg_import_source_step || !raw.epg_import_source_finish) throw new Error('Publicação de guia indisponível');
    raw.epg_stream_begin(id, now - EPG_RETENTION_PAST_SECS, now + EPG_RETENTION_FUTURE_SECS, now);
    try {
      const started = performance.now();
      const adopts = new TimingSamples(); const steps = new TimingSamples();
      for (let i = 0; i < manifest.pages; i++) {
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
        const slice = performance.now();
        do { more = steps.sample(() => raw.epg_import_source_step!(8)); } while (more && performance.now() - slice < SLICE_BUDGET_MS);
        if (more) await nextFrame();
      }
      steps.flush('background.epg.adopt_step');
      timeSync('background.epg.adopt_finish', () => raw.epg_import_source_finish!(loadedAt));
      recordTiming('background.epg.publish', performance.now() - started);
    } catch (error) { raw.epg_import_source_abort?.(); throw error; }
  }

  private workerUsable(): boolean {
    const raw = this.raw();
    return typeof Worker !== 'undefined' && this.d.useWorker !== false && !!raw.epg_stream_begin && !!raw.epg_adopt_page && !!raw.epg_channels_for_match && !!raw.epg_restore_binding_page && !!raw.epg_clear_bindings && !!raw.epg_source_page;
  }

  private newGeneration(): string { return `${Date.now()}-${Math.random().toString(36).slice(2)}`; }

  /**
   * Pausa do guia: qualquer atualização (também a manual) cede à reprodução. O download solta a conexão
   * e recomeça depois (`yieldOnPause`), sem segurar worker nem a fila do gerenciador.
   */
  private playbackHooks(signal: AbortSignal): { isPaused: () => boolean; waitResume: () => Promise<void>; yieldOnPause: boolean; partial: PartialStore } {
    return { isPaused: () => this.d.isPlaying(), waitResume: () => this.untilIdle(signal), yieldOnPause: true, partial: this.partialStore() };
  }

  /** Parcial do download em disco (bytes crus, sem recompressão do armazenamento empacotado). */
  private partialStore(): PartialStore {
    const blobs = this.d.blobs;
    if (isPackedStore(blobs)) return { put: (key, bytes, signal) => blobs.putStored(key, bytes, signal), get: key => blobs.getStored(key), delete: key => blobs.delete(key), listKeys: prefix => blobs.listKeys(prefix) };
    return blobs;
  }

  /** Espera o fim da reprodução (fora de worker e fila). */
  private async untilIdle(signal: AbortSignal): Promise<void> {
    while (this.busy()) {
      if (signal.aborted) throw new DOMException('Cancelado', 'AbortError');
      await new Promise(resolve => setTimeout(resolve, 250));
    }
  }

  /** Repete `run` enquanto ele for interrompido por reprodução, esperando o fim dela fora de qualquer vaga. */
  private async retryWhilePlaying<T>(signal: AbortSignal, run: () => Promise<T>): Promise<T> {
    for (;;) {
      await this.untilIdle(signal);
      try { return await run(); }
      catch (error) { if (!isPausedForPlayback(error) || signal.aborted) throw error; }
    }
  }

  /** Adota na interface, só então grava o manifesto (a janela passa a existir) e recasa contra o catálogo ATUAL. */
  private async publishWindow(id: string, generated: WindowManifest, previous: WindowManifest | null): Promise<void> {
    const pageKeys = (m: WindowManifest) => Array.from({ length: m.pages }, (_, i) => windowPageKey(id, m.generation, i));
    const discard = () => { for (const key of pageKeys(generated)) void this.d.blobs.delete(key); };
    if (!this.sources().some(s => s.id === id)) { discard(); return; }
    await this.enqueue(async () => {
      // O download já vale: catálogo ou configuração que mudaram no meio só pedem novo casamento, nunca descartam a janela.
      let stale: unknown;
      if (this.sources().some(s => s.id === id && s.enabled)) {
        try {
          try { await this.adoptWindow(id, generated); }
          catch (error) { if (!isCatalogChange(error)) throw error; await this.adoptWindow(id, generated); }
        } catch (error) {
          // Janela que esta página não consegue carregar não vira a guardada: a anterior continua valendo.
          if (!isCatalogChange(error)) { discard(); throw error; }
          stale = error;
        }
      }
      if (!this.sources().some(s => s.id === id)) { discard(); return; }
      await this.d.blobs.put(this.windowKey(id), enc.encode(JSON.stringify(generated)));
      if (previous && previous.generation !== generated.generation) for (const key of pageKeys(previous)) void this.d.blobs.delete(key);
      try { await this.d.blobs.delete(`epg:${id}`); } catch { /* limpeza posterior */ }
      if (stale) throw stale;
      await this.rematchSliced(false);
    });
  }

  /** Sem Worker: o mesmo download em fluxo, mas alimentando o núcleo desta thread em fatias (sem acumular o XMLTV). */
  private async refreshStreamInMain(id: string, url: string, prior: EpgHttpState | undefined, manifest: WindowManifest | null,
    signal: AbortSignal, background: boolean): Promise<{ unchanged: boolean; meta: EpgHttpState; received?: number; stats?: GuideStats } | null> {
    const raw = this.raw();
    if (!raw.epg_stream_begin || !raw.epg_source_page || typeof this.d.net.fetchStream !== 'function') return null;
    const hadProgrammes = (this.sources().find(s => s.id === id)?.programme_count ?? 0) > 0;
    // A espera pela reprodução fica FORA da fila: recasamentos e demais pedidos não ficam presos atrás de um download pausado.
    return this.retryWhilePlaying(signal, () => this.enqueue(async () => {
      const result = await importGuideStream(raw, this.d.net, { id, url, now: this.d.nowSec(), userAgent: this.prefs().userAgent || undefined,
        prior, cached: !!manifest }, { signal, prefix: 'background.epg.', ...this.playbackHooks(signal) });
      if (result.unchanged) return result;
      const count = result.stats?.epg_channels ?? 0;
      if (count === 0 && manifest && hadProgrammes) {
        // Guia vazio não apaga uma janela boa: readota a anterior no lugar do que acabou de ser importado.
        await this.adoptWindow(id, manifest);
        return { unchanged: true, meta: result.meta, received: 0 };
      }
      const generated: WindowManifest = { generation: this.newGeneration(), pages: Math.ceil(count / EPG_PAGE_SIZE) };
      try {
        for (let page = 0; page < generated.pages; page++) {
          if (signal.aborted) throw new Error('cancelado');
          await this.d.blobs.put(windowPageKey(id, generated.generation, page), enc.encode(raw.epg_source_page!(id, page * EPG_PAGE_SIZE, EPG_PAGE_SIZE)), signal);
          await nextFrame();
        }
        await this.d.blobs.put(this.windowKey(id), enc.encode(JSON.stringify(generated)), signal);
      } catch (error) {
        for (let i = 0; i < generated.pages; i++) void this.d.blobs.delete(windowPageKey(id, generated.generation, i));
        throw error;
      }
      if (manifest && manifest.generation !== generated.generation) for (let i = 0; i < manifest.pages; i++) void this.d.blobs.delete(windowPageKey(id, manifest.generation, i));
      try { await this.d.blobs.delete(`epg:${id}`); } catch { /* limpeza posterior */ }
      await this.rematchSliced(false);
      return result;
    }));
  }

  /** Download e importação no worker do guia; a janela vai do worker ao IndexedDB sem passar pela interface. */
  private async refreshInWorker(id: string, url: string, prior: EpgHttpState | undefined, manifest: WindowManifest | null,
    signal: AbortSignal, background: boolean): Promise<{ unchanged: boolean; meta: EpgHttpState; received?: number; stats?: GuideStats } | null> {
    if (!this.workerUsable()) return null;
    type Streamed = { unchanged: boolean; meta: EpgHttpState; received?: number; stats?: GuideStats; pages?: number };
    let generation = '';
    const hadProgrammes = (this.sources().find(s => s.id === id)?.programme_count ?? 0) > 0;
    const result = await this.retryWhilePlaying<Streamed | null>(signal, () => this.pool.use<Streamed>(async worker => {
      generation = this.newGeneration();
      const control = () => worker.setRefreshControl(this.d.isPlaying());
      control(); const timer = setInterval(control, 250);
      try {
        return await worker.call<Streamed>('epgStream', [{ id, url, user: this.raw().user_json(), now: this.d.nowSec(),
          userAgent: this.prefs().userAgent || undefined, dev: this.d.net.dev, prior, cached: !!manifest, generation }], { signal, waitForCancel: true });
      } finally { clearInterval(timer); worker.setRefreshControl(false); }
    }, signal));
    if (result === null) return null;
    if (result.unchanged) return result;
    if (!Number.isSafeInteger(result.pages) || (result.pages as number) < 0) throw new Error('resultado de guia inválido');
    // Guia vazio (`<tv></tv>`) não substitui uma janela boa: mantém a anterior e a validação antiga.
    if ((result.stats?.epg_channels ?? 0) === 0 && manifest && hadProgrammes) return { unchanged: true, meta: result.meta, received: 0 };
    await this.publishWindow(id, { generation, pages: result.pages as number }, manifest);
    return result;
  }

  /** Casa o catálogo no worker do guia (sem rede, por isso também durante a reprodução). `false` = use a thread principal. */
  private async matchExistingInWorker(incremental: boolean): Promise<boolean> {
    const raw = this.raw();
    if (!this.workerUsable()) return false;
    const enabled = this.sources().filter(s => s.enabled && s.channel_count > 0);
    const windows: Array<{ id: string; generation: string; pages: number }> = [];
    for (const source of enabled) {
      const manifest = await this.windowManifest(source.id);
      if (!manifest) return false; // cache legado: segue o caminho da thread principal
      windows.push({ id: source.id, generation: manifest.generation, pages: manifest.pages });
    }
    const epoch = raw.parsed_cache_epoch?.();
    const revision = this.d.store.load<number>('epg_binding_revision', 0);
    const configOf = () => JSON.stringify(this.sources().map(s => [s.id, s.enabled, s.offset_minutes, s.last_loaded_at]));
    const config = configOf();
    const check = () => {
      if (epoch !== raw.parsed_cache_epoch?.() || revision !== this.d.store.load<number>('epg_binding_revision', 0) || config !== configOf()) throw new StaleGuideError();
    };
    const generation = `match-${this.newGeneration()}`;
    let pages = 0;
    try {
      const matched = await this.pool.use<boolean>(async worker => {
        // Sem setRefreshControl aqui: o casamento não tem rede e não pode religar um download pausado pela reprodução.
        await worker.call('epgEnsure', [{ user: raw.user_json(), now: this.d.nowSec(), sources: windows }]);
        let offset = 0; let more = true; let matchedChannels = 0;
        const start = performance.now();
        while (more) {
          check();
          const page = JSON.parse(raw.epg_channels_for_match!(offset, 128, incremental)) as { channels: unknown[]; next: number; more: boolean };
          if (!Array.isArray(page.channels) || !Number.isSafeInteger(page.next) || page.next < offset || (page.more && page.next === offset)) throw new Error('página de canais inválida');
          matchedChannels += page.channels.length;
          const bytes = enc.encode(JSON.stringify(page.channels));
          const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
          const rows = await worker.call<string>('epgMatch', [buffer], { transfer: [buffer] });
          await this.d.blobs.put(`epg-match:${generation}:${pages}`, enc.encode(rows));
          pages++; offset = page.next; more = page.more;
          await nextFrame();
        }
        recordTiming('background.epg.match', performance.now() - start, matchedChannels, 0);
        const memory = await worker.call<{ wasm: number; js: number | null }>('epgMemory');
        recordTiming('background.epg.worker_wasm_peak_bytes', memory.wasm);
        if (memory.js !== null) recordTiming('background.epg.worker_js_heap_bytes', memory.js);
        return true;
      });
      if (matched === null) return false;
      check();
      if (!incremental) raw.epg_clear_bindings!();
      for (let page = 0; page < pages; page++) {
        check();
        const bytes = await this.d.blobs.get(`epg-match:${generation}:${page}`);
        if (!bytes) throw new Error('cache de vínculos incompleto');
        raw.epg_restore_binding_page!(dec.decode(bytes));
        await nextFrame();
      }
      return true;
    } finally {
      for (let page = 0; page < pages; page++) void this.d.blobs.delete(`epg-match:${generation}:${page}`);
    }
  }
  /** Baixa e importa uma fonte específica em fatias, sem travar a UI/vídeo. */
  async refreshSource(id: string, background = false): Promise<void> {
    if (this.native) {
      // o nativo marca o pedido e o refaz quando a reprodução acabar
      if (this.busy()) this.d.onDeferred?.();
      this.raw().epg_refresh_source?.(id);
      return;
    }
    const src = this.sources().find((s) => s.id === id);
    if (!src || !src.enabled) return;
    const url = src.url.indexOf('epg-secret://') === 0 ? this.d.store.load<Secrets>('secrets', {})[src.url.slice('epg-secret://'.length)] : src.url;
    if (!url) return;
    if (this.refreshing.has(id)) return;
    const ctl = cancellation();
    this.cancels.set(id, ctl);
    this.refreshing.add(id);
    // nada conecta com reprodução ou gravação: o pedido espera o fim dela
    if (this.busy()) {
      this.d.onDeferred?.();
      try { await this.untilIdle(ctl.signal); }
      catch { this.refreshing.delete(id); if (this.cancels.get(id) === ctl) this.cancels.delete(id); return; }
    }
    this.deferred.delete(id);
    this.d.status?.({ phase: 'epg', sourceId: id, message: `EPG: ${src.name}` });
    try {
      type HttpState = EpgHttpState;
      const states = this.d.store.load<Record<string, HttpState>>('epg_http', {});
      // A shortened guide near its end needs the file again even if the server says it did not change.
      const renewDue = (states[id]?.renewAt ?? Infinity) <= this.d.nowSec();
      const prior = renewDue ? undefined : states[id];
      const renewal = (horizon?: number | null) => horizon ? { renewAt: this.d.nowSec() + horizon / 2 } : {};
      // nothing better came (empty guide): keep what is stored and try again in an hour
      const unchangedState = () => ({ ...states[id], checkedAt: this.d.nowSec(), ...(renewDue ? { renewAt: this.d.nowSec() + 3600 } : {}) });
      const cacheKey = `epg:${id}`;
      const cached = !!prior && (this.d.blobs.listKeys ? (await this.d.blobs.listKeys(cacheKey)).includes(cacheKey) : !!(await this.d.blobs.get(cacheKey)));
      const headers: Record<string, string> = {};
      if (cached && prior?.etag) headers['If-None-Match'] = prior.etag;
      else if (cached && prior?.modified) headers['If-Modified-Since'] = prior.modified;
      let status = 0; let next: HttpState = {}; let unchanged = false;
      const opts = { timeoutMs: 120_000, signal: ctl.signal, userAgent: this.prefs().userAgent || undefined,
        headers, allowNotModified: !!cached, maxBytes: MAX_DECODED_XMLTV,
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
          while (this.d.isPlaying()) {
            if (ctl.signal.aborted) throw new Error('cancelado');
            await new Promise(resolve => setTimeout(resolve, 250));
          }
        }, requireStream: () => background };
      const manifest = await this.windowManifest(id);
      const workerResult = await this.refreshInWorker(id, url, prior, manifest, ctl.signal, background)
        ?? await this.refreshStreamInMain(id, url, prior, manifest, ctl.signal, background);
      if (workerResult) {
        states[id] = workerResult.unchanged ? unchangedState() :
          { ...workerResult.meta, size: workerResult.meta.size ?? workerResult.received, checkedAt: this.d.nowSec(), ...renewal(workerResult.stats?.horizon_secs) };
        this.d.store.save('epg_http', states);
        if (workerResult.unchanged) { this.d.status?.({ phase: 'idle', sourceId: id, message: '' }); return; }
        this.d.onUserDataChanged(); this.d.onUpdated?.('sources');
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
          this.d.status?.({ phase: 'idle', sourceId: id, message: '' });
          return;
        }
        bytes = await concatAsync(chunks);
      } else {
        bytes = await this.d.net.fetchBytes(url, opts);
        if (status === 304 && cached) {
          states[id] = { ...prior, checkedAt: this.d.nowSec() };
          this.d.store.save('epg_http', states);
          this.d.status?.({ phase: 'idle', sourceId: id, message: '' });
          return;
        }
      }
      let horizon: number | null | undefined;
      await this.enqueue(async () => {
        horizon = await this.importSourceBytesSliced(id, bytes, ctl.signal, opts.beforeRead);
        await this.rematchSliced(false);
      });
      await this.d.blobs.put(`epg:${id}`, bytes);
      states[id] = { ...next, size: bytes.length, checkedAt: this.d.nowSec(), ...renewal(horizon) };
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
      if (ctl.signal.aborted) { this.d.status?.({ phase: 'idle', sourceId: id, message: '' }); return; }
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
  /**
   * Guias derivados registrados antes da correção não têm origem gravada e seguiam atualizando com a
   * lista desligada: infere a lista pelo painel (host, porta e usuário). Ambíguo não grava.
   */
  inferOrigins(): void {
    const infer = this.raw().epg_infer_origins;
    if (!infer) return;
    try {
      const sources = this.d.core.snapshot().sources.map(s => ({ id: s.id, kind: s.kind, url: s.url, username: s.username ?? null }));
      const found = JSON.parse(infer.call(this.raw(), JSON.stringify(sources))) as Record<string, string>;
      const origins = this.d.store.load<Record<string, string>>('epg_origin', {});
      let changed = false;
      for (const id of Object.keys(found)) {
        if (origins[id]) continue;
        origins[id] = found[id];
        changed = true;
      }
      if (changed) this.d.store.save('epg_origin', origins);
    } catch { /* sem inferência: segue como antes */ }
  }

  async autoRefreshDue(force = false): Promise<void> {
    if (this.native) {
      if (force) this.raw().epg_refresh_all?.();
      else this.maintainNative();
      return;
    }
    // Parciais vencidos ou de fontes removidas não ficam ocupando o armazenamento da TV (atualização automática e manual).
    // Não varre se a lista de fontes não pôde ser lida (erro não é "nenhuma fonte").
    const live = this.sourcesStrict();
    if (live) await sweepPartials(this.partialStore(), live.map(s => s.id), Date.now()).catch(() => undefined);
    this.inferOrigins();
    if (!force && this.busy()) return;
    const pending = this.d.store.load<Record<string, string>>('epg_pending_providers', {});
    const secrets = this.d.store.load<Secrets>('secrets', {});
    for (const sourceId of Object.keys(pending)) {
      if (this.d.listEnabled?.(sourceId) === false) continue;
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
    const origins = this.d.store.load<Record<string, string>>('epg_origin', {});
    for (const s of this.sources()) {
      if (!s.enabled) continue;
      if (origins[s.id] && this.d.listEnabled?.(origins[s.id]) === false) continue;
      const checked = this.d.store.load<Record<string, { checkedAt?: number }>>('epg_http', {})[s.id]?.checkedAt;
      const last = Math.max(s.last_loaded_at ?? 0, checked ?? 0);
      const stale = !last || now - last > maxAgeSec || this.deferred.has(s.id) || this.renewDue(s.id);
      if (!force && !stale) continue;
      if (!force && (this.refreshBackoff()[s.id]?.until ?? 0) > now) continue;
      try {
        await this.refreshSource(s.id, !force);
        this.updateRefreshBackoff(s.id, null);
      } catch {
        // O erro já foi gravado em `last_error` na própria fonte; o recuo evita insistir a cada abertura.
        this.updateRefreshBackoff(s.id, 'fail');
      }
    }
  }

  private renewDue(id: string): boolean {
    return (this.d.store.load<Record<string, EpgHttpState>>('epg_http', {})[id]?.renewAt ?? Infinity) <= this.d.nowSec();
  }

  /** A shortened guide is about to run out: the app must not wait for the next boot or playback to renew it. */
  shortGuideDue(): boolean {
    if (this.native || this.busy()) return false;
    return this.sources().some(s => s.enabled && this.renewDue(s.id) && (this.refreshBackoff()[s.id]?.until ?? 0) <= this.d.nowSec());
  }

  private refreshBackoff(): Record<string, { until: number; fails: number }> {
    return this.d.store.load<Record<string, { until: number; fails: number }>>('epg_refresh_backoff', {});
  }

  /** Lê, altera e grava na mesma etapa síncrona: atualizações concorrentes de fontes diferentes nunca se sobrescrevem. */
  private updateRefreshBackoff(id: string, change: 'fail' | null): void {
    const all = this.refreshBackoff();
    if (change === null) { if (!all[id]) return; delete all[id]; }
    else {
      const fails = Math.min((all[id]?.fails ?? 0) + 1, 6);
      all[id] = { fails, until: this.d.nowSec() + Math.min(15 * 60 * 2 ** (fails - 1), 6 * 3600) };
    }
    this.d.store.save('epg_refresh_backoff', all);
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
      await this.adoptWindow(id, manifest, source?.last_loaded_at ?? this.d.nowSec());
      return;
    }
    const bytes = await this.d.blobs.get(`epg:${id}`);
    if (!bytes || bytes.byteLength === 0) return;
    await this.importSourceBytesSliced(id, bytes);
  }

  private async importSourceBytesSliced(id: string, bytes: Uint8Array, signal?: AbortSignal, pause?: () => Promise<void>): Promise<number | null | undefined> {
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
      const stats = timeSync('background.epg.import.finish', () => raw.epg_import_source_finish!(now));
      return (JSON.parse(stats) as GuideStats).horizon_secs;
      } catch (err) { raw.epg_import_source_abort?.(); throw err; }
    }

    if (raw.import_xmltv_source) {
      raw.import_xmltv_source(id, bytes, from, to, now);
    }
  }

  private async rematchSliced(incremental = false, persist = true): Promise<void> {
    const raw = this.raw();
    let workerMatched = false;
    try { workerMatched = await this.matchExistingInWorker(incremental); }
    catch (error) {
      if (!(error instanceof StaleGuideError)) throw error;
      // Catálogo, configuração ou vínculo manual mudaram no meio: refaz o casamento sobre o estado novo
      // (alguns desses eventos não pedem outro por conta própria). O limite evita laço se algo mudar sem parar.
      if (this.staleRetries < 5) { this.staleRetries++; void this.enqueue(() => this.rematchSliced(false, persist)).catch(() => undefined); }
      return;
    }
    if (!workerMatched && raw.epg_rematch_begin && raw.epg_rematch_step && raw.epg_rematch_finish) {
      const moreStart = timeSync('background.epg.rematch.begin', () => incremental && raw.epg_rematch_incremental_begin ? raw.epg_rematch_incremental_begin(true) : raw.epg_rematch_begin!(true));
      let more = moreStart;
      const samples = new TimingSamples();
      while (more) {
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
    this.staleRetries = 0;
    this.d.onUpdated?.('bindings');
    if (persist) await this.saveBindingCache();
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
    void this.enqueue(() => this.saveBindingCache()).catch(() => {});
    this.d.onUserDataChanged();
    this.d.onUpdated?.('bindings');
    this.scheduleTopicReindex();
  }

  clearChannelOverride(channelId: string): void {
    this.raw().clear_channel_epg_override?.(channelId);
    this.d.store.save('epg_binding_revision', this.d.store.load<number>('epg_binding_revision', 0) + 1);
    void this.enqueue(() => this.saveBindingCache()).catch(() => {});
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
