/** Mapeia erros de reprodução/rede para textos amigáveis em português (via `tr`). */

export type ErrorKind = 'dns' | 'aborted' | 'network' | 'decode' | 'unsupported' | 'timeout' | 'unknown';

/** Marca emitida pelo adaptador quando o proxy de DEV respondeu `x-tn-error: dns`. */
export const DNS_MARK = 'tn-error:dns';

export function classifyPlayerError(message: string, hasPlayed = false): ErrorKind {
  const m = (message || '').toLowerCase();
  if (!m) return 'unknown';
  if (m.includes(DNS_MARK) || /enotfound|getaddrinfo|eai_again|\bdns\b/.test(m)) return 'dns';
  const code = /erro de m[ií]dia\s*(\d)/.exec(m) ?? /media_err\w*\s*(\d)/.exec(m);
  if (code) {
    switch (code[1]) {
      case '1':
        return 'aborted';
      case '2':
        return 'network';
      case '3':
        return 'decode';
      case '4':
        return hasPlayed ? 'network' : 'unsupported';
    }
  }
  if (/not_supported|invalid_uri|nosupport/.test(m)) return 'unsupported';
  if (/timeout|tempo esgotado|time.?out/.test(m)) return 'timeout';
  if (/network|connection_failed|manifestload|levelload|fragload|erro de rede|http 5\d\d|failed to fetch/.test(m)) return 'network';
  if (/decode|bufferappend|media_?error|codec/.test(m)) return 'decode';
  return 'unknown';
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
export function isRetryable(kind: ErrorKind): boolean {
  return kind === 'network' || kind === 'timeout' || kind === 'aborted' || kind === 'unknown';
}

/** A plataforma fornece apenas evidências já disponíveis; o núcleo escolhe a chave. */
export function diagnosticKey(raw: { diagnostic_key?(json: string): string } | undefined, message: string, evidence: Record<string, number | boolean> = {}): string | null {
  if (!raw?.diagnostic_key) return null;
  try {
    const offline = typeof navigator !== 'undefined' && navigator.onLine === false;
    return raw.diagnostic_key(JSON.stringify({ ...evidence, offline, message }));
  } catch { return null; }
}
