// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Tema visual da interface (escuro padrão, claro com contraste AA ou automático pelo sistema). */

export type ThemePref = 'dark' | 'light' | 'auto';
export type EffectiveTheme = 'dark' | 'light';

export const THEME_PREFS: ThemePref[] = ['dark', 'light', 'auto'];

export function resolveTheme(pref: ThemePref, prefersLight: boolean): EffectiveTheme {
  if (pref === 'light') return 'light';
  if (pref === 'dark') return 'dark';
  return prefersLight ? 'light' : 'dark';
}

export function systemPrefersLight(): boolean {
  try {
    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      return window.matchMedia('(prefers-color-scheme: light)').matches;
    }
  } catch {
    /* fallback escuro */
  }
  return false;
}

export function applyTheme(pref: ThemePref): EffectiveTheme {
  const eff = resolveTheme(pref, systemPrefersLight());
  if (typeof document !== 'undefined') {
    document.body?.classList.toggle('theme-light', eff === 'light');
    document.documentElement?.setAttribute('data-theme', eff);
  }
  return eff;
}

export function watchSystemTheme(onChange: () => void): () => void {
  try {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return () => undefined;
    const mq = window.matchMedia('(prefers-color-scheme: light)');
    const handler = () => onChange();
    if (typeof mq.addEventListener === 'function') {
      mq.addEventListener('change', handler);
      return () => mq.removeEventListener('change', handler);
    }
    if (typeof mq.addListener === 'function') {
      mq.addListener(handler);
      return () => mq.removeListener(handler);
    }
  } catch {
    /* ignorado */
  }
  return () => undefined;
}
