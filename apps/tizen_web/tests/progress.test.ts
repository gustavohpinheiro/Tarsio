// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { Net, progressTotal } from '../src/core/net';
import { MonotonicPercent, clampPercent } from '../src/core/progress';
import { setBootStage, bootStages } from '../src/core/boot-metrics';

const res = (headers: Record<string, string>, type = 'basic') => ({ type, headers: { get: (name: string) => headers[name.toLowerCase()] ?? null } });

describe('progresso de download', () => {
  it('só tem total quando os bytes lidos são os da rede', () => {
    expect(progressTotal(res({ 'content-length': '100' }), 40)).toBe(100);
    expect(progressTotal(res({ 'content-length': '100', 'content-encoding': 'gzip' }), 40)).toBe(0);
    expect(progressTotal(res({ 'content-length': '100' }), 140)).toBe(0);
    expect(progressTotal(res({ 'content-length': '100' }, 'cors'), 40)).toBe(0);
    expect(progressTotal(res({ 'content-length': '100', 'access-control-expose-headers': 'Content-Encoding' }, 'cors'), 40)).toBe(100);
    expect(progressTotal(res({}), 40)).toBe(0);
  });

  it('corpo descompactado maior que o Content-Length não informa total', async () => {
    let sent = false;
    const net = new Net({ fetchImpl: async () => ({ ...res({ 'content-length': '2', 'content-encoding': 'gzip' }), ok: true, status: 200,
      arrayBuffer: async () => new ArrayBuffer(0),
      body: { getReader: () => ({ read: async () => sent ? { done: true } : (sent = true, { done: false, value: new Uint8Array(10) }) }) } }) });
    const seen: [number, number][] = [];
    await net.fetchStream('http://example.invalid/list', { onProgress: (loaded, total) => seen.push([loaded, total]) }, () => {});
    expect(seen).toEqual([[10, 0]]);
  });

  it('nunca passa de 100 nem volta atrás na mesma etapa', () => {
    expect(clampPercent(250)).toBe(100);
    expect(clampPercent(Number.NaN)).toBe(0);
    const stages = new MonotonicPercent();
    expect(stages.next('a', 'download', 40)).toBe(40);
    expect(stages.next('a', 'download', 20)).toBe(40);
    expect(stages.next('a', 'download', 300)).toBe(100);
    expect(stages.next('a', 'parse', 5)).toBe(5);
    expect(stages.next('a', 'parse', undefined)).toBeUndefined();
    stages.end('a');
    expect(stages.next('a', 'parse', 1)).toBe(1);
  });

  it('etapa da abertura só volta atrás quando recomeça do zero', () => {
    const at = (percent: number) => { setBootStage({ id: 'teste', label: 'boot.catalog', status: 'running', percent }); return bootStages().find(s => s.id === 'teste')!.percent; };
    expect(at(50)).toBe(50);
    expect(at(30)).toBe(50);
    expect(at(0)).toBe(0);
    expect(at(10)).toBe(10);
  });
});
