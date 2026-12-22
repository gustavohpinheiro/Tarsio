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

/** Com filtro ligado, muitos quadros perdidos em pouco tempo indicam que o aparelho não dá conta. */
export class DropGuard {
  private startedAt: number | null = null;
  private base: { at: number; dropped: number } | null = null;

  reset(): void { this.startedAt = null; this.base = null; }

  /** `dropped` é o contador acumulado do decodificador. `true` = desligar o filtro. */
  check(dropped: number, nowMs: number): boolean {
    if (this.startedAt === null) this.startedAt = nowMs;
    if (nowMs - this.startedAt < WARMUP_MS) return false;
    if (!this.base || dropped < this.base.dropped || nowMs - this.base.at >= WINDOW_MS) {
      this.base = { at: nowMs, dropped };
      return false;
    }
    return dropped - this.base.dropped > MAX_DROPPED;
  }
}
