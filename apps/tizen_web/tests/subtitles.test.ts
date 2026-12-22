// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import { DEFAULT_SUBTITLE_STYLE, SubtitleQueue, subtitleCss, effectiveSubtitleDelay, safeSubtitleMarkup } from '../src/core/subtitles';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const core = new Engine();

describe('legendas', () => {
  it('desloca os tempos e limita o atraso a cinco segundos', () => {
    const q = new SubtitleQueue(core); q.add({ text: 'Olá', startMs: 10000, endMs: 12000 });
    expect(q.textAt(10500, 1000)).toBe(''); expect(q.textAt(11000, 1000)).toBe('Olá');
    expect(q.textAt(9500, -500)).toBe('Olá'); expect(q.textAt(17000, 9000)).toBe('');
    q.clear(); expect(q.textAt(11000, 1000)).toBe('');
  });
  it('deduplica e descarta as falas mais antigas além de 200', () => {
    const q = new SubtitleQueue(core);
    for (let i = 0; i <= 200; i++) q.add({ text: String(i), startMs: i * 1000, endMs: i * 1000 + 900 });
    q.add({ text: '200', startMs: 200000, endMs: 200900 });
    expect(q.textAt(100, 0)).toBe('');
    expect(q.textAt(200100, 0)).toBe('200');
  });
  it('mantém filas independentes e limpa sem recriar a ponte', () => {
    const a = new SubtitleQueue(core), b = new SubtitleQueue(core);
    a.add({ text: 'A', startMs: 0, endMs: 1000 });
    b.add({ text: 'B', startMs: 0, endMs: 1000 });
    a.clear();
    expect(a.textAt(500, 0)).toBe('');
    expect(b.textAt(500, 0)).toBe('B');
    a.add({ text: 'C', startMs: 0, endMs: 1000 });
    expect(a.textAt(500, 0)).toBe('C');
  });
  it('mapeia tamanho, cor, fundo e posição', () => {
    expect(subtitleCss(DEFAULT_SUBTITLE_STYLE)).toMatchObject({ fontSize: '42px', color: '#fff', bottom: '10%' });
    expect(subtitleCss({ size: 'xl', color: 'cyan', background: 'box', high: true })).toMatchObject({ fontSize: '68px', color: '#00ffff', background: 'rgba(0,0,0,.7)', bottom: '25%' });
    expect(subtitleCss({ size: 's', color: 'yellow', background: 'none', high: false }).textShadow).toBe('none');
  });
  it('não perde fala de 2,5 s com atraso de -3 s no AVPlay', () => {
    const q = new SubtitleQueue(core); q.add({ text: 'Fala', startMs: 10000, endMs: 12500 });
    expect(q.textAt(10000, effectiveSubtitleDelay(core, -3000, 'avplay'))).toBe('Fala');
    expect(q.textAt(7000, effectiveSubtitleDelay(core, -3000, 'html5'))).toBe('Fala');
  });
  it('aceita somente marcação simples e escapa conteúdo hostil', () => {
    expect(safeSubtitleMarkup('<i>Oi</i><br><b>sim</b><img src=x onerror=alert(1)>')).toBe('<i>Oi</i><br><b>sim</b>&lt;img src=x onerror=alert(1)&gt;');
    expect(safeSubtitleMarkup('<i onclick=x>Oi</i><script>x</script>')).toBe('&lt;i onclick=x&gt;Oi</i>&lt;script&gt;x&lt;/script&gt;');
  });
});
