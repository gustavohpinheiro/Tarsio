// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { XtreamJsonBatchStream, xtreamJsonBatches } from '../src/core/xtream-batches';

describe('fatias JSON Xtream', () => {
  it('preserva objetos aninhados e strings escapadas', async () => {
    const rows = Array.from({ length: 503 }, (_, i) => ({ id: i, title: `a, ] \\" ${i}`, nested: { list: [1, 2] } }));
    const batches: unknown[][] = []; const ends: boolean[] = [];
    await xtreamJsonBatches(JSON.stringify(rows), async (s, last) => { batches.push(JSON.parse(s) as unknown[]); ends.push(last); }, async () => {});
    expect(batches.flat()).toEqual(rows); expect(batches.length).toBeGreaterThan(1); expect(ends.filter(Boolean)).toHaveLength(1); expect(ends[ends.length - 1]).toBe(true);
  });
  it.each(['[{},]', '[{}', '[{},,{}]', '[{}]x', '[{"bad":]', '{inválido'])('rejeita array inválido %s', async (s) => {
    await expect(xtreamJsonBatches(s, async part => { JSON.parse(part); }, async () => {})).rejects.toThrow();
  });
  it('processa pedaços Uint8Array arbitrários e UTF-8 cortado em fluxo', async () => {
    const rows = Array.from({ length: 240 }, (_, i) => ({ id: i, title: `Ação é ótima ${i} — "ok"` }));
    const bytes = new TextEncoder().encode(JSON.stringify(rows));
    const batches: unknown[][] = []; const ends: boolean[] = [];
    const stream = new XtreamJsonBatchStream(async (s, last) => { batches.push(JSON.parse(s) as unknown[]); ends.push(last); }, async () => {});
    for (let off = 0; off < bytes.length; off += 7) {
      await stream.push(bytes.subarray(off, off + 7));
    }
    await stream.finish();
    expect(batches.flat()).toEqual(rows);
    expect(ends[ends.length - 1]).toBe(true);
  });
  it.each(['{}', 'false', 'null', '[]'])('aceita resposta vazia %s', async (s) => {
    const batches: unknown[][] = [];
    const stream = new XtreamJsonBatchStream(async (part) => { batches.push(JSON.parse(part) as unknown[]); }, async () => {});
    await stream.push(new TextEncoder().encode(s));
    await stream.finish();
    expect(batches.flat()).toEqual([]);
  });
});
