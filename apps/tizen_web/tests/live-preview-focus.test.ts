// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { LiveScreen } from '../src/ui/screens/live';

it('mantém a prévia ativa ou agendada ao focar a programação', () => {
  vi.useFakeTimers();
  try {
    const preview = vi.fn(), stopPreview = vi.fn();
    const screen = Object.create(LiveScreen.prototype) as any;
    Object.assign(screen, {
      sub: 'channels', zone: 'content',
      ctx: { snap: () => ({ settings: { preview: true } }), playback: { preview, stopPreview } },
      focused: () => ({ id: 'a' }), paintPreview: () => {}, paintFocus: () => {},
      previewBox: { getBoundingClientRect: () => ({ left: 100, top: 50, width: 300, height: 200 }) },
    });
    screen.schedulePreview();
    screen.setSub('epg_pick');
    expect(stopPreview).not.toHaveBeenCalled();
    vi.advanceTimersByTime(350);
    expect(preview).toHaveBeenCalledWith('a', { x: 100, y: 50, w: 300, h: 200 });
    screen.setSub('cats');
    expect(stopPreview).toHaveBeenCalledOnce();
  } finally { vi.useRealTimers(); }
});
