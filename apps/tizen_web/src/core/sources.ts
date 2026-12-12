/** Carga de fontes (M3U/Xtream) e EPG: rede/arquivo -> IndexedDB -> núcleo Rust. */

import type { Core } from './engine';
import type { Net } from './net';
import type { BlobStore, Prefs, Secrets, Store } from './storage';
import { DEFAULT_PREFS, loadPrefs } from './storage';
import type { SourceRecord } from '../types';
import { applyAltServer, playlistHosts } from './altserver';

export interface StatusEvent {
  phase: 'download' | 'parse' | 'epg' | 'done' | 'error';
  sourceId: string;
  message: string;
  loaded?: number;
  total?: number;
}

export interface LoaderDeps {
  core: Core;
  net: Net;
  blobs: BlobStore;
  store: Store;
  /** Relógio em segundos Unix (injetável). */
  nowSec: () => number;
  onStatus: (e: StatusEvent) => void;
}

const XTREAM_PARTS: { kind: 'live' | 'vod' | 'series'; cats: string; items: string }[] = [
  { kind: 'live', cats: 'get_live_categories', items: 'get_live_streams' },
  { kind: 'vod', cats: 'get_vod_categories', items: 'get_vod_streams' },
  { kind: 'series', cats: 'get_series_categories', items: 'get_series' },
];

const enc = (s: string) => new TextEncoder().encode(s);
const dec = (b: Uint8Array) => new TextDecoder('utf-8').decode(b);

export class SourceLoader {
  /** Fontes carregadas na sessão (para resolver credenciais ao buscar `get_series_info`). */
  private records = new Map<string, SourceRecord>();

  constructor(private readonly d: LoaderDeps) {}

  private secrets(): Secrets {
    return this.d.store.load<Secrets>('secrets', {});
  }

  private prefs(): Prefs {
    return loadPrefs(this.d.store);
  }

  private status(e: StatusEvent) {
    this.d.onStatus(e);
  }

  /** Lê o cache offline de todas as fontes (inicialização rápida, sem rede). */
  async loadAllFromCache(sources: SourceRecord[]): Promise<void> {
    for (const s of sources) {
      this.records.set(s.id, s);
      try {
        await this.loadFromCache(s);
      } catch {
        /* sem cache: a primeira atualização cuida disso */
      }
    }
    this.d.core.raw.prepare_search();
    const epg = await this.d.blobs.get('epg');
    if (epg) this.importEpg(epg);
  }

  async loadFromCache(s: SourceRecord): Promise<boolean> {
    if (s.kind === 'xtream') {
      const acc = this.account(s);
      let any = false;
      for (const part of XTREAM_PARTS) {
        const blob = await this.d.blobs.get(`xtream:${s.id}:${part.kind}`);
        if (!blob) continue;
        const { cats, items } = JSON.parse(dec(blob)) as { cats: string; items: string };
        this.d.core.raw.load_xtream(s.id, acc.base, acc.user, acc.pass, part.kind, cats, items);
        any = true;
      }
      return any;
    }
    const blob = await this.d.blobs.get(`playlist:${s.id}`);
    if (!blob) return false;
    this.rememberHosts(s.id, blob);
    this.d.core.raw.load_m3u(s.id, blob, this.baseOf(s));
    return true;
  }

  /** Guarda os hosts dos streams da playlist (o servidor alternativo é escolhido pelo host do item). */
  private rememberHosts(sourceId: string, bytes: Uint8Array): void {
    const hosts = playlistHosts(dec(bytes.subarray(0, 262144)));
    const p = this.prefs();
    const cur = p.srcHosts?.[sourceId];
    if (cur && cur.join() === hosts.join()) return;
    this.d.store.save('prefs', { ...DEFAULT_PREFS, ...p, srcHosts: { ...(p.srcHosts ?? {}), [sourceId]: hosts } });
  }

  /** Servidor alternativo da fonte (preferências da casca; o núcleo não conhece este campo). */
  private alt(s: SourceRecord): string | undefined {
    return this.prefs().altServers?.[s.id];
  }

  private baseOf(s: SourceRecord): string | null {
    return /^https?:\/\//i.test(s.url) ? applyAltServer(s.url, this.alt(s)) : null;
  }

  private account(s: SourceRecord): { base: string; user: string; pass: string } {
    const pass = s.secret_ref ? (this.secrets()[s.secret_ref] ?? '') : '';
    return { base: applyAltServer(s.url.replace(/\/+$/, ''), this.alt(s)), user: s.username ?? '', pass };
  }

  /** Guarda bytes de um arquivo escolhido pelo usuário (M3U local) como se fosse a playlist. */
  async storeUpload(sourceId: string, bytes: Uint8Array): Promise<void> {
    await this.d.blobs.put(`upload:${sourceId}`, bytes);
  }

  /** Baixa/lê a fonte, atualiza o núcleo e (se houver) o EPG. */
  async refresh(source: SourceRecord): Promise<{ live: number; vod: number; series: number }> {
    this.records.set(source.id, source);
    const ua = source.user_agent || this.prefs().userAgent || undefined;
    const id = source.id;
    try {
      if (source.kind === 'xtream') return await this.refreshXtream(source, ua);

      let bytes: Uint8Array;
      this.status({ phase: 'download', sourceId: id, message: source.name });
      if (source.kind === 'm3u_file') {
        const up = await this.d.blobs.get(`upload:${id}`);
        if (up) bytes = up;
        else bytes = await this.d.net.fetchBytes(this.d.net.devFileUrl(source.url), { timeoutMs: 120_000 });
      } else {
        bytes = await this.d.net.fetchBytes(applyAltServer(source.url, this.alt(source)), {
          timeoutMs: 60_000,
          userAgent: ua,
          onProgress: (loaded, total) =>
            this.status({ phase: 'download', sourceId: id, message: source.name, loaded, total }),
        });
      }
      await this.d.blobs.put(`playlist:${id}`, bytes);
      this.rememberHosts(id, bytes);
      this.status({ phase: 'parse', sourceId: id, message: source.name });
      await nextFrame();
      const res = JSON.parse(this.d.core.raw.load_m3u(id, bytes, this.baseOf(source))) as {
        live: number;
        vod: number;
        series?: number;
        warnings: number;
        epg_urls: string[];
      };
      this.d.core.dispatch({ type: 'playlist_parsed', source_id: id, channels: res.live, warnings: res.warnings });
      this.rememberEpgUrl(res.epg_urls[0]);
      this.status({ phase: 'done', sourceId: id, message: `${res.live}/${res.vod}/${res.series ?? 0}` });
      void this.autoEpg();
      return { live: res.live, vod: res.vod, series: res.series ?? 0 };
    } catch (e) {
      this.status({ phase: 'error', sourceId: id, message: e instanceof Error ? e.message : String(e) });
      throw e;
    }
  }

  private async refreshXtream(s: SourceRecord, ua?: string) {
    const acc = this.account(s);
    const url = (action: string | null, extra: Record<string, string> = {}) =>
      this.d.core.xtreamUrl(acc.base, acc.user, acc.pass, action, extra);
    this.status({ phase: 'download', sourceId: s.id, message: s.name });
    const auth = await this.d.net.fetchJson<{ user_info?: { auth?: number | string | boolean } }>(url(null), {
      userAgent: ua,
      timeoutMs: 30_000,
    });
    const a = auth.user_info?.auth;
    if (!(a === 1 || a === '1' || a === true)) throw new Error('autenticação recusada pelo servidor');
    const totals = { live: 0, vod: 0, series: 0 };
    for (const part of XTREAM_PARTS) {
      this.status({ phase: 'download', sourceId: s.id, message: `${s.name} (${part.kind})` });
      const [cats, items] = [
        await this.d.net.fetchText(url(part.cats), { userAgent: ua, timeoutMs: 60_000 }),
        await this.d.net.fetchText(url(part.items), { userAgent: ua, timeoutMs: 120_000 }),
      ];
      this.status({ phase: 'parse', sourceId: s.id, message: `${s.name} (${part.kind})` });
      await nextFrame();
      const r = JSON.parse(this.d.core.raw.load_xtream(s.id, acc.base, acc.user, acc.pass, part.kind, cats, items)) as {
        items: number;
      };
      totals[part.kind] = r.items;
      await this.d.blobs.put(`xtream:${s.id}:${part.kind}`, enc(JSON.stringify({ cats, items })));
    }
    this.d.core.raw.prepare_search();
    this.d.core.dispatch({ type: 'playlist_parsed', source_id: s.id, channels: totals.live, warnings: 0 });
    this.rememberEpgUrl(`${acc.base}/xmltv.php?username=${encodeURIComponent(acc.user)}&password=${encodeURIComponent(acc.pass)}`);
    this.status({ phase: 'done', sourceId: s.id, message: `${totals.live}/${totals.vod}/${totals.series}` });
    void this.autoEpg();
    return totals;
  }

  /** Busca temporadas/episódios de uma série Xtream sob demanda. */
  async ensureSeriesInfo(seriesId: string): Promise<void> {
    const info = this.d.core.seriesInfo(seriesId);
    if (!info || info.loaded) return;
    const sourceId = seriesId.slice(0, seriesId.indexOf(':'));
    const s = this.records.get(sourceId);
    if (!s) throw new Error('fonte da série desconhecida');
    const acc = this.account(s);
    const raw = seriesId.slice(seriesId.indexOf(':') + 1);
    const json = await this.d.net.fetchText(this.d.core.xtreamUrl(acc.base, acc.user, acc.pass, 'get_series_info', { series_id: raw }), {
      userAgent: s.user_agent || undefined,
      timeoutMs: 30_000,
    });
    this.d.core.raw.load_series_info(seriesId, json);
  }

  // -------------------------------------------------------------------- EPG

  private rememberEpgUrl(url?: string) {
    if (!url) return;
    const p = this.prefs();
    if (p.epgAutoUrl !== url) this.d.store.save('prefs', { ...p, epgAutoUrl: url });
  }

  /** Atualiza o EPG se houver URL e o último download estiver vencido. */
  async autoEpg(force = false): Promise<void> {
    const p = this.prefs();
    const url = p.epgUrl || p.epgAutoUrl;
    if (!url) return;
    const stale = this.d.nowSec() - p.lastEpgAt > Math.max(1, p.epgRefreshHours) * 3600;
    if (!force && !stale) return;
    await this.refreshEpg(url);
  }

  async refreshEpg(url: string): Promise<{ matched: number; kept: number }> {
    this.status({ phase: 'epg', sourceId: '', message: 'EPG' });
    try {
      const bytes = await this.d.net.fetchBytes(url, {
        timeoutMs: 120_000,
        userAgent: this.prefs().userAgent || undefined,
      });
      await this.d.blobs.put('epg', bytes);
      const st = this.importEpg(bytes);
      const p = this.prefs();
      this.d.store.save('prefs', { ...DEFAULT_PREFS, ...p, lastEpgAt: this.d.nowSec() });
      this.status({ phase: 'done', sourceId: '', message: `EPG ${st.kept}` });
      return st;
    } catch (e) {
      this.status({ phase: 'error', sourceId: '', message: 'EPG: ' + (e instanceof Error ? e.message : String(e)) });
      throw e;
    }
  }

  private importEpg(bytes: Uint8Array): { matched: number; kept: number } {
    const now = this.d.nowSec();
    // poda: de 6 h atrás a 3 dias à frente (poupa memória em TVs)
    const r = JSON.parse(this.d.core.raw.import_xmltv(bytes, now - 6 * 3600, now + 3 * 86400)) as {
      matched: number;
      kept: number;
    };
    return r;
  }

  forget(sourceId: string): void {
    this.records.delete(sourceId);
    void this.d.blobs.delete(`playlist:${sourceId}`);
    void this.d.blobs.delete(`upload:${sourceId}`);
    for (const k of ['live', 'vod', 'series']) void this.d.blobs.delete(`xtream:${sourceId}:${k}`);
  }
}

function nextFrame(): Promise<void> {
  return new Promise((r) => setTimeout(r, 16));
}
