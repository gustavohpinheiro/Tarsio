// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Samsung VoiceInteraction: o reconhecimento pertence à TV; nenhum áudio chega ao app.
 * https://developer.samsung.com/smarttv/develop/api-references/samsung-product-api-references/voiceinteraction-api.html
 */
import { normalizeDictation } from './dictation';
import type { VoiceCommand } from './voice';

export type SearchTermKey = 'SEARCH_TERM_UTTERANCE' | 'SEARCH_TERM_TITLE' | 'SEARCH_TERM_GENRE' | 'SEARCH_TERM_ACTOR';

export interface VoiceInteraction {
  setCallback(callback: Record<string, (...args: never[]) => string | boolean>): void;
  listen(): void;
  getDataFromSearchTerm?(term: unknown, key: SearchTermKey | string): string;
}

export interface VoiceActions {
  isPlayer(): boolean;
  run(action: VoiceCommand, text?: string): void;
  authorize(action: () => void): void;
  canSearch?(): boolean;
}

function extractSearchTerm(api: VoiceInteraction, rawTerm: unknown): string {
  if (typeof rawTerm === 'string') return rawTerm;
  if (rawTerm && typeof rawTerm === 'object' && typeof api.getDataFromSearchTerm === 'function') {
    for (const key of ['SEARCH_TERM_UTTERANCE', 'SEARCH_TERM_TITLE'] as const) {
      try {
        const value = api.getDataFromSearchTerm(rawTerm, key);
        if (typeof value === 'string' && value.trim()) return value;
      } catch { /* chave ausente neste termo */ }
    }
  }
  return '';
}

/** A ausência do recurso, privilégio ou implementação da plataforma é silenciosa. */
export function installSamsungVoice(api: VoiceInteraction | undefined, actions: VoiceActions): boolean {
  if (!api || typeof api.setCallback !== 'function' || typeof api.listen !== 'function') return false;
  const media = (action: 'play' | 'pause' | 'forward' | 'rewind') => () => {
    if (!actions.isPlayer()) return false;
    actions.authorize(() => actions.run(action));
    return true;
  };
  const search = (rawTerm?: unknown, hasTerm = false): boolean => {
    // no player ou com modal/bloqueio aberto devolve true e ignora (com false a TV abre a busca dela e tira do vídeo)
    if (actions.isPlayer()) return true;
    if (actions.canSearch && !actions.canSearch()) return true;
    if (hasTerm) {
      const clean = normalizeDictation(extractSearchTerm(api, rawTerm));
      if (!clean) return false;
      actions.authorize(() => actions.run('search', clean));
      return true;
    }
    actions.authorize(() => actions.run('search'));
    return true;
  };
  try {
    api.setCallback({
      onupdatestate: () => actions.isPlayer() ? 'Player' : 'List',
      onplay: media('play'), onpause: media('pause'),
      onfastforward: media('forward'), onrewind: media('rewind'),
      onchangeappstate: ((state: string) => {
        if (state !== 'Search') return false;
        return search();
      }) as (...args: never[]) => boolean,
      onsearch: ((voiceSearchTerm: unknown) => search(voiceSearchTerm, true)) as (...args: never[]) => boolean,
      ontitleselection: ((title: string) => search(typeof title === 'string' ? title : '', true)) as (...args: never[]) => boolean,
    });
    api.listen();
    return true;
  } catch { return false; }
}

/** Lê `webapis.voiceinteraction` sem lançar (Tizen anterior ao 6.0, sem privilégio ou fora da Samsung: `undefined`). */
export function samsungVoiceApi(win: unknown = typeof window === 'undefined' ? undefined : window): VoiceInteraction | undefined {
  try {
    const api = (win as { webapis?: { voiceinteraction?: VoiceInteraction } } | undefined)?.webapis?.voiceinteraction;
    return api && typeof api.setCallback === 'function' && typeof api.listen === 'function' ? api : undefined;
  } catch { return undefined; }
}
