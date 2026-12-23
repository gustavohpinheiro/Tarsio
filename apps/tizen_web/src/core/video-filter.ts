// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Filtro de imagem do player. Em `normal` nada é aplicado em nenhuma plataforma. */
export type VideoFilter = 'normal' | 'bw' | 'sepia' | 'warm' | 'dim';

export const ALL_VIDEO_FILTERS: VideoFilter[] = ['normal', 'bw', 'sepia', 'warm', 'dim'];
/** AVPlay: o vídeo fica num plano de hardware atrás da página; só dá para sobrepor uma camada translúcida. */
export const OVERLAY_VIDEO_FILTERS: VideoFilter[] = ['normal', 'warm', 'dim'];

export const CSS_VIDEO_FILTER: Record<VideoFilter, string> = {
  normal: '',
  bw: 'grayscale(1)',
  sepia: 'sepia(1)',
  warm: 'sepia(0.35) saturate(1.15) hue-rotate(-8deg) brightness(0.95)',
  dim: 'brightness(0.6)',
};

export function isVideoFilter(value: unknown): value is VideoFilter {
  return typeof value === 'string' && (ALL_VIDEO_FILTERS as string[]).indexOf(value) >= 0;
}

const WARMUP_MS = 5000;
const WINDOW_MS = 10_000;
const MAX_DROPPED = 48;

/**
 * Com filtro ligado, muitos quadros perdidos em pouco tempo indicam que o aparelho não dá conta. O que ele já perdia
 * sem filtro (mesmo vídeo) não conta contra o filtro.
 */
export class DropGuard {
  private startedAt: number | null = null;
  private base: { at: number; dropped: number; filtered: boolean } | null = null;
  /** Quadros perdidos por janela antes de ligar o filtro. */
  private baseline = 0;

  /** Reabertura ou troca de filtro: recomeça a medir, mantendo o que se sabe do vídeo sem filtro. */
  reset(): void { this.startedAt = null; this.base = null; }

  /** Outro vídeo. */
  forget(): void { this.reset(); this.baseline = 0; }

  /** `dropped` é o contador acumulado do decodificador. `true` = desligar o filtro. */
  check(dropped: number, nowMs: number, filtered = true): boolean {
    if (this.startedAt === null) this.startedAt = nowMs;
    if (nowMs - this.startedAt < WARMUP_MS) return false;
    const base = this.base;
    if (!base || base.filtered !== filtered || dropped < base.dropped || nowMs - base.at >= WINDOW_MS) {
      if (base && !filtered && !base.filtered && dropped >= base.dropped) {
        this.baseline = (dropped - base.dropped) * WINDOW_MS / (nowMs - base.at);
      }
      this.base = { at: nowMs, dropped, filtered };
      return false;
    }
    return filtered && dropped - base.dropped > MAX_DROPPED + this.baseline;
  }
}
