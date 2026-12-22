// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { verticalNeighbor } from '../src/ui/spatial';

describe('navegação espacial em linhas', () => {
  const rects = [{left: 0, right: 100, top: 0}, {left: 110, right: 210, top: 0}, {left: 0, right: 80, top: 50}, {left: 90, right: 150, top: 50}, {left: 160, right: 230, top: 50}, {left: 80, right: 140, top: 100}];
  it('escolhe a linha adjacente e o centro mais próximo', () => {
    expect(verticalNeighbor(rects, 1, 'down')).toBe(4);
    expect(verticalNeighbor(rects, 3, 'up')).toBe(1);
    expect(verticalNeighbor(rects, 3, 'down')).toBe(5);
    expect(verticalNeighbor(rects, 0, 'up')).toBe(-1);
  });
});
