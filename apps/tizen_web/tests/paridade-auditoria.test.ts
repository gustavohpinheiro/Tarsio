// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const core = new Engine();

// Trechos originais do TypeScript, mantidos aqui apenas como oráculo diferencial.
function oldMediaCode(message: string, played: boolean): string {
  const m = message.toLowerCase();
  const code = /erro de m[ií]dia\s*(\d)/.exec(m) ?? /media_err\w*\s*(\d)/.exec(m);
  if (code) {
    if (code[1] === '1') return 'aborted';
    if (code[1] === '2') return 'network';
    if (code[1] === '3') return 'decode';
    if (code[1] === '4') return played ? 'network' : 'unsupported';
  }
  if (/decode|bufferappend|media_?error|codec/.test(m)) return 'decode';
  return 'unknown';
}
function oldHdr(info: Record<string, unknown>): boolean {
  return Object.keys(info).some(key => {
    const value = info[key];
    if (/^hdr$/i.test(key) && (value === true || value === 1 || /^(true|1|hdr)$/i.test(String(value)))) return true;
    return /HDR10|HLG|SMPTE.?2084|ARIB.?STD.?B67/i.test(String(value));
  });
}
describe('paridade diferencial de diagnóstico', () => {
  it('limites inválidos retornam erro explícito na ponte wasm', () => {
    expect(() => core.tmdb_rate_step(0, 0, 0, 0)).toThrow();
    expect(() => core.tmdb_rate_step(20, NaN, 0, 0)).toThrow();
    expect(JSON.parse(core.tmdb_rate_step(20, 0, 0, 0)).wait_ms).toBe(50);
  });
  it('reproduz ocorrências posteriores e captura gananciosa de código', () => {
    for (const text of ['erro de mídia x; erro de mídia 3', 'erro de midia 2; erro de mídia 4', 'media_errfoo3bar', 'media_errfoo12suffix', 'media_errx 4', 'media_error sem código']) {
      for (const played of [false, true]) expect(core.player_error_kind(text, played), text).toBe(oldMediaCode(text, played));
    }
  });
  it('converte valores aninhados como String do JavaScript', () => {
    for (const info of [{ hdr: { mode: 'HDR10' } }, { transfer: ['SDR', 'HDR10'] }, { transfer: [{ mode: 'HLG' }] }, { transfer: [null, ['SMPTE-2084']] }, { hdr: true }, { hdr: '1' }]) {
      expect(core.video_hdr(JSON.stringify(info))).toBe(oldHdr(info));
    }
  });
});
