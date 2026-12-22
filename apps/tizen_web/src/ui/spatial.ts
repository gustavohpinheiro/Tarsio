// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export interface SpatialRect { left: number; right: number; top: number; }

/** Próxima linha na direção pedida, escolhendo o centro horizontal mais próximo. */
export function verticalNeighbor(rects: SpatialRect[], current: number, direction: 'up' | 'down'): number {
  const origin = rects[current];
  if (!origin) return -1;
  const center = (origin.left + origin.right) / 2;
  let best = -1, row = Infinity, distance = Infinity;
  rects.forEach((r, i) => {
    if (i === current) return;
    const delta = direction === 'down' ? r.top - origin.top : origin.top - r.top;
    if (delta < 2) return;
    const d = Math.abs((r.left + r.right) / 2 - center);
    if (delta < row - 2 || (Math.abs(delta - row) <= 2 && d < distance)) {
      best = i; row = delta; distance = d;
    }
  });
  return best;
}

export function verticalElement(elements: HTMLElement[], current: number, direction: 'up' | 'down'): number {
  if (elements.some(el => typeof el.getBoundingClientRect !== 'function')) return -1;
  return verticalNeighbor(elements.map(el => el.getBoundingClientRect()), current, direction);
}
