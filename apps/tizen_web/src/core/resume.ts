// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Retomada e "Continuar assistindo". Gravação SÍNCRONA em `localStorage` (via `Store`): se a TV
 * travar ou for desligada da tomada, perde-se no máximo o intervalo de gravação (5 s).
 */

import type { Store } from './storage';

/** Intervalo máximo entre gravações durante a reprodução (s). */
export const SAVE_EVERY_SEC = 5;
/** Só entra em "Continuar assistindo" depois de assistir este tanto (s). */
export const MIN_RESUME_SEC = 30;
/** A partir desta fração o item é considerado concluído. */
export const FINISH_RATIO = 0.95;
const MAX_ENTRIES = 200;
const MAX_RECENT = 20;

export interface ResumeEntry {
  id: string;
  kind: 'vod' | 'episode';
  name: string;
  /** Pôster/capa (URL) para o cartão. */
  img?: string | null;
  /** Posição e duração (s). */
  pos: number;
  dur: number;
  /** Última gravação (Unix s). */
  at: number;
  /** Concluído (>= 95 %). */
  done?: boolean;
  /** Episódios: nome da série, id da série, temporada e número. */
  series?: string;
  seriesId?: string;
  season?: number;
  number?: number;
}

export type ResumeMeta = Pick<ResumeEntry, 'id' | 'kind' | 'name' | 'img' | 'series' | 'seriesId' | 'season' | 'number'>;

export interface LastLive {
  id: string;
  name: string;
  at: number;
}

export interface RemovedLive { profile: string; item: LastLive; index: number; wasLast: boolean }
export interface WatchedSnapshot { profile: string; entries: Record<string, ResumeEntry | null>; manual: string[]; watchedAt: Record<string, number>; epCoords?: Record<string, [string, number, number]> }

export function isFinished(pos: number, dur: number): boolean {
  return dur > 0 && pos / dur >= FINISH_RATIO;
}

export function ratioOf(e: { pos: number; dur: number }): number {
  return e.dur > 0 ? Math.max(0, Math.min(1, e.pos / e.dur)) : 0;
}

/** Itens em andamento (>= 30 s e < 95 %), mais recentes primeiro. */
export function selectContinue(entries: ResumeEntry[], limit = 20): ResumeEntry[] {
  return entries
    .filter((e) => !e.done && e.pos >= MIN_RESUME_SEC && e.dur > 0 && !isFinished(e.pos, e.dur))
    .sort((a, b) => b.at - a.at)
    .slice(0, limit);
}

/** Rótulo de episódio ("S1E3"), ou '' se não for episódio. */
export function episodeTag(e: Pick<ResumeEntry, 'season' | 'number'>): string {
  return e.season && e.number ? `S${e.season}E${e.number}` : '';
}

/** Próximo episódio depois de `currentId`, passando para a temporada seguinte se preciso. */
export function nextEpisode<T extends { id: string }>(
  seasons: { season: number; episodes: T[] }[],
  currentId: string,
  /** Episódios já assistidos são pulados. */
  skip?: (id: string) => boolean,
): T | null {
  const flat: T[] = [];
  for (const s of [...seasons].sort((a, b) => a.season - b.season)) for (const e of s.episodes) flat.push(e);
  const i = flat.findIndex((e) => e.id === currentId);
  if (i < 0) return null;
  for (let k = i + 1; k < flat.length; k++) if (!skip || !skip(flat[k].id)) return flat[k];
  return null;
}

/** Id da série pelo id do episódio (`ep:<série>:<n>`), sem consultar o núcleo. */
export function seriesOfEpisodeId(episodeId: string): string | null {
  if (!episodeId.startsWith('ep:')) return null;
  const rest = episodeId.slice(3);
  const i = rest.lastIndexOf(':');
  return i > 0 ? rest.slice(0, i) : null;
}

/** Extrai o id cru de um id qualificado (`vsrc:<len_utf8>:<fonte>:<id_cru>`), ou `null`. */
export function decodeVsrcRawId(id: string): string | null {
  if (!id.startsWith('vsrc:')) return null;
  const rest = id.slice(5);
  const colon = rest.indexOf(':');
  if (colon <= 0) return null;
  const len = Number(rest.slice(0, colon));
  if (!Number.isInteger(len) || len < 0) return null;
  const tail = rest.slice(colon + 1);
  let bytes = 0;
  let i = 0;
  while (i < tail.length && bytes < len) {
    const cp = tail.charCodeAt(i);
    if (cp < 0x80) bytes += 1;
    else if (cp < 0x800) bytes += 2;
    else if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < tail.length) {
      bytes += 4;
      i++;
    } else bytes += 3;
    i++;
  }
  if (bytes !== len || tail.charAt(i) !== ':') return null;
  return tail.slice(i + 1);
}

/** Id da série a partir do id do episódio (`ep:<série>:<n>`; a série pode conter ':'). */
export function seriesIdOfEpisode(episodeId: string, exists: (seriesId: string) => boolean): string | null {
  if (!episodeId.startsWith('ep:')) return null;
  const rest = episodeId.slice(3);
  for (let i = rest.lastIndexOf(':'); i > 0; i = rest.lastIndexOf(':', i - 1)) {
    const sid = rest.slice(0, i);
    if (exists(sid)) return sid;
  }
  return null;
}

interface Data {
  entries: Record<string, ResumeEntry>;
}

/**
 * Outras versões (fontes) do mesmo título: o progresso e o "assistido" de qualquer versão contam para o objeto.
 * `epoch` muda quando o catálogo muda (o que foi guardado só vale até lá).
 */
export interface SiblingResolver {
  of(id: string): string[];
  epoch(): string;
}

const NONE: string[] = [];

interface EpState {
  watchedAt: number;
  undated: boolean;
  activeAt: number;
  bestEntry?: ResumeEntry;
  epIds: Set<string>;
}

interface PeerIndex {
  revision: number;
  map: Map<string, string[]>;
  watchedKeysBySeries: Map<string, Set<string>>;
  watchedEpIdsBySeries: Map<string, Set<string>>;
  totalsBySeries: Map<string, number>;
  epStates: Map<string, EpState>;
}

const profilePrefix = (id: string): string => (id === 'default' ? '' : 'profile:' + id + ':');

/** Ids que a casca guarda, de todos os perfis: `[id, série, temporada, número]` (série vazia fora de episódio). */
export function trackedItems(store: Store, profiles: string[]): [string, string, number, number][] {
  const out = new Map<string, [string, string, number, number]>();
  const add = (id: unknown, series = '', season = 0, number = 0) => {
    if (typeof id === 'string' && id && (series || !out.has(id))) out.set(id, [id, series, season, number]);
  };
  for (const profile of profiles) {
    const prefix = profilePrefix(profile);
    for (const [id, e] of Object.entries(store.load<Data>(prefix + 'resume', { entries: {} })?.entries ?? {})) {
      if (e?.kind === 'episode' && e.seriesId && e.season && e.number) add(id, e.seriesId, e.season, e.number);
      else add(id);
    }
    for (const [id, c] of Object.entries(store.load<Record<string, [string, number, number]>>(prefix + 'epcoords', {}) ?? {})) add(id, c[0], c[1], c[2]);
    for (const id of store.load<string[]>(prefix + 'watched', []) ?? []) add(id);
    for (const id of Object.keys(store.load<Record<string, number>>(prefix + 'watchedat', {}) ?? {})) add(id);
    for (const item of store.load<LastLive[]>(prefix + 'recentlive', []) ?? []) add(item?.id);
    add(store.load<LastLive | null>(prefix + 'lastlive', null)?.id);
  }
  return Array.from(out.values());
}

/** Leva um registro por id para os ids novos; lê tudo da cópia de antes, para trocas em cadeia ou cruzadas. */
function moveKeys<T>(values: Record<string, T>, moves: [string, string][], keep: (kept: T, moved: T) => T): boolean {
  const before = { ...values };
  const present = moves.filter(([old]) => Object.prototype.hasOwnProperty.call(before, old));
  for (const [old] of present) delete values[old];
  for (const [old, id] of present) values[id] = Object.prototype.hasOwnProperty.call(values, id) ? keep(values[id], before[old]) : before[old];
  return present.length > 0;
}

/** Leva o que está guardado dos ids antigos para os novos, sem passar por cima do que for mais recente. */
export function followNewIds(store: Store, profiles: string[], map: Record<string, string>, makeRoom?: () => void): boolean {
  const moves = Object.entries(map).filter(([old, id]) => old !== id);
  let saved = true;
  if (!moves.length) return saved;
  for (const profile of profiles) {
    const prefix = profilePrefix(profile);
    const move = <T>(key: string, fallback: T, change: (value: T) => boolean) => {
      const value = store.load<T>(prefix + key, fallback);
      if (!value || !change(value) || store.save(prefix + key, value)) return;
      makeRoom?.();
      if (!store.save(prefix + key, value)) saved = false;
    };
    move<Data>('resume', { entries: {} }, (data) => {
      if (!data.entries || !moveKeys(data.entries, moves, (kept, moved) => (kept.at < moved.at ? moved : kept))) return false;
      for (const [, id] of moves) if (data.entries[id]) data.entries[id] = { ...data.entries[id], id };
      return true;
    });
    move<string[]>('watched', [], (ids) => {
      if (!ids.some((id) => map[id] !== undefined && map[id] !== id)) return false;
      const next = Array.from(new Set(ids.map((id) => map[id] ?? id)));
      ids.length = 0;
      ids.push(...next);
      return true;
    });
    move<Record<string, number>>('watchedat', {}, (values) => moveKeys(values, moves, (kept, moved) => Math.max(kept, moved)));
    move<Record<string, unknown>>('epcoords', {}, (values) => moveKeys(values, moves, (kept) => kept));
    move<LastLive[]>('recentlive', [], (items) => {
      if (!items.some((item) => map[item.id])) return false;
      const seen = new Set<string>();
      const next = items.map((item) => (map[item.id] ? { ...item, id: map[item.id] } : item))
        .filter((item) => !seen.has(item.id) && !!seen.add(item.id));
      items.length = 0;
      items.push(...next);
      return true;
    });
    move<LastLive | null>('lastlive', null, (last) => {
      if (!last || !map[last.id]) return false;
      last.id = map[last.id];
      return true;
    });
  }
  return saved;
}

export class ResumeStore {
  private anonymous = false;
  setAnonymous(enabled: boolean): void { this.anonymous = enabled; }
  constructor(
    private readonly store: Store,
    private readonly nowSec: () => number,
    private readonly anonymousFromCore?: () => boolean,
    private readonly onSaveFailed: () => void = () => {},
  ) {}

  private write<T>(key: string, value: T): void {
    if (!this.store.save(key, value)) this.onSaveFailed();
  }

  // ------------------------------------------------------- versões do mesmo título

  private resolver: SiblingResolver | null = null;
  private sibCache = new Map<string, string[]>();
  private sibEpoch = '';
  private peerIndex: PeerIndex | null = null;

  /** Liga a unificação por versões (`null` desliga). Sem isso, tudo vale por id, como antes. */
  setSiblings(resolver: SiblingResolver | null): void {
    this.resolver = resolver;
    this.sibCache.clear();
    this.sibEpoch = '';
    this.peerIndex = null;
  }

  private checkEpoch(): void {
    const epoch = this.resolver ? this.resolver.epoch() : '';
    if (epoch === this.sibEpoch) return;
    this.sibEpoch = epoch;
    this.sibCache.clear();
    this.peerIndex = null;
  }

  /** Outras versões do id (guardado até o catálogo mudar). Episódio não tem versões: os ids mudam de uma série para a outra. */
  private sib(id: string): string[] {
    const resolver = this.resolver;
    if (!resolver || id.startsWith('ep:')) return NONE;
    this.checkEpoch();
    let list = this.sibCache.get(id);
    if (!list) {
      try { list = resolver.of(id).filter((s) => s !== id); } catch { list = NONE; }
      this.sibCache.set(id, list);
    }
    return list;
  }

  /** Id cru correspondente a `id` quando `id` é `vsrc:...` (ou `null` se não houver correspondência). */
  private rawLegacyAlias(id: string): string | null {
    const raw = decodeVsrcRawId(id);
    if (!raw) return null;
    if (!this.resolver) return raw;
    return this.sib(raw).indexOf(id) >= 0 ? raw : null;
  }

  private seriesIdsFor(seriesId: string): string[] {
    const raw = this.rawLegacyAlias(seriesId);
    return raw ? [seriesId, raw] : [seriesId];
  }

  /** Representante estável do objeto (o menor id entre as versões, incluindo o id cru legado quando houver). */
  private canon(id: string): string {
    const list = [id, ...this.sib(id)];
    const raw = this.rawLegacyAlias(id);
    if (raw) list.push(raw);
    return list.length > 1 ? list.sort()[0] : id;
  }

  private seriesTargets(seriesId: string): string[] {
    const out = this.resolver ? [seriesId, ...this.sib(seriesId)] : [seriesId];
    const raw = this.rawLegacyAlias(seriesId);
    if (raw && out.indexOf(raw) < 0) out.push(raw);
    return out;
  }

  private epStateKey(seriesId: string, season: number, number: number): string {
    return `${this.canon(seriesId)}|${season}|${number}`;
  }

  private coordOf(epId: string, entry?: ResumeEntry): [string, number, number] | null {
    const mem = this.epCoordsMem.get(epId) ?? this.epCoordsMap()[epId];
    if (entry && entry.kind === 'episode') {
      const sid = entry.seriesId ?? mem?.[0] ?? seriesOfEpisodeId(epId);
      if (sid) return [sid, entry.season || mem?.[1] || 0, entry.number || mem?.[2] || 0];
    }
    if (mem) return mem;
    const sid = seriesOfEpisodeId(epId);
    return sid ? [sid, 0, 0] : null;
  }

  /** Registra em memória temporada/número dos episódios abertos para unificar séries equivalentes. */
  rememberEpisodes(
    seriesId: string,
    seasons: { season: number; episodes: { id: string; season?: number; number?: number }[] }[],
  ): void {
    const manual = this.manualSet();
    const coords = this.epCoordsMap();
    let dirtyCoords = false;
    let bumped = false;
    for (const s of seasons) {
      for (const e of s.episodes) {
        const sn = e.season || s.season || 0;
        const num = e.number || 0;
        const next: [string, number, number] = [seriesId, sn, num];
        const prev = this.epCoordsMem.get(e.id);
        if (!prev || prev[0] !== next[0] || prev[1] !== next[1] || prev[2] !== next[2]) {
          this.epCoordsMem.set(e.id, next);
          bumped = true;
        }
        if (manual.has(e.id) && sn > 0 && num > 0) {
          const cur = coords[e.id];
          if (!cur || cur[0] !== next[0] || cur[1] !== next[1] || cur[2] !== next[2]) {
            coords[e.id] = next;
            dirtyCoords = true;
          }
        }
      }
    }
    if (dirtyCoords) { this.saveEpCoords(); bumped = true; }
    if (bumped) this.revision++;
  }

  private ensurePeerIndex(): PeerIndex {
    this.checkEpoch();
    if (this.peerIndex && this.peerIndex.revision === this.revision) return this.peerIndex;

    const manual = this.manualSet();
    const ent = this.load().entries;
    const data = new Set<string>(manual);
    for (const k of Object.keys(ent)) data.add(k);

    const map = new Map<string, string[]>();
    const watchedKeysBySeries = new Map<string, Set<string>>();
    const watchedEpIdsBySeries = new Map<string, Set<string>>();
    const totalsBySeries = new Map<string, number>();
    const epStates = new Map<string, EpState>();
    const epCoords = this.epCoordsMap();

    const addMapLink = (m: string, d: string) => {
      const l = map.get(m);
      if (l) {
        if (l.indexOf(d) < 0) l.push(d);
      } else {
        map.set(m, [d]);
      }
    };

    for (const d of data) {
      if (this.resolver) {
        const targets = [d, ...this.sib(d)];
        const raw = this.rawLegacyAlias(d);
        if (raw) targets.push(raw);
        for (const m of targets) addMapLink(m, d);
      }

      const e = ent[d];
      const isManual = manual.has(d);
      const isDone = Boolean(e && e.done);
      const hasCoordRecord = Boolean(epCoords[d] || this.epCoordsMem.has(d));
      const isEp = Boolean((e && e.kind === 'episode') || d.startsWith('ep:') || hasCoordRecord);
      if (!isEp) continue;

      const coord = this.coordOf(d, e);
      if (!coord) continue;
      const [sid, season, number] = coord;
      const targets = this.seriesTargets(sid);

      if (isManual || isDone) {
        const epKey = season > 0 && number > 0 ? `s${season}e${number}` : `id:${d}`;
        for (const t of targets) {
          let ks = watchedKeysBySeries.get(t);
          if (!ks) { ks = new Set(); watchedKeysBySeries.set(t, ks); }
          ks.add(epKey);
          let ids = watchedEpIdsBySeries.get(t);
          if (!ids) { ids = new Set(); watchedEpIdsBySeries.set(t, ids); }
          ids.add(d);
        }
      }

      if (season > 0 && number > 0) {
        const sk = this.epStateKey(sid, season, number);
        let st = epStates.get(sk);
        if (!st) {
          st = { watchedAt: 0, undated: false, activeAt: 0, epIds: new Set() };
          epStates.set(sk, st);
        }
        st.epIds.add(d);
        if (isManual || isDone) {
          const ts = this.watchedTimestamp(d);
          if (ts > 0) st.watchedAt = Math.max(st.watchedAt, ts);
          else st.undated = true;
        }
        if (e && !e.done && e.pos >= MIN_RESUME_SEC) {
          st.activeAt = Math.max(st.activeAt, e.at);
        }
        if (e && (!st.bestEntry || e.at > st.bestEntry.at)) {
          st.bestEntry = e;
        }
      }
    }

    if (this.resolver) {
      for (const st of epStates.values()) {
        if (st.epIds.size <= 1) continue;
        const arr = Array.from(st.epIds);
        for (const a of arr) for (const b of arr) addMapLink(a, b);
      }
    }

    const totals = this.totalsMap();
    for (const sid of Object.keys(totals)) {
      const total = totals[sid];
      if (!(total > 0)) continue;
      for (const t of this.seriesTargets(sid)) {
        if (!totalsBySeries.has(t)) totalsBySeries.set(t, total);
      }
    }

    this.peerIndex = {
      revision: this.revision,
      map,
      watchedKeysBySeries,
      watchedEpIdsBySeries,
      totalsBySeries,
      epStates,
    };
    return this.peerIndex;
  }

  /**
   * Ids que já têm dados (progresso, concluído ou marcado) nas outras versões do mesmo título. O índice sai só dos
   * ids com dados (poucos) e das versões deles, então desenhar um cartão nunca consulta o núcleo.
   */
  private peers(id: string): string[] {
    if (!this.resolver) return NONE;
    const list = this.ensurePeerIndex().map.get(id);
    return list ? list.filter((p) => p !== id) : NONE;
  }

  /** Entrada de retomada do objeto: a mais recente entre este id e as outras versões. */
  objectEntry(id: string): ResumeEntry | undefined {
    const ent = this.load().entries;
    let best = ent[id];
    for (const p of this.peers(id)) {
      const e = ent[p];
      if (e && (!best || e.at > best.at)) best = e;
    }
    return best;
  }

  private isAnonymous(): boolean { return this.anonymousFromCore ? this.anonymousFromCore() : this.anonymous; }

  private profile = 'default';

  private key(key: string): string {
    return this.profile === 'default' ? key : 'profile:' + this.profile + ':' + key;
  }

  setProfile(id: string): void {
    if (id === this.profile) return;
    this.profile = id;
    this.reload();
  }

  /** O que está guardado mudou por fora: as cópias em memória são relidas. */
  reload(): void {
    this.cache = null;
    this.manual = null;
    this.watchedAt = null;
    this.totals = null;
    this.epCoords = null;
    this.epCoordsMem.clear();
    this.revision++;
  }

  removeProfile(id: string): void {
    const keys = ['resume', 'watched', 'watchedat', 'seriestotals', 'epcoords', 'lastlive', 'recentlive', 'lastlivecategory'];
    for (const key of keys) this.store.remove(id === 'default' ? key : 'profile:' + id + ':' + key);
    if (id === this.profile) {
      this.cache = null;
      this.manual = null;
      this.watchedAt = null;
      this.totals = null;
      this.epCoords = null;
      this.epCoordsMem.clear();
      this.revision++;
    }
  }

  /** Cópia em memória (evita reler/parsear o JSON a cada célula desenhada). */
  private cache: Data | null = null;
  private revision = 0;
  recommendationRevision(): number { return this.revision; }
  /** Marcados à mão como assistidos (Set em memória; gravado em `tarsio:watched`). */
  private manual: Set<string> | null = null;
  /** Data/hora (Unix s) da última conclusão/marcação por id (`tarsio:watchedat`). */
  private watchedAt: Record<string, number> | null = null;
  /** Totais de episódios por série (gravados quando a série é aberta). */
  private totals: Record<string, number> | null = null;
  /** Coordenadas `[seriesId, season, number]` dos episódios marcados à mão (`tarsio:epcoords`). */
  private epCoords: Record<string, [string, number, number]> | null = null;
  private epCoordsMem = new Map<string, [string, number, number]>();

  private load(): Data {
    if (this.cache) return this.cache;
    const d = this.store.load<Data>(this.key('resume'), { entries: {} });
    return (this.cache = d && d.entries ? d : { entries: {} });
  }

  private manualSet(): Set<string> {
    if (!this.manual) {
      const a = this.store.load<string[]>(this.key('watched'), []);
      this.manual = new Set(Array.isArray(a) ? a : []);
    }
    return this.manual;
  }

  private saveManual(): void {
    this.write(this.key('watched'), Array.from(this.manualSet()));
  }

  private watchedAtMap(): Record<string, number> {
    if (!this.watchedAt) this.watchedAt = this.store.load<Record<string, number>>(this.key('watchedat'), {}) ?? {};
    return this.watchedAt;
  }

  private saveWatchedAt(): void {
    this.write(this.key('watchedat'), this.watchedAtMap());
  }

  private totalsMap(): Record<string, number> {
    if (!this.totals) this.totals = this.store.load<Record<string, number>>(this.key('seriestotals'), {}) ?? {};
    return this.totals;
  }

  private epCoordsMap(): Record<string, [string, number, number]> {
    if (!this.epCoords) this.epCoords = this.store.load<Record<string, [string, number, number]>>(this.key('epcoords'), {}) ?? {};
    return this.epCoords;
  }

  private saveEpCoords(): void {
    this.write(this.key('epcoords'), this.epCoordsMap());
  }

  // ---------------------------------------------------------------- assistidos

  /**
   * Assistido: concluído (>= 95 %) ou marcado à mão. Série: marcada ou com todos os episódios assistidos.
   * Vale pelo objeto: o que aconteceu por último em qualquer versão do título decide (assistir de novo uma
   * versão tira o "assistido"; concluir ou marcar outra depois o põe).
   */
  isWatched(id: string): boolean {
    const own = this.ownWatched(id);
    const peers = this.peers(id);
    if (peers.length === 0) return own;
    const ent = this.load().entries;
    let watchedAt = 0;
    let activeAt = 0;
    let undated = false;
    for (const s of [id, ...peers]) {
      if (this.ownWatched(s)) {
        const ts = this.watchedTimestamp(s);
        if (ts > 0) watchedAt = Math.max(watchedAt, ts);
        else undated = true;
      }
      const e = ent[s];
      if (e && !e.done && e.pos >= MIN_RESUME_SEC) activeAt = Math.max(activeAt, e.at);
    }
    return undated || (watchedAt > 0 && watchedAt >= activeAt);
  }

  private ownWatched(id: string): boolean {
    if (this.manualSet().has(id)) return true;
    const e = this.load().entries[id];
    if (e && e.done) return true;
    const t = this.seriesTotal(id);
    return t > 0 && this.watchedCount(id) >= t;
  }

  /** Episódios assistidos de uma série (unificados por temporada+número entre versões; varre só os assistidos). */
  watchedCount(seriesId: string): number {
    const idx = this.ensurePeerIndex();
    const sids = this.seriesIdsFor(seriesId);
    if (sids.length === 1) return idx.watchedKeysBySeries.get(seriesId)?.size ?? 0;
    const seen = new Set<string>();
    for (const sid of sids) idx.watchedKeysBySeries.get(sid)?.forEach((k) => seen.add(k));
    return seen.size;
  }

  seriesTotal(seriesId: string): number {
    const totals = this.totalsMap();
    for (const sid of this.seriesIdsFor(seriesId)) {
      if (totals[sid] !== undefined) return totals[sid];
    }
    if (this.resolver) {
      const fromIdx = this.ensurePeerIndex().totalsBySeries.get(seriesId);
      if (fromIdx !== undefined) return fromIdx;
    }
    return 0;
  }

  setSeriesTotal(seriesId: string, total: number): void {
    if (this.isAnonymous()) return;
    const t = this.totalsMap();
    if (t[seriesId] === total) return;
    t[seriesId] = total;
    this.revision++;
    this.write(this.key('seriestotals'), t);
  }

  /** Estado assistido de um episódio considerando todas as versões da série por `(temporada, número)`. */
  isEpisodeWatched(seriesId: string, season: number, number: number, epId: string): boolean {
    if (this.isWatched(epId)) return true;
    if (!(season > 0 && number > 0)) return false;
    const st = this.ensurePeerIndex().epStates.get(this.epStateKey(seriesId, season, number));
    if (!st) return false;
    const own = this.load().entries[epId];
    if (own && !own.done && own.pos >= MIN_RESUME_SEC && !st.undated && own.at > st.watchedAt) return false;
    return st.undated || (st.watchedAt > 0 && st.watchedAt >= st.activeAt);
  }

  /** Progresso de episódio mais recente entre este id e episódios de outras versões com mesmo `(temporada, número)`. */
  episodeEntry(seriesId: string, season: number, number: number, epId: string): ResumeEntry | undefined {
    const own = this.get(epId);
    if (!(season > 0 && number > 0)) return own ?? this.objectEntry(epId);
    const sibBest = this.ensurePeerIndex().epStates.get(this.epStateKey(seriesId, season, number))?.bestEntry;
    if (!own) return sibBest;
    if (!sibBest) return own;
    return sibBest.at > own.at ? sibBest : own;
  }

  /** Marca ou desmarca um episódio e seus equivalentes `(temporada, número)` nas versões irmãs da série. */
  setEpisodeWatched(seriesId: string, season: number, number: number, epId: string, on: boolean): void {
    if (season > 0 && number > 0) this.epCoordsMem.set(epId, [seriesId, season, number]);
    if (on) {
      this.setWatched(epId, true);
      return;
    }
    const targets = new Set<string>([epId]);
    if (season > 0 && number > 0) {
      const st = this.ensurePeerIndex().epStates.get(this.epStateKey(seriesId, season, number));
      if (st) st.epIds.forEach((id) => targets.add(id));
    }
    this.setWatchedMany(Array.from(targets), false);
  }

  /** Todos os ids assistidos (marcados + concluídos). */
  watchedIds(): string[] {
    const out = new Set<string>(this.manualSet());
    const ent = this.load().entries;
    for (const id of Object.keys(ent)) if (ent[id].done) out.add(id);
    return Array.from(out);
  }

  /** Assistidos com a data de conclusão ou marcação, para o recomendador envelhecê-los (`[id, s]`; sem data, só o id). */
  watchedDated(): Array<string | [string, number]> {
    return this.watchedIds().map((id) => {
      const at = this.watchedTimestamp(id);
      return at > 0 ? [id, at] : id;
    });
  }

  /** Timestamp (Unix s) da conclusão ou marcação de um item/episódio. */
  watchedTimestamp(id: string): number {
    return Math.max(this.load().entries[id]?.at ?? 0, this.watchedAtMap()[id] ?? 0);
  }

  /** Ids de episódios assistidos de uma série (marcados ou concluídos, incluindo versões irmãs). */
  watchedEpisodeIds(seriesId: string): string[] {
    const idx = this.ensurePeerIndex();
    const out = new Set<string>();
    for (const sid of this.seriesIdsFor(seriesId)) {
      idx.watchedEpIdsBySeries.get(sid)?.forEach((id) => out.add(id));
    }
    return Array.from(out);
  }

  /**
   * Candidatos para a tela "Assistidos" (filmes concluídos/marcados e séries com episódios
   * vistos ou marcadas), ordenados do mais recente ao mais antigo.
   */
  watchedSummary(): { id: string; at: number }[] {
    const map = new Map<string, { at: number; order: number }>();
    const ent = this.load().entries;
    const touch = (rawId: string, at: number, order: number) => {
      const e = ent[rawId];
      const targetId = this.coordOf(rawId, e)?.[0] ?? seriesOfEpisodeId(rawId) ?? rawId;
      const prev = map.get(targetId);
      if (!prev) map.set(targetId, { at, order });
      else map.set(targetId, { at: Math.max(prev.at, at), order: Math.max(prev.order, order) });
    };
    let seq = 0;
    this.manualSet().forEach((id) => touch(id, this.watchedTimestamp(id), ++seq));
    for (const id of Object.keys(ent)) {
      if (ent[id].done) touch(id, this.watchedTimestamp(id), ++seq);
    }
    // Se uma série foi gravada com id cru antes de ganhar `vsrc:`, resolve para a cópia `vsrc:` correspondente.
    const resolveTarget = (id: string): string => {
      if (!this.resolver || id.startsWith('vsrc:')) return id;
      const sibs = this.sib(id);
      const vsrcMatch = sibs.find((s) => decodeVsrcRawId(s) === id);
      return vsrcMatch ?? id;
    };
    const seen = new Set<string>();
    return Array.from(map.entries())
      .sort((a, b) => b[1].at - a[1].at || b[1].order - a[1].order)
      .map(([id, v]) => ({ id: resolveTarget(id), at: v.at }))
      // versões do mesmo título contam uma vez (a mais recente)
      .filter(({ id }) => {
        const group = this.canon(id);
        if (seen.has(group)) return false;
        seen.add(group);
        return true;
      });
  }

  /** Marca/desmarca. Marcar tira o item de "Continuar assistindo"; desmarcar limpa o "concluído" (de todas as versões do título). */
  setWatched(id: string, on: boolean): void {
    const targets = on ? [id] : [id, ...this.peers(id)];
    const m = this.manualSet();
    const d = this.load();
    const wat = this.watchedAtMap();
    const coords = this.epCoordsMap();
    let coordsDirty = false;
    const now = this.nowSec();
    if (on) {
      m.add(id);
      wat[id] = now;
      const e = d.entries[id];
      if (e) {
        d.entries[id] = { ...e, done: true, pos: 0, at: now };
        this.write(this.key('resume'), d);
      }
      const c = this.coordOf(id, e);
      if (c && c[1] > 0 && c[2] > 0) {
        coords[id] = c;
        coordsDirty = true;
      }
    } else {
      let touched = false;
      for (const target of targets) {
        m.delete(target);
        delete wat[target];
        if (target in coords) { delete coords[target]; coordsDirty = true; }
        const e = d.entries[target];
        if (e && (target === id || e.done)) {
          delete d.entries[target];
          touched = true;
        }
      }
      if (touched) this.write(this.key('resume'), d);
    }
    this.saveWatchedAt();
    this.saveManual();
    if (coordsDirty) this.saveEpCoords();
    this.revision++;
    this.peerIndex = null;
  }

  /** Marca/desmarca vários de uma vez (episódios de uma série), com uma única gravação. */
  setWatchedMany(ids: string[], on: boolean): void {
    const targets = on ? ids : ids.flatMap((x) => [x, ...this.peers(x)]);
    const m = this.manualSet();
    const d = this.load();
    const wat = this.watchedAtMap();
    const coords = this.epCoordsMap();
    let coordsDirty = false;
    const now = this.nowSec();
    const requested = new Set(ids);
    for (const id of targets) {
      if (on) {
        m.add(id);
        wat[id] = now;
        const e = d.entries[id];
        if (e) d.entries[id] = { ...e, done: true, pos: 0, at: now };
        const c = this.coordOf(id, e);
        if (c && c[1] > 0 && c[2] > 0) {
          coords[id] = c;
          coordsDirty = true;
        }
      } else {
        m.delete(id);
        delete wat[id];
        if (id in coords) { delete coords[id]; coordsDirty = true; }
        const e = d.entries[id];
        if (e && (requested.has(id) || e.done)) delete d.entries[id];
      }
    }
    this.write(this.key('resume'), d);
    this.saveWatchedAt();
    this.saveManual();
    if (coordsDirty) this.saveEpCoords();
    this.revision++;
    this.peerIndex = null;
  }

  get(id: string): ResumeEntry | undefined {
    return this.load().entries[id];
  }

  all(): ResumeEntry[] {
    const e = this.load().entries;
    return Object.keys(e).map((k) => e[k]);
  }

  /**
   * "Continuar assistindo": um cartão por objeto (título), com a versão mais recente. Concluir ou marcar outra versão
   * depois tira o filme da lista; episódio agrupa pela série (e versões dela) e pelo número.
   */
  continueList(limit = 20): ResumeEntry[] {
    if (!this.resolver) return selectContinue(this.all(), limit);
    const seen = new Set<string>();
    const out: ResumeEntry[] = [];
    for (const e of selectContinue(this.all(), Infinity)) {
      const group = this.groupOf(e);
      if (seen.has(group)) continue;
      if (e.kind !== 'episode' && this.peers(e.id).some((p) => this.ownWatched(p) && this.watchedTimestamp(p) > e.at)) continue;
      seen.add(group);
      out.push(e);
      if (out.length >= limit) break;
    }
    return out;
  }

  private groupOf(e: ResumeEntry): string {
    if (e.kind === 'episode') {
      const sid = e.seriesId ?? seriesOfEpisodeId(e.id);
      return sid && e.season && e.number ? 'e|' + this.canon(sid) + '|' + e.season + '|' + e.number : 'i|' + e.id;
    }
    return 'v|' + this.canon(e.id);
  }

  /** Grava a posição (síncrono); `dur` 0 = desconhecida. Devolve a entrada ou `null` se ainda não há o que gravar. */
  save(meta: ResumeMeta, pos: number, dur: number): ResumeEntry | null {
    if (this.isAnonymous()) return null;
    if (!(dur >= 0) || !(pos >= 0) || (dur === 0 && pos < 1)) return null;
    const d = this.load();
    const prev = d.entries[meta.id];
    const done = isFinished(pos, dur);
    if (!prev && pos < 1 && !done) return null;
    const entry: ResumeEntry = {
      ...(prev ?? {}),
      ...meta,
      pos: done ? 0 : Math.floor(pos),
      dur: Math.floor(dur),
      at: this.nowSec(),
      done,
    };
    d.entries[meta.id] = entry;
    this.revision++;
    const wat = this.watchedAtMap();
    if (done) {
      wat[meta.id] = entry.at;
      this.saveWatchedAt();
    } else if (meta.id in wat) {
      delete wat[meta.id];
      this.saveWatchedAt();
    }
    // reassistindo (< 95 %): deixa de contar como marcado à mão
    if (!done && this.manualSet().delete(meta.id)) this.saveManual();
    this.trim(d);
    this.write(this.key('resume'), d);
    return entry;
  }

  remove(id: string): void {
    const d = this.load();
    if (!(id in d.entries)) return;
    delete d.entries[id];
    const wat = this.watchedAtMap();
    if (id in wat) {
      delete wat[id];
      this.saveWatchedAt();
    }
    this.revision++;
    this.write(this.key('resume'), d);
  }

  /**
   * Tira o título de "Continuar assistindo": a entrada e o progresso em andamento das outras versões (senão a versão
   * mais antiga apareceria no lugar). Devolve o que saiu, na ordem (a pedida primeiro), para desfazer.
   */
  removeObject(id: string): ResumeEntry[] {
    const ent = this.load().entries;
    const targets = [id, ...this.peers(id).filter((p) => ent[p] && !ent[p].done)];
    const removed: ResumeEntry[] = [];
    for (const t of targets) {
      const e = ent[t];
      if (!e) continue;
      removed.push({ ...e });
      this.remove(t);
    }
    return removed;
  }

  restoreEntry(profile: string, entry: ResumeEntry): boolean {
    if (profile !== this.profile || this.get(entry.id)) return false;
    this.load().entries[entry.id] = { ...entry };
    this.revision++;
    this.write(this.key('resume'), this.load());
    return true;
  }

  activeProfile(): string { return this.profile; }

  snapshotWatched(ids: string[]): WatchedSnapshot {
    const entries: Record<string, ResumeEntry | null> = {};
    const manual: string[] = [];
    const watchedAt: Record<string, number> = {};
    const epCoords: Record<string, [string, number, number]> = {};
    const coords = this.epCoordsMap();
    for (const id of ids) {
      const entry = this.get(id);
      entries[id] = entry ? { ...entry } : null;
      if (this.manualSet().has(id)) manual.push(id);
      if (id in this.watchedAtMap()) watchedAt[id] = this.watchedAtMap()[id];
      if (id in coords) epCoords[id] = [...coords[id]] as [string, number, number];
    }
    return { profile: this.profile, entries, manual, watchedAt, epCoords };
  }

  restoreWatched(snapshot: WatchedSnapshot): boolean {
    if (snapshot.profile !== this.profile) return false;
    const coords = this.epCoordsMap();
    let coordsDirty = false;
    for (const id of Object.keys(snapshot.entries)) {
      if (this.get(id) || this.manualSet().has(id) || id in this.watchedAtMap()) continue;
      const entry = snapshot.entries[id];
      if (entry) this.load().entries[id] = { ...entry };
      if (snapshot.manual.includes(id)) this.manualSet().add(id);
      if (id in snapshot.watchedAt) this.watchedAtMap()[id] = snapshot.watchedAt[id];
      const sc = snapshot.epCoords?.[id];
      if (sc) { coords[id] = sc; coordsDirty = true; }
    }
    this.write(this.key('resume'), this.load());
    this.saveManual(); this.saveWatchedAt();
    if (coordsDirty) this.saveEpCoords();
    this.revision++;
    return true;
  }

  removeRecentLive(id: string): RemovedLive | null {
    const items = this.recentLive(MAX_RECENT);
    const index = items.findIndex(item => item.id === id);
    if (index < 0) return null;
    const item = items[index];
    const wasLast = this.lastLive()?.id === id;
    items.splice(index, 1);
    this.write(this.key('recentlive'), items);
    if (wasLast) this.store.remove(this.key('lastlive'));
    this.revision++;
    return { profile: this.profile, item, index, wasLast };
  }

  restoreRecentLive(removed: RemovedLive): boolean {
    if (removed.profile !== this.profile) return false;
    const items = this.recentLive(MAX_RECENT);
    if (items.some(item => item.id === removed.item.id)) return false;
    items.splice(Math.min(removed.index, items.length), 0, removed.item);
    this.write(this.key('recentlive'), items.slice(0, MAX_RECENT));
    if (removed.wasLast && !this.lastLive()) this.write(this.key('lastlive'), removed.item);
    this.revision++;
    return true;
  }

  clearHistory(): void {
    for (const key of ['resume', 'watched', 'watchedat', 'seriestotals', 'epcoords', 'lastlive', 'recentlive']) this.store.remove(this.key(key));
    this.write(this.key('lastlivecategory'), '');
    if (this.profile === 'default') {
      const prefs = this.store.load<Record<string, unknown>>('prefs', {});
      if (prefs && typeof prefs === 'object' && 'lastLiveCategory' in prefs) { delete prefs.lastLiveCategory; this.write('prefs', prefs); }
    }
    this.cache = null; this.manual = null; this.watchedAt = null; this.totals = null;
    this.epCoords = null; this.epCoordsMem.clear();
    this.revision++;
  }

  private trim(d: Data): void {
    const ids = Object.keys(d.entries);
    if (ids.length <= MAX_ENTRIES) return;
    ids.sort((a, b) => d.entries[a].at - d.entries[b].at);
    for (const id of ids.slice(0, ids.length - MAX_ENTRIES)) delete d.entries[id];
  }

  lastLive(): LastLive | null {
    return this.store.load<LastLive | null>(this.key('lastlive'), null);
  }

  lastLiveCategory(): string {
    const saved = this.store.load<string | null>(this.key('lastlivecategory'), null);
    if (saved !== null) return saved;
    return this.profile === 'default' ? (this.store.load<{ lastLiveCategory?: string } | null>('prefs', {})?.lastLiveCategory ?? '') : '';
  }

  setLastLiveCategory(id: string): void {
    if (!this.isAnonymous()) this.write(this.key('lastlivecategory'), id);
  }

  setLastLive(id: string, name: string): void {
    if (this.isAnonymous()) return;
    const at = this.nowSec();
    this.write(this.key('lastlive'), { id, name, at });
    const rec = this.recentLive(MAX_RECENT).filter((r) => r.id !== id);
    rec.unshift({ id, name, at });
    this.write(this.key('recentlive'), rec.slice(0, MAX_RECENT));
  }

  /** Canais assistidos recentemente (mais novo primeiro). */
  recentLive(limit = 12): LastLive[] {
    const r = this.store.load<LastLive[]>(this.key('recentlive'), []);
    return Array.isArray(r) ? r.slice(0, limit) : [];
  }
}

/**
 * Episódio vizinho de `currentId` na ordem da série (temporadas crescentes), para CH+/CH− no player.
 * Atravessa temporadas e NÃO pula os já assistidos (diferente de `nextEpisode`). `edge` diz que não há vizinho:
 * 'last' (CH+ no último), 'first' (CH− no primeiro) ou 'unknown' (episódio fora da lista).
 */
export function stepEpisode<T extends { id: string }>(
  seasons: { season: number; episodes: T[] }[],
  currentId: string,
  dir: 1 | -1,
): { item: T | null; edge: 'first' | 'last' | 'unknown' | null } {
  const flat: T[] = [];
  for (const s of [...seasons].sort((a, b) => a.season - b.season)) for (const e of s.episodes) flat.push(e);
  const i = flat.findIndex((e) => e.id === currentId);
  if (i < 0) return { item: null, edge: 'unknown' };
  const j = i + dir;
  if (j < 0) return { item: null, edge: 'first' };
  if (j >= flat.length) return { item: null, edge: 'last' };
  return { item: flat[j], edge: null };
}
