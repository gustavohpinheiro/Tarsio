// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Rolagem com o dedo das vistas que rolam por `transform` (lista virtual, fileiras), com inércia. */

/** Movimento (px de tela) a partir do qual o toque vira arrasto e deixa de ser um toque no item. */
export const DRAG_SLOP = 8;
const FRICTION = 0.94;
const MIN_SPEED = 0.6;

export interface DragHandlers {
  /** Desloca o conteúdo; positivo avança (dedo para cima ou para a esquerda). `false` = já está na ponta. */
  move(delta: number): boolean | void;
  /** Fim do arrasto, com o total percorrido; usado por quem anda de fileira em fileira. */
  end?(total: number): void;
  /** Sem inércia (o `end` decide o que fazer). */
  noFling?: boolean;
}

export function dragScroll(el: HTMLElement, axis: 'x' | 'y', on: DragHandlers): void {
  let id: number | null = null;
  let startX = 0;
  let startY = 0;
  let last = 0;
  let total = 0;
  let speed = 0;
  let dragging = false;
  let swallow = false;
  let swallowTimer: ReturnType<typeof setTimeout> | undefined;
  let frame = 0;

  const clearSwallowTimer = () => {
    if (swallowTimer !== undefined) {
      clearTimeout(swallowTimer);
      swallowTimer = undefined;
    }
  };

  const stop = () => { if (frame) cancelAnimationFrame(frame); frame = 0; };
  // o palco pode estar escalado: o conteúdo anda em px dele, o dedo em px da tela
  const scale = () => {
    const size = axis === 'x' ? el.offsetWidth : el.offsetHeight;
    const box = el.getBoundingClientRect();
    return size ? (axis === 'x' ? box.width : box.height) / size || 1 : 1;
  };

  el.addEventListener('pointerdown', (e) => {
    if (e.pointerType === 'mouse') {
      clearSwallowTimer();
      swallow = false;
      return;
    }
    if (id !== null) return;
    clearSwallowTimer();
    swallow = frame !== 0; // tocar para parar a inércia não abre o item
    stop();
    id = e.pointerId;
    startX = e.clientX;
    startY = e.clientY;
    last = axis === 'x' ? e.clientX : e.clientY;
    total = speed = 0;
    dragging = false;
  });
  el.addEventListener('pointermove', (e) => {
    if (e.pointerId !== id) return;
    const at = axis === 'x' ? e.clientX : e.clientY;
    if (!dragging) {
      const dx = Math.abs(e.clientX - startX);
      const dy = Math.abs(e.clientY - startY);
      if (Math.max(dx, dy) < DRAG_SLOP) return;
      // gesto no outro eixo: é de quem está por fora
      if (axis === 'x' ? dy > dx : dx > dy) { id = null; return; }
      dragging = true;
      el.setPointerCapture?.(e.pointerId);
    }
    const delta = (last - at) / scale();
    last = at;
    total += delta;
    speed = delta;
    on.move(delta);
  });
  const finish = (e: PointerEvent) => {
    if (e.pointerId !== id) return;
    id = null;
    if (!dragging) return;
    swallow = true;
    clearSwallowTimer();
    swallowTimer = setTimeout(() => { swallow = false; swallowTimer = undefined; }, 120);
    on.end?.(total);
    if (on.noFling || e.type === 'pointercancel') return;
    const step = () => {
      speed *= FRICTION;
      frame = Math.abs(speed) < MIN_SPEED || on.move(speed) === false ? 0 : requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
  };
  el.addEventListener('pointerup', finish);
  el.addEventListener('pointercancel', finish);
  el.addEventListener('click', (e) => {
    clearSwallowTimer();
    if (!swallow) return;
    swallow = false;
    e.stopPropagation();
    e.stopImmediatePropagation();
  }, true);
}
