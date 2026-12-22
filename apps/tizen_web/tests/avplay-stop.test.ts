// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AvPlayAdapter, type AvPlayApi } from '../src/player/avplay';

const videoCore = { video_layout: () => '{}', video_resolution: () => '' } as never;

function aberto() {
  const api = {
    open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setListener: vi.fn(), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(),
    setBufferingParam: vi.fn(), prepareAsync: (ok: () => void) => { setTimeout(ok, 0); }, getTotalTrackInfo: () => [],
  } as unknown as AvPlayApi;
  return { api, adapter: new AvPlayAdapter(api, videoCore) };
}

describe('parada do AVPlay', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('parada comum é adiada; parada por mudança de acesso é imediata', async () => {
    const a = aberto();
    let opened = a.adapter.open('http://x/v', { live: false, bufferMs: 1000 });
    await vi.advanceTimersToNextTimerAsync();
    await opened;
    a.adapter.stop();
    expect(a.api.stop).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(400);
    expect(a.api.stop).toHaveBeenCalledTimes(1);

    const b = aberto();
    opened = b.adapter.open('http://x/v', { live: false, bufferMs: 1000 });
    await vi.advanceTimersToNextTimerAsync();
    await opened;
    b.adapter.stop(true);
    expect(b.api.stop).toHaveBeenCalledTimes(1);
    expect(b.api.close).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(400);
    expect(b.api.stop).toHaveBeenCalledTimes(1);
  });
});
