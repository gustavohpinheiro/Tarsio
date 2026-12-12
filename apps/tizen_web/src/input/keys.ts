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
export function mapKey(e: KeyLike): LogicalKey | null {
  const m = CODE_MAP[e.keyCode];
  if (m) return m;
  return null;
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
export function registerTizenKeys(tizen: TizenInput | undefined = (globalThis as { tizen?: TizenInput }).tizen): number {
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
