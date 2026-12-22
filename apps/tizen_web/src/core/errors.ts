// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Mapeia erros de reprodução/rede para textos amigáveis em português (via `tr`). */

export type ErrorKind = 'dns' | 'aborted' | 'network' | 'decode' | 'unsupported' | 'timeout' | 'unknown';

/** Marca emitida pelo adaptador quando o proxy de DEV respondeu `x-tn-error: dns`. */
export const DNS_MARK = 'tn-error:dns';

export type PlayerErrorRules = Pick<import('../types').EngineApi, 'player_error_kind' | 'retryable_player_error'>;
export function classifyPlayerError(core: PlayerErrorRules, message: string, hasPlayed = false): ErrorKind {
  return core.player_error_kind(message || '', hasPlayed) as ErrorKind;
}

/** Chave de texto (`strings.ts`) para cada tipo de erro. `tizen` escolhe a variante com orientação da TV. */
export function errorTextKey(kind: ErrorKind, tizen: boolean): string {
  switch (kind) {
    case 'dns':
      return tizen ? 'err.dns_tv' : 'err.dns';
    case 'unsupported':
      return 'err.unsupported';
    case 'network':
    case 'timeout':
      return 'err.network';
    case 'decode':
      return 'err.decode';
    case 'aborted':
      return 'err.aborted';
    default:
      return 'err.unknown';
  }
}

/** Erros que valem nova tentativa automática (rede/queda), não os de formato/DNS. */
export function isRetryable(core: PlayerErrorRules, kind: ErrorKind): boolean {
  return core.retryable_player_error(kind);
}

/** A plataforma fornece apenas evidências já disponíveis; o núcleo escolhe a chave. */
export function diagnosticKey(raw: { diagnostic_key?(json: string): string } | undefined, message: string, evidence: Record<string, number | boolean> = {}): string | null {
  if (!raw?.diagnostic_key) return null;
  try {
    const offline = typeof navigator !== 'undefined' && navigator.onLine === false;
    return raw.diagnostic_key(JSON.stringify({ ...evidence, offline, message }));
  } catch { return null; }
}
