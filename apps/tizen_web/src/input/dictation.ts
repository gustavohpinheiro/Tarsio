// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Ditado (voz -> texto) e teclado do sistema, iguais em todas as plataformas.
 *
 * O Tarsio nunca capta nem grava áudio: o reconhecimento é do sistema/fabricante e a página só recebe o
 * texto. Onde há um casco nativo com a ponte `window.TarsioVoice` (Android: RecognizerIntent ou
 * SpeechRecognizer), o botão de microfone da busca aparece; onde não há (Samsung/Tizen e navegador), ele
 * fica escondido: na TV Samsung o microfone vem do teclado do sistema (IME) aberto pelo `<input>` e os
 * comandos pela VoiceInteraction (`samsung-voice.ts`).
 *
 * Contrato da ponte (síncrona, como `TarsioCore`):
 *   available(): boolean                há um reconhecedor neste aparelho?
 *   start(id, lang): void               inicia; a resposta volta por `window.__tnVoice.onResult(id, status, texto)`
 *   cancel(): void                      desiste do pedido em andamento (opcional)
 *   showKeyboard(): void                abre o teclado do sistema para o `<input>` em foco (opcional)
 */

import type { Lang } from '../ui/strings';

export interface NativeVoice {
  available(): boolean;
  start(id: number, lang: string): void;
  cancel?(): void;
  showKeyboard?(): void;
}

export type DictationStatus = 'ok' | 'cancel' | 'unavailable' | 'denied' | 'error';

export interface DictationResult {
  status: DictationStatus;
  /** Texto reconhecido (vazio fora do `ok`). */
  text: string;
}

/** Parte de `window` que a ditado usa (injetável nos testes). */
export interface VoiceHost {
  TarsioVoice?: NativeVoice;
  __tnVoice?: { onResult?: (id: number, status: string, text: string) => void };
}

const STATUSES: DictationStatus[] = ['ok', 'cancel', 'unavailable', 'denied', 'error'];
/** Sem resposta do casco depois disso, o pedido é encerrado (o botão não fica preso). */
export const DICTATION_TIMEOUT_MS = 90_000;
/** Teto do texto ditado levado ao campo de busca. */
export const DICTATION_MAX_CHARS = 120;

function host(): VoiceHost | undefined {
  return typeof window === 'undefined' ? undefined : (window as unknown as VoiceHost);
}

export function nativeVoice(win: VoiceHost | undefined = host()): NativeVoice | null {
  try {
    const v = win?.TarsioVoice;
    return v && typeof v.available === 'function' && typeof v.start === 'function' ? v : null;
  } catch {
    return null;
  }
}

/** O botão de microfone só existe onde há reconhecedor (nunca lança). */
export function voiceSupported(win: VoiceHost | undefined = host()): boolean {
  const v = nativeVoice(win);
  if (!v) return false;
  try {
    return v.available() === true;
  } catch {
    return false;
  }
}

/** Etiqueta BCP 47 que o reconhecedor entende. */
export function langTag(lang: Lang): string {
  return lang === 'pt-BR' ? 'pt-BR' : lang === 'es' ? 'es-ES' : 'en-US';
}

/** Limpa o ditado: espaços colapsados, sem ponto final solto e com teto de tamanho. */
export function normalizeDictation(text: string): string {
  return String(text ?? '').replace(/\s+/g, ' ').trim().replace(/[.。]+$/, '').trim().slice(0, DICTATION_MAX_CHARS);
}

function parseStatus(s: string): DictationStatus {
  return (STATUSES as string[]).includes(s) ? (s as DictationStatus) : 'error';
}

let nextId = 1;
let pending: { id: number; done: (r: DictationResult) => void } | null = null;

/** Pede um ditado ao sistema. Um pedido novo encerra o anterior como `cancel`. Nunca rejeita. */
export function dictate(lang: Lang, win: VoiceHost | undefined = host(), timeoutMs = DICTATION_TIMEOUT_MS): Promise<DictationResult> {
  const v = nativeVoice(win);
  if (!win || !v) return Promise.resolve({ status: 'unavailable', text: '' });
  if (pending) pending.done({ status: 'cancel', text: '' });
  return new Promise<DictationResult>((resolve) => {
    const id = nextId++;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const done = (r: DictationResult): void => {
      if (!pending || pending.id !== id) return;
      pending = null;
      if (timer) clearTimeout(timer);
      resolve(r);
    };
    pending = { id, done };
    const callbacks = (win.__tnVoice ??= {});
    callbacks.onResult = (rid, status, text) => {
      if (!pending || pending.id !== Number(rid)) return; // resposta atrasada de um pedido já encerrado
      const st = parseStatus(String(status));
      const clean = st === 'ok' ? normalizeDictation(text) : '';
      pending.done(st === 'ok' && !clean ? { status: 'cancel', text: '' } : { status: st, text: clean });
    };
    timer = setTimeout(() => {
      try { v.cancel?.(); } catch { /* casco sem cancelamento */ }
      done({ status: 'error', text: '' });
    }, timeoutMs);
    try {
      v.start(id, langTag(lang));
    } catch {
      done({ status: 'error', text: '' });
    }
  });
}

/** Desiste do ditado em andamento (a tela da Busca saiu de cena, o app foi para segundo plano): avisa o casco e encerra como `cancel`. */
export function cancelDictation(win: VoiceHost | undefined = host()): void {
  if (!pending) return;
  try { nativeVoice(win)?.cancel?.(); } catch { /* casco sem cancelamento */ }
  pending?.done({ status: 'cancel', text: '' });
}

/** Há um ditado em andamento? (a tela evita abrir o aviso/duplicar o pedido) */
export function dictationPending(): boolean {
  return pending !== null;
}

/** Abre o teclado do sistema (com o microfone dele) para o `<input>` em foco, onde o casco permite. */
export function showSystemKeyboard(win: VoiceHost | undefined = host()): void {
  try { nativeVoice(win)?.showKeyboard?.(); } catch { /* o foco do <input> já basta em outras plataformas */ }
}

/**
 * Dá foco a um campo de texto para digitar: o `<input>` real abre o teclado do sistema (Tizen IME, teclado
 * do Android) e, no WebView do Android, o casco é avisado para mostrá-lo (o foco por script sozinho nem
 * sempre o abre).
 */
export function focusForTyping(input: HTMLElement, win: VoiceHost | undefined = host()): void {
  input.focus();
  showSystemKeyboard(win);
  // O WebView do Android sem toque (TV) devolve o foco ao elemento anterior depois da tecla OK: foca de novo
  // na volta seguinte do laço de eventos.
  if (nativeVoice(win)) {
    setTimeout(() => {
      if (typeof document === 'undefined' || document.activeElement !== input) input.focus();
    }, 0);
  }
}

/** Zera o estado (testes). */
export function resetDictationForTests(): void {
  pending = null;
  nextId = 1;
}
