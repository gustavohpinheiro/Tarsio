/** Aviso de privacidade da voz: uma vez por instalação, antes do primeiro uso (ditado ou comando por voz). */

import { tr } from './strings';

/** Chave guardada no armazenamento da casca (a mesma do aviso dos comandos Samsung: quem já aceitou não é perguntado de novo). */
export const VOICE_NOTICE_KEY = 'voice.notice';

export interface NoticeStore {
  load<T>(key: string, fallback: T): T;
  save(key: string, value: unknown): void;
}

export interface NoticeModal {
  confirm(text: string, onYes: () => void, yesLabel?: string, defaultYes?: boolean): void;
}

/** Roda `action` já, se o aviso foi aceito; senão mostra o aviso e roda só se o usuário aceitar. */
export function withVoiceNotice(store: NoticeStore, modal: NoticeModal, action: () => void): void {
  if (store.load<boolean>(VOICE_NOTICE_KEY, false)) { action(); return; }
  modal.confirm(tr('voice.notice'), () => { store.save(VOICE_NOTICE_KEY, true); action(); }, tr('common.ok'), true);
}
