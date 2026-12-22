// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Atraso monotônico até o refresh; CPU ocupada ou boot incompleto são reagendados. */
export function autoRefreshDelay(start: number, now: number, ready: boolean, busy: boolean, graceMs = 60_000): number {
  const remaining = graceMs - (now - start);
  return remaining > 0 ? remaining : !ready || busy ? 5000 : 0;
}

/** Antecipação do próximo despertar; a regra de executar continua no núcleo. */
export function nextMaintenanceCheck(current: number, now: number, last: number | undefined, hours: number, _worker: boolean): number {
  if (last === undefined || hours <= 0) return current;
  const due = last + hours * 3_600_000;
  if (due > now) current = Math.min(current, due - now);
  const deadline = due + 24 * 3_600_000;
  if (deadline > now) current = Math.min(current, deadline - now);
  return current;
}
