// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { describe, expect, it, vi } from 'vitest';
import { AndroidPlayerAdapter, coverRect, type NativeBridge } from '../src/player/android';

const { Engine: WasmEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const wasmCore = new WasmEngine();

describe('android zoom clipping', () => {
  it('o zoom cobre o retângulo sem distorcer: a superfície passa dele e fica centrada', () => {
    // 4:3 numa tela 16:9: mesma largura, sobra em cima e embaixo
    expect(coverRect({ x: 0, y: 0, w: 1600, h: 900 }, 4 / 3)).toEqual({ x: 0, y: -150, w: 1600, h: 1200 });
    // 16:9 numa caixa 4:3: mesma altura, sobra dos lados
    expect(coverRect({ x: 100, y: 50, w: 400, h: 300 }, 16 / 9)).toEqual({ x: expect.closeTo(33.333, 2), y: 50, w: expect.closeTo(533.333, 2), h: 300 });
    expect(coverRect({ x: 0, y: 0, w: 160, h: 90 }, 0)).toEqual({ x: 0, y: 0, w: 160, h: 90 });
  });

  it('envia a caixa de recorte para playerRectClipped ao aplicar zoom na prévia e na tela inteira', () => {
    vi.stubGlobal('window', { innerWidth: 412 });
    const bridge: NativeBridge = {
      playerOpen: vi.fn(),
      playerPlay: vi.fn(),
      playerPause: vi.fn(),
      playerStop: vi.fn(),
      playerSeek: vi.fn(),
      playerRect: vi.fn(),
      playerRectClipped: vi.fn(),
      playerSelectTrack: vi.fn(),
    };
    const adapter = new AndroidPlayerAdapter(bridge, wasmCore);
    void adapter.open('http://example.invalid/v.mp4', { live: true, bufferMs: 2500 });
    const host = (window as unknown as { __tnNative: { onPlayer: (e: unknown) => void } }).__tnNative;
    const gen = (bridge.playerOpen as ReturnType<typeof vi.fn>).mock.calls[0][0] as number;
    host.onPlayer({ t: 'quality', g: gen, w: 800, h: 600, codec: 'H264' });

    adapter.setAspect('zoom');
    adapter.setRect({ x: 0, y: 40, w: 400, h: 225 });

    // 4:3 dentro de 400x225 -> superfície 400x300 em y=3 (40 - 37.5), recortada na caixa (0, 40, 400, 225)
    expect(bridge.playerRectClipped).toHaveBeenLastCalledWith(0, 3, 400, 300, 0, 40, 400, 225, 412);
    expect(bridge.playerRect).not.toHaveBeenCalled();
  });

  it('sem playerRectClipped, playerRect não vaza fora da caixa ao aplicar zoom', () => {
    vi.stubGlobal('window', { innerWidth: 1920 });
    const bridge: NativeBridge = {
      playerOpen: vi.fn(),
      playerPlay: vi.fn(),
      playerPause: vi.fn(),
      playerStop: vi.fn(),
      playerSeek: vi.fn(),
      playerRect: vi.fn(),
      playerSelectTrack: vi.fn(),
    };
    const adapter = new AndroidPlayerAdapter(bridge, wasmCore);
    void adapter.open('http://example.invalid/v.mp4', { live: false, bufferMs: 2500 });
    const host = (window as unknown as { __tnNative: { onPlayer: (e: unknown) => void } }).__tnNative;
    const gen = (bridge.playerOpen as ReturnType<typeof vi.fn>).mock.calls[0][0] as number;
    host.onPlayer({ t: 'quality', g: gen, w: 800, h: 600, codec: 'H264' });

    adapter.setAspect('zoom');
    adapter.setRect({ x: 0, y: 0, w: 400, h: 225 });

    expect(bridge.playerRect).toHaveBeenLastCalledWith(0, 0, 400, 225, 1920);
  });
});
