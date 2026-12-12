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
export function nextEpisode<T extends { id: string }>(seasons: { season: number; episodes: T[] }[], currentId: string): T | null {
  const flat: T[] = [];
  for (const s of [...seasons].sort((a, b) => a.season - b.season)) for (const e of s.episodes) flat.push(e);
  const i = flat.findIndex((e) => e.id === currentId);
  return i >= 0 && i + 1 < flat.length ? flat[i + 1] : null;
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

export class ResumeStore {
  constructor(
    private readonly store: Store,
    private readonly nowSec: () => number,
  ) {}

  private load(): Data {
    const d = this.store.load<Data>('resume', { entries: {} });
    return d && d.entries ? d : { entries: {} };
  }

  get(id: string): ResumeEntry | undefined {
    return this.load().entries[id];
  }

  all(): ResumeEntry[] {
    const e = this.load().entries;
    return Object.keys(e).map((k) => e[k]);
  }

  continueList(limit = 20): ResumeEntry[] {
    return selectContinue(this.all(), limit);
  }

  /** Grava a posição (síncrono). Devolve a entrada gravada ou `null` se ainda não há o que gravar. */
  save(meta: ResumeMeta, pos: number, dur: number): ResumeEntry | null {
    if (!(dur > 0) || !(pos >= 0)) return null;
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
    this.trim(d);
    this.store.save('resume', d);
    return entry;
  }

  remove(id: string): void {
    const d = this.load();
    if (!(id in d.entries)) return;
    delete d.entries[id];
    this.store.save('resume', d);
  }

  private trim(d: Data): void {
    const ids = Object.keys(d.entries);
    if (ids.length <= MAX_ENTRIES) return;
    ids.sort((a, b) => d.entries[a].at - d.entries[b].at);
    for (const id of ids.slice(0, ids.length - MAX_ENTRIES)) delete d.entries[id];
  }

  lastLive(): LastLive | null {
    return this.store.load<LastLive | null>('lastlive', null);
  }

  setLastLive(id: string, name: string): void {
    const at = this.nowSec();
    this.store.save('lastlive', { id, name, at });
    const rec = this.recentLive(MAX_RECENT).filter((r) => r.id !== id);
    rec.unshift({ id, name, at });
    this.store.save('recentlive', rec.slice(0, MAX_RECENT));
  }

  /** Canais assistidos recentemente (mais novo primeiro). */
  recentLive(limit = 12): LastLive[] {
    const r = this.store.load<LastLive[]>('recentlive', []);
    return Array.isArray(r) ? r.slice(0, limit) : [];
  }
}

/** Política de reconexão: tentativas com espera crescente (ms). */
export const RETRY_DELAYS_MS = [1000, 3000, 8000];

export function retryDelay(attempt: number): number | null {
  return attempt >= 0 && attempt < RETRY_DELAYS_MS.length ? RETRY_DELAYS_MS[attempt] : null;
}
