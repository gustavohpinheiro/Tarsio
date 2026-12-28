// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Tipos compartilhados entre o núcleo (ponte Rust/wasm) e a UI. */

export type Kind = 'live' | 'vod' | 'series';

/** Item resumido devolvido pelo núcleo (páginas, busca, favoritos). */
export interface Item {
  id: string;
  kind: Kind | 'episode';
  name: string;
  n?: number | null;
  logo?: string | null;
  cover?: string | null;
  cat?: string | null;
  tvg?: string | null;
  catchup?: number;
  year?: number | null;
  rating?: number | null;
  plot?: string | null;
  dur?: number | null;
  pos?: number | null;
  fav?: boolean;
  because?: string | null;
  season?: number;
  number?: number;
  series?: string;
  container?: string | null;
  /** Nota do IMDb: `r` 0-10 (uma casa), `v` votos, `id` tconst. */
  imdb?: { r: number; v: number; id: string };
  /** Sem nota ainda: o item está na fila de casamento. */
  imdb_pending?: boolean;
  /** Gêneros em cache (usados no destaque da Início e detalhes). */
  genres?: string[];
}

export interface CastMember {
  tmdb_id?: number | null;
  name: string;
  character?: string | null;
  photo?: string | null;
}

export interface EpisodeMeta {
  season: number;
  number: number;
  name?: string | null;
  overview?: string | null;
  rating?: number | null;
  still?: string | null;
  duration_secs?: number | null;
  air_date?: string | null;
}

export interface SeasonMeta {
  season: number;
  name?: string | null;
  overview?: string | null;
  air_date?: string | null;
  poster?: string | null;
  tmdb_loaded?: boolean;
  episodes?: EpisodeMeta[];
}

export interface MediaMetadata {
  kind: 'vod' | 'series';
  origin: 'provider' | 'tmdb' | 'merged';
  tmdb_id?: number | null;
  imdb_id?: string | null;
  title?: string | null;
  plot?: string | null;
  genres?: string[];
  genre_ids?: number[];
  duration_secs?: number | null;
  release_date?: string | null;
  year?: number | null;
  tmdb_rating?: number | null;
  provider_rating?: number | null;
  poster?: string | null;
  backdrop?: string | null;
  cast?: CastMember[];
  directors?: string[];
  trailer_youtube_key?: string | null;
  seasons?: SeasonMeta[];
}

export interface Page {
  total: number;
  items: Item[];
  locked?: boolean;
  next?: string | null;
}

export interface CategoryInfo {
  id: string;
  name: string;
  count: number;
  locked: boolean;
}

export interface ProgramInfo {
  /** título */
  t: string;
  /** início (Unix s) */
  s: number;
  /** fim (Unix s) */
  e: number;
  d?: string | null;
  cat?: string | null;
  /** progresso 0..1 (só em agora/próximo) */
  p?: number;
}

export interface NowNext {
  now?: ProgramInfo | null;
  next?: ProgramInfo | null;
}

export type EpgSourceOrigin = 'manual' | 'auto_playlist';

export interface EpgSourceConfig {
  id: string;
  name: string;
  url: string;
  origin: EpgSourceOrigin;
  enabled: boolean;
  offset_minutes: number;
  last_loaded_at: number | null;
  channel_count: number;
  programme_count: number;
  last_error: string | null;
  /** Painel de origem do guia derivado (hash); só o núcleo usa. */
  panel?: string;
}

export interface EpgChannelCandidate {
  epg_id: string;
  display_name: string;
  source_id?: string | null;
  source_name?: string | null;
  future_programs: number;
  score: number;
}

export interface ChannelEpgBinding {
  epg_id: string;
  epg_display_name?: string;
  source_id: string;
  source_name?: string | null;
  method?: string;
  rule: string;
  timeshift_secs?: number;
  is_manual?: boolean;
  manual: boolean;
}

export type EpgTopicId = 'sports' | 'movies' | 'series' | 'news' | 'kids' | 'documentaries';

export interface TopicProgrammeItem {
  channel_id: string;
  channel_name: string;
  channel_number?: number | null;
  channel_logo?: string | null;
  title: string;
  desc?: string | null;
  category?: string | null;
  start: number;
  stop: number;
  progress: number;
  sport_modality?: string | null;
}

export interface TopicGuideResult {
  total: number;
  ready?: boolean;
  index_ready: boolean;
  topic_counts: Record<string, number>;
  available_modalities?: string[];
  sport_modalities: string[];
  items: TopicProgrammeItem[];
}

export interface WishlistChannelOption {
  channel_id: string;
  channel_name: string;
  channel_number?: number | null;
}

export interface WishlistMatch {
  keyword: string;
  channel_id: string;
  channel_name: string;
  channel_number?: number | null;
  channels: WishlistChannelOption[];
  programme_title: string;
  start: number;
  stop: number;
  is_live: boolean;
  minutes_until: number;
  alert_key: string;
}

export type ScreenName =
  | 'onboarding'
  | 'home'
  | 'live'
  | 'guide'
  | 'movies'
  | 'series'
  | 'search'
  | 'player'
  | 'settings';

export type SourceKind = 'm3u_url' | 'm3u_file' | 'xtream';

export interface SourceInfo {
  id: string;
  name: string;
  kind: SourceKind;
  url: string;
  username?: string | null;
  user_agent?: string | null;
  refresh_hours?: number | null;
}

/** Fonte como o núcleo Rust a modela (cruza a ponte em `add_source`). */
/** Resultado da última política automática: `empty` = fila medida e vazia; `blocked` = não pôde avaliar. */
export type AutoOutcome = 'started' | 'empty' | 'blocked' | 'pending';

export interface SourceRecord extends SourceInfo {
  secret_ref: string | null;
}

export interface Snapshot {
  screen: ScreenName;
  return_screen: ScreenName;
  onboarding: { step: string; title: string; body: string; last: boolean };
  sources: SourceInfo[];
  settings: {
    language: 'pt-BR' | 'en' | 'es';
    light_mode: boolean;
    show_logos: boolean;
    show_preview: boolean;
    epg_shift_hours: number;
    buffer_ms: number;
    audio_passthrough: boolean;
    sw_audio_decoder?: boolean;
    onboarding_completed: boolean;
    logos: boolean;
    preview: boolean;
    animations: boolean;
    allowed_cleartext_hosts: string[];
  };
  notice: { key: string; text: string; source_id?: string; number?: number } | null;
  entry: string | null;
  session: {
    id: number;
    channel: {
      id: string;
      name: string;
      logo?: string | null;
      number?: number | null;
      live: boolean;
      catchup_days: number;
    };
  } | null;
  sessions: number;
  last_channel: string | null;
  now_ms: number;
  counts: { live: number; vod: number; series: number; epg_channels: number; epg_matched: number };
  has_pin: boolean;
  unlocked: boolean;
  versions_ready?: boolean;
}

export interface PlayRequest {
  url: string;
  access_ticket?: number;
  headers: Record<string, string>;
  name?: string;
  live?: boolean;
}

/** Efeitos que o núcleo pede à casca. */
export type Effect =
  | { type: 'fetch_source'; source: SourceRecord }
  | { type: 'persist_settings'; settings: unknown }
  | { type: 'persist_sources'; sources: SourceRecord[] }
  | { type: 'persist_profile'; profile_id: string }
  | { type: 'play'; session: number; url: string; headers: Record<string, string>; item_id?: string; access_ticket?: number }
  | { type: 'stop'; session: number }
  | { type: 'config_imported'; sources: { id: string; secret_required: boolean }[] };

/** Passagem completa do IMDb (wasm): akas, basics e ratings, nessa ordem. */
export interface ImdbJobApi {
  begin(file: number): void;
  push(chunk: Uint8Array): void;
  end(): void;
  needed(): number;
  /** Itens da fila já casados com algum título do IMDb até agora (ausente em builds antigos). */
  matched?(): number;
  checkpoint?(): string;
  restore_checkpoint?(json: string): number;
  finish(now: number): string;
  finish_begin?(now: number): void;
  finish_step?(limit: number): string;
  free?(): void;
}

/** Atualização diferencial (wasm): só title.ratings. */
export interface ImdbRatingsJobApi {
  begin(): void;
  push(chunk: Uint8Array): void;
  end(): void;
  known(): number;
  finish(): string;
  free?(): void;
}

/** Conferência de um item pela capa do TMDb (wasm `TmdbSession`). */
export interface TmdbSessionApi {
  /** Próximo GET (caminho + consulta, sem `api_key`); `""` = terminou. */
  step(): string;
  feed(body: string): void;
  /** 404. */
  feed_missing(): void;
  requests(): number;
  /** JSON `{rec, title, year}` (só depois de `step() == ""`). */
  result_json(now: number): string;
  free?(): void;
}

/** Superfície do `Engine` wasm usada pela casca (permite simulá-lo nos testes). */
export type RecordingStatus = 'scheduled' | 'recording' | 'completed' | 'stopped' | 'failed';

export interface RecordingPrefs {
  enabled: boolean;
  notice_accepted: boolean;
  limit_mb: number;
  storage_id?: string | null;
}

export interface RecordingEntry {
  id: string;
  source_id: string;
  channel_id: string;
  channel_name: string;
  program_title?: string | null;
  started_at: number;
  scheduled_end_at?: number | null;
  duration_secs: number;
  file_path: string;
  size_bytes: number;
  status: RecordingStatus;
  format: string;
  error?: string | null;
  created_at: number;
  updated_at: number;
}

export interface RecordingStorageRoot {
  id: string;
  label: string;
  path: string;
  freeBytes: number;
  totalBytes: number;
  removable: boolean;
  freeKnown?: boolean;
}

export interface RecordingCanStart {
  ok: boolean;
  reason?: string;
  detail?: string;
  max_write_bytes?: number;
  limit_mb?: number;
  used_bytes?: number;
}

export interface RecordingStorageSummary {
  used_bytes: number;
  limit_mb: number;
  free_bytes: number;
  can_start: boolean;
  max_write_bytes: number;
  reason?: string | null;
}

export interface EngineApi {
  seek_step_ms(repetitions: number): number;
  resolve_logical_key(base: string, overrideKey: string): string;
  allow_key_remap(validCode: boolean, backCode: boolean, existing: string, action: string): boolean;
  key_profile(ua: string, tizen: boolean, webos: boolean): string;
  subtitle_add(queue: string, cue: string): string;
  subtitle_text(queue: string, position: number, delay: number): string;
  subtitle_queue(): { add(text: string, start: number, end: number): void; text_at(position: number, delay: number): string; clear(): void; free(): void };
  subtitle_delay(delay: number, avplay: boolean): number;
  ratings_user_plan(redo: boolean, queue: number, known: number): string;
  ratings_plan_is_empty(redo: boolean, full: boolean, ratings: boolean): boolean;
  ratings_estimated_mb(full: boolean, ratings: boolean): number;
  ratings_auto_plan(auto: boolean, updated: number, checked: number, fullAt: number, queue: number, known: number, now: number): string;
  tmdb_auto_eligible(supported: boolean, running: boolean, authFailed: boolean, hasUserKey: boolean, auto: boolean, imdbUpdated: boolean, imdbRunning: boolean, queue: number, unapplied: number): boolean;
  tmdb_estimate_secs(n: number): number;
  tmdb_default_limits(): string;
  tmdb_response(status: number, ok: boolean, attempt: number, tries: number): string;
  tmdb_worker_count(configured: number, queue: number): number;
  tmdb_stop_failures(failures: number, successes: number): boolean;
  tmdb_retry_secs(after: number | null, attempt: number, throttled: boolean): number;
  tmdb_rate_step(rate: number, tokens: number, last: number, now: number): string;
  video_resolution(width: number, height: number): string;
  video_codec(codec: string): string;
  video_hdr(info: string): boolean;
  video_layout(rect: string, mode: string, width: number, height: number, sar: number | null, automatic: boolean): string;
  next_episode_due(position: number, duration: number, credits?: number): boolean;
  intro_skip_target(position: number, start: number, end: number): number | undefined;
  sleep_due(deadline: number, now: number, atEnd: boolean, ended: boolean): boolean;
  sleep_warning(deadline: number, now: number, atEnd: boolean, duration: number, position: number, warned: boolean): boolean;
  sleep_deadline(now: number, minutes: number): number;
  sleep_extend(deadline: number, now: number, atEnd: boolean): number;
  next_offer(automatic: boolean, playing: boolean, ended: boolean, due: boolean): boolean;
  next_deadline(now: number, automatic: boolean): number;
  next_seconds(deadline: number, now: number): number;
  xtream_preferred_format?(account?: string | null, channel?: string | null): string;
  xtream_live_format?(url: string, format: string): string | undefined;
  xtream_account_info?(): string;
  set_alt_server?(sourceId: string, value: string): void;
  diagnostic_key?(evidence_json: string): string;
  connection_limit_explains?(diagnosis: string, max: number, active: number, checkedAt: number, now: number, hasPlayed: boolean): boolean;
  playback_retry_delay(attempt: number): number | undefined;
  playback_retry_count(): number;
  alternate_live_format(live: boolean, current: string, tried: boolean, hasOpen: boolean, played: boolean, error: string, online: boolean): string;
  remember_live_format(formats: string, id: string, format: string, account: string): string;
  player_error_kind(message: string, played: boolean): string;
  retryable_player_error(kind: string): boolean;
  playback_error_class(kind: string, cause: string): string;
  playback_recovery_delay(errorClass: string, played: boolean, attempt: number, elapsedMs: number): number | undefined;
  other_connections(active: number, includesSelf: boolean): number;
  fresh_connection_info(checkedAt: number, now: number): boolean;
  connection_warning(shown: boolean, max: number, active: number, checkedAt: number, now: number): boolean;
  buffer_timeout_seconds?(buffer_ms: number): number;
  load_m3u(source_id: string, bytes: Uint8Array, base_url?: string | null): string;
  /** Carga em fluxo: `begin`, vários `push` (pedaços do texto) e `end` (pico de memória = 1 pedaço). */
  parsed_cache_version?(): number;
  parsed_cache_epoch?(): number;
  parsed_cache_template?(source: string): string;
  parsed_cache_page_compact?(source: string, kind: string, offset: number, limit: number, template: string): string;
  parsed_cache_push_compact?(kind: string, data: string, template: string): number;
  parsed_cache_page_legacy_compact?(source: string, kind: string, offset: number, limit: number, template: string): string;
  parsed_cache_push_legacy_compact?(kind: string, data: string, template: string): number;
  parsed_cache_page_light?(source: string, kind: string, offset: number, limit: number, template: string): string;
  parsed_cache_plot_page?(source: string, kind: string, offset: number, limit: number): string;
  parsed_cache_push_plots?(kind: string, data: string): number;
  parsed_cache_finish_episodes_step?(budget: number): boolean;
  cache_record_use?(id: string, now: number): boolean;
  cache_kind_order?(now: number): string;
  cache_source_order?(sources: string, now: number): string;
  cache_requested_kind?(): string;
  cache_seed_history?(): void;
  cache_import_history?(data: string): boolean;
  cache_home_page?(source: string, ids: string): string;
  cache_home_load?(source: string, data: string): number;
  cache_home_clear?(): void;
  cache_home_count?(): number;
  cache_recommendations?(): string;
  cache_recommendations_set?(ids: string): boolean;
  parsed_cache_page?(source: string, kind: string, offset: number, limit: number): string;
  parsed_cache_begin?(source: string): void;
  parsed_cache_reserve?(kind: string, count: number): void;
  parsed_cache_push?(kind: string, data: string): number;
  parsed_cache_commit?(): string;
  parsed_cache_index_begin?(): boolean;
  prepare_access_step?(budget: number): boolean;
  retired_cleanup_step?(budget: number): boolean;
  parsed_cache_index_step?(budget: number): boolean;
  parsed_cache_commit_indexed?(): string;
  load_m3u_begin(source_id: string, base_url?: string | null): void;
  load_m3u_begin_bounded?(source_id: string, base_url: string | null, chunk: number): void;
  load_m3u_reserve_begin?(): void;
  load_m3u_reserve_step?(budget: number): boolean;
  load_m3u_push(chunk: Uint8Array): void;
  load_m3u_end(): string;
  refresh_retry_due?(hours: number | null | undefined, last_ms: number | null | undefined, failures: number, now_ms: number): boolean;
  source_health?(enabled: boolean, last_ok_secs: number | null | undefined, has_error: boolean, hours: number | null | undefined, now_secs: number): 'working' | 'error' | 'stale' | 'disabled';
  sanitize_source_error?(message: string): string;
  refresh_due?(hours: number | null | undefined, last_ms: number | null | undefined, now_ms: number, playing: boolean): boolean;
  refresh_in_window?(hours: number | null | undefined, last_ms: number | null | undefined, now_ms: number, activity: string, idle_ms: number, buffering: boolean, rate_limited: boolean, worker: boolean): boolean;
  maintenance_notes_due?(enabled: boolean, updated_ms: number, checked_ms: number, now_ms: number, activity: string, idle_ms: number, buffering: boolean, rate_limited: boolean, worker: boolean): boolean;
  source_diff_begin?(): void;
  source_diff_step?(budget: number): boolean;
  source_diff_counts?(): string;
  source_diff_added_page?(kind: number, offset: number, limit: number): string;
  source_diff_clear?(): void;
  source_diff_clear_step?(budget: number): boolean;
  abort_source_staging?(): void;
  trust_current_m3u?(): void;
  accept_m3u_shrink?(): void;
  load_m3u_packed_cache?(id: string, bytes: Uint8Array, base?: string | null): string;
  load_m3u_prepare?(): void;
  load_m3u_commit?(): string;
  /** Playlist do blob gravado (`TNZ`+gzip, gzip ou texto antigo), descomprimida em fluxo no núcleo. */
  load_m3u_packed(source_id: string, packed: Uint8Array, base_url?: string | null): string;
  load_xtream(
    source_id: string,
    base: string,
    username: string,
    password: string,
    kind: string,
    categories_json: string,
    items_json: string,
  ): string;
  xtream_stage_begin?(source_id: string): void;
  xtream_stage_chunk?(base: string, username: string, password: string, kind: string, categories: string, items: string, last: boolean): string;
  xtream_stage_part?(base: string, username: string, password: string, kind: string, categories: string, items: string): string;
  xtream_trust_cache?(): void;
  xtream_accept_shrink?(): void;
  xtream_stage_validate?(): void;
  xtream_stage_commit?(): void;
  load_cached_series_episodes?(series_id: string, pages: string, template: string): number;
  cached_loaded_series?(source: string): string;
  parsed_cache_stage_series?(series_id: string, pages: string, template: string): void;
  load_series_info(series_id: string, info_json: string): number;
  load_vod_info?(vod_id: string, info_json: string, now: number): string;
  metadata_get?(id: string, now: number): string | undefined;
  metadata_tmdb_plan?(id: string, lang: string, now: number): string;
  actor_credits_match(credits: string, now: number): string;
  metadata_pick_search_hit?(
    kind: string,
    search_json: string,
    title: string,
    year: number | null | undefined,
    poster_file: string | null | undefined,
    lang: string,
  ): string;
  metadata_apply_tmdb?(id: string, details_json: string, now: number): string;
  metadata_season_plan?(id: string, season: number, lang: string, now: number): string | undefined;
  metadata_apply_tmdb_season?(id: string, season_json: string, now: number): string;
  metadata_cache_json?(): string;
  metadata_load_cache?(json: string, now: number): number;
  metadata_clear?(): void;
  metadata_mark_search_missed?(id: string, now: number): void;
  remove_source_items(source_id: string): void;
  counts(): string;
  categories(kind: string): string;
  organize_categories(source: string, kind: string, includeHidden: boolean): string;
  organize_categories_batch(source: string, kind: string, ids: string, action: string): void;
  source_enabled(source: string): boolean;
  versions(id: string): string;
  choose_version(id: string): void;
  /** Época do catálogo (fontes ativas + epoch do store), sem contar importação em andamento. */
  catalog_epoch?(): string;
  /** Ids (JSON) das outras versões visíveis do mesmo título, sem o próprio id (progresso e "assistido" valem pelo objeto). */
  version_siblings?(id: string): string;
  source_counts(source: string): string;
  /** Total de itens gravados da geração atual da fonte, incluindo ocultas e bloqueadas (casco fino). */
  source_catalog_count?(source: string): number;
  busy_sources?(): string;
  set_source_enabled(source: string, enabled: boolean): void;
  use_only_source(source: string): void;
  enable_all_sources(): void;
  items_page(kind: string, category: string, offset: number, limit: number, cursor?: string): string;
  items_page_sorted(kind: string, category: string, offset: number, limit: number, sort: string, min_rating10: number, cursor?: string): string;
  imdb_job(year: number): ImdbJobApi;
  imdb_job_prepare_begin?(year: number): void;
  imdb_job_prepare_step?(limit: number): boolean;
  imdb_job_prepare_finish?(): ImdbJobApi;
  imdb_ratings_job(): ImdbRatingsJobApi;
  /** Trabalho de notas só para os ids dados (JSON `["tt..."]`). */
  imdb_ratings_job_for(ids_json: string): ImdbRatingsJobApi;
  /** Itens com capa do TMDb a conferir (JSON `[{k,key,title,year,poster}]`). */
  tmdb_queue_json(all: boolean): string;
  tmdb_queue_begin?(all: boolean): void;
  tmdb_queue_step?(limit: number): string;
  tmdb_merge(json: string): number;
  tmdb_ids_without_rating_json(): string;
  tmdb_apply(updates_json: string, now: number): string;
  tmdb_apply_known?(now: number): number;
  tmdb_counts_json(): string;
  tmdb_clear(): void;
  imdb_queue_count(): number;
  imdb_queue_begin?(): void;
  imdb_queue_begin_all?(): void;
  imdb_queue_begin_unrated?(datasetAt: number): void;
  imdb_queue_step?(limit: number): boolean;
  imdb_queue_result?(): number;
  imdb_set_state(json: string): number;
  imdb_state_json(): string;
  imdb_state_counts?(): string;
  imdb_state_page?(offset: number, limit: number, revision: number): string;
  imdb_import_clear_step?(limit: number): boolean;
  imdb_import_begin?(seen: number, tmdb: number): void;
  imdb_import_page?(json: string): void;
  imdb_reserve_seen?(additional: number): void;
  imdb_apply_records?(json: string): number;
  imdb_merge(result_json: string): number;
  imdb_merge_at?(result_json: string, now: number): number;
  imdb_apply_updates(json: string): number;
  imdb_clear(): void;
  imdb_rating_count(): number;
  item(id: string): string | undefined;
  prepare_search(): void;
  search(q: string, limit: number): string;
  channel_by_number(n: number): string | undefined;
  vod_info(id: string): string | undefined;
  series_info(id: string): string | undefined;
  set_live_context(category: string): void;
  epg_import_begin?(bytes: Uint8Array, keep_from: number, keep_to: number): void;
  epg_import_step?(budget: number): boolean;
  epg_import_finish?(): string;
  import_xmltv(bytes: Uint8Array, keep_from: number, keep_to: number): string;
  clear_epg(): void;
  now_next(ids_json: string, now: number): string;
  epg_window(ids_json: string, from: number, to: number): string;
  epg_sources_json?(): string;
  epg_pruned_sources_json?(): string;
  epg_register_auto_sources?(urls_json: string): string;
  epg_register_provider_source?(url: string, panel_url?: string | null): string;
  epg_infer_origins?(sources_json: string): string;
  epg_dismissed_json?(): string;
  epg_rewrite_urls?(map_json: string): string;
  epg_stream_begin?(id: string, from: number, to: number, now: number): void;
  epg_stream_push?(bytes: Uint8Array): void;
  epg_stream_end?(): void;
  epg_source_page?(id: string, offset: number, limit: number): string;
  epg_adopt_page?(json: string): void;
  epg_adopt_end?(): void;
  epg_binding_page?(offset: number, limit: number): string;
  epg_restore_binding_page?(json: string): void;
  epg_clear_bindings?(): void;
  epg_channels_for_match?(offset: number, limit: number, incremental: boolean): string;
  epg_match_channel_batch?(json: string): string;
  epg_memory_bytes?(): number;
  epg_rematch_incremental_begin?(prune_shadowed: boolean): boolean;
  epg_add_source?(name: string, url: string): string;
  /** Só no casco fino: o núcleo nativo baixa o guia. */
  epg_refresh_source?(id: string): void;
  epg_refresh_all?(): void;
  epg_refresh_if_stale?(): void;
  epg_hold?(): void;
  epg_set_source_enabled?(id: string, enabled: boolean): string;
  epg_move_source?(id: string, delta: number): string;
  epg_set_source_offset?(id: string, offset_minutes: number): string;
  epg_remove_source?(id: string): string;
  epg_clear_source_cache?(id: string): string;
  epg_set_source_error?(id: string, error: string | null | undefined): string;
  epg_import_source_begin?(source_id: string, bytes: Uint8Array, keep_from: number, keep_to: number, now: number): void;
  epg_import_source_step?(limit: number): boolean;
  epg_import_source_finish?(now: number): string;
  epg_import_source_abort?(): void;
  epg_rematch_begin?(prune_shadowed: boolean): boolean;
  epg_rematch_step?(limit: number): boolean;
  epg_rematch_finish?(): string;
  import_xmltv_source?(source_id: string, bytes: Uint8Array, keep_from: number, keep_to: number, now: number): string;
  epg_rematch?(): number;
  epg_channel_binding?(channel_id: string): string;
  epg_channel_candidates?(channel_id: string, query: string, limit: number): string;
  set_channel_epg_override?(channel_id: string, epg_id: string, epg_source_id?: string | null): void;
  clear_channel_epg_override?(channel_id: string): void;
  epg_topic_index_begin?(now: number): number;
  epg_topic_index_step?(budget: number): boolean;
  epg_is_topic_index_ready?(): boolean;
  epg_topic_now?(topic: string, modality: string | null | undefined, now: number, offset: number, limit: number): string;
  epg_wishlist_json?(): string;
  epg_add_wishlist?(keyword: string): string;
  epg_remove_wishlist?(keyword: string): string;
  epg_mark_wishlist_seen?(alert_key: string, seen_at: number): void;
  epg_wishlist_matches?(now: number): string;
  playback_request(id: string): string;
  confirm_playback?(id: string, ticket: number): boolean;
  access_revision?(): number;
  catchup_url(channel_id: string, start: number, stop: number, now: number): string;
  vote?(id: string): number;
  /** `now`: segundos Unix; datam a curtida para que ela envelheça nas recomendações. */
  toggle_vote?(id: string, vote: number, now: number): number;
  /** Migração: data as curtidas do formato antigo; devolve quantas mudaram. */
  stamp_undated_votes?(now: number): number;
  clear_recommendation_history?(now: number): void;
  recommendation_revision?(): string;
  /** `watched`: JSON com ids assistidos, cada um `"id"` ou `["id", segundos Unix]`. */
  recommendations_begin?(now: number, watched: string): boolean;
  recommendations_total?(): number;
  recommendations_step?(offset: number, limit: number): number;
  recommendations_finish?(): string;
  toggle_favorite(id: string): boolean;
  set_anonymous?(enabled: boolean): void;
  anonymous?(): boolean;
  set_recommendation_watched?(id: string, on: boolean, now: number): void;
  set_progress(id: string, pos: number, dur: number, now: number): void;
  remove_progress?(id: string): void;
  restore_progress?(id: string, pos: number, dur: number, at: number): void;
  restore_recommendation_history?(id: string, pos: number, dur: number, at: number): void;
  clear_history?(): void;
  take_last_channel?(id: string): string;
  restore_last_channel?(data: string): void;
  continue_watching(limit: number): string;
  favorites(limit: number): string;
  user_json(): string;
  load_user_json(json: string): void;
  favorite_folders(): string;
  favorite_folder_items(id: string): string;
  favorite_folder_create(id: string, name: string): void;
  favorite_folder_rename(id: string, name: string): void;
  favorite_folder_delete(id: string): void;
  favorite_folder_transfer(origin: string, destination: string, ids: string, moving: boolean): void;
  favorite_folder_remove(id: string, ids: string): void;
  set_favorites_batch(ids: string, on: boolean): void;
  profiles(): string;
  can_access_resume(id: string, seriesId: string): boolean;
  select_profile_with_pin(id: string, pin: string): void;
  verify_current_profile_access?(id: string, pin: string): boolean;
  verify_main_profile_pin?(pin: string): boolean;
  profile_pin_wait_seconds(id: string): number;
  set_profile_pin(id: string, auth: string, pin: string, askOnOpen: boolean): void;
  configure_child(id: string, child: boolean, pin: string): void;
  set_child_grant(id: string, source: string, kind: string, category: string, allow: boolean, pin: string): void;
  child_categories(id: string, pin: string): string;
  add_profile(id: string, name: string): void;
  set_profile_avatar(id: string, gallery: number, tmdbPath?: string | null): void;
  /** Áudio do perfil (JSON `{normalization, equalizer, gainDb}`); sem registro = padrão desligado. */
  audio_prefs?(id: string): string;
  /** Guarda o áudio do perfil (valor desconhecido volta ao padrão); lança se o perfil não puder ser editado agora (PIN). */
  set_audio_prefs?(id: string, json: string): void;
  /** Migração única de `Prefs.audioByProfile` (JSON id -> valores); devolve quantos perfis receberam. */
  migrate_audio_prefs?(json: string): number;
  /** Indica se a migração única do áudio já foi concluída no núcleo. */
  audio_migrated?(): boolean;
  /** Preferências e metadados de gravação por perfil. */
  recording_prefs?(id: string): string;
  set_recording_prefs?(id: string, json: string): void;
  accept_recording_notice?(id: string): string;
  recordings?(): string;
  recording_can_start?(
    sourceId: string,
    reusingPlayerConn: boolean,
    connJson: string,
    playerBusyOther: boolean,
    freeBytes: number,
    nowSec: number,
    freedPlayerConn?: boolean,
  ): string;
  recording_create?(json: string): string;
  recording_update?(id: string, patchJson: string): string;
  recording_delete?(id: string): boolean;
  recording_paths_for_profile?(id: string): string;
  recording_has_drm?(text: string): boolean;
  recording_reconcile_interrupted?(nowSec: number): number;
  recording_storage_summary?(freeBytes: number): string;
  avatar_search_results(body: string): string;
  rename_profile(id: string, name: string): void;
  select_profile(id: string): void;
  remove_profile(id: string): void;
  has_pin(): boolean;
  set_pin(pin: string, salt: string): void;
  set_pin_with_profiles(pin: string, proofs: string): void;
  change_pin(current: string, pin: string, salt: string): void;
  unlock(pin: string): boolean;
  sensitive_allowed(): boolean;
  lock_now(): void;
  set_category_locked(id: string, locked: boolean): void;
  dispatch(action_json: string): string;
  take_home_link?(): string;
  discard_home_link?(): boolean;
  resolve_home_link?(uri: string, pin: string, profile: string): string;
  home_refresh?(): void;
  snapshot_json(): string;
  settings_json(): string;
  sources_json(): string;
  export_config(): string;
  cloud_backup_generate?(): string;
  cloud_backup_parse?(code: string): string;
  cloud_backup_token?(code: string, pin?: string): string;
  cloud_backup_seal?(code: string, playerPrefsJson: string, secretsJson?: string, pin?: string): string;
  cloud_backup_open?(code: string, blobBase64: string, pin?: string): string;
  cloud_backup_has_code?(): boolean;
  cloud_backup_saved_code?(pin?: string): string;
  cloud_backup_forget_code?(id: string, pin?: string): boolean;
  account_password_strength?(password: string, username?: string): string;
  account_normalize_username?(username: string): string;
  account_derive_auth?(username: string, password: string): string;
  account_derive_recovery?(code: string): string;
  account_generate_drawer_id?(): string;
  account_create_bundle?(username: string, password: string, deviceId: string, deviceName: string, nowSecs: number): string;
  account_unlock_password?(username: string, password: string, envelopeJson: string): string;
  account_unlock_recovery?(code: string, envelopeJson: string): string;
  account_rewrap_password?(envelopeJson: string, dekB64: string, newUsername: string, newPassword: string): string;
  account_rotate_recovery?(envelopeJson: string, dekB64: string): string;
  account_seal_index?(envelopeJson: string, dekB64: string, indexJson: string): string;
  account_seal_drawer?(dekB64: string, drawerId: string, payloadJson: string): string;
  account_open_drawer?(dekB64: string, drawerId: string, blobB64: string): string;
  account_transfer_drawer?(targetJson: string, sourceJson: string, scopeJson: string, nowSecs: number): string;
  account_send_source_to_drawer?(targetJson: string, sourceExportJson: string, nowSecs: number): string;
  account_resolve_conflict?(localClock: number, localDirty: boolean, remoteVersion: number, remoteClock: number, lastSyncedVersion: number): string;
  account_has_session?(): boolean;
  account_session_info?(): string;
  account_session_auth?(pin?: string): string;
  account_session_update?(metaJson: string, pin?: string): void;
  account_session_mark_dirty?(dirty: boolean): void;
  /** Cofre nativo: grava a conta ou o aparelho que o servidor acabou de aceitar. */
  account_session_commit?(pin?: string): void;
  account_session_clear?(pin?: string): boolean;
  account_tv_create?(username: string, password: string, deviceName: string, nowSecs: number, pin?: string): string;
  account_tv_unlock?(username: string, password: string, envelopeJson: string, pin?: string): string;
  account_tv_unlock_recovery?(code: string, envelopeJson: string, pin?: string): string;
  account_tv_bind_device?(envelopeJson: string, dekB64: string, deviceId: string, deviceName: string, nowSecs: number, pin?: string): string;
  account_tv_seal_drawer?(dekB64: string, drawerId: string, deviceName: string, logicalClock: number, updatedAt: number, playerPrefsJson: string, secretsJson: string, pin?: string): string;
  account_tv_preview_drawer?(dekB64: string, drawerId: string, blobB64: string, pin?: string): string;
  set_tracked_ids?(json: string): void;
  drop_rebinding_aids?(): void;
  history_series?(): string;
  remember_identities?(): boolean;
  ack_rebound_ids?(json: string): void;
  take_rebound_ids?(): string;
  pending_episode_series?(): string;
  account_tv_apply_drawer?(dekB64: string, drawerId: string, blobB64: string, pin?: string, deletions?: string): string;
  account_deletions_published?(): void;
  account_deletions_bind?(owner: string): void;
  account_tv_rewrap_password?(envelopeJson: string, dekB64: string, newUsername: string, newPassword: string, pin?: string): string;
  account_tv_rotate_recovery?(envelopeJson: string, dekB64: string, pin?: string): string;
  t(key: string): string;
}

export type XtreamApiUrl = (
  base: string,
  user: string,
  pass: string,
  action: string | null,
  extra: Record<string, string>,
) => string;
