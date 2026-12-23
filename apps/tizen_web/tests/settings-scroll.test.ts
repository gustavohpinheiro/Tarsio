// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { SettingsScreen, scrollPositionForFocus, scrollbarMetrics } from '../src/ui/screens/settings';

describe('rolagem de configurações', () => {
  it('mantém a linha e a borda de foco visíveis', () => {
    expect(scrollPositionForFocus(0, 300, 400, 72)).toBe(178);
    expect(scrollPositionForFocus(178, 300, 100, 72)).toBe(94);
    expect(scrollPositionForFocus(94, 300, 150, 72)).toBe(94);
  });
  it('dimensiona e posiciona a barra proporcionalmente', () => {
    expect(scrollbarMetrics(300, 600, 150)).toEqual({ size: 150, top: 75 });
  });
  it('na última linha acionável vai até o fim, para mostrar as notas abaixo', () => {
    const reveal = (rowIdx: number, tail: number) => {
      const screen = Object.create(SettingsScreen.prototype) as any;
      Object.assign(screen, { area: 'rows', rowIdx, rows: [{ run() {} }, { run() {} }, { note: true }] });
      let scroll = 0;
      const viewport = { offsetTop: 0, clientHeight: 300, scrollHeight: 400 + tail,
        get scrollTop() { return scroll; }, set scrollTop(value: number) { scroll = Math.max(0, Math.min(value, this.scrollHeight - 300)); } };
      screen.reveal(viewport, { offsetTop: 300, offsetHeight: 72 });
      return scroll;
    };
    expect(reveal(1, 100)).toBe(200);
    // com linha acionável depois, só o bastante para a focada ficar acima da faixa
    expect(reveal(0, 100)).toBe(154);
    // uma cauda maior que a tela não empurra a linha focada para fora
    expect(reveal(1, 900)).toBe(300);
  });
});
