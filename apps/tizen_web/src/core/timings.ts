// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Diagnóstico volátil, disponível apenas no pacote de teste; nunca registra dados da fonte. */
export interface TimingEntry { stage: string; ms: number; at?: number; count?: number; maxMs?: number }

let enabled = typeof __TN_TEST__ !== 'undefined' && !!__TN_TEST__;
export function timingsEnabled(): boolean { return enabled; }
const entries: TimingEntry[] = [];
if (enabled && typeof window !== 'undefined') {
  (window as unknown as { __tnTimings: TimingEntry[] }).__tnTimings = entries;
}
/** Usado no Worker, que não recebe as variáveis globais injetadas no HTML pelo Vite dev. */
export function enableWorkerTimings(): void { if (typeof window === 'undefined') enabled = true; }

export function recordTiming(stage: string, ms: number, count?: number, maxMs?: number): void {
  if (!enabled) return;
  if (entries.length >= 500) entries.shift();
  const entry = { stage, at: Math.round(performance.now() * 10) / 10, ms: Math.round(ms * 10) / 10, ...(count === undefined ? {} : { count, maxMs: Math.round((maxMs ?? 0) * 10) / 10 }) };
  entries.push(entry);
  if (typeof window === 'undefined' && typeof self !== 'undefined') self.postMessage({ type: 'timing', entry });
}

export async function timeAsync<T>(stage: string, run: () => Promise<T>): Promise<T> {
  if (!enabled) return run();
  const start = performance.now();
  recordTiming(stage + '.start', 0);
  try { return await run(); } finally { recordTiming(stage, performance.now() - start); }
}

/** Acumula chamadas frequentes sem produzir milhares de entradas ou guardar conteúdo. */
export class TimingSamples {
  private total = 0;
  private max = 0;
  private count = 0;
  sample<T>(run: () => T): T {
    if (!enabled) return run();
    const start = performance.now();
    try { return run(); } finally { const ms = performance.now() - start; this.total += ms; this.max = Math.max(this.max, ms); this.count++; }
  }
  flush(stage: string): void {
    if (this.count) recordTiming(stage, this.total, this.count, this.max);
    this.total = 0; this.max = 0; this.count = 0;
  }
}

/** Mede chamadas síncronas sem guardar argumentos ou conteúdo. */
export function timeSync<T>(stage: string, run: () => T): T {
  if (!enabled) return run();
  const start = performance.now();
  try { return run(); } finally {
    const ms = performance.now() - start;
    // Chamadas de alimentação são frequentes; preserve eventos relevantes no buffer.
    if ((!stage.endsWith('.step') && !stage.endsWith('.push')) || ms >= 8) recordTiming(stage, ms);
  }
}
