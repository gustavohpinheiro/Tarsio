// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { PlayerScreen } from '../src/ui/screens/player';

it('mostra a dica de comandos só nas três primeiras vezes', () => {
  let prefs: { playerHintViews?: number } = {};
  const savePrefs = vi.fn((patch) => { prefs = { ...prefs, ...patch }; });
  const screen = Object.create(PlayerScreen.prototype) as any;
  screen.ctx = { prefs: () => prefs, savePrefs };
  expect([1, 2, 3, 4, 5].map(() => screen.countHintView())).toEqual([true, true, true, false, false]);
  expect(savePrefs).toHaveBeenCalledTimes(3);
});
