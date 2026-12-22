// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Blobs compactos no IndexedDB. Playlists de ~80 MB comprimem ~12x (gzip nível 1 no núcleo Rust),
 * o que poupa a cota de armazenamento da TV e acelera a leitura do disco lento; o custo de
 * descomprimir fica abaixo do de ler os bytes brutos.
 *
 * Formato (o mesmo de `crates/iptv_wasm/src/blob.rs`): `T N Z <codec>` + carga, com codec 1 =
 * gzip e 0 = guardado como veio (entrada que já era gzip, p.ex. XMLTV `.gz`). Blobs antigos, sem o
 * cabeçalho, continuam legíveis e são regravados no formato novo no próximo salvamento.
 */

import type { BlobStore } from './storage';

/** Compressor em fluxo do núcleo (`Packer` do wasm). */
export interface PackerApi {
  push(chunk: Uint8Array): Uint8Array;
  finish(): Uint8Array;
  free?(): void;
}

/** Funções de compressão do núcleo wasm. */
export interface BlobCodec {
  packer(level: number): PackerApi;
  /** Descomprime um blob inteiro (formato novo ou antigo). */
  unpack(bytes: Uint8Array): Uint8Array;
  unpacker?(bytes: Uint8Array): { next(limit: number): Uint8Array; free?(): void };
}

/** Nível 1: ~6,5 MB para 82 MB, 0,2 s no PC; o nível 6 só ganha ~10% e custa 5x em ARM lento. */
export const PACK_LEVEL = 1;
/** Pedaço entregue ao compressor/parser de cada vez (limita o pico no wasm). */
export const STEP = 1 << 16;
/** Orçamento de CPU por fatia antes de ceder a vez ao navegador. */
const YIELD_MS = 8;

/** O blob tem o cabeçalho `TNZ` + codec 0/1? */
export function isPackedBlob(b: Uint8Array): boolean {
  return b.length >= 4 && b[0] === 0x54 && b[1] === 0x4e && b[2] === 0x5a && b[3] <= 1;
}

let yieldChannel: MessageChannel | null = null;
const yieldQueue: (() => void)[] = [];
export function tick(): Promise<void> {
  return new Promise((resolve) => {
    if (typeof MessageChannel === 'undefined') { setTimeout(resolve, 0); return; }
    if (!yieldChannel) {
      yieldChannel = new MessageChannel();
      yieldChannel.port1.onmessage = () => {
        yieldQueue.shift()?.();
        if (!yieldQueue.length && yieldChannel) {
          (yieldChannel.port1 as MessagePort & { unref?: () => void }).unref?.();
          (yieldChannel.port2 as MessagePort & { unref?: () => void }).unref?.();
        }
      };
    }
    yieldQueue.push(resolve);
    (yieldChannel.port1 as MessagePort & { ref?: () => void }).ref?.();
    (yieldChannel.port2 as MessagePort & { ref?: () => void }).ref?.();
    yieldChannel.port2.postMessage(0);
  });
}

export function concat(parts: Uint8Array[]): Uint8Array {
  let n = 0;
  for (const p of parts) n += p.length;
  const out = new Uint8Array(n);
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.length;
  }
  return out;
}

/** Copia buffers grandes em blocos pequenos, liberando a interface entre fatias. */
export async function concatAsync(parts: Uint8Array[]): Promise<Uint8Array> {
  let n = 0;
  for (const part of parts) n += part.length;
  const out = new Uint8Array(n);
  let off = 0, started = performance.now();
  for (const part of parts) {
    for (let p = 0; p < part.length; p += STEP) {
      const slice = part.subarray(p, p + STEP);
      out.set(slice, off); off += slice.length;
      if (performance.now() - started >= YIELD_MS) { await tick(); started = performance.now(); }
    }
  }
  return out;
}

/** Empacotador incremental (uso no download: cada pedaço recebido da rede entra aqui). */
export class StreamPacker {
  private parts: Uint8Array[] = [];
  private fed = 0;
  private pk: PackerApi;

  constructor(codec: BlobCodec) {
    this.pk = codec.packer(PACK_LEVEL);
  }

  push(chunk: Uint8Array): void {
    this.fed += chunk.length;
    const out = this.pk.push(chunk);
    if (out.length) this.parts.push(out);
  }

  /** Bytes brutos já entregues. */
  get bytesIn(): number {
    return this.fed;
  }

  finish(): Uint8Array {
    const out = this.pk.finish();
    if (out.length) this.parts.push(out);
    this.pk.free?.();
    const all = concat(this.parts);
    this.parts = [];
    return all;
  }

  async finishAsync(): Promise<Uint8Array> {
    const out = this.pk.finish();
    if (out.length) this.parts.push(out);
    this.pk.free?.();
    const parts = this.parts;
    this.parts = [];
    return concatAsync(parts);
  }

  /** Descarta o que foi acumulado (erro no meio do download). */
  abort(): void {
    this.parts = [];
    this.pk.free?.();
  }
}

/** Empacota um buffer inteiro em pedaços, cedendo a vez ao navegador de tempos em tempos. */
export async function packBytes(codec: BlobCodec, bytes: Uint8Array): Promise<Uint8Array> {
  const sp = new StreamPacker(codec);
  let started = performance.now();
  try {
    for (let o = 0; o < bytes.length; o += STEP) {
      const n = Math.min(STEP, bytes.length - o);
      sp.push(bytes.subarray(o, o + n));
      if (o + n < bytes.length && performance.now() - started >= YIELD_MS) {
        await tick();
        started = performance.now();
      }
    }
  } catch (e) {
    sp.abort();
    throw e;
  }
  return sp.finishAsync();
}

/**
 * `BlobStore` que grava comprimido e lê descomprimido. `getStored`/`putStored` dão acesso aos
 * bytes como estão no disco (a playlist é descomprimida em fluxo pelo núcleo, sem montar o texto
 * inteiro no JavaScript).
 */
export class PackedBlobStore implements BlobStore {
  private codec: BlobCodec | null = null;

  constructor(private readonly inner: BlobStore) {}

  /** Liga a compressão (depois que o núcleo wasm carregou). Sem codec, grava e lê bytes puros. */
  setCodec(c: BlobCodec | null): void {
    this.codec = c;
  }

  get hasCodec(): boolean {
    return this.codec !== null;
  }

  async put(key: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void> {
    if (!this.codec || isPackedBlob(bytes)) return this.inner.put(key, bytes, signal);
    await this.inner.put(key, await packBytes(this.codec, bytes), signal);
  }

  async get(key: string, onProgress?: (done: number, total: number) => void): Promise<Uint8Array | null> {
    const b = await this.inner.get(key, onProgress);
    if (!b) return null;
    if (!isPackedBlob(b)) return b; // blob antigo, sem compressão
    if (!this.codec) return null;
    if (!this.codec.unpacker) return this.codec.unpack(b);
    const unpacker = this.codec.unpacker(b);
    const parts: Uint8Array[] = [];
    let started = performance.now();
    try {
      for (;;) {
        const part = unpacker.next(STEP);
        if (!part.length) break;
        parts.push(part);
        if (performance.now() - started >= YIELD_MS) { await tick(); started = performance.now(); }
      }
      return await concatAsync(parts);
    } finally { unpacker.free?.(); }
  }

  /** Bytes como gravados (comprimidos ou, em blobs antigos, puros). */
  getStored(key: string): Promise<Uint8Array | null> {
    return this.inner.get(key);
  }

  putStored(key: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void> {
    return this.inner.put(key, bytes, signal);
  }

  delete(key: string): Promise<void> {
    return this.inner.delete(key);
  }

  listKeys(prefix: string): Promise<string[]> {
    return this.inner.listKeys ? this.inner.listKeys(prefix) : Promise.resolve([]);
  }
}

/** O armazenamento sabe ler/gravar bytes crus do disco? */
export function isPackedStore(b: BlobStore): b is PackedBlobStore {
  return typeof (b as PackedBlobStore).getStored === 'function';
}
