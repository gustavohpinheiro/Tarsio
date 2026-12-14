import { describe, expect, it, vi } from 'vitest';
import { ParsedBundleWriter, readParsedBundle } from '../src/core/parsed-bundle';

describe('cache agrupado', () => {
  it('verifica versão, tamanho e checksum antes de entregar páginas', async () => {
    const writer = new ParsedBundleWriter(null);
    await writer.push('vod', new TextEncoder().encode('{"rows":[1]}'));
    await writer.push('metadata', new TextEncoder().encode('{"cats":[]}'));
    const bytes = await writer.finish();
    const seen: string[] = [];
    await readParsedBundle(bytes, null, (kind, page) => seen.push(kind + page));
    expect(seen).toEqual(['vod{"rows":[1]}', 'metadata{"cats":[]}']);
    for (const change of [(b: Uint8Array) => { b[0] ^= 1; }, (b: Uint8Array) => { b[4] ^= 1; }, (b: Uint8Array) => { b[b.length - 1] ^= 1; }]) {
      const bad = bytes.slice(); change(bad); const push = vi.fn();
      await expect(readParsedBundle(bad, null, push)).rejects.toThrow();
      expect(push).not.toHaveBeenCalled();
    }
  });

  it('agrupa buffers sem alterar o formato ou perder quadros nas fronteiras', async () => {
    const normal = new ParsedBundleWriter(null);
    const compact = new ParsedBundleWriter(null, true);
    const encoder = new TextEncoder();
    for (let i = 0; i < 1000; i++) {
      const page = encoder.encode(JSON.stringify({ rows: [i, 'x'.repeat(i % 301)] }));
      await normal.push('vod', page);
      await compact.push('vod', page);
    }
    expect(await compact.finish()).toEqual(await normal.finish());
  });
});

