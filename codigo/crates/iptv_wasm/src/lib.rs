//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Ponte `wasm-bindgen` do núcleo Tarsio para a casca web (Samsung Tizen).
//!
//! Todo o catálogo vive em memória do Rust; a casca recebe apenas páginas pequenas em JSON.
//! A lógica fica em [`engine::Engine`] (testável nativamente); este arquivo só adapta tipos.

pub mod blob;
mod cache_compact;
pub mod engine;
pub mod episode;
pub mod eps;
pub mod guide;
pub mod ratings;
pub mod store;

use wasm_bindgen::prelude::*;

/// Atualize sempre que parser M3U, qualidade ou classificação de categorias mudarem.
pub const PARSED_CACHE_VERSION: u32 = 1;

fn js(e: String) -> JsError {
    JsError::new(&e)
}

fn ids(json: &str) -> Result<Vec<String>, JsError> {
    serde_json::from_str(json).map_err(|e| js(e.to_string()))
}

/// Fila de legendas mantida no wasm para evitar serializar todas as falas a cada quadro.
#[wasm_bindgen]
pub struct SubtitleBuffer {
    cues: Vec<iptv_core::playback::SubtitleCue>,
}

#[wasm_bindgen]
impl SubtitleBuffer {
    /// Adiciona uma fala válida, preservando a deduplicação e o limite do núcleo.
    pub fn add(&mut self, text: &str, start_ms: f64, end_ms: f64) {
        iptv_core::playback::subtitle_add(&mut self.cues, iptv_core::playback::SubtitleCue {
            text: text.to_owned(), start_ms, end_ms,
        });
    }
    /// Retorna as falas visíveis na posição e atraso solicitados.
    pub fn text_at(&self, position: f64, delay: f64) -> String {
        iptv_core::playback::subtitle_text(&self.cues, position, delay)
    }
    /// Esvazia a fila ao mudar de vídeo, faixa ou posição.
    pub fn clear(&mut self) { self.cues.clear(); }
}

/// Descompressor cujo próximo bloco é solicitado pela casca entre quadros.
#[wasm_bindgen]
pub struct Unpacker {
    inner: blob::Unpacker,
}
#[wasm_bindgen]
impl Unpacker {
    #[wasm_bindgen(constructor)]
    pub fn new(data: &[u8]) -> Unpacker {
        Unpacker {
            inner: blob::Unpacker::new(data),
        }
    }
    pub fn next(&mut self, limit: usize) -> Result<Vec<u8>, JsError> {
        self.inner.next(limit).map_err(|e| js(e.to_string()))
    }
}

/// Motor exposto ao JavaScript.
#[wasm_bindgen]
pub struct Engine {
    inner: engine::Engine,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl Engine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Engine {
        Engine {
            inner: engine::Engine::new(),
        }
    }

    /// Incrementar ao alterar interpretação M3U, qualidade, categorias ou o formato de cache.
    pub fn parsed_cache_version(&self) -> u32 {
        PARSED_CACHE_VERSION
    }

    /// Classificação pura de evidências, sem acesso à rede.
    pub fn diagnostic_key(&self, evidence_json: &str) -> Result<String, JsError> {
        let evidence = serde_json::from_str(evidence_json)
            .map_err(|e| js(format!("evidências inválidas: {e}")))?;
        Ok(iptv_core::diagnostics::diagnostic_key(&evidence).to_owned())
    }

    /// Indica se o limite de conexões conhecido explica uma falha antes da reprodução iniciar.
    pub fn connection_limit_explains(
        &self,
        diagnosis: &str,
        max: u32,
        active: u32,
        checked_at: f64,
        now: f64,
        has_played: bool,
    ) -> bool {
        iptv_core::diagnostics::connection_limit_explains(
            diagnosis,
            max,
            active,
            checked_at as i64,
            now as i64,
            has_played,
        )
    }

    pub fn buffer_timeout_seconds(&self, buffer_ms: u32) -> u32 {
        iptv_core::playback::buffer_timeout_seconds(buffer_ms)
    }

    /// Retorna o incremento de avanço acelerado para a repetição informada.
    pub fn seek_step_ms(&self, repetitions: u32) -> u32 {
        iptv_core::playback::seek_step_ms(repetitions)
    }
    /// Cria uma fila de legendas independente para o player.
    pub fn subtitle_queue(&self) -> SubtitleBuffer { SubtitleBuffer { cues: Vec::new() } }
    /// Resolve a prioridade entre a ação padrão e a remapeada.
    pub fn resolve_logical_key(&self, base: &str, override_key: &str) -> String { iptv_core::playback::resolve_logical_key(base, override_key).to_owned() }
    /// Valida uma associação sem substituir ações conflitantes ou Voltar.
    pub fn allow_key_remap(&self, valid_code: bool, back_code: bool, existing: &str, action: &str) -> bool { iptv_core::playback::allow_key_remap(valid_code, back_code, existing, action) }
    /// Identifica o perfil lógico a partir do ambiente e do agente do navegador.
    pub fn key_profile(&self, ua: &str, tizen: bool, webos: bool) -> String { iptv_core::playback::key_profile(ua, tizen, webos).to_owned() }
    /// Adiciona uma fala a uma fila JSON limitada e deduplicada.
    pub fn subtitle_add(&self, queue: &str, cue: &str) -> Result<String, JsError> {
        let mut q = serde_json::from_str(queue).map_err(|e| js(format!("{e}")))?;
        let c = serde_json::from_str(cue).map_err(|e| js(format!("{e}")))?;
        iptv_core::playback::subtitle_add(&mut q, c);
        serde_json::to_string(&q).map_err(|e| js(format!("{e}")))
    }
    /// Consulta as falas visíveis de uma fila JSON com atraso.
    pub fn subtitle_text(&self, queue: &str, position: f64, delay: f64) -> Result<String, JsError> {
        let q: Vec<iptv_core::playback::SubtitleCue> = serde_json::from_str(queue).map_err(|e| js(format!("{e}")))?;
        Ok(iptv_core::playback::subtitle_text(&q, position, delay))
    }
    /// Calcula o atraso efetivo conforme a capacidade do player.
    pub fn subtitle_delay(&self, delay: f64, avplay: bool) -> f64 { iptv_core::playback::subtitle_delay(delay, avplay) }
    /// Calcula o plano de atualização manual de notas em JSON. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_user_plan(&self, redo: bool, queue: u32, known: u32) -> Result<String, JsError> { serde_json::to_string(&iptv_core::playback::ratings_user_plan(redo, queue, known)).map_err(|e| js(e.to_string())) }
    /// Indica se o plano de notas não tem ações. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_plan_is_empty(&self, redo: bool, full: bool, ratings: bool) -> bool { iptv_core::playback::ratings_plan_is_empty(redo, full, ratings) }
    /// Estima em megabytes o download de um plano de notas. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_estimated_mb(&self, full: bool, ratings: bool) -> u32 { iptv_core::playback::ratings_estimated_mb(full, ratings) }
    #[allow(clippy::too_many_arguments)]
    /// Calcula o plano automático de notas em JSON. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_auto_plan(&self, auto: bool, updated: f64, checked: f64, full_at: f64, queue: u32, known: u32, now: f64) -> Result<String, JsError> { serde_json::to_string(&iptv_core::playback::ratings_auto_plan(auto, updated, checked, full_at, queue, known, now)).map_err(|e| js(e.to_string())) }
    #[allow(clippy::too_many_arguments)]
    /// Decide se a varredura automática TMDb pode começar. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_auto_eligible(&self, supported: bool, running: bool, auth_failed: bool, has_user_key: bool, auto: bool, imdb_updated: bool, imdb_running: bool, queue: u32, unapplied: u32) -> bool { iptv_core::playback::tmdb_auto_eligible(supported, running, auth_failed, has_user_key, auto, imdb_updated, imdb_running, queue, unapplied) }
    /// Estima a duração da conferência de itens TMDb em segundos. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_estimate_secs(&self, n: f64) -> f64 { iptv_core::playback::tmdb_estimate_secs(n) }
    /// Retorna em JSON os limites padrão da conferência TMDb. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_default_limits(&self) -> String { iptv_core::playback::tmdb_default_limits().to_owned() }
    /// Classifica a resposta HTTP TMDb em uma ação lógica. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_response(&self, status: u32, ok: bool, attempt: u32, tries: u32) -> String { iptv_core::playback::tmdb_response(status, ok, attempt, tries).to_owned() }
    /// Limita o número de trabalhadores TMDb ao tamanho da fila. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_worker_count(&self, configured: u32, queue: u32) -> u32 { iptv_core::playback::tmdb_worker_count(configured, queue) }
    /// Indica se falhas consecutivas sem sucesso devem encerrar a conferência. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_stop_failures(&self, failures: u32, successes: u32) -> bool { iptv_core::playback::tmdb_stop_failures(failures, successes) }
    /// Calcula o recuo limitado para uma tentativa HTTP TMDb. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_retry_secs(&self, after: Option<f64>, attempt: u32, throttled: bool) -> f64 { iptv_core::playback::tmdb_retry_secs(after, attempt, throttled) }
    /// Avança o balde de taxa TMDb e retorna fichas e espera em JSON. Política web; o runtime Android não a usa automaticamente.
    pub fn tmdb_rate_step(&self, rate: f64, tokens: f64, last: f64, now: f64) -> Result<String, JsError> {
        let step = iptv_core::playback::tmdb_rate_step(rate, tokens, last, now).map_err(|e| js(e.to_owned()))?;
        serde_json::to_string(&step).map_err(|e| js(e.to_string()))
    }

    /// Classifica as dimensões reais do vídeo em um selo de resolução.
    pub fn video_resolution(&self, width: f64, height: f64) -> String { iptv_core::playback::video_resolution(width, height).to_owned() }
    /// Normaliza o nome do codec informado pelo player.
    pub fn video_codec(&self, codec: &str) -> String { iptv_core::playback::video_codec(codec).to_owned() }
    /// Identifica HDR nos campos de metadados do decodificador.
    pub fn video_hdr(&self, info: &str) -> bool { serde_json::from_str(info).is_ok_and(|v| iptv_core::playback::video_hdr(&v)) }
    /// Calcula retângulo e métodos lógicos para o aspecto do vídeo.
    pub fn video_layout(&self, rect: &str, mode: &str, width: f64, height: f64, sar: Option<f64>, automatic: bool) -> Result<String, JsError> {
        let rect = serde_json::from_str(rect).map_err(|e| js(format!("{e}")))?;
        serde_json::to_string(&iptv_core::playback::video_layout(rect, mode, width, height, sar, automatic)).map_err(|e| js(format!("{e}")))
    }

    pub fn xtream_preferred_format(
        &self,
        account: Option<String>,
        channel: Option<String>,
    ) -> String {
        iptv_core::xtream::preferred_live_format(account.as_deref(), channel.as_deref()).to_owned()
    }

    pub fn xtream_live_format(&self, url: &str, format: &str) -> Option<String> {
        iptv_core::xtream::with_live_format(url, format)
    }

    /// Retorna o atraso da tentativa de reprodução, ou nenhum se esgotada.
    pub fn playback_retry_delay(&self, attempt: usize) -> Option<u32> {
        iptv_core::retry::playback_retry_delay(attempt)
    }
    /// Retorna o número máximo de tentativas automáticas de reprodução.
    pub fn playback_retry_count(&self) -> u32 { iptv_core::retry::playback_retry_count() }
    #[allow(clippy::too_many_arguments)]
    /// Escolhe o formato alternativo ao falhar um canal ao vivo.
    pub fn alternate_live_format(&self, live: bool, current: &str, tried: bool, has_open: bool, played: bool, error: &str, online: bool) -> String { iptv_core::retry::alternate_live_format(live, current, tried, has_open, played, error, online).to_owned() }
    /// Atualiza exceções de formato por canal mantendo as 500 mais recentes.
    pub fn remember_live_format(&self, formats: &str, id: &str, format: &str, account: &str) -> Result<String, JsError> {
        let list = serde_json::from_str(formats).map_err(|e| js(format!("{e}")))?;
        serde_json::to_string(&iptv_core::retry::remember_live_format(list, id, format, account)).map_err(|e| js(format!("{e}")))
    }
    /// Classifica evidências de erro em um código lógico de reprodução.
    pub fn player_error_kind(&self, message: &str, played: bool) -> String { iptv_core::retry::player_error_kind(message, played).to_owned() }
    /// Indica se o código de erro permite reconexão automática.
    pub fn retryable_player_error(&self, kind: &str) -> bool { iptv_core::retry::retryable_player_error(kind) }
    /// Classe de uma falha de reprodução: rede, recusa ou permanente.
    pub fn playback_error_class(&self, kind: &str, cause: &str) -> String { iptv_core::retry::playback_error_class(kind, cause).to_owned() }
    /// Espera antes da próxima tentativa automática de recuperar a reprodução.
    pub fn playback_recovery_delay(&self, class: &str, played: bool, attempt: u32, elapsed_ms: f64) -> Option<u32> {
        iptv_core::retry::playback_recovery_delay(class, played, attempt, elapsed_ms)
    }
    /// Conta as conexões além da sessão atual quando ela está incluída.
    pub fn other_connections(&self, active: f64, includes_self: bool) -> f64 { iptv_core::retry::other_connections(active, includes_self) }
    /// Indica se a medição de conexões tem até cinco minutos.
    pub fn fresh_connection_info(&self, checked_at: f64, now: f64) -> bool { iptv_core::retry::fresh_connection_info(checked_at, now) }
    /// Decide se uma medição justifica aviso de limite de conexões.
    pub fn connection_warning(&self, shown: bool, max: f64, active: f64, checked_at: f64, now: f64) -> bool { iptv_core::retry::connection_warning(shown, max, active, checked_at, now) }

    /// Indica se a posição atingiu os créditos ou o fim do episódio.
    pub fn next_episode_due(&self, pos_ms: f64, duration_ms: f64, credits_ms: Option<f64>) -> bool {
        iptv_core::convenience::next_episode_due(
            pos_ms.max(0.0) as u64,
            duration_ms.max(0.0) as u64,
            credits_ms.map(|v| v.max(0.0) as u64),
        )
    }
    /// Retorna o fim da abertura quando a posição está dentro dela.
    pub fn intro_skip_target(&self, pos_ms: f64, start_ms: f64, end_ms: f64) -> Option<f64> {
        iptv_core::convenience::intro_skip_target(
            pos_ms.max(0.0) as u64,
            start_ms.max(0.0) as u64,
            end_ms.max(0.0) as u64,
        )
        .map(|n| n as f64)
    }

    /// Indica se o temporizador de desligamento terminou.
    pub fn sleep_due(&self, deadline: f64, now: f64, at_end: bool, ended: bool) -> bool { iptv_core::convenience::sleep_due(deadline, now, at_end, ended) }
    /// Indica se o aviso de desligamento deve ser mostrado.
    pub fn sleep_warning(&self, deadline: f64, now: f64, at_end: bool, duration: f64, position: f64, warned: bool) -> bool { iptv_core::convenience::sleep_warning(deadline, now, at_end, duration, position, warned) }
    /// Calcula o prazo de desligamento a partir dos minutos escolhidos.
    pub fn sleep_deadline(&self, now: f64, minutes: f64) -> f64 { iptv_core::convenience::sleep_deadline(now, minutes) }
    /// Prorroga o desligamento por quinze minutos.
    pub fn sleep_extend(&self, deadline: f64, now: f64, at_end: bool) -> f64 { iptv_core::convenience::sleep_extend(deadline, now, at_end) }
    /// Decide se o próximo episódio deve ser oferecido.
    pub fn next_offer(&self, automatic: bool, playing: bool, ended: bool, due: bool) -> bool { iptv_core::convenience::next_offer(automatic, playing, ended, due) }
    /// Calcula o prazo da contagem automática do próximo episódio.
    pub fn next_deadline(&self, now: f64, automatic: bool) -> f64 { iptv_core::convenience::next_deadline(now, automatic) }
    /// Calcula os segundos restantes da oferta do próximo episódio.
    pub fn next_seconds(&self, deadline: f64, now: f64) -> f64 { iptv_core::convenience::next_seconds(deadline, now) }

    // ---- fontes e catálogo

    pub fn xtream_stage_begin(&mut self, source_id: &str) {
        self.inner.xtream_stage_begin(source_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xtream_stage_part(
        &mut self,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories: &str,
        items: &str,
    ) -> Result<String, JsError> {
        self.inner
            .xtream_stage_part(base, username, password, kind, categories, items)
            .map(|v| v.to_string())
            .map_err(js)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xtream_stage_chunk(
        &mut self,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories: &str,
        items: &str,
        last: bool,
    ) -> Result<String, JsError> {
        self.inner
            .xtream_stage_chunk(base, username, password, kind, categories, items, last)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn xtream_trust_cache(&mut self) {
        self.inner.xtream_trust_cache();
    }
    pub fn xtream_accept_shrink(&mut self) -> Result<(), JsError> {
        self.inner.xtream_accept_shrink().map_err(js)
    }

    pub fn xtream_stage_validate(&self) -> Result<(), JsError> {
        self.inner.xtream_stage_validate().map_err(js)
    }
    pub fn xtream_stage_commit(&mut self) -> Result<(), JsError> {
        self.inner.xtream_stage_commit().map_err(js)
    }

    pub fn source_diff_begin(&mut self) -> Result<(), JsError> {
        self.inner.source_diff_begin().map_err(js)
    }
    pub fn source_diff_step(&mut self, budget: usize) -> Result<bool, JsError> {
        self.inner.source_diff_step(budget).map_err(js)
    }
    pub fn source_diff_counts(&self) -> Result<String, JsError> {
        self.inner
            .source_diff_counts()
            .map(|v| v.to_string())
            .map_err(js)
    }
    pub fn source_diff_added_page(
        &self,
        kind: usize,
        offset: usize,
        limit: usize,
    ) -> Result<String, JsError> {
        self.inner
            .source_diff_added_page(kind, offset, limit)
            .map(|v| v.to_string())
            .map_err(js)
    }
    pub fn source_diff_clear_step(&mut self, budget: usize) -> bool {
        self.inner.source_diff_clear_step(budget)
    }

    pub fn source_diff_clear(&mut self) {
        self.inner.source_diff_clear();
    }

    pub fn source_diff_result(&mut self) -> Result<String, JsError> {
        self.inner
            .source_diff_result()
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn abort_source_staging(&mut self) {
        self.inner.abort_source_staging();
    }

    /// Estado legível da lista: `working`, `error`, `stale` ou `disabled` (regra do núcleo).
    pub fn source_health(&self, enabled: bool, last_ok_secs: Option<f64>, has_error: bool, hours: Option<u32>, now_secs: f64) -> String {
        iptv_core::source_status::health(enabled, last_ok_secs.map(|n| n as i64), has_error, hours, now_secs as i64).as_str().into()
    }

    /// Mensagem de erro de lista sem URL completa nem credenciais.
    pub fn sanitize_source_error(&self, message: &str) -> String {
        iptv_core::source_status::sanitize_error(message)
    }

    /// Regra compartilhada de vencimento para a casca Tizen.
    pub fn refresh_due(
        &self,
        hours: Option<u32>,
        last_ms: Option<f64>,
        now_ms: f64,
        playing: bool,
    ) -> bool {
        iptv_app::refresh::refresh_due(hours, last_ms.map(|n| n as i64), now_ms as i64, playing)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn refresh_in_window(&self, hours: Option<u32>, last_ms: Option<f64>, now_ms: f64,
        activity: &str, idle_ms: f64, buffering: bool, rate_limited: bool, worker: bool) -> bool {
        use iptv_app::refresh::RefreshActivity;
        let activity = match activity { "menu" => RefreshActivity::Menu, "vod" => RefreshActivity::Vod, _ => RefreshActivity::Live };
        iptv_app::refresh::refresh_in_window(hours, last_ms.map(|n| n as i64), now_ms as i64, activity,
            idle_ms as i64, buffering, rate_limited, worker)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn maintenance_notes_due(&self, enabled: bool, updated_ms: f64, checked_ms: f64, now_ms: f64,
        activity: &str, idle_ms: f64, buffering: bool, rate_limited: bool, worker: bool) -> bool {
        use iptv_app::refresh::RefreshActivity;
        let activity = match activity { "menu" => RefreshActivity::Menu, "vod" => RefreshActivity::Vod, _ => RefreshActivity::Live };
        iptv_app::refresh::maintenance_notes_due(enabled, updated_ms as i64, checked_ms as i64, now_ms as i64,
            activity, idle_ms as i64, buffering, rate_limited, worker)
    }

    pub fn refresh_retry_due(
        &self,
        hours: Option<u32>,
        last_ms: Option<f64>,
        failures: u32,
        now_ms: f64,
    ) -> bool {
        iptv_app::refresh::retry_due(hours, last_ms.map(|n| n as i64), failures, now_ms as i64)
    }

    /// Carrega uma playlist M3U direto de bytes (sem passar por JSON).
    pub fn load_m3u(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        base_url: Option<String>,
    ) -> Result<String, JsError> {
        self.inner
            .load_m3u(source_id, bytes, base_url.as_deref())
            .map(|v| v.to_string())
            .map_err(js)
    }

    /// Carga em fluxo: `load_m3u_begin`, vários `load_m3u_push` (pedaços do texto) e
    /// `load_m3u_end`. A casca nunca precisa montar a playlist inteira (80+ MB) no wasm.
    pub fn load_m3u_begin(
        &mut self,
        source_id: &str,
        base_url: Option<String>,
    ) -> Result<(), JsError> {
        self.inner
            .load_m3u_begin(source_id, base_url.as_deref(), crate::engine::M3U_CHUNK)
            .map_err(js)
    }

    /// Inicia o fallback da interface com blocos menores que o padrão do Worker.
    pub fn load_m3u_begin_bounded(
        &mut self,
        source_id: &str,
        base_url: Option<String>,
        chunk: u32,
    ) -> Result<(), JsError> {
        self.inner
            .load_m3u_begin(source_id, base_url.as_deref(), (chunk as usize).clamp(4096, crate::engine::M3U_CHUNK))
            .map_err(js)
    }

    pub fn load_m3u_push(&mut self, chunk: &[u8]) -> Result<(), JsError> {
        self.inner.load_m3u_push(chunk).map_err(js)
    }

    pub fn load_m3u_reserve_begin(&mut self) -> Result<(), JsError> {
        self.inner.load_m3u_reserve_begin().map_err(js)
    }

    pub fn load_m3u_reserve_step(&mut self, budget: usize) -> Result<bool, JsError> {
        self.inner.load_m3u_reserve_step(budget).map_err(js)
    }

    pub fn trust_current_m3u(&mut self) -> Result<(), JsError> {
        self.inner.trust_current_m3u().map_err(js)
    }
    pub fn accept_m3u_shrink(&mut self) -> Result<(), JsError> {
        self.inner.accept_m3u_shrink().map_err(js)
    }
    pub fn load_m3u_packed_cache(
        &mut self,
        id: &str,
        data: &[u8],
        base: Option<String>,
    ) -> Result<String, JsError> {
        self.inner
            .load_m3u_packed_cache(id, data, base.as_deref())
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn parsed_cache_epoch(&self) -> f64 {
        self.inner.parsed_cache_epoch() as f64
    }
    pub fn parsed_cache_template(&self, source: &str) -> String {
        self.inner.parsed_cache_template(source)
    }
    pub fn parsed_cache_page_compact(&self, source: &str, kind: &str, offset: usize, limit: usize, template: &str) -> Result<String, JsError> {
        self.inner.parsed_cache_page_compact(source, kind, offset, limit, template).map(|v| v.to_string()).map_err(js)
    }
    pub fn parsed_cache_page_legacy_compact(&self, source: &str, kind: &str, offset: usize, limit: usize, template: &str) -> Result<String, JsError> {
        self.inner.parsed_cache_page_legacy_compact(source, kind, offset, limit, template).map(|v| v.to_string()).map_err(js)
    }
    pub fn parsed_cache_push_legacy_compact(&mut self, kind: &str, data: &str, template: &str) -> Result<usize, JsError> {
        self.inner.parsed_cache_push_legacy_compact(kind, data, template).map_err(js)
    }
    pub fn parsed_cache_page_light(&self, source: &str, kind: &str, offset: usize, limit: usize, template: &str) -> Result<String, JsError> {
        self.inner.parsed_cache_page_light(source, kind, offset, limit, template).map(|v| v.to_string()).map_err(js)
    }
    pub fn parsed_cache_plot_page(&self, source: &str, kind: &str, offset: usize, limit: usize) -> Result<String, JsError> {
        self.inner.parsed_cache_plot_page(source, kind, offset, limit).map(|v| v.to_string()).map_err(js)
    }
    pub fn parsed_cache_push_plots(&mut self, kind: &str, data: &str) -> Result<usize, JsError> {
        self.inner.parsed_cache_push_plots(kind, data).map_err(js)
    }
    pub fn parsed_cache_finish_episodes_step(&mut self, budget: usize) -> Result<bool, JsError> {
        self.inner.parsed_cache_finish_episodes_step(budget).map_err(js)
    }
    pub fn parsed_cache_push_compact(&mut self, kind: &str, data: &str, template: &str) -> Result<usize, JsError> {
        self.inner.parsed_cache_push_compact(kind, data, template).map_err(js)
    }
    pub fn cache_record_use(&mut self, id: &str, now: f64) -> bool {
        self.inner.cache_record_use(id, now as i64)
    }
    pub fn cache_kind_order(&self, now: f64) -> String {
        self.inner.cache_kind_order(now as i64).to_string()
    }
    pub fn cache_source_order(&self, sources: &str, now: f64) -> Result<String, JsError> {
        Ok(self.inner.cache_source_order(&ids(sources)?, now as i64).to_string())
    }
    pub fn cache_requested_kind(&self) -> String {
        self.inner.cache_requested_kind().to_string()
    }
    pub fn cache_seed_history(&mut self) {
        self.inner.cache_seed_history();
    }
    pub fn cache_import_history(&mut self, data: &str) -> Result<bool, JsError> {
        self.inner.cache_import_history(data).map_err(js)
    }
    pub fn cache_home_page(&self, source: &str, extra: &str) -> Result<String, JsError> {
        Ok(self.inner.cache_home_page(source, &ids(extra)?).to_string())
    }
    pub fn cache_home_load(&mut self, source: &str, data: &str) -> Result<usize, JsError> {
        self.inner.cache_home_load(source, data).map_err(js)
    }
    pub fn cache_home_clear(&mut self) {
        self.inner.cache_home_clear();
    }
    pub fn cache_home_count(&self) -> usize {
        self.inner.cache_home_count()
    }
    pub fn cache_recommendations(&self) -> String {
        self.inner.cache_recommendations().to_string()
    }
    pub fn cache_recommendations_set(&mut self, data: &str) -> Result<bool, JsError> {
        Ok(self.inner.cache_recommendations_set(ids(data)?))
    }
    pub fn parsed_cache_page(
        &self,
        source: &str,
        kind: &str,
        offset: usize,
        limit: usize,
    ) -> Result<String, JsError> {
        self.inner
            .parsed_cache_page(source, kind, offset, limit)
            .map(|v| v.to_string())
            .map_err(js)
    }
    pub fn parsed_cache_begin(&mut self, source: &str) -> Result<(), JsError> {
        self.inner.parsed_cache_begin(source).map_err(js)
    }
    pub fn parsed_cache_reserve(&mut self, kind: &str, count: u32) -> Result<(), JsError> {
        self.inner.parsed_cache_reserve(kind, count as usize).map_err(js)
    }

    pub fn parsed_cache_push(&mut self, kind: &str, data: &str) -> Result<usize, JsError> {
        self.inner.parsed_cache_push(kind, data).map_err(js)
    }
    pub fn parsed_cache_index_begin(&mut self) -> Result<bool, JsError> {
        self.inner.parsed_cache_index_begin().map_err(js)
    }
    pub fn parsed_cache_index_step(&mut self, budget: usize) -> Result<bool, JsError> {
        self.inner.parsed_cache_index_step(budget).map_err(js)
    }
    pub fn prepare_access_step(&mut self, budget: usize) -> bool {
        self.inner.prepare_access_step(budget)
    }
    pub fn retired_cleanup_step(&mut self, budget: usize) -> bool {
        self.inner.retired_cleanup_step(budget)
    }
    pub fn parsed_cache_commit_indexed(&mut self) -> Result<String, JsError> {
        self.inner
            .parsed_cache_commit_indexed()
            .map(|v| v.to_string())
            .map_err(js)
    }
    pub fn parsed_cache_commit(&mut self) -> Result<String, JsError> {
        self.inner
            .parsed_cache_commit()
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn load_m3u_prepare(&mut self) -> Result<(), JsError> {
        self.inner.load_m3u_prepare().map_err(js)
    }
    pub fn load_m3u_commit(&mut self) -> Result<String, JsError> {
        self.inner
            .load_m3u_commit()
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn load_m3u_end(&mut self) -> Result<String, JsError> {
        self.inner.load_m3u_end().map(|v| v.to_string()).map_err(js)
    }

    /// Carrega uma playlist do blob guardado (`TNZ` + gzip, gzip puro ou texto antigo),
    /// descomprimindo em fluxo: o texto inteiro nunca existe na memória.
    pub fn load_m3u_packed(
        &mut self,
        source_id: &str,
        packed: &[u8],
        base_url: Option<String>,
    ) -> Result<String, JsError> {
        self.inner
            .load_m3u_packed(source_id, packed, base_url.as_deref())
            .map(|v| v.to_string())
            .map_err(js)
    }

    /// Carrega categorias + itens Xtream (`kind`: live | vod | series).
    #[allow(clippy::too_many_arguments)]
    pub fn load_xtream(
        &mut self,
        source_id: &str,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories_json: &str,
        items_json: &str,
    ) -> Result<String, JsError> {
        self.inner
            .load_xtream(
                source_id,
                base,
                username,
                password,
                kind,
                categories_json,
                items_json,
            )
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn cached_loaded_series(&self, source: &str) -> String {
        self.inner.cached_loaded_series(source)
    }
    pub fn parsed_cache_stage_series(&mut self, series_id: &str, pages: &str, template: &str) -> Result<(), JsError> {
        self.inner.parsed_cache_stage_series(series_id, pages, template).map_err(js)
    }
    pub fn load_cached_series_episodes(&mut self, series_id: &str, pages: &str, template: &str) -> Result<usize, JsError> {
        self.inner.load_cached_series_episodes(series_id, pages, template).map_err(js)
    }
    pub fn load_series_info(&mut self, series_id: &str, info_json: &str) -> Result<u32, JsError> {
        self.inner
            .load_series_info(series_id, info_json)
            .map(|n| n as u32)
            .map_err(js)
    }

    pub fn load_vod_info(
        &mut self,
        vod_id: &str,
        info_json: &str,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .load_vod_info(vod_id, info_json, now as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    /// Monta a URL do `player_api.php` (extra: objeto JSON de parâmetros adicionais).
    pub fn xtream_api_url(
        base: &str,
        username: &str,
        password: &str,
        action: Option<String>,
        extra_json: &str,
    ) -> Result<String, JsError> {
        let extra: std::collections::BTreeMap<String, String> = if extra_json.is_empty() {
            Default::default()
        } else {
            serde_json::from_str(extra_json).map_err(|e| js(e.to_string()))?
        };
        let extra: Vec<(String, String)> = extra.into_iter().collect();
        engine::Engine::xtream_api_url(base, username, password, action.as_deref(), &extra)
            .map_err(js)
    }

    pub fn remove_source_items(&mut self, source_id: &str) {
        self.inner.remove_source_items(source_id);
    }

    pub fn counts(&self) -> String {
        self.inner.counts().to_string()
    }

    pub fn categories(&self, kind: &str) -> Result<String, JsError> {
        self.inner
            .categories(kind)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn organize_categories(&self, source: &str, kind: &str, include_hidden: bool) -> Result<String, JsError> {
        self.inner.organize_categories(source, kind, include_hidden).map(|v| v.to_string()).map_err(js)
    }

    pub fn source_enabled(&self, source: &str) -> bool { self.inner.source_enabled(source) }
    pub fn versions(&self, id: &str) -> Result<String, JsError> { self.inner.versions(id).map(|v| v.to_string()).map_err(js) }
    pub fn choose_version(&mut self, id: &str) -> Result<(), JsError> { self.inner.choose_version(id).map_err(js) }
    /// Época do catálogo sem oscilar durante importação parcial.
    pub fn catalog_epoch(&self) -> String { self.inner.catalog_epoch() }
    /// Ids das outras versões (fontes) visíveis do mesmo título, em JSON (`["id",...]`), sem o próprio id.
    pub fn version_siblings(&self, id: &str) -> String { serde_json::to_string(&self.inner.version_siblings_of(id)).unwrap_or_else(|_| "[]".into()) }
    pub fn source_counts(&self, source: &str) -> String { self.inner.source_counts(source).to_string() }
    pub fn set_source_enabled(&mut self, source: &str, enabled: bool) -> Result<(), JsError> { self.inner.set_source_enabled(source, enabled).map_err(js) }
    pub fn use_only_source(&mut self, source: &str) -> Result<(), JsError> { self.inner.use_only_source(source).map_err(js) }
    pub fn enable_all_sources(&mut self) -> Result<(), JsError> { self.inner.enable_all_sources().map_err(js) }

    pub fn organize_categories_batch(&mut self, source: &str, kind: &str, ids: &str, action: &str) -> Result<(), JsError> {
        let ids: Vec<String> = serde_json::from_str(ids).map_err(|e| js(e.to_string()))?;
        self.inner.organize_categories_batch(source, kind, &ids, action).map_err(js)
    }

    pub fn items_page(
        &self,
        kind: &str,
        category: &str,
        offset: u32,
        limit: u32,
    ) -> Result<String, JsError> {
        self.inner
            .items_page(kind, category, offset as usize, limit as usize)
            .map(|v| v.to_string())
            .map_err(js)
    }

    /// Página com ordem por nota (`sort` = "rating") e nota mínima x10.
    pub fn items_page_sorted(
        &self,
        kind: &str,
        category: &str,
        offset: u32,
        limit: u32,
        sort: &str,
        min_rating10: u32,
    ) -> Result<String, JsError> {
        self.inner
            .items_page_sorted(
                kind,
                category,
                offset as usize,
                limit as usize,
                sort,
                min_rating10,
            )
            .map(|v| v.to_string())
            .map_err(js)
    }

    // ---- notas do IMDb

    /// Cria a passagem completa só para a fila. `year` = ano atual (o relógio do JS).
    pub fn imdb_job(&self, year: i32) -> ImdbJob {
        ImdbJob {
            inner: Some(self.inner.imdb_job(year)), finish_job: None,
        }
    }

    /// Cria a atualização diferencial (só `title.ratings`, ~9 MB) para os ids já casados.
    pub fn imdb_ratings_job(&self) -> ImdbRatingsJob {
        ImdbRatingsJob {
            inner: Some(self.inner.imdb_ratings_job()),
        }
    }

    /// Itens à espera de casamento.
    pub fn imdb_job_prepare_begin(&mut self, year: i32) -> Result<(), JsError> {
        self.inner.imdb_job_prepare_begin(year).map_err(|e| JsError::new(&e))
    }

    pub fn imdb_job_prepare_step(&mut self, limit: u32) -> Result<bool, JsError> {
        self.inner.imdb_job_prepare_step(limit as usize).map_err(|e| JsError::new(&e))
    }

    pub fn imdb_job_prepare_finish(&mut self) -> Result<ImdbJob, JsError> {
        self.inner.imdb_job_prepare_finish().map(|inner| ImdbJob { inner: Some(inner), finish_job: None }).map_err(|e| JsError::new(&e))
    }

    pub fn imdb_queue_begin(&mut self) { self.inner.imdb_queue_begin(); }

    pub fn imdb_queue_begin_all(&mut self) { self.inner.imdb_queue_begin_all(); }

    pub fn imdb_queue_begin_unrated(&mut self, dataset_at: f64) { self.inner.imdb_queue_begin_unrated(dataset_at as i64); }

    pub fn imdb_queue_step(&mut self, limit: u32) -> Result<bool, JsError> {
        self.inner.imdb_queue_step(limit as usize).map_err(|e| JsError::new(&e))
    }

    pub fn imdb_queue_result(&self) -> Result<u32, JsError> {
        self.inner.imdb_queue_result().map(|n| n as u32).map_err(|e| JsError::new(&e))
    }

    pub fn imdb_queue_count(&self) -> u32 {
        self.inner.imdb_queue_count() as u32
    }

    /// Instala o estado guardado (JSON de `imdb_state_json`). Devolve quantas notas.
    pub fn imdb_set_state(&mut self, json: &str) -> Result<u32, JsError> {
        self.inner
            .imdb_set_state(json)
            .map(|n| n as u32)
            .map_err(js)
    }

    /// Estado para persistir: notas (com data do casamento) e cache negativo.
    pub fn imdb_state_json(&self) -> String {
        self.inner.imdb_state_json()
    }

    /// Funde o resultado de `ImdbJob.finish` no cache. Devolve as notas novas.
    pub fn imdb_state_counts(&self) -> String { self.inner.imdb_state_counts() }
    pub fn imdb_state_page(&self, offset: u32, limit: u32, revision: f64) -> Result<String, JsError> {
        self.inner.imdb_state_page(offset as usize, limit as usize, revision as u64).map_err(js)
    }
    pub fn imdb_import_clear_step(&mut self, limit: u32) -> bool { self.inner.imdb_import_clear_step(limit as usize) }
    pub fn imdb_import_begin(&mut self, seen: u32, tmdb: u32) { self.inner.imdb_import_begin(seen as usize, tmdb as usize); }
    pub fn imdb_import_page(&mut self, json: &str) -> Result<(), JsError> { self.inner.imdb_import_page(json).map_err(js) }

    pub fn imdb_apply_records(&mut self, json: &str) -> Result<u32, JsError> {
        self.inner.imdb_apply_records(json).map(|n| n as u32).map_err(js)
    }

    pub fn imdb_reserve_seen(&mut self, additional: u32) { self.inner.imdb_reserve_seen(additional as usize); }

    pub fn imdb_merge(&mut self, result_json: &str) -> Result<u32, JsError> {
        self.inner
            .imdb_merge(result_json)
            .map(|n| n as u32)
            .map_err(js)
    }

    pub fn imdb_merge_at(&mut self, result_json: &str, now: f64) -> Result<u32, JsError> {
        self.inner.imdb_merge_at(result_json, now as i64).map(|n| n as u32).map_err(js)
    }

    /// Aplica o resultado de `ImdbRatingsJob.finish`. Devolve quantas notas mudaram.
    pub fn imdb_apply_updates(&mut self, json: &str) -> Result<u32, JsError> {
        self.inner
            .imdb_apply_updates(json)
            .map(|n| n as u32)
            .map_err(js)
    }

    /// "Refazer casamento": esquece notas e cache negativo.
    pub fn imdb_clear(&mut self) {
        self.inner.imdb_clear();
    }

    // ---- confirmação pela capa (TMDb)

    /// Itens a conferir pela capa (JSON). `all` inclui os casamentos `ano`/`único`.
    pub fn tmdb_queue_begin(&mut self, all: bool) { self.inner.tmdb_queue_begin(all); }

    pub fn tmdb_queue_step(&mut self, limit: u32) -> Result<String, JsError> {
        self.inner.tmdb_queue_step(limit as usize).map_err(|e| JsError::new(&e))
    }

    pub fn tmdb_queue_json(&self, all: bool) -> String {
        self.inner.tmdb_queue_json(all)
    }

    /// Guarda as conferências feitas (JSON `[TmdbRecord]`).
    pub fn tmdb_merge(&mut self, json: &str) -> Result<u32, JsError> {
        self.inner.tmdb_merge(json).map(|n| n as u32).map_err(js)
    }

    pub fn tmdb_apply_known(&mut self, now: f64) -> u32 {
        self.inner.tmdb_apply_known(now as i64) as u32
    }

    /// `imdb_id` confirmados cuja nota é preciso buscar em `title.ratings` (JSON).
    pub fn tmdb_ids_without_rating_json(&self) -> String {
        self.inner.tmdb_ids_without_rating_json()
    }

    /// Trabalho de nota para ids dados (JSON `["tt..."]`): o mesmo `ImdbRatingsJob`.
    pub fn imdb_ratings_job_for(&self, ids_json: &str) -> Result<ImdbRatingsJob, JsError> {
        let ids: Vec<String> = serde_json::from_str(ids_json).map_err(|e| js(e.to_string()))?;
        Ok(ImdbRatingsJob {
            inner: Some(iptv_ratings::RatingsOnlyJob::new(
                ids.iter().map(String::as_str),
            )),
        })
    }

    /// Aplica as confirmações pendentes sobre as notas. Devolve JSON
    /// `{overridden,added,removed,confirmed}`.
    pub fn tmdb_apply(&mut self, updates_json: &str, now: f64) -> Result<String, JsError> {
        self.inner.tmdb_apply(updates_json, now as i64).map_err(js)
    }

    /// JSON `{confirmed, checked, unapplied}`.
    pub fn tmdb_counts_json(&self) -> String {
        self.inner.tmdb_counts_json()
    }

    /// "Conferir de novo": esquece as conferências.
    pub fn tmdb_clear(&mut self) {
        self.inner.tmdb_clear();
    }

    // ---- metadados ricos

    pub fn metadata_get(&mut self, id: &str, now: f64) -> Option<String> {
        self.inner.metadata_get(id, now as i64).map(|v| v.to_string())
    }

    pub fn metadata_tmdb_plan(
        &mut self,
        id: &str,
        lang: &str,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .metadata_tmdb_plan(id, lang, now as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn actor_credits_match(&self, credits_json: &str, now: f64) -> Result<String, JsError> {
        self.inner.actor_credits_match(credits_json, now as i64).map(|v| v.to_string()).map_err(js)
    }

    pub fn metadata_pick_search_hit(
        &self,
        kind: &str,
        search_json: &str,
        title: &str,
        year: Option<i32>,
        poster_file: Option<String>,
        lang: &str,
    ) -> String {
        engine::Engine::metadata_pick_search_hit(
            kind,
            search_json,
            title,
            year,
            poster_file.as_deref(),
            lang,
        )
        .to_string()
    }

    pub fn metadata_apply_tmdb(
        &mut self,
        id: &str,
        details_json: &str,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .metadata_apply_tmdb(id, details_json, now as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn metadata_season_plan(
        &mut self,
        id: &str,
        season: u32,
        lang: &str,
        now: f64,
    ) -> Option<String> {
        self.inner.metadata_season_plan(id, season, lang, now as i64)
    }

    pub fn metadata_apply_tmdb_season(
        &mut self,
        id: &str,
        season_json: &str,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .metadata_apply_tmdb_season(id, season_json, now as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn metadata_cache_json(&self) -> String {
        self.inner.metadata_cache_json()
    }

    pub fn metadata_load_cache(&mut self, json: &str, now: f64) -> Result<u32, JsError> {
        self.inner
            .metadata_load_cache(json, now as i64)
            .map(|n| n as u32)
            .map_err(js)
    }

    pub fn metadata_clear(&mut self) {
        self.inner.metadata_clear();
    }

    pub fn metadata_mark_search_missed(&mut self, id: &str, now: f64) {
        self.inner.metadata_mark_search_missed(id, now as i64);
    }

    pub fn imdb_rating_count(&self) -> u32 {
        self.inner.imdb_rating_count() as u32
    }

    pub fn item(&self, id: &str) -> Option<String> {
        self.inner.item(id).map(|v| v.to_string())
    }

    /// Pré-computa o índice de busca (evita pagar o custo na primeira consulta).
    pub fn prepare_search(&mut self) {
        self.inner.prepare_search();
    }

    pub fn search(&mut self, q: &str, limit: u32) -> String {
        self.inner.search(q, limit as usize).to_string()
    }

    pub fn channel_by_number(&self, n: u32) -> Option<String> {
        self.inner.channel_by_number(n).map(|v| v.to_string())
    }

    pub fn vod_info(&self, id: &str) -> Option<String> {
        self.inner.vod_info(id).map(|v| v.to_string())
    }

    pub fn series_info(&self, id: &str) -> Option<String> {
        self.inner.series_info(id).map(|v| v.to_string())
    }

    pub fn set_live_context(&mut self, category: &str) {
        self.inner.set_live_context(category);
    }

    // ---- EPG

    /// Importa XMLTV (aceita gzip). `keep_from`/`keep_to` (Unix, 0 = sem limite) podam o EPG.
    pub fn import_xmltv(
        &mut self,
        bytes: &[u8],
        keep_from: f64,
        keep_to: f64,
    ) -> Result<String, JsError> {
        self.inner
            .import_xmltv(bytes, keep_from as i64, keep_to as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn epg_import_begin(&mut self, bytes: &[u8], from: f64, to: f64) -> Result<(), JsError> {
        self.inner
            .epg_import_begin(bytes, from as i64, to as i64)
            .map_err(js)
    }
    pub fn epg_import_step(&mut self, limit: usize) -> Result<bool, JsError> {
        self.inner.epg_import_step(limit).map_err(js)
    }
    pub fn epg_import_finish(&mut self) -> Result<String, JsError> {
        self.inner
            .epg_import_finish()
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn epg_sources_json(&self) -> String {
        self.inner.epg_sources_json()
    }

    pub fn epg_pruned_sources_json(&self) -> String {
        self.inner.epg_pruned_sources_json()
    }

    pub fn epg_register_auto_sources(&mut self, urls_json: &str) -> Result<String, JsError> {
        let urls: Vec<String> = serde_json::from_str(urls_json).map_err(|e| js(e.to_string()))?;
        Ok(self.inner.epg_register_auto_sources(&urls))
    }

    pub fn epg_register_provider_source(&mut self, url: &str, panel_url: Option<String>) -> String {
        self.inner.epg_register_provider_source(url, panel_url.as_deref())
    }

    pub fn epg_dismissed_json(&self) -> String {
        self.inner.epg_dismissed_json()
    }

    pub fn epg_infer_origins(&self, sources_json: &str) -> String {
        self.inner.epg_infer_origins(sources_json)
    }

    pub fn epg_rewrite_urls(&mut self, map_json: &str) -> Result<String, JsError> {
        self.inner.epg_rewrite_urls(map_json).map_err(js)
    }

    pub fn epg_add_source(&mut self, name: &str, url: &str) -> Result<String, JsError> {        self.inner.epg_add_source(name, url).map_err(js)
    }

    pub fn epg_set_source_enabled(&mut self, id: &str, enabled: bool) -> Result<String, JsError> {
        self.inner
            .epg_set_source_enabled(id, enabled)
            .map_err(js)
    }

    pub fn epg_move_source(&mut self, id: &str, delta: i32) -> Result<String, JsError> {
        self.inner.epg_move_source(id, delta).map_err(js)
    }

    pub fn epg_set_source_offset(
        &mut self,
        id: &str,
        offset_minutes: i32,
    ) -> Result<String, JsError> {
        self.inner
            .epg_set_source_offset(id, offset_minutes)
            .map_err(js)
    }

    pub fn epg_remove_source(&mut self, id: &str) -> String {
        self.inner.epg_remove_source(id)
    }

    pub fn epg_clear_source_cache(&mut self, id: &str) -> String {
        self.inner.epg_clear_source_cache(id)
    }

    pub fn epg_set_source_error(&mut self, id: &str, error: Option<String>) -> String {
        self.inner.epg_set_source_error(id, error.as_deref())
    }

    pub fn epg_import_source_begin(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        keep_from: f64,
        keep_to: f64,
        now: f64,
    ) -> Result<(), JsError> {
        self.inner
            .epg_import_source_begin(source_id, bytes, keep_from as i64, keep_to as i64, now as i64)
            .map_err(js)
    }

    pub fn epg_import_source_step(&mut self, limit: usize) -> Result<bool, JsError> {
        self.inner.epg_import_source_step(limit).map_err(js)
    }

    pub fn epg_stream_begin(&mut self, source_id: &str, from: f64, to: f64, now: f64) -> Result<(), JsError> {
        self.inner.epg_stream_begin(source_id, from as i64, to as i64, now as i64).map_err(js)
    }

    pub fn epg_stream_push(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.inner.epg_stream_push(bytes).map_err(js)
    }

    pub fn epg_stream_end(&mut self) -> Result<(), JsError> {
        self.inner.epg_stream_end().map_err(js)
    }

    pub fn epg_source_page(&self, id: &str, offset: usize, limit: usize) -> Result<String, JsError> {
        self.inner.epg_source_page(id, offset, limit).map_err(js)
    }

    pub fn epg_adopt_page(&mut self, json: &str) -> Result<(), JsError> {
        self.inner.epg_adopt_page(json).map_err(js)
    }

    pub fn epg_adopt_end(&mut self) -> Result<(), JsError> {
        self.inner.epg_adopt_end().map_err(js)
    }

    pub fn epg_binding_page(&self, offset: usize, limit: usize) -> Result<String, JsError> {
        self.inner.epg_binding_page(offset, limit).map_err(js)
    }

    pub fn epg_restore_binding_page(&mut self, json: &str) -> Result<(), JsError> {
        self.inner.epg_restore_binding_page(json).map_err(js)
    }

    pub fn epg_clear_bindings(&mut self) { self.inner.epg_clear_bindings(); }

    pub fn epg_channels_for_match(&self, offset: usize, limit: usize, incremental: bool) -> Result<String, JsError> {
        self.inner.epg_channels_for_match(offset, limit, incremental).map_err(js)
    }

    pub fn epg_match_channel_batch(&self, json: &str) -> Result<String, JsError> {
        self.inner.epg_match_channel_batch(json).map_err(js)
    }

    pub fn epg_memory_bytes(&self) -> usize {
        #[cfg(target_arch = "wasm32")]
        { core::arch::wasm32::memory_size::<0>() * 65536 }
        #[cfg(not(target_arch = "wasm32"))]
        { 0 }
    }

    pub fn epg_import_source_abort(&mut self) {
        self.inner.epg_import_source_abort();
    }

    pub fn epg_import_source_finish(&mut self, now: f64) -> Result<String, JsError> {
        self.inner
            .epg_import_source_finish(now as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn epg_rematch_begin(&mut self, prune_shadowed: bool) -> bool {
        self.inner.epg_rematch_begin(prune_shadowed)
    }

    pub fn epg_rematch_incremental_begin(&mut self, prune_shadowed: bool) -> bool {
        self.inner.epg_rematch_incremental_begin(prune_shadowed)
    }

    pub fn epg_rematch_step(&mut self, limit: usize) -> Result<bool, JsError> {
        self.inner.epg_rematch_step(limit).map_err(js)
    }

    pub fn epg_rematch_finish(&mut self) -> Result<String, JsError> {
        self.inner
            .epg_rematch_finish()
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn import_xmltv_source(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        keep_from: f64,
        keep_to: f64,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .import_xmltv_source(source_id, bytes, keep_from as i64, keep_to as i64, now as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn epg_rematch(&mut self) -> u32 {
        self.inner.epg_rematch() as u32
    }

    pub fn epg_channel_binding(&self, channel_id: &str) -> String {
        self.inner.epg_channel_binding(channel_id).to_string()
    }

    pub fn epg_channel_candidates(
        &self,
        channel_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<String, JsError> {
        self.inner
            .epg_channel_candidates(channel_id, query, limit as usize)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn set_channel_epg_override(
        &mut self,
        channel_id: &str,
        epg_id: &str,
        epg_source_id: Option<String>,
    ) -> Result<(), JsError> {
        self.inner
            .set_channel_epg_override(channel_id, epg_id, epg_source_id.as_deref())
            .map_err(js)
    }

    pub fn clear_channel_epg_override(&mut self, channel_id: &str) {
        self.inner.clear_channel_epg_override(channel_id);
    }

    pub fn epg_topic_index_begin(&mut self, now: f64) -> u32 {
        self.inner.epg_topic_index_begin(now as i64) as u32
    }

    pub fn epg_topic_index_step(&mut self, budget: u32) -> bool {
        self.inner.epg_topic_index_step(budget as usize)
    }

    pub fn epg_is_topic_index_ready(&self) -> bool {
        self.inner.epg_is_topic_index_ready()
    }

    pub fn epg_topic_now(
        &self,
        topic: &str,
        modality: Option<String>,
        now: f64,
        offset: u32,
        limit: u32,
    ) -> Result<String, JsError> {
        self.inner
            .epg_topic_now(
                topic,
                modality.as_deref(),
                now as i64,
                offset as usize,
                limit as usize,
            )
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn epg_wishlist_json(&self) -> String {
        self.inner.epg_wishlist_json()
    }

    pub fn epg_add_wishlist(&mut self, keyword: &str) -> Result<String, JsError> {
        self.inner.epg_add_wishlist(keyword).map_err(js)
    }

    pub fn epg_remove_wishlist(&mut self, keyword: &str) -> String {
        self.inner.epg_remove_wishlist(keyword)
    }

    pub fn epg_mark_wishlist_seen(&mut self, alert_key: &str, seen_at: f64) {
        self.inner.epg_mark_wishlist_seen(alert_key, seen_at as i64);
    }

    pub fn epg_wishlist_matches(&self, now: f64) -> String {
        self.inner.epg_wishlist_matches(now as i64).to_string()
    }

    pub fn clear_epg(&mut self) {
        self.inner.clear_epg();
    }

    pub fn now_next(&self, ids_json: &str, now: f64) -> Result<String, JsError> {
        Ok(self.inner.now_next(&ids(ids_json)?, now as i64).to_string())
    }

    pub fn epg_window(&self, ids_json: &str, from: f64, to: f64) -> Result<String, JsError> {
        Ok(self
            .inner
            .epg_window(&ids(ids_json)?, from as i64, to as i64)
            .to_string())
    }

    // ---- reprodução

    pub fn playback_request(&self, id: &str) -> Result<String, JsError> {
        self.inner
            .playback_request(id)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn access_revision(&self) -> f64 { self.inner.access_revision() as f64 }

    pub fn confirm_playback(&self, id: &str, ticket: f64) -> bool {
        ticket.is_finite() && ticket >= 0.0 && ticket.fract() == 0.0 && self.inner.confirm_playback(id, ticket as u64)
    }

    pub fn catchup_url(
        &self,
        channel_id: &str,
        start: f64,
        stop: f64,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .catchup_url(channel_id, start as i64, stop as i64, now as i64)
            .map_err(js)
    }

    // ---- usuário

    pub fn recommendation_revision(&self) -> String {
        self.inner.recommendation_revision()
    }

    pub fn vote(&self, id: &str) -> i8 {
        self.inner.vote(id)
    }
    /// `now`: segundos Unix; datam o voto para que ele envelheça nas recomendações.
    pub fn toggle_vote(&mut self, id: &str, vote: i8, now: f64) -> i8 {
        self.inner.toggle_vote(id, vote, now as i64)
    }
    /// Data as curtidas do formato antigo (migração); devolve quantas mudaram.
    pub fn stamp_undated_votes(&mut self, now: f64) -> u32 {
        self.inner.stamp_undated_votes(now as i64) as u32
    }
    pub fn clear_recommendation_history(&mut self, now: f64) {
        self.inner.clear_recommendation_history(now as i64);
    }
    pub fn recommendations_begin(&mut self, now: f64, watched_json: &str) -> Result<bool, JsError> {
        // Cada assistido vem como "id" ou como ["id", data em segundos Unix].
        let raw: Vec<serde_json::Value> =
            serde_json::from_str(watched_json).map_err(|e| js(e.to_string()))?;
        let mut watched = Vec::with_capacity(raw.len());
        let mut dates = std::collections::HashMap::new();
        for entry in raw {
            match entry {
                serde_json::Value::String(id) => watched.push(id),
                serde_json::Value::Array(pair) => {
                    if let Some(id) = pair.first().and_then(serde_json::Value::as_str) {
                        if let Some(at) = pair.get(1).and_then(serde_json::Value::as_i64) {
                            dates.insert(id.to_string(), at);
                        }
                        watched.push(id.to_string());
                    }
                }
                _ => return Err(js("assistidos inválidos".to_string())),
            }
        }
        Ok(self.inner.recommendations_begin_dated(now as i64, &watched, &dates))
    }
    pub fn recommendations_total(&self) -> u32 {
        self.inner.recommendations_total() as u32
    }

    pub fn recommendations_step(&mut self, offset: u32, limit: u32) -> u32 {
        self.inner
            .recommendations_step(offset as usize, limit as usize) as u32
    }
    pub fn recommendations_finish(&mut self) -> String {
        self.inner.recommendations_finish().to_string()
    }
    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        self.inner.toggle_favorite(id)
    }

    pub fn set_anonymous(&mut self, enabled: bool) { self.inner.set_anonymous(enabled); }
    pub fn anonymous(&self) -> bool { self.inner.anonymous() }

    pub fn set_recommendation_watched(&mut self, id: &str, on: bool, now: f64) {
        self.inner.set_recommendation_watched(id, on, now as i64);
    }

    pub fn set_progress(&mut self, id: &str, pos: f64, dur: f64, now: f64) {
        self.inner
            .set_progress(id, pos as i64, dur as i64, now as i64);
    }

    pub fn set_tracked_ids(&mut self, json: &str) { self.inner.set_tracked_ids(json); }
    pub fn take_rebound_ids(&mut self) -> String { self.inner.take_rebound_ids() }
    pub fn pending_episode_series(&self) -> String { self.inner.pending_episode_series() }
    pub fn drop_rebinding_aids(&mut self) { self.inner.drop_rebinding_aids(); }
    pub fn history_series(&self) -> String { self.inner.history_series() }
    pub fn remember_identities(&mut self) -> bool { self.inner.remember_identities() }
    pub fn remove_progress(&mut self, id: &str) { self.inner.remove_progress(id); }
    pub fn restore_progress(&mut self, id: &str, pos: f64, dur: f64, at: f64) { self.inner.restore_progress(id, pos as i64, dur as i64, at as i64); }
    pub fn restore_recommendation_history(&mut self, id: &str, pos: f64, dur: f64, at: f64) { self.inner.restore_recommendation_history(id, pos as i64, dur as i64, at as i64); }
    pub fn clear_history(&mut self) { self.inner.clear_history(); }
    pub fn take_last_channel(&mut self, id: &str) -> String { self.inner.take_last_channel(id) }
    pub fn restore_last_channel(&mut self, data: &str) { self.inner.restore_last_channel(data); }

    pub fn continue_watching(&self, limit: u32) -> String {
        self.inner.continue_watching(limit as usize).to_string()
    }

    pub fn favorites(&self, limit: u32) -> String {
        self.inner.favorites(limit as usize).to_string()
    }

    pub fn favorite_folders(&self) -> String { self.inner.favorite_folders().to_string() }
    pub fn favorite_folder_items(&self, id: &str) -> Result<String, JsError> { self.inner.favorite_folder_items(id).map(|v| v.to_string()).map_err(js) }
    pub fn favorite_folder_create(&mut self, id: &str, name: &str) -> Result<(), JsError> { self.inner.favorite_folder_create(id, name).map_err(js) }
    pub fn favorite_folder_rename(&mut self, id: &str, name: &str) -> Result<(), JsError> { self.inner.favorite_folder_rename(id, name).map_err(js) }
    pub fn favorite_folder_delete(&mut self, id: &str) -> Result<(), JsError> { self.inner.favorite_folder_delete(id).map_err(js) }
    pub fn favorite_folder_transfer(&mut self, origin: &str, destination: &str, ids_json: &str, moving: bool) -> Result<(), JsError> {
        let ids: Vec<String> = serde_json::from_str(ids_json).map_err(|e| js(e.to_string()))?;
        self.inner.favorite_folder_transfer((!origin.is_empty()).then_some(origin), destination, &ids, moving).map_err(js)
    }
    pub fn favorite_folder_remove(&mut self, id: &str, ids_json: &str) -> Result<(), JsError> {
        let ids: Vec<String> = serde_json::from_str(ids_json).map_err(|e| js(e.to_string()))?;
        self.inner.favorite_folder_remove(id, &ids).map_err(js)
    }
    pub fn set_favorites_batch(&mut self, ids_json: &str, on: bool) -> Result<(), JsError> {
        let ids: Vec<String> = serde_json::from_str(ids_json).map_err(|e| js(e.to_string()))?;
        self.inner.set_favorites_batch(&ids, on).map_err(js)
    }

    pub fn user_json(&self) -> String {
        self.inner.user_json()
    }

    pub fn load_user_json(&mut self, json: &str) -> Result<(), JsError> {
        self.inner.load_user_json(json).map_err(js)
    }

    pub fn profiles(&mut self) -> String { self.inner.profiles().to_string() }
    pub fn can_access_resume(&self, id: &str, series_id: &str) -> bool { self.inner.can_access_resume(id, series_id) }
    pub fn select_profile_with_pin(&mut self, id: &str, pin: &str) -> Result<(), JsError> { self.inner.select_profile_with_pin(id, pin).map_err(js) }
    pub fn profile_pin_wait_seconds(&self, id: &str) -> u32 { self.inner.profile_pin_wait_seconds(id) }
    pub fn set_profile_pin(&mut self, id: &str, auth: &str, pin: &str, ask_on_open: bool) -> Result<(), JsError> { self.inner.set_profile_pin(id, auth, pin, ask_on_open).map_err(js) }
    pub fn configure_child(&mut self, id: &str, child: bool, pin: &str) -> Result<(), JsError> { self.inner.configure_child(id, child, pin).map_err(js) }
    pub fn set_child_grant(&mut self, id: &str, source: &str, kind: &str, category: &str, allow: bool, pin: &str) -> Result<(), JsError> { self.inner.set_child_grant(id, source, kind, category, allow, pin).map_err(js) }
    pub fn child_categories(&mut self, id: &str, pin: &str) -> Result<String, JsError> { self.inner.child_categories(id, pin).map(|v| v.to_string()).map_err(js) }
    pub fn add_profile(&mut self, id: &str, name: &str) -> Result<(), JsError> { self.inner.add_profile(id, name).map_err(js) }
    pub fn set_profile_avatar(&mut self, id: &str, gallery: u8, tmdb_path: Option<String>) -> Result<(), JsError> {
        self.inner.set_profile_avatar(id, iptv_core::avatar::Avatar { gallery, tmdb_path }).map_err(js)
    }
    pub fn avatar_search_results(&self, body: &str) -> String {
        serde_json::to_string(&iptv_core::avatar::search_results(body)).unwrap_or_else(|_| "[]".into())
    }
    /// Áudio do perfil (JSON); sem registro = padrão desligado.
    pub fn audio_prefs(&self, id: &str) -> Result<String, JsError> { self.inner.audio_prefs(id).map(|v| v.to_string()).map_err(js) }
    pub fn set_audio_prefs(&mut self, id: &str, json: &str) -> Result<(), JsError> { self.inner.set_audio_prefs(id, json).map_err(js) }
    /// Migração única de `Prefs.audioByProfile` (JSON id do perfil -> valores); devolve quantos perfis receberam.
    pub fn migrate_audio_prefs(&mut self, json: &str) -> Result<u32, JsError> { self.inner.migrate_audio_prefs(json).map_err(js) }
    pub fn audio_migrated(&self) -> bool { self.inner.audio_migrated() }
    /// Gravação por perfil.
    pub fn recording_prefs(&self, id: &str) -> Result<String, JsError> { self.inner.recording_prefs(id).map(|v| v.to_string()).map_err(js) }
    pub fn set_recording_prefs(&mut self, id: &str, json: &str) -> Result<(), JsError> { self.inner.set_recording_prefs(id, json).map_err(js) }
    pub fn accept_recording_notice(&mut self, id: &str) -> Result<String, JsError> { self.inner.accept_recording_notice(id).map(|v| v.to_string()).map_err(js) }
    pub fn recordings(&self) -> Result<String, JsError> { self.inner.recordings().map(|v| v.to_string()).map_err(js) }
    #[allow(clippy::too_many_arguments)]
    pub fn recording_can_start(
        &self,
        source_id: &str,
        reusing_player_conn: bool,
        conn_json: &str,
        player_busy_other: bool,
        free_bytes: f64,
        now_sec: f64,
        freed_player_conn: Option<bool>,
    ) -> String {
        self.inner
            .recording_can_start(
                source_id,
                reusing_player_conn,
                conn_json,
                player_busy_other,
                free_bytes.max(0.0) as u64,
                now_sec as i64,
                freed_player_conn,
            )
            .to_string()
    }
    pub fn recording_create(&mut self, json: &str) -> Result<String, JsError> { self.inner.recording_create(json).map(|v| v.to_string()).map_err(js) }
    pub fn recording_update(&mut self, id: &str, patch_json: &str) -> Result<String, JsError> { self.inner.recording_update(id, patch_json).map(|v| v.to_string()).map_err(js) }
    pub fn recording_delete(&mut self, id: &str) -> Result<bool, JsError> { self.inner.recording_delete(id).map_err(js) }
    pub fn recording_paths_for_profile(&mut self, id: &str) -> Result<String, JsError> { self.inner.recording_paths_for_profile(id).map(|v| v.to_string()).map_err(js) }
    pub fn recording_has_drm(&self, text: &str) -> bool { self.inner.recording_has_drm(text) }
    pub fn recording_reconcile_interrupted(&mut self, now_sec: f64) -> u32 { self.inner.recording_reconcile_interrupted(now_sec as i64) }
    pub fn recording_storage_summary(&self, free_bytes: f64) -> Result<String, JsError> { self.inner.recording_storage_summary(free_bytes.max(0.0) as u64).map(|v| v.to_string()).map_err(js) }
    pub fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), JsError> { self.inner.rename_profile(id, name).map_err(js) }
    pub fn select_profile(&mut self, id: &str) -> Result<(), JsError> { self.inner.select_profile(id).map_err(js) }
    pub fn remove_profile(&mut self, id: &str) -> Result<(), JsError> { self.inner.remove_profile(id).map_err(js) }

    pub fn has_pin(&self) -> bool {
        self.inner.has_pin()
    }

    pub fn sensitive_allowed(&self) -> bool { self.inner.sensitive_allowed() }

    pub fn set_pin(&mut self, pin: &str, salt: &str) -> Result<(), JsError> {
        self.inner.set_pin(pin, salt).map_err(js)
    }

    pub fn set_pin_with_profiles(&mut self, pin: &str, proofs_json: &str) -> Result<(), JsError> {
        let proofs = serde_json::from_str(proofs_json).map_err(|e: serde_json::Error| js(e.to_string()))?;
        self.inner.set_pin_with_profiles(pin, &proofs).map_err(js)
    }

    pub fn change_pin(&mut self, current: &str, pin: &str, salt: &str) -> Result<(), JsError> { self.inner.change_pin(current, pin, salt).map_err(js) }

    pub fn verify_current_profile_access(&mut self, id: &str, pin: &str) -> bool {
        self.inner.verify_current_profile_access(id, pin)
    }

    pub fn verify_main_profile_pin(&mut self, pin: &str) -> bool {
        self.inner.verify_main_profile_pin(pin)
    }

    pub fn unlock(&mut self, pin: &str) -> bool {
        self.inner.unlock(pin)
    }

    pub fn lock_now(&mut self) {
        self.inner.lock_now();
    }

    pub fn set_category_locked(&mut self, id: &str, locked: bool) {
        self.inner.set_category_locked(id, locked);
    }

    // ---- estado reativo

    /// Aplica uma ação (JSON) e devolve os efeitos (JSON) para o executor da casca.
    pub fn dispatch(&mut self, action_json: &str) -> Result<String, JsError> {
        self.inner.dispatch(action_json).map_err(js)
    }

    pub fn snapshot_json(&self) -> String {
        self.inner.snapshot().to_string()
    }

    pub fn settings_json(&self) -> String {
        self.inner.settings_json()
    }

    pub fn sources_json(&self) -> String {
        self.inner.sources_json()
    }

    pub fn export_config(&self) -> String {
        self.inner.export_config()
    }

    pub fn cloud_backup_generate(&self) -> String {
        self.inner.cloud_backup_generate()
    }

    pub fn cloud_backup_parse(&self, code: &str) -> Result<String, JsError> {
        self.inner.cloud_backup_parse(code).map_err(js)
    }

    pub fn cloud_backup_token(&mut self, code: &str, pin: Option<String>) -> Result<String, JsError> {
        self.inner.cloud_backup_token(code, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn cloud_backup_seal(&mut self, code: &str, player_prefs_json: &str, secrets_json: &str, pin: Option<String>) -> Result<String, JsError> {
        self.inner.cloud_backup_seal(code, player_prefs_json, secrets_json, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn cloud_backup_open(&mut self, code: &str, blob_b64: &str, pin: Option<String>) -> Result<String, JsError> {
        self.inner.cloud_backup_open(code, blob_b64, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn account_password_strength(&self, password: &str, username: Option<String>) -> String {
        self.inner.account_password_strength(password, username.as_deref().unwrap_or(""))
    }

    pub fn account_normalize_username(&self, username: &str) -> Result<String, JsError> {
        self.inner.account_normalize_username(username).map_err(js)
    }

    pub fn account_derive_auth(&self, username: &str, password: &str) -> Result<String, JsError> {
        self.inner.account_derive_auth(username, password).map_err(js)
    }

    pub fn account_derive_recovery(&self, code: &str) -> Result<String, JsError> {
        self.inner.account_derive_recovery(code).map_err(js)
    }

    pub fn account_generate_drawer_id(&self) -> String {
        self.inner.account_generate_drawer_id()
    }

    pub fn account_create_bundle(
        &self,
        username: &str,
        password: &str,
        device_id: &str,
        device_name: &str,
        now_secs: f64,
    ) -> Result<String, JsError> {
        self.inner.account_create_bundle(username, password, device_id, device_name, now_secs as i64).map_err(js)
    }

    pub fn account_unlock_password(&self, username: &str, password: &str, envelope_json: &str) -> Result<String, JsError> {
        self.inner.account_unlock_password(username, password, envelope_json).map_err(js)
    }

    pub fn account_unlock_recovery(&self, code: &str, envelope_json: &str) -> Result<String, JsError> {
        self.inner.account_unlock_recovery(code, envelope_json).map_err(js)
    }

    pub fn account_rewrap_password(
        &self,
        envelope_json: &str,
        dek_b64: &str,
        new_username: &str,
        new_password: &str,
    ) -> Result<String, JsError> {
        self.inner.account_rewrap_password(envelope_json, dek_b64, new_username, new_password).map_err(js)
    }

    pub fn account_rotate_recovery(&self, envelope_json: &str, dek_b64: &str) -> Result<String, JsError> {
        self.inner.account_rotate_recovery(envelope_json, dek_b64).map_err(js)
    }

    pub fn account_seal_index(&self, envelope_json: &str, dek_b64: &str, index_json: &str) -> Result<String, JsError> {
        self.inner.account_seal_index(envelope_json, dek_b64, index_json).map_err(js)
    }

    pub fn account_seal_drawer(&self, dek_b64: &str, drawer_id: &str, payload_json: &str) -> Result<String, JsError> {
        self.inner.account_seal_drawer(dek_b64, drawer_id, payload_json).map_err(js)
    }

    pub fn account_open_drawer(&self, dek_b64: &str, drawer_id: &str, blob_b64: &str) -> Result<String, JsError> {
        self.inner.account_open_drawer(dek_b64, drawer_id, blob_b64).map_err(js)
    }

    pub fn account_transfer_drawer(
        &self,
        target_json: &str,
        source_json: &str,
        scope_json: &str,
        now_secs: f64,
    ) -> Result<String, JsError> {
        self.inner.account_transfer_drawer(target_json, source_json, scope_json, now_secs as i64).map_err(js)
    }

    pub fn account_send_source_to_drawer(
        &self,
        target_json: &str,
        source_export_json: &str,
        now_secs: f64,
    ) -> Result<String, JsError> {
        self.inner.account_send_source_to_drawer(target_json, source_export_json, now_secs as i64).map_err(js)
    }

    pub fn account_resolve_conflict(
        &self,
        local_clock: f64,
        local_dirty: bool,
        remote_version: f64,
        remote_clock: f64,
        last_synced_version: f64,
    ) -> String {
        self.inner.account_resolve_conflict(
            local_clock as u64,
            local_dirty,
            remote_version as u64,
            remote_clock as u64,
            last_synced_version as u64,
        )
    }

    pub fn account_tv_create(
        &mut self,
        username: &str,
        password: &str,
        device_name: &str,
        now_secs: f64,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_create(username, password, device_name, now_secs as i64, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn account_tv_unlock(
        &mut self,
        username: &str,
        password: &str,
        envelope_json: &str,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_unlock(username, password, envelope_json, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn account_tv_unlock_recovery(
        &mut self,
        code: &str,
        envelope_json: &str,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_unlock_recovery(code, envelope_json, pin.as_deref().unwrap_or("")).map_err(js)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn account_tv_seal_drawer(
        &mut self,
        dek_b64: &str,
        drawer_id: &str,
        device_name: &str,
        logical_clock: f64,
        updated_at: f64,
        player_prefs_json: &str,
        secrets_json: &str,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_seal_drawer(
            dek_b64,
            drawer_id,
            device_name,
            logical_clock as u64,
            updated_at as i64,
            player_prefs_json,
            secrets_json,
            pin.as_deref().unwrap_or(""),
        ).map_err(js)
    }

    pub fn account_tv_preview_drawer(
        &mut self,
        dek_b64: &str,
        drawer_id: &str,
        blob_b64: &str,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_preview_drawer(dek_b64, drawer_id, blob_b64, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn account_tv_apply_drawer(
        &mut self,
        dek_b64: &str,
        drawer_id: &str,
        blob_b64: &str,
        pin: Option<String>,
        deletions: Option<String>,
    ) -> Result<String, JsError> {
        self.inner
            .account_tv_apply_drawer(dek_b64, drawer_id, blob_b64, pin.as_deref().unwrap_or(""), deletions.as_deref().unwrap_or(""))
            .map_err(js)
    }

    /// Exclusões só são registradas com conta conectada: `owner` é o id do aparelho na conta.
    pub fn account_deletions_bind(&mut self, owner: &str) {
        self.inner.account_deletions_bind(owner);
    }

    /// A conta recebeu as exclusões feitas neste aparelho.
    pub fn account_deletions_published(&mut self) {
        self.inner.account_deletions_published();
    }

    pub fn account_tv_rewrap_password(
        &mut self,
        envelope_json: &str,
        dek_b64: &str,
        new_username: &str,
        new_password: &str,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_rewrap_password(envelope_json, dek_b64, new_username, new_password, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn account_tv_rotate_recovery(
        &mut self,
        envelope_json: &str,
        dek_b64: &str,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_rotate_recovery(envelope_json, dek_b64, pin.as_deref().unwrap_or("")).map_err(js)
    }

    pub fn account_tv_bind_device(
        &mut self,
        envelope_json: &str,
        dek_b64: &str,
        device_id: &str,
        device_name: &str,
        now_secs: f64,
        pin: Option<String>,
    ) -> Result<String, JsError> {
        self.inner.account_tv_bind_device(envelope_json, dek_b64, device_id, device_name, now_secs as i64, pin.as_deref().unwrap_or("")).map_err(js)
    }

    /// Texto i18n do núcleo no idioma atual.
    pub fn t(&self, key: &str) -> String {
        self.inner.translate(key)
    }
}

/// Trabalho de notas do IMDb em fluxo: a casca entrega os bytes dos três `.gz` (akas, basics,
/// ratings, nessa ordem) conforme chegam da rede; o gzip é decodificado aqui dentro.
#[wasm_bindgen]
pub struct ImdbJob {
    inner: Option<iptv_ratings::RatingsJob>,
    finish_job: Option<iptv_ratings::RatingsFinishJob>,
}

fn job_mut(j: &mut ImdbJob) -> Result<&mut iptv_ratings::RatingsJob, JsError> {
    j.inner
        .as_mut()
        .ok_or_else(|| js("trabalho já concluído".into()))
}

#[wasm_bindgen]
impl ImdbJob {
    /// Abre um arquivo: 0 = akas, 1 = basics, 2 = ratings.
    pub fn begin(&mut self, file: u8) -> Result<(), JsError> {
        let f = iptv_ratings::DataFile::from_index(file)
            .ok_or_else(|| js("arquivo inválido".into()))?;
        job_mut(self)?.begin(f).map_err(js)
    }

    /// Entrega um pedaço (bytes comprimidos) do arquivo aberto.
    pub fn push(&mut self, chunk: &[u8]) -> Result<(), JsError> {
        job_mut(self)?.push(chunk).map_err(js)
    }

    /// Fecha o arquivo (falha se o gzip veio cortado).
    pub fn end(&mut self) -> Result<(), JsError> {
        job_mut(self)?.end().map_err(js)
    }

    /// Salva somente o casamento parcial, limitado a 8 MiB.
    pub fn checkpoint(&mut self) -> Result<String, JsError> {
        job_mut(self)?.checkpoint(8 * 1024 * 1024).map_err(js)
    }

    /// Restaura apenas se a fila for a mesma usada no checkpoint.
    pub fn restore_checkpoint(&mut self, json: &str) -> Result<u32, JsError> {
        job_mut(self)?.restore_checkpoint(json, 8 * 1024 * 1024).map(|n| n as u32).map_err(js)
    }

    /// Itens do catálogo a casar.
    pub fn needed(&self) -> u32 {
        self.inner.as_ref().map_or(0, |j| j.needed_len() as u32)
    }

    /// Prévia O(1) de itens da fila que já encontraram título compatível em `title.basics`
    /// (antes de `title.ratings` e do desempate final).
    pub fn matched(&self) -> u32 {
        self.inner.as_ref().map_or(0, |j| j.matched_len() as u32)
    }

    pub fn finish_begin(&mut self, now: f64) -> Result<(), JsError> {
        let job = self.inner.take().ok_or_else(|| js("trabalho já concluído".into()))?;
        self.finish_job = Some(iptv_ratings::RatingsFinishJob::new(job, now as i64).map_err(js)?);
        Ok(())
    }

    pub fn finish_step(&mut self, limit: u32) -> Result<String, JsError> {
        let job = self.finish_job.as_mut().ok_or_else(|| js("finalização não iniciada".into()))?;
        let (more, result) = job.step(limit as usize);
        Ok(serde_json::json!({"more":more,"result":result}).to_string())
    }

    /// Termina e devolve o JSON `{records, stats, processed}`. `now` = instante Unix (JS).
    pub fn finish(&mut self, now: f64) -> Result<String, JsError> {
        let job = self
            .inner
            .take()
            .ok_or_else(|| js("trabalho já concluído".into()))?;
        let r = job.finish(now as i64).map_err(js)?;
        serde_json::to_string(&r).map_err(|e| js(e.to_string()))
    }
}

/// Conferência de um item pela capa: a casca pergunta `step()` (caminho a buscar no TMDb, sem a
/// chave; vazio = terminou), faz o GET (pela camada de rede/DNS do app, no máx. 20/s) e entrega o
/// corpo em `feed` (`feed_missing` para 404). `result_json(now)` devolve o `TmdbRecord`.
#[wasm_bindgen]
pub struct TmdbSession {
    inner: iptv_ratings::tmdb::Session,
}

/// Abre a conferência de um item (JSON `{k,key,title,year,poster}` de `tmdb_queue_json`).
#[wasm_bindgen]
pub fn tmdb_session(item_json: &str) -> Result<TmdbSession, JsError> {
    let j: iptv_ratings::tmdb::TmdbItemJson =
        serde_json::from_str(item_json).map_err(|e| js(e.to_string()))?;
    let item = j.to_item().ok_or_else(|| js("tipo inválido".into()))?;
    Ok(TmdbSession {
        inner: iptv_ratings::tmdb::Session::new(item),
    })
}

#[wasm_bindgen]
impl TmdbSession {
    /// Próxima requisição (caminho com consulta) ou `""` se terminou.
    pub fn step(&self) -> String {
        match self.inner.step() {
            iptv_ratings::tmdb::Step::Fetch(p) => p,
            iptv_ratings::tmdb::Step::Done(_) => String::new(),
        }
    }

    pub fn feed(&mut self, body: &str) {
        self.inner.feed(body);
    }

    /// 404.
    pub fn feed_missing(&mut self) {
        self.inner.feed_missing();
    }

    pub fn requests(&self) -> u32 {
        self.inner.requests()
    }

    /// JSON `{rec: TmdbRecord, title, year}` (só depois de `step() == ""`).
    pub fn result_json(&self, now: f64) -> String {
        let outcome = match self.inner.step() {
            iptv_ratings::tmdb::Step::Done(o) => o,
            _ => iptv_ratings::tmdb::Outcome::NotFound,
        };
        let rec = iptv_ratings::TmdbRecord::from_outcome(self.inner.item(), &outcome, now as i64);
        let (title, year) = match &outcome {
            iptv_ratings::tmdb::Outcome::Confirmed(c) => (c.title.clone(), c.year),
            _ => (String::new(), None),
        };
        serde_json::json!({"rec": rec, "title": title, "year": year}).to_string()
    }
}

/// Atualização diferencial: só `title.ratings.tsv.gz`, para os ids já casados.
#[wasm_bindgen]
pub struct ImdbRatingsJob {
    inner: Option<iptv_ratings::RatingsOnlyJob>,
}

fn rj_mut(j: &mut ImdbRatingsJob) -> Result<&mut iptv_ratings::RatingsOnlyJob, JsError> {
    j.inner
        .as_mut()
        .ok_or_else(|| js("trabalho já concluído".into()))
}

#[wasm_bindgen]
impl ImdbRatingsJob {
    pub fn begin(&mut self) -> Result<(), JsError> {
        rj_mut(self)?.begin().map_err(js)
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), JsError> {
        rj_mut(self)?.push(chunk).map_err(js)
    }

    pub fn end(&mut self) -> Result<(), JsError> {
        rj_mut(self)?.end().map_err(js)
    }

    /// Ids conhecidos.
    pub fn known(&self) -> u32 {
        self.inner.as_ref().map_or(0, |j| j.known_len() as u32)
    }

    /// JSON `[{imdb_id,rating10,votes}]`.
    pub fn finish(&mut self) -> Result<String, JsError> {
        let job = self
            .inner
            .take()
            .ok_or_else(|| js("trabalho já concluído".into()))?;
        let r = job.finish().map_err(js)?;
        serde_json::to_string(&r).map_err(|e| js(e.to_string()))
    }
}

/// Compressor em fluxo dos blobs do IndexedDB (`TNZ` + gzip): a casca empurra pedaços e junta a
/// saída (~12x menor), sem montar a entrada inteira no wasm.
#[wasm_bindgen]
pub struct Packer {
    inner: blob::Packer,
}

#[wasm_bindgen]
impl Packer {
    /// `level` 1 (rápido, padrão para TVs) a 9.
    #[wasm_bindgen(constructor)]
    pub fn new(level: u32) -> Packer {
        Packer {
            inner: blob::Packer::new(level),
        }
    }

    /// Entrega um pedaço; devolve os bytes comprimidos prontos até agora.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<u8>, JsError> {
        self.inner.push(chunk).map_err(|e| js(e.to_string()))
    }

    /// Encerra e devolve o resto.
    pub fn finish(&mut self) -> Result<Vec<u8>, JsError> {
        self.inner.finish().map_err(|e| js(e.to_string()))
    }
}

/// O blob começa com o cabeçalho `TNZ`?
#[wasm_bindgen]
pub fn blob_is_packed(bytes: &[u8]) -> bool {
    blob::is_packed(bytes)
}

/// Descomprime um blob inteiro (formato novo ou antigo). Para JSON pequenos; playlists usam
/// `Engine.load_m3u_packed` e o EPG vai direto a `import_xmltv`.
#[wasm_bindgen]
pub fn blob_unpack(bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    blob::unpack(bytes).map_err(js)
}

/// Reconhece marcas de qualidade e idioma no nome/grupo e devolve JSON `{title, badges}`.
#[wasm_bindgen]
pub fn parse_quality(name: &str, group: Option<String>) -> String {
    let info = iptv_core::quality::parse_quality(name, group.as_deref());
    serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string())
}

/// Regra compartilhada de agendamento, com horários Unix em milissegundos.
#[wasm_bindgen]
pub fn source_refresh_due(
    hours: Option<u32>,
    last_ms: Option<f64>,
    now_ms: f64,
    playing: bool,
) -> bool {
    iptv_app::refresh::refresh_due(hours, last_ms.map(|n| n as i64), now_ms as i64, playing)
}
