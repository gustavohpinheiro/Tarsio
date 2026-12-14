/** Incremento em milissegundos para repeticoes consecutivas. */
export function seekStep(repetitions: number): number {
  return [10000, 30000, 60000, 120000, 300000][Math.min(4, Math.max(0, Math.floor(repetitions / 3)))];
}
