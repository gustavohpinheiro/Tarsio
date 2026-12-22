// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Download em fluxo de um XMLTV direto para o parser incremental do núcleo (nunca guarda o documento inteiro). */
import type { EngineApi } from '../types';
import { cancellation, MAX_DECODED_XMLTV, Net, NetError, type ResponseLike } from './net';
import { recordTiming, TimingSamples } from './timings';
import { tick } from './blobs';
import { clearPartial, isNoRange, strongValidator, loadPartial, markNoRange, urlFingerprint, PARTIAL_MAX_BYTES, PARTIAL_SEGMENT_BYTES, readPartialSegment, savePartialSegment, type PartialMeta, type PartialStore } from './epg-partial';

export const EPG_RETENTION_PAST_SECS = 6 * 3600;
export const EPG_RETENTION_FUTURE_SECS = 3 * 86400;
/** Canais por página da janela guardada. */
export const EPG_PAGE_SIZE = 8;
const PUSH_BYTES = 4096;
const SLICE_MS = 4;

export const windowPageKey = (id: string, generation: string, page: number): string => `epg-window:${id}:${generation}:${page}`;

export interface GuideHttpMeta { etag?: string; modified?: string; size?: number }
export interface GuideStreamInput {
  id: string; url: string; now: number; userAgent?: string;
  prior?: GuideHttpMeta; cached?: boolean;
}
export interface GuideStreamHooks {
  signal: AbortSignal;
  /** Há reprodução e o app deve soltar a conexão do provedor. */
  isPaused: () => boolean;
  /**
   * Em vez de esperar o fim da reprodução (segurando worker/fila), solta a conexão, descarta o parcial e
   * rejeita com `PausedForPlayback`; quem chamou espera fora do worker e recomeça.
   */
  yieldOnPause?: boolean;
  /** Com `yieldOnPause`, `false` deixa a importação local (sem rede, fora da thread principal) correr durante a reprodução. */
  pauseCpu?: boolean;
  /** Resolve quando pode continuar (fim da reprodução) ou rejeita se cancelado. */
  waitResume: () => Promise<void>;
  onProgress?: (loaded: number, total: number) => void;
  /**
   * Armazenamento do parcial: o que já foi baixado fica em disco (bytes brutos, em segmentos) e a próxima chamada
   * retoma com `Range`/`If-Range` em vez de recomeçar do zero. Sem ele, a pausa descarta o parcial como antes.
   */
  partial?: PartialStore;
  /** Prefixo dos nomes de medição (`epg.` no Worker, `background.epg.` na thread principal). */
  prefix: string;
  /** Teto descomprimido do guia em bytes (padrão: `MAX_DECODED_XMLTV` = 1 GiB). */
  maxDecodedBytes?: number;
}
export interface GuideStreamResult { unchanged: boolean; meta: GuideHttpMeta; received: number; stats?: { epg_channels: number; kept: number }; reconnects: number; /** Bytes reaproveitados do parcial em disco (retomada entre chamadas). */ resumedBytes?: number }

type Raw = Pick<EngineApi, 'epg_stream_begin' | 'epg_stream_push' | 'epg_stream_end' | 'epg_import_source_step' | 'epg_import_source_finish' | 'epg_import_source_abort' | 'epg_memory_bytes'>;

const PAUSED = 'pausa-de-reproducao';
/** Resposta de faixa (206) incoerente com o pedido: o guia não é publicado e o parcial é descartado. */
export class GuideRangeError extends Error { constructor() { super('resposta de faixa incoerente'); this.name = 'GuideRangeError'; } }
/** 206 coerente, mas em pedaços (sem `Content-Length`): não dá para confiar nos offsets nem guardar. Não é falha do guia. */
class UnusableRange extends Error { constructor() { super('faixa sem tamanho'); this.name = 'UnusableRange'; } }
/** `Content-Encoding` fica escondido em resposta de outra origem (CORS) que não o libera: o corpo pode estar decodificado. */
export function contentEncodingHidden(res: Pick<ResponseLike, 'type' | 'headers'>): boolean {
  if (res.type !== 'cors') return false;
  const exposed = (res.headers.get('access-control-expose-headers') ?? '').toLowerCase().split(',').map(name => name.trim());
  return exposed.indexOf('content-encoding') < 0 && exposed.indexOf('*') < 0;
}
/** A reprodução começou e o download foi solto de propósito (nada foi publicado). */
export class PausedForPlayback extends Error { constructor() { super(PAUSED); this.name = 'PausedForPlayback'; } }
/** Reconhece a pausa mesmo depois de atravessar a fronteira do Worker (só a mensagem sobrevive). */
export const isPausedForPlayback = (error: unknown): boolean => error instanceof PausedForPlayback || (error instanceof Error && error.message === PAUSED);

/**
 * Baixa em fluxo (ou, sem `Response.body`, em faixas comprovadas) e alimenta o núcleo em pedaços de 4 KB,
 * cedendo a thread a cada 4 ms. Em resposta 304 / validador igual não lê o corpo.
 * Ao começar uma reprodução a conexão com o provedor é ABORTADA (provedores contam conexões por usuário)
 * e retomada depois com `Range`/`If-Range` quando o servidor e a resposta (sem `Content-Encoding`) permitem;
 * senão o download recomeça do zero.
 */
export async function importGuideStream(raw: Raw, net: Net, input: GuideStreamInput, hooks: GuideStreamHooks): Promise<GuideStreamResult> {
  if (!raw.epg_stream_begin || !raw.epg_stream_push || !raw.epg_stream_end || !raw.epg_import_source_step || !raw.epg_import_source_finish) throw new Error('Importação incremental indisponível');
  const { signal, prefix } = hooks;
  const samples = new TimingSamples();
  let status = 0; let same = false; let received = 0; let reconnects = 0;
  let peakWasm = raw.epg_memory_bytes?.() ?? 0;
  let meta: GuideHttpMeta = {};
  let validator = ''; let encoded = false; let rangeMode = false;
  const cancelled = () => new DOMException('Cancelado', 'AbortError');
  const readMeta = (res: ResponseLike) => {
    meta = { etag: res.headers.get('etag') || undefined, modified: res.headers.get('last-modified') || undefined, size: Number(res.headers.get('content-length')) || undefined };
    validator = strongValidator(meta.etag, meta.modified);
    // Outra origem sem `Content-Encoding` liberado: a falta do cabeçalho não prova corpo cru, então trata como codificado (não retoma).
    encoded = !!res.headers.get('content-encoding') || contentEncodingHidden(res);
  };
  const yielding = !!hooks.yieldOnPause;
  /** Pausa em fase de CPU (sem conexão aberta). */
  const cpuGate = async () => {
    if (!hooks.isPaused() || (yielding && hooks.pauseCpu === false)) return;
    if (yielding) throw new PausedForPlayback();
    await hooks.waitResume();
  };
  // Persistência do parcial (só com `hooks.partial`): segmentos brutos de 256 KB, sem segurar o guia na memória.
  const store = hooks.partial;
  let responseOk = false; let noRange = false; let ignoredRange = false; let rangeTotal = 0; let persist = false; let needsClear = false; let parserFailed = false; let resumedBytes = 0; let fromDisk = false;
  /** O `net` embrulha qualquer exceção de `onResponse` em `NetError`; o sinalizador diz que foi a faixa sem tamanho. */
  let unusableRange = false;
  let partialMeta: PartialMeta | null = null;
  const segment = new Uint8Array(store ? PARTIAL_SEGMENT_BYTES : 0); let segmentFill = 0;
  /** Nova resposta completa (200): o que havia em disco não vale mais; a gravação recomeça do segmento 0. */
  const resetPersist = () => {
    if (!store) return;
    segmentFill = 0; needsClear = true;
    // Sem `Content-Length` não se guarda parcial (mesma regra do nativo): o tamanho é a prova de que os bytes são os do arquivo.
    persist = !noRange && !!validator && !encoded && !!meta.size && meta.size <= PARTIAL_MAX_BYTES;
    partialMeta = persist ? { urlHash: urlFingerprint(input.url), validator, bytes: 0, segments: 0, savedAt: Date.now(), etag: meta.etag, modified: meta.modified, size: meta.size } : null;
  };
  const flushSegment = async () => {
    if (!store || !persist || !partialMeta || segmentFill === 0) return;
    try {
      if (needsClear) { await clearPartial(store, input.id); needsClear = false; }
      const bytes = segment.slice(0, segmentFill); segmentFill = 0;
      await savePartialSegment(store, input.id, partialMeta, bytes);
    } catch {
      // Cota cheia ou disco ruim: o download segue sem retomada futura.
      persist = false; segmentFill = 0; needsClear = true;
    }
  };
  const keep = async (part: Uint8Array) => {
    if (!persist) return;
    if (received + part.length > PARTIAL_MAX_BYTES) { persist = false; segmentFill = 0; needsClear = true; return; }
    // Mais bytes do que o `Content-Length` anunciou: o corpo chegou decodificado (codificação invisível); apaga já o parcial.
    if (meta.size && received + part.length > meta.size) {
      persist = false; segmentFill = 0; needsClear = false;
      if (store) await clearPartial(store, input.id, partialMeta);
      partialMeta = null;
      return;
    }
    segment.set(part, segmentFill); segmentFill += part.length;
    if (segmentFill + PUSH_BYTES > PARTIAL_SEGMENT_BYTES) await flushSegment();
  };
  const begin = () => raw.epg_stream_begin!(input.id, input.now - EPG_RETENTION_PAST_SECS, input.now + EPG_RETENTION_FUTURE_SECS, input.now);
  try {
    begin();
    const start = performance.now();
    if (store && await isNoRange(store, input.id, input.url, Date.now())) { noRange = true; await clearPartial(store, input.id); }
    else if (store) {
      const found = await loadPartial(store, input.id, input.url, Date.now());
      if (found && input.cached && !!input.prior && (found.validator === input.prior.etag || found.validator === input.prior.modified)) await clearPartial(store, input.id, found);
      else if (found) {
        // Reabastece o descompressor e o parser com o prefixo guardado, um segmento por vez.
        let replayed = 0; let ok = true;
        try {
          for (let index = 0; index < found.segments && ok; index++) {
            if (signal.aborted) throw cancelled();
            await cpuGate();
            const bytes = await readPartialSegment(store, input.id, index);
            if (!bytes || !bytes.length) { ok = false; break; }
            let sliceStarted = performance.now();
            for (let offset = 0; offset < bytes.length; offset += PUSH_BYTES) {
              if (signal.aborted) throw cancelled();
              const part = bytes.subarray(offset, offset + PUSH_BYTES);
              samples.sample(() => raw.epg_stream_push!(part));
              replayed += part.length;
              if (performance.now() - sliceStarted >= SLICE_MS) { await tick(); sliceStarted = performance.now(); }
            }
            peakWasm = Math.max(peakWasm, raw.epg_memory_bytes?.() ?? 0);
          }
        } catch (error) {
          if (signal.aborted || isPausedForPlayback(error)) throw error;
          ok = false;
        }
        if (ok && replayed === found.bytes) {
          received = replayed; resumedBytes = replayed; fromDisk = true; validator = found.validator;
          meta = { etag: found.etag, modified: found.modified, size: found.size };
          partialMeta = found; persist = true; segmentFill = 0;
        } else { raw.epg_import_source_abort?.(); begin(); received = 0; await clearPartial(store, input.id, found); }
      }
    }
    let attempt = 0;
    for (;;) {
      if (signal.aborted) throw cancelled();
      if (hooks.isPaused()) { if (yielding) throw new PausedForPlayback(); await hooks.waitResume(); }
      const resumeAt = received;
      responseOk = false;
      const headers: Record<string, string> = {};
      if (resumeAt > 0) {
        headers.Range = `bytes=${resumeAt}-`;
        if (validator) headers['If-Range'] = validator;
      } else if (input.cached && input.prior?.etag) headers['If-None-Match'] = input.prior.etag;
      else if (input.cached && input.prior?.modified) headers['If-Modified-Since'] = input.prior.modified;
      // Conexão própria: a pausa a derruba sem cancelar a operação inteira.
      const connection = cancellation();
      const outer = () => connection.abort();
      signal.addEventListener('abort', outer, { once: true });
      let pausedAbort = false;
      const pauseNow = (): never => { pausedAbort = true; connection.abort(); throw new DOMException(PAUSED, 'AbortError'); };
      const maxBytes = hooks.maxDecodedBytes ?? MAX_DECODED_XMLTV;
      const common = { signal: connection.signal, timeoutMs: 120_000, userAgent: input.userAgent, headers,
        allowNotModified: resumeAt === 0 && !!input.cached, requireStream: () => true, maxBytes,
        onProgress: hooks.onProgress };
      const onResponse = (res: ResponseLike) => {
        status = res.status;
        if (resumeAt === 0) { readMeta(res); resetPersist(); return; }
        if (res.status === 206) {
          // Faixa completa e coerente: começa no byte pedido, termina no último byte e o total é o do guia da primeira resposta.
          const range = /^bytes (\d+)-(\d+)\/(\d+)$/.exec((res.headers.get('content-range') ?? '').trim());
          const [first, last, total] = range ? [Number(range[1]), Number(range[2]), Number(range[3])] : [-1, -1, -1];
          const coherent = first === resumeAt && last === total - 1 && last >= first && (!meta.size || encoded || total === meta.size);
          if (!coherent) {
            // Resposta de faixa incoerente nunca vira documento: erro, parcial descartado, próxima vez começa limpa.
            parserFailed = true;
            throw new GuideRangeError();
          }
          // Faixa coerente, mas em pedaços (sem `Content-Length`) ou codificada: os bytes podem não ser os do arquivo. Não retomável.
          if (!rangeMode && (!res.headers.get('content-length') || !!res.headers.get('content-encoding') || contentEncodingHidden(res))) {
            unusableRange = true;
            throw new UnusableRange();
          }
          rangeTotal = total; responseOk = true;
          return;
        }
        // Erro HTTP (416, 5xx...): o `net` lança logo depois; nada do estado é mexido aqui (o parcial pode continuar valendo).
        if (res.status !== 200) return;
        // 200: o servidor ignorou a faixa (mesmo arquivo) ou o arquivo mudou. Recomeça do zero com o parser limpo
        // e com os validadores e a codificação DESTA resposta, que é a que passa a valer.
        const sameFile = !!validator && (res.headers.get('etag') === validator || res.headers.get('last-modified') === validator);
        if (sameFile) ignoredRange = true;
        raw.epg_import_source_abort?.(); begin(); received = 0;
        readMeta(res); resumedBytes = 0; fromDisk = false;
        if (ignoredRange) noRange = true;
        resetPersist();
      };
      const consume = async (chunk: Uint8Array) => {
        let sliceStarted = performance.now();
        for (let offset = 0; offset < chunk.length; offset += PUSH_BYTES) {
          if (signal.aborted) throw cancelled();
          if (hooks.isPaused()) { if (rangeMode && !yielding) await hooks.waitResume(); else pauseNow(); }
          const part = chunk.subarray(offset, offset + PUSH_BYTES);
          if (received + part.length > maxBytes) { parserFailed = true; throw new Error(`epg_too_large: o conteúdo descomprimido passa do limite de ${Math.floor(maxBytes / (1024 * 1024))} MiB`); }
          try { samples.sample(() => raw.epg_stream_push!(part)); } catch (error) { parserFailed = true; throw error; }
          peakWasm = Math.max(peakWasm, raw.epg_memory_bytes?.() ?? 0);
          await keep(part);
          received += part.length;
          if (performance.now() - sliceStarted >= SLICE_MS) { await tick(); sliceStarted = performance.now(); }
        }
      };
      const skipBody = () => {
        if (resumeAt > 0) return false;
        const prior = input.prior;
        same = !!input.cached && !!prior && ((!!prior.etag && prior.etag === meta.etag) ||
          // Tamanho sozinho não prova conteúdo igual: só vale junto de Last-Modified.
          (!!prior.modified && prior.modified === meta.modified && !!prior.size && prior.size === meta.size));
        return same;
      };
      try {
        try {
          await net.fetchStream(input.url, { ...common, beforeRead: async () => { if (hooks.isPaused()) pauseNow(); }, onResponse, skipBody }, consume);
        } catch (error) {
          if (error instanceof NetError && error.tooLarge) { parserFailed = true; throw new Error(`epg_too_large: ${error.message}`); }
          if (!(error instanceof NetError) || error.message !== 'fluxo necessário para limitar a rede' || signal.aborted) throw error;
          // Sem corpo em fluxo: faixas curtas, cada uma com sua própria conexão; a pausa só espera entre faixas.
          rangeMode = true;
          try {
            await net.fetchRanges(input.url, { ...common, beforeRead: async () => { if (hooks.isPaused()) { if (yielding) pauseNow(); await hooks.waitResume(); } }, onResponse, skipBody }, consume);
          } catch (rangeErr) {
            if (rangeErr instanceof NetError && rangeErr.tooLarge) { parserFailed = true; throw new Error(`epg_too_large: ${rangeErr.message}`); }
            throw rangeErr;
          }
        }
        break;
      } catch (error) {
        if (pausedAbort && !signal.aborted) {
          if (yielding) throw new PausedForPlayback();
          // Conexão solta de propósito; sem faixa utilizável ou sem validador recomeça do zero sem pedir Range.
          reconnects++; attempt++;
          if (noRange || encoded || !validator || attempt > 50) { raw.epg_import_source_abort?.(); begin(); received = 0; }
          continue;
        }
        if (unusableRange && !signal.aborted) {
          unusableRange = false;
          // Não retomável: sem faixa por 7 dias (como o servidor que ignora `Range`) e recomeça limpo, sem contar falha.
          connection.abort();
          noRange = true; fromDisk = false; resumedBytes = 0; reconnects++;
          if (store) { await clearPartial(store, input.id, partialMeta); await markNoRange(store, input.id, input.url, Date.now()); }
          raw.epg_import_source_abort?.(); begin(); received = 0; persist = false; needsClear = false; segmentFill = 0; partialMeta = null; rangeTotal = 0;
          continue;
        }
        if (fromDisk && resumeAt > 0 && error instanceof NetError && error.kind === 'http' && (error.status === 416 || error.status === 412) && !responseOk && !signal.aborted && !parserFailed) {
          // A retomada foi recusada pelo servidor (416/412: o arquivo encolheu ou mudou): recomeça limpo, uma vez só.
          // Erro passageiro (429, 5xx) e queda de rede no meio do corpo NÃO entra aqui: o parcial fica e a próxima tentativa continua dele.
          fromDisk = false; resumedBytes = 0; reconnects++;
          raw.epg_import_source_abort?.(); begin(); received = 0; persist = false; needsClear = true; segmentFill = 0;
          continue;
        }
        throw error;
      } finally { signal.removeEventListener('abort', outer); }
    }
    if (rangeTotal && received !== rangeTotal) { parserFailed = true; throw new GuideRangeError(); }
    persist = false;
    if (store) {
      await clearPartial(store, input.id, partialMeta);
      if (ignoredRange) await markNoRange(store, input.id, input.url, Date.now());
    }
    recordTiming(prefix + 'download', performance.now() - start, received, 0);
    if (resumedBytes) recordTiming(prefix + 'resumed_bytes', 0, resumedBytes, 0);
    if (reconnects) recordTiming(prefix + 'reconnects', 0, reconnects, 0);
    samples.flush(prefix + 'parse');
    if ((status === 304 || same) && input.cached) { raw.epg_import_source_abort?.(); return { unchanged: true, meta, received: 0, reconnects }; }
    await cpuGate();
    raw.epg_stream_end!();
    let more = true;
    while (more) {
      if (signal.aborted) throw cancelled();
      await cpuGate();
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
    return { unchanged: false, stats, meta, received, reconnects, resumedBytes };
  } catch (error) {
    raw.epg_import_source_abort?.();
    if (store) {
      // Pausa ou falha de rede mantêm o que já veio (fica em disco para a retomada); cancelamento não grava mais nada.
      if (ignoredRange) await markNoRange(store, input.id, input.url, Date.now());
      if (parserFailed) await clearPartial(store, input.id, partialMeta);
      else if (!signal.aborted) await flushSegment();
    }
    throw error;
  }
}
