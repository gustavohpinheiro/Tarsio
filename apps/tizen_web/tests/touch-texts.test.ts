// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Textos de celular e tablet: sem controle remoto. */
import { afterEach, describe, expect, it } from 'vitest';
import { hasKey, overrideStrings, setLang, tr } from '../src/ui/strings';
import { TOUCH_STRINGS } from '../src/ui/touch-strings';

afterEach(() => { overrideStrings({}); setLang('pt-BR'); });

describe('textos de toque', () => {
  it('só trocam textos que existem', () => {
    for (const key of Object.keys(TOUCH_STRINGS)) expect(hasKey(key), key).toBe(true);
  });
  it('não falam em OK nem em teclas coloridas, nos três idiomas', () => {
    const remote = /\bOK\b|Amarelo|Vermelho|Azul|Verde|Yellow|\bRed\b|Blue|Green|Amarillo|Rojo|▲|▼|◀|▶/i;
    for (const [key, row] of Object.entries(TOUCH_STRINGS)) for (const text of row) expect(text, key).not.toMatch(remote);
  });
  it('valem quando instalados', () => {
    overrideStrings(TOUCH_STRINGS);
    setLang('pt-BR');
    expect(tr('home.hint')).toBe('Toque num título para abrir');
    setLang('en');
    expect(tr('live.press_ok')).toContain('Tap a channel');
  });
});
