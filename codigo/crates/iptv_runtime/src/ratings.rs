// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Notas do IMDb no aparelho, com cache persistente e atualização diferencial.
//!
//! Três custos de rede, do menor ao maior:
//!
//! | operação | download | quando |
//! |---|---|---|
//! | casar itens novos com o **índice local** | 0 | sempre que há fila e o índice existe |
//! | **atualizar notas** (só `title.ratings`) | ~9 MB (0 se "não modificado") | diária, ou a pedido |
//! | **passagem completa** (akas + basics + ratings) | ~770 MB em fluxo | a pedido ou quando há itens novos sem índice |
//!
//! O cache por chave de item (`imdb_ratings`) nunca é refeito sozinho: itens já casados só mudam
//! de nota; itens sem casamento ficam no cache negativo (`imdb_seen`) até "Refazer casamento".

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use iptv_net::imdb::{
    dataset_client, fetch_ratings_only, parse_signature, run_job, signature_text,
    ImdbError, ImdbProgress, Origin, RatingsFetch,
};
use iptv_ratings::{match_index, DataFile, NeededSet, RatingsJob, DEFAULT_BASE};

use crate::error::RuntimeError;
use crate::{lock, unix_now, Runtime, RuntimeEvent};

const SETTING_RESUME: &str = "imdb.resume_plan";
const SETTING_SIGNATURE: &str = "imdb.signature";
const SETTING_CHECKED: &str = "imdb.checked_at";
const SETTING_AUTO: &str = "imdb.auto";
const SETTING_ATTEMPT: &str = "imdb.attempt_at";
const SETTING_FAILURES: &str = "imdb.attempt_failures";
const SETTING_CANCEL_UNTIL: &str = "imdb.cancel_until";
const SETTING_DATASET_AT: &str = "imdb.dataset_at";
const SETTING_FULL_AT: &str = "imdb.full_at";
const SETTING_INDEX_AT: &str = "imdb.index_at";
const SETTING_INDEX_ON: &str = "imdb.index_on";
/// Base alternativa das URLs (testes e espelhos; vazio = oficial).
pub const SETTING_BASE: &str = "imdb.base_url";
/// Intervalo da atualização automática das notas (só `title.ratings`).
pub const AUTO_INTERVAL_SECS: i64 = 24 * 3600;
pub const STOP_DELAY_SECS: i64 = 3600;
/// Itens novos mínimos para a passagem completa automática.
pub const AUTO_NEW_ITEMS: usize = 25;
/// Intervalo mínimo entre passagens completas automáticas.
pub const AUTO_FULL_GAP_SECS: i64 = 30 * 24 * 3600;
/// Intervalo mínimo para reconstruir o índice local.
pub const INDEX_REBUILD_SECS: i64 = 90 * 24 * 3600;

/// O que o trabalho em curso está fazendo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ImdbMode {
    #[default]
    Idle = 0,
    /// Passagem completa em fluxo (~770 MB).
    Full = 1,
    /// Só `title.ratings` (~9 MB).
    Ratings = 2,
    /// Casando contra o índice local (sem rede).
    Local = 3,
}

/// Estado do trabalho (volátil) para a tela de configurações.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImdbRuntimeState {
    pub running: bool,
    pub automatic: bool,
    pub paused_by_player: bool,
    pub stopped_explicitly: bool,
    pub mode: ImdbMode,
    /// Posição do arquivo atual na ordem da passagem.
    pub file: u8,
    pub fraction: f64,
    /// Último resultado: `None` = ok; texto do erro.
    pub error: Option<String>,
    /// A última execução não precisou baixar nada (nada mudou).
    pub up_to_date: bool,
}

/// Situação completa (estado volátil + o que está gravado).
#[derive(Debug, Clone, PartialEq)]
pub struct ImdbStatus {
    pub state: ImdbRuntimeState,
    /// Notas guardadas.
    pub ratings: u32,
    pub updated_at: Option<i64>,
    pub auto_enabled: bool,
    /// Itens à espera de casamento ("sem nota ainda").
    pub queue: u32,
    /// Tamanho do índice local em disco (0 = não existe).
    pub index_bytes: u64,
    pub index_enabled: bool,
    pub resume_pending: bool,
}

/// Plano de um trabalho.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImdbPlan {
    /// Apaga o cache (e o índice) antes: tudo volta à fila.
    pub redo: bool,
    /// Passagem completa sobre a fila.
    pub full: bool,
    /// Casa a fila com o índice local.
    pub local: bool,
    /// Atualização diferencial das notas.
    pub ratings: bool,
}

impl ImdbPlan {
    fn is_empty(self) -> bool {
        !(self.full || self.local || self.ratings || self.redo)
    }
}

fn current_year() -> i32 {
    iptv_core::timeutil::to_civil(unix_now()).year as i32
}

fn age(setting: Option<String>, now: i64) -> Option<i64> {
    setting.and_then(|s| s.parse::<i64>().ok()).map(|t| now - t)
}

impl Runtime {
    /// Remove downloads legados sem alterar o recuo persistido entre aberturas.
    pub(crate) fn imdb_prepare_resume(&self) {
        let root = self.imdb_index_path();
        for dir in [root.with_file_name("imdb-download"), root.with_file_name("imdb-download-ratings")] {
            for file in DataFile::ALL {
                let path = dir.join(file.file_name());
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::remove_file(path.with_extension("resume.json"));
            }
            let _ = std::fs::remove_dir(dir);
        }
    }

    fn imdb_index_path(&self) -> PathBuf {
        self.inner.index_path.clone()
    }

    fn imdb_index_size(&self) -> u64 {
        std::fs::metadata(self.imdb_index_path()).map_or(0, |m| m.len())
    }

    /// Situação atual das notas do IMDb.
    pub fn imdb_status(&self) -> ImdbStatus {
        let state = lock(&self.inner.imdb).clone();
        let (ratings, updated_at, auto, queue, on) = self.read(|st| {
            (
                if state.running { 0 } else { st.imdb_rating_count().unwrap_or(0) as u32 },
                st.imdb_updated_at().ok().flatten().or_else(|| st.get_setting(SETTING_FULL_AT).ok().flatten().and_then(|s| s.parse().ok())),
                st.get_setting(SETTING_AUTO).ok().flatten(),
                if state.running { 0 } else { st.imdb_new_item_count().unwrap_or(0) as u32 },
                st.get_setting(SETTING_INDEX_ON).ok().flatten(),
            )
        });
        ImdbStatus {
            state,
            ratings,
            updated_at,
            auto_enabled: auto.as_deref() != Some("0"),
            queue,
            index_bytes: self.imdb_index_size(),
            index_enabled: on.as_deref() != Some("0"),
            resume_pending: self.read(|st| st.get_setting(SETTING_RESUME).ok().flatten().is_some_and(|v| !v.is_empty())),
        }
    }

    /// Liga/desliga a atualização automática.
    pub fn imdb_set_auto(&self, on: bool) {
        self.write(|st| {
            st.set_setting(SETTING_AUTO, if on { "1" } else { "0" })
                .ok()
        });
        if !on && lock(&self.inner.imdb).automatic { self.cancel("imdb"); }
    }

    /// Liga/desliga o índice local ("Índice local do IMDb"). Desligar apaga o arquivo.
    pub fn imdb_set_index_enabled(&self, on: bool) {
        self.write(|st| {
            st.set_setting(SETTING_INDEX_ON, if on { "1" } else { "0" })
                .ok()
        });
        if !on {
            let _ = std::fs::remove_file(self.imdb_index_path());
        }
    }

    /// Plano de um pedido do usuário. `redo` = "Refazer casamento".
    pub fn imdb_user_plan(&self, redo: bool) -> ImdbPlan {
        let has_index = self.imdb_index_size() > 0;
        let queue = self.read(|s| s.imdb_new_item_count().unwrap_or(0));
        ImdbPlan {
            redo,
            full: redo || (queue > 0 && !has_index),
            local: !redo && queue > 0 && has_index,
            ratings: true,
        }
    }

    /// Plano automático (vazio = nada a fazer), incluindo a primeira importação.
    pub fn imdb_auto_plan(&self) -> ImdbPlan {
        let st = self.imdb_status();
        if st.state.running || !st.auto_enabled {
            return ImdbPlan::default();
        }
        if self.read(|s| s.get_setting(SETTING_CANCEL_UNTIL).ok().flatten().and_then(|v| v.parse::<i64>().ok()).is_some_and(|until| unix_now() < until)) {
            return ImdbPlan::default();
        }
        if let Some(saved) = self.read(|s| s.get_setting(SETTING_RESUME).ok().flatten()) {
            if saved == "redo" { return ImdbPlan { redo: true, full: true, ..ImdbPlan::default() }; }
            if saved == "full" { return ImdbPlan { full: true, ..ImdbPlan::default() }; }
            if saved == "local" { return ImdbPlan { local: true, ratings: true, ..ImdbPlan::default() }; }
            if saved == "ratings" { return ImdbPlan { ratings: true, ..ImdbPlan::default() }; }
        }
        let now = unix_now();
        let checked = self.read(|s| age(s.get_setting(SETTING_CHECKED).ok().flatten(), now));
        let has_index = st.index_bytes > 0;
        let queue = st.queue as usize;
        let full_age = self.read(|s| age(s.get_setting(SETTING_FULL_AT).ok().flatten(), now));
        ImdbPlan {
            redo: false,
            local: has_index && queue > 0,
            full: !has_index && queue > 0 && if self.tmdb_has_key() && self.tmdb_flags().0 {
                queue >= AUTO_NEW_ITEMS && full_age.is_none_or(|a| a >= AUTO_FULL_GAP_SECS)
            } else {
                st.updated_at.is_none() || (queue >= AUTO_NEW_ITEMS && full_age.is_none_or(|a| a >= AUTO_FULL_GAP_SECS))
            },
            ratings: st.updated_at.is_some() && checked.is_none_or(|a| a >= AUTO_INTERVAL_SECS),
        }
    }

    /// Inicia o trabalho pedido pelo usuário. `redo` apaga o cache e refaz tudo.
    pub fn imdb_start(&self, redo: bool) {
        self.write(|s| { let _ = s.set_setting(SETTING_CANCEL_UNTIL, "0"); if redo { let _ = s.set_setting("tmdb.resume_force", "0"); } });
        let plan = self.imdb_user_plan(redo);
        self.imdb_run(plan);
    }

    /// Reserva o plano escolhido para a próxima janela tranquila.
    pub fn imdb_schedule(&self, redo: bool) {
        let status = self.imdb_status();
        if !status.auto_enabled || status.resume_pending { return; }
        let plan = self.imdb_user_plan(redo);
        let saved = if plan.redo { "redo" } else if plan.full { "full" } else if plan.local { "local" } else { "ratings" };
        self.write(|s| { let _ = s.set_setting(SETTING_RESUME, saved); });
        self.inner.emit(RuntimeEvent::ImdbChanged);
    }

    /// Política automática (chamar só em momentos ociosos: app aberto, nada tocando).
    /// Devolve `true` se iniciou algo.
    pub fn imdb_auto_check(&self) -> bool {
        if lock(&self.inner.tmdb).running { return false; }
        if self.tmdb_auto_check() { return true; }
        let mut plan = self.imdb_auto_plan();
        if self.tmdb_has_key() && self.tmdb_flags().0 && !self.tmdb_fallback_allowed() { plan.full = false; }
        if plan.is_empty() {
            // nada do IMDb a fazer: ainda pode haver itens novos para conferir pela capa
            return self.tmdb_auto_check();
        }
        let due = self.read(|s| {
            let last = s.get_setting(SETTING_ATTEMPT).ok().flatten().and_then(|v| v.parse::<i64>().ok());
            let failures = s.get_setting(SETTING_FAILURES).ok().flatten().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            iptv_app::refresh::retry_due(Some(24), last, failures, unix_now().saturating_mul(1000))
        });
        if !due { return false; }
        self.imdb_run_inner(plan, true);
        true
    }

    /// Verifica notas depois das fontes, respeitando a janela de manutenção.
    pub fn imdb_maintenance_check(&self) -> bool {
        self.imdb_maintenance_check_with_playback(false)
    }

    pub fn imdb_maintenance_check_with_playback(&self, playing: bool) -> bool {
        if playing { return false; }
        if !self.busy_sources().is_empty() { return false; }
        let state = self.snapshot();
        let status = self.imdb_status();
        let updated = status.updated_at.unwrap_or(0).saturating_mul(1000);
        let checked = self.read(|s| s.get_setting(SETTING_CHECKED).ok().flatten())
            .and_then(|s| s.parse::<i64>().ok()).unwrap_or(0).saturating_mul(1000);
        let activity = if state.screen == iptv_app::state::Screen::Player {
            iptv_app::refresh::RefreshActivity::Live
        } else { iptv_app::refresh::RefreshActivity::Menu };
        let mut plan = self.imdb_auto_plan();
        if self.tmdb_has_key() && self.tmdb_flags().0 && !self.tmdb_fallback_allowed() { plan.full = false; }
        if plan.is_empty() {
            let quiet = iptv_app::refresh::maintenance_notes_due(true, 0, 0, unix_now().saturating_mul(1000), activity, state.now_ms.saturating_sub(state.last_input_ms), false, false, true);
            return quiet && self.tmdb_auto_check();
        }
        // A fila elegível usa a janela tranquila mesmo antes do prazo diário das notas.
        let window_updated = if status.resume_pending || plan.full || plan.local { 0 } else { updated };
        if !iptv_app::refresh::maintenance_notes_due(status.auto_enabled, window_updated, checked, unix_now().saturating_mul(1000),
            activity, state.now_ms.saturating_sub(state.last_input_ms), false, false, true) { return false; }
        let (last, failures) = self.read(|s| (
            s.get_setting(SETTING_ATTEMPT).ok().flatten().and_then(|v| v.parse::<i64>().ok()),
            s.get_setting(SETTING_FAILURES).ok().flatten().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0),
        ));
        if !iptv_app::refresh::retry_due(Some(24), last, failures, unix_now().saturating_mul(1000)) { return false; }
        if lock(&self.inner.tmdb).running { return false; }
        if self.tmdb_auto_check() { return true; }
        self.imdb_run_inner(plan, true);
        true
    }

    /// Executa um plano em segundo plano (ignorado se já há um trabalho).
    pub fn imdb_run(&self, plan: ImdbPlan) {
        self.imdb_run_inner(plan, false);
    }

    fn imdb_run_inner(&self, plan: ImdbPlan, automatic: bool) {
        {
            let mut s = lock(&self.inner.imdb);
            if s.running {
                return;
            }
            *s = ImdbRuntimeState {
                running: true,
                automatic,
                ..ImdbRuntimeState::default()
            };
        }
        let previous = self.write(|s| {
            let last = s.get_setting(SETTING_ATTEMPT).ok().flatten().unwrap_or_default();
            let failures = s.get_setting(SETTING_FAILURES).ok().flatten().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            let _ = s.set_setting(SETTING_ATTEMPT, &unix_now().saturating_mul(1000).to_string());
            let _ = s.set_setting(SETTING_FAILURES, &failures.saturating_add(1).to_string());
            (last, failures)
        });
        if plan.full || plan.local || plan.ratings { self.write(|s| { let _ = s.set_setting(SETTING_RESUME, if plan.redo { "redo" } else if plan.full { "full" } else if plan.local { "local" } else { "ratings" }); }); }
        self.inner.emit(RuntimeEvent::ImdbChanged);
        let me = self.clone();
        self.inner.spawn_job("imdb".into(), move |cancel| {
            let r = me.run_imdb(cancel, plan);
            let ok = r.is_ok();
            if matches!(r, Err(RuntimeError::Cancelled)) && lock(&me.inner.imdb).paused_by_player {
                me.write(|s| { let _ = s.set_setting(SETTING_ATTEMPT, &previous.0); let _ = s.set_setting(SETTING_FAILURES, &previous.1.to_string()); });
            }
            // Publica o fim apenas depois de atualizar o plano persistido, para o agendador
            // não iniciar outra execução entre os dois estados.
            if ok { me.write(|s| { let _ = s.set_setting(SETTING_FAILURES, "0"); let _ = s.set_setting(SETTING_RESUME, ""); }); }
            {
                let mut s = lock(&me.inner.imdb);
                s.running = false;
                s.automatic = false;
                s.mode = ImdbMode::Idle;
                match r {
                    Ok(up_to_date) => {
                        s.error = None;
                        s.up_to_date = up_to_date;
                        s.fraction = 1.0;
                    }
                    Err(RuntimeError::Cancelled) => s.error = None,
                    Err(e) => s.error = Some(e.user_message()),
                }
            }
            me.inner.emit(RuntimeEvent::ImdbChanged);
            // depois de uma passagem do IMDb (completa, local ou diferencial) vem a conferência
            // pela capa, se houver chave
            if ok {
                let root = me.imdb_index_path();
                for dir in [root.with_file_name("imdb-download"), root.with_file_name("imdb-download-ratings")] {
                    for file in DataFile::ALL {
                        let path = dir.join(file.file_name());
                        let _ = std::fs::remove_file(&path);
                        let _ = std::fs::remove_file(path.with_extension("resume.json"));
                    }
                    let _ = std::fs::remove_dir(dir);
                }
                me.tmdb_after_imdb();
            }
        });
    }

    /// Cancela a pedido do usuário e adia o automático por uma hora.
    pub fn imdb_cancel(&self) {
        { let mut state = lock(&self.inner.imdb); state.paused_by_player = false; state.stopped_explicitly = true; }
        self.write(|s| {
            let _ = s.set_setting(SETTING_CANCEL_UNTIL, &unix_now().saturating_add(STOP_DELAY_SECS).to_string());
        });
        self.cancel("imdb");
    }

    /// Interrompe para reprodução, preservando o plano e o recuo existentes.
    pub fn imdb_pause(&self) {
        if self.imdb_stop_until().is_some_and(|until| until > unix_now()) { return; }
        let running = { let mut state = lock(&self.inner.imdb); if state.running && !state.stopped_explicitly { state.paused_by_player = true; true } else { false } };
        if running { self.cancel("imdb"); }
    }

    pub fn imdb_stop_until(&self) -> Option<i64> { self.read(|s| s.get_setting(SETTING_CANCEL_UNTIL).ok().flatten().and_then(|v| v.parse().ok())) }

    /// Casa já os itens indicados (os que o usuário está vendo) com o índice local, se existir.
    /// Só processa chaves ainda na fila. Devolve quantas notas novas entraram.
    pub fn imdb_match_now(&self, mut needed: NeededSet) -> Result<usize, RuntimeError> {
        if lock(&self.inner.imdb).running {
            return Ok(0);
        }
        let Ok(f) = File::open(self.imdb_index_path()) else {
            return Ok(0);
        };
        self.read(|s| s.imdb_retain_unseen(&mut needed));
        if needed.is_empty() {
            return Ok(0);
        }
        let now = unix_now();
        let res = match_index(std::io::BufReader::new(f), needed, current_year(), now)
            .map_err(RuntimeError::Io)?;
        let processed: Vec<_> = processed_kinds(&res.processed);
        self.write(|s| s.merge_imdb_matches(&res.records, &processed, now))?;
        self.inner.emit(RuntimeEvent::ImdbChanged);
        Ok(res.records.len())
    }

    fn set_progress(&self, mode: ImdbMode) {
        let mut s = lock(&self.inner.imdb);
        s.mode = mode;
        s.fraction = 0.0;
        s.file = 0;
    }

    fn progress_cb(&self) -> impl FnMut(ImdbProgress) + '_ {
        let mut last = -1i32;
        move |p: ImdbProgress| {
            {
                let mut s = lock(&self.inner.imdb);
                s.file = p.file;
                s.fraction = p.fraction;
            }
            let pct = (p.fraction * 200.0) as i32;
            if pct != last {
                last = pct;
                self.inner.emit(RuntimeEvent::ImdbChanged);
            }
        }
    }

    /// Corpo do trabalho. `Ok(true)` = nada precisou ser baixado nem alterado.
    fn run_imdb(&self, cancel: &Arc<AtomicBool>, plan: ImdbPlan) -> Result<bool, RuntimeError> {
        let now = unix_now();
        let mut resolved_first = false;
        let use_tmdb = plan.full && (!lock(&self.inner.imdb).automatic || self.tmdb_flags().0) && self.tmdb_has_key();
        let retry_deferred = self.read(|s| s.get_setting("tmdb.retry_until").ok().flatten().and_then(|v| v.parse::<i64>().ok()).is_some_and(|until| until > now));
        if use_tmdb && retry_deferred && !self.tmdb_fallback_allowed() {
            return Err(RuntimeError::Invalid("TMDb temporariamente indisponível; tente novamente mais tarde".into()));
        }
        if use_tmdb && !retry_deferred {
            if let Some(key) = self.tmdb_key() {
                let fresh_redo = plan.redo && self.read(|s| s.get_setting("tmdb.resume_force").ok().flatten().as_deref() != Some("1"));
                if fresh_redo { self.write(|s| { let _ = s.set_setting("tmdb.resume_force", "1"); }); }
                let first = self.run_tmdb(&key, cancel, fresh_redo);
                let result = match first {
                    Err(RuntimeError::Cancelled) => return Err(RuntimeError::Cancelled),
                    Err(RuntimeError::TmdbAuth) if !key.starts_with("relay:") => {
                        if let Some(relay) = self.embedded_tmdb_key().filter(|k| k.starts_with("relay:")) {
                            self.run_tmdb(&relay, cancel, false)
                        } else { Err(RuntimeError::TmdbAuth) }
                    }
                    other => other,
                };
                match result {
                    Ok(()) => { self.tmdb_record_success(); if plan.redo { self.write(|s| { let _ = s.set_setting("tmdb.resume_force", "0"); }); } resolved_first = true; }
                    Err(RuntimeError::Cancelled) => return Err(RuntimeError::Cancelled),
                    Err(error) => {
                        self.tmdb_record_error(&error);
                        if !matches!(error, RuntimeError::TmdbUnavailable(_)) || !self.tmdb_fallback_allowed() || self.read(|s| s.tmdb_unapplied_count().unwrap_or(0)) > 0 { return Err(error); }
                    }
                }
            }
        }
        let queue = if plan.redo { self.read(|s| s.ratings_needed())? } else { self.read(|s| s.imdb_queue())? };
        if self.read(|s| s.ratings_needed())?.is_empty() {
            return Err(RuntimeError::Invalid(
                "não há filmes ou séries no catálogo para buscar notas".into(),
            ));
        }
        let mut client = dataset_client(self.net_config());
        let base = self
            .read(|s| s.get_setting(SETTING_BASE).ok().flatten())
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BASE.to_string());
        if let Some(h) = url::Url::parse(&base)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
        {
            client.allow_host(&h);
        }
        let mut did_something = resolved_first;

        if plan.ratings && !plan.full {
            let ids = self.read(|s| s.imdb_known_ids())?;
            let prior = self
                .read(|s| s.get_setting(SETTING_SIGNATURE).ok().flatten())
                .map(|s| parse_signature(&s));
            {
                self.set_progress(ImdbMode::Ratings);
                let mut cb = self.progress_cb();
                let r = fetch_ratings_only(&client, &base, &ids, prior.as_ref(), cancel, &mut cb)
                    .map_err(|e| map_imdb(e, cancel))?;
                match r {
                    RatingsFetch::NotModified => {}
                    RatingsFetch::Updated {
                        updates, signature, ..
                    } => {
                        self.write(|s| -> Result<(), RuntimeError> {
                            s.apply_imdb_updates(&updates, now)?;
                            s.set_setting(SETTING_SIGNATURE, &signature)?;
                            s.set_setting(SETTING_DATASET_AT, &now.to_string())?;
                            Ok(())
                        })?;
                        did_something = true;
                    }
                }
                self.write(|s| s.set_setting(SETTING_CHECKED, &now.to_string()).ok());
            }
        }

        let dataset_at = self.read(|s| s.get_setting(SETTING_DATASET_AT).ok().flatten())
            .and_then(|s| s.parse::<i64>().ok()).unwrap_or_else(|| {
                let full = self.read(|s| s.get_setting(SETTING_FULL_AT).ok().flatten())
                    .and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                full.max(self.imdb_status().updated_at.unwrap_or(0))
            });
        let queue = if !plan.redo && dataset_at > 0 { self.read(|s| s.imdb_queue_unrated(dataset_at))? } else { queue };
        if !queue.is_empty() {
            let index = self.imdb_index_path();
            let full_age = self.read(|s| age(s.get_setting(SETTING_FULL_AT).ok().flatten(), now));
            let old_enough = full_age.is_none_or(|a| a >= AUTO_FULL_GAP_SECS);
            if (!resolved_first || (!plan.redo && queue.len() >= AUTO_NEW_ITEMS && old_enough)) && (plan.full || (dataset_at > 0 && !index.exists() && queue.len() >= AUTO_NEW_ITEMS && old_enough)) {
                self.run_full(&client, &base, cancel, queue, now)?;
                if plan.redo { self.write(|s| { let _ = s.set_setting("tmdb.resume_force", "0"); }); }
                did_something = true;
            } else if !plan.redo && (plan.local || dataset_at > 0) && index.exists() {
                self.set_progress(ImdbMode::Local);
                let f = File::open(&index).map_err(|e| RuntimeError::Io(e.to_string()))?;
                let res = match_index(std::io::BufReader::new(f), queue, current_year(), now)
                    .map_err(RuntimeError::Io)?;
                let processed = processed_kinds(&res.processed);
                self.write(|s| s.merge_imdb_matches(&res.records, &processed, now))?;
                did_something = true;
            }
        }
        Ok(!did_something)
    }

    /// Passagem completa sobre a fila; gera o índice local se ligado e velho/ausente.
    fn run_full(
        &self,
        client: &iptv_net::HttpClient,
        base: &str,
        cancel: &Arc<AtomicBool>,
        queue: NeededSet,
        now: i64,
    ) -> Result<(), RuntimeError> {
        self.set_progress(ImdbMode::Full);
        let (index_on, index_age) = self.read(|s| {
            (
                s.get_setting(SETTING_INDEX_ON).ok().flatten(),
                age(s.get_setting(SETTING_INDEX_AT).ok().flatten(), now),
            )
        });
        let path = self.imdb_index_path();
        let build_index = index_on.as_deref() != Some("0")
            && (!path.exists() || index_age.is_none_or(|a| a >= INDEX_REBUILD_SECS));
        let mut cb = self.progress_cb();
        let ratings_meta;
        let result = if build_index {
            let mut job = RatingsJob::with_index(queue, current_year());
            ratings_meta = run_job(&mut job, Origin::Network(client, base), cancel, &mut cb)
                .map_err(|e| map_imdb(e, cancel))?;
            let tmp = path.with_extension("tmp");
            let file = File::create(&tmp).map_err(|e| RuntimeError::Io(e.to_string()))?;
            let mut w = BufWriter::new(file);
            let out = job.finish_with_index(now, &mut w).map_err(RuntimeError::Io);
            drop(w);
            match out {
                Ok((res, _)) => {
                    std::fs::rename(&tmp, &path).map_err(|e| RuntimeError::Io(e.to_string()))?;
                    self.write(|s| s.set_setting(SETTING_INDEX_AT, &now.to_string()).ok());
                    res
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
            }
        } else {
            let mut job = RatingsJob::new(queue, current_year());
            ratings_meta = run_job(&mut job, Origin::Network(client, base), cancel, &mut cb)
                .map_err(|e| map_imdb(e, cancel))?;
            job.finish(now).map_err(RuntimeError::Io)?
        };
        let processed = processed_kinds(&result.processed);
        self.write(|s| -> Result<(), RuntimeError> {
            s.merge_imdb_matches(&result.records, &processed, now)?;
            s.set_setting(SETTING_FULL_AT, &now.to_string())?;
            s.set_setting(SETTING_DATASET_AT, &now.to_string())?;
            s.set_setting(SETTING_CHECKED, &now.to_string())?;
            Ok(())
        })?;
        // assinatura do arquivo de notas (para o diferencial saber de onde partir)
        if let Some(meta) = ratings_meta {
            let sig = signature_text(&meta);
            self.write(|s| s.set_setting(SETTING_SIGNATURE, &sig).ok());
        }
        Ok(())
    }
}

fn map_imdb(e: ImdbError, cancel: &AtomicBool) -> RuntimeError {
    match e {
        ImdbError::Cancelled => RuntimeError::Cancelled,
        ImdbError::Net(n) => RuntimeError::from_net_cancelable(n, cancel),
        ImdbError::Data(m) => RuntimeError::Io(m),
    }
}

fn processed_kinds(p: &[(String, String)]) -> Vec<(iptv_ratings::Kind, String)> {
    p.iter()
        .filter_map(|(k, key)| {
            k.chars()
                .next()
                .and_then(iptv_ratings::Kind::from_char)
                .map(|k| (k, key.clone()))
        })
        .collect()
}
