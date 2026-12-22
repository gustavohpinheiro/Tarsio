// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Métodos que a casca chama de forma opcional (`raw().metodo?.()`) precisam existir no binding real:
 * se faltarem, o código sai sem aviso e o recurso some na TV. Requer `npm run wasm:node`.
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

describe.skipIf(!available)('binding wasm', () => {
  it('exporta a inferência de origem dos guias derivados', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Record<string, unknown> };
    const e = new Engine();
    expect(typeof e.epg_infer_origins).toBe('function');
  });
});
