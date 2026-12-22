// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { hasLegacyCore } from '../scripts/package-tizen.mjs';

describe('núcleo legado no pacote do Tizen', () => {
  let root: string;
  const put = (rel: string, data: string) => {
    mkdirSync(join(root, rel, '..'), { recursive: true });
    writeFileSync(join(root, rel), data);
  };
  beforeEach(() => {
    root = mkdtempSync(join(tmpdir(), 'tarsio-legacy-'));
    put('dist/assets/iptv_wasm_bg-A.wasm', 'moderno');
  });
  afterEach(() => rmSync(root, { recursive: true, force: true }));

  it('recusa sem o núcleo legado gerado', () => {
    expect(hasLegacyCore(root, join(root, 'dist'))).toBe(false);
  });

  it('recusa quando o dist é anterior ao núcleo legado', () => {
    put('src/wasm-legacy/iptv_wasm_bg.wasm', 'legado');
    expect(hasLegacyCore(root, join(root, 'dist'))).toBe(false);
  });

  it('aceita quando o dist contém o núcleo legado atual', () => {
    put('src/wasm-legacy/iptv_wasm_bg.wasm', 'legado');
    put('dist/assets/iptv_wasm_bg-B.wasm', 'legado');
    expect(hasLegacyCore(root, join(root, 'dist'))).toBe(true);
  });
});
