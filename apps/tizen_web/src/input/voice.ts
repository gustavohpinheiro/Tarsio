// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Comandos de voz independentes de plataforma. Cada plataforma traduz o que o sistema entrega (Samsung
 * VoiceInteraction, tecla de voz do controle do Android) para estes comandos; o roteamento é um só.
 */

import { normalizeDictation } from './dictation';

export type VoiceCommand = 'play' | 'pause' | 'forward' | 'rewind' | 'search';

/** Passo dos comandos "avançar"/"voltar" por voz. */
export const VOICE_SEEK_MS = 30_000;

export interface VoiceRouteDeps {
  /** Abre a Busca (com termo já preenchido, ou por voz onde houver microfone). */
  openSearch(query?: string): void;
  /** Estado do player: `playing`, `paused` ou outro (carregando, parado...). */
  playerState(): string;
  togglePause(): void;
  seekBy(ms: number): void;
}

export interface EditableVoiceField {
  value: string;
  type?: string;
  tagName?: string;
  disabled?: boolean;
  readOnly?: boolean;
  isConnected?: boolean;
  dispatchEvent(ev: Event): boolean;
}

export interface VoiceTextDeps {
  isPlayer(): boolean;
  isAuthPending(): boolean;
  isModalOpen(): boolean;
  isSettings(): boolean;
  sensitiveAllowed(): boolean;
  focusedField(): EditableVoiceField | null;
  onSearchScreen(): boolean;
  setSearchScreenQuery(text: string): void;
  openSearchWithQuery(text: string): void;
}

/** Confere se o elemento é um campo de texto editável e seguro para receber voz (nunca `password`). */
export function isEditableVoiceField(el: unknown): el is EditableVoiceField {
  if (!el || typeof el !== 'object') return false;
  const target = el as EditableVoiceField;
  if (typeof target.value !== 'string' || typeof target.dispatchEvent !== 'function') return false;
  if (target.disabled || target.readOnly || target.isConnected === false) return false;
  const tag = target.tagName;
  if (tag === 'TEXTAREA') return true;
  if (tag === 'INPUT' || !tag) {
    const t = (target.type ?? 'text').toLowerCase();
    return ['text', 'search', 'url', 'email', 'number'].includes(t);
  }
  return false;
}

export function focusedVoiceField(doc: { activeElement?: unknown } | undefined = typeof document === 'undefined' ? undefined : document): EditableVoiceField | null {
  return isEditableVoiceField(doc?.activeElement) ? doc!.activeElement as EditableVoiceField : null;
}

/**
 * Rota única de entrega de texto reconhecido por voz (Samsung `onsearch` e Android `SpeechRecognizer`):
 * - No player nunca interrompe o vídeo.
 * - Com autenticação pendente, bloqueia.
 * - Com campo de texto focado (respeitando restrições infantis/PIN em modais e configurações), preenche `value` e dispara `input`.
 * - Fora de campo focado e sem modal aberta, abre/preenche a Busca com o termo.
 */
export function deliverVoiceText(rawText: string, d: VoiceTextDeps): boolean {
  if (d.isPlayer() || d.isAuthPending()) return false;
  const clean = normalizeDictation(rawText);
  if (!clean) return false;
  const modalOpen = d.isModalOpen();
  const restricted = (modalOpen || d.isSettings()) && !d.sensitiveAllowed();
  const target = d.focusedField();
  if (target) {
    if (restricted) return false;
    if (!modalOpen && d.onSearchScreen()) {
      d.setSearchScreenQuery(clean);
      return true;
    }
    target.value = clean;
    if (typeof Event === 'function') target.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  }
  if (modalOpen || (d.isSettings() && !d.sensitiveAllowed())) return false;
  if (d.onSearchScreen()) d.setSearchScreenQuery(clean);
  else d.openSearchWithQuery(clean);
  return true;
}

/** Executa o comando; devolve `true` se algo foi feito (o player ignora play com vídeo já tocando, etc.). */
export function routeVoiceCommand(cmd: VoiceCommand, d: VoiceRouteDeps, text?: string): boolean {
  switch (cmd) {
    case 'search':
      d.openSearch(text);
      return true;
    case 'play':
      if (d.playerState() !== 'paused') return false;
      d.togglePause();
      return true;
    case 'pause':
      if (d.playerState() !== 'playing') return false;
      d.togglePause();
      return true;
    case 'forward':
      d.seekBy(VOICE_SEEK_MS);
      return true;
    case 'rewind':
      d.seekBy(-VOICE_SEEK_MS);
      return true;
    default:
      return false;
  }
}
