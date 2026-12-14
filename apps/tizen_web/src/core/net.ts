/** Rede: `fetch` com tempo-limite, progresso e (somente em DEV no navegador) proxy anti-CORS. */

export type FetchLike = (input: string, init?: { signal?: AbortSignal; headers?: Record<string, string> }) => Promise<ResponseLike>;

export interface ResponseLike {
  ok: boolean;
  status: number;
  headers: { get(name: string): string | null };
  arrayBuffer(): Promise<ArrayBuffer>;
  body?: { getReader(): { read(): Promise<{ done: boolean; value?: Uint8Array }> } } | null;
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
  onResponse?: (response: ResponseLike) => void;
  allowNotModified?: boolean;
  beforeRead?: () => Promise<void>;
  requireStream?: () => boolean;
  onProgress?: (received: number, total: number) => void;
  /** Tempo aguardando resposta e leitura da rede, sem incluir o processamento do consumidor. */
  onNetworkWait?: (ms: number) => void;
}

export class NetError extends Error {
  constructor(
    message: string,
    readonly kind: 'timeout' | 'http' | 'network',
    readonly status?: number,
  ) {
    super(message);
    this.name = 'NetError';
  }
}

export class Net {
  private readonly fetchImpl: FetchLike;
  readonly dev: boolean;
  private readonly defaultTimeoutMs: number;
  private readonly dnsOf: () => string;

  constructor(opts: NetOptions = {}) {
    this.fetchImpl = opts.fetchImpl ?? ((u, i) => fetch(u, i as RequestInit) as unknown as Promise<ResponseLike>);
    this.dev = !!opts.dev;
    this.defaultTimeoutMs = opts.defaultTimeoutMs ?? 30_000;
    this.dnsOf = opts.dns ?? (() => '');
  }

  /** URL efetiva: em DEV, http(s) externo passa pelo proxy do Vite (com o DNS escolhido nas configurações). */
  resolve(url: string, userAgent?: string): string {
    if (this.dev && /^https?:\/\//i.test(url)) {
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
    return this.resolve(url, userAgent);
  }

  /** Arquivo local do disco do desenvolvedor (somente DEV). */
  devFileUrl(path: string): string {
    if (!this.dev) throw new NetError('arquivo local só existe em modo de desenvolvimento', 'network');
    return '/__dev/file?path=' + encodeURIComponent(path);
  }

  /** Abre uma resposta em fluxo (sem ler o corpo), com cabeçalhos extras (ex.: `If-None-Match`). */
  open(url: string, o: { signal?: AbortSignal; headers?: Record<string, string> } = {}): Promise<ResponseLike> {
    return this.fetchImpl(this.resolve(url), { signal: o.signal, headers: o.headers });
  }

  async fetchBytes(url: string, o: FetchOpts = {}): Promise<Uint8Array> {
    const timeoutMs = o.timeoutMs ?? this.defaultTimeoutMs;
    const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const cancel = () => ctl?.abort();
    if (o.signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    o.signal?.addEventListener('abort', cancel, { once: true });
    let timedOut = false;
    // o tempo-limite vale para a conexão e é renovado a cada pedaço recebido
    let timer: ReturnType<typeof setTimeout> | undefined;
    const arm = () => {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timedOut = true;
        ctl?.abort();
      }, timeoutMs);
    };
    arm();
    try {
      const res = await this.fetchImpl(this.resolve(url, o.userAgent), { signal: ctl?.signal, headers: o.headers });
      o.onResponse?.(res);
      if (res.status === 304 && o.allowNotModified) return new Uint8Array();
      if (!res.ok) throw new NetError(`HTTP ${res.status}`, 'http', res.status);
      const total = Number(res.headers.get('content-length') ?? 0) || 0;
      const reader = res.body?.getReader ? res.body.getReader() : null;
      if (!reader) {
        const buf = await withTimeout(res.arrayBuffer(), timeoutMs, () => {
          timedOut = true;
          ctl?.abort();
        });
        o.onProgress?.(buf.byteLength, total || buf.byteLength);
        return new Uint8Array(buf);
      }
      let out = total > 0 ? new Uint8Array(total) : null;
      const chunks: Uint8Array[] = [];
      let received = 0;
      for (;;) {
        arm();
        const { done, value } = await reader.read();
        if (done) break;
        if (value) {
          if (out && received + value.length <= out.length) out.set(value, received);
          else {
            if (out) {
              chunks.push(out.subarray(0, received));
              out = null;
            }
            chunks.push(value);
          }
          received += value.length;
          o.onProgress?.(received, total);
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
      if (o.signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
      if (e instanceof NetError) throw e;
      if (timedOut) throw new NetError(`tempo esgotado (${Math.round(timeoutMs / 1000)} s)`, 'timeout');
      throw new NetError(e instanceof Error ? e.message : String(e), 'network');
    } finally {
      if (timer) clearTimeout(timer);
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
    if (o.signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    o.signal?.addEventListener('abort', cancel, { once: true });
    let timedOut = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const arm = () => {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timedOut = true;
        ctl?.abort();
      }, timeoutMs);
    };
    arm();
    const network = async <T>(operation: () => Promise<T>): Promise<T> => {
      if (!o.onNetworkWait) return operation();
      const start = performance.now();
      try { return await operation(); } finally { o.onNetworkWait(performance.now() - start); }
    };
    try {
      const res = await network(() => this.fetchImpl(this.resolve(url, o.userAgent), { signal: ctl?.signal, headers: o.headers }));
      o.onResponse?.(res);
      if (res.status === 304 && o.allowNotModified) return 0;
      if (!res.ok) throw new NetError(`HTTP ${res.status}`, 'http', res.status);
      const total = Number(res.headers.get('content-length') ?? 0) || 0;
      const reader = res.body?.getReader ? res.body.getReader() : null;
      let received = 0;
      if (!reader) {
        if (o.requireStream?.()) throw new NetError('fluxo necessário para limitar a rede', 'network');
        await o.beforeRead?.();
        const buf = await network(() => withTimeout(res.arrayBuffer(), timeoutMs, () => {
          timedOut = true;
          ctl?.abort();
        }));
        if (timer) clearTimeout(timer);
        const all = new Uint8Array(buf);
        for (let off = 0; off < all.length; off += 1 << 20) await onChunk(all.subarray(off, off + (1 << 20)));
        o.onProgress?.(all.length, total || all.length);
        return all.length;
      }
      for (;;) {
        await o.beforeRead?.();
        arm();
        const { done, value } = await network(() => reader.read());
        if (done) break;
        if (value) {
          // O consumidor pode aguardar o player; esse tempo não é timeout de rede.
          if (timer) clearTimeout(timer);
          await onChunk(value);
          received += value.length;
          o.onProgress?.(received, total);
        }
      }
      return received;
    } catch (e) {
      if (o.signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
      if (e instanceof NetError) throw e;
      if (timedOut) throw new NetError(`tempo esgotado (${Math.round(timeoutMs / 1000)} s)`, 'timeout');
      throw new NetError(e instanceof Error ? e.message : String(e), 'network');
    } finally {
      if (timer) clearTimeout(timer);
      o.signal?.removeEventListener('abort', cancel);
    }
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
