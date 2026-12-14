/** Atraso monotônico até o refresh; CPU ocupada ou boot incompleto são reagendados. */
export function autoRefreshDelay(start: number, now: number, ready: boolean, busy: boolean): number {
  const remaining = 60_000 - (now - start);
  return remaining > 0 ? remaining : !ready || busy ? 5000 : 0;
}
