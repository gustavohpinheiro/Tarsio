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
export const STEP = 1 << 20;
/** Acima disto o empacotamento cede a vez ao navegador entre pedaços. */
const YIELD_AFTER = 4 << 20;

/** O blob tem o cabeçalho `TNZ` + codec 0/1? */
export function isPackedBlob(b: Uint8Array): boolean {
  return b.length >= 4 && b[0] === 0x54 && b[1] === 0x4e && b[2] === 0x5a && b[3] <= 1;
}

export function tick(): Promise<void> {
  return new Promise((r) => setTimeout(r, 0));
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

  /** Descarta o que foi acumulado (erro no meio do download). */
  abort(): void {
    this.parts = [];
    this.pk.free?.();
  }
}

/** Empacota um buffer inteiro em pedaços, cedendo a vez ao navegador de tempos em tempos. */
export async function packBytes(codec: BlobCodec, bytes: Uint8Array): Promise<Uint8Array> {
  const sp = new StreamPacker(codec);
  let since = 0;
  try {
    for (let o = 0; o < bytes.length; o += STEP) {
      const n = Math.min(STEP, bytes.length - o);
      sp.push(bytes.subarray(o, o + n));
      since += n;
      if (since >= YIELD_AFTER) {
        since = 0;
        await tick();
      }
    }
  } catch (e) {
    sp.abort();
    throw e;
  }
  return sp.finish();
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

  async put(key: string, bytes: Uint8Array): Promise<void> {
    if (!this.codec || isPackedBlob(bytes)) return this.inner.put(key, bytes);
    await this.inner.put(key, await packBytes(this.codec, bytes));
  }

  async get(key: string): Promise<Uint8Array | null> {
    const b = await this.inner.get(key);
    if (!b) return null;
    if (!isPackedBlob(b)) return b; // blob antigo, sem compressão
    if (!this.codec) return null;
    return this.codec.unpack(b);
  }

  /** Bytes como gravados (comprimidos ou, em blobs antigos, puros). */
  getStored(key: string): Promise<Uint8Array | null> {
    return this.inner.get(key);
  }

  putStored(key: string, bytes: Uint8Array): Promise<void> {
    return this.inner.put(key, bytes);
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
