// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * SOMENTE `npm run dev` (nunca no build de produção: quem importa isto fica atrás de
 * `import.meta.env.DEV`, que o Vite troca por `false`). Na primeira execução sem fontes, pede ao
 * servidor de DEV a configuração local de testes (`/__dev/config`), adiciona a playlist de teste como
 * arquivo local (mesmo caminho de quando o usuário importa um arquivo) e guarda a chave do TMDb no
 * cofre de segredos. A resposta de `/__dev/config` nunca é impressa nem registrada.
 */

import type { SourceRecord } from '../types';
import type { SourceLoader } from './sources';
import { REFRESH_ON_OPEN } from './storage';
import type { TmdbManager } from './tmdb';

export interface DevBootstrapHost {
  loader: SourceLoader;
  tmdb: TmdbManager;
  /** Adiciona a fonte (dispatch `add_source`, que dispara a carga). */
  addSource(src: SourceRecord): void;
  hasSources(): boolean;
}

interface DevConfig {
  tmdbKey?: string;
  playlistName?: string;
  hasPlaylist?: boolean;
}

export const DEV_SOURCE_NAME = 'Playlist de teste (DEV)';

export async function devBootstrap(host: DevBootstrapHost): Promise<void> {
  try {
    if (host.hasSources()) return;
    const r = await fetch('/__dev/config');
    if (!r.ok) return;
    const cfg = (await r.json()) as DevConfig;
    if (cfg.tmdbKey) host.tmdb.setKey(cfg.tmdbKey);
    if (!cfg.hasPlaylist) return;
    const p = await fetch('/__dev/playlist');
    if (!p.ok) return;
    const bytes = new Uint8Array(await p.arrayBuffer());
    const id = 'sdev' + Date.now().toString(36);
    // igual a "importar arquivo local": guarda os bytes como upload e só então cria a fonte
    await host.loader.storeUpload(id, bytes);
    host.addSource({
      id,
      name: DEV_SOURCE_NAME,
      kind: 'm3u_file',
      url: cfg.playlistName || 'teste.m3u',
      username: null,
      secret_ref: null,
      user_agent: null,
      refresh_hours: REFRESH_ON_OPEN,
    });
  } catch {
    /* sem servidor de DEV ou sem arquivo de configuração: segue normalmente */
  }
}
