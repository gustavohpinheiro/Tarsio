// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { ICONS } from '../src/ui/dom';

describe('ícones do player', () => {
  it('atribui um desenho exclusivo a cada botão e coloca estatísticas antes de voltar', () => {
    const source = readFileSync(new URL('../src/ui/screens/player.ts', import.meta.url), 'utf8');
    const buttons = Array.from(source.matchAll(/\bmk\(tr\('[^']+'\), '([^']+)'/g), m => m[1]);
    expect(buttons.length).toBe(23);
    const drawings = buttons.map(name => ICONS[name]);
    expect(drawings.every(Boolean)).toBe(true);
    expect(new Set(drawings).size).toBe(drawings.length);
    expect(source).toMatch(/this\.btnRetry, btnStats, btnBack\)/);
  });
  it('mantém desenhos diferentes nos controles Android e estatísticas antes de fechar', () => {
    const source = readFileSync(new URL('../../android_tv/app/src/main/kotlin/io/github/gustavohpinheiro/tarsio/ui/screens/DetailPlayerScreens.kt', import.meta.url), 'utf8');
    const osd = source.slice(source.indexOf('private fun Osd('), source.indexOf('private fun OptionsPanel('));
    const paths = Array.from(osd.matchAll(/iconPath = PlayerIcons\.(\w+)/g), m => m[1]);
    expect(paths.length).toBeGreaterThan(15);
    expect(new Set(paths).size).toBe(paths.length);
    expect(paths.slice(-2)).toEqual(['stats', 'back']);
  });

});
