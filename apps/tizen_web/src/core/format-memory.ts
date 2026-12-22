// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Hábitos de formato por canal: só diferenças do padrão, limitadas às mais recentes. */
export type LiveFormat = 'ts' | 'hls';

/** Resolve a fonte de um item pelos prefixos `<sourceId>:` / `v<sourceId>:` ou fonte única. */
export function sourceIdOfItem<T extends { id: string }>(sources: T[], itemId: string): T | undefined {
  const ordered = [...sources].sort((a, b) => b.id.length - a.id.length);
  for (const s of ordered) {
    if (itemId.startsWith(s.id + ':') || itemId.startsWith('v' + s.id + ':')) return s;
  }
  return sources.length === 1 ? sources[0] : undefined;
}

export function rememberChannelFormat(core: Pick<import('../types').EngineApi, 'remember_live_format'>, existing: Record<string, LiveFormat> | undefined, id: string, format: LiveFormat, account: LiveFormat): Record<string, LiveFormat> | null {
  const result = JSON.parse(core.remember_live_format(JSON.stringify(Object.entries(existing ?? {})), id, format, account)) as [string, LiveFormat][] | null;
  if (result === null) return null;
  const out: Record<string, LiveFormat> = {};
  for (const [key, value] of result) out[key] = value;
  return out;
}
type ConnectionRules = Pick<import('../types').EngineApi, 'other_connections' | 'fresh_connection_info' | 'connection_warning'>;
/** O servidor inclui a própria sessão; só outras telas importam para o aviso. */
export function otherConnections(core: ConnectionRules, active: number, includesSelf: boolean): number { return core.other_connections(active, includesSelf); }
export function freshConnectionInfo(core: ConnectionRules, checkedAt: number, now: number): boolean { return core.fresh_connection_info(checkedAt, now); }

/** Uma notificação por fonte durante a sessão, somente com dados recentes. */
export class ConnectionWarnings {
  private shown = new Set<string>();
  constructor(private readonly core: ConnectionRules) {}
  shouldWarn(id: string, info: { max: number; active: number; checkedAt: number } | undefined, now: number): boolean {
    if (!info || !this.core.connection_warning(this.shown.has(id), info.max, info.active, info.checkedAt, now)) return false;
    this.shown.add(id); return true;
  }
}
