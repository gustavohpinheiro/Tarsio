// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, expect, it } from 'vitest';
import { fmtBytes } from '../src/core/recorder';
import { setLang } from '../src/ui/strings';

afterEach(() => setLang('pt-BR'));

it('usa o separador decimal do idioma nos tamanhos', () => {
  setLang('pt-BR');
  expect(fmtBytes(2 * 1024 ** 3)).toBe('2,00 GB');
  setLang('en');
  expect(fmtBytes(1536)).toBe('1.5 KB');
});
