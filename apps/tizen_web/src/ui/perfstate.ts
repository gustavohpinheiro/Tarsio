// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Perfil de desempenho ativo (Modo leve, economia ou normal), compartilhado pela UI. */
import { perfProfile, type PerfProfile } from '../core/perf';
import { images } from './img';

let light = false;
let economy = false;
let current: PerfProfile = perfProfile(false);

export function profile(): PerfProfile {
  return current;
}

function apply(): void {
  current = perfProfile(light, economy);
  images.configure(current.imgConcurrency, current.imgCache);
}

export function setLight(on: boolean): void {
  light = on;
  apply();
  if (typeof document !== 'undefined') document.body?.classList.toggle('light', on);
}

/** Aparelho com pouca RAM (informado pelo casco nativo, antes de a interface ser criada). */
export function setEconomy(on: boolean): void {
  economy = on;
  apply();
  if (typeof document !== 'undefined') document.body?.classList.toggle('economy', on);
}
