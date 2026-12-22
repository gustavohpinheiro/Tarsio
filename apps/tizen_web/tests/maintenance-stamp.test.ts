// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { MaintenanceStamp, type MaintProbe } from '../src/core/maintenance-stamp';
import { effectiveRefreshHours, isReopen, MemoryKV, Store, REFRESH_ON_OPEN } from '../src/core/storage';
import { readFileSync } from 'node:fs';

function probe(auto = true): MaintProbe {
  return { state: { running: false, error: null }, meta: { auto }, autoOutcome: 'empty', hasResume: () => false, isAutoPending: () => false };
}
function setup() {
  const store = new Store(new MemoryKV());
  const imdb = probe(), tmdb = probe();
  let key = 'k1', now = 1000, ready = true;
  const stamp = new MaintenanceStamp({ store, key: () => key, nowSec: () => now, ready: () => ready, imdb, tmdb });
  const begin = () => { stamp.begin(); imdb.autoOutcome = 'empty'; tmdb.autoOutcome = 'empty'; };
  return { store, imdb, tmdb, stamp, begin, setKey: (k: string) => { key = k; }, setNow: (n: number) => { now = n; }, setReady: (r: boolean) => { ready = r; } };
}

describe('marca de manutenção (capas/notas)', () => {
  it('não carimba quando a conferência foi bloqueada (sem ócio, player, espera)', () => {
    const t = setup();
    t.begin();
    t.stamp.evaluate('tmdb'); t.stamp.evaluate('imdb');
    t.imdb.autoOutcome = 'blocked'; t.tmdb.autoOutcome = 'empty';
    expect(t.stamp.settle()).toBe(false);
    expect(t.stamp.fresh()).toBe(false);
    t.imdb.autoOutcome = 'empty'; t.tmdb.autoOutcome = 'blocked';
    expect(t.stamp.settle()).toBe(false);
  });
  it('não carimba sem avaliar as duas políticas, com fila em medição, em execução, com retomada ou erro', () => {
    const t = setup();
    t.begin(); t.stamp.evaluate('tmdb');
    expect(t.stamp.settle()).toBe(false); // IMDb não avaliado
    t.stamp.evaluate('imdb');
    t.tmdb.isAutoPending = () => true; expect(t.stamp.settle()).toBe(false);
    t.tmdb.isAutoPending = () => false; t.imdb.state.running = true; expect(t.stamp.settle()).toBe(false);
    t.imdb.state.running = false; t.tmdb.hasResume = () => true; expect(t.stamp.settle()).toBe(false);
    t.tmdb.hasResume = () => false; t.tmdb.state.error = 'rede'; expect(t.stamp.settle()).toBe(false);
    t.tmdb.state.error = null; expect(t.stamp.settle()).toBe(true);
  });
  it('carimba com fila vazia e vale por 7 dias; itens novos (chave nova) invalidam', () => {
    const t = setup();
    t.begin(); t.stamp.evaluate('tmdb'); t.stamp.evaluate('imdb');
    expect(t.stamp.settle()).toBe(true);
    expect(t.stamp.fresh()).toBe(true);
    t.setKey('k2'); // catalog_rev subiu: itens novos
    expect(t.stamp.fresh()).toBe(false);
    t.setKey('k1'); t.setNow(1000 + 7 * 86400);
    expect(t.stamp.fresh()).toBe(false);
  });
  it('grava a chave do início do ciclo: playlist que muda no meio não fica carimbada', () => {
    const t = setup();
    t.begin(); t.stamp.evaluate('tmdb'); t.stamp.evaluate('imdb');
    t.setKey('k2'); // o fetch trouxe itens durante o ciclo
    expect(t.stamp.settle()).toBe(true);
    expect(t.stamp.fresh()).toBe(false);
  });
  it('IMDb desligado não exige avaliação; antes do boot a marca é considerada vigente', () => {
    const t = setup();
    t.imdb.meta.auto = false;
    t.begin(); t.stamp.evaluate('tmdb');
    expect(t.stamp.settle()).toBe(true);
    t.setReady(false);
    expect(t.stamp.fresh()).toBe(true);
  });
});

describe('atualização ao abrir', () => {
  it('uma vez por abertura; app residente que volta depois de oculto renova', () => {
    const opened = 5_000_000;
    expect(effectiveRefreshHours(REFRESH_ON_OPEN, (opened - 1000) / 1000, opened)).toBe(REFRESH_ON_OPEN);
    expect(effectiveRefreshHours(REFRESH_ON_OPEN, (opened + 1000) / 1000, opened)).toBe(0);
    expect(effectiveRefreshHours(24, (opened + 1000) / 1000, opened)).toBe(24);
    expect(isReopen(0, opened)).toBe(false);
    expect(isReopen(opened, opened + 9 * 60_000)).toBe(false);
    expect(isReopen(opened, opened + 10 * 60_000)).toBe(true);
    // depois de renovar a abertura, a mesma atualização antiga volta a valer
    const reopened = opened + 3_600_000;
    expect(effectiveRefreshHours(REFRESH_ON_OPEN, (opened + 1000) / 1000, reopened)).toBe(REFRESH_ON_OPEN);
  });
  it('todos os caminhos que criam fonte usam "ao abrir" (relay, demo, DEV, teste)', () => {
    for (const f of ['src/ui/app.ts', 'src/ui/screens/onboarding.ts', 'src/core/devbootstrap.ts', 'src/ui/screens/settings.ts']) {
      const src = readFileSync(f, 'utf8');
      expect(src, f).not.toMatch(/refresh_hours:\s*(null|12)\b/);
      expect(src, f).not.toMatch(/refresh_hours:\s*24\b/);
    }
    expect(readFileSync('src/ui/app.ts', 'utf8')).toMatch(/refresh_hours: REFRESH_ON_OPEN/);
  });
});
