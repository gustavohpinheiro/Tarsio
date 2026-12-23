// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { BLOCK_H, CARD_H } from '../src/ui/screens/home';

const css = readFileSync('src/ui/styles.css', 'utf8');
const px = (selector: string, property: string): number => {
  const rule = new RegExp(`(?:^|\\n)${selector.replace(/\./g, '\\.')} \\{([^}]*)\\}`).exec(css)?.[1] ?? '';
  return Number(new RegExp(`(?:^|[\\s;])${property}: (\\d+)px`).exec(rule)?.[1]);
};

it('duas fileiras da Início, com a barra de rolagem, cabem na área visível', () => {
  expect(px('.rail-block', 'height')).toBe(BLOCK_H);

  const railHead = px('.rail-title', 'height') + 6; // margem abaixo do título
  const hrail = CARD_H + 28; // altura que o trilho horizontal se dá
  const barBottom = hrail - px('.rails-view .hrail-bar', 'bottom');
  expect(barBottom).toBeGreaterThanOrEqual(CARD_H + px('.hrail-bar', 'height'));
  expect(BLOCK_H + railHead + barBottom).toBeLessThanOrEqual(px('.home-has-summary .rails-view', 'height'));
  expect(railHead + hrail).toBeLessThanOrEqual(BLOCK_H);

  // margens da tela (40 em cima e embaixo), resumo (32 + 10) e destaque
  const top = 40 + 32 + 10 + px('.home-has-summary .hero', 'height') + px('.home-has-summary .rails-view', 'margin-top');
  expect(top + px('.home-has-summary .rails-view', 'height')).toBeLessThanOrEqual(1080 - 40);
});
