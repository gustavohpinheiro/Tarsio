// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Confirmação pela capa (TMDb) no aparelho: depois de uma passagem do IMDb, os itens com capa do
//! TMDb cujo casamento por título é incerto (sem nota, `dica`, `popular`; com "verificar todos",
//! todos) são conferidos pela capa. O TMDb só resolve a identidade (`imdb_id`); a nota continua
//! vindo de `title.ratings` do IMDb.
//!
//! Sem chave nada disto roda e o app funciona como antes. A chave fica só na memória do
//! executor: quem a guarda (cofre do Android, `secrets` da web) a entrega por
//! [`Runtime::tmdb_set_key`].
//!
//! Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use iptv_net::imdb::{dataset_client, fetch_ratings_only, ImdbError, RatingsFetch};
use iptv_net::tmdb::{check_items, TmdbClient, TmdbError};
use iptv_ratings::tmdb::{estimate_secs, Outcome, TmdbRecord};
use iptv_ratings::DEFAULT_BASE;

use crate::error::RuntimeError;
use crate::ratings::{SETTING_BASE, STOP_DELAY_SECS};
use crate::{lock, unix_now, Runtime, RuntimeEvent};

const SETTING_AUTO: &str = "tmdb.auto";
const SETTING_ALL: &str = "tmdb.all";
const SETTING_PENDING: &str = "tmdb.resume_pending";
const SETTING_FORCE: &str = "tmdb.resume_force";
const SETTING_CANCEL_UNTIL: &str = "tmdb.cancel_until";
const SETTING_RETRY_UNTIL: &str = "tmdb.retry_until";
const SETTING_OUTAGE_SINCE: &str = "tmdb.outage_since";
const SETTING_OUTAGE_COUNT: &str = "tmdb.outage_count";
const SETTING_OUTAGE_LAST: &str = "tmdb.outage_last";
const SETTING_RETRY_COUNT: &str = "tmdb.retry_count";
const SETTING_LAST_KIND: &str = "tmdb.last_failure_kind";
const RETRY_STEPS: [i64; 4] = [900, 3600, 21600, 86400];
const FALLBACK_OUTAGE_SECS: i64 = 3 * 86400;
pub const SETTING_READY_AT: &str = "tmdb.ready_at";
/// Base alternativa da API (testes; vazio = oficial).
pub const SETTING_API_BASE: &str = "tmdb.base_url";
/// Trabalhadores em paralelo (o limite de 20 requisições/s vale para todos juntos).
const WORKERS: usize = 6;
/// Resultados juntados antes de gravar no banco.
const FLUSH_EVERY: usize = 200;

/// Fase do trabalho em curso.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TmdbPhase {
    #[default]
    Idle = 0,
    /// Conferindo as capas no TMDb.
    Checking = 1,
    /// Baixando as notas dos títulos confirmados (`title.ratings`, ~9 MB).
    Ratings = 2,
}

/// Estado volátil do trabalho.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TmdbRuntimeState {
    pub running: bool,
    pub paused_by_player: bool,
    pub stopped_explicitly: bool,
    pub phase: TmdbPhase,
    /// Itens conferidos nesta execução e total da fila.
    pub done: u32,
    pub total: u32,
    /// Confirmados (com IMDb) por esta execução.
    pub confirmed: u32,
    /// Notas trocadas ou acrescentadas pela capa nesta execução.
    pub overridden: u32,
    /// Erro da última execução (texto pt-BR), se houve.
    pub error: Option<String>,
}

/// Situação completa para a tela de configurações.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbStatus {
    pub state: TmdbRuntimeState,
    pub has_key: bool,
    pub auto_enabled: bool,
    pub verify_all: bool,
    /// Itens confirmados pela capa (guardados).
    pub confirmed: u32,
    /// Itens já conferidos (positivos e negativos).
    pub checked: u32,
    /// Itens que a próxima execução conferiria (0 enquanto roda).
    pub queue: u32,
    /// Tempo estimado dessa execução, em segundos.
    pub estimate_secs: u32,
}

fn user_error(e: &TmdbError) -> Option<String> {
    match e {
        TmdbError::Cancelled => None,
        TmdbError::InvalidKey => {
            Some("Chave do TMDb recusada. Confira a chave nas configurações.".into())
        }
        TmdbError::Rejected => Some("Consulta TMDb recusada".into()),
        TmdbError::Net(m) => Some(format!("TMDb: {m}")),
    }
}

impl Runtime {
    /// Busca imagens usando apenas a chave informada pelo usuário e o cliente de rede do TMDb.
    pub fn search_profile_avatars(&self, query: &str) -> Result<Vec<(String, String)>, RuntimeError> {
        if self.inner.tmdb_user_key_rejected.load(std::sync::atomic::Ordering::Relaxed) { return Err(RuntimeError::Invalid("Chave do TMDb recusada".into())); }
        let Some(key) = self.tmdb_key() else { return Ok(Vec::new()) };
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let client = self.tmdb_client(&key, Arc::new(AtomicBool::new(false)));
        match client.fetch(&format!("/search/multi?query={encoded}")) {
            Ok(Some(body)) => Ok(iptv_core::avatar::search_results(&body)),
            Ok(None) => Ok(Vec::new()),
            Err(TmdbError::InvalidKey) => {
                self.inner.tmdb_user_key_rejected.store(true, std::sync::atomic::Ordering::Relaxed);
                Err(RuntimeError::Invalid("Chave do TMDb recusada".into()))
            }
            Err(e) => Err(RuntimeError::Invalid(user_error(&e).unwrap_or_default())),
        }
    }
    /// Define (ou apaga, com `None`/vazio) a chave do TMDb do usuário (prioridade sobre a embutida).
    pub fn tmdb_set_key(&self, key: Option<&str>) {
        let k = key
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(String::from);
        *lock(&self.inner.tmdb_key) = k;
        self.inner
            .tmdb_user_key_rejected
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.inner.emit(RuntimeEvent::TmdbChanged);
    }

    /// Define a chave embutida no build publicado (usada apenas nos detalhes sob demanda).
    pub fn tmdb_set_embedded_key(&self, key: Option<&str>) {
        let k = key
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(String::from);
        *lock(&self.inner.tmdb_embedded_key) = k;
        self.inner
            .tmdb_embedded_key_rejected
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.inner.emit(RuntimeEvent::TmdbChanged);
    }

    pub fn user_tmdb_key(&self) -> Option<String> {
        lock(&self.inner.tmdb_key).clone()
    }

    pub fn embedded_tmdb_key(&self) -> Option<String> {
        lock(&self.inner.tmdb_embedded_key).clone()
    }

    /// A conferência usa a chave pessoal ou o servidor configurado.
    pub fn tmdb_has_key(&self) -> bool {
        self.tmdb_key().is_some()
    }

    pub fn effective_tmdb_key(&self) -> Option<String> {
        if !self
            .inner
            .tmdb_user_key_rejected
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            if let Some(uk) = self.user_tmdb_key() {
                return Some(uk);
            }
        }
        if !self
            .inner
            .tmdb_embedded_key_rejected
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return self.embedded_tmdb_key();
        }
        None
    }

    pub(crate) fn tmdb_key(&self) -> Option<String> {
        self.user_tmdb_key().or_else(|| self.embedded_tmdb_key().filter(|k| k.starts_with("relay:")))
    }

    fn tmdb_api_base(&self) -> String {
        self.read(|s| s.get_setting(SETTING_API_BASE).ok().flatten())
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| iptv_ratings::tmdb::API_BASE.to_string())
    }

    pub(crate) fn tmdb_client_public(&self, key: &str, cancel: Arc<AtomicBool>) -> TmdbClient {
        self.tmdb_client(key, cancel)
    }

    fn tmdb_client(&self, key: &str, cancel: Arc<AtomicBool>) -> TmdbClient {
        if let Some(base) = key.strip_prefix("relay:") {
            return TmdbClient::with_relay(self.net_config(), cancel, base);
        }
        TmdbClient::with_base(
            self.net_config(),
            key,
            cancel,
            &self.tmdb_api_base(),
            iptv_ratings::tmdb::MAX_REQUESTS_PER_SEC,
        )
    }

    /// "Testar chave": uma requisição barata. Bloqueia (chame de uma thread de fundo).
    pub fn tmdb_test_key(&self, key: &str) -> Result<(), RuntimeError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(RuntimeError::Invalid("informe a chave do TMDb".into()));
        }
        let c = self.tmdb_client(key, Arc::new(AtomicBool::new(false)));
        c.test_key().map_err(|e| {
            RuntimeError::Invalid(user_error(&e).unwrap_or_else(|| "cancelado".into()))
        })
    }

    /// Liga/desliga a conferência automática depois das passagens do IMDb.
    pub fn tmdb_set_auto(&self, on: bool) {
        self.write(|st| {
            st.set_setting(SETTING_AUTO, if on { "1" } else { "0" })
                .ok()
        });
    }

    /// "Verificar todos pela capa": inclui também os casamentos `ano`/`único`.
    pub fn tmdb_set_verify_all(&self, on: bool) {
        self.write(|st| st.set_setting(SETTING_ALL, if on { "1" } else { "0" }).ok());
    }

    pub(crate) fn tmdb_flags(&self) -> (bool, bool) {
        self.read(|s| {
            (
                s.get_setting(SETTING_AUTO).ok().flatten().as_deref() != Some("0"),
                s.get_setting(SETTING_ALL).ok().flatten().as_deref() == Some("1"),
            )
        })
    }

    /// Situação atual (a fila só é calculada com o trabalho parado).
    pub fn tmdb_status(&self) -> TmdbStatus {
        let state = lock(&self.inner.tmdb).clone();
        let (auto, all) = self.tmdb_flags();
        let (confirmed, checked) = self.read(|s| {
            (
                if state.running { 0 } else { s.tmdb_confirmed_count().unwrap_or(0) as u32 },
                if state.running { 0 } else { s.tmdb_checked_count().unwrap_or(0) as u32 },
            )
        });
        let queue = if state.running {
            0
        } else {
            self.read(|s| s.tmdb_queue(all).map(|q| q.len()).unwrap_or(0)) as u32
        };
        TmdbStatus {
            has_key: self.user_tmdb_key().is_some(),
            auto_enabled: auto,
            verify_all: all,
            confirmed,
            checked,
            queue,
            estimate_secs: estimate_secs(queue),
            state,
        }
    }

    /// Pedido do usuário. `force` ("Conferir de novo") esquece as conferências e refaz tudo.
    pub fn tmdb_start(&self, force: bool) {
        self.write(|s| { let _ = s.set_setting(SETTING_CANCEL_UNTIL, "0"); });
        self.tmdb_run(force);
    }

    pub fn tmdb_cancel(&self) {
        { let mut state = lock(&self.inner.tmdb); state.paused_by_player = false; state.stopped_explicitly = true; }
        self.write(|s| { let _ = s.set_setting(SETTING_CANCEL_UNTIL, &unix_now().saturating_add(STOP_DELAY_SECS).to_string()); });
        self.cancel("tmdb");
    }

    pub fn tmdb_pause(&self) {
        if self.tmdb_stop_until().is_some_and(|until| until > unix_now()) { return; }
        let running = { let mut state = lock(&self.inner.tmdb); if state.running && !state.stopped_explicitly { state.paused_by_player = true; true } else { false } };
        if running { self.cancel("tmdb"); }
    }

    /// Política automática (momentos ociosos): há chave, a conferência automática está ligada,
    /// nada do IMDb roda e há o que conferir ou aplicar. Devolve `true` se iniciou algo.
    pub fn tmdb_auto_check(&self) -> bool {
        if !self.tmdb_has_key() || lock(&self.inner.imdb).running || lock(&self.inner.tmdb).running
        {
            return false;
        }
        let (auto, all) = self.tmdb_flags();
        let (pending, deferred) = self.read(|s| (
            s.get_setting(SETTING_PENDING).ok().flatten().as_deref() == Some("1"),
            [SETTING_CANCEL_UNTIL, SETTING_RETRY_UNTIL].iter().any(|key| s.get_setting(key).ok().flatten().and_then(|v| v.parse::<i64>().ok()).is_some_and(|t| t > unix_now())),
        ));
        if !auto || deferred {
            return false;
        }
        let work = self.read(|s| {
            s.tmdb_unapplied_count().unwrap_or(0) > 0
                || s.tmdb_queue(all).map(|q| !q.is_empty()).unwrap_or(false)
        });
        if work || pending {
            self.tmdb_run(false);
        }
        work || pending
    }

    /// Chamado ao fim de cada trabalho do IMDb bem-sucedido.
    pub(crate) fn tmdb_after_imdb(&self) {
        if self.snapshot().screen != iptv_app::state::Screen::Player { self.tmdb_auto_check(); }
    }

    fn tmdb_run(&self, force: bool) {
        let Some(key) = self.tmdb_key() else {
            lock(&self.inner.tmdb).error =
                Some("Informe a chave do TMDb nas configurações.".into());
            self.inner.emit(RuntimeEvent::TmdbChanged);
            return;
        };
        {
            let mut s = lock(&self.inner.tmdb);
            if s.running {
                return;
            }
            *s = TmdbRuntimeState {
                running: true,
                phase: TmdbPhase::Checking,
                ..TmdbRuntimeState::default()
            };
        }
        self.write(|s| { let _ = s.set_setting(SETTING_PENDING, "1"); let _ = s.set_setting(SETTING_RETRY_UNTIL, "0"); if force { let _ = s.set_setting(SETTING_FORCE, "1"); } });
        self.inner.emit(RuntimeEvent::TmdbChanged);
        let me = self.clone();
        self.inner.spawn_job("tmdb".into(), move |cancel| {
            let r = me.run_tmdb(&key, cancel, force);
            if r.is_ok() { me.tmdb_record_success(); me.write(|s| { let _ = s.set_setting(SETTING_PENDING, "0"); let _ = s.set_setting(SETTING_FORCE, "0"); let _ = s.set_setting(SETTING_READY_AT, &unix_now().to_string()); }); }
            else if !matches!(r, Err(RuntimeError::Cancelled)) { me.tmdb_record_error(r.as_ref().err().unwrap()); }
            {
                let mut s = lock(&me.inner.tmdb);
                s.running = false;
                s.phase = TmdbPhase::Idle;
                match r {
                    Ok(()) | Err(RuntimeError::Cancelled) => s.error = None,
                    Err(e) => s.error = Some(e.user_message()),
                }
            }
            me.inner.emit(RuntimeEvent::TmdbChanged);
            // as notas mudaram: a casca recarrega as listas
            me.inner.emit(RuntimeEvent::ImdbChanged);
        });
    }

    pub(crate) fn run_tmdb(
        &self,
        key: &str,
        cancel: &Arc<AtomicBool>,
        force: bool,
    ) -> Result<(), RuntimeError> {
        let (_, all) = self.tmdb_flags();
        let all = all || force || self.read(|s| s.get_setting(SETTING_FORCE).ok().flatten().as_deref() == Some("1"));
        if force {
            self.write(|s| s.tmdb_clear())?;
        }
        let queue = self.read(|s| s.tmdb_queue(all))?;
        { let mut state = lock(&self.inner.tmdb); state.total = queue.len() as u32; state.done = 0; }
        self.inner.emit(RuntimeEvent::TmdbChanged);

        let mut result: Result<(), RuntimeError> = Ok(());
        if !queue.is_empty() {
            let client = if let Some(base) = key.strip_prefix("relay:") {
                TmdbClient::with_relay_scan(self.net_config(), Arc::clone(cancel), base)
            } else {
                self.tmdb_client(key, Arc::clone(cancel))
            };
            let mut buf: Vec<TmdbRecord> = Vec::new();
            let mut last_pct = -1i32;
            let total = queue.len().max(1);
            let now = unix_now();
            let out = check_items(&client, queue, WORKERS, &mut |item, outcome, _| {
                buf.push(TmdbRecord::from_outcome(item, outcome, now));
                let done = {
                    let mut s = lock(&self.inner.tmdb);
                    s.done += 1;
                    if matches!(outcome, Outcome::Confirmed(c) if c.imdb_id.is_some()) {
                        s.confirmed += 1;
                    }
                    s.done
                };
                if buf.len() >= FLUSH_EVERY {
                    let batch = std::mem::take(&mut buf);
                    let _ = self.write(|s| { s.tmdb_save(&batch)?; s.tmdb_apply_known(now)?; Ok::<_, iptv_store::error::StoreError>(()) });
                }
                let pct = (done as usize * 200 / total) as i32;
                if pct != last_pct {
                    last_pct = pct;
                    self.inner.emit(RuntimeEvent::TmdbChanged);
                }
            });
            // o que já foi conferido vale, mesmo se o trabalho parou
            if !buf.is_empty() {
                self.write(|s| { s.tmdb_save(&buf)?; s.tmdb_apply_known(now)?; Ok::<_, iptv_store::error::StoreError>(()) })?;
            }
            match out {
                Ok(summary) if summary.failed > 0 && summary.done > 0 => result = Err(RuntimeError::TmdbPartial),
                Ok(summary) if summary.failed > 0 => result = Err(if client.probe() { RuntimeError::TmdbPartial } else { RuntimeError::TmdbUnavailable("tente novamente mais tarde".into()) }),
                Ok(_) => {}
                Err(e) => result = Err(match e {
                    TmdbError::Cancelled => RuntimeError::Cancelled,
                    TmdbError::InvalidKey => RuntimeError::TmdbAuth,
                    TmdbError::Rejected => RuntimeError::Invalid("Consulta TMDb recusada".into()),
                    TmdbError::Net(message) if lock(&self.inner.tmdb).done > 0 => { let _ = message; RuntimeError::TmdbPartial },
                    TmdbError::Net(message) => if client.probe() { RuntimeError::TmdbPartial } else { RuntimeError::TmdbUnavailable(message) },
                }),
            }
        }
        if cancel.load(std::sync::atomic::Ordering::Relaxed) && result.is_ok() {
            result = Err(RuntimeError::Cancelled);
        }
        // Em pausa, preserva as confirmações e retoma a aplicação quando for tranquilo.
        let paused_by_player = lock(&self.inner.tmdb).paused_by_player;
        if (result.is_ok() || !paused_by_player) && self.read(|s| s.tmdb_unapplied_count())? > 0 {
            let fresh = Arc::new(AtomicBool::new(false));
            let applied = self.apply_tmdb(if result.is_ok() { cancel } else { &fresh });
            if result.is_ok() {
                result = applied;
            }
        }
        result
    }

    pub(crate) fn tmdb_record_error(&self, error: &RuntimeError) {
        let has_success = lock(&self.inner.tmdb).done > 0;
        self.write(|s| {
            let read = |key| s.get_setting(key).ok().flatten().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            let retry = read(SETTING_RETRY_COUNT).saturating_add(1);
            let since = read(SETTING_OUTAGE_SINCE);
            let count = read(SETTING_OUTAGE_COUNT).saturating_add(1);
            let delay = RETRY_STEPS[(retry.saturating_sub(1) as usize).min(RETRY_STEPS.len() - 1)];
            let kind = match error { RuntimeError::TmdbAuth => "auth", RuntimeError::TmdbPartial => "partial", RuntimeError::TmdbUnavailable(_) => "outage", _ => "other" };
            let _ = s.set_setting(SETTING_LAST_KIND, kind);
            let _ = s.set_setting(SETTING_RETRY_COUNT, &retry.to_string());
            let _ = s.set_setting(SETTING_RETRY_UNTIL, &unix_now().saturating_add(delay).to_string());
            if has_success || matches!(error, RuntimeError::TmdbPartial) {
                let _ = s.set_setting(SETTING_OUTAGE_SINCE, "0");
                let _ = s.set_setting(SETTING_OUTAGE_COUNT, "0");
                let _ = s.set_setting(SETTING_OUTAGE_LAST, "0");
            } else if matches!(error, RuntimeError::TmdbUnavailable(_)) {
                if since <= 0 { let _ = s.set_setting(SETTING_OUTAGE_SINCE, &unix_now().to_string()); }
                let _ = s.set_setting(SETTING_OUTAGE_COUNT, &count.to_string());
                let _ = s.set_setting(SETTING_OUTAGE_LAST, &unix_now().to_string());
            }
        });
    }

    pub(crate) fn tmdb_fallback_allowed(&self) -> bool {
        let (since, count, last, kind) = self.read(|s| {
            let read = |key| s.get_setting(key).ok().flatten().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            (read(SETTING_OUTAGE_SINCE), read(SETTING_OUTAGE_COUNT), read(SETTING_OUTAGE_LAST), s.get_setting(SETTING_LAST_KIND).ok().flatten().unwrap_or_default())
        });
        if since <= 0 { !matches!(kind.as_str(), "auth" | "other") }
        else { count >= 2 && last.saturating_sub(since) >= FALLBACK_OUTAGE_SECS }
    }

    pub(crate) fn tmdb_record_success(&self) {
        self.write(|s| {
            let _ = s.set_setting(SETTING_OUTAGE_SINCE, "0");
            let _ = s.set_setting(SETTING_OUTAGE_COUNT, "0");
            let _ = s.set_setting(SETTING_OUTAGE_LAST, "0");
            let _ = s.set_setting(SETTING_RETRY_COUNT, "0");
            let _ = s.set_setting(SETTING_LAST_KIND, "");
        });
    }

    pub fn tmdb_stop_until(&self) -> Option<i64> { self.read(|s| s.get_setting(SETTING_CANCEL_UNTIL).ok().flatten().and_then(|v| v.parse().ok())) }

    /// Pede a nota dos títulos confirmados que o banco não conhece e aplica as confirmações.
    fn apply_tmdb(&self, cancel: &Arc<AtomicBool>) -> Result<(), RuntimeError> {
        let now = unix_now();
        let ids = self.read(|s| s.tmdb_ids_without_rating())?;
        let mut updates = Vec::new();
        if !ids.is_empty() {
            lock(&self.inner.tmdb).phase = TmdbPhase::Ratings;
            self.inner.emit(RuntimeEvent::TmdbChanged);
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
            let r = fetch_ratings_only(&client, &base, &ids, None, cancel, &mut |_| {}).map_err(
                |e| match e {
                    ImdbError::Cancelled => RuntimeError::Cancelled,
                    ImdbError::Net(n) => RuntimeError::from_net_cancelable(n, cancel),
                    ImdbError::Data(m) => RuntimeError::Io(m),
                },
            )?;
            if let RatingsFetch::Updated { updates: u, .. } = r {
                updates = u;
            }
        }
        let stats = self.write(|s| {
            let stats = s.tmdb_apply(&updates, now)?;
            if !ids.is_empty() && s.imdb_updated_at()?.is_none() {
                s.set_setting("imdb.updated_at", &now.to_string())?;
            }
            Ok::<_, iptv_store::error::StoreError>(stats)
        })?;
        lock(&self.inner.tmdb).overridden = stats.overridden + stats.added;
        Ok(())
    }
}
