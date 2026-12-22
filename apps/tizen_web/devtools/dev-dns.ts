// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Resolução de nomes do proxy de DEV com DNS escolhido pelo usuário (sem depender do resolvedor do
 * sistema):
 *  - `ip:8.8.8.8`  -> `dns.Resolver#setServers` (UDP/TCP direto ao resolvedor);
 *  - `google` / `cloudflare` / `doh:<url>` -> DNS sobre HTTPS (API JSON), com o ponto de entrada
 *    DoH contactado por IP fixo (bootstrap) e `servername` definido, para não depender do sistema.
 * As respostas são guardadas em cache pelo TTL.
 */
import dns from 'node:dns';
import https from 'node:https';
import type net from 'node:net';
import { parseDnsParam, type DnsSpec } from '../src/core/dns';

export interface Answer {
  address: string;
  ttl: number;
}

export class DnsError extends Error {
  code: string;
  constructor(message: string, code = 'ENOTFOUND') {
    super(message);
    this.code = code;
    this.name = 'DnsError';
  }
}

/** IPs de bootstrap dos pontos DoH conhecidos (evita depender do DNS do sistema para alcançar o DoH). */
const BOOTSTRAP: Record<string, string[]> = {
  'dns.google': ['8.8.8.8', '8.8.4.4'],
  'cloudflare-dns.com': ['1.1.1.1', '1.0.0.1'],
  'dns.quad9.net': ['9.9.9.9'],
};

export type DohFetch = (url: URL, ip: string | null) => Promise<string>;

/** GET HTTPS ao ponto DoH; com `ip`, conecta nele e valida o certificado pelo nome (SNI). */
export const defaultDohFetch: DohFetch = (url, ip) =>
  new Promise((resolve, reject) => {
    const req = https.get(
      {
        host: ip ?? url.hostname,
        servername: url.hostname,
        port: url.port || 443,
        path: url.pathname + url.search,
        headers: { host: url.host, accept: 'application/dns-json', 'user-agent': 'Tarsio-Dev/0.1' },
        timeout: 6000,
      },
      (r) => {
        const chunks: Buffer[] = [];
        r.on('data', (c: Buffer) => chunks.push(c));
        r.on('end', () => {
          if ((r.statusCode ?? 0) >= 400) reject(new DnsError(`DoH HTTP ${r.statusCode}`, 'EDOH'));
          else resolve(Buffer.concat(chunks).toString('utf8'));
        });
      },
    );
    req.on('timeout', () => req.destroy(new DnsError('DoH tempo esgotado', 'ETIMEOUT')));
    req.on('error', reject);
  });

interface DohJson {
  Status?: number;
  Answer?: { type: number; TTL: number; data: string }[];
}

/** Interpreta a resposta JSON de DoH (somente registros A). */
export function parseDohAnswer(body: string, host: string): Answer[] {
  let j: DohJson;
  try {
    j = JSON.parse(body) as DohJson;
  } catch {
    throw new DnsError('resposta DoH inválida', 'EDOH');
  }
  if (j.Status !== undefined && j.Status !== 0) throw new DnsError(`${host} não encontrado (DoH status ${j.Status})`, 'ENOTFOUND');
  const out = (j.Answer ?? []).filter((a) => a.type === 1 && /^\d+\.\d+\.\d+\.\d+$/.test(a.data)).map((a) => ({ address: a.data, ttl: Math.max(30, a.TTL | 0) }));
  if (out.length === 0) throw new DnsError(`${host} sem registro A`, 'ENODATA');
  return out;
}

export interface ResolverDeps {
  now?: () => number;
  doh?: DohFetch;
  /** Consulta por UDP a um resolvedor (padrão: `dns.promises.Resolver`). */
  udp?: (server: string, host: string) => Promise<Answer[]>;
}

const defaultUdp = async (server: string, host: string): Promise<Answer[]> => {
  const r = new dns.promises.Resolver({ timeout: 4000, tries: 2 });
  r.setServers([server]);
  const rec = await r.resolve4(host, { ttl: true });
  return rec.map((x) => ({ address: x.address, ttl: Math.max(30, x.ttl) }));
};

/** Resolvedor com cache por TTL para uma especificação de DNS. */
export class CachingResolver {
  private cache = new Map<string, { answers: Answer[]; exp: number }>();
  private now: () => number;
  private doh: DohFetch;
  private udp: (server: string, host: string) => Promise<Answer[]>;
  lookups = 0;

  constructor(
    readonly spec: DnsSpec,
    deps: ResolverDeps = {},
  ) {
    this.now = deps.now ?? Date.now;
    this.doh = deps.doh ?? defaultDohFetch;
    this.udp = deps.udp ?? defaultUdp;
  }

  async resolve(host: string): Promise<Answer[]> {
    const key = host.toLowerCase();
    const hit = this.cache.get(key);
    if (hit && hit.exp > this.now()) return hit.answers;
    this.lookups++;
    let answers: Answer[];
    if (this.spec.kind === 'ip') answers = await this.udp(this.spec.ip, key);
    else if (this.spec.kind === 'doh') answers = await this.viaDoh(this.spec, key);
    else throw new DnsError('DNS do sistema não usa este resolvedor', 'EINVAL');
    const ttl = Math.min(...answers.map((a) => a.ttl));
    this.cache.set(key, { answers, exp: this.now() + ttl * 1000 });
    return answers;
  }

  private async viaDoh(spec: Extract<DnsSpec, { kind: 'doh' }>, host: string): Promise<Answer[]> {
    const url = new URL(spec.url);
    url.searchParams.set('name', host);
    url.searchParams.set('type', 'A');
    const boot: (string | null)[] = spec.ip ? [spec.ip] : (BOOTSTRAP[url.hostname] ?? [null]);
    let last: unknown;
    for (const ip of boot) {
      try {
        return parseDohAnswer(await this.doh(url, ip), host);
      } catch (e) {
        last = e;
        if (e instanceof DnsError && e.code === 'ENOTFOUND') throw e;
      }
    }
    throw last instanceof Error ? last : new DnsError('falha no DoH', 'EDOH');
  }
}

const resolvers = new Map<string, CachingResolver>();

/** Resolvedor compartilhado (e seu cache) por valor do parâmetro `dns`. */
export function resolverFor(param: string | null | undefined): CachingResolver | null {
  const spec = parseDnsParam(param);
  if (spec.kind === 'system') return null;
  const key = (param ?? '').trim();
  let r = resolvers.get(key);
  if (!r) {
    r = new CachingResolver(spec);
    resolvers.set(key, r);
  }
  return r;
}

type LookupCb = (err: NodeJS.ErrnoException | null, address: string | { address: string; family: number }[], family?: number) => void;

/** Função `lookup` para `http(s).get`; `undefined` mantém o resolvedor do sistema. */
export function lookupFor(param: string | null | undefined): net.LookupFunction | undefined {
  const r = resolverFor(param);
  if (!r) return undefined;
  return ((hostname: string, opts: { all?: boolean }, cb: LookupCb) => {
    r.resolve(hostname).then(
      (answers) => {
        if (opts && opts.all) cb(null, answers.map((a) => ({ address: a.address, family: 4 })));
        else cb(null, answers[Math.floor(Math.random() * answers.length)].address, 4);
      },
      (e: unknown) => {
        const err = e as { code?: string; message?: string };
        const ne = new Error(`getaddrinfo ${err.code ?? 'ENOTFOUND'} ${hostname}`) as NodeJS.ErrnoException;
        ne.code = err.code ?? 'ENOTFOUND';
        cb(ne, '', 4);
      },
    );
  }) as unknown as net.LookupFunction;
}

/** Classifica o erro do pedido ao provedor para o cabeçalho `x-tn-error`. */
export function proxyErrorKind(e: unknown): 'dns' | 'timeout' | 'network' {
  const code = (e as { code?: string } | null)?.code ?? '';
  const msg = String((e as { message?: string } | null)?.message ?? '');
  if (/^(ENOTFOUND|EAI_AGAIN|ENODATA|EDOH)$/.test(code) || /getaddrinfo/i.test(msg)) return 'dns';
  if (/^(ETIMEDOUT|ETIMEOUT|ESOCKETTIMEDOUT)$/.test(code) || /timeout/i.test(msg)) return 'timeout';
  return 'network';
}
