// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Agrupa páginas compactadas pelo núcleo em um blob, sem perder limites de fatia. */
import parsedReadWorkerUrl from './parsed-read-worker.ts?worker&url';
import { concatAsync, isPackedBlob, packBytes, tick, type BlobCodec } from './blobs';
import { recordTiming, TimingSamples } from './timings';
import { parsedBundleKinds as kinds } from './parsed-bundle-kinds';

const MAGIC = 0x31424354; // TCB1

export class ParsedBundleWriter {
  private pages: Uint8Array[] = [];
  private size = 12;
  private hash = 2166136261;
  private tail: Uint8Array | null = null;
  private tailUsed = 0;
  constructor(private readonly codec: BlobCodec | null, private readonly compact = false) {}

  /** Agrupa quadros pequenos para não manter milhares de buffers vivos no fallback local. */
  private appendPart(bytes: Uint8Array): void {
    for (let off = 0; off < bytes.length;) {
      if (!this.tail || this.tailUsed === this.tail.length) {
        if (this.tail) this.pages.push(this.tail);
        this.tail = new Uint8Array(65536);
        this.tailUsed = 0;
      }
      const count = Math.min(bytes.length - off, this.tail.length - this.tailUsed);
      const part = bytes.subarray(off, off + count);
      this.tail.set(part, this.tailUsed);
      for (const b of part) this.hash = Math.imul(this.hash ^ b, 16777619);
      this.tailUsed += count;
      this.size += count;
      off += count;
    }
  }

  private async appendLarge(bytes: Uint8Array): Promise<void> {
    let started = performance.now();
    for (let off = 0; off < bytes.length; off += 16384) {
      this.appendPart(bytes.subarray(off, off + 16384));
      if (performance.now() - started >= 4) { await tick(); started = performance.now(); }
    }
  }
  async push(kind: string, page: Uint8Array): Promise<void> {
    const code = kinds.indexOf(kind);
    if (code < 0) throw new Error('tipo de cache inválido');
    const payload = this.codec ? await packBytes(this.codec, page) : page;
    const frame = new Uint8Array(5);
    frame[0] = code;
    new DataView(frame.buffer).setUint32(1, payload.length, true);
    for (const bytes of [frame, payload]) {
      if (this.compact && bytes.length <= 16384) this.appendPart(bytes);
      else if (this.compact) await this.appendLarge(bytes);
      else {
        for (const b of bytes) this.hash = Math.imul(this.hash ^ b, 16777619);
        this.pages.push(bytes);
        this.size += bytes.length;
      }
    }
  }
  async finish(): Promise<Uint8Array> {
    const header = new Uint8Array(12);
    const view = new DataView(header.buffer);
    view.setUint32(0, MAGIC, true);
    view.setUint32(4, this.size, true);
    view.setUint32(8, this.hash >>> 0, true);
    const pages = this.pages;
    this.pages = [];
    const tail = this.tail?.subarray(0, this.tailUsed);
    this.tail = null;
    this.tailUsed = 0;
    return concatAsync(tail?.length ? [header, ...pages, tail] : [header, ...pages]);
  }
}

/** Leitor isolado; a interface recebe apenas pequenos lotes já decodificados. */
export class ParsedBundleWorker {
  private sequence = 0;
  private constructor(private readonly worker: Worker) {}

  static async open(legacy = false): Promise<ParsedBundleWorker | null> {
    if (typeof window === 'undefined' || typeof Worker === 'undefined') return null;
    let reader: ParsedBundleWorker | undefined;
    try {
      const worker = import.meta.env.DEV ? new Worker(parsedReadWorkerUrl, { type: 'module' }) : new Worker(parsedReadWorkerUrl);
      reader = new ParsedBundleWorker(worker);
      await reader.call('initialize', { legacy });
      return reader;
    } catch { reader?.close(); return null; }
  }

  private call(method: string, extra: Record<string, unknown> = {}, transfer: Transferable[] = []): Promise<unknown> {
    const id = ++this.sequence;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { cleanup(); reject(new Error('Worker de cache não respondeu')); }, 60_000);
      const receive = (event: MessageEvent) => {
        if (event.data?.id !== id) return;
        cleanup();
        if (event.data.error) reject(new Error('cache inválido')); else resolve(event.data.value);
      };
      const fail = () => { cleanup(); reject(new Error('Worker de cache indisponível')); };
      const cleanup = () => { clearTimeout(timer); this.worker.removeEventListener('message', receive); this.worker.removeEventListener('error', fail); this.worker.removeEventListener('messageerror', fail); };
      this.worker.addEventListener('message', receive); this.worker.addEventListener('error', fail); this.worker.addEventListener('messageerror', fail);
      try { this.worker.postMessage({ id, method, ...extra }, transfer); } catch { fail(); }
    });
  }

  async read(bytes: Uint8Array, push: (kind: string, json: string) => unknown, check?: () => void, onYield?: () => Promise<void>): Promise<void> {
    const transferable = bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes : await concatAsync([bytes]);
    const validationStart = performance.now();
    await this.call('begin', { bytes: transferable.buffer }, [transferable.buffer as ArrayBuffer]);
    recordTiming('cache.parsed.bundle_validate', performance.now() - validationStart);
    const samples = new TimingSamples();
    let waitMs = 0, batches = 0, waitMax = 0;
    try {
      let done = false;
      while (!done) {
        check?.();
        const start = performance.now();
        const batch = await this.call('next', { limit: batches === 0 ? 1 : 8 }) as { pages: { kind: string; json: string }[]; done: boolean };
        const elapsed = performance.now() - start;
        waitMs += elapsed; waitMax = Math.max(waitMax, elapsed); batches++;
        for (let i = 0; i < batch.pages.length; i++) {
          const page = batch.pages[i];
          await samples.sample(() => push(page.kind, page.json));
          if (i + 1 < batch.pages.length || !batch.done) { await tick(); check?.(); if (onYield) await onYield(); }
        }
        done = batch.done;
      }
    } finally {
      samples.flush('cache.parsed.worker_publish');
      if (batches) recordTiming('cache.parsed.worker_decode_wait', waitMs, batches, waitMax);
    }
  }

  close(): void { this.worker.terminate(); }
}

/** Reutiliza leitores entre partes; leituras aninhadas usam instâncias independentes. */
export class ParsedBundleWorkerPool {
  private idle: ParsedBundleWorker[] = [];
  private all = new Set<ParsedBundleWorker>();
  private primary: ParsedBundleWorker | null = null;
  constructor(private readonly open: () => Promise<ParsedBundleWorker | null>) {}

  async acquire(): Promise<ParsedBundleWorker | null> {
    const reader = this.idle.pop();
    if (reader) return reader;
    const created = await this.open();
    if (!created) return null;
    this.all.add(created);
    if (!this.primary) this.primary = created;
    return created;
  }

  release(reader: ParsedBundleWorker, reusable: boolean): void {
    if (!this.all.has(reader)) return;
    if (reusable && reader === this.primary) this.idle.push(reader);
    else { this.all.delete(reader); if (reader === this.primary) this.primary = null; reader.close(); }
  }

  close(): void {
    for (const reader of this.all) reader.close();
    this.all.clear();
    this.idle = [];
    this.primary = null;
  }
}

/** Valida antes de entregar qualquer página para que corrupção nunca seja publicada. */
export async function readParsedBundle(bytes: Uint8Array, codec: BlobCodec | null, push: (kind: string, json: string) => unknown, check?: () => void, onYield?: () => Promise<void>): Promise<void> {
  const decompress = new TimingSamples();
  const deserialize = new TimingSamples();
  if (bytes.length < 12) throw new Error('cache truncado');
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint32(0, true) !== MAGIC || view.getUint32(4, true) !== bytes.length) throw new Error('versão ou tamanho inválido');
  let hash = 2166136261, started = performance.now();
  for (let i = 12; i < bytes.length; i++) {
    hash = Math.imul(hash ^ bytes[i], 16777619);
    if ((i & 16383) === 0 && performance.now() - started >= 4) { await tick(); check?.(); if (onYield) await onYield(); started = performance.now(); }
  }
  if ((hash >>> 0) !== view.getUint32(8, true)) throw new Error('checksum inválido');
  let pos = 12;
  const decoder = new TextDecoder('utf-8');
  while (pos < bytes.length) {
    if (pos + 5 > bytes.length) throw new Error('cache truncado');
    const kind = kinds[bytes[pos]];
    const size = view.getUint32(pos + 1, true); pos += 5;
    if (!kind || size > bytes.length - pos) throw new Error('página inválida');
    const page = bytes.subarray(pos, pos + size); pos += size;
    if (isPackedBlob(page) && !codec) throw new Error('codec indisponível');
    const json = decompress.sample(() => decoder.decode(isPackedBlob(page) ? codec!.unpack(page) : page));
    await deserialize.sample(() => push(kind, json));
    // Uma página pode envolver descompressão, cópia para wasm e desserialização.
    await tick();
    check?.();
    if (onYield) await onYield();
    started = performance.now();
  }
  decompress.flush('cache.bundle.decompress_decode');
  deserialize.flush('cache.bundle.deserialize');
}
