// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { DropGuard, OVERLAY_VIDEO_FILTERS, isVideoFilter } from '../src/core/video-filter';
import { AndroidPlayerAdapter, type NativeBridge, type NativePlayerEvent } from '../src/player/android';
import { Html5Adapter } from '../src/player/html5';
import type { PlayerAdapter, VideoRules } from '../src/player/adapter';
import { PlaybackController, type PlaybackDeps } from '../src/ui/playback';

const rules = {} as VideoRules;

afterEach(() => vi.unstubAllGlobals());

describe('filtro de imagem', () => {
  it('desliga só quando os quadros perdidos sobem depois do aquecimento', () => {
    const guard = new DropGuard();
    expect(guard.check(0, 0)).toBe(false);
    expect(guard.check(200, 4000)).toBe(false);
    expect(guard.check(200, 5000)).toBe(false);
    expect(guard.check(230, 9000)).toBe(false);
    expect(guard.check(249, 12_000)).toBe(true);
    guard.reset();
    expect(guard.check(1000, 0)).toBe(false);
    expect(guard.check(1000, 5000)).toBe(false);
    // poucos quadros por janela não contam, mesmo acumulando
    for (let t = 1; t < 20; t++) expect(guard.check(1000 + t * 10, 5000 + t * 6000)).toBe(false);
  });

  it('navegador usa o filter do CSS e nada em Normal', () => {
    const video = { style: { filter: '' } };
    const adapter = new Html5Adapter(rules);
    (adapter as unknown as { video: unknown }).video = video;
    expect(adapter.setVideoFilter('bw')).toBe(false);
    expect(video.style.filter).toBe('grayscale(1)');
    adapter.setVideoFilter('normal');
    expect(video.style.filter).toBe('');
    expect(OVERLAY_VIDEO_FILTERS).toEqual(['normal', 'warm', 'dim']);
    expect(isVideoFilter('neon')).toBe(false);
  });

  it('Android só monta o processamento com filtro e reabre para ligar ou desligar', async () => {
    const calls: string[] = [];
    const host: { onPlayer?: (e: NativePlayerEvent) => void } = {};
    vi.stubGlobal('window', { __tnNative: host, innerWidth: 1920 });
    const bridge = {
      playerOpen: (generation: number, _url: string, opts: string) => { calls.push('open ' + (JSON.parse(opts).filter ?? '-')); queueMicrotask(() => host.onPlayer!({ t: 'ready', g: generation })); },
      playerStop: () => {}, playerRect: () => {}, playerFilter: (f: string) => calls.push('filter ' + f),
    } as unknown as NativeBridge;
    const adapter = new AndroidPlayerAdapter(bridge, { video_layout: () => JSON.stringify({ rect: { x: 0, y: 0, w: 1, h: 1 } }) } as unknown as VideoRules);
    const open = () => adapter.open('http://example.invalid/a.ts', { live: true, bufferMs: 1000 });
    await open();
    expect(adapter.setVideoFilter('sepia')).toBe(true);
    await open();
    expect(adapter.setVideoFilter('dim')).toBe(false);
    expect(adapter.setVideoFilter('normal')).toBe(true);
    expect(adapter.setVideoFilter('normal', true)).toBe(false);
    expect(calls).toEqual(['open -', 'open sepia', 'filter dim', 'filter normal']);
  });

  it('não reabre o fluxo durante a gravação e desliga sozinho avisando', () => {
    const events: Record<string, (value?: unknown) => void> = {};
    const applied: [string, boolean | undefined][] = [];
    const adapter = { name: 'android', on: (name: string, cb: () => void) => { events[name] = cb; }, setAspect: () => {}, position: () => 0,
      videoFilters: () => ['normal', 'dim'], setVideoFilter: (f: string, keep?: boolean) => { applied.push([f, keep]); return f !== 'normal'; } } as unknown as PlayerAdapter;
    let saved: 'normal' | 'dim' = 'normal';
    let recording = true;
    const failed = vi.fn();
    const playback = new PlaybackController({ adapter, core: { raw: {} }, videoFilter: () => saved, onVideoFilterChanged: (f: typeof saved) => { saved = f; },
      onVideoFilterFailed: failed, isRecording: () => recording } as unknown as PlaybackDeps);
    playback.currentId = 'canal';
    expect(playback.setVideoFilter('dim')).toBe(false);
    expect(saved).toBe('normal');
    expect(applied).toEqual([['dim', true], ['normal', true]]);
    recording = false;
    expect(playback.setVideoFilter('dim')).toBe(true);
    expect(saved).toBe('dim');
    events.filterOff(false);
    expect(saved).toBe('normal');
    expect(failed).toHaveBeenCalledTimes(1);
  });
});
