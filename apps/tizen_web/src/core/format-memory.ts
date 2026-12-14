/** Hábitos de formato por canal: só diferenças do padrão, limitadas às mais recentes. */
export type LiveFormat = 'ts' | 'hls';
export function rememberChannelFormat(existing: Record<string, LiveFormat> | undefined, id: string, format: LiveFormat, account: LiveFormat): Record<string, LiveFormat> | null {
  const old = existing ?? {};
  if (format === account && !(id in old)) return null;
  if (format !== account && old[id] === format) return null;
  const next = { ...old }; delete next[id];
  if (format !== account) next[id] = format;
  const keys = Object.keys(next);
  for (let i = 0; i < keys.length - 500; i++) delete next[keys[i]];
  return next;
}
/** O servidor inclui a própria sessão; só outras telas importam para o aviso. */
export function otherConnections(active: number, includesSelf: boolean): number {
  return Math.max(0, active - (includesSelf ? 1 : 0));
}
export function freshConnectionInfo(checkedAt: number, now: number): boolean {
  const age = now - checkedAt; return age >= 0 && age <= 300;
}

/** Uma notificação por fonte durante a sessão, somente com dados recentes. */
export class ConnectionWarnings {
  private shown = new Set<string>();
  shouldWarn(id: string, info: { max: number; active: number; checkedAt: number } | undefined, now: number): boolean {
    if (!info || this.shown.has(id) || !freshConnectionInfo(info.checkedAt, now) || info.max <= 0 || info.active < info.max) return false;
    this.shown.add(id); return true;
  }
}
