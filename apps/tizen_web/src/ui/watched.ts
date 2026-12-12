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
export function toggleWatched(ctx: Ctx, it: Item): boolean {
  const on = !ctx.resume.isWatched(it.id);
  const ids = [it.id];
  if (it.kind === 'series') {
    const info = ctx.core.seriesInfo(it.id);
    for (const s of info?.seasons ?? []) for (const e of s.episodes) ids.push(e.id);
  }
  ctx.resume.setWatchedMany(ids, on);
  ctx.toast(on ? tr('watched.marked') : tr('watched.unmarked'));
  return on;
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
