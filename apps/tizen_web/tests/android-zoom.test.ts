// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { coverRect } from '../src/player/android';

it('o zoom cobre o retângulo sem distorcer: a superfície passa dele e fica centrada', () => {
  // 4:3 numa tela 16:9: mesma largura, sobra em cima e embaixo
  expect(coverRect({ x: 0, y: 0, w: 1600, h: 900 }, 4 / 3)).toEqual({ x: 0, y: -150, w: 1600, h: 1200 });
  // 16:9 numa caixa 4:3: mesma altura, sobra dos lados
  expect(coverRect({ x: 100, y: 50, w: 400, h: 300 }, 16 / 9)).toEqual({ x: expect.closeTo(33.333, 2), y: 50, w: expect.closeTo(533.333, 2), h: 300 });
  expect(coverRect({ x: 0, y: 0, w: 160, h: 90 }, 0)).toEqual({ x: 0, y: 0, w: 160, h: 90 });
});
