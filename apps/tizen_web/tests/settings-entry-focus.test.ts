// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { entryRow, SettingsScreen } from '../src/ui/screens/settings';

it('entra na primeira linha acionável, ou na preferida (cadastro pelo celular na Conta)', () => {
  const run = () => {};
  expect(entryRow([{ label: 'Desconectado', note: true }, { label: 'Criar', run }])).toBe(1);
  expect(entryRow([{ label: 'Desconectado', note: true }, { label: 'Criar', run }, { label: 'Celular', run, first: true }])).toBe(2);
  expect(entryRow([])).toBe(0);
});

it('o atalho para uma seção escondida no perfil não entra nela', () => {
  const at = (child: boolean, section?: string) => {
    const screen = Object.create(SettingsScreen.prototype) as any;
    screen.ctx = { recorder: { isChildProfile: () => child } };
    return screen.shortcutSection(section);
  };
  expect(at(false, 'recording')).toBeGreaterThan(0);
  expect(at(true, 'recording')).toBe(-1);
  expect(at(false, undefined)).toBe(-1);
});
