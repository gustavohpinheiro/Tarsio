// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, expect, it, vi } from 'vitest';
import { canPickLocalFile } from '../src/ui/screens/settings';

afterEach(() => vi.unstubAllGlobals());

it('a lista M3U de arquivo só é oferecida onde há seletor de arquivo', () => {
  vi.stubGlobal('location', { origin: 'http://localhost:5173' });
  expect(canPickLocalFile()).toBe(true);
  vi.stubGlobal('location', { origin: 'https://appassets.androidplatform.net' });
  expect(canPickLocalFile()).toBe(false);
  vi.stubGlobal('location', { origin: 'null' });
  vi.stubGlobal('window', { tizen: {} });
  expect(canPickLocalFile()).toBe(false);
});
