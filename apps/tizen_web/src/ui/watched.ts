/** Marcar/desmarcar como assistido (filmes, séries e episódios) e filtro por estado. */

import { seriesOfEpisodeId, type ResumeStore } from '../core/resume';
import type { Item, Kind } from '../types';
import type { Ctx } from './ctx';
import { tr } from './strings';

export type WatchFilter = 'all' | 'unwatched' | 'watched';

export const WATCH_FILTERS: WatchFilter[] = ['all', 'unwatched', 'watched'];

export function filterLabel(f: WatchFilter): string {
  return tr('filter.' + f);
}

/** Alterna o estado de um item; em série marca/desmarca também os episódios já conhecidos. */
export async function toggleWatched(ctx: Ctx, it: Item): Promise<boolean> {
  if (it.kind === 'series') {
    await ctx.loader.ensureSeriesInfo(it.id);
    if (!ctx.core.seriesInfo(it.id)?.loaded) throw new Error('episódios indisponíveis');
  }
  const on = !ctx.resume.isWatched(it.id);
  const ids = [it.id];
  if (it.kind === 'series') {
    const info = ctx.core.seriesInfo(it.id);
    for (const s of info?.seasons ?? []) for (const e of s.episodes) ids.push(e.id);
    if (!on) for (const eid of ctx.resume.watchedEpisodeIds(it.id)) ids.push(eid);
  }
  ctx.resume.setWatchedMany(ids, on);
  if (it.kind === 'vod' || it.kind === 'series') {
    ctx.core.raw.set_recommendation_watched?.(it.id, on, Math.floor(Date.now() / 1000));
    ctx.persistUser();
  }
  ctx.toast(on ? tr('watched.marked') : tr('watched.unmarked'));
  return on;
}

/** Desmarca um item (ou todos os episódios vistos de uma série) na tela "Assistidos". */
export async function unmarkWatched(ctx: Ctx, it: Item): Promise<void> {
  if (it.kind === 'series') {
    await ctx.loader.ensureSeriesInfo(it.id);
    if (!ctx.core.seriesInfo(it.id)?.loaded) throw new Error('episódios indisponíveis');
  }
  const ids = new Set<string>([it.id]);
  if (it.kind === 'series') {
    const info = ctx.core.seriesInfo(it.id);
    for (const s of info?.seasons ?? []) for (const e of s.episodes) ids.add(e.id);
    for (const eid of ctx.resume.watchedEpisodeIds(it.id)) ids.add(eid);
  }
  ctx.resume.setWatchedMany(Array.from(ids), false);
  if (it.kind === 'vod' || it.kind === 'series') {
    ctx.core.raw.set_recommendation_watched?.(it.id, false, Math.floor(Date.now() / 1000));
    ctx.persistUser();
  }
  ctx.toast(tr('watched.unmarked'));
}

/** Lista de filmes assistidos até o fim e séries com episódios vistos, do mais recente ao mais antigo. */
export function watchedScreenItems(ctx: Ctx): Item[] {
  const out: Item[] = [];
  for (const entry of ctx.resume.watchedSummary()) {
    const it = ctx.core.item(entry.id);
    if (!it) continue;
    if (it.kind === 'vod' && ctx.resume.isWatched(it.id)) out.push(it);
    else if (it.kind === 'series' && (ctx.resume.isWatched(it.id) || ctx.resume.watchedCount(it.id) > 0)) out.push(it);
  }
  return out;
}

/** Captura o clique no ✓ do cartão (antes do clique de "abrir"). */
export function watchToggleClick(root: HTMLElement, indexOf: (n: Node) => number, cb: (i: number) => void): void {
  root.addEventListener(
    'click',
    (ev) => {
      const t = ev.target as HTMLElement;
      if (t && t.classList && t.classList.contains('card-w')) {
        ev.stopPropagation();
        const i = indexOf(t);
        if (i >= 0) cb(i);
      }
    },
    true,
  );
}

/** Aplica o filtro a uma lista já pronta. */
export function applyWatchFilter(items: Item[], f: WatchFilter, rs: ResumeStore): Item[] {
  if (f === 'all') return items;
  return items.filter((it) => rs.isWatched(it.id) === (f === 'watched'));
}

/**
 * Candidatos de "Assistidos" sem varrer o catálogo: parte dos ids assistidos (conjunto pequeno).
 * Em séries, também as séries cujos episódios aparecem como assistidos.
 */
export function watchedCandidates(ctx: Ctx, kind: Extract<Kind, 'vod' | 'series'>, category: string): Item[] {
  const ids = new Set<string>();
  for (const id of ctx.resume.watchedIds()) {
    if (kind === 'series') ids.add(seriesOfEpisodeId(id) ?? id);
    else if (!id.startsWith('ep:')) ids.add(id);
  }
  const out: Item[] = [];
  ids.forEach((id) => {
    const it = ctx.core.item(id);
    if (it && it.kind === kind && ctx.resume.isWatched(id) && (!category || category === '__fav' || it.cat === category)) out.push(it);
  });
  return out;
}
