// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Mapa de teclas lógicas (espelho de `src/input/keys.ts`) e gerador de evento JS para Tizen. */

export const TV_KEY_CODES = {
  left: 37,
  up: 38,
  right: 39,
  down: 40,
  ok: 13,
  enter: 13,
  back: 10009,
  return: 10009,
  exit: 10182,
  red: 403,
  green: 404,
  yellow: 405,
  blue: 406,
  play_pause: 10252,
  play: 415,
  pause: 19,
  stop: 413,
  ff: 417,
  rw: 412,
  ch_up: 427,
  ch_down: 428,
  info: 457,
  guide: 458,
  menu: 10133,
  '0': 48,
  '1': 49,
  '2': 50,
  '3': 51,
  '4': 52,
  '5': 53,
  '6': 54,
  '7': 55,
  '8': 56,
  '9': 57,
};

export function resolveKeyCode(name) {
  const key = String(name ?? '').trim().toLowerCase();
  return Object.prototype.hasOwnProperty.call(TV_KEY_CODES, key) ? TV_KEY_CODES[key] : null;
}

/**
 * Na Tizen 6.5, `Input.dispatchKeyEvent` do CDP não alcança o listener do app; o que funciona é
 * criar `KeyboardEvent('keydown')`, redefinir `keyCode` e `which` com `Object.defineProperty` e
 * despachar em `window`.
 */
export function buildKeyDispatchScript(keyCode) {
  const code = Number(keyCode);
  if (!Number.isInteger(code) || code <= 0) {
    throw new Error(`Código de tecla inválido: ${keyCode}`);
  }
  return (
    '(() => {' +
    " const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true });" +
    ` Object.defineProperty(e, 'keyCode', { get: () => ${code} });` +
    ` Object.defineProperty(e, 'which', { get: () => ${code} });` +
    ' window.dispatchEvent(e);' +
    ` return ${code};` +
    '})()'
  );
}
