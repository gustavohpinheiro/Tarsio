// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Migração única da preferência de áudio: do `localStorage` antigo (`prefs.audioByProfile`)
 * para o núcleo Rust (por perfil). Depois dela a página para de gravar lá.
 *
 * Segurança do dado do usuário:
 * - o núcleo guarda a marca `audio_migrated` e a testa antes de migrar (nunca sobrescreve nem
 *   ressuscita valores antigos mesmo se a remoção de `audioByProfile` em `prefs` falhar);
 * - a cópia antiga só é apagada depois de o núcleo ter gravado de verdade (`persist` devolve `true`);
 * - o retorno de `store.save('prefs', rest)` é conferido (`cleaned`);
 * - qualquer falha na migração/persistência do núcleo deixa a cópia antiga intacta;
 * - prefs de versão futura/ilegíveis não são tocadas.
 */
import type { EngineApi } from '../types';
import type { Prefs, Store } from './storage';

export interface AudioMigrationResult {
  moved: number;
  cleaned: boolean;
}

/** Migra `prefs.audioByProfile` para o núcleo se ainda não tiver sido marcado como migrado. */
export function migrateAudioToCore(
  store: Store,
  raw: Pick<EngineApi, 'migrate_audio_prefs' | 'audio_migrated'>,
  /** Grava o estado do núcleo no armazenamento (wasm: `user`; casco fino: o núcleo já grava sozinho). */
  persist: () => boolean,
): AudioMigrationResult {
  if (!raw.migrate_audio_prefs) return { moved: 0, cleaned: false };
  const prefs = store.load<Partial<Prefs> | null>('prefs', null);
  if (!prefs || typeof prefs !== 'object' || !('audioByProfile' in prefs)) return { moved: 0, cleaned: true };
  let alreadyMigrated = false;
  try {
    alreadyMigrated = raw.audio_migrated?.() === true;
  } catch {
    return { moved: 0, cleaned: false };
  }
  let moved = 0;
  if (!alreadyMigrated) {
    try {
      moved = Number(raw.migrate_audio_prefs(JSON.stringify(prefs.audioByProfile ?? {}))) || 0;
    } catch {
      return { moved: 0, cleaned: false };
    }
    let saved = false;
    try { saved = persist(); } catch { /* mantém a cópia antiga */ }
    if (!saved) return { moved, cleaned: false };
  }
  const rest: Partial<Prefs> = { ...prefs };
  delete rest.audioByProfile;
  const cleaned = store.save('prefs', rest);
  return { moved, cleaned };
}
