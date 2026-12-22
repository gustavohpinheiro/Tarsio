// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Detecção de plataforma e ambiente (TV Samsung x navegador de desenvolvimento). */

import { isAndroidShell } from './net';

interface TizenWindow {
  tizen?: unknown;
  webapis?: { avplay?: unknown };
}

export function hasAvPlay(): boolean {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as TizenWindow | undefined;
  return !!(w && w.webapis && w.webapis.avplay);
}

export function isTizen(): boolean {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as TizenWindow | undefined;
  return !!(w && (w.tizen || hasAvPlay()));
}

/** `true` só no servidor de desenvolvimento Vite, fora da TV (as rotas de proxy só existem aí). */
export function isDevBrowser(): boolean {
  let dev = false;
  try {
    dev = !!import.meta.env?.DEV;
  } catch {
    dev = false;
  }
  return dev && !isTizen();
}

/**
 * TV com teclado do sistema aberto sob demanda (IME do Tizen, teclado do Android no WebView): o campo só recebe o foco de
 * digitação quando o usuário aperta OK. No navegador de PC o campo já fica em foco (o teclado físico digita direto).
 */
export function usesSystemKeyboard(): boolean {
  return isTizen() || isAndroidShell();
}
