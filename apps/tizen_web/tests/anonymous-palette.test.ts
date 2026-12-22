// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';

const css = readFileSync(new URL('../src/ui/styles.css', import.meta.url), 'utf8');
function block(selector: string): Record<string, string> {
  const start = css.indexOf(selector + ' {');
  expect(start).toBeGreaterThanOrEqual(0);
  const body = css.slice(start, css.indexOf('}', start));
  return Object.fromEntries(Array.from(body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g), m => [m[1], m[2].trim()]));
}
function luminance(hex: string): number {
  const rgb = hex.slice(1).match(/../g)!.map(x => parseInt(x, 16) / 255).map(x => x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4);
  return .2126 * rgb[0] + .7152 * rgb[1] + .0722 * rgb[2];
}
function contrast(a: string, b: string): number {
  const values = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (values[1] + .05) / (values[0] + .05);
}

describe('paleta anônima', () => {
  for (const selector of ['body.anonymous', 'body.theme-light.anonymous']) {
    it(`${selector} redefine superfícies e mantém contraste AA`, () => {
      const palette = block(selector);
      for (const key of ['--bg', '--panel', '--raised', '--line', '--text', '--muted', '--app-gradient', '--surface-gradient', '--menu-gradient', '--surface-border', '--hero-fade', '--detail-fade', '--media-placeholder', '--preview-background', '--overlay-bg', '--quality-surface']) expect(palette[key], key).toBeTruthy();
      for (const key of Object.keys(block(':root')).filter(k => k.startsWith('--palette-'))) expect(palette[key], key).toBeTruthy();
      const backgrounds = ['--bg', '--panel', '--raised'].map(k => palette[k]);
      for (const key of ['--surface-gradient', '--menu-gradient', '--app-gradient']) backgrounds.push(...(palette[key].match(/#[0-9a-fA-F]{6}\b/g) || []));
      for (const text of ['--text', '--muted']) for (const bg of backgrounds) expect(contrast(palette[text], bg), `${text} em ${bg}`).toBeGreaterThanOrEqual(4.5);
    });
  }
});
