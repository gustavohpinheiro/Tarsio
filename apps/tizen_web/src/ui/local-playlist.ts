// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { isDesktopUi, shellCall } from './desktopmode';

export function nativePlaylistPicker(): (() => void) | undefined {
  if (isDesktopUi()) return () => { shellCall('openPlaylist'); };
  const bridge = typeof window === 'undefined' ? undefined : (window as Window & {
    TarsioPlaylist?: { open(): void };
  }).TarsioPlaylist;
  if (typeof bridge?.open === 'function') return () => bridge.open();
}
