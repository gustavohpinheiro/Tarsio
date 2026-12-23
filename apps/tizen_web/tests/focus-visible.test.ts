// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { FavoritesScreen } from '../src/ui/screens/favorites';
import { RecordingsScreen } from '../src/ui/screens/recordings';

const node = () => {
  const classes = new Set<string>();
  return { classes, style: {} as Record<string, string>, textContent: '', classList: { toggle: (name: string, on: boolean) => { if (on) classes.add(name); else classes.delete(name); } } };
};

function favorites(folder: string) {
  const screen = Object.create(FavoritesScreen.prototype) as any;
  const organize = vi.fn();
  Object.assign(screen, {
    zone: 'content', folder, favs: [], selecting: false, selected: new Set(), organize, organizeBtn: node(), empty: node(), hint: node(),
    grid: { focusIndex: -1, el: node(), setData() {}, setFocus() {}, setActive() {} }, paintMenu() {},
    content: { querySelector: () => node() },
    ctx: { snap: () => ({ counts: {} }), stateRevision: () => 0, isLight: () => false, core: { favorites: () => [], raw: { favorite_folder_items: () => '[]' } } },
  });
  screen.build();
  return { screen, organize };
}

describe('foco sempre no que se vê', () => {
  it('sem favoritos o foco vai ao menu e OK não abre o organizar escondido', () => {
    const { screen, organize } = favorites('');
    expect(screen.zone).toBe('menu');
    screen.zone = 'content';
    screen.hasFocusTarget = () => true;
    screen.onKey('ok');
    expect(organize).not.toHaveBeenCalled();
  });

  it('em pasta vazia o botão visível fica com o foco e OK o abre', () => {
    const { screen, organize } = favorites('f1');
    expect(screen.zone).toBe('content');
    expect(screen.organizeBtn.classes.has('focus')).toBe(true);
    screen.onKey('ok');
    expect(organize).toHaveBeenCalled();
  });

  it('gravando sem nenhuma concluída, o foco fica em Parar e OK para', () => {
    const stopRecording = vi.fn(async () => {});
    const screen = Object.create(RecordingsScreen.prototype) as any;
    const activeStopBtn = node();
    Object.assign(screen, {
      zone: 'content', entries: [], focusActiveBanner: false, off: false, paintMenu() {},
      activeBanner: node(), activeText: node(), activeStopBtn, offBtn: node(), offEl: node(), emptyEl: node(), hintEl: node(), summaryEl: node(),
      view: { focusIndex: -1, el: node(), setData() {}, setFocus() {}, setActive() {} },
      ctx: { recorder: { isChildProfile: () => false, isRecordingEnabled: () => true, list: () => [], stopRecording,
        activeState: () => ({ channelName: 'C', durationSecs: 1, sizeBytes: 1 }), storageSummary: async () => ({ used_bytes: 0, limit_mb: 0, free_bytes: 0 }) } },
    });
    screen.build();
    expect(activeStopBtn.classes.has('focus')).toBe(true);
    screen.onKey('ok');
    expect(stopRecording).toHaveBeenCalledWith('stopped');
  });
});
