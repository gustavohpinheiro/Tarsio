import { describe, expect, it } from 'vitest';
import { xtreamJsonBatches } from '../src/core/xtream-batches';

describe('fatias JSON Xtream', () => {
  it('preserva objetos aninhados e strings escapadas', async () => {
    const rows = Array.from({ length: 503 }, (_, i) => ({ id: i, title: `a, ] \\" ${i}`, nested: { list: [1, 2] } }));
    const batches: unknown[][] = []; const ends: boolean[] = [];
    await xtreamJsonBatches(JSON.stringify(rows), async (s, last) => { batches.push(JSON.parse(s) as unknown[]); ends.push(last); }, async () => {});
    expect(batches.flat()).toEqual(rows); expect(batches.length).toBeGreaterThan(1); expect(ends.filter(Boolean)).toHaveLength(1); expect(ends[ends.length - 1]).toBe(true);
  });
  it.each(['[{},]', '[{}', '[{},,{}]', '[{}]x', '[{"bad":]'])('rejeita array inválido %s', async (s) => {
    await expect(xtreamJsonBatches(s, async part => { JSON.parse(part); }, async () => {})).rejects.toThrow();
  });
});
