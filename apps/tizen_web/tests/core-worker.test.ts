// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import type { HostHandler } from '../src/core/worker-host';
const state = vi.hoisted(() => ({ handlers: {} as Record<string, HostHandler>, user: '{"favorites":[]}' }));
vi.mock('../src/core/worker-host', () => ({ serveWorker: (_port: unknown, handlers: Record<string, HostHandler>) => { state.handlers = handlers; } }));
vi.mock('../src/core/wasm', () => ({ loadCore: async () => ({
  snapshot: () => ({ counts: { vod: 1 } }),
  page: (_kind: string, _cat: string, _offset: number, _limit: number) => ({ items: [{ id: 's:1' }] }),
  dispatch: (action: unknown) => [action],
  raw: {
    toggle_favorite: (_id: string) => { state.user = '{"favorites":["s:1"]}'; return true; },
    user_json: () => state.user,
  },
}) }));
const signal = new AbortController().signal;
const progress = () => undefined;
afterEach(() => { vi.unstubAllGlobals(); });
describe('operações do núcleo experimental no Worker', () => {
  it('expõe consulta, ação e estado após mutação de usuário', async () => {
    vi.stubGlobal('self', {});
    await import('../src/core/core-worker');
    await state.handlers.initialize([], signal, progress);
    expect(state.handlers.query(['page', 'vod', '', 0, 5], signal, progress)).toEqual({ items: [{ id: 's:1' }] });
    expect(state.handlers.dispatch([{ type: 'up' }], signal, progress)).toMatchObject({ effects: [{ type: 'up' }] });
    expect(state.handlers.mutateUser(['toggle_favorite', 's:1'], signal, progress)).toEqual({ value: true, user: '{"favorites":["s:1"]}' });
    expect(() => state.handlers.query(['raw', 'user_json'], signal, progress)).toThrow('Consulta desconhecida');
    expect(() => state.handlers.mutateUser(['select_profile', 'outro'], signal, progress)).toThrow('Mutação desconhecida');
    expect(() => state.handlers.mutateUser(['select_profile_with_pin', 'outro', '1234'], signal, progress)).toThrow('Mutação desconhecida');
  }, 20000);
});
