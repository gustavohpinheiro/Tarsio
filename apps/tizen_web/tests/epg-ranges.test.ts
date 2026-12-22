// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { Net } from '../src/core/net';

it('lê faixas limitadas e confirma a identidade do arquivo em cada pedido', async () => {
  const bytes = new Uint8Array(300_000).map((_, i) => i & 255);
  const seen: Record<string, string>[] = [];
  const net = new Net({ fetchImpl: async (_url, init) => {
    const headers = init?.headers ?? {}; seen.push(headers);
    const match = /^bytes=(\d+)-(\d+)$/.exec(headers.Range)!;
    const start = Number(match[1]); const end = Math.min(Number(match[2]), bytes.length - 1);
    const part = bytes.slice(start, end + 1);
    return { ok: true, status: 206, headers: { get: (name: string) => ({ 'content-range': `bytes ${start}-${end}/${bytes.length}`, 'content-length': String(part.length), etag: '"v1"' } as Record<string, string>)[name.toLowerCase()] ?? null },
      arrayBuffer: async () => part.buffer };
  } });
  const result: Uint8Array[] = [];
  expect(await net.fetchRanges('https://provider.invalid/xmltv', {}, chunk => { result.push(chunk); })).toBe(bytes.length);
  expect(result.map(x => x.length)).toEqual([131072, 131072, 37856]);
  expect(seen[1]['If-Range']).toBe('"v1"');
});

it('recusa servidor que ignora a faixa sem ler o corpo', async () => {
  const read = vi.fn(async () => new ArrayBuffer(1_000_000));
  const net = new Net({ fetchImpl: async () => ({ ok: true, status: 200, headers: { get: () => null }, arrayBuffer: read }) });
  await expect(net.fetchRanges('https://provider.invalid/xmltv', {}, () => {})).rejects.toThrow('faixas');
  expect(read).not.toHaveBeenCalled();
});
