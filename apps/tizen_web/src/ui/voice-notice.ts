// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Avisos de privacidade exibidos uma única vez por instalação antes do primeiro uso (voz e Chromecast). */

import { tr } from './strings';

/** Chave guardada no armazenamento da casca (a mesma do aviso dos comandos Samsung: quem já aceitou não é perguntado de novo). */
export const VOICE_NOTICE_KEY = 'voice.notice';
export const CAST_NOTICE_KEY = 'cast.notice';

export interface NoticeStore {
  load<T>(key: string, fallback: T): T;
  save(key: string, value: unknown): void;
}

export interface NoticeModal {
  confirm(text: string, onYes: () => void, yesLabel?: string, defaultYes?: boolean): void;
}

/** Roda `action` já, se o aviso `key` foi aceito; senão mostra o aviso `textKey` e roda só se o usuário aceitar. */
export function withOnceNotice(store: NoticeStore, modal: NoticeModal, key: string, textKey: string, action: () => void): void {
  if (store.load<boolean>(key, false)) { action(); return; }
  modal.confirm(tr(textKey), () => { store.save(key, true); action(); }, tr('common.ok'), true);
}

/** Roda `action` já, se o aviso de voz foi aceito; senão mostra o aviso e roda só se o usuário aceitar. */
export function withVoiceNotice(store: NoticeStore, modal: NoticeModal, action: () => void): void {
  withOnceNotice(store, modal, VOICE_NOTICE_KEY, 'voice.notice', action);
}

/** Roda `action` já, se o aviso de rede do Chromecast foi aceito; senão mostra o aviso antes da primeira transmissão. */
export function withCastNotice(store: NoticeStore, modal: NoticeModal, action: () => void): void {
  withOnceNotice(store, modal, CAST_NOTICE_KEY, 'cast.notice', action);
}
