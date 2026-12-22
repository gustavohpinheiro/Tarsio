// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { stepEpisode } from '../src/core/resume';
import { estimateBufferPercent, PercentThrottle } from '../src/player/buffering';

const seasons = [
  { season: 2, episodes: [{ id: 'b1' }, { id: 'b2' }] },
  { season: 1, episodes: [{ id: 'a1' }, { id: 'a2' }] },
];

describe('CH+/CH− em série', () => {
  it('atravessa temporadas na ordem', () => {
    expect(stepEpisode(seasons, 'a2', 1).item?.id).toBe('b1');
    expect(stepEpisode(seasons, 'b1', -1).item?.id).toBe('a2');
    expect(stepEpisode(seasons, 'a1', 1).item?.id).toBe('a2');
  });
  it('bordas avisam em vez de trocar', () => {
    expect(stepEpisode(seasons, 'b2', 1)).toEqual({ item: null, edge: 'last' });
    expect(stepEpisode(seasons, 'a1', -1)).toEqual({ item: null, edge: 'first' });
  });
  it('episódio fora da lista', () => {
    expect(stepEpisode(seasons, 'x', 1)).toEqual({ item: null, edge: 'unknown' });
    expect(stepEpisode([], 'a1', 1).edge).toBe('unknown');
  });
  it('não pula episódio já assistido', () => {
    expect(stepEpisode(seasons, 'a1', 1).item?.id).toBe('a2');
  });
});

describe('porcentagem de carregamento', () => {
  it('estima pelo buffer contra o alvo, entre 0 e 100', () => {
    expect(estimateBufferPercent(1.5, 3)).toBe(50);
    expect(estimateBufferPercent(10, 3)).toBe(99);
    expect(estimateBufferPercent(-1, 3)).toBe(0);
    expect(estimateBufferPercent(1, 0)).toBe(0);
  });
  it('limita a frequência e zera sem informação', () => {
    const t = new PercentThrottle(500);
    expect(t.next(10, 0)).toBe(10);
    expect(t.next(20, 100)).toBe(10);
    expect(t.next(20, 600)).toBe(20);
    expect(t.next(20.4, 700)).toBe(20);
    expect(t.next(100, 800)).toBe(100);
    expect(t.next(null, 900)).toBeNull();
    expect(t.next(5, 901)).toBe(5);
  });
});
