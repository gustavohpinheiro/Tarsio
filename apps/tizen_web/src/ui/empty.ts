// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Tela vazia: mascote, título curto e uma frase sobre o que fazer. */
import { h, LOGO_SVG } from './dom';

export function emptyState(title: string, body: string): HTMLElement {
  return h('div', { class: 'empty-state' },
    h('div', { class: 'empty-mascot', html: LOGO_SVG, attrs: { 'aria-hidden': 'true' } }),
    h('h2', { text: title }),
    h('p', { text: body }));
}
