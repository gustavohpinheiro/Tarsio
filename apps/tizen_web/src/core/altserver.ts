// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * "Servidor alternativo" por fonte: troca esquema+host+porta das URLs de playlist/stream da fonte
 * (útil quando o provedor disponibiliza um espelho ou endereço alternativo para confiabilidade).
 */

/** Normaliza a entrada do usuário: `host`, `host:porta` ou URL base completa. `null` se vazio/inválido. */
export function normalizeAltServer(input: string | null | undefined): string | null {
  const v = (input ?? '').trim().replace(/\/+$/, '');
  if (!v) return null;
  if (/^https?:\/\//i.test(v)) return /^https?:\/\/[^\s/?#]+/i.test(v) ? v.replace(/^(https?:\/\/[^\s/?#]+).*$/i, '$1') : null;
  if (/^[^\s/?#:@]+(:\d{1,5})?$/.test(v)) return v;
  return null;
}

/**
 * Substitui esquema+host+porta de `url` pelo servidor alternativo.
 * - `alt` como URL completa: usa o esquema e a autoridade dela;
 * - `alt` como `host[:porta]`: mantém o esquema original e troca host e porta (sem porta => porta padrão).
 * O caminho, a consulta e as credenciais no caminho (`/live/u/p/id.ts`) permanecem intactos.
 */
export function applyAltServer(url: string, alt: string | null | undefined): string {
  const a = normalizeAltServer(alt);
  if (!a) return url;
  const m = /^(https?):\/\/([^/?#]*)(.*)$/i.exec(url);
  if (!m) return url;
  const [, scheme, , rest] = m;
  if (/^https?:\/\//i.test(a)) return a + rest;
  return `${scheme.toLowerCase()}://${a}${rest}`;
}

/** Id de item do núcleo => id da fonte (`fonte:...`, `ep:fonte:...`). */
export function sourceIdOfItem(itemId: string): string {
  const id = itemId.startsWith('ep:') ? itemId.slice(3) : itemId;
  const i = id.indexOf(':');
  return i > 0 ? id.slice(0, i) : '';
}

/** Host (com porta) de uma URL http(s), em minúsculas; '' se não for. */
export function hostOfUrl(url: string): string {
  const m = /^https?:\/\/([^/?#]*)/i.exec(url);
  return m ? m[1].toLowerCase() : '';
}

/** Hosts distintos dos streams de uma playlist M3U (lê só o começo; até `max` hosts). */
export function playlistHosts(text: string, max = 8): string[] {
  const out: string[] = [];
  const re = /^(https?:\/\/[^\s/?#]+)/gim;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text)) !== null && out.length < max) {
    const h = hostOfUrl(m[1]);
    if (h && out.indexOf(h) < 0) out.push(h);
  }
  return out;
}

export interface AltConfig {
  /** id da fonte -> servidor alternativo. */
  servers: Record<string, string>;
  /** id da fonte -> hosts conhecidos dos streams dela (itens M3U têm id em hash, sem o id da fonte). */
  hosts: Record<string, string[]>;
}

/**
 * Aplica o servidor alternativo da fonte dona do item: pelo id (`fonte:...`, Xtream) ou, nas listas
 * M3U, pelo host do stream (guardado quando a lista foi carregada).
 */
export function altUrlForItem(url: string, itemId: string, cfg: AltConfig | Record<string, string> | undefined): string {
  if (!cfg) return url;
  const c: AltConfig = 'servers' in cfg && typeof (cfg as AltConfig).servers === 'object' ? (cfg as AltConfig) : { servers: cfg as Record<string, string>, hosts: {} };
  const sid = sourceIdOfItem(itemId);
  if (sid && c.servers[sid]) return applyAltServer(url, c.servers[sid]);
  const host = hostOfUrl(url);
  if (host) {
    for (const id of Object.keys(c.hosts)) {
      if (c.servers[id] && c.hosts[id].indexOf(host) >= 0) return applyAltServer(url, c.servers[id]);
    }
  }
  return url;
}
