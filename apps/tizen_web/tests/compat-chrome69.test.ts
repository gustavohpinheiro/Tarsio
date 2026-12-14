import { describe, expect, it } from 'vitest';
// O guarda é JavaScript executado diretamente pelo Node no empacotamento.
// @ts-expect-error módulo sem declarações TypeScript
import { incompatible } from '../scripts/compat-chrome69.mjs';

describe('guarda Chromium 69', () => {
  it.each([
    'a{gap:2px}', 'a{inset:0}', 'a{aspect-ratio:2}', 'a{backdrop-filter:blur(2px)}',
    'a{width:clamp(1px,2vw,3px)}', 'a{width:min(1px,2px)}', 'a:focus-visible{}',
    'a:is(.b){}', 'a:where(.b){}', 'Object.fromEntries(x)', 'x.matchAll(y)',
    'globalThis.crypto', 'Promise.allSettled(x)', 'queueMicrotask(f)', 'x.at(1)',
    'structuredClone(x)', 'x.replaceAll(a,b)',
  ])('rejeita %s', text => expect(incompatible(text)).toBeTruthy());
  it('aceita grid-gap, Math.min e catch sem binding, suportados pelo Chromium 69', () => {
    expect(incompatible('a{grid-gap:8px};const x={width:Math.min(1,2)};try{}catch{}')).toBeNull();
  });
});
