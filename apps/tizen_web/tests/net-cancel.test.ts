// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { Net } from '../src/core/net';

it('propaga o cancelamento até a requisição de playlist', async () => {
  let observed = false;
  let started!: () => void;
  const ready = new Promise<void>(resolve => { started = resolve; });
  const net = new Net({ fetchImpl: async (_url, init) => new Promise((_resolve, reject) => {
    init?.signal?.addEventListener('abort', () => { observed = true; reject(new DOMException('Cancelado', 'AbortError')); }, { once: true });
    started();
  }) });
  const ctl = new AbortController();
  const pending = net.fetchStream('https://example.invalid/list', { signal: ctl.signal }, () => {});
  await ready;
  ctl.abort();
  await expect(pending).rejects.toMatchObject({ name:'AbortError' });
  expect(observed).toBe(true);
});