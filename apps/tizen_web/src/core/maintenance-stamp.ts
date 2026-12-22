// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Marca persistida da conferência de capas/casamento de notas.
 * Só é gravada quando a conferência foi de fato avaliada e terminou limpa ou vazia;
 * se não pôde começar (sem ócio, player aberto, espera por falha...) não se carimba.
 */
import type { AutoOutcome } from '../types';

export const MAINT_STAMP_KEY = 'maint_stamp';
export const MAINT_STAMP_TTL_SEC = 7 * 86400;

export interface MaintProbe {
  state: { running: boolean; error: string | null };
  meta: { auto: boolean };
  autoOutcome: AutoOutcome;
  hasResume(): boolean;
  isAutoPending(): boolean;
}

export interface MaintStore {
  load<T>(key: string, fallback: T): T;
  save(key: string, value: unknown): unknown;
}

export class MaintenanceStamp {
  private startKey = '';
  private evaluated = { imdb: false, tmdb: false };

  constructor(
    private readonly d: { store: MaintStore; key: () => string; nowSec: () => number; ready: () => boolean; imdb: MaintProbe; tmdb: MaintProbe },
  ) {}

  /** A última conferência concluída vale para esta playlist/opções por até 7 dias. */
  fresh(): boolean {
    if (!this.d.ready()) return true;
    const stamp = this.d.store.load<{ key: string; at: number } | null>(MAINT_STAMP_KEY, null);
    return !!stamp && stamp.key === this.d.key() && this.d.nowSec() - stamp.at < MAINT_STAMP_TTL_SEC;
  }

  /** Início de um ciclo: a chave vale a do começo (uma playlist que muda no meio invalida a marca). */
  begin(): void {
    this.startKey = this.d.key();
    this.evaluated = { imdb: false, tmdb: false };
    this.d.imdb.autoOutcome = 'blocked';
    this.d.tmdb.autoOutcome = 'blocked';
  }

  evaluate(which: 'imdb' | 'tmdb'): void { this.evaluated[which] = true; }

  /** Grava a marca se o ciclo avaliou tudo e nada ficou bloqueado, em andamento ou com erro. */
  settle(): boolean {
    const { imdb, tmdb } = this.d;
    if (!this.startKey || !this.d.ready()) return false;
    if (imdb.state.running || tmdb.state.running || imdb.isAutoPending() || tmdb.isAutoPending()) return false;
    if (imdb.hasResume() || tmdb.hasResume() || imdb.state.error || tmdb.state.error) return false;
    const ok = (p: MaintProbe, done: boolean) => !p.meta.auto && p === imdb ? true : done && (p.autoOutcome === 'empty' || p.autoOutcome === 'started');
    if (!ok(imdb, this.evaluated.imdb) || !ok(tmdb, this.evaluated.tmdb)) return false;
    this.d.store.save(MAINT_STAMP_KEY, { key: this.startKey, at: this.d.nowSec() });
    this.startKey = '';
    return true;
  }
}
