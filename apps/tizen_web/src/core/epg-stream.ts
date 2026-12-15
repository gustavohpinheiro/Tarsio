/** Download em fluxo de um XMLTV direto para o parser incremental do núcleo (nunca guarda o documento inteiro). */
import type { EngineApi } from '../types';
import { Net, NetError, type ResponseLike } from './net';
import { recordTiming, TimingSamples } from './timings';
import { tick } from './blobs';

const RETENTION_PAST_SECS = 6 * 3600;
const RETENTION_FUTURE_SECS = 3 * 86400;
const PUSH_BYTES = 4096;
const SLICE_MS = 4;

export interface GuideHttpMeta { etag?: string; modified?: string; size?: number }
export interface GuideStreamInput {
  id: string; url: string; now: number; userAgent?: string;
  prior?: GuideHttpMeta; cached?: boolean;
}
export interface GuideStreamHooks {
  signal: AbortSignal;
  /** Pausa de manutenção: resolve quando o app não está reproduzindo (ou se não houver pausa). */
  beforeRead: () => Promise<void>;
  onProgress?: (loaded: number, total: number) => void;
  /** Prefixo dos nomes de medição (`epg.` no Worker, `background.epg.` na thread principal). */
  prefix: string;
}
export interface GuideStreamResult { unchanged: boolean; meta: GuideHttpMeta; received: number; stats?: { epg_channels: number; kept: number } }

type Raw = Pick<EngineApi, 'epg_stream_begin' | 'epg_stream_push' | 'epg_stream_end' | 'epg_import_source_step' | 'epg_import_source_finish' | 'epg_import_source_abort' | 'epg_memory_bytes'>;

/**
 * Baixa em fluxo (ou, sem `Response.body`, em faixas comprovadas) e alimenta o núcleo em pedaços de 4 KB,
 * cedendo a thread a cada 4 ms. Em resposta 304 / validador igual não lê o corpo.
 */
export async function importGuideStream(raw: Raw, net: Net, input: GuideStreamInput, hooks: GuideStreamHooks): Promise<GuideStreamResult> {
  if (!raw.epg_stream_begin || !raw.epg_stream_push || !raw.epg_stream_end || !raw.epg_import_source_step || !raw.epg_import_source_finish) throw new Error('Importação incremental indisponível');
  const { signal, prefix } = hooks;
  const samples = new TimingSamples();
  let status = 0; let same = false; let received = 0;
  let peakWasm = raw.epg_memory_bytes?.() ?? 0;
  let meta: GuideHttpMeta = {};
  const headers: Record<string, string> = {};
  if (input.cached && input.prior?.etag) headers['If-None-Match'] = input.prior.etag;
  else if (input.cached && input.prior?.modified) headers['If-Modified-Since'] = input.prior.modified;
  const cancelled = () => new DOMException('Cancelado', 'AbortError');
  try {
    raw.epg_stream_begin(input.id, input.now - RETENTION_PAST_SECS, input.now + RETENTION_FUTURE_SECS, input.now);
    const start = performance.now();
    const opts = { signal, timeoutMs: 120_000, userAgent: input.userAgent, headers,
      allowNotModified: !!input.cached, beforeRead: hooks.beforeRead, requireStream: () => true,
      onResponse: (res: ResponseLike) => {
        status = res.status;
        meta = { etag: res.headers.get('etag') || undefined, modified: res.headers.get('last-modified') || undefined, size: Number(res.headers.get('content-length')) || undefined };
      },
      skipBody: () => {
        const prior = input.prior;
        same = !!input.cached && !!prior && ((!!prior.etag && prior.etag === meta.etag) ||
          // Tamanho sozinho não prova conteúdo igual: só vale junto de Last-Modified.
          (!!prior.modified && prior.modified === meta.modified && !!prior.size && prior.size === meta.size));
        return same;
      },
      onProgress: hooks.onProgress,
    };
    const consume = async (chunk: Uint8Array) => {
      let sliceStarted = performance.now();
      for (let offset = 0; offset < chunk.length; offset += PUSH_BYTES) {
        if (signal.aborted) throw cancelled();
        await hooks.beforeRead();
        const part = chunk.subarray(offset, offset + PUSH_BYTES);
        samples.sample(() => raw.epg_stream_push!(part));
        peakWasm = Math.max(peakWasm, raw.epg_memory_bytes?.() ?? 0);
        received += part.length;
        if (performance.now() - sliceStarted >= SLICE_MS) { await tick(); sliceStarted = performance.now(); }
      }
    };
    try { await net.fetchStream(input.url, opts, consume); }
    catch (error) {
      if (!(error instanceof NetError) || error.message !== 'fluxo necessário para limitar a rede' || signal.aborted) throw error;
      await net.fetchRanges(input.url, opts, consume);
    }
    recordTiming(prefix + 'download', performance.now() - start, received, 0);
    samples.flush(prefix + 'parse');
    if ((status === 304 || same) && input.cached) { raw.epg_import_source_abort?.(); return { unchanged: true, meta, received: 0 }; }
    await hooks.beforeRead();
    raw.epg_stream_end!();
    let more = true;
    while (more) {
      if (signal.aborted) throw cancelled();
      await hooks.beforeRead();
      const started = performance.now();
      do { more = samples.sample(() => raw.epg_import_source_step!(8)); } while (more && performance.now() - started < SLICE_MS);
      if (more) await tick();
    }
    samples.flush(prefix + 'index');
    if (signal.aborted) throw cancelled();
    peakWasm = Math.max(peakWasm, raw.epg_memory_bytes?.() ?? 0);
    recordTiming(prefix + 'wasm_peak_bytes', peakWasm);
    const stats = JSON.parse(raw.epg_import_source_finish(input.now)) as { epg_channels: number; kept: number };
    const memory = (performance as unknown as { memory?: { usedJSHeapSize?: number } }).memory?.usedJSHeapSize;
    if (typeof memory === 'number') recordTiming(prefix + 'js_heap_bytes', memory);
    return { unchanged: false, stats, meta, received };
  } catch (error) { raw.epg_import_source_abort?.(); throw error; }
}
