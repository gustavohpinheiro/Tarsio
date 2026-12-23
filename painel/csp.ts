// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Política do painel publicado: só a própria origem, o núcleo WebAssembly e o servidor configurado no build. */
export function contentSecurityPolicy(relayUrl: string): string {
  let relay = '';
  try {
    relay = relayUrl ? ' ' + new URL(relayUrl).origin : '';
  } catch {
    /* endereço inválido: o painel já avisa que não há servidor */
  }
  return [
    "default-src 'none'",
    "script-src 'self' 'wasm-unsafe-eval'",
    "style-src 'self'",
    "img-src 'self' data:",
    "font-src 'self'",
    `connect-src 'self'${relay}`,
    "base-uri 'none'",
    "form-action 'none'",
    "object-src 'none'",
  ].join('; ');
}
