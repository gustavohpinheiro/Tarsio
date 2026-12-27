// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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

/** Lista de episódios para marcar/desmarcar: com sinal e teto de tempo (não segura o pedido compartilhado para sempre). */
async function ensureWithCap(ctx: Ctx, seriesId: string): Promise<void> {
  const ctl = new AbortController();
  const cap = setTimeout(() => ctl.abort(), 20_000);
  try { await ctx.loader.ensureSeriesInfo(seriesId, ctl.signal); } finally { clearTimeout(cap); }
}

function parseProfiles(ctx: Ctx): { active?: string; auth_pending?: boolean } | null {
  try {
    const raw = ctx.core.raw.profiles?.();
    return raw ? (JSON.parse(raw) as { active?: string; auth_pending?: boolean }) : null;
  } catch {
    return null;
  }
}

/** Alterna o estado de um item; em série marca/desmarca também os episódios já conhecidos. */
export async function toggleWatched(ctx: Ctx, it: Item): Promise<boolean> {
  const before = parseProfiles(ctx);
  if (before?.auth_pending) return false;
  const activeProfile = ctx.resume.activeProfile?.();
  if (it.kind === 'series') {
    await ensureWithCap(ctx, it.id);
    if (!ctx.core.seriesInfo(it.id)?.loaded) throw new Error('episódios indisponíveis');
    const after = parseProfiles(ctx);
    if (
      ctx.resume.activeProfile?.() !== activeProfile ||
      after?.auth_pending ||
      (before?.active !== undefined && after?.active !== undefined && after.active !== before.active)
    ) {
      return false;
    }
  }
  const on = !ctx.resume.isWatched(it.id);
  const ids = [it.id];
  if (it.kind === 'series') {
    const info = ctx.core.seriesInfo(it.id);
    if (info?.seasons) ctx.resume.rememberEpisodes?.(it.id, info.seasons);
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
  const profile = JSON.parse(ctx.core.raw.profiles()) as { auth_pending: boolean };
  if (profile.auth_pending) return;
  const activeProfile = ctx.resume.activeProfile();
  if (it.kind === 'series' && !ctx.core.seriesInfo(it.id)?.loaded) {
    await ensureWithCap(ctx, it.id);
    if (!ctx.core.seriesInfo(it.id)?.loaded) throw new Error('episódios indisponíveis');
    if (ctx.resume.activeProfile() !== activeProfile || (JSON.parse(ctx.core.raw.profiles()) as { auth_pending: boolean }).auth_pending) return;
  }
  let siblings: string[] = [];
  try {
    const raw = ctx.core.raw.version_siblings?.(it.id);
    if (raw) siblings = JSON.parse(raw) as string[];
  } catch { /* sem irmãs */ }
  const ids = new Set<string>([it.id, ...siblings]);
  const seriesKeys = [it.id, ...siblings];
  if (it.kind === 'series') {
    const info = ctx.core.seriesInfo(it.id);
    if (info?.seasons) ctx.resume.rememberEpisodes?.(it.id, info.seasons);
    for (const sid of seriesKeys) {
      for (const eid of ctx.resume.watchedEpisodeIds(sid)) ids.add(eid);
      for (const entry of ctx.resume.all()) if (entry.seriesId === sid || entry.id.startsWith('ep:' + sid + ':')) ids.add(entry.id);
    }
    for (const season of info?.seasons ?? []) for (const ep of season.episodes) ids.add(ep.id);
  }
  const rawUser = ctx.core.raw.user_json?.();
  const user = (rawUser ? JSON.parse(rawUser) : {}) as { progress?: Record<string, [number, number, number]>; recommendation_history?: Record<string, [number, number, number]> };
  if (it.kind === 'series') {
    for (const id of Object.keys(user.progress ?? {})) {
      if (seriesKeys.some(sid => id.startsWith('ep:' + sid + ':'))) ids.add(id);
    }
  }
  const keys = Array.from(ids);
  const snapshot = ctx.resume.snapshotWatched(keys);
  ctx.resume.setWatchedMany(keys, false);
  for (const id of keys) ctx.core.raw.remove_progress?.(id);
  if (it.kind === 'vod' || it.kind === 'series') {
    ctx.core.raw.set_recommendation_watched?.(it.id, false, Math.floor(Date.now() / 1000));
  }
  ctx.persistUser();
  ctx.offerUndo?.(() => {
    if ((JSON.parse(ctx.core.raw.profiles()) as { auth_pending: boolean }).auth_pending) return;
    const untouched = new Set(keys.filter(id => !ctx.resume.get(id) && !ctx.resume.isWatched(id)));
    if (!ctx.resume.restoreWatched(snapshot)) return;
    for (const id of keys) {
      const p = user.progress?.[id];
      if (p && untouched.has(id)) ctx.core.raw.restore_progress?.(id, p[0], p[1], p[2]);
    }
    const rec = user.recommendation_history?.[it.id];
    if (rec && untouched.has(it.id)) ctx.core.raw.restore_recommendation_history?.(it.id, rec[0], rec[1], rec[2]);
    ctx.persistUser();
    ctx.refresh();
  });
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
  const seen = new Set<string>();
  const out: Item[] = [];
  ids.forEach((id) => {
    const it = ctx.core.item(id);
    if (!it || it.kind !== kind || !ctx.resume.isWatched(id) || (category && category !== '__fav' && it.cat !== category)) return;
    let group = id;
    try {
      const raw = ctx.core.raw.version_siblings?.(id);
      if (raw) {
        const sibs = JSON.parse(raw) as string[];
        if (sibs.length) group = [id, ...sibs].sort()[0];
      }
    } catch { /* sem irmãs */ }
    if (seen.has(group)) return;
    seen.add(group);
    out.push(it);
  });
  return out;
}
