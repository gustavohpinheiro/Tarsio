// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { searchCard } from '../src/ui/screens/search';
import { setLang } from '../src/ui/strings';

it('a legenda do resultado diz se é canal, filme ou série', () => {
  setLang('pt-BR');
  expect(searchCard({ id: 'a', kind: 'live', name: 'N' }, { id: 'a', name: 'N', sub: '' }).sub).toBe('Canal');
  expect(searchCard({ id: 'b', kind: 'vod', name: 'F' }, { id: 'b', name: 'F', sub: '2006' }).sub).toBe('Filme · 2006');
});
