import type { ResumeEntry } from '../core/resume';
import type { Ctx } from './ctx';
import { tr } from './strings';

function canChangeHistory(ctx: Ctx): boolean {
  const state = JSON.parse(ctx.core.raw.profiles()) as { auth_pending: boolean };
  return !state.auth_pending && !ctx.core.raw.anonymous?.();
}

export function removeContinue(ctx: Ctx, entry: ResumeEntry, refresh: () => void): void {
  if (!canChangeHistory(ctx) || !ctx.core.raw.remove_progress || !ctx.core.raw.restore_progress) return;
  const profile = ctx.resume.activeProfile();
  ctx.modal.confirm(tr('history.confirm_remove'), () => {
    if (!canChangeHistory(ctx) || ctx.resume.activeProfile() !== profile) return;
    const saved = JSON.parse(ctx.core.raw.user_json()) as { progress?: Record<string, [number, number, number]> };
    const progress = saved.progress?.[entry.id];
    ctx.resume.remove(entry.id);
    ctx.core.raw.remove_progress?.(entry.id);
    ctx.persistUser();
    refresh();
    ctx.offerUndo?.(() => {
      if (!canChangeHistory(ctx)) return;
      if (!ctx.resume.restoreEntry(profile, entry)) return;
      if (progress) ctx.core.raw.restore_progress?.(entry.id, progress[0], progress[1], progress[2]);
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
