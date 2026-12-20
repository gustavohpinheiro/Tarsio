/**
 * Migração única da preferência de áudio: do `localStorage` antigo (`prefs.audioByProfile`, )
 * para o núcleo Rust (por perfil, ). Depois dela a página para de gravar lá.
 *
 * Segurança do dado do usuário:
 * - o núcleo só preenche perfil que existe e AINDA NÃO tem preferência (nunca sobrescreve);
 * - a cópia antiga só é apagada depois de o núcleo ter gravado de verdade (`persist` devolve `true`);
 * - qualquer falha deixa a cópia antiga intacta e a próxima abertura tenta de novo (idempotente);
 * - prefs de versão futura/ilegíveis não são tocadas.
 */
import type { EngineApi } from '../types';
import type { Prefs, Store } from './storage';

/** Devolve quantos perfis receberam a preferência antiga nesta chamada. */
export function migrateAudioToCore(
  store: Store,
  raw: Pick<EngineApi, 'migrate_audio_prefs'>,
  /** Grava o estado do núcleo no armazenamento (wasm: `user`; casco fino: o núcleo já grava sozinho). */
  persist: () => boolean,
): number {
  if (!raw.migrate_audio_prefs) return 0;
  const prefs = store.load<Partial<Prefs> | null>('prefs', null);
  if (!prefs || typeof prefs !== 'object' || !('audioByProfile' in prefs)) return 0;
  let moved = 0;
  try {
    moved = Number(raw.migrate_audio_prefs(JSON.stringify(prefs.audioByProfile ?? {}))) || 0;
  } catch {
    return 0;
  }
  let saved = false;
  try { saved = persist(); } catch { /* mantém a cópia antiga */ }
  if (!saved) return moved;
  const rest: Partial<Prefs> = { ...prefs };
  delete rest.audioByProfile;
  store.save('prefs', rest);
  return moved;
}
