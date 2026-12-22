// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { SourceFingerprint } from '../src/core/source-fingerprint';

describe('resumo incremental da fonte', () => {
  it('independe dos limites dos blocos e muda com o conteúdo', () => {
    const b = new TextEncoder().encode('playlist sintética');
    const one = new SourceFingerprint(); one.push(b);
    const split = new SourceFingerprint(); split.push(b.subarray(0, 4)); split.push(b.subarray(4));
    expect(split.value()).toBe(one.value());
    const different = new SourceFingerprint(); different.push(new TextEncoder().encode('playlist sintéticb'));
    expect(different.value()).not.toBe(one.value());
  });
});
