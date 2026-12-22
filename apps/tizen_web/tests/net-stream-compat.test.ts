// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { Net, type FetchLike } from '../src/core/net';

it('baixa em blocos quando Response.body não oferece streams', async () => {
  const data = new TextEncoder().encode('playlist sem ReadableStream');
  const fetchImpl: FetchLike = async () => ({ ok: true, status: 200, headers: { get: () => null }, body: null, arrayBuffer: async () => data.buffer.slice(0) as ArrayBuffer });
  const chunks: Uint8Array[] = [];
  const n = await new Net({ fetchImpl }).fetchStream('http://example.invalid/lista', {}, chunk => { chunks.push(chunk); });
  expect(n).toBe(data.length);
  expect(new TextDecoder().decode(chunks[0])).toBe('playlist sem ReadableStream');
});
