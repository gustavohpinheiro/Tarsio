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
if (import.meta.env.DEV || __TN_TEST__) (window as unknown as { __bootSummary: typeof bootSummary }).__bootSummary = bootSummary;
