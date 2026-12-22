// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Detecção de recursos de WebAssembly para escolher o build do núcleo:
 *  - `modern`: wasm do wasm-bindgen/Rust atuais (reference types, bulk memory, sign-ext,
 *    multivalue e conversões não-trapping; Chromium 96+, Tizen 6.5+);
 *  - `legacy`: wasm MVP (qualquer Chromium com WebAssembly, ~63+);
 *  - `none`: o navegador da TV não tem WebAssembly (Chromium < 57, Tizen < 5.0).
 */

export type WasmFlavor = 'modern' | 'legacy' | 'none';

const HEADER = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

/** Módulos mínimos, um por recurso pós-MVP que o build moderno usa. */
export const FEATURE_PROBES: Record<string, number[]> = {
  // (func (param i32) (result i32) local.get 0 i32.extend8_s)
  'sign-ext': [...HEADER, 0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01, 0x7f, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x07, 0x01, 0x05, 0x00, 0x20, 0x00, 0xc0, 0x0b],
  // (memory 1) (func i32.const 0 i32.const 0 i32.const 0 memory.copy)
  'bulk-memory': [...HEADER, 0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x05, 0x03, 0x01, 0x00, 0x01, 0x0a, 0x0e, 0x01, 0x0c, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0xfc, 0x0a, 0x00, 0x00, 0x0b],
  // (func (param externref))
  'reference-types': [...HEADER, 0x01, 0x05, 0x01, 0x60, 0x01, 0x6f, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b],
  // (func (result i32 i32) i32.const 0 i32.const 0)
  multivalue: [...HEADER, 0x01, 0x06, 0x01, 0x60, 0x00, 0x02, 0x7f, 0x7f, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x08, 0x01, 0x06, 0x00, 0x41, 0x00, 0x41, 0x00, 0x0b],
  // (func (param f32) (result i32) local.get 0 i32.trunc_sat_f32_s)
  'nontrapping-fptoint': [...HEADER, 0x01, 0x06, 0x01, 0x60, 0x01, 0x7d, 0x01, 0x7f, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x08, 0x01, 0x06, 0x00, 0x20, 0x00, 0xfc, 0x00, 0x0b],
};

interface WasmLike {
  validate(bytes: BufferSource): boolean;
}

function globalWasm(): WasmLike | null {
  return typeof WebAssembly === 'undefined' ? null : WebAssembly;
}

/** Recursos pós-MVP que o motor não suporta (vazio = suporta todos). */
export function missingWasmFeatures(w: WasmLike | null = globalWasm()): string[] {
  if (!w) return Object.keys(FEATURE_PROBES);
  return Object.entries(FEATURE_PROBES)
    .filter(([, bytes]) => {
      try {
        return !w.validate(new Uint8Array(bytes));
      } catch {
        return true;
      }
    })
    .map(([name]) => name);
}

export function detectWasmFlavor(w: WasmLike | null = globalWasm()): WasmFlavor {
  if (!w) return 'none';
  return missingWasmFeatures(w).length === 0 ? 'modern' : 'legacy';
}
