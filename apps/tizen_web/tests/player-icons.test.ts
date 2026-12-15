import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { ICONS } from '../src/ui/dom';

describe('ícones do player', () => {
  it('atribui um desenho exclusivo a cada botão e coloca estatísticas antes de voltar', () => {
    const source = readFileSync(new URL('../src/ui/screens/player.ts', import.meta.url), 'utf8');
    const buttons = Array.from(source.matchAll(/\bmk\(tr\('[^']+'\), '([^']+)'/g), m => m[1]);
    expect(buttons.length).toBe(20);
    const drawings = buttons.map(name => ICONS[name]);
    expect(drawings.every(Boolean)).toBe(true);
    expect(new Set(drawings).size).toBe(drawings.length);
    expect(source).toMatch(/this\.btnRetry, btnStats, btnBack\)/);
  });
});
