// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, it, expect } from 'vitest';
import { createRequire } from 'node:module';
import { videoLayout, pixelAspect, parsePixelAspect, type Rect, type AspectMode } from '../src/player/adapter';
const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const core = new Engine();
const aspectRect = (r: Rect, mode: AspectMode) => videoLayout(core, r, mode).rect;
const classifyQuality = (q: {width: number; height: number} | null) => q ? core.video_resolution(q.width, q.height) || null : null;
const codecName = (s: string) => core.video_codec(s);
const automaticVideoRect = (r: Rect, w: number, h: number, sar: number | null) => videoLayout(core, r, 'auto', w, h, sar, true).rect;
const letterboxRect = (r: Rect, w: number, h: number, sar = 1) => automaticVideoRect(r, w, h, sar);
import { detectKeyProfile, mapKey, isBackCode, remapKey } from '../src/input/keys';
describe('key profiles', () => {
  it('detects platforms and applies overrides', () => {
    expect(detectKeyProfile(core, 'Mozilla Tizen')).toBe('tizen');
    expect(detectKeyProfile(core, 'webOS')).toBe('webos');
    expect(detectKeyProfile(core, 'Mozilla/5.0 (Web0S; Linux/SmartTV)')).toBe('webos');
    for (const code of [4, 8, 27, 461, 10009]) { expect(isBackCode(code)).toBe(true); expect(remapKey(core, code, 'pause', {}, 'pc')).toBeNull(); }
    expect(mapKey(core, { keyCode: 461 }, {}, 'pc')).toBe('back');
    expect(detectKeyProfile(core, 'Android TV')).toBe('android');
    expect(mapKey(core, { keyCode: 461 }, {}, 'webos')).toBe('back');
    expect(mapKey(core, { keyCode: 65 }, { '65': 'pause' }, 'pc')).toBe('pause');
  });
});
describe('player OSD calculations', () => {
  it('aplica os limites de abertura, próximo episódio e temporizador', () => {
    expect(core.intro_skip_target(999, 0, 1000)).toBe(1000);
    expect(core.intro_skip_target(1000, 0, 1000)).toBeUndefined();
    expect(core.next_episode_due(79999, 100000)).toBe(false);
    expect(core.next_episode_due(80000, 100000)).toBe(true);
    expect(core.sleep_due(100, 100, false, false)).toBe(true);
    expect(core.sleep_warning(120000, 60000, false, 0, 0, false)).toBe(true);
    expect(core.sleep_extend(100, 200, true)).toBe(900200);
    expect(core.next_offer(false, true, false, true)).toBe(false);
    expect(core.next_seconds(core.next_deadline(1000, true), 1001)).toBe(10);
  });
  it('accelerates in steps of three repeats', () => {
    const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
    const engine = new Engine();
    expect([0, 2, 3, 5, 6, 9, 12, 30].map(n => engine.seek_step_ms(n))).toEqual([10000, 10000, 30000, 30000, 60000, 120000, 300000, 300000]);
  });
  it('centers forced ratios', () => {
    const r = { x: 0, y: 0, w: 1920, h: 1080 };
    expect(aspectRect(r, '4:3')).toEqual({ x: 240, y: 0, w: 1440, h: 1080 });
    expect(aspectRect(r, '21:9')).toEqual({ x: 0, y: 139, w: 1920, h: 803 });
  });
});

describe('qualidade real', () => {
  it('classifica dimensões, inclusive vídeo ultrawide', () => {
    expect(classifyQuality({width: 1920, height: 800})).toBe('FULL HD');
    expect(classifyQuality({width: 3840, height: 1600})).toBe('4K');
    expect(classifyQuality({width: 1280, height: 720})).toBe('HD');
    expect(classifyQuality({width: 720, height: 480})).toBe('SD');
    expect(classifyQuality(null)).toBeNull();
    expect(codecName('hvc1')).toBe('HEVC');
    expect(codecName('avc1')).toBe('H.264');
    expect(core.video_hdr(JSON.stringify({ transfer: 'SMPTE-2084' }))).toBe(true);
    expect(core.video_hdr(JSON.stringify({ hdr: false }))).toBe(false);
  });
});

describe('letterbox automático', () => {
  it('centraliza vídeo sem deformar, inclusive no palco escalado', () => {
    const r = {x:0,y:0,w:1920,h:1080};
    expect(letterboxRect(r,1920,800)).toEqual({x:0,y:140,w:1920,h:800});
    expect(letterboxRect(r,3840,1600)).toEqual({x:0,y:140,w:1920,h:800});
    expect(letterboxRect(r,1440,1080)).toEqual({x:240,y:0,w:1440,h:1080});
    expect(letterboxRect(r,1920,1080)).toEqual(r);
    expect(letterboxRect({x:0,y:0,w:1280,h:720},1920,800)).toEqual({x:0,y:94,w:1280,h:533});
    expect(pixelAspect('4:3')).toBeCloseTo(4/3);
    expect(letterboxRect(r,1440,1080,pixelAspect('4:3'))).toEqual(r);
  });
});


it('preserva formatos potencialmente anamórficos quando SAR não é informado', () => {
  const r = {x:0,y:0,w:1920,h:1080};
  for (const [w,h] of [[720,576],[720,480],[1440,1080],[960,1080],[1280,1080],[704,576],[544,576],[528,576],[480,480],[352,576]]) expect(automaticVideoRect(r,w,h,null)).toEqual(r);
  expect(automaticVideoRect(r,1920,800,null)).toEqual({x:0,y:140,w:1920,h:800});
  expect(automaticVideoRect(r,3840,1600,null)).toEqual({x:0,y:140,w:1920,h:800});
  expect(automaticVideoRect(r,720,576,1)).toEqual({x:285,y:0,w:1350,h:1080});
  expect(automaticVideoRect(r,1440,1080,4/3)).toEqual(r);
  expect(parsePixelAspect(undefined)).toBeNull(); expect(parsePixelAspect('0:0')).toBeNull(); expect(parsePixelAspect('1:1')).toBe(1);
});

