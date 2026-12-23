// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { entryRow } from '../src/ui/screens/settings';

it('entra na primeira linha acionável, ou na preferida (cadastro pelo celular na Conta)', () => {
  const run = () => {};
  expect(entryRow([{ label: 'Desconectado', note: true }, { label: 'Criar', run }])).toBe(1);
  expect(entryRow([{ label: 'Desconectado', note: true }, { label: 'Criar', run }, { label: 'Celular', run, first: true }])).toBe(2);
  expect(entryRow([])).toBe(0);
});
