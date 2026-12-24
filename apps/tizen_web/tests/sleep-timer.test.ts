// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { PlayerScreen } from '../src/ui/screens/player';
import { wasmCore } from './support/playback-fakes';

/** A passada periódica do temporizador, com o prazo já vencido. */
function expired(options: { recording: boolean; active: boolean }) {
  let recording = options.recording;
  const pb = { currentId: 'a', state: 'playing', live: true, stopAll: vi.fn(), saveProgress: vi.fn(), adapter: { duration: () => 0, position: () => 0 } };
  const ctx = {
    playback: pb, core: { raw: wasmCore }, dispatch: vi.fn(), toast: vi.fn(), modal: { closeTop: vi.fn(), choose: vi.fn() },
    recorder: { isRecordingChannel: (id: string) => recording && id === 'a' },
  };
  const screen = {
    ctx, active: options.active, sleepDeadline: Date.now() - 1000, sleepAtEnd: false, sleepWarned: true, sleepWarningOpen: false,
    sleepWaiting: false, nextId: null, nextCard: { style: {} }, nextFor: 'a', nextDeadline: 0, seriesId: () => null,
  };
  const tick = () => { (PlayerScreen.prototype as any).updateConveniences.call(screen); };
  const stopped = () => ctx.dispatch.mock.calls.length + pb.stopAll.mock.calls.length;
  return { tick, stopped, ctx, finish: () => { recording = false; } };
}

describe('temporizador com gravação em andamento', () => {
  it.each([true, false])('não para o vídeo que está gravando (tela do player ativa: %s)', (active) => {
    const t = expired({ recording: true, active });
    t.tick(); t.tick();
    expect(t.stopped()).toBe(0);
    expect(t.ctx.toast).toHaveBeenCalledTimes(1);
    t.finish();
    t.tick();
    expect(t.stopped()).toBe(1);
  });

  it('sem gravação para como antes', () => {
    const t = expired({ recording: false, active: true });
    t.tick();
    expect(t.stopped()).toBe(1);
  });
});
