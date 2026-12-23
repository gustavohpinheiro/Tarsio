// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { LiveScreen } from '../src/ui/screens/live';

it('a linha redesenhada continua marcada como a do canal em prévia', () => {
  const screen = Object.create(LiveScreen.prototype) as any;
  Object.assign(screen, { sub: 'epg_pick', zone: 'content', chView: { focusIndex: 2 } });
  expect(screen.channelRowClass(2)).toContain('current');
  expect(screen.channelRowClass(1)).not.toContain('current');
  screen.sub = 'channels';
  expect(screen.channelRowClass(2)).not.toContain('current');
  screen.zone = 'menu';
  expect(screen.channelRowClass(2)).toContain('current');
});

it('trocar de categoria só muda a marca, sem redesenhar a lista', () => {
  const marks: Record<number, boolean> = {};
  const cells = [0, 1].map((i) => ({ getAttribute: () => String(i), classList: { toggle: (_: string, on: boolean) => { marks[i] = on; } } }));
  const refreshVisible = vi.fn();
  const screen = Object.create(LiveScreen.prototype) as any;
  Object.assign(screen, { cats: [{ id: '', name: 'Todos' }, { id: 'n', name: 'News' }], catId: 'n', catTitle: {}, catView: { refreshVisible, el: { querySelectorAll: () => cells } } });
  screen.markCategory();
  expect(marks).toEqual({ 0: false, 1: true });
  expect(refreshVisible).not.toHaveBeenCalled();
});
