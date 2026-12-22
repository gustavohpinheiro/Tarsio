// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Mapa de teclas: códigos do controle Samsung (Tizen) e do teclado do PC -> teclas lógicas.
 * A UI nunca olha `keyCode` diretamente.
 */

export type LogicalKey =
  | 'up'
  | 'down'
  | 'left'
  | 'right'
  | 'ok'
  | 'back'
  | 'exit'
  | 'red'
  | 'green'
  | 'yellow'
  | 'blue'
  | 'play_pause'
  | 'play'
  | 'pause'
  | 'stop'
  | 'ff'
  | 'rw'
  | 'ch_up'
  | 'ch_down'
  | 'info'
  | 'guide'
  | 'menu'
  | '0'
  | '1'
  | '2'
  | '3'
  | '4'
  | '5'
  | '6'
  | '7'
  | '8'
  | '9';

export const RETURN_CODE = 10009;
export const EXIT_CODE = 10182;

/** Códigos fixos do controle Samsung e do teclado. */
const CODE_MAP: Record<number, LogicalKey> = {
  37: 'left',
  38: 'up',
  39: 'right',
  40: 'down',
  13: 'ok',
  [RETURN_CODE]: 'back',
  461: 'back',
  8: 'back', // Backspace
  27: 'back', // Escape
  [EXIT_CODE]: 'exit',
  403: 'red',
  404: 'green',
  405: 'yellow',
  406: 'blue',
  112: 'red', // F1..F4 no teclado
  113: 'green',
  114: 'yellow',
  115: 'blue',
  10252: 'play_pause',
  415: 'play',
  19: 'pause',
  413: 'stop',
  417: 'ff',
  412: 'rw',
  427: 'ch_up',
  428: 'ch_down',
  33: 'ch_up', // PageUp/PageDown no PC
  34: 'ch_down',
  457: 'info',
  73: 'info', // tecla I
  458: 'guide',
  10073: 'guide', // ChannelList
  10133: 'menu',
  77: 'menu', // tecla M
  32: 'play_pause', // Espaço
};

for (let d = 0; d <= 9; d++) {
  CODE_MAP[48 + d] = String(d) as LogicalKey;
  CODE_MAP[96 + d] = String(d) as LogicalKey; // teclado numérico
}

export interface KeyLike {
  keyCode: number;
  key?: string;
}

/** Traduz um evento de teclado para tecla lógica (ou `null` se não mapeada). */
export type KeyProfile = 'tizen' | 'webos' | 'android' | 'pc';
export type KeyRules = Pick<import('../types').EngineApi, 'resolve_logical_key' | 'allow_key_remap' | 'key_profile'>;
export function detectKeyProfile(core: KeyRules, ua: string): KeyProfile {
  const env = typeof window === 'undefined' ? undefined : window as unknown as { tizen?: unknown; webOS?: unknown };
  return core.key_profile(ua, !!env?.tizen, !!env?.webOS) as KeyProfile;
}
/** Perfis usam códigos de navegador; o firmware pode omitir teclas físicas. */
const PROFILE_MAP: Record<KeyProfile, Record<number, LogicalKey>> = {
  tizen: { 10009: 'back', 10182: 'exit', 10252: 'play_pause', 10073: 'guide', 10133: 'menu' },
  webos: { 461: 'back', 415: 'play', 19: 'pause', 413: 'stop', 417: 'ff', 412: 'rw' },
  android: { 4: 'back', 85: 'play_pause', 86: 'stop', 87: 'ff', 88: 'rw', 89: 'rw', 90: 'ff' },
  pc: {},
};
export function defaultBindings(profile: KeyProfile = 'pc'): Record<number, LogicalKey> { return { ...CODE_MAP, ...PROFILE_MAP[profile] }; }
export function keyName(code: number): string {
  const names: Record<number, string> = { 37: '←', 38: '↑', 39: '→', 40: '↓', 13: 'OK', 8: 'Backspace', 27: 'Esc', 10009: 'Return', 461: 'Back', 4: 'Back', 112: 'F1', 113: 'F2', 114: 'F3', 115: 'F4', 32: 'Space', 33: 'PgUp', 34: 'PgDn', 73: 'I', 77: 'M', 403: '🔴', 404: '🟢', 405: '🟡', 406: '🔵', 10252: '▶❚❚', 415: '▶', 19: '❚❚', 413: '■', 417: '⏩', 412: '⏪', 427: 'CH+', 428: 'CH−', 457: 'Info', 458: 'Guide', 10133: 'Menu', 10182: 'Exit', 10073: 'Channel List', 85: '▶❚❚', 86: '■', 87: '⏩', 88: '⏪', 89: '⏪', 90: '⏩' };
  if (names[code]) return names[code];
  if (code >= 48 && code <= 57) return String(code - 48);
  if (code >= 96 && code <= 105) return `Num ${code - 96}`;
  if (code >= 65 && code <= 90) return String.fromCharCode(code);
  return `#${code}`;
}
export function isBackCode(code: number): boolean { return [8, 27, 10009, 461, 4].includes(code); }
/** Recusa conflitos: nunca remove uma tecla existente, especialmente as essenciais. */
export function remapKey(core: KeyRules, code: number, action: LogicalKey, overrides: Record<string, LogicalKey>, profile: KeyProfile): Record<string, LogicalKey> | null {
  const existing = mapKey(core, { keyCode: code }, overrides, profile);
  if (!core.allow_key_remap(Number.isInteger(code) && code > 0, isBackCode(code), existing ?? '', action)) return null;
  return { ...overrides, [String(code)]: action };
}
export function mapKey(core: KeyRules, e: KeyLike, overrides: Record<string, LogicalKey> = {}, profile: KeyProfile = 'pc'): LogicalKey | null {
  const base = PROFILE_MAP[profile][e.keyCode] || CODE_MAP[e.keyCode];
  return (core.resolve_logical_key(base || '', overrides[String(e.keyCode)] || '') || null) as LogicalKey | null;
}

export function isDigit(k: LogicalKey): boolean {
  return k.length === 1 && k >= '0' && k <= '9';
}

/** Nomes aceitos por `tizen.tvinputdevice.registerKey` para as teclas além das básicas. */
export const TIZEN_KEYS_TO_REGISTER = [
  'ColorF0Red',
  'ColorF1Green',
  'ColorF2Yellow',
  'ColorF3Blue',
  'MediaPlayPause',
  'MediaPlay',
  'MediaPause',
  'MediaStop',
  'MediaFastForward',
  'MediaRewind',
  'ChannelUp',
  'ChannelDown',
  'Info',
  'Menu',
  'Exit',
  'Guide',
  'ChannelList',
  '0',
  '1',
  '2',
  '3',
  '4',
  '5',
  '6',
  '7',
  '8',
  '9',
];

interface TizenInput {
  tvinputdevice?: { registerKey(name: string): void };
}

/** Registra as teclas extras no sistema (sem isto a TV não as entrega ao app). Devolve quantas registrou. */
export function registerTizenKeys(tizen: TizenInput | undefined = (typeof window !== 'undefined' ? (window as unknown as { tizen?: TizenInput }).tizen : undefined)): number {
  const dev = tizen && tizen.tvinputdevice;
  if (!dev) return 0;
  let n = 0;
  for (const k of TIZEN_KEYS_TO_REGISTER) {
    try {
      dev.registerKey(k);
      n++;
    } catch {
      /* tecla indisponível neste modelo */
    }
  }
  return n;
}
