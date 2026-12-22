// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * DNS próprio: o resolvedor do sistema/roteador pode falhar ou responder "host não encontrado" (erro de mídia 4);
 * um resolvedor escolhido pelo usuário (DNS sobre HTTPS) dá privacidade e confiabilidade.
 * No DEV o proxy do Vite resolve os nomes sozinho (parâmetro `dns`); na TV o app web não consegue
 * trocar o resolvedor do AVPlay, então só dá para orientar o usuário (DNS manual da TV) ou usar um
 * "servidor alternativo" por fonte (ver `altserver.ts`).
 */

export type DnsMode = 'system' | 'google' | 'cloudflare' | 'custom';

export const DNS_MODES: DnsMode[] = ['system', 'google', 'cloudflare', 'custom'];

export function isIPv4(s: string): boolean {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(s.trim());
  return !!m && m.slice(1).every((p) => Number(p) <= 255);
}

/** Classifica o valor do modo "Personalizado": endereço IPv4 de resolvedor ou URL DoH. */
export function customDnsKind(value: string): 'ip' | 'doh' | null {
  const v = value.trim();
  if (isIPv4(v)) return 'ip';
  if (/^https:\/\/[^\s/]+(\/\S*)?$/i.test(v)) return 'doh';
  return null;
}

/**
 * Valor do parâmetro `dns` do proxy de DEV: '' (sistema), `google`, `cloudflare`, `ip:8.8.8.8`
 * ou `doh:<url>`. Personalizado inválido cai no sistema.
 */
export function dnsParam(mode: DnsMode | undefined, custom = ''): string {
  switch (mode) {
    case 'google':
      return 'google';
    case 'cloudflare':
      return 'cloudflare';
    case 'custom': {
      const k = customDnsKind(custom);
      if (k === 'ip') return 'ip:' + custom.trim();
      if (k === 'doh') return 'doh:' + custom.trim();
      return '';
    }
    default:
      return '';
  }
}

/** Interpreta o parâmetro `dns` do proxy (usado pelo servidor de DEV e nos testes). */
export type DnsSpec =
  | { kind: 'system' }
  | { kind: 'doh'; url: string; ip?: string } // `ip` fixo opcional; senão usa os IPs de bootstrap do host DoH
  | { kind: 'ip'; ip: string };

export function parseDnsParam(p: string | null | undefined): DnsSpec {
  const v = (p ?? '').trim();
  if (v === 'google') return { kind: 'doh', url: 'https://dns.google/resolve' };
  if (v === 'cloudflare') return { kind: 'doh', url: 'https://cloudflare-dns.com/dns-query' };
  if (v.startsWith('ip:') && isIPv4(v.slice(3))) return { kind: 'ip', ip: v.slice(3).trim() };
  if (v.startsWith('doh:') && /^https:\/\//i.test(v.slice(4))) return { kind: 'doh', url: v.slice(4).trim() };
  return { kind: 'system' };
}
