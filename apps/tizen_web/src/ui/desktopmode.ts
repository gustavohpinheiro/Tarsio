// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Interface de computador: só a casca do computador marca `<html class="desktop">`. Na TV e no Android nada muda. */
export function isDesktopUi(): boolean {
  return typeof document !== 'undefined' && !!document.documentElement?.classList?.contains?.('desktop');
}

/** Chamadas da casca que o controle remoto não tem (janela, volume); `null` fora do app do computador. */
export function shellCall(method: string, ...args: unknown[]): unknown {
  const shell = typeof window === 'undefined' ? undefined : (window as unknown as { TarsioShell?: { call(m: string, a: unknown[]): unknown } }).TarsioShell;
  return shell ? shell.call(method, args) : null;
}
