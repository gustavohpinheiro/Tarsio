// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import type { Core } from '../src/core/engine';
import type { ResumeEntry } from '../src/core/resume';
import { resolveContinueItem } from '../src/ui/cards';

const series = { id: 'm3u-abc', kind: 'series', name: 'Caminandes' };
const core = { item: (id: string) => (id === series.id ? series : null) } as unknown as Core;

describe('continuar assistindo', () => {
  it('acha a série de um episódio cujo id não é `ep:` e que guardou o id da série no nome', () => {
    const entry = { id: 'e1', kind: 'episode', name: 'Piloto', series: series.id } as ResumeEntry;
    expect(resolveContinueItem(core, entry)?.name).toBe('Caminandes');
  });
});
