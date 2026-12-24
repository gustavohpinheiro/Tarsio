// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it } from 'vitest';
import { setLang, storageName } from '../src/ui/strings';

afterEach(() => setLang('pt-BR'));

describe('nome da raiz de gravação', () => {
  it('segue o idioma da tela, não o rótulo do casco', () => {
    setLang('en');
    expect(storageName({ id: 'internal', label: 'Armazenamento interno' })).toBe('Internal storage');
    expect(storageName({ id: 'wgt-private', label: 'Armazenamento interno' })).toBe('Internal storage');
    expect(storageName({ id: 'external', label: 'Armazenamento compartilhado' })).toBe('Shared storage');
    expect(storageName({ id: 'usb_1', label: 'USB / Cartão (1)' })).toBe('USB / Card (1)');
  });
  it('mantém o rótulo de uma raiz que já é neutra', () => {
    expect(storageName({ id: 'usb:sda1', label: 'USB (sda1)' })).toBe('USB (sda1)');
  });
});
