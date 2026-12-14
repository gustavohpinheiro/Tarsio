import { hasAvPlay } from '../core/platform';
import type { PlayerAdapter, VideoRules } from './adapter';
import { AvPlayAdapter, type AvPlayApi } from './avplay';
import { Html5Adapter } from './html5';

/** AVPlay quando a TV oferece `webapis.avplay`; senão <video> com hls.js/mpegts.js. */
export function createPlayer(core: VideoRules): PlayerAdapter {
  if (hasAvPlay()) {
    const api = (window as unknown as { webapis: { avplay: AvPlayApi } }).webapis.avplay;
    return new AvPlayAdapter(api, core);
  }
  return new Html5Adapter(core);
}

export * from './adapter';
