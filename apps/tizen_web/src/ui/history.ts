// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { ResumeEntry } from '../core/resume';
import type { Ctx } from './ctx';
import { tr } from './strings';

function canChangeHistory(ctx: Ctx): boolean {
  const state = JSON.parse(ctx.core.raw.profiles()) as { auth_pending: boolean };
  return !state.auth_pending;
}

export function removeContinue(ctx: Ctx, entry: ResumeEntry, refresh: () => void): void {
  if (!canChangeHistory(ctx) || !ctx.core.raw.remove_progress || !ctx.core.raw.restore_progress) return;
  const profile = ctx.resume.activeProfile();
  ctx.modal.confirm(tr('history.confirm_remove'), () => {
    if (!canChangeHistory(ctx) || ctx.resume.activeProfile() !== profile) return;
    const rawSaved = ctx.core.raw.user_json?.();
    const saved = (rawSaved ? JSON.parse(rawSaved) : {}) as { progress?: Record<string, [number, number, number]> };
    // tira o título (e o progresso em andamento das outras versões, senão a mais antiga apareceria no lugar)
    const removed = ctx.resume.removeObject(entry.id);
    const progress = new Map(removed.map((r) => {
      const p = saved.progress?.[r.id] ?? (r.pos > 0 ? [r.pos, r.dur, r.at] as [number, number, number] : undefined);
      return [r.id, p] as const;
    }));
    for (const r of removed) ctx.core.raw.remove_progress?.(r.id);
    if (removed.length === 0) ctx.core.raw.remove_progress?.(entry.id);
    ctx.persistUser();
    refresh();
    ctx.offerUndo?.(() => {
      if (!canChangeHistory(ctx)) return;
      if (!ctx.resume.restoreEntry(profile, entry)) return;
      for (const r of removed) { if (r.id !== entry.id) ctx.resume.restoreEntry(profile, r); }
      for (const [id, p] of progress) { if (p) ctx.core.raw.restore_progress?.(id, p[0], p[1], p[2]); }
      ctx.persistUser();
      refresh();
    });
  });
}

export function removeRecentLive(ctx: Ctx, id: string, refresh: () => void): void {
  if (!canChangeHistory(ctx)) return;
  const profile = ctx.resume.activeProfile();
  ctx.modal.confirm(tr('history.confirm_remove'), () => {
    if (!canChangeHistory(ctx) || ctx.resume.activeProfile() !== profile) return;
    const removed = ctx.resume.removeRecentLive(id);
    if (!removed) return;
    const last = ctx.core.raw.take_last_channel?.(id) ?? '';
    refresh();
    ctx.offerUndo?.(() => {
      if (canChangeHistory(ctx) && ctx.resume.restoreRecentLive(removed)) {
        if (last) ctx.core.raw.restore_last_channel?.(last);
        refresh();
      }
    });
  });
}
