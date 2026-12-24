// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Celular e tablet: escolha do arranjo, e nada disso na TV. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { isFluidUi, isMobileUi, isTouchUi, layoutKind, setImmersive } from '../src/ui/touch';

afterEach(() => vi.unstubAllGlobals());

describe('arranjo por tamanho de janela', () => {
  it('em pé (celular, tablet, janela dividida) é o de uma coluna', () => {
    expect(layoutKind(411, 866)).toBe('portrait');
    expect(layoutKind(800, 1232)).toBe('portrait');
    expect(layoutKind(640, 776)).toBe('portrait');
  });
  it('celular deitado não usa o palco reduzido; tablet deitado usa', () => {
    expect(layoutKind(866, 387)).toBe('landscape');
    expect(layoutKind(1280, 752)).toBe('stage');
  });
});

it('sem a marca do casco (TV e computador) nada é de toque', () => {
  vi.stubGlobal('document', { documentElement: { classList: { contains: () => false } } });
  expect([isTouchUi(), isMobileUi(), isFluidUi()]).toEqual([false, false, false]);
});

it('as barras do sistema só são pedidas ao casco no toque', () => {
  const calls: boolean[] = [];
  let touch = false;
  vi.stubGlobal('window', { TarsioWindow: { immersive: (on: boolean) => calls.push(on) } });
  vi.stubGlobal('document', { documentElement: { classList: { contains: () => touch } } });
  setImmersive(true);
  touch = true;
  setImmersive(true);
  setImmersive(false);
  expect(calls).toEqual([true, false]);
});
