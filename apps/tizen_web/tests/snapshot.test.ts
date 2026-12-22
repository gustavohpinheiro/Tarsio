// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import {
  effectiveZIndex,
  extractCssUrl,
  fitImageRects,
  fitTextEllipsis,
  isVisibleColor,
  shortenUrl,
  sortByPaintOrder,
  wrapTextLines,
} from '../src/devtools/snapshotCore';

describe('snapshot DOM->Canvas: partes puras', () => {
  const measure = (s: string) => s.length * 10;

  it('ordena filhos por z-index respeitando negativos, auto/0 e ordem do DOM', () => {
    const items = [
      { node: 'normal-1', zIndex: effectiveZIndex('auto', 'static', false), order: 0 },
      { node: 'foco', zIndex: effectiveZIndex('3', 'static', true), order: 1 },
      { node: 'bg', zIndex: effectiveZIndex('-1', 'absolute', false), order: 2 },
      { node: 'estatico-ignora-z', zIndex: effectiveZIndex('99', 'static', false), order: 3 },
      { node: 'player', zIndex: effectiveZIndex('5', 'absolute', false), order: 4 },
      { node: 'foco-2', zIndex: effectiveZIndex('3', 'relative', false), order: 5 },
    ];
    expect(sortByPaintOrder(items)).toEqual([
      'bg',
      'normal-1',
      'estatico-ignora-z',
      'foco',
      'foco-2',
      'player',
    ]);
  });

  it('quebra texto por largura e respeita quebras explícitas e palavras longas', () => {
    expect(wrapTextLines('Filme Bom de Ação', 90, measure)).toEqual(['Filme Bom', 'de Ação']);
    expect(wrapTextLines('Linha 1\nLinha 2', 200, measure)).toEqual(['Linha 1', 'Linha 2']);
    expect(wrapTextLines('ABCDEFGHIJ', 40, measure)).toEqual(['ABCD', 'EFGH', 'IJ']);
  });

  it('trunca com reticências em nowrap e maxLines', () => {
    expect(wrapTextLines('Título Muito Longo Aqui', 100, measure, { nowrap: true, ellipsis: true })).toEqual(['Título Mu…']);
    expect(wrapTextLines('Um Dois Três Quatro Cinco Seis', 80, measure, { maxLines: 2, ellipsis: true })).toEqual(['Um Dois', 'Três …']);
    expect(fitTextEllipsis('Curto', 100, measure)).toBe('Curto');
  });

  it('encurta URLs sem CORS para o retângulo de capa', () => {
    expect(shortenUrl('https://img.example.com/t/p/w500/poster_grande.jpg', 36)).toBe('img.example.com/…/poster_grande.jpg');
    expect(shortenUrl('http://a.b/c.png?token=123456', 36)).toBe('a.b/c.png');
    expect(shortenUrl('')).toBe('capa');
    expect(extractCssUrl('url("https://img.example/a.jpg")')).toBe('https://img.example/a.jpg');
    expect(extractCssUrl("url('http://x/b.png')")).toBe('http://x/b.png');
    expect(extractCssUrl('linear-gradient(to top, #000, #111)')).toBeNull();
  });

  it('detecta cores transparentes e calcula object-fit contain/cover', () => {
    expect(isVisibleColor('transparent')).toBe(false);
    expect(isVisibleColor('rgba(0, 0, 0, 0)')).toBe(false);
    expect(isVisibleColor('rgb(18, 20, 23)')).toBe(true);

    const contain = fitImageRects(200, 100, 0, 0, 100, 100, 'contain');
    expect(contain).toEqual({ sx: 0, sy: 0, sw: 200, sh: 100, dx: 0, dy: 25, dw: 100, dh: 50 });

    const cover = fitImageRects(200, 100, 0, 0, 100, 100, 'cover');
    expect(cover).toEqual({ sx: 50, sy: 0, sw: 100, sh: 100, dx: 0, dy: 0, dw: 100, dh: 100 });
  });
});
