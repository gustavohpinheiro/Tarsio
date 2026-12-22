// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { scrollPositionForFocus, scrollbarMetrics } from '../src/ui/screens/settings';

describe('rolagem de configurações', () => {
  it('mantém a linha e a borda de foco visíveis', () => {
    expect(scrollPositionForFocus(0, 300, 400, 72)).toBe(178);
    expect(scrollPositionForFocus(178, 300, 100, 72)).toBe(94);
    expect(scrollPositionForFocus(94, 300, 150, 72)).toBe(94);
  });
  it('dimensiona e posiciona a barra proporcionalmente', () => {
    expect(scrollbarMetrics(300, 600, 150)).toEqual({ size: 150, top: 75 });
  });
});
