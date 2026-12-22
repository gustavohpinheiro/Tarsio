// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { lightModeAfterMigration, shouldAutoLight } from '../src/core/perf';

const oldTv = { legacyWasm: true, userAgent: 'Mozilla/5.0 (SMART-TV; Tizen 5.5) Chrome/69.0' };
const modern = { legacyWasm: true, userAgent: 'Mozilla/5.0 (SMART-TV; Tizen 6.5) Chrome/85.0' };

describe('migração do Modo leve para a regra 5', () => {
  it('não liga por Tizen, Chromium ou WASM legado, inclusive com até 1 GB', () => {
    expect(shouldAutoLight(oldTv)).toBe(false);
    expect(lightModeAfterMigration(oldTv, false, undefined, false)).toBe(false);
    expect(lightModeAfterMigration({ ...oldTv, deviceMemory: 1 }, false, undefined, false)).toBe(false);
    expect(lightModeAfterMigration({ ...oldTv, deviceMemory: 0.5 }, false, undefined, false)).toBe(false);
    expect(lightModeAfterMigration({ ...oldTv, deviceMemory: 2 }, false, undefined, false)).toBe(false);
  });
  it('desliga uma vez o modo que a regra 3 poderia ter ativado e respeita memória baixa', () => {
    expect(lightModeAfterMigration(oldTv, true, 3, true)).toBe(false);
    expect(lightModeAfterMigration({ userAgent: 'Chrome/79.0' }, true, 3, true)).toBe(false);
    expect(lightModeAfterMigration({ ...oldTv, deviceMemory: 1 }, true, 3, true)).toBe(false);
    expect(lightModeAfterMigration(oldTv, true, 3, false)).toBe(false);
  });
  it('preserva escolha manual na regra 5 e onde a regra anterior não o ativava', () => {
    expect(lightModeAfterMigration(oldTv, true, 5, true)).toBe(true);
    expect(lightModeAfterMigration({ ...oldTv, deviceMemory: 1 }, true, 4, true)).toBe(false);
    expect(lightModeAfterMigration({ ...oldTv, deviceMemory: 1 }, true, 5, true)).toBe(true);
    expect(lightModeAfterMigration(oldTv, true, 4, false)).toBe(false);
    expect(lightModeAfterMigration(modern, true, 3, true)).toBe(true);
    expect(lightModeAfterMigration(oldTv, true, 2, true)).toBe(true);
  });
  it('migra os critérios de revisões ainda mais antigas sem mudar novamente', () => {
    expect(lightModeAfterMigration(modern, true, 1, true)).toBe(false);
    expect(lightModeAfterMigration({ userAgent: 'Tizen 4.0' }, true, 2, true)).toBe(false);
    expect(lightModeAfterMigration(modern, true, 4, true)).toBe(true);
  });
});
