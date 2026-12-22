// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Só o núcleo da interface pede o pré-aquecimento; o worker de leitura do cache nunca. */
import { afterEach, describe, expect, it, vi } from 'vitest';

const loadCore = vi.fn(async (..._args: unknown[]) => ({ codec: null }));
vi.mock('../src/core/wasm', () => ({ loadCore: (...args: unknown[]) => loadCore(...args) }));

describe('pré-aquecimento por hospedeiro', () => {
  afterEach(() => { loadCore.mockClear(); vi.unstubAllGlobals(); vi.resetModules(); });

  it('parsed-read-worker carrega o núcleo sem pedir aquecimento', async () => {
    const scope = { onmessage: null as null | ((e: { data: unknown }) => Promise<void>), postMessage: vi.fn() };
    vi.stubGlobal('self', scope);
    await import('../src/core/parsed-read-worker');
    await scope.onmessage!({ data: { id: 1, method: 'initialize' } });
    expect(loadCore).toHaveBeenCalledTimes(1);
    const [, options] = loadCore.mock.calls[0];
    expect(options).toBeUndefined();
    expect(scope.postMessage).toHaveBeenCalledWith({ id: 1, value: true });
  });
});
