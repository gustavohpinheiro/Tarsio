// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Pré-aquecimento das recomendações: a sequência de chamadas, a tolerância a falhas e a medição da
 * primeira chamada de `recommendations_begin` em catálogo grande (processos separados, cada um com o
 * wasm frio). Os números saem no console, incluindo a projeção para a CPU 6x mais lenta da TV.
 */
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { scheduleRecommendationWarmup, warmRecommendations, type WarmupEngine } from '../src/core/recommendation-warmup';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

function fakeEngine(log: string[], over: Partial<WarmupEngine> = {}): WarmupEngine {
  return {
    load_m3u: () => { log.push('load'); return '{}'; },
    items_page: () => { log.push('page'); return JSON.stringify({ items: [{ id: 'a' }] }); },
    toggle_vote: () => { log.push('vote'); return 1; },
    recommendations_begin: () => { log.push('begin'); return true; },
    recommendations_total: () => 250,
    recommendations_step: (offset, limit) => { log.push('step'); return offset + limit; },
    recommendations_finish: () => { log.push('finish'); return '[]'; },
    free: () => { log.push('free'); },
    ...over,
  };
}

describe('pré-aquecimento das recomendações', () => {
  afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

  it('executa carga, voto, begin, passos e finish e libera o motor descartável', () => {
    const log: string[] = [];
    expect(warmRecommendations(() => fakeEngine(log))).toBe(true);
    expect(log).toEqual(['load', 'page', 'vote', 'begin', 'step', 'step', 'step', 'finish', 'free']);
  });

  it('não falha nem deixa o motor aberto quando algo dá errado ou falta', () => {
    const log: string[] = [];
    expect(warmRecommendations(() => fakeEngine(log, { recommendations_begin: () => { throw new Error('boom'); } }))).toBe(false);
    expect(log.at(-1)).toBe('free');
    const old: string[] = [];
    expect(warmRecommendations(() => fakeEngine(old, { recommendations_finish: undefined }))).toBe(false);
    expect(old).toEqual(['free']);
    expect(warmRecommendations(() => { throw new Error('sem wasm'); })).toBe(false);
    const empty: string[] = [];
    expect(warmRecommendations(() => fakeEngine(empty, { items_page: () => JSON.stringify({ items: [] }) }))).toBe(false);
    expect(empty).toContain('free');
  });

  it('sem sinais não percorre candidatos', () => {
    const log: string[] = [];
    expect(warmRecommendations(() => fakeEngine(log, { recommendations_begin: () => { log.push('begin'); return false; } }))).toBe(true);
    expect(log).not.toContain('step');
  });

  it('agenda para depois, uma única vez, e usa o ocioso quando existe', () => {
    vi.useFakeTimers();
    const log: string[] = [];
    let idle: (() => void) | undefined;
    vi.stubGlobal('requestIdleCallback', (cb: () => void) => { idle = cb; return 1; });
    scheduleRecommendationWarmup(() => fakeEngine(log), true, 1000);
    vi.advanceTimersByTime(999);
    expect(log).toEqual([]);
    vi.advanceTimersByTime(1);
    expect(log).toEqual([]);
    expect(idle).toBeTypeOf('function');
    idle?.();
    expect(log).toContain('finish');
    vi.advanceTimersByTime(60_000);
    expect(log.filter((l) => l === 'finish')).toHaveLength(1);
  });

  it('desligado não agenda nada (leitores e workers de apoio)', () => {
    vi.useFakeTimers();
    const log: string[] = [];
    scheduleRecommendationWarmup(() => fakeEngine(log), false, 10);
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(60_000);
    expect(log).toEqual([]);
  });

  it('sem requestIdleCallback roda no próprio temporizador', () => {
    vi.useFakeTimers();
    vi.stubGlobal('requestIdleCallback', undefined);
    const log: string[] = [];
    scheduleRecommendationWarmup(() => fakeEngine(log), true, 10);
    vi.advanceTimersByTime(10);
    expect(log).toContain('finish');
  });

  describe.skipIf(!available)('com o núcleo real', () => {
    it('roda o caminho completo e não mexe no estado de outro motor', () => {
      const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => WarmupEngine & { user_json(): string; recommendation_revision(): string } };
      const main = new Engine();
      const before = [main.user_json(), main.recommendation_revision()];
      expect(warmRecommendations(() => new Engine())).toBe(true);
      expect([main.user_json(), main.recommendation_revision()]).toEqual(before);
    });
  });

  describe.skipIf(!available || !process.features.typescript)('primeira chamada de recommendations_begin (processos separados)', () => {
    const script = path.join(here, 'recommendation-warmup-bench.mjs');
    const run = (mode: 'cold' | 'warm') => JSON.parse(execFileSync(process.execPath, [script, mode], { encoding: 'utf8', env: { ...process.env, NODE_NO_WARNINGS: '1' }, timeout: 120_000 }).trim().split('\n').at(-1)!) as { first_ms: number; second_ms: number; has: boolean; candidates: number };
    const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];

    it('o aquecimento não piora e deixa a primeira chamada perto das repetições', () => {
      const cold: number[] = [];
      const warm: number[] = [];
      const second: number[] = [];
      let candidates = 0;
      for (let i = 0; i < 3; i++) {
        const c = run('cold');
        const w = run('warm');
        expect(c.has && w.has).toBe(true);
        candidates = w.candidates;
        cold.push(c.first_ms); warm.push(w.first_ms); second.push(w.second_ms);
      }
      const report = { cold_first_ms: median(cold), warm_first_ms: median(warm), repeat_ms: median(second), cpu6x_cold_ms: Number((median(cold) * 6).toFixed(1)), cpu6x_warm_ms: Number((median(warm) * 6).toFixed(1)), candidates };
      console.log('BENCH_WARMUP', JSON.stringify({ ...report, todos: { cold, warm } }));
      expect(candidates).toBeGreaterThan(0);
      // Folga para máquina carregada: o ganho típico é de ~2x, mas só se exige não regredir.
      expect(report.warm_first_ms).toBeLessThanOrEqual(report.cold_first_ms * 1.25);
    }, 240_000);
  });
});
