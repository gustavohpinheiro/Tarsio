// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
// @ts-expect-error módulo sem declarações TypeScript
import { findBlobMethods } from '../scripts/compat-blob-source.mjs';
// O guarda é JavaScript executado diretamente pelo Node no empacotamento.
// @ts-expect-error módulo sem declarações TypeScript
import { incompatible, incompatibleBundle, incompatibleCss } from '../scripts/compat-chrome69.mjs';

describe('guarda Chromium 69', () => {
  it.each([
    'a{gap:2px}', 'a{inset:0}', 'a{aspect-ratio:2}', 'a{backdrop-filter:blur(2px)}',
    'a{width:clamp(1px,2vw,3px)}', 'a{width:min(1px,2px)}', 'a:focus-visible{}',
    ':is(.b){}', ':where(.b){}', 'Object.fromEntries(x)', 'x.matchAll(y)',
    'globalThis.crypto', 'Promise.allSettled(x)', 'queueMicrotask(f)', '[1,2].at(1)',
    'structuredClone(x)', 'x.replaceAll(a,b)', 'blob.arrayBuffer()', 'blob.text()', 'blob.stream()',
    'x.slice(0, 10).arrayBuffer()', 'Blob.prototype.stream',
  ])('rejeita %s', text => expect(incompatible(text)).toBeTruthy());
  it('aceita grid-gap, Math.min e catch sem binding, suportados pelo Chromium 69', () => {
    expect(incompatible('a{grid-gap:8px};const x={width:Math.min(1,2)};try{}catch{};({base:is(x)})')).toBeNull();
  });
  it('separa seletores CSS de objetos JavaScript minificados', () => {
    expect(incompatibleBundle('({base:is(x),x:Math.min(1,2),y:user.at(1)})')).toBeNull();
    expect(incompatibleBundle("h('div',{style:{display:'flex', gap:'20px'}})")).toBe('propriedade CSS');
    expect(incompatibleBundle('h("div",{style:{display:"flex",gap:"20px"}})')).toBe('propriedade CSS');
    expect(incompatibleBundle('h("div",{style:{gap:"2px"}})')).toBe('propriedade CSS');
    expect(incompatibleBundle('const rail={gap:22}')).toBeNull();
    expect(incompatibleCss('a:is(.x){}')).toBe('seletor CSS');
    expect(incompatibleCss('.botao.focus { outline: 3px solid red; }')).toBe('outline de foco');
    expect(incompatibleCss('input:focus { outline: none; }')).toBe(null);
    expect(incompatibleCss('.btn.focus { box-shadow: 0 0 0 3px red; }')).toBe('box-shadow de foco');
    expect(incompatibleCss('.btn.focus { box-shadow: none; }')).toBe(null);
    expect(incompatibleCss('.btn.focus::after { border: 3px solid red; }')).toBe('pseudo-elemento de foco');
    expect(incompatibleCss('.btn:focus:before { content: ""; }')).toBe('pseudo-elemento de foco');
    expect(incompatibleCss('.btn.focus { border-color: var(--accent); }')).toBe(null);
    expect(incompatibleCss('.focus-ring::after { box-shadow: 0 0 2px red; }')).toBe(null);
    expect(incompatibleCss('/* .btn.focus */ .other::after { box-shadow: 0 0 2px red; }')).toBe(null);
    expect(incompatibleBundle('const css=`a:where(.x){}/*$vite$:1*/`')).toBe('seletor CSS');
  });
  it('mantém o foco real na borda de três pixels do elemento', () => {
    const css = readFileSync(new URL('../src/ui/styles.css', import.meta.url), 'utf8');
    expect(incompatibleCss(css)).toBeNull();
    expect(css).toMatch(/\.focusable, body\.theme-light \.focusable[^{}]*\{\s*box-sizing: border-box; border: 3px solid transparent;/);
    expect(css).toMatch(/\.focusable\.focus[^{}]*\{\s*border-color: var\(--accent\)/);
    expect(css).toMatch(/body\.theme-light \.primary\.focus\s*\{\s*background: var\(--accent-dim\)/);
  });
  it('identifica métodos de Blob pelo tipo, preservando métodos de Response', () => {
    const dir = mkdtempSync(join(tmpdir(), 'tn-blob-guard-'));
    try {
      mkdirSync(join(dir, 'src'));
      writeFileSync(join(dir, 'tsconfig.json'), JSON.stringify({ compilerOptions: { target: 'es2020', lib: ['es2020', 'dom'] }, include: ['src'] }));
      writeFileSync(join(dir, 'src', 'test.ts'), 'declare const b: Blob; declare const r: Response; b.arrayBuffer(); b.text(); b.stream(); r.arrayBuffer(); r.text(); const a: number[] = []; a.at(0); const user = {at(n:number){return n}}; user.at(1);');
      const errors = findBlobMethods(dir) as string[];
      expect(errors).toHaveLength(4);
      expect(errors.join(' ')).toContain('Blob.arrayBuffer');
      expect(errors.join(' ')).toContain('Blob.text');
      expect(errors.join(' ')).toContain('Blob.stream');
      expect(errors.join(' ')).toContain('Array/String.at');
    } finally { rmSync(dir, { recursive: true, force: true }); }
  }, 30000);

});
