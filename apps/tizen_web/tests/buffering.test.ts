// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AvPlayAdapter, type AvPlayApi } from '../src/player/avplay';
import { bufferPlan, modelFirstFrameSec, VOD_START_MAX_SEC } from '../src/player/buffering';

const videoCore = { video_layout: () => '{}', video_resolution: () => '' } as never;

function fakeApi(delayOf: (playSec: number) => number) {
  const params: Record<string, number> = {};
  let playSec = 0;
  const api = {
    open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setListener: vi.fn(), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(),
    setBufferingParam: (name: string, _unit: string, n: number) => { params[name] = n; if (name === 'PLAYER_BUFFER_FOR_PLAY') playSec = n; },
    prepareAsync: (ok: () => void) => { setTimeout(ok, delayOf(playSec)); },
    getTotalTrackInfo: () => [],
  } as unknown as AvPlayApi;
  return { api, params };
}

describe('buffer inicial: VOD x ao vivo', () => {
  it('plano: VOD começa com no máximo 3 s e retoma com o valor das configurações; ao vivo mantém o valor', () => {
    expect(bufferPlan(false, 10_000)).toEqual({ playSec: VOD_START_MAX_SEC, resumeSec: 10 });
    expect(bufferPlan(false, 2_000)).toEqual({ playSec: 2, resumeSec: 2 });
    expect(bufferPlan(true, 10_000)).toEqual({ playSec: 10, resumeSec: 10 });
    expect(bufferPlan(true, 100)).toEqual({ playSec: 1, resumeSec: 1 });
  });

  it('AVPlay recebe os dois valores por tipo de conteúdo', async () => {
    const vod = fakeApi(() => 0);
    vi.useFakeTimers();
    try {
      const a = new AvPlayAdapter(vod.api, videoCore);
      const opened = a.open('http://x/filme.mp4', { live: false, bufferMs: 8000 });
      await vi.advanceTimersByTimeAsync(1);
      await opened;
      expect(vod.params).toEqual({ PLAYER_BUFFER_FOR_PLAY: 3, PLAYER_BUFFER_FOR_RESUME: 8 });
      const live = fakeApi(() => 0);
      const b = new AvPlayAdapter(live.api, videoCore);
      const o2 = b.open('http://x/canal.ts', { live: true, bufferMs: 8000 });
      await vi.advanceTimersByTimeAsync(1);
      await o2;
      expect(live.params).toEqual({ PLAYER_BUFFER_FOR_PLAY: 8, PLAYER_BUFFER_FOR_RESUME: 8 });
    } finally { vi.useRealTimers(); }
  });
});

describe('medição simulada: tempo até o primeiro quadro', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  async function firstFrameMs(live: boolean, bufferMs: number, legacy: boolean): Promise<number> {
    // modelo: 0,4 s de conexão + buffer inicial a 6 Mbps de vídeo numa rede de 20 Mbps
    const model = (sec: number) => 1000 * modelFirstFrameSec({ connectSec: 0.4, bitrateMbps: 6, bandwidthMbps: 20, playSec: sec });
    const f = fakeApi(sec => model(sec));
    const a = new AvPlayAdapter(f.api, videoCore);
    if (legacy) {
      // comportamento anterior: mesmo valor para início e retomada em qualquer conteúdo
      const original = f.api.setBufferingParam.bind(f.api);
      f.api.setBufferingParam = (n: string, u: string, v: number) => original(n, u, n === 'PLAYER_BUFFER_FOR_PLAY' ? Math.max(1, Math.round(bufferMs / 1000)) : v);
    }
    const t0 = Date.now();
    const opened = a.open('http://x/v', { live, bufferMs });
    await vi.advanceTimersToNextTimerAsync();
    await opened;
    return Date.now() - t0;
  }

  it('VOD com buffer de 8 s: antes x depois; ao vivo não muda', async () => {
    const before = await firstFrameMs(false, 8000, true);
    const after = await firstFrameMs(false, 8000, false);
    const liveBefore = await firstFrameMs(true, 8000, true);
    const liveAfter = await firstFrameMs(true, 8000, false);
    console.log(`[medição primeiro quadro, modelo] VOD buffer 8 s: antes=${before.toFixed(0)}ms depois=${after.toFixed(0)}ms | ao vivo: antes=${liveBefore.toFixed(0)}ms depois=${liveAfter.toFixed(0)}ms`);
    expect(after).toBeLessThan(before);
    expect(liveAfter).toBe(liveBefore);
  });
});
