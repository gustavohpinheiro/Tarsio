// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Valida e descomprime páginas do cache sem bloquear a interface. */
import { loadCore } from './wasm';
import { isPackedBlob } from './blobs';
import type { BlobCodec } from './blobs';
import { parsedBundleKinds as kinds } from './parsed-bundle-kinds';

let codec: BlobCodec | null = null;
let bytes: Uint8Array | null = null;
let view: DataView | null = null;
let pos = 0;
const decoder = new TextDecoder('utf-8');
self.onmessage = async (event: MessageEvent<{ id: number; method: string; legacy?: boolean; bytes?: ArrayBuffer; limit?: number }>) => {
  const { id, method } = event.data;
  try {
    if (method === 'initialize') {
      codec = (await loadCore(event.data.legacy === true)).codec ?? null;
      self.postMessage({ id, value: true });
    } else if (method === 'begin' && event.data.bytes) {
      bytes = new Uint8Array(event.data.bytes);
      view = new DataView(bytes.buffer);
      if (bytes.length < 12 || view.getUint32(0, true) !== 0x31424354 || view.getUint32(4, true) !== bytes.length) throw new Error('cache inválido');
      let hash = 2166136261;
      for (let i = 12; i < bytes.length; i++) hash = Math.imul(hash ^ bytes[i], 16777619);
      if ((hash >>> 0) !== view.getUint32(8, true)) throw new Error('checksum inválido');
      pos = 12;
      self.postMessage({ id, value: true });
    } else if (method === 'next' && bytes && view) {
      const pages: { kind: string; json: string }[] = [];
      const limit = Math.max(1, Math.min(16, event.data.limit ?? 4));
      while (pos < bytes.length && pages.length < limit) {
        if (pos + 5 > bytes.length) throw new Error('cache truncado');
        const kind = kinds[bytes[pos]], size = view.getUint32(pos + 1, true);
        pos += 5;
        if (!kind || size > bytes.length - pos) throw new Error('página inválida');
        const page = bytes.subarray(pos, pos + size); pos += size;
        if (isPackedBlob(page) && !codec) throw new Error('codec indisponível');
        pages.push({ kind, json: decoder.decode(isPackedBlob(page) ? codec!.unpack(page) : page) });
      }
      const done = pos >= bytes.length;
      if (done) { bytes = null; view = null; pos = 0; }
      self.postMessage({ id, value: { pages, done } });
    } else throw new Error('operação inválida');
  } catch (error) {
    self.postMessage({ id, error: error instanceof Error ? error.message : 'cache inválido' });
  }
};
