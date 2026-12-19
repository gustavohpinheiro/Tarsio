/** Samsung VoiceInteraction: o reconhecimento pertence à TV; nenhum áudio chega ao app.
 * https://developer.samsung.com/smarttv/develop/api-references/samsung-product-api-references/voiceinteraction-api.html
 */
import type { VoiceCommand } from './voice';

export interface VoiceInteraction {
  setCallback(callback: Record<string, (...args: never[]) => string | boolean>): void;
  listen(): void;
}

export interface VoiceActions {
  isPlayer(): boolean;
  run(action: VoiceCommand): void;
  authorize(action: () => void): void;
}

/** A ausência do recurso, privilégio ou implementação da plataforma é silenciosa. */
export function installSamsungVoice(api: VoiceInteraction | undefined, actions: VoiceActions): boolean {
  if (!api || typeof api.setCallback !== 'function' || typeof api.listen !== 'function') return false;
  const media = (action: 'play' | 'pause' | 'forward' | 'rewind') => () => {
    if (!actions.isPlayer()) return false;
    actions.authorize(() => actions.run(action));
    return true;
  };
  try {
    api.setCallback({
      onupdatestate: () => actions.isPlayer() ? 'Player' : 'List',
      onplay: media('play'), onpause: media('pause'),
      onfastforward: media('forward'), onrewind: media('rewind'),
      onchangeappstate: ((state: string) => {
        if (state !== 'Search' || actions.isPlayer()) return false; // no player a busca não tira o usuário do vídeo
        actions.authorize(() => actions.run('search'));
        return true;
      }) as (...args: never[]) => boolean,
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
