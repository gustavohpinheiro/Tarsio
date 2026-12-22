// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { expect, it } from 'vitest';
import { ConnectionWarnings, freshConnectionInfo, otherConnections, rememberChannelFormat } from '../src/core/format-memory';
const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const core = new Engine();
it('conta somente outras conexões e limita a idade', () => {
  expect(otherConnections(core, 1, true)).toBe(0); expect(otherConnections(core, 2, true)).toBe(1); expect(otherConnections(core, 0, true)).toBe(0);
  expect(freshConnectionInfo(core, 100, 400)).toBe(true); expect(freshConnectionInfo(core, 100, 401)).toBe(false); expect(freshConnectionInfo(core, 101, 100)).toBe(false);
});
it('guarda apenas exceções e limita o mapa aos 500 canais mais recentes', () => {
  expect(rememberChannelFormat(core, {}, 'x', 'ts', 'ts')).toBeNull();
  expect(rememberChannelFormat(core, { x: 'hls' }, 'x', 'ts', 'ts')).toEqual({});
  const old: Record<string, 'hls'> = {}; for (let i = 0; i < 500; i++) old['c' + i] = 'hls';
  const next = rememberChannelFormat(core, old, 'new', 'hls', 'ts')!;
  expect(Object.keys(next)).toHaveLength(500); expect(next.c0).toBeUndefined(); expect(next.new).toBe('hls');
});

it('avisa só uma vez por fonte com medição recente', () => {
  const warnings = new ConnectionWarnings(core); const info = { max: 1, active: 1, checkedAt: 100 };
  expect(warnings.shouldWarn('old', info, 401)).toBe(false);
  expect(warnings.shouldWarn('a', info, 200)).toBe(true);
  expect(warnings.shouldWarn('a', info, 200)).toBe(false);
  expect(warnings.shouldWarn('b', { ...info, active: 0 }, 200)).toBe(false);
});
