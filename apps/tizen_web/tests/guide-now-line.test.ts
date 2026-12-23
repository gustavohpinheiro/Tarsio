// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';

vi.mock('../src/ui/dom', async (load) => ({
  ...(await load<object>()),
  h: () => ({ style: {} }),
  clear: () => {},
}));

import { GuideScreen } from '../src/ui/screens/guide';

it('a linha de agora fica no guia inteiro, não só no cabeçalho', () => {
  const head = vi.fn(), wrap = vi.fn(), remove = vi.fn();
  const screen = Object.create(GuideScreen.prototype) as any;
  Object.assign(screen, {
    head: { appendChild: head }, scheduleWrap: { appendChild: wrap }, nowLine: { style: {}, remove },
    winStart: 0, ctx: { nowSec: () => 1800 },
  });
  screen.drawHead();
  expect(wrap).toHaveBeenCalledWith(screen.nowLine);
  expect(head).not.toHaveBeenCalledWith(screen.nowLine);
  screen.winStart = 100000;
  screen.drawHead();
  expect(remove).toHaveBeenCalled();
});
