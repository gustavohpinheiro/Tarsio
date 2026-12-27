// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Celular e tablet. O casco Android marca `<html class="touch">` quando o aparelho não é TV; em tela estreita ou baixa
 * entra também `mobile` (mais `mobile-portrait` ou `mobile-land`): o palco passa a ser a própria janela, sem escala, e
 * as listas acompanham o contêiner. Na TV e no computador nada disto se aplica.
 */
import { isDesktopUi } from './desktopmode';

/** `stage`: o palco 1920x1080 escalado (tablet deitado). */
export type LayoutKind = 'stage' | 'portrait' | 'landscape';

/** Abaixo desta altura (px CSS) o palco escalado deixa textos e botões pequenos demais para o dedo. */
export const MIN_STAGE_HEIGHT = 600;

export function layoutKind(w: number, h: number): LayoutKind {
  if (h > w) return 'portrait';
  return h < MIN_STAGE_HEIGHT ? 'landscape' : 'stage';
}

function has(name: string): boolean {
  return typeof document !== 'undefined' && !!document.documentElement?.classList?.contains?.(name);
}

export const isTouchUi = (): boolean => has('touch');
export const isMobileUi = (): boolean => has('mobile');
export const isPortraitMobileUi = (): boolean => has('mobile-portrait');
export const isTabletUi = (): boolean => {
  if (!isTouchUi()) return false;
  if (has('tablet') || !isMobileUi()) return true;
  return typeof window !== 'undefined' && (window.innerWidth || 0) >= 600 && (has('mobile-portrait') || (window.innerHeight || 0) >= 600);
};
/** Vistas que medem o contêiner em vez de usar as medidas fixas do palco. */
export const isFluidUi = (): boolean => isDesktopUi() || isMobileUi();

/** No player as barras do sistema somem (voltam com o gesto da borda e ao sair). Só celular e tablet. */
export function setImmersive(on: boolean): void {
  if (!isTouchUi()) return;
  (window as unknown as { TarsioWindow?: { immersive(on: boolean): void } }).TarsioWindow?.immersive(on);
}

export function applyLayoutKind(kind: LayoutKind): void {
  const cl = document.documentElement.classList;
  cl.toggle('mobile', kind !== 'stage');
  cl.toggle('mobile-portrait', kind === 'portrait');
  cl.toggle('mobile-land', kind === 'landscape');
}
