// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro
import { afterEach, describe, expect, it, vi } from 'vitest';

afterEach(() => vi.unstubAllGlobals());

async function areaFor(classes: string[], width: number, height: number) {
  vi.resetModules();
  vi.stubGlobal('document', { documentElement: { classList: { contains: (name: string) => classes.includes(name) } } });
  const { playerArea } = await import('../src/ui/layout');
  return playerArea(width, height);
}

describe('área do vídeo em tela cheia', () => {
  it('no celular em pé fica em cima, em 16:9, com espaço para os controles embaixo', async () => {
    expect(await areaFor(['touch', 'mobile', 'mobile-portrait'], 411, 866)).toEqual({ x: 0, y: 40, w: 411, h: 231 });
  });

  it('deitado ocupa a janela toda', async () => {
    expect(await areaFor(['touch', 'mobile', 'mobile-land'], 866, 411)).toEqual({ x: 0, y: 0, w: 866, h: 411 });
  });
});
