// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Interface de computador: só a casca do computador marca `<html class="desktop">`. Na TV e no Android nada muda. */
export function isDesktopUi(): boolean {
  return typeof document !== 'undefined' && !!document.documentElement?.classList?.contains?.('desktop');
}

/**
 * Um duplo clique que começou em outra tela (abrir pelo cartão) não vale como clique nesta:
 * o segundo pausaria o que acabou de abrir e poderia mudar a tela cheia. Devolve o que zera a
 * contagem quando a tela volta a aparecer. Registre antes dos demais cliques do elemento.
 */
export function ignoreCarriedClicks(el: Pick<HTMLElement, 'addEventListener'>): () => void {
  let own = false;
  let carried = false;
  const swallow = (e: Event) => {
    e.stopPropagation();
    e.stopImmediatePropagation();
  };
  el.addEventListener('click', (e) => {
    carried = (e as MouseEvent).detail > 1 && !own;
    if (carried) swallow(e);
    else own = true;
  }, true);
  el.addEventListener('dblclick', (e) => {
    if (carried) swallow(e);
  }, true);
  return () => {
    own = false;
    carried = false;
  };
}

/** Chamadas da casca que o controle remoto não tem (janela, volume); `null` fora do app do computador. */
export function shellCall(method: string, ...args: unknown[]): unknown {
  const shell = typeof window === 'undefined' ? undefined : (window as unknown as { TarsioShell?: { call(m: string, a: unknown[]): unknown } }).TarsioShell;
  return shell ? shell.call(method, args) : null;
}
