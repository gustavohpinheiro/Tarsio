// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Medições do arranque visíveis no console e, em desenvolvimento, na ferramenta de inspeção. */
const start = performance.now();
const entries: { stage: string; ms: number }[] = [];
export function bootTime(): number { return performance.now(); }
export function bootMeasure(stage: string, from: number): void {
  const ms = Math.round((performance.now() - from) * 10) / 10;
  entries.push({ stage, ms });
  console.info(`[boot] etapa ${stage}: ${ms} ms`);
}
export function bootSummary(): { stage: string; ms: number }[] { return entries.slice(); }
export function bootStart(): number { return start; }
if (typeof window !== 'undefined' && (import.meta.env.DEV || __TN_TEST__)) (window as unknown as { __bootSummary: typeof bootSummary }).__bootSummary = bootSummary;

/** Estado observável das etapas de abertura. O rótulo é uma chave de tradução. */
export interface BootStage { id: string; label: string; status: 'running' | 'done' | 'error'; percent: number; activity?: number }
const stages = new Map<string, BootStage>();
const listeners = new Set<(stages: BootStage[]) => void>();
export function bootStages(): BootStage[] { return Array.from(stages.values(), stage => ({ ...stage })); }
export function subscribeBootStages(listener: (stages: BootStage[]) => void): () => void {
  listeners.add(listener);
  listener(bootStages());
  return () => { listeners.delete(listener); };
}
export function setBootStage(stage: BootStage): void {
  const value = { ...stage, percent: Math.max(0, Math.min(100, Math.floor(stage.percent))) };
  const previous = stages.get(stage.id);
  // a mesma etapa não anda para trás; 0 é o recomeço explícito
  if (previous && previous.label === value.label && previous.status === 'running' && value.status === 'running' && value.percent > 0) value.percent = Math.max(value.percent, previous.percent);
  if (previous && previous.label === value.label && previous.status === value.status && previous.percent === value.percent && previous.activity === value.activity) return;
  stages.set(stage.id, value);
  for (const listener of listeners) listener(bootStages());
}

/** Traduz eventos de progresso do Worker para o contrato já consumido pela abertura. */
export function bindWorkerBootProgress(worker: { subscribeProgress(listener: (event: { stage: string; percent: number }) => void): () => void }): () => void {
  return worker.subscribeProgress(event => {
    if (event.stage === 'catalog') setBootStage({ id: 'catalog', label: 'boot.catalog', status: 'running', percent: event.percent });
  });
}
