// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { installSamsungVoice, type VoiceInteraction } from '../src/input/samsung-voice';

describe('voz Samsung', () => {
  it('ignora ausência ou erro da API', () => {
    const actions = { isPlayer: () => true, run: vi.fn(), authorize: (f: () => void) => f() };
    expect(installSamsungVoice(undefined, actions)).toBe(false);
    expect(installSamsungVoice({ setCallback: () => { throw Error(); }, listen: () => {} }, actions)).toBe(false);
  });
  it('encaminha somente comandos suportados, após aviso', () => {
    let callbacks: Record<string, (...args: never[]) => string | boolean> = {};
    const api: VoiceInteraction = { setCallback: cb => { callbacks = cb; }, listen: vi.fn() };
    const run = vi.fn(); let pending: (() => void) | undefined;
    expect(installSamsungVoice(api, { isPlayer: () => true, run, authorize: f => { pending = f; } })).toBe(true);
    expect(callbacks.onupdatestate()).toBe('Player');
    expect(callbacks.onpause()).toBe(true);
    expect(run).not.toHaveBeenCalled(); pending!(); expect(run).toHaveBeenCalledWith('pause');
    expect(callbacks.onfastforward()).toBe(true); pending!(); expect(run).toHaveBeenCalledWith('forward');
    expect(api.listen).toHaveBeenCalledOnce();
  });
});
