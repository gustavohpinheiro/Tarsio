/** Perfil de desempenho ativo (Modo leve ou normal), compartilhado pela UI. */
import { perfProfile, type PerfProfile } from '../core/perf';
import { images } from './img';

let current: PerfProfile = perfProfile(false);

export function profile(): PerfProfile {
  return current;
}

export function setLight(light: boolean): void {
  current = perfProfile(light);
  images.configure(current.imgConcurrency, current.imgCache);
  if (typeof document !== 'undefined') document.body?.classList.toggle('light', light);
}
