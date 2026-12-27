// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { expect, it, vi } from 'vitest';

interface Fake { cls: string; style: Record<string, string>; kids: Fake[]; appendChild(child: Fake): void }
const fake = vi.hoisted(() => (_tag: string, props?: { class?: string }) => {
  const node = { cls: props?.class ?? '', style: {}, kids: [] as any[], appendChild(child: any) { this.kids.push(child); } };
  return node;
});

vi.mock('../src/ui/dom', async (load) => ({
  ...(await load<object>()),
  h: fake,
  clear: () => {},
}));

import { GuideScreen } from '../src/ui/screens/guide';

const linesIn = (node: Fake): Fake[] => [...(node.cls === 'now-line' ? [node] : []), ...node.kids.flatMap(linesIn)];

function rowLines(winStart: number): Fake[] {
  const screen = Object.create(GuideScreen.prototype) as any;
  Object.assign(screen, {
    head: fake('div'), winStart, view: { focusIndex: -1 }, programmes: () => [],
    ctx: { nowSec: () => 1800 }, slotsW: 1180, windowMin: 180,
  });
  screen.drawHead();
  const row = { ...fake('div'), className: '', textContent: '' };
  screen.renderRow(row, { id: 'c1', n: 1, name: 'Canal' });
  return linesIn(row);
}

it('cada linha do guia desenha o seu trecho da linha de agora, que assim acaba no último canal', () => {
  expect(rowLines(0)).toHaveLength(1);
  expect(parseFloat(rowLines(0)[0].style.left)).toBeGreaterThan(0);
  expect(rowLines(100000)).toHaveLength(0);
});

it('a linha de agora fica acima do fundo dos programas e abaixo do texto', () => {
  const css = readFileSync('src/ui/styles.css', 'utf8');
  const z = (selector: string): string | undefined =>
    new RegExp(`(?:^|\\n)${selector.replace(/[.*>]/g, '\\$&')} \\{[^}]*z-index: (\\w+)`).exec(css)?.[1];
  expect(z('.now-line')).toBe('1');
  expect(z('.slot > *')).toBe('2');
  // um z-index no programa focado levaria o fundo dele para cima da linha
  expect(z('.slot.focus')).toBe('auto');
});
