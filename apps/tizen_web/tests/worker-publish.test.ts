// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { postPrepared } from '../src/core/worker-publish';

it('transfere buffers e tolera erro de postMessage para usar o manifesto', () => {
  const buffer = new ArrayBuffer(8);
  const prepared = { generation: 'g', manifest: '{}', buffers: { key: buffer } };
  const postMessage = vi.fn();
  expect(postPrepared({ postMessage }, prepared)).toBe(true);
  expect(postMessage).toHaveBeenCalledWith({ type: 'catalog_prepared', prepared }, [buffer]);
  postMessage.mockImplementation(() => { throw new Error('indisponível'); });
  expect(postPrepared({ postMessage }, prepared)).toBe(false);
});
