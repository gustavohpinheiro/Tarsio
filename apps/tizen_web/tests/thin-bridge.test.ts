// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

// Na ponte do casco fino, método que o nativo não conhece volta `undefined` sem erro. Este teste compara a
// lista que a página usa (EngineApi) com os braços de `web_call` e obriga a dizer por que cada falta é aceita.

const ROOT = join(__dirname, '..');
const RUST = join(ROOT, '../../codigo/crates/iptv_ffi/src');

function engineApi(): string[] {
  const source = readFileSync(join(ROOT, 'src/types.ts'), 'utf8');
  const start = source.indexOf('export interface EngineApi {');
  const body = source.slice(start, source.indexOf('\n}', start));
  return Array.from(body.matchAll(/^ {2}([a-z_0-9]+)\??\s*[(<]/gm), (m) => m[1]!);
}

function nativeMethods(): Set<string> {
  const files = ['web.rs', ...readdirSync(join(RUST, 'web')).map((name) => 'web/' + name)];
  const found = new Set<string>();
  for (const file of files) {
    const code = readFileSync(join(RUST, file), 'utf8').split('#[cfg(test)]')[0]!;
    for (const arm of code.matchAll(/^\s*((?:\|?\s*"[a-z_0-9]+"\s*)+)(?:=>|if )/gm)) {
      for (const name of arm[1]!.matchAll(/"([a-z_0-9]+)"/g)) found.add(name[1]!);
    }
  }
  return found;
}

/** Atendidos fora de `web_call`: pela própria página (fila de legendas) ou pela casca Kotlin. */
const ELSEWHERE = ['subtitle_queue', 'subtitle_add', 'subtitle_text', 'device_profile', 'home_refresh',
  'take_home_link', 'discard_home_link', 'resolve_home_link'];

/** Faltas aceitas. Cada grupo diz por que o usuário não fica sem resposta. */
const ACCEPTED: Record<string, RegExp> = {
  'carga e cache do catálogo da página; no casco fino quem baixa e guarda é o nativo':
    /^(load_(m3u|xtream|cached|series|vod)|cached_|parsed_cache_|cache_|source_diff_|abort_source_staging|trust_current_m3u|accept_m3u_shrink|xtream_(stage|trust|accept)|prepare_search|remove_source_items|counts$|history_series$|remember_identities$|pending_episode_series$)/,
  'importação e casamento do guia pela página; no casco fino é o nativo':
    /^(epg_(import|stream|source_page|adopt|binding_page|restore|clear_bindings|channels_for|match|memory|rematch|pruned|register|infer|dismissed|rewrite|set_source_error|topic_index)|import_xmltv)/,
  'notas e dados de capas: ainda não há no casco fino, e os ajustes dizem isso':
    /^(imdb_|tmdb_|metadata_|actor_credits_match|ratings_auto_plan)/,
  'manutenção agendada pela página, que o casco fino não roda': /^(refresh_(due|retry_due|in_window)|maintenance_notes_due)$/,
  'o nativo persiste sozinho; a página só usa estes para gravar no armazenamento dela':
    /^(user_json|load_user_json|settings_json|sources_json|drop_rebinding_aids)$/,
  // Limite conhecido: desfazer "não assistido" não traz a posição de volta no casco fino (depende de user_json).
  'sem efeito visível: a página tem valor de reserva': /^(recommendation_revision|xtream_preferred_format)$/,
  'gaveta da conta montada pela página, fora do casco fino': /^account_(create_bundle|unlock_|rewrap_|rotate_|seal_|open_|transfer_|send_)/,
};

describe('ponte nativa do casco fino', () => {
  const api = engineApi();
  const native = nativeMethods();
  const missing = api.filter((name) => !native.has(name) && !ELSEWHERE.includes(name));

  it('lê as duas listas', () => {
    expect(api.length).toBeGreaterThan(300);
    expect(native.size).toBeGreaterThan(150);
  });

  it('não deixa método da página sem resposta no nativo sem motivo registrado', () => {
    const unexplained = missing.filter((name) => !Object.values(ACCEPTED).some((pattern) => pattern.test(name)));
    expect(unexplained).toEqual([]);
  });

  it('não guarda motivo que já não cobre nada', () => {
    const unused = Object.keys(ACCEPTED).filter((reason) => !missing.some((name) => ACCEPTED[reason]!.test(name)));
    expect(unused).toEqual([]);
  });

  it('atende as pastas de favoritos, o catch-up e o desfazer do histórico', () => {
    const reachable = ['favorite_folders', 'favorite_folder_items', 'favorite_folder_create', 'favorite_folder_rename',
      'favorite_folder_delete', 'favorite_folder_transfer', 'favorite_folder_remove', 'catchup_url', 'clear_epg',
      'take_last_channel', 'restore_last_channel', 'restore_recommendation_history', 'recommendations_begin',
      'recommendations_total', 'recommendations_step', 'recommendations_finish', 'source_health',
      'sanitize_source_error', 'avatar_search_results'];
    expect(reachable.filter((name) => !native.has(name))).toEqual([]);
  });
});
