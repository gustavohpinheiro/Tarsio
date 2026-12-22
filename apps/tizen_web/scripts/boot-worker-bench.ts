// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Benchmark isolado: não integra a API síncrona usada pelas telas. */
import init, { Engine, Packer, Unpacker, blob_unpack } from '../src/wasm-legacy/iptv_wasm.js';
import wasmUrl from '../src/wasm-legacy/iptv_wasm_bg.wasm?url';
import { IdbBlobStore } from '../src/core/storage';
import { PackedBlobStore } from '../src/core/blobs';
import { readParsedBundle } from '../src/core/parsed-bundle';

self.onmessage = async () => {
  const start = performance.now();
  try {
    await init({ module_or_path: await (await fetch(wasmUrl)).arrayBuffer() });
    const codec = { packer: (level: number) => new Packer(level), unpack: blob_unpack, unpacker: (b: Uint8Array) => new Unpacker(b) };
    const store = new PackedBlobStore(new IdbBlobStore()); store.setCodec(codec);
    const data = await store.get('parsed:bench:manifest');
    if (!data) throw new Error('manifesto ausente');
    const manifest = JSON.parse(new TextDecoder().decode(data)) as { version: number; parts: {key: string}[] };
    if (![3, 4].includes(manifest.version) || manifest.parts.length !== 4) throw new Error('cache incompatível');
    const engine = new Engine(); engine.parsed_cache_begin('bench');
    for (const part of manifest.parts) {
      const bytes = await store.getStored(part.key);
      if (!bytes) throw new Error('parte ausente');
      await readParsedBundle(bytes, codec, (kind, page) => { engine.parsed_cache_push(kind, page); });
    }
    if (!engine.parsed_cache_index_begin()) throw new Error('núcleo ocupado');
    while (!engine.parsed_cache_index_step(256)) { /* worker próprio */ }
    engine.parsed_cache_commit_indexed();
    self.postMessage({ ms: performance.now() - start, counts: JSON.parse(engine.counts()) });
  } catch (error) { self.postMessage({ error: String(error) }); }
};

