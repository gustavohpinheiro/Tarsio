// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AndroidPlayerAdapter, type NativeBridge } from '../src/player/android';
import { AvPlayAdapter } from '../src/player/avplay';
import { fakeAdapter, FakeAvPlay, makeController, wasmCore } from './support/playback-fakes';

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(new Date('2030-01-01T00:00:00Z')); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);

function playing() {
  const server = { error: null as string | null };
  const holds: boolean[] = [];
  const a = Object.assign(fakeAdapter(server), { keepAwake: (on: boolean) => { holds.push(on); } });
  const t = makeController(a);
  t.play(); a.time(600_000);
  return { server, holds, a, t };
}

describe('tela acordada durante a espera de reconexão', () => {
  it('não mexe na tela enquanto tudo vai bem', () => {
    const { holds, t } = playing();
    expect(holds).toEqual([]);
    t.p.stopAll();
  });

  it('segura na queda e solta quando o vídeo volta', async () => {
    const { server, holds, a, t } = playing();
    server.error = 'network'; a.drop();
    await advance(5000);
    expect(holds.length).toBeGreaterThan(0);
    expect(holds.every((on) => on)).toBe(true);
    server.error = null;
    await advance(30_000);
    expect(t.p.state).toBe('playing');
    expect(holds[holds.length - 1]).toBe(false);
    t.p.stopAll();
  });

  it('solta ao desistir, sem passar muito de dez minutos', async () => {
    const { server, holds, a, t } = playing();
    server.error = 'network'; a.drop();
    await advance(12 * 60_000);
    expect(t.p.state).toBe('error');
    expect(holds[holds.length - 1]).toBe(false);
    t.p.stopAll();
  });

  it.each(['stopAll', 'suspendForBackground'] as const)('solta em %s', async (leave) => {
    const { server, holds, a, t } = playing();
    server.error = 'network'; a.drop();
    await advance(2000);
    t.p[leave]();
    expect(holds[holds.length - 1]).toBe(false);
    t.p.stopAll();
  });
});

describe('cada reprodutor segura a tela do seu jeito', () => {
  it('a TV desliga e religa o protetor de tela', () => {
    const setScreenSaver = vi.fn();
    vi.stubGlobal('webapis', { appcommon: { AppCommonScreenSaverState: { SCREEN_SAVER_OFF: 0, SCREEN_SAVER_ON: 1 }, setScreenSaver } });
    const adapter = new AvPlayAdapter(new FakeAvPlay().api(), wasmCore);
    adapter.keepAwake(true);
    adapter.keepAwake(false);
    expect(setScreenSaver.mock.calls).toEqual([[0], [1]]);
  });

  it('o casco recebe o pedido, e um casco antigo sem o método não quebra', () => {
    const bridge = { playerKeepAwake: vi.fn() } as unknown as NativeBridge;
    AndroidPlayerAdapter.prototype.keepAwake.call({ bridge }, true);
    expect(bridge.playerKeepAwake).toHaveBeenCalledWith(true);
    expect(() => AndroidPlayerAdapter.prototype.keepAwake.call({ bridge: {} }, true)).not.toThrow();
  });
});
