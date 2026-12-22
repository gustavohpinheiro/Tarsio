// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { hasAvPlay } from '../core/platform';
import type { PlayerAdapter, VideoRules } from './adapter';
import { AndroidPlayerAdapter, androidBridge } from './android';
import { AvPlayAdapter, type AvPlayApi } from './avplay';
import { Html5Adapter } from './html5';

/** AVPlay quando a TV oferece `webapis.avplay`; ExoPlayer nativo no casco Android; senão <video> com hls.js/mpegts.js. */
export function createPlayer(core: VideoRules): PlayerAdapter {
  const native = androidBridge();
  if (native) return new AndroidPlayerAdapter(native, core);
  if (hasAvPlay()) {
    const api = (window as unknown as { webapis: { avplay: AvPlayApi } }).webapis.avplay;
    return new AvPlayAdapter(api, core);
  }
  return new Html5Adapter(core);
}

export * from './adapter';
