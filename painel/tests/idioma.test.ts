// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { chooseLang, detectLang, getLang, setLang } from '../src/i18n';

afterEach(() => vi.unstubAllGlobals());

describe('Idioma', () => {
  const stubNav = (languages: string[]) => vi.stubGlobal('navigator', { languages, language: languages[0] });
  const stubStorage = () => {
    const map = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => void map.set(k, v),
    });
  };

  it('follows the saved choice, then the browser list, then English', () => {
    stubStorage();
    stubNav(['pt-PT']);
    expect(detectLang()).toBe('pt');
    stubNav(['es-AR', 'en']);
    expect(detectLang()).toBe('es');
    stubNav(['fr-FR', 'pt-BR']);
    expect(detectLang()).toBe('pt');
    stubNav(['de-DE']);
    expect(detectLang()).toBe('en');
    // Detectar não grava escolha; escolher grava.
    setLang(detectLang());
    stubNav(['es']);
    expect(detectLang()).toBe('es');
    chooseLang('pt');
    expect(getLang()).toBe('pt');
    expect(detectLang()).toBe('pt');
  });

  it('keeps <html lang> in step', () => {
    const documentElement = { lang: '' };
    vi.stubGlobal('document', { documentElement });
    setLang('pt');
    expect(documentElement.lang).toBe('pt-BR');
    setLang('es');
    expect(documentElement.lang).toBe('es');
  });
});
