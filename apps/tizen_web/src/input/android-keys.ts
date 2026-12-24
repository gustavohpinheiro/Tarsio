// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Teclas do controle no casco Android (WebView). O D-pad, o OK e os dígitos o WebView já entrega como
 * `keydown` normal; as demais (Voltar, mídia, cores, canal, info, guia, menu) o Android não passa
 * à página, então o casco as repassa por `window.__tnKey(código)` com o código que o perfil
 * `android` de `keys.ts` (e o mapa geral) já conhece. Devolve `true` se a UI tratou a tecla
 * (`preventDefault`); `false` no Voltar da raiz faz o casco fechar a Activity.
 */

export function dispatchLogicalCode(code: number): boolean {
  const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true });
  Object.defineProperty(e, 'keyCode', { get: () => code });
  Object.defineProperty(e, 'which', { get: () => code });
  window.dispatchEvent(e);
  return e.defaultPrevented;
}

/**
 * A WebView do Android TV mantém um ponteiro invisível sob a navegação por setas: quando a tela troca,
 * o item que fica embaixo dele recebe `mouseenter` e o menu lateral rouba o foco. Enquanto não houver
 * um `mousemove` de verdade (mouse ligado ao aparelho), o hover é ignorado; o clique continua valendo.
 */
export function ignoreHoverWithoutMouse(target: Pick<Window, 'addEventListener'>): void {
  let mouse = false;
  target.addEventListener('mousemove', () => { mouse = true; }, true);
  for (const type of ['mouseenter', 'mouseover']) {
    target.addEventListener(type, (e) => { if (!mouse) e.stopPropagation(); }, true);
  }
}

export function installAndroidKeys(): void {
  const w = window as unknown as { TarsioNative?: unknown; __tnKey?: (code: number) => boolean };
  if (!w.TarsioNative) return;
  w.__tnKey = dispatchLogicalCode;
  ignoreHoverWithoutMouse(window);
  document.documentElement.classList.add('android-shell');
  // o WebView encolhe a página para caber o palco de 1920 px; fixa o viewport em 1:1 (o palco escala por CSS)
  document.querySelector('meta[name=viewport]')?.setAttribute('content', 'width=device-width, initial-scale=1, minimum-scale=1, maximum-scale=1, user-scalable=no');
}
