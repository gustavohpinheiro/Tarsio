import { expect, it } from 'vitest';
import { ConnectionWarnings, freshConnectionInfo, otherConnections, rememberChannelFormat } from '../src/core/format-memory';
it('conta somente outras conexões e limita a idade', () => {
  expect(otherConnections(1, true)).toBe(0); expect(otherConnections(2, true)).toBe(1); expect(otherConnections(0, true)).toBe(0);
  expect(freshConnectionInfo(100, 400)).toBe(true); expect(freshConnectionInfo(100, 401)).toBe(false); expect(freshConnectionInfo(101, 100)).toBe(false);
});
it('guarda apenas exceções e limita o mapa aos 500 canais mais recentes', () => {
  expect(rememberChannelFormat({}, 'x', 'ts', 'ts')).toBeNull();
  expect(rememberChannelFormat({ x: 'hls' }, 'x', 'ts', 'ts')).toEqual({});
  const old: Record<string, 'hls'> = {}; for (let i = 0; i < 500; i++) old['c' + i] = 'hls';
  const next = rememberChannelFormat(old, 'new', 'hls', 'ts')!;
  expect(Object.keys(next)).toHaveLength(500); expect(next.c0).toBeUndefined(); expect(next.new).toBe('hls');
});

it('avisa só uma vez por fonte com medição recente', () => {
  const warnings = new ConnectionWarnings(); const info = { max: 1, active: 1, checkedAt: 100 };
  expect(warnings.shouldWarn('old', info, 401)).toBe(false);
  expect(warnings.shouldWarn('a', info, 200)).toBe(true);
  expect(warnings.shouldWarn('a', info, 200)).toBe(false);
  expect(warnings.shouldWarn('b', { ...info, active: 0 }, 200)).toBe(false);
});
