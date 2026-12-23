// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Rede: `fetch` com tempo-limite, progresso e (somente em DEV no navegador) proxy anti-CORS. */

export type FetchLike = (input: string, init?: { signal?: AbortSignal; headers?: Record<string, string>; redirect?: 'error'; cache?: 'no-cache' }) => Promise<ResponseLike>;
export const MAX_DECODED_XMLTV = 1024 * 1024 * 1024;
export const MAX_DECODED_M3U = 512 * 1024 * 1024;
export const MAX_DECODED_JSON = 384 * 1024 * 1024;
const MAX_BODY_BYTES = MAX_DECODED_M3U;

export interface ResponseLike {
  ok: boolean;
  status: number;
  /** `basic`/`default` = mesma origem (todos os cabeçalhos visíveis); `cors` = outra origem (só os liberados aparecem). */
  type?: string;
  headers: { get(name: string): string | null };
  arrayBuffer(): Promise<ArrayBuffer>;
  body?: { getReader(): { read(): Promise<{ done: boolean; value?: Uint8Array }>; cancel?(): Promise<void> } } | null;
}

/** `Content-Encoding` fica escondido em resposta de outra origem (CORS) que não o libera: o corpo pode estar decodificado. */
export function contentEncodingHidden(res: Pick<ResponseLike, 'type' | 'headers'>): boolean {
  if (res.type !== 'cors') return false;
  const exposed = (res.headers.get('access-control-expose-headers') ?? '').toLowerCase().split(',').map(name => name.trim());
  return exposed.indexOf('content-encoding') < 0 && exposed.indexOf('*') < 0;
}

/**
 * Total para o progresso, na mesma unidade dos bytes lidos; 0 = desconhecido. O `fetch` entrega o corpo já
 * descompactado, mas o `Content-Length` conta os bytes da rede: com codificação (ou sem como saber), não há porcentagem.
 */
export function progressTotal(res: Pick<ResponseLike, 'type' | 'headers'>, received: number): number {
  const total = Number(res.headers.get('content-length') ?? 0) || 0;
  if (received > total || res.headers.get('content-encoding') || contentEncodingHidden(res)) return 0;
  return total;
}

export interface NetOptions {
  /** Implementação de fetch (substituível nos testes). */
  fetchImpl?: FetchLike;
  /** Ativa as rotas `/__proxy` e `/__dev/file` (somente DEV fora da TV). */
  dev?: boolean;
  defaultTimeoutMs?: number;
  /** Valor atual do parâmetro `dns` do proxy de DEV ('' = resolvedor do sistema). Lido a cada pedido. */
  dns?: () => string;
}

export interface FetchOpts {
  timeoutMs?: number;
  signal?: AbortSignal;
  userAgent?: string;
  headers?: Record<string, string>;
  /** `no-cache`: o navegador revalida o cache HTTP (ETag) sem pedido de permissão CORS. */
  cache?: 'no-cache';
  onResponse?: (response: ResponseLike) => void;
  skipBody?: (response: ResponseLike) => boolean;
  allowNotModified?: boolean;
  beforeRead?: () => Promise<void>;
  requireStream?: () => boolean;
  onProgress?: (received: number, total: number) => void;
  /** Teto máximo do fluxo recebido (bytes já decodificados pelo navegador para `Content-Encoding`). */
  maxBytes?: number;
  /** Tempo aguardando resposta e leitura da rede, sem incluir o processamento do consumidor. */
  onNetworkWait?: (ms: number) => void;
}

export class NetError extends Error {
  constructor(
    message: string,
    readonly kind: 'timeout' | 'http' | 'network',
    readonly status?: number,
    readonly tooLarge?: boolean,
  ) {
    super(message);
    this.name = 'NetError';
  }
}

/** Sinal cancelável mesmo em plataformas sem AbortController. */
export function cancellation(): { signal: AbortSignal; abort(): void } {
  if (typeof AbortController !== 'undefined') return new AbortController();
  let aborted = false;
  const listeners = new Set<() => void>();
  const signal = { get aborted() { return aborted; },
    addEventListener: (_type: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_type: string, listener: () => void) => listeners.delete(listener),
  } as unknown as AbortSignal;
  return { signal, abort: () => { if (!aborted) { aborted = true; for (const listener of listeners) listener(); } } };
}

function transport<T>(work: () => Promise<T>, signal?: AbortSignal): Promise<T> {
  return Promise.resolve().then(() => {
    if (signal?.aborted) throw new Error('cancelado');
    return work();
  }).catch(error => {
    const message = (error instanceof Error ? error.message : String(error)).toLowerCase();
    throw new Error(/dns|enotfound|eai_again|unknownhost/.test(message) ? 'falha de DNS' : 'erro de rede');
  });
}

export function abortable<T>(work: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return work;
  return new Promise<T>((resolve, reject) => {
    const cancel = () => { signal.removeEventListener('abort', cancel); reject(new Error('cancelado')); };
    if (signal.aborted) { cancel(); void work.catch(() => {}); return; }
    signal.addEventListener('abort', cancel);
    work.then(value => { signal.removeEventListener('abort', cancel); resolve(value); }, error => {
      signal.removeEventListener('abort', cancel); reject(error);
    });
  });
}

/**
 * No casco Android (WebView) a rede sem CORS é a rota `/__proxy` da própria origem do app, atendida
 * pelo `shouldInterceptRequest` nativo (OkHttp em fluxo; vale também dentro dos workers).
 */
export function isAndroidShell(): boolean {
  try {
    return typeof location !== 'undefined' && location.origin === 'https://appassets.androidplatform.net';
  } catch {
    return false;
  }
}

/** Desktop shell: its own origin (`tarsio://localhost`, seen as `http://tarsio.localhost` on Windows). */
export function isDesktopShell(): boolean {
  try {
    return typeof location !== 'undefined'
      && (location.origin === 'http://tarsio.localhost' || (location.protocol === 'tarsio:' && location.hostname === 'localhost'));
  } catch {
    return false;
  }
}

/** Shells with the native core and player: the `TarsioCore`/`TarsioNative` bridges and the `/__proxy` route. */
export function isNativeShell(): boolean {
  return isAndroidShell() || isDesktopShell();
}

export class Net {
  private readonly fetchImpl: FetchLike;
  readonly dev: boolean;
  private readonly proxy: boolean;
  private readonly defaultTimeoutMs: number;
  private readonly dnsOf: () => string;

  constructor(opts: NetOptions = {}) {
    this.fetchImpl = opts.fetchImpl ?? ((u, i) => fetch(u, i as RequestInit) as unknown as Promise<ResponseLike>);
    this.dev = !!opts.dev;
    this.proxy = this.dev || isNativeShell();
    this.defaultTimeoutMs = opts.defaultTimeoutMs ?? 30_000;
    this.dnsOf = opts.dns ?? (() => '');
  }

  /** URL efetiva: em DEV, http(s) externo passa pelo proxy do Vite (com o DNS escolhido nas configurações). */
  resolve(url: string, userAgent?: string): string {
    if (this.proxy && /^https?:\/\//i.test(url)) {
      let p = '/__proxy?url=' + encodeURIComponent(url);
      if (userAgent) p += '&ua=' + encodeURIComponent(userAgent);
      const dns = this.dnsOf();
      if (dns) p += '&dns=' + encodeURIComponent(dns);
      return p;
    }
    return url;
  }

  /** URL para tocar um stream: igual a `resolve`, mas não proxifica quando fora de DEV. */
  playbackUrl(url: string, userAgent?: string): string {
    if (!this.dev) return url;
    return this.resolve(url, userAgent);
  }

  /** Arquivo local do disco do desenvolvedor (somente DEV). */
  devFileUrl(path: string): string {
    if (!this.dev) throw new NetError('arquivo local só existe em modo de desenvolvimento', 'network');
    return '/__dev/file?path=' + encodeURIComponent(path);
  }

  /** Abre uma resposta em fluxo (sem ler o corpo), com cabeçalhos extras (ex.: `If-None-Match`). */
  open(url: string, o: { signal?: AbortSignal; headers?: Record<string, string>; redirect?: 'error'; userAgent?: string } = {}): Promise<ResponseLike> {
    return abortable(transport(() => this.fetchImpl(this.resolve(url, o.userAgent), { signal: o.signal, headers: o.headers, redirect: o.redirect }), o.signal), o.signal);
  }

  async fetchBytes(url: string, o: FetchOpts = {}): Promise<Uint8Array> {
    const timeoutMs = o.timeoutMs ?? this.defaultTimeoutMs;
    const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const cancel = () => ctl?.abort();
    if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
    o.signal?.addEventListener('abort', cancel, { once: true });
    let timedOut = false;
    const wait = <T>(work: () => Promise<T>): Promise<T> => withTimeout(
      abortable(transport(work, o.signal), o.signal), timeoutMs, () => { timedOut = true; ctl?.abort(); });
    try {
      const res = await wait(() => this.fetchImpl(this.resolve(url, o.userAgent), { signal: ctl?.signal, headers: o.headers, cache: o.cache }));
      o.onResponse?.(res);
      if (res.status === 304 && o.allowNotModified) return new Uint8Array();
      if (!res.ok) throw new NetError(`HTTP ${res.status}`, 'http', res.status);
      const maxBytes = o.maxBytes ?? MAX_BODY_BYTES;
      const total = Number(res.headers.get('content-length') ?? 0) || 0;
      if (total > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
      const reader = res.body?.getReader ? res.body.getReader() : null;
      if (!reader) {
        const buf = await wait(() => res.arrayBuffer());
        if (buf.byteLength > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
        o.onProgress?.(buf.byteLength, progressTotal(res, buf.byteLength));
        return new Uint8Array(buf);
      }
      let out = total > 0 ? new Uint8Array(total) : null;
      const chunks: Uint8Array[] = [];
      let received = 0;
      for (;;) {
        const { done, value } = await wait(() => reader.read());
        if (done) break;
        if (value) {
          if (received + value.length > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
          if (out && received + value.length <= out.length) out.set(value, received);
          else {
            if (out) {
              chunks.push(out.subarray(0, received));
              out = null;
            }
            chunks.push(value);
          }
          received += value.length;
          o.onProgress?.(received, progressTotal(res, received));
        }
      }
      if (out) return received === out.length ? out : out.subarray(0, received);
      const all = new Uint8Array(received);
      let off = 0;
      for (const c of chunks) {
        all.set(c, off);
        off += c.length;
      }
      return all;
    } catch (e) {
      ctl?.abort();
      if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
      if (e instanceof NetError) throw e;
      if (timedOut) throw new NetError(`tempo esgotado (${Math.round(timeoutMs / 1000)} s)`, 'timeout');
      throw new NetError(e instanceof Error && e.message === 'falha de DNS' ? 'falha de DNS' : 'erro de rede', 'network');
    } finally {
      o.signal?.removeEventListener('abort', cancel);
    }
  }

  /**
   * Baixa em fluxo: cada pedaço recebido vai para `onChunk` e nada é acumulado aqui (uma playlist
   * de 80 MB não precisa existir inteira na memória do JavaScript). Devolve o total de bytes.
   * Sem `ReadableStream` (TVs antigas) lê o corpo de uma vez e o entrega em pedaços de 1 MB.
   */
  async fetchStream(url: string, o: FetchOpts, onChunk: (chunk: Uint8Array) => void | Promise<void>): Promise<number> {
    const timeoutMs = o.timeoutMs ?? this.defaultTimeoutMs;
    const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const cancel = () => ctl?.abort();
    if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
    o.signal?.addEventListener('abort', cancel, { once: true });
    let timedOut = false;
    const wait = <T>(work: () => Promise<T>): Promise<T> => withTimeout(
      abortable(transport(work, o.signal), o.signal), timeoutMs, () => { timedOut = true; ctl?.abort(); });
    const network = async <T>(operation: () => Promise<T>): Promise<T> => {
      if (!o.onNetworkWait) return operation();
      const start = performance.now();
      try { return await operation(); } finally { o.onNetworkWait(performance.now() - start); }
    };
    try {
      const res = await network(() => wait(() => this.fetchImpl(this.resolve(url, o.userAgent), { signal: ctl?.signal, headers: o.headers })));
      o.onResponse?.(res);
      if (res.status === 304 && o.allowNotModified) return 0;
      if (!res.ok) throw new NetError(`HTTP ${res.status}`, 'http', res.status);
      if (o.skipBody?.(res)) {
        const reader = res.body?.getReader?.();
        if (reader?.cancel) { await reader.cancel(); return 0; }
        ctl?.abort();
        return 0;
      }
      const maxBytes = o.maxBytes ?? MAX_BODY_BYTES;
      const total = Number(res.headers.get('content-length') ?? 0) || 0;
      if (total > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
      const reader = res.body?.getReader ? res.body.getReader() : null;
      let received = 0;
      if (!reader) {
        if (o.requireStream?.()) throw new NetError('fluxo necessário para limitar a rede', 'network');
        await o.beforeRead?.();
        const buf = await network(() => wait(() => res.arrayBuffer()));
        if (buf.byteLength > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
        const all = new Uint8Array(buf);
        for (let off = 0; off < all.length; off += 1 << 20) await onChunk(all.subarray(off, off + (1 << 20)));
        o.onProgress?.(all.length, progressTotal(res, all.length));
        return all.length;
      }
      for (;;) {
        await o.beforeRead?.();
        const { done, value } = await network(() => wait(() => reader.read()));
        if (done) break;
        if (value) {
          // O consumidor pode aguardar o player; esse tempo não é timeout de rede.
          if (received + value.length > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
          await onChunk(value);
          received += value.length;
          o.onProgress?.(received, progressTotal(res, received));
        }
      }
      return received;
    } catch (e) {
      ctl?.abort();
      if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
      if (e instanceof NetError) throw e;
      if (timedOut) throw new NetError(`tempo esgotado (${Math.round(timeoutMs / 1000)} s)`, 'timeout');
      throw new NetError(e instanceof Error && e.message === 'falha de DNS' ? 'falha de DNS' : 'erro de rede', 'network');
    } finally {
      o.signal?.removeEventListener('abort', cancel);
    }
  }

  /** Fallback limitado para navegadores sem Response.body: só aceita faixas comprovadas. */
  async fetchRanges(url: string, o: FetchOpts, onChunk: (chunk: Uint8Array) => void | Promise<void>): Promise<number> {
    const step = 128 * 1024;
    const ctl = cancellation();
    const cancel = () => ctl.abort();
    if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
    o.signal?.addEventListener('abort', cancel, { once: true });
    let offset = 0; let total = 0; let validator = '';
    try {
      do {
        await o.beforeRead?.();
        if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
        const headers: Record<string, string> = offset === 0 ? { ...o.headers } : {};
        headers.Range = `bytes=${offset}-${offset + step - 1}`;
        if (offset > 0 && validator) headers['If-Range'] = validator;
        const response = await withTimeout(abortable(transport(() => this.fetchImpl(this.resolve(url, o.userAgent), { signal: ctl.signal, headers, redirect: 'error' }), o.signal), o.signal), o.timeoutMs ?? this.defaultTimeoutMs, () => ctl.abort());
        if (response.status === 304 && o.allowNotModified && offset === 0) { o.onResponse?.(response); return 0; }
        if (response.status !== 206) throw new NetError('servidor não aceita faixas', 'network');
        const match = /^bytes\s+(\d+)-(\d+)\/(\d+)$/i.exec(response.headers.get('content-range') ?? '');
        if (!match) throw new NetError('faixa inválida', 'network');
        const start = Number(match[1]); const end = Number(match[2]); const declaredTotal = Number(match[3]);
        const length = Number(response.headers.get('content-length'));
        const maxBytes = o.maxBytes ?? MAX_BODY_BYTES;
        if (start !== offset || end < start || end - start + 1 > step || length !== end - start + 1 || declaredTotal > maxBytes || (offset > 0 && declaredTotal !== total)) {
          if (declaredTotal > maxBytes) throw new NetError('resposta maior que o limite permitido', 'network', undefined, true);
          throw new NetError('faixa inválida', 'network');
        }
        total = declaredTotal;
        const currentValidator = response.headers.get('etag') || response.headers.get('last-modified') || '';
        if (offset > 0 && validator && currentValidator && validator !== currentValidator) throw new NetError('guia alterado durante download', 'network');
        if (offset === 0) {
          validator = currentValidator;
          const normalized: ResponseLike = { ok: response.ok, status: response.status, type: response.type, arrayBuffer: () => response.arrayBuffer(), body: response.body,
            headers: { get: name => name.toLowerCase() === 'content-length' ? String(total) : response.headers.get(name) } };
          o.onResponse?.(normalized);
          if (o.skipBody?.(normalized)) { ctl.abort(); return 0; }
        }
        const bytes = new Uint8Array(await withTimeout(abortable(transport(() => response.arrayBuffer(), o.signal), o.signal), o.timeoutMs ?? this.defaultTimeoutMs, () => ctl.abort()));
        if (bytes.length !== length) throw new NetError('faixa truncada', 'network');
        await onChunk(bytes);
        offset += bytes.length;
        o.onProgress?.(offset, total);
      } while (offset < total);
      return offset;
    } catch (error) {
      ctl.abort();
      if (o.signal?.aborted) throw new DOMException('cancelado', 'AbortError');
      if (error instanceof NetError) throw error;
      throw new NetError('erro de rede', 'network');
    } finally { o.signal?.removeEventListener('abort', cancel); }
  }

  async fetchText(url: string, o: FetchOpts = {}): Promise<string> {
    const b = await this.fetchBytes(url, o);
    return new TextDecoder('utf-8').decode(b);
  }

  async fetchJson<T>(url: string, o: FetchOpts = {}): Promise<T> {
    return JSON.parse(await this.fetchText(url, o)) as T;
  }
}

function withTimeout<T>(p: Promise<T>, ms: number, onTimeout: () => void): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const t = setTimeout(() => {
      onTimeout();
      reject(new Error('timeout'));
    }, ms);
    p.then(
      (v) => {
        clearTimeout(t);
        resolve(v);
      },
      (e) => {
        clearTimeout(t);
        reject(e);
      },
    );
  });
}
