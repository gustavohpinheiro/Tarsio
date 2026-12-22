// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { displayCategoryNames, softCase } from '../src/ui/catnames';

describe('nomes de categoria', () => {
  it('tira o prefixo repetido e suaviza maiúsculas', () => {
    const out = displayCategoryNames(['FILMES | DRAMA E ROMANCE', 'FILMES | AÇÃO', 'FILMES | 4K', 'FILMES | NACIONAIS', 'LANÇAMENTOS']);
    expect(out).toEqual(['Drama e Romance', 'Ação', '4K', 'Nacionais', 'Lançamentos']);
  });
  it('não mexe em prefixo raro nem em nomes com minúsculas', () => {
    expect(displayCategoryNames(['Esportes: Futebol', 'Notícias', 'Filmes HD'])).toEqual(['Esportes: Futebol', 'Notícias', 'Filmes HD']);
  });
  it('mantém siglas', () => {
    expect(softCase('CANAIS MMA E TVX 24H')).toBe('Canais MMA e TVX 24H');
  });
});
