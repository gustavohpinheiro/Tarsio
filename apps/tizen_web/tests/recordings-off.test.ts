// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { RecordingsScreen } from '../src/ui/screens/recordings';

it('com a gravação desligada, OK leva à seção de gravação das Configurações', () => {
  const go = vi.fn();
  const screen = Object.create(RecordingsScreen.prototype) as any;
  Object.assign(screen, { off: true, entries: [], focusActiveBanner: false, ctx: { go, recorder: { activeState: () => null } } });
  expect(screen.contentKey('down')).toBe(false);
  expect(screen.contentKey('ok')).toBe(true);
  expect(go).toHaveBeenCalledWith('settings', 'recording');
  expect(screen.hasFocusTarget()).toBe(true);
});
