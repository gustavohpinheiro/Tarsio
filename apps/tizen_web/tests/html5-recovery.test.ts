// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Html5Adapter } from '../src/player/html5';
import { wasmCore } from './support/playback-fakes';

let tsError: (...a: unknown[]) => void = () => {};
vi.mock('mpegts.js', () => ({
  default: {
    isSupported: () => true,
    createPlayer: () => ({ attachMediaElement() {}, load() {}, play() {}, destroy() {}, on: (_: string, cb: (...a: unknown[]) => void) => { tsError = cb; } }),
  },
}));

function video() {
  return {
    style: {}, setAttribute() {}, removeAttribute() {}, getAttribute: () => null, addEventListener() {}, load() {}, remove() {},
    play: () => Promise.resolve(), pause() {}, currentTime: 0, duration: 0,
  };
}

function adapter() {
  const a = new Html5Adapter(wasmCore);
  a.init({ appendChild() {}, insertBefore() {} } as unknown as HTMLElement);
  return a;
}

beforeEach(() => { vi.stubGlobal('document', { createElement: video }); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('html5 na reconexão', () => {
  it('informa o código HTTP da falha de um fluxo MPEG-TS', async () => {
    const a = adapter(); const errors: string[] = [];
    a.on('error', (m) => errors.push(m));
    await a.open('http://127.0.0.1/a.ts', { live: true, bufferMs: 1000 });
    tsError('NetworkError', 'HttpStatusCodeInvalid', { code: 404, msg: 'Not Found' });
    expect(errors).toEqual(['HttpStatusCodeInvalid HTTP 404']);
    expect(wasmCore.diagnostic_key(JSON.stringify({ message: errors[0] }))).toBe('removed');
  });

  it('identifica um endereço sem extensão uma vez só', async () => {
    const fetch = vi.fn(async () => new Response(new Uint8Array([0x47, 0, 0]), { status: 206 }));
    vi.stubGlobal('fetch', fetch);
    const a = adapter();
    await a.open('http://127.0.0.1/stream', { live: true, bufferMs: 1000 });
    await a.open('http://127.0.0.1/stream', { live: true, bufferMs: 1000 });
    expect(fetch).toHaveBeenCalledTimes(1);
  });
});
