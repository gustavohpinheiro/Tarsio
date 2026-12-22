// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';

afterEach(() => { vi.unstubAllGlobals(); vi.resetModules(); });

describe('tempos de diagnóstico', () => {
  it('não expõe o buffer fora do build de teste', async () => {
    const win: Record<string, unknown> = {};
    vi.stubGlobal('window', win);
    vi.stubGlobal('__TN_TEST__', null);
    const { recordTiming } = await import('../src/core/timings');
    recordTiming('update.prepare', 10);
    expect(win.__tnTimings).toBeUndefined();
  });

  it('limita o buffer e acumula somente métricas', async () => {
    const win: Record<string, unknown> = {};
    vi.stubGlobal('window', win);
    vi.stubGlobal('__TN_TEST__', { playlistUrl: '', playlistName: '', tmdbKey: '' });
    const { recordTiming, TimingSamples } = await import('../src/core/timings');
    for (let i = 0; i < 510; i++) recordTiming('etapa', i);
    const samples = new TimingSamples();
    samples.sample(() => undefined);
    samples.flush('update.push_parse');
    const entries = win.__tnTimings as Record<string, unknown>[];
    expect(entries).toHaveLength(500);
    expect(entries.at(-1)).toMatchObject({ stage: 'update.push_parse', count: 1 });
    expect(entries.every(entry => Object.keys(entry).every(key => ['stage', 'at', 'ms', 'count', 'maxMs'].includes(key)))).toBe(true);
  });
});
