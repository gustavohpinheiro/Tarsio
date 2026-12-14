import type {
  ChannelEpgBinding,
  EpgChannelCandidate,
  EpgSourceConfig,
  EpgTopicId,
  TopicGuideResult,
  WishlistMatch,
} from '../types';
import { loadPrefs, type BlobStore, type Prefs, type Store } from './storage';
import type { Core } from './engine';
import { cancellation, type Net } from './net';
import { timeSync, TimingSamples } from './timings';

const EPG_RETENTION_PAST_SECS = 6 * 3600;
const EPG_RETENTION_FUTURE_SECS = 3 * 86400;
const SLICE_BUDGET_MS = 4;
const XMLTV_STEP_LIMIT = 8;
const REMATCH_STEP_LIMIT = 8;
const TOPIC_STEP_LIMIT = 8;

export interface EpgManagerDeps {
  core: Core;
  net: Net;
  store: Store;
  blobs: BlobStore;
  nowSec: () => number;
  isPlaying: () => boolean;
  onUserDataChanged: () => void;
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

  registerAutoSources(urls: string[]): EpgSourceConfig[] {
    const clean = urls.map((u) => u.trim()).filter(Boolean);
    if (clean.length === 0) return this.sources();
    const fn = this.raw().epg_register_auto_sources;
    if (!fn) return [];
    const out = JSON.parse(fn.call(this.raw(), JSON.stringify(clean))) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    this.d.onUpdated?.('sources');
    return out;
  }

  async addSource(name: string, url: string, autoLoad = true): Promise<EpgSourceConfig[]> {
    const fn = this.raw().epg_add_source;
    if (!fn) return [];
    const before = new Set(this.sources().map((s) => s.id));
    const list = JSON.parse(fn.call(this.raw(), name, url)) as EpgSourceConfig[];
    this.d.onUserDataChanged();
    this.d.onUpdated?.('sources');
    if (autoLoad) {
      const target = list.find((s) => s.url === url.trim() || !before.has(s.id));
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
    fn.call(this.raw(), id);
    await this.d.blobs.delete(`epg:${id}`);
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
        await this.rematchSliced();
        this.d.onUserDataChanged();
        this.d.onUpdated?.('sources');
      }
    });
  }

  cancelRefresh(id: string): void { this.cancels.get(id)?.abort(); }

  /** Baixa e importa uma fonte específica em fatias, sem travar a UI/vídeo. */
  async refreshSource(id: string): Promise<void> {
    const src = this.sources().find((s) => s.id === id);
    if (!src || !src.enabled) return;
    if (this.refreshing.has(id)) return;
    const ctl = cancellation();
    this.cancels.set(id, ctl);
    this.refreshing.add(id);
    this.d.status?.({ phase: 'epg', sourceId: id, message: `EPG: ${src.name}` });
    try {
      const bytes = await this.d.net.fetchBytes(src.url, {
        timeoutMs: 120_000,
        signal: ctl.signal,
        userAgent: this.prefs().userAgent || undefined,
      });
      await this.enqueue(async () => {
        await this.importSourceBytesSliced(id, bytes, ctl.signal);
        await this.rematchSliced();
      });
      await this.d.blobs.put(`epg:${id}`, bytes);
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
      const msg = err instanceof Error ? err.message : String(err);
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
    const p = this.prefs();
    const maxAgeSec = Math.max(1, p.epgRefreshHours) * 3600;
    const now = this.d.nowSec();
    for (const s of this.sources()) {
      if (!s.enabled) continue;
      const stale = !s.last_loaded_at || now - s.last_loaded_at > maxAgeSec;
      if (!force && !stale) continue;
      try {
        await this.refreshSource(s.id);
      } catch {
        // O erro já foi gravado em `last_error` na própria fonte.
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
      await this.rematchSliced();
    });
  }

  private hasLoadedSchedule(id: string): boolean {
    const s = this.sources().find((x) => x.id === id);
    return Boolean(s && s.programme_count > 0 && !this.prunedSources().has(id));
  }

  private async rehydrateFromBlob(id: string): Promise<void> {
    const bytes = await this.d.blobs.get(`epg:${id}`);
    if (!bytes || bytes.byteLength === 0) return;
    await this.importSourceBytesSliced(id, bytes);
  }

  private async importSourceBytesSliced(id: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void> {
    const raw = this.raw();
    const now = this.d.nowSec();
    const from = now - EPG_RETENTION_PAST_SECS;
    const to = now + EPG_RETENTION_FUTURE_SECS;

    if (raw.epg_import_source_begin && raw.epg_import_source_step && raw.epg_import_source_finish) {
      timeSync('background.epg.import.begin', () => raw.epg_import_source_begin!(id, bytes, from, to, now));
      let more = true;
      const samples = new TimingSamples();
      try {
      while (more) {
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

  private async rematchSliced(): Promise<void> {
    const raw = this.raw();
    if (raw.epg_rematch_begin && raw.epg_rematch_step && raw.epg_rematch_finish) {
      const moreStart = timeSync('background.epg.rematch.begin', () => raw.epg_rematch_begin!(true));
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
    } else {
      raw.epg_rematch?.();
    }
    this.d.onUpdated?.('bindings');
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
    this.d.onUserDataChanged();
    this.d.onUpdated?.('bindings');
    this.scheduleTopicReindex();
  }

  clearChannelOverride(channelId: string): void {
    this.raw().clear_channel_epg_override?.(channelId);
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
