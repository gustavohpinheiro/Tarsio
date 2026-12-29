//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Ponte UniFFI (Kotlin) do Tarsio: o objeto [`Engine`] implementa o contrato do núcleo
//! sobre `iptv_runtime` (SQLite + rede + reduzidor). O catálogo fica no SQLite: nada aqui
//! serializa listas inteiras, apenas páginas e resultados limitados.
//!
//! As funções são bloqueantes: o Kotlin as chama em `Dispatchers.IO`. Mudanças de estado e
//! eventos assíncronos chegam pelo [`StateListener`].

mod types;
mod web;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use iptv_app::i18n::{self, Lang};
use iptv_app::{Action, Screen};
use iptv_core::account;
use iptv_core::catchup::build_catchup_url;
use iptv_core::cloud_backup;
use iptv_core::config_export::{export_json, import_json, ConfigExport};
use iptv_core::model::{CategoryKind, Programme, Source, SourceKind, StreamOptions};
use iptv_core::secrets::secret_key_for_source;
use iptv_net::{DnsMode, NetConfig};
use iptv_ratings::Kind as RatingKind;
use iptv_runtime::{Runtime, RuntimeEvent};
use iptv_store::{PageOpts, Store, DEFAULT_PROFILE_ID};

/// Nome que a migração do armazenamento dá ao perfil inicial.
const SEEDED_PROFILE_NAME: &str = "Padrão";

/// Diagnóstico de rede no logcat (tag `TarsioNet`). As linhas nunca têm URL, usuário nem senha.
#[cfg(target_os = "android")]
fn net_diagnostic_log(message: &str) {
    use std::ffi::CString;
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: i32, tag: *const std::os::raw::c_char, text: *const std::os::raw::c_char) -> i32;
    }
    const WARN: i32 = 5;
    if let (Ok(tag), Ok(text)) = (CString::new("TarsioNet"), CString::new(message.replace('\0', " "))) {
        // SAFETY: ponteiros para strings C válidas e terminadas em NUL durante a chamada.
        unsafe { __android_log_write(WARN, tag.as_ptr(), text.as_ptr()); }
    }
}

#[cfg(not(target_os = "android"))]
fn net_diagnostic_log(_message: &str) {}

pub use types::*;

uniffi::setup_scaffolding!();

/// Tamanho da página ao procurar outras versões de um título (índice ou varredura).
const VERSION_PAGE: usize = 500;

const SETTING_ACTIVE_SOURCE: &str = "active_source";
const SETTING_EPG_URL: &str = "epg_url";

#[derive(Debug, Clone, Default)]
struct AccountSessionVault {
    account_id: String,
    write_token: String,
    dek_b64: String,
    device_id: String,
    device_name: String,
    username_display: String,
    logical_clock: u64,
    max_seen_clock: u64,
    last_synced_version: u64,
    dirty: bool,
    last_sync_at: i64,
}

impl AccountSessionVault {
    fn from_json_str(text: &str) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let gs = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let logical_clock = v.get("logical_clock").and_then(|x| x.as_u64()).unwrap_or(0);
        let dirty = v.get("dirty").and_then(|x| x.as_bool()).unwrap_or(false);
        // só o que veio do servidor: com ajuste pendente, o contador local ainda não foi visto por ninguém
        let max_seen_clock = v.get("max_seen_clock").and_then(|x| x.as_u64()).unwrap_or(if dirty { 0 } else { logical_clock });
        // versões anteriores copiavam o contador local para cá: com ajuste pendente, esse valor não serve
        let max_seen_clock = if dirty && max_seen_clock >= logical_clock { 0 } else { max_seen_clock };
        Ok(Self {
            account_id: gs("account_id"),
            write_token: gs("write_token"),
            dek_b64: gs("dek_b64"),
            device_id: gs("device_id"),
            device_name: gs("device_name"),
            username_display: gs("username_display"),
            logical_clock,
            max_seen_clock,
            last_synced_version: v.get("last_synced_version").and_then(|x| x.as_u64()).unwrap_or(0),
            dirty,
            last_sync_at: v.get("last_sync_at").and_then(|x| x.as_i64()).unwrap_or(0),
        })
    }

    fn to_json_string(&self) -> String {
        serde_json::json!({
            "account_id": self.account_id,
            "write_token": self.write_token,
            "dek_b64": self.dek_b64,
            "device_id": self.device_id,
            "device_name": self.device_name,
            "username_display": self.username_display,
            "logical_clock": self.logical_clock,
            "max_seen_clock": self.max_seen_clock,
            "last_synced_version": self.last_synced_version,
            "dirty": self.dirty,
            "last_sync_at": self.last_sync_at,
        })
        .to_string()
    }
}
const SETTING_ACCOUNT_DELETIONS: &str = "account.deletions";
const SETTING_EPG_LAST: &str = "epg_last_import";
const SETTING_DNS_MODE: &str = "dns_mode";
const SETTING_DNS_CUSTOM: &str = "dns_custom";
/// "Continuar assistindo" só lista itens com pelo menos 30 s assistidos.
/// Reimporta o EPG se a última importação tem mais de 12 horas.
const EPG_STALE_SECS: i64 = 12 * 3600;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

type Res<T> = Result<T, FfiError>;
type HistoryUndo = (i64, String, bool, Vec<iptv_store::HistoryProgressRow>);
type RecentLiveUndo = (i64, String, usize, bool, Option<iptv_core::model::Channel>);
type ChannelBindingsMap = Arc<HashMap<String, iptv_store::ChannelBinding>>;
type SourceBindingsCache = Arc<Mutex<HashMap<String, (i64, ChannelBindingsMap)>>>;

/// Mudança de conta à espera da confirmação do servidor: o cofre só a recebe em `account_session_commit`.
enum PendingAccount {
    Created(AccountSessionVault),
    Device { id: String, name: String },
}

/// Núcleo do aplicativo exposto ao Android.
#[derive(uniffi::Object)]
pub struct Engine {
    anonymous: AtomicBool,
    rt: Runtime,
    data_dir: PathBuf,
    active: Arc<Mutex<Option<String>>>,
    dns: iptv_net::DnsHandle,
    epg_bindings: SourceBindingsCache,
        access_revision: AtomicU64,
    access_listener: Mutex<Option<Arc<dyn AccessListener>>>,
    access_gate: Mutex<()>,
    pending_account: Mutex<Option<PendingAccount>>,
    /// Perfil (id + 1) desbloqueado pelo PIN no casco web fino (`unlock`); 0 = nenhum. Trocar de perfil bloqueia de novo.
    web_unlocked: AtomicU64,
    /// Casco web fino: categoria de canais aberta na página (vazia = todos), usada pelo CH+/CH−.
    web_live_context: Mutex<String>,
    /// Revisão do progresso de retomada (muda a cada gravação/limpeza de `progress`).
    progress_revision: AtomicU64,
    /// Revisão das sugestões na tela inicial do casco fino (voto, favorito, bloqueio, fonte, perfil).
    recommendation_revision: AtomicU64,
    /// Casco web fino: índice persistido de repetidos, cursores, irmãs e progresso.
    web_versions: Arc<Mutex<web::versions::VersionCache>>,
    /// Sinaliza trabalho em segundo plano do índice de versões (`> 0` = montando).
    versions_cond: Arc<(Mutex<usize>, Condvar)>,
}

/// Mudança de acesso em andamento no motor. Ao ser criada invalida os tickets em voo; ao ser
/// solta conclui a invalidação, libera `access_gate` e só então avisa o ouvinte, de modo que
/// a parada da reprodução nunca roda sob trava.
struct AccessChange<'a> {
    revision: &'a AtomicU64,
    guard: Option<iptv_runtime::AccessChangeGuard>,
    gate: Option<MutexGuard<'a, ()>>,
    listener: Option<Arc<dyn AccessListener>>,
    changed: bool,
}
impl Drop for AccessChange<'_> {
    fn drop(&mut self) {
        let revision = if self.changed { self.revision.fetch_add(1, Ordering::SeqCst) + 1 } else { self.revision.load(Ordering::SeqCst) };
        drop(self.guard.take());
        drop(self.gate.take());
        if let Some(listener) = &self.listener { listener.after_access_change(revision, self.changed); }
    }
}

fn build_snapshot(rt: &Runtime, active: &Mutex<Option<String>>) -> AppSnapshot {
    let s = rt.snapshot();
    let busy = rt.busy_sources();
    let sources = s
        .sources
        .iter()
        .map(|src| {
            let failure = rt.last_error_details(&src.id);
            SourceInfo {
                id: src.id.clone(),
                name: src.name.clone(),
                kind: src.kind.into(),
                url: src.url.clone(),
                username: src.username.clone(),
                user_agent: src.user_agent.clone(),
                refresh_hours: src.refresh_hours,
                busy: busy.contains(&src.id),
                error: failure.as_ref().map(|(message, _)| message.clone()),
                error_code: failure.map(|(_, code)| code),
            }
        })
        .collect::<Vec<_>>();
    let active_id = lock(active)
        .clone()
        .filter(|id| sources.iter().any(|x| &x.id == id))
        .or_else(|| sources.first().map(|x| x.id.clone()));
    let (notice, notice_source_id) = match &s.notice {
        Some(n) => (
            Some(n.key().to_string()),
            match n {
                iptv_app::state::Notice::FetchFailed { source_id } => Some(source_id.clone()),
                _ => None,
            },
        ),
        None => (None, None),
    };
    let profile_id = s.profile.id.parse().unwrap_or(DEFAULT_PROFILE_ID);
    let child = rt.read(|st| st.child_policy(profile_id).map(|p| p.child).unwrap_or(true));
    AppSnapshot {
        screen: s.screen.into(),
        onboarding_step: s.onboarding.step.into(),
        onboarding_completed: s.settings.onboarding_completed,
        language: s.settings.language.tag().to_string(),
        light_mode: s.settings.light_mode,
        show_logos: s.settings.logos_enabled(),
        show_preview: s.settings.preview_enabled(),
        buffer_ms: s.settings.playback.effective_buffer_ms(),
        audio_passthrough: s.settings.playback.audio_passthrough,
        sw_audio_decoder: s.settings.playback.sw_audio_decoder,
        epg_shift_hours: s.settings.epg_shift_hours,
        sources,
        notice,
        notice_source_id,
        profile_id,
        child,
        active_source_id: active_id,
        page_size: s.settings.effective_page_size() as u32,
    }
}

impl Engine {
    /// Assume `access_gate` (já adquirida pelo chamador) e invalida os tickets em voo.
    fn begin_access_change<'a>(&'a self, restricting: bool, gate: MutexGuard<'a, ()>) -> Res<AccessChange<'a>> {
        let guard = self.rt.begin_access_change();
        let listener = lock(&self.access_listener).clone();
        let mut change = AccessChange { revision: &self.access_revision, guard: Some(guard), gate: Some(gate), listener: None, changed: false };
        if listener.as_ref().is_some_and(|l| !l.before_access_change()) {
            if restricting { return Ok(change); }
            return Err(FfiError::HomeClearFailed);
        }
        change.listener = listener;
        Ok(change)
    }

    /// Valida antes de abrir a mudança de acesso: PIN errado ou o mesmo perfil não invalidam tickets.
    fn select_profile_checked(&self, id: i64, pin: Option<&str>) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let name = self.rt.read(|st| st.profiles())?.into_iter().find(|p| p.id == id)
            .map(|p| p.name).ok_or_else(|| FfiError::NotFound { detail: format!("perfil {id}") })?;
        if !self.rt.precheck_select_profile(id, pin)? {
            // Brecha residual: se o runtime relatar mudança de perfil, abre a mudança de acesso (conservador).
            if self.rt.select_profile(id, name, pin)? {
                let mut access_change = self.begin_access_change(false, access_gate)?;
                access_change.changed = true;
            }
            return Ok(());
        }
        let mut access_change = self.begin_access_change(false, access_gate)?;
        self.rt.select_profile(id, name, pin)?;
        access_change.changed = true;
        Ok(())
    }

    fn require_adult(&self) -> Res<()> {
        if self.rt.read(|st| st.child_policy(self.profile_id()))?.child { return Err(iptv_store::StoreError::Locked.into()); }
        Ok(())
    }

    /// Mesma regra do wasm (`sensitive_allowed`): sem troca de perfil pendente e (perfil adulto ou sessão desbloqueada pelo PIN).
    pub(crate) fn require_sensitive(&self) -> Res<()> {
        if self.rt.pending_profile_id().is_some() {
            return Err(iptv_store::StoreError::Locked.into());
        }
        if self.rt.read(|st| st.child_policy(self.profile_id()))?.child
            && self.web_unlocked.load(Ordering::SeqCst) != self.profile_id() as u64 + 1
        {
            return Err(iptv_store::StoreError::Locked.into());
        }
        Ok(())
    }
    fn category_allowed(st: &iptv_store::Store, profile_id: i64, source: &str, kind: CategoryKind, category: Option<&str>) -> bool {
        st.source_selection().is_ok_and(|p| p.enabled(source)) && st.category_hidden(source, kind, category).is_ok_and(|hidden| !hidden) && st.child_policy(profile_id).is_ok_and(|p| p.allows(source, kind, category, false))
    }

    fn favorite_ref_allowed(st: &Store, profile_id: i64, item: &FavoriteRef) -> bool {
        match item.kind {
            MediaKind::Live => st.channel(&item.source_id, &item.item_id).ok().flatten().is_some_and(|c| Self::category_allowed(st, profile_id, &item.source_id, CategoryKind::Live, c.category_id.as_deref())),
            MediaKind::Movie => st.vod(&item.source_id, &item.item_id).ok().flatten().is_some_and(|v| Self::category_allowed(st, profile_id, &item.source_id, CategoryKind::Vod, v.category_id.as_deref())),
            MediaKind::Series => st.series(&item.source_id, &item.item_id).ok().flatten().is_some_and(|s| Self::category_allowed(st, profile_id, &item.source_id, CategoryKind::Series, s.category_id.as_deref())),
            MediaKind::Episode => false,
        }
    }

    fn playback_allowed(&self, kind: MediaKind, source: &str, item: &str) -> bool {
        let pid = self.profile_id();
        self.rt.read(|st| match kind {
            MediaKind::Live => st.channel(source, item).ok().flatten().is_some_and(|c| Self::category_allowed(st, pid, source, CategoryKind::Live, c.category_id.as_deref())),
            MediaKind::Movie => st.vod(source, item).ok().flatten().is_some_and(|v| Self::category_allowed(st, pid, source, CategoryKind::Vod, v.category_id.as_deref())),
            MediaKind::Episode => st.episode(source, item).ok().flatten().is_some_and(|e| {
                match st.series(source, &e.series_id) {
                    Ok(Some(s)) => Self::category_allowed(st, pid, source, CategoryKind::Series, s.category_id.as_deref()),
                    Ok(None) => st.child_policy(pid).is_ok_and(|p| !p.child),
                    Err(_) => false,
                }
            }),
            MediaKind::Series => false,
        })
    }
    fn profile_id(&self) -> i64 {
        self.rt
            .snapshot()
            .profile
            .id
            .parse()
            .unwrap_or(DEFAULT_PROFILE_ID)
    }

    /// Fonte ativa (a escolhida ou, na falta, a primeira).
    fn active_source(&self) -> Res<String> {
        let snap = self.rt.snapshot();
        let chosen = lock(&self.active).clone();
        let selection = self.rt.read(|st| st.source_selection()).map_err(FfiError::from)?;
        chosen
            .filter(|id| selection.enabled(id) && snap.sources.iter().any(|s| &s.id == id))
            .or_else(|| snap.sources.iter().find(|s| selection.enabled(&s.id)).map(|s| s.id.clone()))
            .ok_or_else(|| FfiError::NotFound {
                detail: "nenhuma fonte cadastrada".into(),
            })
    }

    fn source_of(&self, source_id: &str) -> Option<Source> {
        self.rt
            .snapshot()
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .cloned()
    }

    fn shift_secs(&self, channel_shift_h: Option<f64>) -> i64 {
        let g = self.rt.snapshot().settings.epg_shift_hours;
        ((g + channel_shift_h.unwrap_or(0.0)) * 3600.0).round() as i64
    }

    fn headers(&self, source_id: &str, opts: &StreamOptions) -> Vec<HeaderPair> {
        let src_ua = self
            .source_of(source_id)
            .and_then(|s| s.user_agent)
            .filter(|u| !u.trim().is_empty());
        let mut out = Vec::new();
        if let Some(ua) = opts.user_agent.clone().or(src_ua) {
            out.push(HeaderPair {
                name: "User-Agent".into(),
                value: ua,
            });
        }
        if let Some(r) = &opts.referrer {
            out.push(HeaderPair {
                name: "Referer".into(),
                value: r.clone(),
            });
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn playback(
        &self,
        kind: MediaKind,
        source_id: &str,
        item_id: &str,
        url: &str,
        title: String,
        opts: &StreamOptions,
        resume_secs: i64,
        ticket: u64,
    ) -> Res<PlaybackInfo> {
        let s = self.rt.snapshot();
        Ok(PlaybackInfo {
            access_ticket: ticket,
            url: self.rt.resolve_url(source_id, url)?,
            headers: self.headers(source_id, opts),
            title,
            is_live: kind == MediaKind::Live,
            resume_secs,
            buffer_ms: s.settings.playback.effective_buffer_ms(),
            audio_passthrough: s.settings.playback.audio_passthrough,
            sw_audio_decoder: s.settings.playback.sw_audio_decoder,
            kind,
            source_id: source_id.to_string(),
            item_id: item_id.to_string(),
        })
    }

    fn fav_set(&self, st: &Store, source_id: &str, kind: CategoryKind) -> HashSet<String> {
        st.favorite_keys(self.profile_id(), source_id, kind)
            .map(|v| v.into_iter().collect())
            .unwrap_or_default()
    }

    /// Stages a local playlist beside its final copy and imports it immediately.
    fn import_m3u_file(&self, mut source: Source, mut reader: impl std::io::Read) -> Res<()> {
        use std::fs::File;
        use std::io::{BufReader, copy};

        let dir = self.data_dir.join("lists");
        std::fs::create_dir_all(&dir).map_err(|e| FfiError::Store { detail: e.to_string() })?;
        let path = dir.join(format!("{}.m3u", source.id));
        let incoming = path.with_extension("m3u.new");
        source.url = path.to_string_lossy().into_owned();
        let store_err = |e: std::io::Error| FfiError::Store { detail: e.to_string() };
        let result = (|| -> Res<()> {
            copy(&mut reader, &mut File::create(&incoming).map_err(store_err)?).map_err(store_err)?;
            let staged = BufReader::new(File::open(&incoming).map_err(store_err)?);
            let _ = self.source_restored(&source.id);
            self.rt.import_m3u_reader(&source, staged)?;
            std::fs::rename(&incoming, &path).map_err(store_err)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&incoming);
        }
        result?;
        self.rt.reload_sources()?;
        self.after_source_added();
        self.ensure_versions_bg();
        Ok(())
    }

    fn add_local_m3u(&self, name: String, reader: impl std::io::Read) -> Res<String> {
        let id = iptv_core::m3u::stable_id(&format!("bytes:{name}:{}", unix_now()));
        let source = Source {
            id: id.clone(),
            name: name_or(name, "Lista M3U"),
            kind: SourceKind::M3uFile,
            url: String::new(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        };
        self.import_m3u_file(source, reader)?;
        Ok(id)
    }

    fn register_source(&self, source: Source) -> String {
        let id = source.id.clone();
        // o registro de exclusões é só uma proteção: falhar nele não impede cadastrar a lista
        let _ = self.source_restored(&id);
        self.rt.dispatch(Action::AddSource(source));
        id
    }

    fn invalidate_epg_bindings(&self) {
        lock(&self.epg_bindings).clear();
    }

    fn cached_bindings_for(
        &self,
        st: &Store,
        source_id: &str,
        now: i64,
    ) -> Res<Arc<HashMap<String, iptv_store::ChannelBinding>>> {
        let version = st.data_version()?;
        if let Some((cached_version, hit)) = lock(&self.epg_bindings).get(source_id).cloned() {
            if cached_version == version { return Ok(hit); }
        }
        let resolved = Arc::new(st.resolve_epg_bindings(source_id, now)?);
        // Uma importação concorrente pode ter terminado durante a consulta: não memorize
        // o resultado sob a versão nova se ele foi calculado com a versão anterior.
        if st.data_version()? == version {
            lock(&self.epg_bindings).insert(source_id.to_string(), (version, Arc::clone(&resolved)));
        }
        Ok(resolved)
    }

    fn ensure_legacy_epg_migrated(&self) -> Option<String> {
        let url = self
            .rt
            .read(|st| st.get_setting(SETTING_EPG_URL).ok().flatten())
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())?;
        self.rt
            .write(|st| st.migrate_legacy_epg_url(Some(&url)).ok().flatten())
            .map(|s| s.id)
    }
}

#[uniffi::export]
impl Engine {
    /// Recomenda filmes e séries da biblioteca habilitada para o perfil ativo.
    /// O título em `because` é um dado, não uma frase localizada; o app traduz o rótulo.
    pub fn recommendations(&self, now_secs: i64, limit: u32) -> Res<Vec<RecommendationInfo>> {
        let _profile_guard = self.rt.profile_guard();
        let profile = self.profile_id();
        self.rt.read(|st| {
            let rows = st.recommendations(profile, now_secs, limit as usize)?;
            Ok(rows.into_iter().map(|row| {
                let item = match row.item {
                    iptv_store::RecommendedCatalogItem::Movie(v) => MediaItem::from_vod(v, row.favorite, row.progress_secs),
                    iptv_store::RecommendedCatalogItem::Series(s) => MediaItem::from_series(s, row.favorite),
                };
                RecommendationInfo { item: with_imdb(st, item), score: row.score, because: row.because, category: row.category }
            }).collect())
        })
    }
    /// Extrai o título limpo e os selos de qualidade e idioma de nome e grupo.
    pub fn parse_quality(&self, name: String, group: Option<String>) -> QualityInfo {
        use iptv_core::quality::BadgeKind;
        let info = iptv_core::quality::parse_quality(&name, group.as_deref());
        QualityInfo {
            title: info.title,
            badges: info.badges.into_iter().map(|badge| QualityBadgeInfo {
                label: badge.label.to_owned(),
                kind: match badge.kind {
                    BadgeKind::Res4k => QualityBadgeKind::Res4k,
                    BadgeKind::ResFhd => QualityBadgeKind::ResFhd,
                    BadgeKind::ResHd => QualityBadgeKind::ResHd,
                    BadgeKind::ResSd => QualityBadgeKind::ResSd,
                    BadgeKind::Hdr => QualityBadgeKind::Hdr,
                    BadgeKind::Codec => QualityBadgeKind::Codec,
                    BadgeKind::Lang => QualityBadgeKind::Lang,
                },
            }).collect(),
        }
    }
    /// Incremento do avanço acelerado em milissegundos.
    pub fn seek_step_ms(&self, repetitions: u32) -> u32 {
        iptv_core::playback::seek_step_ms(repetitions)
    }
    /// Indica se a posição atingiu os créditos ou o fim do episódio.
    pub fn next_episode_due(&self, pos_ms: f64, duration_ms: f64, credits_ms: Option<f64>) -> bool { iptv_core::convenience::next_episode_due(pos_ms.max(0.0) as u64, duration_ms.max(0.0) as u64, credits_ms.map(|v| v.max(0.0) as u64)) }
    /// Retorna o fim da abertura quando a posição está dentro dela.
    pub fn intro_skip_target(&self, pos_ms: f64, start_ms: f64, end_ms: f64) -> Option<f64> { iptv_core::convenience::intro_skip_target(pos_ms.max(0.0) as u64, start_ms.max(0.0) as u64, end_ms.max(0.0) as u64).map(|v| v as f64) }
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
    /// Resolve a prioridade entre a ação padrão e a remapeada.
    pub fn resolve_logical_key(&self, base: String, override_key: String) -> String { iptv_core::playback::resolve_logical_key(&base, &override_key).to_owned() }
    /// Valida uma associação sem substituir ações conflitantes ou Voltar.
    pub fn allow_key_remap(&self, valid_code: bool, back_code: bool, existing: String, action: String) -> bool { iptv_core::playback::allow_key_remap(valid_code, back_code, &existing, &action) }
    /// Identifica o perfil lógico a partir do ambiente e do agente do navegador.
    pub fn key_profile(&self, ua: String, tizen: bool, webos: bool) -> String { iptv_core::playback::key_profile(&ua, tizen, webos).to_owned() }
    /// Adiciona uma fala a uma fila JSON limitada e deduplicada.
    pub fn subtitle_add(&self, queue: String, cue: String) -> Res<String> {
        let mut q = serde_json::from_str(&queue).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let c = serde_json::from_str(&cue).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        iptv_core::playback::subtitle_add(&mut q, c);
        serde_json::to_string(&q).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }
    /// Consulta as falas visíveis de uma fila JSON com atraso.
    pub fn subtitle_text(&self, queue: String, position: f64, delay: f64) -> Res<String> {
        let q: Vec<iptv_core::playback::SubtitleCue> = serde_json::from_str(&queue).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        Ok(iptv_core::playback::subtitle_text(&q, position, delay))
    }
    /// Calcula o atraso efetivo conforme a capacidade do player.
    pub fn subtitle_delay(&self, delay: f64, avplay: bool) -> f64 { iptv_core::playback::subtitle_delay(delay, avplay) }
    #[allow(clippy::too_many_arguments)]
    /// Escolhe o formato alternativo ao falhar um canal ao vivo.
    pub fn alternate_live_format(&self, live: bool, current: String, tried: bool, has_open: bool, played: bool, error: String, online: bool) -> String { iptv_core::retry::alternate_live_format(live, &current, tried, has_open, played, &error, online).to_owned() }
    /// Atualiza exceções de formato por canal mantendo as 500 mais recentes.
    pub fn remember_live_format(&self, formats: String, id: String, format: String, account: String) -> Res<String> {
        let list = serde_json::from_str(&formats).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        serde_json::to_string(&iptv_core::retry::remember_live_format(list, &id, &format, &account)).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }
    /// Classifica evidências de erro em um código lógico de reprodução.
    pub fn player_error_kind(&self, message: String, played: bool) -> String { iptv_core::retry::player_error_kind(&message, played).to_owned() }
    /// Diagnóstico humano baseado apenas nas evidências observadas no player.
    pub fn playback_diagnostic(&self, message: String, online: bool, played: bool, http_status: Option<u32>) -> String {
        let evidence = iptv_core::diagnostics::DiagnosticEvidence {
            offline: !online, has_played: played, message,
            http_status: http_status.and_then(|v| u16::try_from(v).ok()), ..Default::default()
        };
        iptv_core::diagnostics::diagnostic_key(&evidence).to_owned()
    }
    /// Indica se o código de erro permite reconexão automática.
    pub fn retryable_player_error(&self, kind: String) -> bool { iptv_core::retry::retryable_player_error(&kind) }
    /// Classe da falha para a política de novas tentativas: rede, recusa ou definitiva.
    pub fn playback_error_class(&self, kind: String, cause: String) -> String { iptv_core::retry::playback_error_class(&kind, &cause).to_owned() }
    /// Espera antes da próxima tentativa automática, ou nenhuma para desistir.
    pub fn playback_recovery_delay(&self, class: String, played: bool, attempt: u32, elapsed_ms: f64) -> Option<u32> { iptv_core::retry::playback_recovery_delay(&class, played, attempt, elapsed_ms) }
    /// Conta as conexões além da sessão atual quando ela está incluída.
    pub fn other_connections(&self, active: f64, includes_self: bool) -> f64 { iptv_core::retry::other_connections(active, includes_self) }
    /// Indica se a medição de conexões tem até cinco minutos.
    pub fn fresh_connection_info(&self, checked_at: f64, now: f64) -> bool { iptv_core::retry::fresh_connection_info(checked_at, now) }
    /// Decide se uma medição justifica aviso de limite de conexões.
    pub fn connection_warning(&self, shown: bool, max: f64, active: f64, checked_at: f64, now: f64) -> bool { iptv_core::retry::connection_warning(shown, max, active, checked_at, now) }
    /// Retorna o atraso da tentativa de reprodução, ou nenhum se esgotada.
    pub fn playback_retry_delay(&self, attempt: u32) -> Option<u32> { iptv_core::retry::playback_retry_delay(attempt as usize) }
    /// Retorna o número máximo de tentativas automáticas de reprodução.
    pub fn playback_retry_count(&self) -> u32 { iptv_core::retry::playback_retry_count() }
    /// Calcula o plano de atualização manual de notas em JSON. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_user_plan(&self, redo: bool, queue: u32, known: u32) -> Res<String> { serde_json::to_string(&iptv_core::playback::ratings_user_plan(redo, queue, known)).map_err(|e| FfiError::Invalid { detail: e.to_string() }) }
    /// Indica se o plano de notas não tem ações. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_plan_is_empty(&self, redo: bool, full: bool, ratings: bool) -> bool { iptv_core::playback::ratings_plan_is_empty(redo, full, ratings) }
    /// Estima em megabytes o download de um plano de notas. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_estimated_mb(&self, full: bool, ratings: bool) -> u32 { iptv_core::playback::ratings_estimated_mb(full, ratings) }
    #[allow(clippy::too_many_arguments)]
    /// Calcula o plano automático de notas em JSON. Política web; o runtime Android não a usa automaticamente.
    pub fn ratings_auto_plan(&self, auto: bool, updated: f64, checked: f64, full_at: f64, queue: u32, known: u32, now: f64) -> Res<String> { serde_json::to_string(&iptv_core::playback::ratings_auto_plan(auto, updated, checked, full_at, queue, known, now)).map_err(|e| FfiError::Invalid { detail: e.to_string() }) }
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
    pub fn tmdb_rate_step(&self, rate: f64, tokens: f64, last: f64, now: f64) -> Res<String> {
        let step = iptv_core::playback::tmdb_rate_step(rate, tokens, last, now).map_err(|e| FfiError::Invalid { detail: e.to_owned() })?;
        serde_json::to_string(&step).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }

    /// Classifica as dimensões reais do vídeo em um selo de resolução.
    pub fn video_resolution(&self, width: f64, height: f64) -> String { iptv_core::playback::video_resolution(width, height).to_owned() }
    /// Normaliza o nome do codec informado pelo player.
    pub fn video_codec(&self, codec: String) -> String { iptv_core::playback::video_codec(&codec).to_owned() }
    /// Identifica HDR nos campos de metadados do decodificador.
    pub fn video_hdr(&self, info: String) -> bool { serde_json::from_str(&info).is_ok_and(|v| iptv_core::playback::video_hdr(&v)) }
    /// Calcula retângulo e métodos lógicos para o aspecto do vídeo.
    pub fn video_layout(&self, rect: String, mode: String, width: f64, height: f64, sar: Option<f64>, automatic: bool) -> Res<String> {
        let rect = serde_json::from_str(&rect).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        serde_json::to_string(&iptv_core::playback::video_layout(rect, &mode, width, height, sar, automatic)).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }

    /// Abre o núcleo. `data_dir` é um diretório privado do app (banco e listas importadas).
    #[uniffi::constructor]
    pub fn new(
        data_dir: String,
        secrets: Arc<dyn SecretStore>,
        user_agent: String,
    ) -> Res<Arc<Self>> {
        let dir = PathBuf::from(data_dir);
        std::fs::create_dir_all(&dir).map_err(|e| FfiError::Store {
            detail: e.to_string(),
        })?;
        let cfg = NetConfig {
            user_agent,
            ..NetConfig::default()
        };
        let dns = cfg.dns.clone();
        iptv_net::set_log_hook(net_diagnostic_log);
        let rt = Runtime::open(
            &Runtime::db_path_in(&dir),
            Arc::new(VaultAdapter(secrets)),
            cfg,
        )?;
        let active = rt.read(|st| st.get_setting(SETTING_ACTIVE_SOURCE).ok().flatten());
        // DNS escolhido pelo usuário, restaurado antes de qualquer download
        let (mode, custom) = rt.read(|st| {
            (
                st.get_setting(SETTING_DNS_MODE).ok().flatten(),
                st.get_setting(SETTING_DNS_CUSTOM).ok().flatten(),
            )
        });
        dns.set_mode(DnsMode::from_settings(
            mode.as_deref().unwrap_or(""),
            custom.as_deref().unwrap_or(""),
        ));
        // Migra URL legada de EPG (Android) para fonte estruturada sem perder configuração
        let legacy_epg = rt.read(|st| st.get_setting(SETTING_EPG_URL).ok().flatten());
        if let Some(u) = legacy_epg.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let _ = rt.write(|st| st.migrate_legacy_epg_url(Some(u)));
        }
        let engine = Arc::new(Self {
            anonymous: AtomicBool::new(false),
            rt,
            data_dir: dir,
            active: Arc::new(Mutex::new(active)),
            dns,
            epg_bindings: Arc::new(Mutex::new(HashMap::new())),
            access_listener: Mutex::new(None),
            access_revision: AtomicU64::new(0),
            access_gate: Mutex::new(()),
            pending_account: Mutex::new(None),
            web_unlocked: AtomicU64::new(0),
            web_live_context: Mutex::default(),
            progress_revision: AtomicU64::new(0),
            recommendation_revision: AtomicU64::new(0),
            web_versions: Arc::default(),
            versions_cond: Arc::new((Mutex::new(0), Condvar::new())),
        });
        engine.ensure_versions_bg();
        Ok(engine)
    }

    // ------------------------------------------------------------ estado e eventos
    /// Estado temporário da sessão; uma nova instância sempre começa desligada.
    pub fn set_anonymous(&self, enabled: bool) {
        if enabled {
            self.anonymous.store(true, Ordering::SeqCst);
            self.rt.set_anonymous(true);
            self.rt.write(|_| ());
        } else {
            self.rt.set_anonymous(false);
            self.anonymous.store(false, Ordering::SeqCst);
        }
    }
    pub fn anonymous(&self) -> bool { self.anonymous.load(Ordering::SeqCst) }
    /// Revisão das regras de acesso alteradas por esta instância do núcleo.
    pub fn access_revision(&self) -> u64 { self.access_revision.load(Ordering::SeqCst) }

    pub fn set_access_listener(&self, listener: Option<Arc<dyn AccessListener>>) {
        *lock(&self.access_listener) = listener;
    }


    /// Define (ou remove) o ouvinte de estado/eventos. Passe `None` ao encerrar o app para
    /// liberar as referências cruzadas.
    pub fn set_listener(&self, listener: Option<Arc<dyn StateListener>>) {
        let Some(l) = listener else {
            self.rt.set_listener(None);
            return;
        };
        let rt = self.rt.clone();
        let active = Arc::clone(&self.active);
        let epg_bindings = Arc::clone(&self.epg_bindings);
        self.rt.set_listener(Some(Arc::new(move |ev| match ev {
            RuntimeEvent::StateChanged => l.on_state(build_snapshot(&rt, &active)),
            RuntimeEvent::SourceRefreshStarted { source_id } => {
                l.on_event(EngineEvent::SourceRefreshStarted { source_id });
                l.on_state(build_snapshot(&rt, &active));
            }
            RuntimeEvent::SourceRefreshed {
                source_id,
                channels,
                vod,
                series,
            } => {
                lock(&epg_bindings).remove(&source_id);
                l.on_event(EngineEvent::SourceRefreshed {
                    source_id,
                    channels,
                    movies: vod,
                    series,
                });
                l.on_state(build_snapshot(&rt, &active));
            }
            RuntimeEvent::SourceRefreshFailed { source_id, message, code } => {
                l.on_event(EngineEvent::SourceRefreshFailed { source_id, message, code });
                l.on_state(build_snapshot(&rt, &active));
            }
            RuntimeEvent::SourceRefreshEnded { source_id } => {
                l.on_event(EngineEvent::SourceRefreshEnded { source_id });
                l.on_state(build_snapshot(&rt, &active));
            }
            RuntimeEvent::EpgImported { programmes } => {
                lock(&epg_bindings).clear();
                l.on_event(EngineEvent::EpgImported { programmes });
            }
            RuntimeEvent::EpgFailed { message } => l.on_event(EngineEvent::EpgFailed { message }),
            RuntimeEvent::ImdbChanged => l.on_event(EngineEvent::ImdbChanged),
            RuntimeEvent::TmdbChanged => l.on_event(EngineEvent::TmdbChanged),
            _ => {}
        })));
    }

    pub fn snapshot(&self) -> AppSnapshot {
        build_snapshot(&self.rt, &self.active)
    }

    /// Intenção do usuário que passa pelo reduzidor puro.
    pub fn dispatch(&self, action: UiAction) {
        let a = match action {
            UiAction::Navigate { screen } => Action::Navigate(screen.into()),
            UiAction::OnboardingNext => Action::OnboardingNext,
            UiAction::OnboardingBack => Action::OnboardingBack,
            UiAction::OnboardingSkip => Action::OnboardingSkip,
            UiAction::RefreshSource { source_id } => Action::RefreshSource(source_id),
            UiAction::RemoveSource { source_id } => Action::RemoveSource(source_id),
            UiAction::SetLightMode { on } => Action::SetLightMode(on),
            UiAction::SetLanguage { tag } => match Lang::parse(&tag) {
                Some(l) => Action::SetLanguage(l),
                None => return,
            },
            UiAction::KeyCode { code } => Action::KeyCode(code),
            UiAction::Tick { now_ms } => Action::Tick { now_ms },
        };
        self.rt.dispatch(a);
    }

    /// Texto da interface no idioma atual (chaves do catálogo do núcleo).
    pub fn text(&self, key: String) -> String {
        i18n::t(self.rt.snapshot().settings.language, &key).to_string()
    }

    /// Idioma sugerido para uma etiqueta do sistema (`pt-BR`, `en-US`, ...).
    pub fn suggested_language(&self, system_tag: String) -> String {
        iptv_app::onboarding::suggested_language(&system_tag)
            .tag()
            .to_string()
    }

    // ---------------------------------------------------------------------- teclas

    pub fn map_key(&self, code: u32) -> Option<KeyAction> {
        self.rt
            .snapshot()
            .settings
            .keys
            .resolve(code)
            .map(Into::into)
    }

    pub fn remap_key(&self, code: u32, key: KeyAction) {
        self.rt.dispatch(Action::RemapKey {
            code,
            key: key.into(),
        });
    }

    pub fn reset_keys(&self) {
        self.rt.dispatch(Action::ResetKeys);
    }

    // ---------------------------------------------------------------------- fontes

    /// Fonte M3U por URL. Devolve o id; a atualização roda em segundo plano.
    pub fn add_source_m3u(
        &self,
        name: String,
        url: String,
        user_agent: Option<String>,
        refresh_hours: Option<u32>,
    ) -> Res<String> {
        self.require_adult()?;
        let url = url.trim().to_string();
        if !url::is_http(&url) {
            return Err(FfiError::Invalid {
                detail: "informe uma URL http(s)".into(),
            });
        }
        Ok(self.register_source(Source {
            id: iptv_core::m3u::stable_id(&url),
            name: name_or(name, &url),
            kind: SourceKind::M3uUrl,
            url,
            username: None,
            secret_ref: None,
            user_agent: user_agent.filter(|u| !u.trim().is_empty()),
            refresh_hours,
        }))
    }

    /// Fonte M3U a partir de bytes (arquivo escolhido pelo usuário). Importa na hora.
    pub fn add_source_m3u_bytes(&self, name: String, bytes: Vec<u8>) -> Res<String> {
        self.require_adult()?;
        self.add_local_m3u(name, bytes.as_slice())
    }

    /// Imports an app-staged playlist through the native streaming parser.
    pub fn add_source_m3u_path(&self, name: String, path: String) -> Res<String> {
        self.require_sensitive()?;
        self.require_adult()?;
        let file = std::fs::File::open(path).map_err(|e| FfiError::Store { detail: e.to_string() })?;
        self.add_local_m3u(name, file)
    }

    /// Fonte Xtream: a senha vai direto para o cofre (nunca para o banco).
    pub fn add_source_xtream(
        &self,
        name: String,
        base_url: String,
        username: String,
        password: String,
        user_agent: Option<String>,
        refresh_hours: Option<u32>,
    ) -> Res<String> {
        self.require_adult()?;
        let base = base_url.trim().trim_end_matches('/').to_string();
        if !url::is_http(&base) || username.trim().is_empty() {
            return Err(FfiError::Invalid {
                detail: "informe a URL http(s) do servidor e o usuário".into(),
            });
        }
        let id = iptv_core::m3u::stable_id(&format!("{base}|{}", username.trim()));
        let key = secret_key_for_source(&id);
        self.rt
            .secrets()
            .set(&key, &password)
            .map_err(|e| FfiError::Store {
                detail: e.to_string(),
            })?;
        Ok(self.register_source(Source {
            id,
            name: name_or(name, &base),
            kind: SourceKind::Xtream,
            url: base,
            username: Some(username.trim().to_string()),
            secret_ref: Some(key),
            user_agent: user_agent.filter(|u| !u.trim().is_empty()),
            refresh_hours,
        }))
    }

    /// Altera nome/URL/usuário/UA/intervalo de uma fonte e a atualiza. `password` só é
    /// regravada no cofre se vier preenchida.
    #[allow(clippy::too_many_arguments)]
    pub fn update_source(
        &self,
        source_id: String,
        name: String,
        url: String,
        username: Option<String>,
        password: Option<String>,
        user_agent: Option<String>,
        refresh_hours: Option<u32>,
    ) -> Res<()> {
        self.require_adult()?;
        let mut src = self
            .source_of(&source_id)
            .ok_or_else(|| FfiError::NotFound {
                detail: format!("fonte {source_id}"),
            })?;
        src.name = name_or(name, &src.url);
        src.url = url.trim().trim_end_matches('/').to_string();
        if matches!(src.kind, SourceKind::M3uUrl | SourceKind::Xtream) && !url::is_http(&src.url) {
            return Err(FfiError::Invalid { detail: "informe uma URL http(s)".into() });
        }
        if src.kind == SourceKind::Xtream {
            if username.as_deref().is_some_and(|u| u.trim().is_empty()) {
                return Err(FfiError::Invalid { detail: "informe o usuário".into() });
            }
            src.username = username.map(|u| u.trim().to_string());
            if let Some(p) = password.filter(|p| !p.is_empty()) {
                let key = src
                    .secret_ref
                    .clone()
                    .unwrap_or_else(|| secret_key_for_source(&src.id));
                self.rt
                    .secrets()
                    .set(&key, &p)
                    .map_err(|e| FfiError::Store {
                        detail: e.to_string(),
                    })?;
                src.secret_ref = Some(key);
            }
        }
        src.user_agent = user_agent.filter(|u| !u.trim().is_empty());
        src.refresh_hours = refresh_hours;
        self.rt.dispatch(Action::AddSource(src));
        Ok(())
    }

    pub fn remove_source(&self, source_id: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        self.require_adult()?;
        let mut access_change = self.begin_access_change(true, access_gate)?;
        self.record_source_deletion(&source_id)?;
        self.forget_web_source(&source_id);
        self.rt.dispatch(Action::RemoveSource(source_id));
        access_change.changed = true;
        Ok(())
    }

    pub fn refresh_source(&self, source_id: String) {
        self.rt.dispatch(Action::RefreshSource(source_id));
    }

    pub fn refresh_all_sources(&self) {
        for s in self.rt.snapshot().sources.clone() {
            self.rt.dispatch(Action::RefreshSource(s.id));
        }
    }

    pub fn cancel_refresh(&self, source_id: String) {
        self.rt.cancel(&format!("fetch:{source_id}"));
    }

    pub fn source_stats(&self, source_id: String) -> Res<SourceStats> {
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let opts = PageOpts::default();
            Ok(SourceStats {
                channels: st.count_items_for_profile(Some(pid), CategoryKind::Live, &source_id, None, opts)? as u32,
                movies: st.count_items_for_profile(Some(pid), CategoryKind::Vod, &source_id, None, opts)? as u32,
                series: st.count_items_for_profile(Some(pid), CategoryKind::Series, &source_id, None, opts)? as u32,
                last_refresh: st.last_refresh(&source_id)?,
            })
        })
    }

    /// Fonte usada pelas consultas de catálogo.
    pub fn set_active_source(&self, source_id: String) {
        *lock(&self.active) = Some(source_id.clone());
        self.rt
            .write(|st| st.set_setting(SETTING_ACTIVE_SOURCE, &source_id).ok());
    }

    pub fn source_enabled(&self, source_id: String) -> Res<bool> {
        Ok(self.rt.read(|st| st.source_selection())?.enabled(&source_id))
    }

    pub fn set_source_enabled(&self, source_id: String, enabled: bool) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(!enabled, access_gate)?;
        let _guard = self.rt.profile_guard();
        let result = self.rt.write(|st| {
            if st.child_policy(self.profile_id())?.child { return Err(iptv_store::StoreError::Locked); }
            if !st.sources()?.iter().any(|s| s.id == source_id) { return Err(iptv_store::StoreError::NotFound(source_id.clone())); }
            let mut selection = st.source_selection()?;
            selection.set(&source_id, enabled);
            st.save_source_selection(&selection)
        }).map_err(FfiError::from);
        drop(_guard);
        if result.is_ok() {
            access_change.changed = true;
            self.forget_web_caches();
        }
        result
    }

    pub fn use_only_source(&self, source_id: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(false, access_gate)?;
        let _guard = self.rt.profile_guard();
        let result = self.rt.write(|st| {
            if st.child_policy(self.profile_id())?.child { return Err(iptv_store::StoreError::Locked); }
            let ids: Vec<String> = st.sources()?.into_iter().map(|s| s.id).collect();
            let mut selection = st.source_selection()?;
            if !selection.only(&ids, &source_id) { return Err(iptv_store::StoreError::NotFound(source_id.clone())); }
            st.save_source_selection(&selection)
        }).map_err(FfiError::from);
        drop(_guard);
        if result.is_ok() {
            access_change.changed = true;
            self.forget_web_caches();
        }
        result
    }

    pub fn enable_all_sources(&self) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(false, access_gate)?;
        let _guard = self.rt.profile_guard();
        let result = self.rt.write(|st| {
            if st.child_policy(self.profile_id())?.child { return Err(iptv_store::StoreError::Locked); }
            let mut selection = st.source_selection()?;
            selection.all();
            st.save_source_selection(&selection)
        }).map_err(FfiError::from);
        drop(_guard);
        if result.is_ok() {
            access_change.changed = true;
            self.forget_web_caches();
        }
        result
    }

    /// Lista versões visíveis com mesmo título, tipo e ano conhecido (consulta indexada pelo FTS, sem varrer o catálogo).
    pub fn versions(&self, item: FavoriteRef) -> Res<Vec<MediaItem>> {
        self.versions_ex(item, false)
    }

    pub(crate) fn versions_ex(&self, item: FavoriteRef, allow_locked: bool) -> Res<Vec<MediaItem>> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let key = match item.kind {
                MediaKind::Live => st.channel(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Live, &v.name, None)),
                MediaKind::Movie => st.vod(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Vod, &v.title, v.year)),
                MediaKind::Series => st.series(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Series, &v.title, None)),
                MediaKind::Episode => None,
            };
            if !Self::favorite_ref_allowed(st, pid, &item) { return Err(iptv_store::StoreError::Locked); }
            let Some(key) = key else { return Ok(Vec::new()); };
            let mut result = Vec::new();
            let selection = st.source_selection()?;
            // frase do índice de busca; sem índice pronto ou com título vazio após o fold, varre como antes
            let indexed = st.title_index_ready()? && key.1.chars().any(char::is_alphanumeric);
            for source in st.sources()? {
                if !selection.enabled(&source.id) { continue; }
                let mut offset = 0;
                loop {
                    // (linhas lidas, versões que passam na chave exata e no filtro de categoria)
                    let (read, values): (usize, Vec<MediaItem>) = match item.kind {
                        MediaKind::Live => {
                            let rows = if indexed { st.channels_matching_title_ex(&source.id, &key.1, VERSION_PAGE, offset, allow_locked)? } else { st.channels_page_for_profile_ex(pid, &source.id, None, offset, VERSION_PAGE, allow_locked)? };
                            (rows.len(), rows.into_iter().filter(|v| iptv_core::versions::title_key(CategoryKind::Live, &v.name, None).as_ref() == Some(&key)).filter(|v| Self::category_allowed(st, pid, &source.id, CategoryKind::Live, v.category_id.as_deref())).map(|v| MediaItem::from_channel(v, false)).collect())
                        }
                        MediaKind::Movie => {
                            let rows = if indexed { st.vod_matching_title_ex(&source.id, &key.1, VERSION_PAGE, offset, allow_locked)? } else { st.vod_page_for_profile(pid, &source.id, None, offset, VERSION_PAGE, PageOpts::default(), allow_locked)? };
                            (rows.len(), rows.into_iter().filter(|v| iptv_core::versions::title_key(CategoryKind::Vod, &v.title, v.year).as_ref() == Some(&key)).filter(|v| Self::category_allowed(st, pid, &source.id, CategoryKind::Vod, v.category_id.as_deref())).map(|v| MediaItem::from_vod(v, false, 0)).collect())
                        }
                        MediaKind::Series => {
                            let rows = if indexed { st.series_matching_title_ex(&source.id, &key.1, VERSION_PAGE, offset, allow_locked)? } else { st.series_page_for_profile(pid, &source.id, None, offset, VERSION_PAGE, PageOpts::default(), allow_locked)? };
                            (rows.len(), rows.into_iter().filter(|v| iptv_core::versions::title_key(CategoryKind::Series, &v.title, None).as_ref() == Some(&key)).filter(|v| Self::category_allowed(st, pid, &source.id, CategoryKind::Series, v.category_id.as_deref())).map(|v| MediaItem::from_series(v, false)).collect())
                        }
                        MediaKind::Episode => (0, Vec::new()),
                    };
                    result.extend(values);
                    // o índice pagina até a página não encher; a varredura, até o fim do catálogo
                    if read < VERSION_PAGE { break; }
                    offset += VERSION_PAGE;
                }
            }
            Ok(result)
        }).map_err(Into::into)
    }

    pub fn choose_version(&self, item: FavoriteRef) -> Res<()> {
        let available = self.versions(item.clone())?;
        if !available.iter().any(|v| v.source_id == item.source_id && v.id == item.item_id) { return Err(iptv_store::StoreError::Locked.into()); }
        let pid = self.profile_id();
        self.rt.write(|st| {
            let identity = match item.kind {
                MediaKind::Live => st.channel(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Live, &v.name, None)),
                MediaKind::Movie => st.vod(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Vod, &v.title, v.year)),
                MediaKind::Series => st.series(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Series, &v.title, None)),
                MediaKind::Episode => None,
            }.ok_or_else(|| iptv_store::StoreError::Invalid("título sem ano".into()))?;
            let key = format!("version_choice:{pid}:{}", serde_json::to_string(&identity)?);
            st.set_setting(&key, &serde_json::to_string(&(item.source_id, item.item_id))?)
        }).map_err(Into::into)
    }

    pub fn preferred_version(&self, item: FavoriteRef) -> Res<Option<MediaItem>> {
        let available = self.versions(item.clone())?;
        if available.is_empty() { return Ok(None); }
        let pid = self.profile_id();
        self.rt.read(|st| {
            let identity = match item.kind {
                MediaKind::Live => st.channel(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Live, &v.name, None)),
                MediaKind::Movie => st.vod(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Vod, &v.title, v.year)),
                MediaKind::Series => st.series(&item.source_id, &item.item_id)?.and_then(|v| iptv_core::versions::title_key(CategoryKind::Series, &v.title, None)),
                MediaKind::Episode => None,
            };
            let Some(identity) = identity else { return Ok::<Option<MediaItem>, iptv_store::StoreError>(None); };
            let key = format!("version_choice:{pid}:{}", serde_json::to_string(&identity)?);
            let Some(value) = st.get_setting(&key)? else { return Ok(None); };
            let (source, id): (String, String) = serde_json::from_str(&value)?;
            Ok(available.into_iter().find(|v| v.source_id == source && v.id == id))
        }).map_err(Into::into)
    }

    // -------------------------------------------------------------------- catálogo

    pub fn categories(&self, kind: MediaKind) -> Res<Vec<CategoryInfo>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let list = self
            .rt
            .read(|st| st.categories(&src, kind.store_kind(), false).map(|cats| cats.into_iter().filter(|c| Self::category_allowed(st, self.profile_id(), &src, kind.store_kind(), Some(&c.id))).collect::<Vec<_>>()))?;
        Ok(list
            .into_iter()
            .map(|c| CategoryInfo {
                id: c.id,
                name: c.name,
                locked: c.locked,
                hidden: c.hidden,
            })
            .collect())
    }

    pub fn hide_category(&self, kind: MediaKind, category_id: String, hidden: bool) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(hidden, access_gate)?;
        let ck = kind.store_kind();
        let result = self.rt.write(|st| {
            let mut updated = 0usize;
            for src in st.sources()? {
                match st.hide_category(&src.id, ck, &category_id, hidden) {
                    Ok(()) => updated += 1,
                    Err(iptv_store::StoreError::NotFound(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            if updated == 0 {
                return Err(iptv_store::StoreError::NotFound(format!("categoria {category_id}")));
            }
            Ok(())
        });
        if result.is_ok() {
            access_change.changed = true;
            self.forget_web_caches();
        }
        result.map_err(Into::into)
    }

    pub fn categories_for_source(&self, source_id: String, kind: MediaKind, include_hidden: bool) -> Res<Vec<CategoryInfo>> {
        let _guard = self.rt.profile_guard();
        self.rt.read(|st| st.categories(&source_id, kind.store_kind(), include_hidden).map(|cats| cats.into_iter()
            .filter(|c| st.child_policy(self.profile_id()).is_ok_and(|p| p.allows(&source_id, kind.store_kind(), Some(&c.id), false)))
            .map(|c| CategoryInfo { id: c.id, name: c.name, locked: c.locked, hidden: c.hidden }).collect())).map_err(Into::into)
    }

    pub fn hide_categories(&self, source_id: String, kind: MediaKind, ids: Vec<String>, hidden: bool) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(hidden, access_gate)?;
        let _guard = self.rt.profile_guard();
        let result = self.rt.write(|st| {
            if st.child_policy(self.profile_id())?.child { return Err(iptv_store::StoreError::Locked); }
            st.hide_categories(&source_id, kind.store_kind(), &ids, hidden)
        }).map_err(FfiError::from);
        drop(_guard);
        if result.is_ok() {
            access_change.changed = true;
            self.forget_web_caches();
        }
        result
    }

    pub fn reorder_categories(&self, source_id: String, kind: MediaKind, ids: Vec<String>, movement: String) -> Res<()> {
        let movement = match movement.as_str() {
            "up" => iptv_core::categories::CategoryMove::Up,
            "down" => iptv_core::categories::CategoryMove::Down,
            "top" => iptv_core::categories::CategoryMove::Top,
            _ => return Err(iptv_store::StoreError::NotFound("movimento inválido".into()).into()),
        };
        let _guard = self.rt.profile_guard();
        self.rt.write(|st| {
            if st.child_policy(self.profile_id())?.child { return Err(iptv_store::StoreError::Locked); }
            st.reorder_categories(&source_id, kind.store_kind(), &ids, movement)
        }).map_err(Into::into)
    }

    pub fn rename_category(
        &self,
        kind: MediaKind,
        category_id: String,
        name: Option<String>,
    ) -> Res<()> {
        let src = self.active_source()?;
        Ok(self.rt.write(|st| {
            st.rename_category(&src, kind.store_kind(), &category_id, name.as_deref())
        })?)
    }

    /// Uma página de itens da fonte ativa (`category = None` = todos), depois do cursor
    /// `cursor` (`None` = primeira página; use `next_cursor` da página anterior).
    pub fn items_page(
        &self,
        kind: MediaKind,
        category: Option<String>,
        cursor: Option<String>,
        limit: u32,
    ) -> Res<ItemsPage> {
        self.items_page_sorted(kind, category, cursor, limit, ItemSort::Default, 0)
    }

    /// Como `items_page`, com ordem por nota do IMDb e nota mínima (x10; 0 = sem filtro).
    /// Só filmes e séries têm nota; para canais a ordem e o filtro são ignorados. O cursor
    /// vale só para a mesma ordem em que foi gerado.
    pub fn items_page_sorted(
        &self,
        kind: MediaKind,
        category: Option<String>,
        cursor: Option<String>,
        limit: u32,
        sort: ItemSort,
        min_rating10: u32,
    ) -> Res<ItemsPage> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let pid = self.profile_id();
        let opts = PageOpts {
            by_rating: sort == ItemSort::Rating,
            min_rating10: min_rating10.min(100) as u16,
        };
        let lim = (limit as usize).min(500);
        let cat = category.as_deref();
        let after = cursor.as_deref();
        self.rt.read(|st| match kind {
            MediaKind::Live => {
                let favs = self.fav_set(st, &src, CategoryKind::Live);
                let page = st.channels_page_after_for_profile(pid, &src, cat, after, lim)?;
                let items = page
                    .items
                    .into_iter()
                    .map(|c| {
                        let f = favs.contains(&c.id);
                        MediaItem::from_channel(c, f)
                    })
                    .collect();
                Ok(ItemsPage {
                    items,
                    total: st.count_items_for_profile(Some(pid), CategoryKind::Live, &src, cat, PageOpts::default())? as u32,
                    next_cursor: page.next,
                })
            }
            MediaKind::Movie => {
                let favs = self.fav_set(st, &src, CategoryKind::Vod);
                let page = st.vod_page_after_for_profile(pid, &src, cat, after, lim, opts)?;
                let items = page
                    .items
                    .into_iter()
                    .map(|v| {
                        let f = favs.contains(&v.id);
                        with_imdb(st, MediaItem::from_vod(v, f, 0))
                    })
                    .collect();
                Ok(ItemsPage {
                    items,
                    total: st.count_items_for_profile(Some(pid), CategoryKind::Vod, &src, cat, opts)? as u32,
                    next_cursor: page.next,
                })
            }
            MediaKind::Series => {
                let favs = self.fav_set(st, &src, CategoryKind::Series);
                let page = st.series_page_after_for_profile(pid, &src, cat, after, lim, opts)?;
                let items = page
                    .items
                    .into_iter()
                    .map(|s| {
                        let f = favs.contains(&s.id);
                        with_imdb(st, MediaItem::from_series(s, f))
                    })
                    .collect();
                Ok(ItemsPage {
                    items,
                    total: st.count_items_for_profile(Some(pid), CategoryKind::Series, &src, cat, opts)? as u32,
                    next_cursor: page.next,
                })
            }
            MediaKind::Episode => Err(FfiError::Invalid {
                detail: "episódios são listados por série".into(),
            }),
        })
    }

    /// Página de canais de uma categoria bloqueada, mediante o PIN.
    pub fn live_page_unlocked(
        &self,
        category: String,
        offset: u32,
        limit: u32,
        pin: String,
    ) -> Res<ItemsPage> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        if self.rt.read(|st| st.child_policy(self.profile_id()))?.child {
            return Err(iptv_store::StoreError::Locked.into());
        }
        self.rt.read(|st| {
            let favs = self.fav_set(st, &src, CategoryKind::Live);
            let items: Vec<MediaItem> = st
                .channels_page_unlocked(
                    &src,
                    Some(&category),
                    offset as usize,
                    limit as usize,
                    &pin,
                )?
                .into_iter()
                .map(|c| {
                    let f = favs.contains(&c.id);
                    MediaItem::from_channel(c, f)
                })
                .collect();
            let total = items.len() as u32;
            Ok(ItemsPage {
                items,
                total,
                next_cursor: None,
            })
        })
    }

    /// Busca por nome (sem acentos/caixa) em canais, filmes e séries da fonte ativa.
    pub fn search(&self, query: String, limit: u32) -> Res<SearchResults> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let lim = (limit as usize).clamp(1, 200);
        self.rt.read(|st| {
            let cf = self.fav_set(st, &src, CategoryKind::Live);
            let vf = self.fav_set(st, &src, CategoryKind::Vod);
            let sf = self.fav_set(st, &src, CategoryKind::Series);
            Ok(SearchResults {
                channels: st
                    .search_channels_for_profile(self.profile_id(), &src, None, &query, lim)?
                    .into_iter()
                    .map(|c| {
                        let f = cf.contains(&c.id);
                        MediaItem::from_channel(c, f)
                    })
                    .collect(),
                movies: st
                    .search_vod_for_profile(self.profile_id(), &src, None, &query, lim)?
                    .into_iter()
                    .map(|v| {
                        let f = vf.contains(&v.id);
                        with_imdb(st, MediaItem::from_vod(v, f, 0))
                    })
                    .collect(),
                series: st
                    .search_series_for_profile(self.profile_id(), &src, None, &query, lim)?
                    .into_iter()
                    .map(|s| {
                        let f = sf.contains(&s.id);
                        with_imdb(st, MediaItem::from_series(s, f))
                    })
                    .collect(),
            })
        })
    }

    /// Busca por nome dentro de uma categoria (`None` = todas) de um tipo de mídia da fonte
    /// ativa. Usada pelo campo de busca das telas Ao vivo, Filmes e Séries.
    pub fn search_in(
        &self,
        kind: MediaKind,
        category: Option<String>,
        query: String,
        limit: u32,
    ) -> Res<Vec<MediaItem>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let lim = (limit as usize).clamp(1, 500);
        let cat = category.as_deref();
        self.rt.read(|st| match kind {
            MediaKind::Live => {
                let favs = self.fav_set(st, &src, CategoryKind::Live);
                Ok(st
                    .search_channels_for_profile(self.profile_id(), &src, cat, &query, lim)?
                    .into_iter()
                    .map(|c| {
                        let f = favs.contains(&c.id);
                        MediaItem::from_channel(c, f)
                    })
                    .collect())
            }
            MediaKind::Movie => {
                let favs = self.fav_set(st, &src, CategoryKind::Vod);
                Ok(st
                    .search_vod_for_profile(self.profile_id(), &src, cat, &query, lim)?
                    .into_iter()
                    .map(|v| {
                        let f = favs.contains(&v.id);
                        with_imdb(st, MediaItem::from_vod(v, f, 0))
                    })
                    .collect())
            }
            MediaKind::Series => {
                let favs = self.fav_set(st, &src, CategoryKind::Series);
                Ok(st
                    .search_series_for_profile(self.profile_id(), &src, cat, &query, lim)?
                    .into_iter()
                    .map(|s| {
                        let f = favs.contains(&s.id);
                        with_imdb(st, MediaItem::from_series(s, f))
                    })
                    .collect())
            }
            MediaKind::Episode => Err(FfiError::Invalid {
                detail: "episódios não têm busca por categoria".into(),
            }),
        })
    }

    // ------------------------------------------------------------ notas do IMDb

    /// Situação do trabalho de notas do IMDb e do que está guardado.
    pub fn imdb_status(&self) -> ImdbStatus {
        let s = self.rt.imdb_status();
        ImdbStatus {
            running: s.state.running,
            file: u32::from(s.state.file),
            fraction: s.state.fraction,
            mode: s.state.mode as u32,
            error: s.state.error,
            up_to_date: s.state.up_to_date,
            ratings: s.ratings,
            updated_at: s.updated_at,
            auto_enabled: s.auto_enabled,
            queue: s.queue,
            index_bytes: s.index_bytes,
            index_enabled: s.index_enabled,
            resume_pending: s.resume_pending,
            paused_by_player: s.state.paused_by_player,
            stop_until: self.rt.imdb_stop_until(),
        }
    }

    /// Pedido do usuário: casa os itens novos (pelo índice local, sem rede, ou com a passagem
    /// completa de ~770 MB em fluxo, que não fica guardada) e atualiza as notas (só
    /// `title.ratings`, ~9 MB). `redo` = "Refazer casamento": apaga o cache e refaz tudo.
    pub fn imdb_start(&self, redo: bool) {
        self.rt.imdb_start(redo);
    }

    /// Download estimado, em MB, do que `imdb_start(redo)` faria agora (0 = nada de rede grande).
    pub fn imdb_estimate_mb(&self, redo: bool) -> u32 {
        let p = self.rt.imdb_user_plan(redo);
        if p.full {
            iptv_ratings::DOWNLOAD_ESTIMATE_MB
        } else if p.ratings {
            9
        } else {
            0
        }
    }

    /// Liga/desliga o "Índice local do IMDb" (desligar apaga o arquivo).
    pub fn imdb_set_index_enabled(&self, on: bool) {
        self.rt.imdb_set_index_enabled(on);
    }

    /// Casa já os itens que o usuário está vendo (ids da fonte ativa), se o índice local
    /// existir. Devolve quantas notas novas entraram (0 = nada a atualizar na tela).
    pub fn imdb_match_visible(&self, kind: MediaKind, ids: Vec<String>) -> Res<u32> {
        let src = self.active_source()?;
        let ck = kind.store_kind();
        let needed = self.rt.read(|st| st.ratings_needed_for(&src, ck, &ids))?;
        Ok(self.rt.imdb_match_now(needed)? as u32)
    }

    pub fn imdb_cancel(&self) {
        self.rt.imdb_cancel();
    }

    pub fn imdb_pause(&self) {
        self.rt.imdb_pause();
    }

    pub fn imdb_schedule(&self, redo: bool) { self.rt.imdb_schedule(redo); }

    /// Liga/desliga a atualização diária automática.
    pub fn imdb_set_auto(&self, on: bool) {
        self.rt.imdb_set_auto(on);
    }

    /// Política automática: chame em momentos ociosos (app aberto, nada tocando). Devolve
    /// `true` se iniciou uma atualização, inclusive a primeira importação.
    pub fn imdb_auto_check(&self) -> bool {
        self.rt.imdb_auto_check()
    }

    pub fn imdb_maintenance_check(&self) -> bool { self.rt.imdb_maintenance_check() }
    pub fn imdb_maintenance_check_with_playback(&self, playing: bool) -> bool { self.rt.imdb_maintenance_check_with_playback(playing) }

    /// Troca a base das URLs das bases do IMDb (espelho local/testes). Vazio volta ao oficial.
    pub fn imdb_set_mirror(&self, base_url: String) -> Res<()> {
        Ok(self
            .rt
            .write(|st| st.set_setting(iptv_runtime::ratings::SETTING_BASE, base_url.trim()))?)
    }

    /// Texto de atribuição exigido pelo IMDb.
    pub fn imdb_attribution(&self) -> String {
        iptv_ratings::ATTRIBUTION.to_string()
    }

    // ------------------------------------------------------ confirmação pela capa (TMDb)

    /// Entrega a chave do TMDb do usuário (prioridade sobre a embutida); vazio apaga.
    pub fn tmdb_set_key(&self, key: String) {
        self.rt.tmdb_set_key(Some(&key));
    }

    /// Define a chave do TMDb embutida no build publicado (usada quando o usuário não tem a sua).
    pub fn tmdb_set_embedded_key(&self, key: String) {
        self.rt.tmdb_set_embedded_key(Some(&key));
    }

    /// Situação da confirmação pela capa.
    pub fn tmdb_status(&self) -> TmdbStatus {
        let s = self.rt.tmdb_status();
        TmdbStatus {
            running: s.state.running,
            phase: s.state.phase as u32,
            done: s.state.done,
            total: s.state.total,
            error: s.state.error,
            has_key: s.has_key,
            auto_enabled: s.auto_enabled,
            verify_all: s.verify_all,
            confirmed: s.confirmed,
            checked: s.checked,
            queue: s.queue,
            estimate_secs: s.estimate_secs,
            resume_pending: self.rt.read(|st| st.get_setting("tmdb.resume_pending").ok().flatten().as_deref() == Some("1")),
            ready_at: self.rt.read(|st| st.get_setting(iptv_runtime::tmdb::SETTING_READY_AT).ok().flatten().and_then(|v| v.parse::<i64>().ok())),
            paused_by_player: s.state.paused_by_player,
            stop_until: self.rt.tmdb_stop_until(),
        }
    }

    /// Pedido do usuário: confere as capas pendentes e aplica o `imdb_id` confirmado às notas.
    /// `force` ("Conferir de novo") esquece as conferências e refaz tudo.
    pub fn tmdb_start(&self, force: bool) {
        self.rt.tmdb_start(force);
    }

    pub fn tmdb_cancel(&self) {
        self.rt.tmdb_cancel();
    }

    pub fn tmdb_pause(&self) { self.rt.tmdb_pause(); }

    pub fn tmdb_set_auto(&self, on: bool) {
        self.rt.tmdb_set_auto(on);
    }

    pub fn tmdb_set_verify_all(&self, on: bool) {
        self.rt.tmdb_set_verify_all(on);
    }

    /// "Testar chave": uma requisição ao TMDb (chame fora da thread principal).
    pub fn tmdb_test_key(&self, key: String) -> Res<()> {
        self.rt.tmdb_test_key(&key).map_err(|e| FfiError::Invalid {
            detail: e.user_message(),
        })
    }

    /// Texto de atribuição exigido pelo TMDb.
    pub fn tmdb_attribution(&self) -> String {
        iptv_ratings::tmdb::ATTRIBUTION.to_string()
    }

    pub fn channel_by_number(&self, number: u32) -> Res<Option<MediaItem>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        self.rt.read(|st| {
            Ok(st.channel_by_number(&src, number)?.filter(|c| Self::category_allowed(st, self.profile_id(), &src, CategoryKind::Live, c.category_id.as_deref())).map(|c| {
                let f = st
                    .is_favorite(self.profile_id(), &src, CategoryKind::Live, &c.id)
                    .unwrap_or(false);
                MediaItem::from_channel(c, f)
            }))
        })
    }

    pub fn channel(&self, source_id: String, channel_id: String) -> Res<Option<MediaItem>> {
        let _profile_guard = self.rt.profile_guard();
        self.rt.read(|st| {
            Ok(st.channel(&source_id, &channel_id)?.filter(|c| Self::category_allowed(st, self.profile_id(), &source_id, CategoryKind::Live, c.category_id.as_deref())).map(|c| {
                let f = st
                    .is_favorite(self.profile_id(), &source_id, CategoryKind::Live, &c.id)
                    .unwrap_or(false);
                MediaItem::from_channel(c, f)
            }))
        })
    }

    /// Detalhes de um filme; busca sinopse/ano no servidor (Xtream) se ainda não houver.
    pub fn vod_info(&self, source_id: String, vod_id: String) -> Res<Option<MediaItem>> {
        let local = self.rt.read(|st| st.vod(&source_id, &vod_id))?;
        let Some(v) = local else { return Ok(None) };
        if !self.rt.read(|st| Self::category_allowed(st, self.profile_id(), &source_id, CategoryKind::Vod, v.category_id.as_deref())) { return Ok(None); }
        let old_trev = self.rt.read(|st| st.tkey_revision(&source_id));
        if v.plot.is_none()
            && self
                .source_of(&source_id)
                .is_some_and(|s| s.kind == SourceKind::Xtream)
        {
            // melhor esforço: sem rede, mostra o que há no catálogo
            let _ = self.rt.load_vod_info_blocking(&source_id, &vod_id);
            if self.rt.read(|st| st.tkey_revision(&source_id)) != old_trev {
                self.forget_web_source(&source_id);
            }
        }
        let _profile_guard = self.rt.profile_guard();
        self.rt.read(|st| {
            let pid = self.profile_id();
            Ok(st.vod(&source_id, &vod_id)?.filter(|v| Self::category_allowed(st, pid, &source_id, CategoryKind::Vod, v.category_id.as_deref())).map(|v| {
                let f = st
                    .is_favorite(pid, &source_id, CategoryKind::Vod, &v.id)
                    .unwrap_or(false);
                let p = st
                    .get_progress(pid, &source_id, CategoryKind::Vod, &v.id)
                    .ok()
                    .flatten()
                    .map(|p| p.position_secs)
                    .unwrap_or(0);
                with_imdb(st, MediaItem::from_vod(v, f, p))
            }))
        })
    }

    /// Série com temporadas e episódios (carregados sob demanda no Xtream).
    pub fn series_info(&self, source_id: String, series_id: String) -> Res<Option<SeriesDetails>> {
        self.series_info_ex(source_id, series_id, false)
    }

    pub(crate) fn series_info_ex(&self, source_id: String, series_id: String, allow_locked: bool) -> Res<Option<SeriesDetails>> {
        let visible = self.rt.read(|st| st.series(&source_id, &series_id).map(|s| s.is_some_and(|s| Self::category_allowed(st, self.profile_id(), &source_id, CategoryKind::Series, s.category_id.as_deref()))))?;
        if !visible { return Ok(None); }
        let has_eps = self
            .rt
            .read(|st| st.episodes(&source_id, &series_id).map(|e| !e.is_empty()))?;
        if !has_eps {
            let _ = self.rt.load_series_info_blocking(&source_id, &series_id);
        }
        let siblings = self
            .versions_ex(
                FavoriteRef {
                    source_id: source_id.clone(),
                    kind: MediaKind::Series,
                    item_id: series_id.clone(),
                },
                allow_locked,
            )
            .unwrap_or_default();
        let _profile_guard = self.rt.profile_guard();
        self.rt.read(|st| {
            let pid = self.profile_id();
            let Some(s) = st.series(&source_id, &series_id)? else {
                return Ok(None);
            };
            if !Self::category_allowed(st, pid, &source_id, CategoryKind::Series, s.category_id.as_deref()) { return Ok(None); }
            let mut sib_progress: HashMap<(u32, u32), (i64, bool, i64)> = HashMap::new();
            for sib in &siblings {
                if sib.source_id == source_id && sib.id == series_id {
                    continue;
                }
                let Some(ss) = st.series(&sib.source_id, &sib.id)? else { continue };
                if !Self::category_allowed(st, pid, &sib.source_id, CategoryKind::Series, ss.category_id.as_deref()) {
                    continue;
                }
                if !allow_locked
                    && ss.category_id.as_deref().is_some_and(|c| st.is_locked(&sib.source_id, CategoryKind::Series, c).unwrap_or(false))
                {
                    continue;
                }
                for se in st.episodes(&sib.source_id, &sib.id)? {
                    if se.season == 0 || se.number == 0 {
                        continue;
                    }
                    if let Some(p) = st.get_progress(pid, &sib.source_id, CategoryKind::Series, &se.id).ok().flatten() {
                        let finished = p.duration_secs.is_some_and(|d| iptv_core::resume::finished(p.position_secs, d));
                        sib_progress
                            .entry((se.season, se.number))
                            .and_modify(|cur| {
                                if p.updated_at > cur.2 {
                                    *cur = (p.position_secs, finished, p.updated_at);
                                }
                            })
                            .or_insert((p.position_secs, finished, p.updated_at));
                    }
                }
            }
            let fav = st
                .is_favorite(pid, &source_id, CategoryKind::Series, &s.id)
                .unwrap_or(false);
            let mut seasons: Vec<SeasonInfo> = Vec::new();
            for e in st.episodes(&source_id, &series_id)? {
                let own_p = st
                    .get_progress(pid, &source_id, CategoryKind::Series, &e.id)
                    .ok()
                    .flatten();
                let sib_p = if e.season > 0 && e.number > 0 {
                    sib_progress.get(&(e.season, e.number)).copied()
                } else {
                    None
                };
                let prog = match (own_p, sib_p) {
                    (Some(op), Some((spos, sfin, sat))) if sat > op.updated_at => {
                        if sfin { e.duration_secs.unwrap_or(spos) } else { spos }
                    }
                    (Some(op), _) => op.position_secs,
                    (None, Some((spos, sfin, _))) => {
                        if sfin { e.duration_secs.unwrap_or(spos) } else { spos }
                    }
                    (None, None) => 0,
                };
                let season = e.season;
                let item = MediaItem::from_episode(e, &source_id, prog);
                match seasons.last_mut() {
                    Some(last) if last.number == season => last.episodes.push(item),
                    _ => seasons.push(SeasonInfo {
                        number: season,
                        episodes: vec![item],
                    }),
                }
            }
            Ok(Some(SeriesDetails {
                item: with_imdb(st, MediaItem::from_series(s, fav)),
                seasons,
            }))
        })
    }

    /// Consulta uma pessoa sob demanda e cruza os créditos com itens autorizados do catálogo local.
    pub fn actor_credits_fetch(&self, person_id: u64, lang: String) -> Res<String> {
        Ok(self.rt.fetch_person_credits_blocking(person_id, &lang)?)
    }

    pub fn actor_credits_match(&self, body: String) -> Res<Vec<MediaItem>> {
        let credits: serde_json::Value = serde_json::from_str(&body).map_err(|_| FfiError::Invalid { detail: "créditos inválidos".into() })?;
        let cast = credits.get("cast").and_then(serde_json::Value::as_array).ok_or_else(|| FfiError::Invalid { detail: "créditos inválidos".into() })?;
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let mut result = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let sources = st.sources()?;
            for credit in cast {
                let (kind, category_kind) = match credit["media_type"].as_str() {
                    Some("movie") => (iptv_core::metadata::MetadataKind::Vod, CategoryKind::Vod),
                    Some("tv") => (iptv_core::metadata::MetadataKind::Series, CategoryKind::Series),
                    _ => continue,
                };
                let tid = credit["id"].as_u64();
                let date = credit["release_date"].as_str().or_else(|| credit["first_air_date"].as_str()).unwrap_or("");
                let year = date.get(..4).and_then(|v| v.parse::<i32>().ok());
                let mut candidates = Vec::new();
                if let Some(tid) = tid { candidates.extend(st.metadata_items_by_tmdb(kind, tid)?); }
                for source in &sources {
                    if !st.source_selection()?.enabled(&source.id) { continue; }
                    for field in ["title", "name", "original_title", "original_name"] {
                        let Some(title) = credit[field].as_str() else { continue };
                        match kind {
                            iptv_core::metadata::MetadataKind::Vod => candidates.extend(st.search_vod_for_profile(pid, &source.id, None, title, i32::MAX as usize)?.into_iter().map(|v| (source.id.clone(), v.id))),
                            iptv_core::metadata::MetadataKind::Series => candidates.extend(st.search_series_for_profile(pid, &source.id, None, title, i32::MAX as usize)?.into_iter().map(|v| (source.id.clone(), v.id))),
                        }
                    }
                }
                for (src, id) in candidates {
                    if seen.contains(&(category_kind, src.clone(), id.clone())) { continue; }
                    let meta = st.get_media_metadata(kind, &src, &id, Some(unix_now()))?;
                    let item = match kind {
                        iptv_core::metadata::MetadataKind::Vod => st.vod(&src, &id)?.map(|v| { let ok = Self::category_allowed(st, pid, &src, category_kind, v.category_id.as_deref()); (ok, with_imdb(st, MediaItem::from_vod(v, false, 0))) }),
                        iptv_core::metadata::MetadataKind::Series => st.series(&src, &id)?.map(|v| { let ok = Self::category_allowed(st, pid, &src, category_kind, v.category_id.as_deref()); (ok, with_imdb(st, MediaItem::from_series(v, false))) }),
                    };
                    let Some((true, item)) = item else { continue };
                    let clean = iptv_ratings::clean_title(&item.title);
                    let item_year = clean.year.or(item.year).or_else(|| meta.as_ref().and_then(|m| m.year));
                    let local_tid = meta.as_ref().and_then(|m| m.tmdb_id).or(st.tmdb_id_for_item(kind, &item.title, item_year)?);
                    let matched = if local_tid.is_some() { local_tid == tid } else if item.imdb_id.as_deref().is_some_and(|id| credit["imdb_id"].as_str() == Some(id)) { true } else {
                        year.is_some() && item_year == year && ["title", "name", "original_title", "original_name"].iter().any(|f| credit[*f].as_str().is_some_and(|t| iptv_ratings::clean_title(t).key == clean.key))
                    };
                    if matched { seen.insert((category_kind, src, id)); result.push(item); }
                }
            }
            Ok(result)
        })
    }

    /// Metadados ricos sob demanda (Xtream + TMDb, com cache de 30 dias e tolerância a falhas).
    pub fn media_details(
        &self,
        kind: MediaKind,
        source_id: String,
        item_id: String,
        lang: String,
    ) -> Res<Option<MediaDetails>> {
        let mk = match kind {
            MediaKind::Movie => iptv_core::metadata::MetadataKind::Vod,
            MediaKind::Series => iptv_core::metadata::MetadataKind::Series,
            _ => return Ok(None),
        };
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let (visible, is_child) = self.rt.read(|st| -> Result<_, iptv_store::StoreError> {
            let visible = match kind {
                MediaKind::Movie => st
                    .vod(&source_id, &item_id)?
                    .is_some_and(|v| Self::category_allowed(st, pid, &source_id, CategoryKind::Vod, v.category_id.as_deref())),
                MediaKind::Series => st
                    .series(&source_id, &item_id)?
                    .is_some_and(|s| Self::category_allowed(st, pid, &source_id, CategoryKind::Series, s.category_id.as_deref())),
                _ => false,
            };
            let is_child = st.child_policy(pid).map(|p| p.child).unwrap_or(true);
            Ok((visible, is_child))
        })?;
        if !visible {
            return Ok(None);
        }
        Ok(self
            .rt
            .fetch_media_metadata_blocking(mk, &source_id, &item_id, &lang)?
            .map(MediaDetails::from)
            .map(|mut d| {
                if is_child {
                    d.trailer_youtube_key = None;
                }
                d
            }))
    }

    /// Detalhes de uma temporada de série (`/tv/{id}/season/{n}`) sob demanda.
    pub fn season_details(
        &self,
        source_id: String,
        series_id: String,
        season: u32,
        lang: String,
    ) -> Res<Option<MediaDetails>> {
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let (visible, is_child) = self.rt.read(|st| -> Result<_, iptv_store::StoreError> {
            let visible = st
                .series(&source_id, &series_id)?
                .is_some_and(|s| Self::category_allowed(st, pid, &source_id, CategoryKind::Series, s.category_id.as_deref()));
            let is_child = st.child_policy(pid).map(|p| p.child).unwrap_or(true);
            Ok((visible, is_child))
        })?;
        if !visible {
            return Ok(None);
        }
        Ok(self
            .rt
            .fetch_season_metadata_blocking(&source_id, &series_id, season, &lang)?
            .map(MediaDetails::from)
            .map(|mut d| {
                if is_child {
                    d.trailer_youtube_key = None;
                }
                d
            }))
    }

    // ------------------------------------------------------------------------ EPG

    pub fn epg_url(&self) -> Option<String> {
        let legacy = self
            .rt
            .read(|st| st.get_setting(SETTING_EPG_URL).ok().flatten())
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        if legacy.is_some() {
            return legacy;
        }
        self.rt.read(|st| {
            st.epg_sources().ok().and_then(|list| {
                list.into_iter()
                    .find(|s| s.enabled)
                    .map(|s| s.url)
            })
        })
    }

    /// Define a URL do guia (XMLTV); vazia remove. Migra para `epg_sources` e importa pelo
    /// caminho estruturado (Android).
    pub fn set_epg_url(&self, url: Option<String>) {
        let url = url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
        let url = match url { Some(value) => match self.rt.protect_epg_url(&value) { Some(safe) => Some(safe), None => return }, None => None };
        let migrated = self.rt.write(|st| {
            st.set_setting(SETTING_EPG_URL, url.as_deref().unwrap_or(""))
                .ok();
            st.set_setting(SETTING_EPG_LAST, "0").ok();
            st.migrate_legacy_epg_url(url.as_deref()).ok().flatten()
        });
        self.invalidate_epg_bindings();
        if let Some(src) = migrated {
            self.rt.import_epg_source_async(src.id);
            self.rt.write(|st| {
                st.set_setting(SETTING_EPG_LAST, &unix_now().to_string())
                    .ok()
            });
        }
    }

    /// URLs de EPG declaradas pelas listas M3U (sugestões; nada é baixado sozinho).
    pub fn suggested_epg_urls(&self, source_id: String) -> Vec<String> {
        self.rt
            .read(|st| {
                st.get_setting(&format!("epg_urls:{source_id}"))
                    .ok()
                    .flatten()
            })
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// Reimporta o guia se a última importação for antiga. Chame ao abrir o app.
    pub fn refresh_epg_if_stale(&self) {
        if self.rt.epg_maintenance_on_hold() { return; }
        let _ = self.ensure_legacy_epg_migrated();
        self.rt.retry_provider_epg();
        self.rt.resume_deferred_epg();
        let now = unix_now();
        let sources = self
            .rt
            .read(|st| st.epg_sources().unwrap_or_default());
        for s in sources {
            if !s.enabled {
                continue;
            }
            let (checked, backoff) = self.rt.read(|st| {
                let get = |key: &str| st.get_setting(key).ok().flatten().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                (get(&format!("epg_checked:{}", s.id)), get(&format!("epg_backoff:{}", s.id)))
            });
            if now < backoff { continue; }
            let last = s.last_loaded_at.unwrap_or(0).max(checked);
            if now - last > EPG_STALE_SECS {
                self.rt.import_epg_source_async(s.id);
            }
        }
        self.rt
            .write(|st| st.set_setting(SETTING_EPG_LAST, &now.to_string()).ok());
    }

    pub fn refresh_epg(&self) {
        let _ = self.ensure_legacy_epg_migrated();
        let sources = self
            .rt
            .read(|st| st.epg_sources().unwrap_or_default());
        for s in sources {
            if s.enabled {
                self.rt.import_epg_source_async(s.id);
            }
        }
        self.rt.write(|st| {
            st.set_setting(SETTING_EPG_LAST, &unix_now().to_string())
                .ok()
        });
    }

    pub fn cancel_epg_refreshes(&self) {
        self.rt.hold_epg_maintenance(5);
        self.rt.abort_background(&["epg-src:", "epg-probe:", "epg"]);
    }

    /// Importa um XMLTV (texto ou gzip) enviado como bytes. Devolve os programas gravados.
    pub fn import_epg_bytes(&self, bytes: Vec<u8>) -> Res<u64> {
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let n = self
            .rt
            .import_epg_reader(std::io::Cursor::new(bytes), &cancel)?;
        self.invalidate_epg_bindings();
        Ok(n)
    }

    /// Programa atual e o seguinte de cada canal (ids de canal da fonte ativa).
    /// Usa o cache de vínculos canal↔EPG e faz fallback para as tabelas legadas se não houver
    /// fontes novas carregadas.
    pub fn now_next(&self, channel_ids: Vec<String>) -> Res<Vec<NowNext>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let now = unix_now();
        self.rt.read(|st| {
            let bindings = self.cached_bindings_for(st, &src, now)?;
            let has_new = st.has_any_epg_source_programmes().unwrap_or(false);
            let mut out = Vec::with_capacity(channel_ids.len());
            for id in channel_ids {
                let mut nn = NowNext {
                    channel_id: id.clone(),
                    now: None,
                    next: None,
                    progress: 0.0,
                };
                if let Some(ch) = st.channel(&src, &id)? {
                    if !Self::category_allowed(st, self.profile_id(), &src, CategoryKind::Live, ch.category_id.as_deref()) { continue; }
                    if let Some(b) = bindings.get(&id) {
                        let shift = self.shift_secs(ch.tvg_shift)
                            + i64::from(b.offset_minutes) * 60
                            + b.timeshift_secs;
                        let (cur, next) =
                            st.source_now_next(&b.epg_source_id, &b.epg_channel_id, now - shift)?;
                        if let Some(c) = &cur {
                            nn.progress = iptv_core::epg::progress(c, now - shift) as f32;
                        }
                        nn.now = cur.map(|p| ProgrammeItem::from_programme(&id, p, shift));
                        nn.next = next.map(|p| ProgrammeItem::from_programme(&id, p, shift));
                    } else if !has_new {
                        if let Some(tvg) = ch.tvg_id.as_deref() {
                            let shift = self.shift_secs(ch.tvg_shift);
                            let (cur, next) = st.now_next(tvg, now - shift)?;
                            if let Some(c) = &cur {
                                nn.progress = iptv_core::epg::progress(c, now - shift) as f32;
                            }
                            nn.now = cur.map(|p| ProgrammeItem::from_programme(&id, p, shift));
                            nn.next = next.map(|p| ProgrammeItem::from_programme(&id, p, shift));
                        }
                    }
                }
                out.push(nn);
            }
            Ok(out)
        })
    }

    /// Programação dos canais no intervalo `[from, to)` (Unix, UTC), por canal e por início.
    pub fn epg_window(
        &self,
        channel_ids: Vec<String>,
        from: i64,
        to: i64,
    ) -> Res<Vec<ProgrammeItem>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let now = unix_now();
        self.rt.read(|st| {
            let bindings = self.cached_bindings_for(st, &src, now)?;
            let has_new = st.has_any_epg_source_programmes().unwrap_or(false);
            let mut out = Vec::new();
            for id in channel_ids {
                let Some(ch) = st.channel(&src, &id)? else {
                    continue;
                };
                if !Self::category_allowed(st, self.profile_id(), &src, CategoryKind::Live, ch.category_id.as_deref()) { continue; }
                if let Some(b) = bindings.get(&id) {
                    let shift = self.shift_secs(ch.tvg_shift)
                        + i64::from(b.offset_minutes) * 60
                        + b.timeshift_secs;
                    for p in st.source_epg_window(
                        &b.epg_source_id,
                        &b.epg_channel_id,
                        from - shift,
                        to - shift,
                    )? {
                        out.push(ProgrammeItem::from_programme(&id, p, shift));
                    }
                } else if !has_new {
                    if let Some(tvg) = ch.tvg_id.as_deref() {
                        let shift = self.shift_secs(ch.tvg_shift);
                        for p in st.epg_window(&[tvg], from - shift, to - shift)? {
                            out.push(ProgrammeItem::from_programme(&id, p, shift));
                        }
                    }
                }
            }
            Ok(out)
        })
    }

    // --------------------------------------------------- EPG robusto (fontes, vínculo, temas, desejos)

    pub fn epg_sources(&self) -> Res<Vec<EpgSourceInfo>> {
        self.rt.read(|st| {
            Ok(st
                .epg_sources()?
                .into_iter()
                .map(epg_source_to_ffi)
                .collect())
        })
    }

    pub fn epg_binding_count(&self, source_id: String) -> Res<u64> {
        self.rt.read(|st| Ok(st.epg_binding_count(&source_id)?))
    }

    pub fn add_epg_source(&self, name: String, url: String) -> Res<EpgSourceInfo> {
        let safe = self.rt.protect_epg_url(url.trim()).ok_or_else(|| iptv_store::StoreError::Invalid(iptv_core::epg::epg_err::INVALID_URL.into()))?;
        let created = self.rt.write(|st| st.add_manual_epg_source(&name, &safe))?;
        self.invalidate_epg_bindings();
        Ok(epg_source_to_ffi(created))
    }

    pub fn set_epg_source_enabled(&self, id: String, enabled: bool) -> Res<()> {
        self.rt.write(|st| st.set_epg_source_enabled(&id, enabled))?;
        self.invalidate_epg_bindings();
        Ok(())
    }

    pub fn move_epg_source(&self, id: String, delta: i32) -> Res<()> {
        self.rt.write(|st| st.move_epg_source(&id, delta))?;
        self.invalidate_epg_bindings();
        Ok(())
    }

    pub fn set_epg_source_offset(&self, id: String, offset_minutes: i32) -> Res<i32> {
        let v = self
            .rt
            .write(|st| st.set_epg_source_offset(&id, offset_minutes))?;
        self.invalidate_epg_bindings();
        Ok(v)
    }

    pub fn remove_epg_source(&self, id: String) -> Res<()> {
        self.rt.write(|st| st.remove_epg_source(&id))?;
        self.invalidate_epg_bindings();
        Ok(())
    }

    pub fn clear_epg_source_cache(&self, id: String) -> Res<()> {
        self.rt.write(|st| st.clear_epg_source_cache(&id))?;
        self.invalidate_epg_bindings();
        Ok(())
    }

    pub fn refresh_epg_source(&self, id: String) {
        self.rt.import_epg_source_async(id);
    }

    pub fn epg_channel_candidates(
        &self,
        channel_id: String,
        query: String,
        limit: u32,
    ) -> Res<Vec<EpgChannelCandidateInfo>> {
        let src = self.active_source()?;
        let now = unix_now();
        let q = query.trim().to_string();
        let list = self.rt.read(|st| {
            st.epg_candidates(
                &src,
                &channel_id,
                (!q.is_empty()).then_some(q.as_str()),
                limit.clamp(1, 200) as usize,
                now,
            )
        })?;
        Ok(list
            .into_iter()
            .map(|c| EpgChannelCandidateInfo {
                epg_id: c.epg_id,
                display_name: c.display_name,
                source_id: c.source_id,
                source_name: c.source_name,
                future_programs: c.future_programs as u32,
                score: c.score,
            })
            .collect())
    }

    pub fn set_channel_epg_override(
        &self,
        channel_id: String,
        epg_source_id: Option<String>,
        epg_channel_id: String,
    ) -> Res<()> {
        let src = self.active_source()?;
        self.rt.write(|st| {
            st.set_channel_epg_override(
                &src,
                &channel_id,
                epg_source_id.as_deref(),
                &epg_channel_id,
            )
        })?;
        self.invalidate_epg_bindings();
        Ok(())
    }

    pub fn clear_channel_epg_override(&self, channel_id: String) -> Res<()> {
        let src = self.active_source()?;
        self.rt
            .write(|st| st.clear_channel_epg_override(&src, &channel_id))?;
        self.invalidate_epg_bindings();
        Ok(())
    }

    pub fn epg_topic_now(
        &self,
        topic: EpgTopic,
        modality: Option<EpgSportModality>,
        offset: u32,
        limit: u32,
    ) -> Res<TopicGuideResult> {
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let src = self.active_source()?;
        let now = unix_now();
        let g = self.rt.snapshot().settings.epg_shift_hours;
        let page = self.rt.read(|st| {
            st.topic_guide_now_for_profile(
                Some(pid),
                &src,
                topic_from_ffi(topic),
                modality.map(modality_from_ffi),
                now,
                g,
                offset as usize,
                limit.clamp(1, 200) as usize,
            )
        })?;
        Ok(TopicGuideResult {
            total: page.total as u32,
            items: page
                .items
                .into_iter()
                .map(|r| TopicProgrammeItem {
                    channel_id: r.channel_id,
                    channel_name: r.channel_name,
                    channel_number: r.channel_number,
                    channel_logo: r.channel_logo,
                    title: r.title,
                    desc: r.desc,
                    category: r.category,
                    start: r.start,
                    stop: r.stop,
                    progress: r.progress,
                    sport_modality: r.sport_modality.map(modality_to_ffi),
                })
                .collect(),
            sport_modalities: page
                .sport_modalities
                .into_iter()
                .map(modality_to_ffi)
                .collect(),
        })
    }

    pub fn epg_wishlist(&self) -> Res<Vec<String>> {
        let pid = self.profile_id();
        Ok(self.rt.read(|st| st.epg_wishlist(pid))?)
    }

    pub fn add_epg_wishlist(&self, keyword: String) -> Res<Vec<String>> {
        let pid = self.profile_id();
        Ok(self.rt.write(|st| st.add_epg_wishlist(pid, &keyword))?)
    }

    pub fn remove_epg_wishlist(&self, keyword: String) -> Res<Vec<String>> {
        let pid = self.profile_id();
        Ok(self.rt.write(|st| st.remove_epg_wishlist(pid, &keyword))?)
    }

    pub fn mark_epg_wishlist_seen(&self, alert_key: String) -> Res<()> {
        let pid = self.profile_id();
        let now = unix_now();
        Ok(self
            .rt
            .write(|st| st.mark_epg_wishlist_seen(pid, &alert_key, now))?)
    }

    pub fn epg_wishlist_matches(&self) -> Res<Vec<WishlistMatchInfo>> {
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let src = self.active_source()?;
        let now = unix_now();
        let g = self.rt.snapshot().settings.epg_shift_hours;
        let list = self
            .rt
            .read(|st| st.epg_wishlist_matches(pid, &src, now, g))?;
        Ok(list
            .into_iter()
            .map(|m| WishlistMatchInfo {
                keyword: m.keyword,
                channel_id: m.channel_id,
                channel_name: m.channel_name,
                channel_number: m.channel_number,
                channels: m
                    .channels
                    .into_iter()
                    .map(|c| WishlistChannelOptionInfo {
                        channel_id: c.channel_id,
                        channel_name: c.channel_name,
                        channel_number: c.channel_number,
                    })
                    .collect(),
                programme_title: m.programme_title,
                start: m.start,
                stop: m.stop,
                is_live: m.is_live,
                minutes_until: m.minutes_until,
                alert_key: m.alert_key,
            })
            .collect())
    }

    /// Traduz um código de erro EPG (`epg_*`) para o idioma atual.
    pub fn epg_error_text(&self, code: String) -> String {
        let lang = self.rt.snapshot().settings.language;
        i18n::translate_epg_error(lang, &code)
    }

    // ------------------------------------------------------------------ reprodução

    pub fn preferred_live_format(&self, account: Option<String>, channel: Option<String>) -> String {
        iptv_core::xtream::preferred_live_format(account.as_deref(), channel.as_deref()).to_owned()
    }

    /// Alterna formato somente em fonte Xtream, sem modificar URLs arbitrárias.
    pub fn playback_live_format(&self, source_id: String, item_id: String, format: String) -> Res<PlaybackInfo> {
        let source = self.rt.read(|st| st.source(&source_id))?
            .ok_or_else(|| FfiError::NotFound { detail: "fonte".into() })?;
        if source.kind != SourceKind::Xtream { return Err(FfiError::Invalid { detail: "formato disponível somente para Xtream".into() }); }
        let mut info = self.playback_request(MediaKind::Live, source_id, item_id)?;
        info.url = iptv_core::xtream::with_live_format(&info.url, &format)
            .ok_or_else(|| FfiError::Invalid { detail: "formato de URL não reconhecido".into() })?;
        Ok(info)
    }
    pub fn xtream_connections(&self, source_id: String) -> Res<Option<XtreamConnections>> {
        Ok(self.rt.xtream_connections(&source_id)?.map(|(active, maximum)| XtreamConnections { active, maximum }))
    }

    pub fn playback_request(
        &self,
        kind: MediaKind,
        source_id: String,
        item_id: String,
    ) -> Res<PlaybackInfo> {
        let ticket = self.rt.access_ticket();
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let not_found = |what: &str| FfiError::NotFound {
            detail: format!("{what} {item_id}"),
        };
        let mut result = match kind {
            MediaKind::Live => {
                let c = self
                    .rt
                    .read(|st| st.channel(&source_id, &item_id))?
                    .ok_or_else(|| not_found("canal"))?;
                if !self.playback_allowed(kind, &source_id, &item_id) { return Err(iptv_store::StoreError::Locked.into()); }
                self.playback(
                    kind,
                    &source_id,
                    &item_id,
                    &c.url,
                    c.name.clone(),
                    &c.options,
                    0,
                    ticket,
                )
            }
            MediaKind::Movie => {
                let (v, p) = self.rt.read(|st| {
                    Ok::<_, FfiError>((
                        st.vod(&source_id, &item_id)?,
                        st.get_progress(pid, &source_id, CategoryKind::Vod, &item_id)?,
                    ))
                })?;
                let v = v.ok_or_else(|| not_found("filme"))?;
                if !self.playback_allowed(kind, &source_id, &item_id) { return Err(iptv_store::StoreError::Locked.into()); }
                let resume = resume_point(
                    p.map(|p| (p.position_secs, p.duration_secs)),
                    v.duration_secs,
                );
                self.playback(
                    kind,
                    &source_id,
                    &item_id,
                    &v.url,
                    v.title.clone(),
                    &StreamOptions::default(),
                    resume,
                    ticket,
                )
            }
            MediaKind::Episode => {
                let (e, p) = self.rt.read(|st| {
                    Ok::<_, FfiError>((
                        st.episode(&source_id, &item_id)?,
                        st.get_progress(pid, &source_id, CategoryKind::Series, &item_id)?,
                    ))
                })?;
                let e = e.ok_or_else(|| not_found("episódio"))?;
                if !self.playback_allowed(kind, &source_id, &item_id) { return Err(iptv_store::StoreError::Locked.into()); }
                let resume = resume_point(
                    p.map(|p| (p.position_secs, p.duration_secs)),
                    e.duration_secs,
                );
                self.playback(
                    kind,
                    &source_id,
                    &item_id,
                    &e.url,
                    e.title.clone(),
                    &StreamOptions::default(),
                    resume,
                    ticket,
                )
            }
            MediaKind::Series => Err(FfiError::Invalid {
                detail: "uma série não é reproduzível; escolha um episódio".into(),
            }),
        }?;
        result.access_ticket = ticket;
        Ok(result)
    }

    /// Confirma o ticket imediatamente antes de iniciar o player externo.
    pub fn confirm_playback(&self, kind: MediaKind, source_id: String, item_id: String, ticket: u64) -> bool {
        if !self.rt.access_ticket_valid(ticket) { return false; }
        let allowed = self.playback_allowed(kind, &source_id, &item_id);
        allowed && self.rt.access_ticket_valid(ticket)
    }

    /// URL de catch-up de um programa passado de um canal (instantes Unix UTC).
    pub fn catchup_url(
        &self,
        source_id: String,
        channel_id: String,
        start: i64,
        stop: i64,
    ) -> Res<PlaybackInfo> {
        let ticket = self.rt.access_ticket();
        let _profile_guard = self.rt.profile_guard();
        let ch = self
            .rt
            .read(|st| st.channel(&source_id, &channel_id))?
            .ok_or_else(|| FfiError::NotFound {
                detail: format!("canal {channel_id}"),
            })?;
        if !self.rt.read(|st| Self::category_allowed(st, self.profile_id(), &source_id, CategoryKind::Live, ch.category_id.as_deref())) { return Err(iptv_store::StoreError::Locked.into()); }
        let cfg = ch.catchup.clone().ok_or_else(|| FfiError::Invalid {
            detail: "este canal não tem catch-up".into(),
        })?;
        let prog = Programme {
            channel_id: ch.tvg_id.clone().unwrap_or_else(|| ch.id.clone()),
            start,
            stop,
            title: String::new(),
            desc: None,
            category: None,
        };
        let url =
            build_catchup_url(&ch, &prog, unix_now(), &cfg).map_err(|e| FfiError::Invalid {
                detail: e.to_string(),
            })?;
        let mut info = self.playback(
            MediaKind::Live,
            &source_id,
            &channel_id,
            url.as_str(),
            ch.name.clone(),
            &ch.options,
            0,
            ticket,
        )?;
        info.is_live = false;
        info.access_ticket = ticket;
        Ok(info)
    }

    // --------------------------------------------------- favoritos e progresso

    pub fn favorite_folder_create(&self, id: String, name: String) -> Res<()> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.write(|st| {
            let mut folders = st.favorite_folders(pid)?;
            folders.create(&id, &name).map_err(|e| FfiError::Invalid { detail: e.into() })?;
            st.save_favorite_folders(pid, &folders)?;
            Ok(())
        })
    }

    pub fn favorite_folder_rename(&self, id: String, name: String) -> Res<()> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.write(|st| {
            let mut folders = st.favorite_folders(pid)?;
            folders.rename(&id, &name).map_err(|e| FfiError::Invalid { detail: e.into() })?;
            st.save_favorite_folders(pid, &folders)?;
            Ok(())
        })
    }

    pub fn favorite_folder_delete(&self, id: String) -> Res<()> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.write(|st| {
            let mut folders = st.favorite_folders(pid)?;
            folders.delete(&id).map_err(|e| FfiError::Invalid { detail: e.into() })?;
            st.save_favorite_folders(pid, &folders)?;
            Ok(())
        })
    }

    pub fn favorite_folders(&self) -> Res<Vec<FavoriteFolderInfo>> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let folders = st.favorite_folders(pid)?;
            Ok(folders.list().iter().map(|f| FavoriteFolderInfo { id: f.id.clone(), name: f.name.clone(), count: f.items.iter().filter(|key| {
                let parsed: Result<(String, String, String), _> = serde_json::from_str(key);
                parsed.ok().is_some_and(|(source_id, kind, item_id)| {
                    let kind = match kind.as_str() { "live" => MediaKind::Live, "vod" => MediaKind::Movie, "series" => MediaKind::Series, _ => return false };
                    Self::favorite_ref_allowed(st, pid, &FavoriteRef { source_id, kind, item_id })
                })
            }).count() as u32 }).collect())
        })
    }

    pub fn favorite_folder_transfer(&self, origin: Option<String>, destination: String, items: Vec<FavoriteRef>, moving: bool) -> Res<()> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.write(|st| {
            let mut keys = Vec::new();
            for item in &items {
                if !Self::favorite_ref_allowed(st, pid, item) || !st.is_favorite(pid, &item.source_id, item.kind.store_kind(), &item.item_id)? {
                    return Err(FfiError::Invalid { detail: "favorito indisponível".into() });
                }
                keys.push(Store::favorite_folder_item_key(&item.source_id, item.kind.store_kind(), &item.item_id)?);
            }
            let mut folders = st.favorite_folders(pid)?;
            folders.transfer(origin.as_deref(), &destination, &keys, moving).map_err(|e| FfiError::Invalid { detail: e.into() })?;
            st.save_favorite_folders(pid, &folders)?;
            Ok(())
        })
    }

    pub fn favorite_folder_items(&self, id: String) -> Res<Vec<MediaItem>> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let folders = st.favorite_folders(pid)?;
            let folder = folders.list().iter().find(|f| f.id == id).ok_or_else(|| FfiError::NotFound { detail: "pasta".into() })?;
            let mut out = Vec::new();
            for key in &folder.items {
                let Ok((source, kind, item)): Result<(String, String, String), _> = serde_json::from_str(key) else { continue };
                match kind.as_str() {
                    "live" => if let Some(c) = st.channel(&source, &item)? {
                        if Self::category_allowed(st, pid, &source, CategoryKind::Live, c.category_id.as_deref()) { out.push(MediaItem::from_channel(c, true)); }
                    },
                    "vod" => if let Some(v) = st.vod(&source, &item)? {
                        if Self::category_allowed(st, pid, &source, CategoryKind::Vod, v.category_id.as_deref()) { out.push(with_imdb(st, MediaItem::from_vod(v, true, 0))); }
                    },
                    "series" => if let Some(s) = st.series(&source, &item)? {
                        if Self::category_allowed(st, pid, &source, CategoryKind::Series, s.category_id.as_deref()) { out.push(with_imdb(st, MediaItem::from_series(s, true))); }
                    },
                    _ => {}
                }
            }
            Ok(out)
        })
    }

    pub fn favorite_folder_remove(&self, folder: String, items: Vec<FavoriteRef>) -> Res<()> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.write(|st| {
            let mut keys = Vec::new();
            for item in &items {
                if !Self::favorite_ref_allowed(st, pid, item) { return Err(FfiError::Invalid { detail: "favorito indisponível".into() }); }
                keys.push(Store::favorite_folder_item_key(&item.source_id, item.kind.store_kind(), &item.item_id)?);
            }
            let mut folders = st.favorite_folders(pid)?;
            folders.remove(&folder, &keys).map_err(|e| FfiError::Invalid { detail: e.into() })?;
            st.save_favorite_folders(pid, &folders)?;
            Ok(())
        })
    }

    pub fn set_favorites_batch(&self, items: Vec<FavoriteRef>, on: bool) -> Res<()> {
        self.set_favorites_batch_with_access(items, on, None)
    }

    /// Voto local do perfil: -1, 0 (neutro) ou 1.
    pub fn set_preference(
        &self,
        kind: MediaKind,
        source_id: String,
        item_id: String,
        vote: i8,
    ) -> Res<()> {
        let pid = self.profile_id();
        self.rt
            .write(|st| st.set_preference(pid, &source_id, kind.store_kind(), &item_id, vote))?;
        self.bump_recommendation_revision();
        Ok(())
    }

    pub fn preference(&self, kind: MediaKind, source_id: String, item_id: String) -> Res<i8> {
        let pid = self.profile_id();
        Ok(self
            .rt
            .read(|st| st.preference(pid, &source_id, kind.store_kind(), &item_id))?)
    }

    pub fn clear_preferences(&self) -> Res<()> {
        let pid = self.profile_id();
        self.rt.write(|st| st.clear_preferences(pid))?;
        self.bump_recommendation_revision();
        Ok(())
    }
    pub fn set_favorite(
        &self,
        kind: MediaKind,
        source_id: String,
        item_id: String,
        on: bool,
    ) -> Res<()> {
        let pid = self.profile_id();
        let k = kind.store_kind();
        self.rt.write(|st| {
            if on {
                st.add_favorite(pid, &source_id, k, &item_id)
            } else {
                st.remove_favorite(pid, &source_id, k, &item_id).map(|_| ())
            }
        })?;
        self.bump_recommendation_revision();
        Ok(())
    }

    pub fn favorites(&self, kind: MediaKind) -> Res<Vec<MediaItem>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let pid = self.profile_id();
        self.rt.read(|st| match kind {
            MediaKind::Live => Ok(st
                .favorite_channels(pid, &src)?
                .into_iter()
                .filter(|c| Self::category_allowed(st, pid, &src, CategoryKind::Live, c.category_id.as_deref()))
                .map(|c| MediaItem::from_channel(c, true))
                .collect()),
            MediaKind::Movie => {
                let mut out = Vec::new();
                for k in st.favorite_keys(pid, &src, CategoryKind::Vod)? {
                    if let Some(v) = st.vod(&src, &k)? {
                        if !Self::category_allowed(st, pid, &src, CategoryKind::Vod, v.category_id.as_deref()) { continue; }
                        out.push(with_imdb(st, MediaItem::from_vod(v, true, 0)));
                    }
                }
                Ok(out)
            }
            MediaKind::Series => {
                let mut out = Vec::new();
                for k in st.favorite_keys(pid, &src, CategoryKind::Series)? {
                    if let Some(s) = st.series(&src, &k)? {
                        if !Self::category_allowed(st, pid, &src, CategoryKind::Series, s.category_id.as_deref()) { continue; }
                        out.push(with_imdb(st, MediaItem::from_series(s, true)));
                    }
                }
                Ok(out)
            }
            MediaKind::Episode => Ok(Vec::new()),
        })
    }

    /// Registra a posição (filmes e episódios; canais ao vivo são ignorados).
    pub fn save_progress(
        &self,
        kind: MediaKind,
        source_id: String,
        item_id: String,
        position_secs: i64,
        duration_secs: Option<i64>,
    ) -> Res<()> {
        if self.anonymous() || matches!(kind, MediaKind::Live | MediaKind::Series) {
            return Ok(());
        }
        let pid = self.profile_id();
        self.rt.write(|st| {
            if self.anonymous() { return Ok(()); }
            st.set_progress(
                pid,
                &source_id,
                kind.store_kind(),
                &item_id,
                position_secs,
                duration_secs,
            )
        })?;
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    pub fn clear_progress(&self, kind: MediaKind, source_id: String, item_id: String) -> Res<()> {
        let pid = self.profile_id();
        self.rt
            .write(|st| st.clear_progress(pid, &source_id, kind.store_kind(), &item_id))?;
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    pub fn clear_history(&self, expected_profile: i64) -> Res<()> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        if pid <= 0 || pid != expected_profile { return Err(FfiError::Invalid { detail: "perfil diferente ou não autenticado".into() }); }
        let last = self.preference_key("last_live");
        let recent = self.preference_key("recent_live");
        self.rt.write(|st| st.clear_profile_history(pid, &last, &recent))?;
        self.rt.take_last_channel("", "");
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    pub fn take_recent_live(&self, item: String, expected_profile: i64) -> Res<String> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        if pid <= 0 || pid != expected_profile { return Err(FfiError::Invalid { detail: "perfil diferente ou não autenticado".into() }); }
        let last = self.preference_key("last_live");
        let recent = self.preference_key("recent_live");
        let Some((index, was_last)) = self.rt.write(|st| st.take_recent_live(&last, &recent, &item))? else { return Ok(String::new()); };
        let previous = item.split_once('|').and_then(|(source, id)| self.rt.take_last_channel(source, id));
        serde_json::to_string(&(pid, item, index, was_last, previous)).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }

    pub fn restore_recent_live(&self, data: String) -> Res<()> {
        if data.is_empty() { return Ok(()); }
        let (pid, item, index, was_last, previous): RecentLiveUndo = serde_json::from_str(&data).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let _guard = self.rt.profile_guard();
        if pid <= 0 || self.profile_id() != pid { return Err(FfiError::Invalid { detail: "perfil diferente".into() }); }
        let last = self.preference_key("last_live");
        let recent = self.preference_key("recent_live");
        self.rt.write(|st| st.restore_recent_live(&last, &recent, &item, index, was_last))?;
        if let Some(channel) = previous { self.rt.restore_last_channel(channel); }
        Ok(())
    }

    /// Remove progresso e devolve os dados necessários para desfazer.
    pub fn take_progress(&self, kind: MediaKind, source: String, id: String, expected_profile: i64) -> Res<String> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        if pid <= 0 || pid != expected_profile { return Err(FfiError::Invalid { detail: "perfil diferente ou não autenticado".into() }); }
        let series = match kind { MediaKind::Movie => false, MediaKind::Episode => true, _ => return Ok(String::new()) };
        let store_kind = if series { CategoryKind::Series } else { CategoryKind::Vod };
        let rows = self.rt.write(|st| st.take_progress(pid, &source, store_kind, &id))?;
        if rows.is_empty() { return Ok(String::new()); }
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        serde_json::to_string(&(pid, source, series, rows)).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }

    /// Remove somente conclusões já carregadas e devolve os dados necessários para desfazer.
    pub fn take_watched(&self, kind: MediaKind, source: String, id: String, expected_profile: i64) -> Res<String> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        if pid <= 0 || pid != expected_profile { return Err(FfiError::Invalid { detail: "perfil diferente ou não autenticado".into() }); }
        let (store_kind, series) = match kind {
            MediaKind::Movie => (CategoryKind::Vod, false),
            MediaKind::Episode => (CategoryKind::Series, false),
            MediaKind::Series => (CategoryKind::Series, true),
            MediaKind::Live => return Ok(String::new()),
        };
        let rows = self.rt.write(|st| st.take_finished(pid, &source, store_kind, &id, series))?;
        if rows.is_empty() { return Ok(String::new()); }
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        serde_json::to_string(&(pid, source, series || matches!(kind, MediaKind::Episode), rows)).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }

    pub fn restore_watched(&self, data: String) -> Res<()> {
        if data.is_empty() { return Ok(()); }
        let (profile, source, series, rows): HistoryUndo = serde_json::from_str(&data).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let _guard = self.rt.profile_guard();
        if profile <= 0 || self.profile_id() != profile { return Err(FfiError::Invalid { detail: "perfil diferente".into() }); }
        let kind = if series { CategoryKind::Series } else { CategoryKind::Vod };
        self.rt.write(|st| st.restore_history_rows(profile, &source, kind, &rows))?;
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    /// Marca ou desmarca um filme/episódio como assistido (persistente).
    pub fn set_watched(
        &self,
        kind: MediaKind,
        source_id: String,
        item_id: String,
        watched: bool,
        duration_secs: Option<i64>,
    ) -> Res<()> {
        if matches!(kind, MediaKind::Live | MediaKind::Series) {
            return Ok(());
        }
        let pid = self.profile_id();
        self.rt.write(|st| {
            st.set_watched(
                pid,
                &source_id,
                kind.store_kind(),
                &item_id,
                watched,
                duration_secs,
            )
        })?;
        self.progress_revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    /// Ids assistidos (>= 95% ou marcados) de filmes ou episódios da fonte ativa.
    pub fn watched_ids(&self, kind: MediaKind) -> Res<Vec<String>> {
        let _profile_guard = self.rt.profile_guard();
        if matches!(kind, MediaKind::Live | MediaKind::Series) {
            return Ok(Vec::new());
        }
        let src = self.active_source()?;
        let pid = self.profile_id();
        self.rt.read(|st| {
            let keys = st.watched_keys(pid, &src, kind.store_kind())?;
            let mut visible = Vec::new();
            for id in keys {
                let category = match kind {
                    MediaKind::Movie => st.vod(&src, &id)?.and_then(|v| v.category_id),
                    MediaKind::Episode => match st.episode(&src, &id)? {
                        Some(e) => st.series(&src, &e.series_id)?.and_then(|s| s.category_id),
                        None => None,
                    },
                    _ => None,
                };
                if Self::category_allowed(st, pid, &src, kind.store_kind(), category.as_deref()) { visible.push(id); }
            }
            Ok(visible)
        })
    }

    /// Contagem de episódios assistidos por série (da fonte ativa, unificada entre versões por temporada+número).
    pub fn series_watch_counts(&self) -> Res<Vec<SeriesWatch>> {
        let _profile_guard = self.rt.profile_guard();
        let src = self.active_source()?;
        let pid = self.profile_id();
        self.rt.read(|st| {
            let (groups, order) = collect_watched_series_groups(st, pid, false)?;
            let mut emitted_groups = std::collections::HashSet::new();
            let mut out = Vec::new();
            for (series_id, own_watched, total) in st.series_watch_counts(pid, &src)? {
                let Some(s) = st.series(&src, &series_id)? else { continue };
                if !series_visible(st, pid, &src, &s, false) { continue; }
                let gkey = series_group_key(&s);
                let watched = groups.get(&gkey).map_or(own_watched, |g| g.eps.len() as u32);
                emitted_groups.insert(gkey);
                out.push(SeriesWatch { series_id, watched, total });
            }
            let indexed = st.title_index_ready()?;
            for gkey in order {
                if emitted_groups.contains(&gkey) { continue; }
                let SeriesGroupKey::Title(ref tk) = gkey else { continue };
                let Some(g) = groups.get(&gkey) else { continue };
                let watched = g.eps.len() as u32;
                let mut offset = 0;
                loop {
                    let rows = if indexed && tk.1.chars().any(char::is_alphanumeric) {
                        st.series_matching_title_ex(&src, &tk.1, VERSION_PAGE, offset, false)?
                    } else {
                        st.series_page_for_profile(pid, &src, None, offset, VERSION_PAGE, PageOpts::default(), false)?
                    };
                    let read = rows.len();
                    for s in rows {
                        if iptv_core::versions::title_key(CategoryKind::Series, &s.title, None).as_ref() != Some(tk) {
                            continue;
                        }
                        if !series_visible(st, pid, &src, &s, false) {
                            continue;
                        }
                        let total = st.series_episode_count(&src, &s.id)?;
                        out.push(SeriesWatch { series_id: s.id, watched, total });
                    }
                    if read < VERSION_PAGE { break; }
                    offset += VERSION_PAGE;
                }
            }
            Ok(out)
        })
    }

    /// Resumo local de assistidos do perfil (filmes concluídos e séries com episódios vistos,
    /// ordenados pelo carimbo real de conclusão em `progress`), sem chamadas de rede.
    pub fn watched_summary(&self) -> Res<WatchedSummary> {
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let mut movie_ids = Vec::new();
            let mut episode_ids = Vec::new();
            let mut series_counts = Vec::new();
            let mut stamped: Vec<(i64, MediaItem)> = Vec::new();

            for (src, id, updated_at) in st.watched_vods_ordered(pid)? {
                let Some(v) = st.vod(&src, &id)? else { continue };
                if !Self::category_allowed(st, pid, &src, CategoryKind::Vod, v.category_id.as_deref()) {
                    continue;
                }
                if v.category_id.as_deref().is_some_and(|c| st.is_locked(&src, CategoryKind::Vod, c).unwrap_or(false)) {
                    continue;
                }
                let fav = st.is_favorite(pid, &src, CategoryKind::Vod, &v.id).unwrap_or(false);
                let prog = st
                    .get_progress(pid, &src, CategoryKind::Vod, &v.id)
                    .ok()
                    .flatten()
                    .map(|p| p.position_secs)
                    .unwrap_or(0);
                movie_ids.push(v.id.clone());
                stamped.push((updated_at, with_imdb(st, MediaItem::from_vod(v, fav, prog))));
            }

            for (src, id) in st.watched_episode_keys_all(pid)? {
                let Some(e) = st.episode(&src, &id)? else { continue };
                let Some(s) = st.series(&src, &e.series_id)? else { continue };
                if series_visible(st, pid, &src, &s, false) {
                    episode_ids.push(id);
                }
            }

            let (mut groups, order) = collect_watched_series_groups(st, pid, false)?;
            for gkey in order {
                let Some(g) = groups.remove(&gkey) else { continue };
                let fav = st.is_favorite(pid, &g.series.source_id, CategoryKind::Series, &g.series.id).unwrap_or(false);
                series_counts.push(SeriesWatch {
                    series_id: g.series.id.clone(),
                    watched: g.eps.len() as u32,
                    total: g.latest_total,
                });
                stamped.push((g.latest_at, with_imdb(st, MediaItem::from_series(g.series, fav))));
            }

            stamped.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
            let items = stamped.into_iter().map(|(_, item)| item).collect();
            Ok(WatchedSummary {
                items,
                movie_ids,
                episode_ids,
                series_counts,
            })
        })
    }

    /// "Continuar assistindo": filmes e episódios com progresso, do mais recente ao mais antigo.
    /// Instante real do último progresso do perfil ativo, em segundos Unix.
    pub fn progress_updated_at(&self, kind: MediaKind, source: String, id: String) -> Res<Option<i64>> {
        let _guard = self.rt.profile_guard();
        self.rt.read(|st| st.get_progress(self.profile_id(), &source, kind.store_kind(), &id).map(|p| p.map(|v| v.updated_at))).map_err(Into::into)
    }

    pub fn continue_watching(&self, limit: u32) -> Res<Vec<MediaItem>> {
        self.continue_watching_ex(limit, false)
    }

    /// Como `continue_watching`; com `include_locked` (sessão liberada pelo PIN, casco web) também traz os itens de categorias bloqueadas.
    pub fn continue_watching_ex(&self, limit: u32, include_locked: bool) -> Res<Vec<MediaItem>> {
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        self.rt.read(|st| {
            let mut out = Vec::new();
            for r in st.recent_progress(pid, (limit as usize).saturating_mul(2).max(1))? {
                if !iptv_core::resume::show_continue(r.position_secs, r.duration_secs) {
                    continue;
                }
                if out.len() >= limit as usize {
                    break;
                }
                out.extend(Self::continue_item(st, pid, &r, include_locked)?);
            }
            Ok(out)
        })
    }

    // ----------------------------------------------------- perfis, PIN e parental

    pub fn pending_profile_id(&self) -> Option<i64> { self.rt.pending_profile_id() }

    pub fn profiles(&self) -> Res<Vec<ProfileInfo>> {
        self.rt
            .read(|st| -> Result<_, iptv_store::StoreError> {
                let mut out = Vec::new();
                for p in st.profiles()? {
                    let child = st.child_policy(p.id).map(|pol| pol.child).unwrap_or(true);
                    out.push(ProfileInfo { id: p.id, name: p.name, child, has_pin: st.has_profile_pin(p.id)?, ask_pin_on_open: st.profile_pin_on_open(p.id)?, avatar_gallery: p.avatar.as_ref().map(|a| a.gallery), avatar_tmdb_path: p.avatar.and_then(|a| a.tmdb_path) });
                }
                Ok(out)
            })
            .map_err(Into::into)
    }

    /// Troca o nome semeado do perfil padrão ("Padrão") pelo do idioma do sistema, uma única vez e só
    /// numa instalação ainda sem fontes e com um único perfil (perfis que o usuário editou não mudam).
    /// Devolve `true` se renomeou.
    pub fn localize_default_profile(&self, system_tag: String) -> Res<bool> {
        const KEY: &str = "default_profile_localized";
        if self.rt.read(|st| st.get_setting(KEY))?.is_some() { return Ok(false); }
        let name = i18n::t(iptv_app::onboarding::suggested_language(&system_tag), "profile.default").to_string();
        let untouched = self.rt.read(|st| -> Result<bool, iptv_store::StoreError> {
            let profiles = st.profiles()?;
            Ok(profiles.len() == 1 && profiles[0].id == DEFAULT_PROFILE_ID && profiles[0].name == SEEDED_PROFILE_NAME && st.sources()?.is_empty())
        })?;
        let rename = untouched && name != SEEDED_PROFILE_NAME;
        self.rt.write(|st| -> Result<(), iptv_store::StoreError> {
            if rename { st.rename_profile(DEFAULT_PROFILE_ID, &name)?; }
            st.set_setting(KEY, "1")
        })?;
        if rename && self.profile_id() == DEFAULT_PROFILE_ID { self.select_profile(DEFAULT_PROFILE_ID)?; }
        Ok(rename)
    }

    pub fn add_profile(&self, name: String) -> Res<i64> {
        self.require_adult()?;
        Ok(self.rt.write(|st| st.add_profile(&name))?)
    }

    pub fn child_policy(&self, id: i64, pin: String) -> Res<ChildProfilePolicy> {
        self.rt.read(|st| {
            if st.has_pin()? && !st.verify_pin(&pin)? { return Err(iptv_store::StoreError::WrongPin.into()); }
            let policy = st.child_policy(id)?;
            Ok(ChildProfilePolicy { child: policy.child, allowed: policy.allowed.into_iter().map(|g| ChildCategoryGrant {
                source_id: g.source_id, category_id: g.category_id,
                kind: match g.kind { CategoryKind::Live => MediaKind::Live, CategoryKind::Vod => MediaKind::Movie, CategoryKind::Series => MediaKind::Series },
            }).collect() })
        })
    }

    pub fn child_categories(&self, id: i64, source_id: String, kind: MediaKind, pin: String) -> Res<Vec<ChildCategoryOption>> {
        if kind == MediaKind::Episode { return Err(FfiError::Invalid { detail: "episódios usam a categoria da série".into() }); }
        self.rt.read(|st| {
            if st.has_pin()? && !st.verify_pin(&pin)? { return Err(iptv_store::StoreError::WrongPin.into()); }
            let policy = st.child_policy(id)?;
            Ok(st.categories(&source_id, kind.store_kind(), false)?.into_iter().map(|c| {
                let allowed = policy.allowed.iter().any(|g| g.source_id == source_id && g.kind == kind.store_kind() && g.category_id == c.id);
                ChildCategoryOption { id: c.id, name: c.name, allowed }
            }).collect())
        })
    }

    pub fn set_child_policy(&self, id: i64, policy: ChildProfilePolicy, pin: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let old = self.rt.read(|st| st.child_policy(id))?;
        let restricting = policy.child && (!old.child || policy.allowed.iter().all(|g| old.allowed.iter().any(|v| v.source_id == g.source_id && v.kind == g.kind.store_kind() && v.category_id == g.category_id)));
        let mut access_change = self.begin_access_change(restricting, access_gate)?;
        if policy.allowed.iter().any(|g| g.kind == MediaKind::Episode) {
            return Err(FfiError::Invalid { detail: "episódios usam a categoria da série".into() });
        }
        let core_policy = iptv_core::access::ChildPolicy { child: policy.child, allowed: policy.allowed.into_iter().map(|g| iptv_core::access::CategoryGrant {
            source_id: g.source_id, kind: g.kind.store_kind(), category_id: g.category_id,
        }).collect() };
        self.rt.set_child_policy(id, &core_policy, &pin)?;
        access_change.changed = true;
        Ok(())
    }

    pub fn set_profile_avatar(&self, id: i64, gallery: u8, tmdb_path: Option<String>) -> Res<()> {
        self.require_adult()?;
        if id != self.profile_id() && self.rt.read(|st| st.has_profile_pin(id))? { return Err(iptv_store::StoreError::WrongPin.into()); }
        self.rt.write(|st| st.set_profile_avatar(id, &iptv_core::avatar::Avatar { gallery, tmdb_path }))?;
        Ok(())
    }

    /// Áudio do perfil (normalização, equalizador, amplificador); sem registro = padrão desligado.
    pub fn audio_prefs(&self, id: i64) -> Res<AudioPrefsInfo> {
        Ok(self.rt.read(|st| st.audio_prefs(id))?.into())
    }

    /// Mesmas regras das outras preferências de perfil: perfil infantil ativo só edita com a sessão
    /// liberada pelo PIN e perfil com PIN próprio só quando é o ativo. Vale também no modo anônimo.
    pub fn set_audio_prefs(&self, id: i64, prefs: AudioPrefsInfo) -> Res<()> {
        self.require_sensitive()?;
        self.store_audio_prefs(id, prefs.into())
    }

    pub fn search_profile_avatars(&self, query: String) -> Res<String> {
        let results = self.rt.search_profile_avatars(&query)?;
        Ok(serde_json::to_string(&results).unwrap_or_else(|_| "[]".into()))
    }

    pub fn rename_profile(&self, id: i64, name: String) -> Res<()> {
        self.require_adult()?;
        self.rt.write(|st| st.rename_profile(id, &name))?;
        if self.profile_id() == id { self.select_profile(id)?; }
        Ok(())
    }

    pub fn remove_profile(&self, id: i64) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        // Recusas são validadas antes de abrir a mudança de acesso (não invalidam tickets).
        self.require_adult()?;
        if self.rt.read(|st| st.has_profile_pin(id))? { return Err(iptv_store::StoreError::WrongPin.into()); }
        let next = if self.profile_id() == id {
            if self.rt.read(|st| st.child_policy(id))?.child {
                return Err(iptv_store::StoreError::WrongPin.into());
            }
            Some(self.rt.read(|st| st.profiles())?.into_iter().find(|p| p.id != id)
                .ok_or_else(|| FfiError::Invalid { detail: "não é possível remover o último perfil".into() })?)
        } else { None };
        // Id inexistente ou perfil que não é o ativo: nada de acesso muda, não abre mudança.
        let name = self.rt.read(|st| st.profiles())?.into_iter().find(|p| p.id == id).map(|p| p.name);
        let gid = match &name {
            Some(_) => Some(self.profile_gid(id)?),
            None => None,
        };
        if next.is_none() {
            if let Some(name) = name {
                self.rt.write(|st| st.remove_profile(id))?;
                self.record_deletion(account::DeletionKind::Profile, &id.to_string(), gid.as_deref(), &name)?;
            }
            return Ok(());
        }
        let mut access_change = self.begin_access_change(false, access_gate)?;
        if let Some(next) = next {
            if self.rt.read(|st| st.has_profile_pin(next.id))? { self.rt.choose_after_profile_removal(next.id)?; }
            else { self.rt.select_profile(next.id, next.name, None)?; }
            access_change.changed = true;
        }
        self.rt.write(|st| st.remove_profile(id))?;
        access_change.changed = true;
        if let Some(name) = name {
            self.record_deletion(account::DeletionKind::Profile, &id.to_string(), gid.as_deref(), &name)?;
        }
        Ok(())
    }

    pub fn select_profile(&self, id: i64) -> Res<()> { self.select_profile_checked(id, None) }

    pub fn select_profile_with_pin(&self, id: i64, pin: String) -> Res<()> { self.select_profile_checked(id, Some(&pin)) }

    pub fn verify_current_profile_access(&self, id: i64, pin: String) -> Res<bool> { Ok(self.rt.verify_current_profile_access(id, &pin)?) }

    pub(crate) fn verify_main_profile_pin_inner(&self, pin: &str) -> Res<bool> {
        Ok(self.rt.verify_main_profile_pin(pin)?)
    }

    pub fn profile_pin_wait_seconds(&self, id: i64) -> Res<u64> { Ok(self.rt.read(|st| st.profile_pin_wait_seconds(id))?) }

    pub fn set_profile_pin(&self, id: i64, auth: String, new_pin: String, ask_on_open: bool) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut change = self.begin_access_change(false, access_gate)?;
        self.rt.set_profile_pin(id, &auth, &new_pin, ask_on_open)?;
        change.changed = true;
        Ok(())
    }

    pub fn has_pin(&self) -> Res<bool> {
        Ok(self.rt.read(|st| st.has_pin())?)
    }

    pub fn set_pin(&self, pin: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut change = self.begin_access_change(true, access_gate)?;
        self.rt.set_parental_pin(&pin, None)?;
        change.changed = true;
        Ok(())
    }

    pub fn set_pin_with_profiles(&self, pin: String, proofs_json: String) -> Res<()> {
        let proofs: Vec<(i64, String)> = serde_json::from_str(&proofs_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let access_gate = lock(&self.access_gate);
        let mut change = self.begin_access_change(false, access_gate)?;
        self.rt.set_parental_pin(&pin, Some(&proofs))?;
        change.changed = true;
        Ok(())
    }

    pub fn change_pin(&self, current: String, new_pin: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut change = self.begin_access_change(false, access_gate)?;
        self.rt.write(|st| st.change_pin(&current, &new_pin))?;
        change.changed = true;
        Ok(())
    }

    pub fn verify_pin(&self, pin: String) -> Res<bool> {
        Ok(self.rt.read(|st| st.verify_pin(&pin))?)
    }

    pub fn clear_pin(&self, pin: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut change = self.begin_access_change(false, access_gate)?;
        self.rt.write(|st| st.clear_pin(&pin))?;
        change.changed = true;
        Ok(())
    }

    pub fn lock_category(&self, kind: MediaKind, category_id: String) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(true, access_gate)?;
        let ck = kind.store_kind();
        self.rt.write(|st| {
            let mut updated = 0usize;
            for src in st.sources()? {
                match st.lock_category(&src.id, ck, &category_id) {
                    Ok(()) => updated += 1,
                    Err(iptv_store::StoreError::NotFound(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            if updated == 0 {
                return Err(iptv_store::StoreError::NotFound(format!("categoria {category_id}")));
            }
            Ok(())
        })?;
        access_change.changed = true;
        self.forget_web_caches();
        Ok(())
    }

    pub fn unlock_category(&self, kind: MediaKind, category_id: String, pin: String) -> Res<()> {
        let ck = kind.store_kind();
        self.rt.write(|st| {
            if st.has_pin()? && !st.verify_pin(&pin)? {
                return Err(iptv_store::StoreError::WrongPin);
            }
            let mut updated = 0usize;
            for src in st.sources()? {
                match st.unlock_category_authorized(&src.id, ck, &category_id) {
                    Ok(()) => updated += 1,
                    Err(iptv_store::StoreError::NotFound(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            if updated == 0 {
                return Err(iptv_store::StoreError::NotFound(format!("categoria {category_id}")));
            }
            Ok(())
        })?;
        self.forget_web_caches();
        Ok(())
    }

    // ----------------------------------------------------------------- configurações

    // ------------------------------------------------- DNS, servidor alternativo, ajustes

    /// Escolhe o DNS das requisições do núcleo: `system`, `google`, `cloudflare` ou `custom`
    /// (IPv4 de resolvedor ou URL DoH em `custom`). Vale já para os próximos downloads.
    pub fn set_dns(&self, mode: String, custom: String) -> Res<()> {
        let m = DnsMode::from_settings(&mode, &custom);
        let (id, text) = (m.id().to_string(), m.custom_text().to_string());
        self.dns.set_mode(m);
        self.rt.write(|st| {
            st.set_setting(SETTING_DNS_MODE, &id)?;
            st.set_setting(SETTING_DNS_CUSTOM, &text)
        })?;
        Ok(())
    }

    pub fn dns_settings(&self) -> DnsSettings {
        let m = self.dns.mode();
        DnsSettings {
            mode: m.id().to_string(),
            custom: m.custom_text().to_string(),
        }
    }

    /// Servidor alternativo (`host[:porta]` ou URL base) da fonte, se houver.
    pub fn alt_server(&self, source_id: String) -> Option<String> {
        self.rt.alt_server(&source_id)
    }

    /// Define o servidor alternativo da fonte (`None`/vazio remove). O valor é validado.
    pub fn set_alt_server(&self, source_id: String, value: Option<String>) -> Res<()> {
        Ok(self.rt.set_alt_server(&source_id, value.as_deref())?)
    }

    /// Leitura/gravação de pequenas preferências da casca (ex.: último canal visto).
    pub fn pref_get(&self, key: String) -> Option<String> {
        let storage_key = self.preference_key(&key);
        self.rt
            .read(|st| st.get_setting(&storage_key).ok().flatten())
            .filter(|v| !v.is_empty())
    }

    fn preference_key(&self, key: &str) -> String {
        let profile = self.profile_id();
        if profile != iptv_store::DEFAULT_PROFILE_ID && (key == "last_live" || key == "recent_live") {
            format!("pref:profile:{profile}:{key}")
        } else {
            format!("pref:{key}")
        }
    }

    /// A reprodução automática é ativada por padrão.
    pub fn auto_next_episode(&self) -> bool { self.pref_get("player.auto_next_episode".into()).as_deref() != Some("0") }
    pub fn set_auto_next_episode(&self, enabled: bool) -> Res<()> {
        self.pref_set("player.auto_next_episode".into(), Some(if enabled { "1" } else { "0" }.into()))
    }

    pub fn pref_set(&self, key: String, value: Option<String>) -> Res<()> {
        if self.anonymous() && (key == "last_live" || key == "recent_live" || key.starts_with("live.formats.")) {
            return Ok(());
        }
        let v = value.unwrap_or_default();
        let storage_key = self.preference_key(&key);
        Ok(self
            .rt
            .write(|st| {
                if self.anonymous() && (key == "last_live" || key == "recent_live" || key.starts_with("live.formats.")) { return Ok(()); }
                st.set_setting(&storage_key, &v)
            })?)
    }

    /// Preferência alterada deliberadamente pelo usuário no menu do player.
    pub fn set_explicit_channel_formats(&self, source_id: String, value: String) -> Res<()> {
        let key = format!("pref:live.formats.{source_id}");
        Ok(self.rt.write(|st| st.set_setting(&key, &value))?)
    }

    pub fn set_language(&self, tag: String) {
        self.dispatch(UiAction::SetLanguage { tag });
    }

    pub fn set_light_mode(&self, on: bool) {
        self.rt.dispatch(Action::SetLightMode(on));
    }

    pub fn set_show_logos(&self, on: bool) {
        self.rt.update_settings(|s| s.show_logos = on);
    }

    pub fn set_show_preview(&self, on: bool) {
        self.rt.update_settings(|s| s.show_preview = on);
    }

    /// Buffer inicial em ms (limitado a 50 000).
    pub fn set_buffer_ms(&self, ms: u32) {
        self.rt
            .update_settings(|s| s.playback.buffer_ms = ms.min(iptv_core::playback::MAX_BUFFER_MS));
    }

    pub fn set_audio_passthrough(&self, on: bool) {
        self.rt
            .update_settings(|s| s.playback.audio_passthrough = on);
    }

    pub fn set_sw_audio_decoder(&self, on: bool) {
        self.rt
            .update_settings(|s| s.playback.sw_audio_decoder = on);
    }

    pub fn set_epg_shift_hours(&self, hours: f64) {
        self.rt
            .update_settings(|s| s.epg_shift_hours = hours.clamp(-24.0, 24.0));
    }

    /// Hosts com HTTP simples liberados além das fontes (ex.: servidor de EPG).
    pub fn set_allowed_cleartext_hosts(&self, hosts: Vec<String>) {
        self.rt
            .update_settings(|s| s.allowed_cleartext_hosts = hosts);
    }

    // ---------------------------------------------------------- exportar / importar

    /// JSON de configuração (fontes sem senha + preferências + áudio não neutro por perfil).
    pub fn export_config(&self) -> Res<String> {
        let s = self.rt.snapshot();
        let audio = self.rt.read(|st| st.audio_prefs_by_profile())?;
        Ok(export_json(&ConfigExport::new(&s.sources, s.settings.to_preferences()).with_audio(audio)))
    }

    /// Importa o JSON exportado: cadastra as fontes (sem senha) e aplica as preferências.
    pub fn import_config(&self, json: String) -> Res<ImportReport> {
        self.import_config_with_sources(json).map(|(report, _)| report)
    }

    /// Cancela trabalhos e solta o ouvinte (chame ao encerrar o processo).
    pub fn shutdown(&self) {
        self.rt.set_listener(None);
        self.rt.cancel_all();
    }

    /// Espera os trabalhos em segundo plano terminarem (testes).
    pub fn wait_idle(&self, timeout_ms: u64) -> bool {
        let start = std::time::Instant::now();
        let deadline = std::time::Duration::from_millis(timeout_ms);
        if !self.rt.wait_idle(deadline) {
            return false;
        }
        self.ensure_versions_bg();
        let rem = deadline.saturating_sub(start.elapsed());
        let (lock_bg, cv) = &*self.versions_cond;
        let mut guard = lock_bg.lock().unwrap_or_else(|e| e.into_inner());
        let wait_start = std::time::Instant::now();
        while *guard > 0 {
            let left = rem.saturating_sub(wait_start.elapsed());
            if left.is_zero() {
                return false;
            }
            let (g, res) = cv.wait_timeout(guard, left).unwrap_or_else(|e| e.into_inner());
            guard = g;
            if res.timed_out() && *guard > 0 {
                return false;
            }
        }
        true
    }
}

impl Engine {
    fn set_favorites_batch_with_access(&self, items: Vec<FavoriteRef>, on: bool, ticket: Option<u64>) -> Res<()> {
        let _guard = self.rt.profile_guard();
        if ticket.is_some_and(|ticket| !self.rt.access_ticket_valid(ticket)) {
            return Err(FfiError::Invalid { detail: "acesso alterado".into() });
        }
        let pid = self.profile_id();
        self.rt.write(|st| {
            if items.iter().any(|item| !Self::favorite_ref_allowed(st, pid, item)) { return Err(FfiError::Invalid { detail: "item indisponível".into() }); }
            let refs: Vec<_> = items.into_iter().map(|i| (i.source_id, i.kind.store_kind(), i.item_id)).collect();
            st.set_favorites_batch(pid, &refs, on)?;
            Ok(())
        })
    }

    /// Casco web fino: desbloqueia a categoria com a sessão já liberada pelo PIN (a página não reenvia o PIN).
    #[allow(dead_code)]
    pub(crate) fn unlock_category_session(&self, kind: MediaKind, category_id: &str) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(false, access_gate)?;
        let ck = kind.store_kind();
        self.rt.write(|st| {
            let mut updated = 0usize;
            for src in st.sources()? {
                match st.unlock_category_authorized(&src.id, ck, category_id) {
                    Ok(()) => updated += 1,
                    Err(iptv_store::StoreError::NotFound(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            if updated == 0 {
                return Err(iptv_store::StoreError::NotFound(format!("categoria {category_id}")));
            }
            Ok(())
        })?;
        access_change.changed = true;
        self.forget_web_caches();
        Ok(())
    }

    /// Casco web fino: bloqueia ou desbloqueia pares explícitos `(fonte, tipo, id cru)` em todas as fontes cadastradas.
    pub(crate) fn web_set_category_locked_targets(&self, targets: &[(String, CategoryKind, String)], lock_it: bool) -> Res<()> {
        let access_gate = lock(&self.access_gate);
        let mut access_change = self.begin_access_change(lock_it, access_gate)?;
        self.rt.write(|st| {
            for (src, ck, raw) in targets {
                if lock_it {
                    st.lock_category(src, *ck, raw)?;
                } else {
                    st.unlock_category_authorized(src, *ck, raw)?;
                }
            }
            Ok::<_, iptv_store::StoreError>(())
        })?;
        access_change.changed = true;
        Ok(())
    }

    pub(crate) fn bump_recommendation_revision(&self) {
        self.recommendation_revision.fetch_add(1, Ordering::SeqCst);
    }

    /// Casco web fino: sessão bloqueada ou liberada invalida os tickets de reprodução em voo.
    pub(crate) fn web_access_changed(&self) {
        self.bump_recommendation_revision();
        let access_gate = lock(&self.access_gate);
        if let Ok(mut change) = self.begin_access_change(true, access_gate) {
            change.changed = true;
        }
    }

    /// Item de "continuar assistindo" de uma linha de progresso (`None` se o item sumiu ou o perfil não o vê).
    fn continue_item(st: &Store, pid: i64, r: &iptv_store::RecentItem, include_locked: bool) -> Result<Option<MediaItem>, iptv_store::StoreError> {
        Ok(match r.kind {
            CategoryKind::Vod => {
                let Some(v) = st.vod(&r.source_id, &r.item_key)? else { return Ok(None) };
                if !Self::category_allowed(st, pid, &r.source_id, CategoryKind::Vod, v.category_id.as_deref()) { return Ok(None); }
                if let Some(cat) = v.category_id.as_deref().filter(|_| !include_locked) { if st.is_locked(&r.source_id, CategoryKind::Vod, cat)? { return Ok(None); } }
                Some(MediaItem::from_vod(v, false, r.position_secs))
            }
            CategoryKind::Series => {
                let Some(e) = st.episode(&r.source_id, &r.item_key)? else { return Ok(None) };
                let series = st.series(&r.source_id, &e.series_id)?;
                if !series.as_ref().map_or(!st.child_policy(pid)?.child, |s| Self::category_allowed(st, pid, &r.source_id, CategoryKind::Series, s.category_id.as_deref())) { return Ok(None); }
                if let Some(cat) = series.as_ref().and_then(|s| s.category_id.as_deref()).filter(|_| !include_locked) { if st.is_locked(&r.source_id, CategoryKind::Series, cat)? { return Ok(None); } }
                let mut m = MediaItem::from_episode(e, &r.source_id, r.position_secs);
                if let Some(s) = series {
                    m.subtitle = Some(s.title);
                    m.image = s.cover;
                }
                Some(m)
            }
            CategoryKind::Live => None,
        })
    }

    /// Importação compartilhada com a fachada web: devolve também a lista de fontes para o efeito `config_imported`.
    pub(crate) fn import_config_with_sources(&self, json: String) -> Res<(ImportReport, Vec<serde_json::Value>)> {
        let cfg = import_json(&json).map_err(|e| FfiError::Invalid {
            detail: e.to_string(),
        })?;
        for source in &cfg.sources {
            self.source_restored(&source.id)?;
        }
        let (report, imported, _) = self.import_config_doc(cfg, false)?;
        Ok((report, imported))
    }

    const CLOUD_BACKUP_CODE_KEY: &'static str = "cloud_backup:code";

    pub(crate) fn authorize_main_profile_pin(&self, pin: &str) -> Res<()> {
        self.require_sensitive()?;
        if !self.verify_main_profile_pin_inner(pin)? {
            return Err(FfiError::WrongPin);
        }
        Ok(())
    }

    pub(crate) fn cloud_backup_has_code(&self) -> bool {
        self.rt
            .secrets()
            .get(Self::CLOUD_BACKUP_CODE_KEY)
            .ok()
            .flatten()
            .is_some_and(|c| !c.trim().is_empty())
    }

    pub(crate) fn cloud_backup_saved_code(&self, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        Ok(self
            .rt
            .secrets()
            .get(Self::CLOUD_BACKUP_CODE_KEY)
            .map_err(|e| FfiError::Store { detail: e.to_string() })?
            .unwrap_or_default())
    }

    pub(crate) fn cloud_backup_forget_code(&self, id: &str, pin: &str) -> Res<bool> {
        self.authorize_main_profile_pin(pin)?;
        let Some(cur) = self
            .rt
            .secrets()
            .get(Self::CLOUD_BACKUP_CODE_KEY)
            .map_err(|e| FfiError::Store { detail: e.to_string() })?
        else {
            return Ok(false);
        };
        if !id.is_empty() {
            let Ok(parsed) = cloud_backup::parse_backup_code(&cur) else {
                return Ok(false);
            };
            if parsed.id != id {
                return Ok(false);
            }
        }
        self.rt
            .secrets()
            .delete(Self::CLOUD_BACKUP_CODE_KEY)
            .map_err(|e| FfiError::Store { detail: e.to_string() })?;
        Ok(true)
    }

    pub(crate) fn cloud_backup_token_json(&self, code: &str, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let from_vault = code.trim().is_empty();
        let effective = if from_vault {
            self.rt
                .secrets()
                .get(Self::CLOUD_BACKUP_CODE_KEY)
                .map_err(|e| FfiError::Store { detail: e.to_string() })?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| FfiError::Invalid {
                    detail: "nenhum código de backup salvo".into(),
                })?
        } else {
            code.to_string()
        };
        let (id, token, formatted) = cloud_backup::derive_write_token(&effective).map_err(|e| FfiError::Invalid {
            detail: e.to_string(),
        })?;
        Ok(serde_json::json!({
            "id": id,
            "token": &*token,
            "code": if from_vault { "" } else { formatted.as_str() },
        })
        .to_string())
    }

    pub(crate) fn cloud_backup_seal_json(&self, code: &str, player_prefs_json: &str, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let from_vault = code.trim().is_empty();
        let effective = if from_vault {
            self.rt
                .secrets()
                .get(Self::CLOUD_BACKUP_CODE_KEY)
                .map_err(|e| FfiError::Store { detail: e.to_string() })?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| FfiError::Invalid {
                    detail: "nenhum código de backup salvo".into(),
                })?
        } else {
            code.to_string()
        };
        let s = self.rt.snapshot();
        let audio = self.rt.read(|st| st.audio_prefs_by_profile())?;
        let player_prefs: Option<serde_json::Value> = if player_prefs_json.trim().is_empty() {
            None
        } else {
            Some(serde_json::from_str(player_prefs_json).map_err(|e| FfiError::Invalid {
                detail: format!("preferências inválidas: {e}"),
            })?)
        };
        let cfg = ConfigExport::new_with_secrets(&s.sources, s.settings.to_preferences(), |src| {
            let key = src
                .secret_ref
                .clone()
                .unwrap_or_else(|| secret_key_for_source(&src.id));
            self.rt.secrets().get(&key).ok().flatten()
        })
        .with_audio(audio)
        .with_player_prefs(player_prefs);
        let json = export_json(&cfg);
        let raw = cloud_backup::seal_backup_json(&effective, json.as_bytes()).map_err(|e| FfiError::Invalid {
            detail: e.to_string(),
        })?;
        let mut parsed: serde_json::Value = serde_json::from_str(&raw).map_err(|e| FfiError::Invalid {
            detail: e.to_string(),
        })?;
        if !from_vault {
            if let Some(saved) = parsed.get("code").and_then(serde_json::Value::as_str) {
                self.rt
                    .secrets()
                    .set(Self::CLOUD_BACKUP_CODE_KEY, saved)
                    .map_err(|e| FfiError::Store { detail: e.to_string() })?;
            }
        } else if let Some(obj) = parsed.as_object_mut() {
            // Na atualização em segundo plano do Android, o código fica só no Keystore.
            obj.insert("code".into(), serde_json::Value::String(String::new()));
        }
        Ok(parsed.to_string())
    }

    pub(crate) fn cloud_backup_open_json(&self, code: &str, blob_b64: &str, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let bytes = cloud_backup::open_backup_base64(code, blob_b64).map_err(|e| FfiError::Invalid {
            detail: e.to_string(),
        })?;
        let text = std::str::from_utf8(&bytes).map_err(|_| FfiError::Invalid {
            detail: "backup inválido (UTF-8)".into(),
        })?;
        let cfg = import_json(text).map_err(|e| FfiError::Invalid {
            detail: e.to_string(),
        })?;
        let (_report, imported, player_prefs) = self.import_config_doc(cfg, true)?;
        self.forget_web_caches();
        Ok(serde_json::json!({
            "effects": [{"type": "config_imported", "sources": imported}],
            "player_prefs": player_prefs,
        })
        .to_string())
    }

    const ACCOUNT_SESSION_KEY: &'static str = "account:session";

    fn load_account_vault(&self) -> Res<Option<AccountSessionVault>> {
        let raw = self
            .rt
            .secrets()
            .get(Self::ACCOUNT_SESSION_KEY)
            .map_err(|e| FfiError::Store { detail: e.to_string() })?;
        let Some(text) = raw.filter(|s| !s.trim().is_empty()) else {
            return Ok(None);
        };
        AccountSessionVault::from_json_str(&text)
            .map(Some)
            .map_err(|e| FfiError::Store { detail: format!("sessão de conta inválida: {e}") })
    }

    fn save_account_vault(&self, v: &AccountSessionVault) -> Res<()> {
        let text = v.to_json_string();
        self.rt
            .secrets()
            .set(Self::ACCOUNT_SESSION_KEY, &text)
            .map_err(|e| FfiError::Store { detail: e.to_string() })
    }

    pub(crate) fn account_has_session(&self) -> bool {
        self.load_account_vault()
            .ok()
            .flatten()
            .is_some_and(|v| !v.account_id.is_empty() && !v.write_token.is_empty() && !v.dek_b64.is_empty() && !v.device_id.is_empty())
    }

    pub(crate) fn account_session_info_json(&self) -> Res<String> {
        let Some(v) = self.load_account_vault()? else {
            return Ok(serde_json::json!({"connected": false}).to_string());
        };
        let connected = !v.account_id.is_empty() && !v.write_token.is_empty() && !v.dek_b64.is_empty() && !v.device_id.is_empty();
        Ok(serde_json::json!({
            "connected": connected,
            "account_id": if connected { v.account_id.as_str() } else { "" },
            "device_id": v.device_id,
            "device_name": v.device_name,
            "username_display": v.username_display,
            "logical_clock": v.logical_clock,
            "max_seen_clock": v.max_seen_clock,
            "last_synced_version": v.last_synced_version,
            "dirty": v.dirty,
            "last_sync_at": v.last_sync_at,
        })
        .to_string())
    }

    pub(crate) fn account_session_auth_json(&self, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let Some(v) = self.load_account_vault()? else {
            return Err(FfiError::Invalid { detail: "conta não conectada".into() });
        };
        if v.account_id.is_empty() || v.write_token.is_empty() || v.dek_b64.is_empty() {
            return Err(FfiError::Invalid { detail: "conta não conectada".into() });
        }
        Ok(serde_json::json!({
            "account_id": v.account_id,
            "write_token": v.write_token,
            "device_id": v.device_id,
            "device_name": v.device_name,
            "username_display": v.username_display,
            "logical_clock": v.logical_clock,
            "max_seen_clock": v.max_seen_clock,
            "last_synced_version": v.last_synced_version,
            "dirty": v.dirty,
            "last_sync_at": v.last_sync_at,
        })
        .to_string())
    }

    pub(crate) fn account_session_update_json(&self, patch_json: &str, pin: &str) -> Res<()> {
        self.authorize_main_profile_pin(pin)?;
        let mut v = self.load_account_vault()?.unwrap_or_default();
        let patch: serde_json::Value = serde_json::from_str(patch_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        if let Some(s) = patch.get("device_name").and_then(|x| x.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                v.device_name = trimmed.to_string();
            }
        }
        if let Some(s) = patch.get("account_id").and_then(|x| x.as_str()) {
            v.account_id = s.to_string();
        }
        if let Some(s) = patch.get("write_token").and_then(|x| x.as_str()) {
            v.write_token = s.to_string();
        }
        if let Some(s) = patch.get("device_id").and_then(|x| x.as_str()) {
            v.device_id = s.trim().to_string();
        }
        if let Some(s) = patch.get("username_display").and_then(|x| x.as_str()) {
            v.username_display = s.trim().to_string();
        }
        if let Some(c) = patch.get("logical_clock").and_then(|x| x.as_u64()) {
            v.logical_clock = c;
            v.max_seen_clock = v.max_seen_clock.max(c);
        }
        if let Some(m) = patch.get("max_seen_clock").and_then(|x| x.as_u64()) {
            v.max_seen_clock = m;
        }
        if let Some(ver) = patch.get("last_synced_version").and_then(|x| x.as_u64()) {
            v.last_synced_version = ver;
        }
        if let Some(b) = patch.get("dirty").and_then(|x| x.as_bool()) {
            v.dirty = b;
        }
        if let Some(ts) = patch.get("last_sync_at").and_then(|x| x.as_i64()) {
            v.last_sync_at = ts;
        }
        self.save_account_vault(&v)
    }

    pub(crate) fn account_session_mark_dirty(&self, dirty: bool) -> Res<()> {
        let Some(mut v) = self.load_account_vault()? else {
            return Ok(());
        };
        if v.account_id.is_empty() || v.device_id.is_empty() {
            return Ok(());
        }
        if dirty && v.dirty && v.max_seen_clock >= v.logical_clock {
            v.max_seen_clock = 0;
        }
        v.dirty = dirty;
        if dirty {
            v.logical_clock = v.logical_clock.saturating_add(1).max(1);
        }
        self.save_account_vault(&v)
    }

    /// O servidor aceitou a gravação: a conta criada ou o aparelho vinculado entram no cofre.
    pub(crate) fn account_session_commit(&self, pin: &str) -> Res<()> {
        self.authorize_main_profile_pin(pin)?;
        // a pendência só sai depois de gravada: se o cofre falhar, dá para repetir
        let mut pending = lock(&self.pending_account);
        match pending.as_ref() {
            Some(PendingAccount::Created(v)) => self.save_account_vault(v)?,
            Some(PendingAccount::Device { id, name }) => {
                let mut v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
                v.device_id = id.clone();
                v.device_name = name.clone();
                v.logical_clock = v.logical_clock.max(1);
                self.save_account_vault(&v)?;
            }
            None => {}
        }
        *pending = None;
        Ok(())
    }

    pub(crate) fn account_session_clear(&self, pin: &str) -> Res<bool> {
        self.authorize_main_profile_pin(pin)?;
        self.clear_deletion_ledger()?;
        *lock(&self.pending_account) = None;
        self.rt
            .secrets()
            .delete(Self::ACCOUNT_SESSION_KEY)
            .map_err(|e| FfiError::Store { detail: e.to_string() })?;
        Ok(true)
    }

    pub(crate) fn account_tv_create_json(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
        now_secs: i64,
        pin: &str,
    ) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let clean_name = device_name.trim();
        if clean_name.is_empty() {
            return Err(FfiError::Invalid { detail: "nome do aparelho obrigatório".into() });
        }
        let norm_user = account::normalize_username(username).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        account::require_strong_password(password, Some(username)).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let auth = account::derive_account_keys(username, password).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let recovery_code = account::generate_recovery_code();
        let rec = account::derive_recovery_keys(&recovery_code).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let dek = account::generate_dek();
        let device_id = account::generate_drawer_id();
        let index = account::AccountIndex {
            v: 1,
            devices: vec![account::AccountDevice {
                id: device_id.clone(),
                name: clean_name.to_string(),
                created_at: now_secs,
                last_sync_at: now_secs,
            }],
        };
        let envelope = account::create_account_envelope(&auth, &rec, &dek, &index).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let dek_b64 = account::encode_dek_b64(&dek);
        *lock(&self.pending_account) = Some(PendingAccount::Created(AccountSessionVault {
            account_id: auth.account_id.clone(),
            write_token: (*auth.write_token).to_string(),
            dek_b64: (*dek_b64).to_string(),
            device_id: device_id.clone(),
            device_name: clean_name.to_string(),
            username_display: norm_user,
            logical_clock: 1,
            max_seen_clock: 1,
            last_synced_version: 0,
            dirty: false,
            last_sync_at: now_secs,
        }));
        Ok(serde_json::json!({
            "account_id": auth.account_id,
            "write_token": &*auth.write_token,
            "recovery_code": recovery_code,
            "recovery_id": rec.recovery_id,
            "recovery_token": &*rec.write_token,
            "device_id": device_id,
            "device_name": clean_name,
            "envelope": envelope,
            "index": index,
        })
        .to_string())
    }

    pub(crate) fn account_tv_unlock_json(
        &self,
        username: &str,
        password: &str,
        envelope_json: &str,
        pin: &str,
    ) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let norm_user = account::normalize_username(username).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let auth = account::derive_account_keys(username, password).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let (dek, index) = account::open_envelope_with_password(&auth, &env).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let dek_b64 = account::encode_dek_b64(&dek);
        // entrar de novo começa um registro de exclusões vazio
        self.clear_deletion_ledger()?;
        self.save_account_vault(&AccountSessionVault {
            account_id: auth.account_id.clone(),
            write_token: (*auth.write_token).to_string(),
            dek_b64: (*dek_b64).to_string(),
            device_id: String::new(),
            device_name: String::new(),
            username_display: norm_user,
            logical_clock: 1,
            max_seen_clock: 0,
            last_synced_version: 0,
            dirty: false,
            last_sync_at: 0,
        })?;
        Ok(serde_json::json!({
            "account_id": auth.account_id,
            "write_token": &*auth.write_token,
            "index": index,
            "envelope": env,
        })
        .to_string())
    }

    pub(crate) fn account_tv_unlock_recovery_json(
        &self,
        code: &str,
        envelope_json: &str,
        pin: &str,
    ) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let rec = account::derive_recovery_keys(code).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let (dek, index) = account::open_envelope_with_recovery(&rec, &env).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let dek_b64 = account::encode_dek_b64(&dek);
        let mut vault = self.load_account_vault()?.unwrap_or_default();
        vault.dek_b64 = (*dek_b64).to_string();
        // entrar de novo começa um registro de exclusões vazio
        self.clear_deletion_ledger()?;
        self.save_account_vault(&vault)?;
        Ok(serde_json::json!({
            "recovery_id": rec.recovery_id,
            "recovery_token": &*rec.write_token,
            "formatted_code": rec.formatted_code,
            "index": index,
            "envelope": env,
        })
        .to_string())
    }

    pub(crate) fn account_tv_bind_device_json(
        &self,
        envelope_json: &str,
        device_id: &str,
        device_name: &str,
        now_secs: i64,
        pin: &str,
    ) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let mut index = account::open_index(&dek, &env.index).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let clean_name = device_name.trim();
        if clean_name.is_empty() {
            return Err(FfiError::Invalid { detail: "nome do aparelho obrigatório".into() });
        }
        let effective_id = if device_id.trim().is_empty() {
            account::generate_drawer_id()
        } else {
            device_id.trim().to_string()
        };
        if let Some(d) = index.devices.iter_mut().find(|d| d.id == effective_id) {
            d.name = clean_name.to_string();
            // zero: só escolhendo o aparelho, a TV ainda não aplicou o conteúdo dele
            if now_secs > 0 {
                d.last_sync_at = now_secs;
            }
        } else {
            index.devices.push(account::AccountDevice {
                id: effective_id.clone(),
                name: clean_name.to_string(),
                created_at: now_secs,
                last_sync_at: now_secs,
            });
        }
        let next_env = account::update_envelope_index(&env, &dek, &index).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        *lock(&self.pending_account) = Some(PendingAccount::Device { id: effective_id.clone(), name: clean_name.to_string() });
        Ok(serde_json::json!({
            "envelope": next_env,
            "index": index,
            "device_id": effective_id,
            "device_name": clean_name,
        })
        .to_string())
    }

    pub(crate) fn account_seal_index_json(&self, envelope_json: &str, index_json: &str, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let index: account::AccountIndex = serde_json::from_str(index_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let next_env = account::update_envelope_index(&env, &dek, &index).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        serde_json::to_string(&next_env).map_err(|e| FfiError::Invalid { detail: e.to_string() })
    }

    fn export_ffi_drawer_profiles(&self) -> Res<Vec<account::DrawerProfile>> {
        self.rt.read(|st| -> Res<Vec<account::DrawerProfile>> {
            let profiles = st.profiles()?;
            let audio_map: HashMap<String, iptv_core::audio::AudioPrefs> = st.audio_prefs_by_profile()?.into_iter().collect();
            let mut out = Vec::with_capacity(profiles.len());
            for p in profiles {
                let policy = st.child_policy(p.id)?;
                let ask_pin_on_open = st.profile_pin_on_open(p.id).unwrap_or(true);
                let raw_favs = st.list_profile_favorites(p.id)?;
                let favorites = raw_favs
                    .into_iter()
                    .map(|(source_id, kind, id)| account::DrawerProfileFavorite {
                        source_id,
                        kind,
                        id,
                        name: None,
                    })
                    .collect();
                out.push(account::DrawerProfile {
                    id: p.id.to_string(),
                    gid: None,
                    name: p.name.clone(),
                    child: policy.child,
                    ask_pin_on_open,
                    avatar: p.avatar,
                    audio: audio_map.get(&p.name).copied(),
                    favorites,
                    favorites_cleared: false,
                });
            }
            Ok(out)
        })
    }

    /// Registro ligado ao aparelho da conta conectada: sem conta, ou em outro aparelho, começa vazio.
    fn deletion_ledger(&self) -> Res<account::DeletionLedger> {
        let mut ledger: account::DeletionLedger = self
            .rt
            .read(|st| st.get_setting(SETTING_ACCOUNT_DELETIONS))?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let owner = self.load_account_vault()?.map(|v| v.device_id).unwrap_or_default();
        ledger.bind(&owner);
        Ok(ledger)
    }

    fn clear_deletion_ledger(&self) -> Res<()> {
        self.save_deletion_ledger(&account::DeletionLedger::default())
    }

    fn save_deletion_ledger(&self, ledger: &account::DeletionLedger) -> Res<()> {
        let raw = serde_json::to_string(ledger).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        self.rt.write(|st| st.set_setting(SETTING_ACCOUNT_DELETIONS, &raw))?;
        Ok(())
    }

    fn record_deletion(&self, kind: account::DeletionKind, id: &str, gid: Option<&str>, name: &str) -> Res<()> {
        let mut ledger = self.deletion_ledger()?;
        ledger.record(kind, id, gid, name, unix_now());
        self.save_deletion_ledger(&ledger)
    }

    /// A lista foi criada de novo aqui: a marca antiga do mesmo id deixa de valer.
    pub(crate) fn source_restored(&self, source_id: &str) -> Res<()> {
        let mut ledger = self.deletion_ledger()?;
        ledger.restored(account::DeletionKind::Source, source_id);
        self.save_deletion_ledger(&ledger)
    }

    fn profile_gid(&self, id: i64) -> Res<String> {
        let fresh = account::generate_drawer_id();
        Ok(self.rt.write(|st| st.profile_gid(id, &fresh))?)
    }

    pub(crate) fn record_source_deletion(&self, source_id: &str) -> Res<()> {
        match self.rt.snapshot().sources.iter().find(|s| s.id == source_id) {
            Some(source) => self.record_deletion(account::DeletionKind::Source, source_id, None, &source.name),
            None => Ok(()),
        }
    }

    pub(crate) fn account_deletions_published(&self) -> Res<()> {
        let mut ledger = self.deletion_ledger()?;
        ledger.mark_published();
        self.save_deletion_ledger(&ledger)
    }

    fn deletion_views(&self) -> Res<DeletionViews> {
        let sources = self.rt.snapshot().sources.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        let mut gids = HashMap::new();
        for p in self.rt.read(|st| st.profiles())? {
            gids.insert(p.id, self.profile_gid(p.id)?);
        }
        let profiles = self.rt.read(|st| -> Res<Vec<account::LocalProfileView>> {
            let mut out = Vec::new();
            for p in st.profiles()? {
                out.push(account::LocalProfileView {
                    id: p.id.to_string(),
                    gid: gids.get(&p.id).cloned().unwrap_or_default(),
                    child: st.child_policy(p.id)?.child,
                    has_pin: st.has_profile_pin(p.id)?,
                    has_recordings: !st.recording_paths_for_profile(p.id)?.is_empty(),
                    name: p.name,
                });
            }
            Ok(out)
        })?;
        let default_id = DEFAULT_PROFILE_ID.to_string();
        let main = profiles.iter().find(|p| p.id == default_id).or_else(|| profiles.first()).map_or(default_id.clone(), |p| p.id.clone());
        Ok(DeletionViews { sources, profiles, active: self.profile_id().to_string(), main })
    }

    /// Tira do que chegou o que foi apagado aqui (ou já está marcado e não existe aqui). Devolve se algo que
    /// a conta não sabe que foi apagado ficou de fora.
    /// Trabalha sobre uma cópia do registro: nada é gravado se a importação não terminar.
    fn drop_deleted_items(&self, ledger: &mut account::DeletionLedger, payload: &mut account::DrawerPayload) -> Res<bool> {
        let views = self.deletion_views()?;
        // na primeira sincronização deste aparelho nada apagado aqui barra o que a conta traz
        if self.load_account_vault()?.is_some_and(|v| v.last_synced_version == 0) {
            ledger.mark_published();
        }
        ledger.reconcile(payload);
        let marks = payload.deletions.clone();
        let mut unknown = false;
        payload.config.sources.retain(|s| {
            let local = ledger.blocks_source(&s.id);
            unknown |= local;
            !local && (!marks.iter().any(|m| m.matches_source(&s.id)) || views.sources.iter().any(|(id, _)| *id == s.id))
        });
        payload.profiles.retain(|p| {
            let local = ledger.blocks_profile(p);
            unknown |= local;
            let here = views.profiles.iter().any(|v| ledger.is_local_profile(v, p));
            !local && (!marks.iter().any(|m| m.matches_profile(p)) || here)
        });
        Ok(unknown)
    }

    /// Perfil daqui que a gaveta descreve: pela identidade global e, sem ela, pelo nome (nunca pelo id numérico).
    fn find_drawer_profile(
        &self,
        ledger: &account::DeletionLedger,
        existing: &[iptv_store::Profile],
        dp: &account::DrawerProfile,
    ) -> Res<Option<i64>> {
        if let Some(gid) = dp.gid.as_deref() {
            let alias = ledger.alias_of(gid);
            for p in existing {
                if self.profile_gid(p.id)? == gid || alias == Some(&p.id.to_string()) {
                    return Ok(Some(p.id));
                }
            }
        }
        let named = existing.iter().find(|p| p.name.eq_ignore_ascii_case(dp.name.trim()));
        let main = || existing.iter().find(|p| p.id == DEFAULT_PROFILE_ID && account::same_untouched_main(dp, &p.name));
        Ok(named.or_else(main).map(|p| p.id))
    }

    fn apply_ffi_drawer_profiles(&self, ledger: &mut account::DeletionLedger, incoming: &[account::DrawerProfile]) -> Res<()> {
        if incoming.is_empty() {
            return Ok(());
        }
        let existing = self.rt.read(|st| st.profiles())?;
        for dp in incoming {
            let name = dp.name.trim();
            if name.is_empty() {
                continue;
            }
            let pid = if let Some(found) = self.find_drawer_profile(ledger, &existing, dp)? {
                if let Some(incoming) = dp.gid.as_deref() {
                    let local = self.profile_gid(found)?;
                    let kept = ledger.unify_gid(&found.to_string(), &local, incoming);
                    if kept != local {
                        self.rt.write(|st| st.set_profile_gid(found, &kept))?;
                    }
                }
                found
            } else {
                let id = self.rt.write(|st| st.add_profile(name))?;
                if let Some(gid) = dp.gid.as_deref() {
                    self.rt.write(|st| st.set_profile_gid(id, gid))?;
                }
                id
            };
            ledger.alias(dp.id.trim(), &pid.to_string());
            // Sincronização é monotônica: só restringe (adulto -> infantil), nunca libera.
            if dp.child {
                self.rt.write(|st| st.restrict_profile_to_child(pid))?;
            }
            if let Some(av) = &dp.avatar {
                if av.valid() {
                    let _ = self.rt.write(|st| st.set_profile_avatar(pid, av));
                }
            }
            if let Some(audio) = dp.audio {
                match self.store_audio_prefs(pid, audio) {
                    Ok(()) | Err(FfiError::WrongPin) | Err(FfiError::Locked) => {}
                    Err(e) => return Err(e),
                }
            }
            // vazio sem a marca é "sem informação": os favoritos do aparelho ficam
            if dp.favorites.is_empty() && !dp.favorites_cleared {
                continue;
            }
            let items: Vec<(String, CategoryKind, String)> = dp
                .favorites
                .iter()
                .filter_map(|f| {
                    let kind = match f.kind.as_str() {
                        "live" => Some(CategoryKind::Live),
                        "vod" | "movie" | "movies" => Some(CategoryKind::Vod),
                        "series" => Some(CategoryKind::Series),
                        _ => None,
                    }?;
                    if f.source_id.is_empty() || f.id.is_empty() {
                        None
                    } else {
                        Some((f.source_id.clone(), kind, f.id.clone()))
                    }
                })
                .collect();
            // a conta ainda pode trazer o id que a lista tinha antes
            let items: Vec<(String, CategoryKind, String)> = self.rt.read(|st| {
                items.into_iter().map(|(source, kind, id)| st.current_item_id(&source, kind, &id).map(|id| (source, kind, id))).collect::<std::result::Result<_, _>>()
            })?;
            self.rt.write(|st| st.replace_profile_favorites(pid, &items))?;
        }
        Ok(())
    }

    pub(crate) fn account_tv_seal_drawer_json(
        &self,
        player_prefs_json: &str,
        logical_clock: u64,
        updated_at: i64,
        pin: &str,
    ) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        if v.device_id.is_empty() {
            return Err(FfiError::Invalid { detail: "aparelho sem identificador".into() });
        }
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let s = self.rt.snapshot();
        let audio = self.rt.read(|st| st.audio_prefs_by_profile())?;
        let player_prefs: Option<serde_json::Value> = if player_prefs_json.trim().is_empty() {
            None
        } else {
            Some(serde_json::from_str(player_prefs_json).map_err(|e| FfiError::Invalid { detail: format!("preferências inválidas: {e}") })?)
        };
        let config = ConfigExport::new_with_secrets(&s.sources, s.settings.to_preferences(), |src| {
            let key = src.secret_ref.clone().unwrap_or_else(|| secret_key_for_source(&src.id));
            self.rt.secrets().get(&key).ok().flatten()
        })
        .with_audio(audio)
        .with_player_prefs(player_prefs);
        let mut profiles = self.export_ffi_drawer_profiles()?;
        for p in &mut profiles {
            if let Ok(id) = p.id.parse() {
                p.gid = Some(self.profile_gid(id)?);
            }
        }
        let deletions = self.deletion_ledger()?.export(&self.deletion_views()?.context(), updated_at);
        let eff_clock = if logical_clock > 0 { logical_clock } else { v.logical_clock.max(1) };
        let payload = account::DrawerPayload {
            v: 1,
            device_id: v.device_id.clone(),
            device_name: v.device_name.clone(),
            logical_clock: eff_clock,
            updated_at,
            config,
            profiles,
            deletions,
        };
        let blob_b64 = account::seal_drawer_base64(&dek, &v.device_id, &payload).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        // a gaveta em claro tem as senhas das listas: a página só recebe o texto cifrado
        Ok(serde_json::json!({ "blob_b64": blob_b64 }).to_string())
    }

    pub(crate) fn account_tv_preview_drawer_json(&self, drawer_id: &str, blob_b64: &str, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let mut payload = account::open_drawer_base64(&dek, drawer_id, blob_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let mut ledger = self.deletion_ledger()?;
        self.drop_deleted_items(&mut ledger, &mut payload)?;
        let deletions = ledger.plan(&payload.deletions, payload.updated_at, &self.deletion_views()?.context());
        let cur_sources: HashSet<String> = self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        let added = payload.config.sources.iter().filter(|s| s.kind != SourceKind::M3uFile && !cur_sources.contains(&s.id)).count();
        let updated = payload.config.sources.iter().filter(|s| s.kind != SourceKind::M3uFile && cur_sources.contains(&s.id)).count();
        let fav_count: usize = payload.profiles.iter().map(|p| p.favorites.len()).sum();
        let cur_profiles = self.rt.read(|st| st.profiles())?;
        let mut child_restrictions_added: Vec<String> = Vec::new();
        let mut child_unlock_ignored: Vec<String> = Vec::new();
        let mut pin_profiles_unchanged: Vec<String> = Vec::new();
        for dp in &payload.profiles {
            let name = dp.name.trim();
            if name.is_empty() {
                continue;
            }
            let found = self.find_drawer_profile(&ledger, &cur_profiles, dp)?;
            if let Some(existing) = cur_profiles.iter().find(|p| found == Some(p.id)) {
                let cur_child = self.rt.read(|st| st.child_policy(existing.id)).map(|c| c.child).unwrap_or(false);
                if dp.child && !cur_child {
                    child_restrictions_added.push(existing.name.clone());
                } else if !dp.child && cur_child {
                    child_unlock_ignored.push(existing.name.clone());
                }
                if self.rt.read(|st| st.has_profile_pin(existing.id)).unwrap_or(false) {
                    pin_profiles_unchanged.push(existing.name.clone());
                }
            } else if dp.child {
                child_restrictions_added.push(name.to_string());
            }
        }
        Ok(serde_json::json!({
            "summary": {
                "device_id": payload.device_id,
                "device_name": payload.device_name,
                "logical_clock": payload.logical_clock,
                "updated_at": payload.updated_at,
                "sources_count": payload.config.sources.iter().filter(|s| s.kind != SourceKind::M3uFile).count(),
                "sources_added": added,
                "sources_updated": updated,
                "profiles_count": payload.profiles.len(),
                "favorites_count": fav_count,
                "child_restrictions_added": child_restrictions_added,
                "child_unlock_ignored": child_unlock_ignored,
                "pin_profiles_unchanged": pin_profiles_unchanged,
                "deletions": deletions,
            }
        })
        .to_string())
    }

    pub(crate) fn account_tv_apply_drawer_json(&self, drawer_id: &str, blob_b64: &str, pin: &str, decision: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let mut payload = account::open_drawer_base64(&dek, drawer_id, blob_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let mut ledger = self.deletion_ledger()?;
        let mut publish = self.drop_deleted_items(&mut ledger, &mut payload)?;
        // O plano é o da tela (antes de importar) e só o que foi mostrado é apagado.
        let views = self.deletion_views()?;
        let (delete, settled) = ledger.settle(
            &payload.deletions,
            payload.updated_at,
            &views.context(),
            &account::DeletionRequest::parse(decision),
            unix_now(),
        );
        publish |= settled;
        for item in &delete {
            match item.kind {
                account::DeletionKind::Source => payload.config.sources.retain(|s| s.id != item.id),
                account::DeletionKind::Profile => {
                    let gone = views.profiles.iter().find(|v| v.id == item.id);
                    payload.profiles.retain(|p| !gone.is_some_and(|v| ledger.is_local_profile(v, p)));
                }
            }
        }
        let (_report, imported, player_prefs) = self.import_config_doc(payload.config, true)?;
        self.apply_ffi_drawer_profiles(&mut ledger, &payload.profiles)?;
        let (mut deleted_sources, mut deleted_profiles) = (Vec::new(), Vec::new());
        for item in delete {
            match item.kind {
                account::DeletionKind::Source => {
                    self.remove_source(item.id.clone())?;
                    ledger.record(item.kind, &item.id, None, &item.name, unix_now());
                    deleted_sources.push(item.id);
                }
                account::DeletionKind::Profile => {
                    let id: i64 = item.id.parse().map_err(|_| FfiError::Invalid { detail: "perfil inexistente".into() })?;
                    let main: i64 = views.main.parse().unwrap_or(DEFAULT_PROFILE_ID);
                    let gid = self.profile_gid(id)?;
                    self.rt.write(|st| st.move_recordings(id, main))?;
                    self.rt.write(|st| st.remove_profile_confirmed(id))?;
                    ledger.record(item.kind, &item.id, Some(&gid), &item.name, unix_now());
                    deleted_profiles.push(item.id);
                }
            }
        }
        // só agora a resposta vale: se algo acima falhar, a pergunta volta
        self.save_deletion_ledger(&ledger)?;
        self.forget_web_caches();
        Ok(serde_json::json!({
            "effects": [{"type": "config_imported", "sources": imported}],
            "publish": publish,
            "deleted_sources": deleted_sources,
            "deleted_profiles": deleted_profiles,
            "player_prefs": player_prefs,
            "logical_clock": payload.logical_clock,
            "updated_at": payload.updated_at,
            "device_name": payload.device_name,
        })
        .to_string())
    }

    pub(crate) fn account_tv_rewrap_password_json(
        &self,
        envelope_json: &str,
        new_username: &str,
        new_password: &str,
        pin: &str,
    ) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        // nada é gravado aqui: o cofre só muda depois que o servidor confirma (`account_session_update`)
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        account::normalize_username(new_username).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        account::require_strong_password(new_password, Some(new_username)).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let new_auth = account::derive_account_keys(new_username, new_password).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let next_env = account::rewrap_envelope_password(&env, &dek, &new_auth).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        Ok(serde_json::json!({
            "new_account_id": new_auth.account_id,
            "new_write_token": &*new_auth.write_token,
            "envelope": next_env,
        })
        .to_string())
    }

    pub(crate) fn account_tv_rotate_recovery_json(&self, envelope_json: &str, pin: &str) -> Res<String> {
        self.authorize_main_profile_pin(pin)?;
        let v = self.load_account_vault()?.ok_or_else(|| FfiError::Invalid { detail: "conta não conectada".into() })?;
        let dek = account::decode_dek_b64(&v.dek_b64).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let recovery_code = account::generate_recovery_code();
        let rec = account::derive_recovery_keys(&recovery_code).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        let next_env = account::rewrap_envelope_recovery(&env, &dek, &rec).map_err(|e| FfiError::Invalid { detail: e.to_string() })?;
        Ok(serde_json::json!({
            "recovery_code": recovery_code,
            "new_recovery_id": rec.recovery_id,
            "new_recovery_token": &*rec.write_token,
            "envelope": next_env,
        })
        .to_string())
    }

    fn import_config_doc(
        &self,
        cfg: ConfigExport,
        restore_secrets: bool,
    ) -> Res<(ImportReport, Vec<serde_json::Value>, Option<serde_json::Value>)> {
        let access_gate = lock(&self.access_gate);
        self.require_sensitive()?;
        let mut access_change = self.begin_access_change(false, access_gate)?;
        let mut needing = Vec::new();
        let mut imported = Vec::new();
        let player_prefs = cfg.player_prefs.clone();
        let n = cfg.sources.len() as u32;
        self.rt
            .update_settings(|s| s.apply_preferences(&cfg.preferences));
        // áudio por perfil (casa pelo nome); ignora só recusa intencional de PIN/acesso, propaga erro de banco
        let profiles = self.rt.read(|st| st.profiles())?;
        for (id, prefs) in cfg.audio_for_profiles(profiles.iter().map(|p| (p.name.as_str(), p.id))) {
            match self.store_audio_prefs(id, prefs) {
                Ok(()) | Err(FfiError::WrongPin) | Err(FfiError::Locked) => {}
                Err(e) => return Err(e),
            }
        }
        for mut exported in cfg.sources {
            let secret = exported.secret.take().filter(|s| !s.is_empty());
            let mut needs = exported.secret_required;
            let mut src = exported.into_source();
            if src.kind == SourceKind::M3uFile {
                continue; // arquivos locais não são portáveis entre aparelhos
            }
            if src.kind == SourceKind::Xtream {
                let key = secret_key_for_source(&src.id);
                if restore_secrets {
                    if let Some(pass) = secret {
                        self.rt
                            .secrets()
                            .set(&key, &pass)
                            .map_err(|e| FfiError::Store {
                                detail: e.to_string(),
                            })?;
                        src.secret_ref = Some(key);
                        needs = false;
                    } else if needs {
                        src.secret_ref = Some(key);
                        needing.push(src.id.clone());
                    }
                } else if needs {
                    src.secret_ref = Some(key);
                    needing.push(src.id.clone());
                }
            }
            imported.push(serde_json::json!({"id": src.id, "secret_required": needs}));
            self.rt.dispatch(Action::AddSource(src));
        }
        access_change.changed = true;
        Ok((
            ImportReport {
                sources: n,
                sources_needing_password: needing,
            },
            imported,
            player_prefs,
        ))
    }

    /// Grava o áudio do perfil (neutro apaga o registro). Perfil com PIN só vale se for o ativo.
    fn store_audio_prefs(&self, id: i64, prefs: iptv_core::audio::AudioPrefs) -> Res<()> {
        if id != self.profile_id() && self.rt.read(|st| st.has_profile_pin(id))? { return Err(iptv_store::StoreError::WrongPin.into()); }
        self.rt.write(|st| st.set_audio_prefs(id, &prefs))?;
        Ok(())
    }
    fn after_source_added(&self) {
        let s = self.rt.snapshot();
        if s.screen == Screen::Onboarding
            && s.onboarding.step == iptv_app::onboarding::Step::AddSource
        {
            self.rt.dispatch(Action::OnboardingNext);
        }
    }
}

/// Preenche a nota do IMDb de filmes e séries (consulta pelo título; episódios e canais não têm).
fn with_imdb(st: &Store, mut m: MediaItem) -> MediaItem {
    let kind = match m.kind {
        MediaKind::Movie => RatingKind::Movie,
        MediaKind::Series => RatingKind::Series,
        _ => return m,
    };
    if let Ok(Some(r)) = st.imdb_for(kind, &m.title, m.year) {
        m.imdb_rating = Some(r.rating());
        m.imdb_votes = Some(r.votes);
        m.imdb_id = Some(r.imdb_id);
    } else {
        m.imdb_pending = st.imdb_is_queued(kind, &m.title, m.year);
    }
    m
}

#[derive(Hash, PartialEq, Eq, Clone)]
enum SeriesGroupKey {
    Title((CategoryKind, String, i32)),
    Raw(String, String),
}

#[derive(Hash, PartialEq, Eq)]
enum EpCoordKey {
    SeasonNum(u32, u32),
    Raw(String, String),
}

struct WatchedSeriesGroup {
    series: iptv_core::model::Series,
    latest_at: i64,
    latest_total: u32,
    eps: std::collections::HashSet<EpCoordKey>,
}

fn series_visible(
    st: &Store,
    pid: i64,
    source: &str,
    s: &iptv_core::model::Series,
    allow_locked: bool,
) -> bool {
    Engine::category_allowed(st, pid, source, CategoryKind::Series, s.category_id.as_deref())
        && (allow_locked
            || !s
                .category_id
                .as_deref()
                .is_some_and(|c| st.is_locked(source, CategoryKind::Series, c).unwrap_or(false)))
}

fn series_group_key(s: &iptv_core::model::Series) -> SeriesGroupKey {
    match iptv_core::versions::title_key(CategoryKind::Series, &s.title, None) {
        Some(k) => SeriesGroupKey::Title(k),
        None => SeriesGroupKey::Raw(s.source_id.clone(), s.id.clone()),
    }
}

fn collect_watched_series_groups(
    st: &Store,
    pid: i64,
    allow_locked: bool,
) -> Result<(HashMap<SeriesGroupKey, WatchedSeriesGroup>, Vec<SeriesGroupKey>), iptv_store::StoreError> {
    let mut series_cache: HashMap<(String, String), Option<iptv_core::model::Series>> = HashMap::new();
    let mut groups: HashMap<SeriesGroupKey, WatchedSeriesGroup> = HashMap::new();
    let mut order: Vec<SeriesGroupKey> = Vec::new();
    for (src, sid, season, number, ep_id, updated_at) in st.watched_episode_coords_all(pid)? {
        let cache_key = (src.clone(), sid.clone());
        let s_opt = if let Some(cached) = series_cache.get(&cache_key) {
            cached.clone()
        } else {
            let loaded = st
                .series(&src, &sid)?
                .filter(|s| series_visible(st, pid, &src, s, allow_locked));
            series_cache.insert(cache_key, loaded.clone());
            loaded
        };
        let Some(s) = s_opt else { continue };
        let gkey = series_group_key(&s);
        let ep_key = if season > 0 && number > 0 {
            EpCoordKey::SeasonNum(season, number)
        } else {
            EpCoordKey::Raw(src.clone(), ep_id)
        };
        if let Some(g) = groups.get_mut(&gkey) {
            g.eps.insert(ep_key);
            if updated_at > g.latest_at {
                g.latest_total = st.series_episode_count(&s.source_id, &s.id)?;
                g.series = s;
                g.latest_at = updated_at;
            }
        } else {
            order.push(gkey.clone());
            let total = st.series_episode_count(&s.source_id, &s.id)?;
            let mut eps = std::collections::HashSet::new();
            eps.insert(ep_key);
            groups.insert(
                gkey,
                WatchedSeriesGroup {
                    series: s,
                    latest_at: updated_at,
                    latest_total: total,
                    eps,
                },
            );
        }
    }
    Ok((groups, order))
}

/// Retoma só se houver progresso relevante e ainda não concluído.
fn resume_point(progress: Option<(i64, Option<i64>)>, fallback_duration: Option<i64>) -> i64 {
    match progress {
        Some((pos, dur)) if pos > 10 => match dur.or(fallback_duration) {
            Some(d) if iptv_core::resume::finished(pos, d) => 0,
            _ => pos,
        },
        _ => 0,
    }
}

fn name_or(name: String, fallback: &str) -> String {
    let n = name.trim();
    if n.is_empty() {
        url::host_of(fallback).unwrap_or_else(|| fallback.to_string())
    } else {
        n.to_string()
    }
}

/// Pequenos utilitários de URL sem depender de mais uma crate.
mod url {
    pub fn is_http(s: &str) -> bool {
        // Alinhado a `isHttpUrl` do app: esquema http(s), host não vazio, sem espaços nem controle.
        let v = s.trim();
        if v.is_empty() || v.chars().any(|c| c.is_whitespace() || c.is_control()) { return false; }
        let l = v.to_ascii_lowercase();
        let Some(rest) = l.strip_prefix("http://").or_else(|| l.strip_prefix("https://")) else { return false };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("");
        !host.is_empty() && !host.starts_with('.') && !host.contains(['<', '>'])
    }

    pub fn host_of(s: &str) -> Option<String> {
        let rest = s.split_once("://")?.1;
        let host = rest.split(['/', '?', '#']).next()?;
        let host = host.rsplit('@').next()?;
        let host = host.split(':').next()?;
        (!host.is_empty()).then(|| host.to_string())
    }
}

/// Estado legível de uma lista: `working`, `error`, `stale` ou `disabled` (regra do núcleo).
#[uniffi::export]
pub fn source_health(enabled: bool, last_ok_secs: Option<i64>, has_error: bool, refresh_hours: Option<u32>, now_secs: i64) -> String {
    iptv_core::source_status::health(enabled, last_ok_secs, has_error, refresh_hours, now_secs).as_str().into()
}

/// Mensagem de erro de lista sem URL completa nem credenciais.
#[uniffi::export]
pub fn sanitize_source_error(message: String) -> String {
    iptv_core::source_status::sanitize_error(&message)
}

/// Regra compartilhada de agendamento, com horários Unix em milissegundos.
#[uniffi::export]
pub fn source_refresh_due(
    hours: Option<u32>,
    last_ms: Option<i64>,
    now_ms: i64,
    playing: bool,
) -> bool {
    iptv_app::refresh::refresh_due(hours, last_ms, now_ms, playing)
}

/// Política de janela de atualização automática compartilhada com a interface web.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn source_refresh_in_window(hours: Option<u32>, last_ms: Option<i64>, now_ms: i64,
    activity: String, idle_ms: i64, buffering: bool, rate_limited: bool, worker: bool) -> bool {
    use iptv_app::refresh::RefreshActivity;
    let activity = match activity.as_str() { "menu" => RefreshActivity::Menu, "vod" => RefreshActivity::Vod, _ => RefreshActivity::Live };
    iptv_app::refresh::refresh_in_window(hours, last_ms, now_ms, activity, idle_ms, buffering, rate_limited, worker)
}

/// Decide a atualização diária de notas na mesma janela das fontes.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn maintenance_notes_due(enabled: bool, updated_ms: i64, checked_ms: i64, now_ms: i64,
    activity: String, idle_ms: i64, buffering: bool, rate_limited: bool, worker: bool) -> bool {
    use iptv_app::refresh::RefreshActivity;
    let activity = match activity.as_str() { "menu" => RefreshActivity::Menu, "vod" => RefreshActivity::Vod, _ => RefreshActivity::Live };
    iptv_app::refresh::maintenance_notes_due(enabled, updated_ms, checked_ms, now_ms, activity, idle_ms, buffering, rate_limited, worker)
}

/// Diferença de identificadores de uma fonte, sem duplicatas.
#[derive(uniffi::Record)]
pub struct SourceIdDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

#[uniffi::export]
pub fn source_id_diff(old: Vec<String>, new: Vec<String>) -> SourceIdDiff {
    let (added, removed) = iptv_app::refresh::diff_ids(
        old.iter().map(String::as_str),
        new.iter().map(String::as_str),
    );
    SourceIdDiff {
        added: added.into_iter().map(str::to_owned).collect(),
        removed: removed.into_iter().map(str::to_owned).collect(),
    }
}

/// Política de nova tentativa compartilhada com as plataformas.
#[uniffi::export]
pub fn source_retry_due(
    hours: Option<u32>,
    last_attempt_ms: Option<i64>,
    failures: u32,
    now_ms: i64,
) -> bool {
    iptv_app::refresh::retry_due(hours, last_attempt_ms, failures, now_ms)
}

fn epg_source_to_ffi(s: iptv_core::epg::EpgSourceConfig) -> EpgSourceInfo {
    EpgSourceInfo {
        id: s.id,
        name: s.name,
        url: s.url,
        origin: match s.origin {
            iptv_core::epg::EpgSourceOrigin::Manual => EpgSourceOriginKind::Manual,
            iptv_core::epg::EpgSourceOrigin::AutoPlaylist => EpgSourceOriginKind::AutoPlaylist,
        },
        enabled: s.enabled,
        offset_minutes: s.offset_minutes,
        last_loaded_at: s.last_loaded_at,
        channel_count: s.channel_count,
        programme_count: s.programme_count,
        last_error: s.last_error,
    }
}

fn topic_from_ffi(t: EpgTopic) -> iptv_core::epg_topics::Topic {
    use iptv_core::epg_topics::Topic as T;
    match t {
        EpgTopic::Sports => T::Sports,
        EpgTopic::Movies => T::Movies,
        EpgTopic::Series => T::Series,
        EpgTopic::News => T::News,
        EpgTopic::Kids => T::Kids,
        EpgTopic::Documentaries => T::Documentaries,
    }
}

fn modality_from_ffi(m: EpgSportModality) -> iptv_core::epg_topics::SportModality {
    use iptv_core::epg_topics::SportModality as M;
    match m {
        EpgSportModality::Football => M::Football,
        EpgSportModality::Basketball => M::Basketball,
        EpgSportModality::Motorsport => M::Motorsport,
        EpgSportModality::Tennis => M::Tennis,
        EpgSportModality::Fighting => M::Fighting,
        EpgSportModality::Volleyball => M::Volleyball,
        EpgSportModality::AmericanFootball => M::AmericanFootball,
        EpgSportModality::Baseball => M::Baseball,
        EpgSportModality::Golf => M::Golf,
        EpgSportModality::Cycling => M::Cycling,
        EpgSportModality::Esports => M::Esports,
    }
}

fn modality_to_ffi(m: iptv_core::epg_topics::SportModality) -> EpgSportModality {
    use iptv_core::epg_topics::SportModality as M;
    match m {
        M::Football => EpgSportModality::Football,
        M::Basketball => EpgSportModality::Basketball,
        M::Motorsport => EpgSportModality::Motorsport,
        M::Tennis => EpgSportModality::Tennis,
        M::Fighting => EpgSportModality::Fighting,
        M::Volleyball => EpgSportModality::Volleyball,
        M::AmericanFootball => EpgSportModality::AmericanFootball,
        M::Baseball => EpgSportModality::Baseball,
        M::Golf => EpgSportModality::Golf,
        M::Cycling => EpgSportModality::Cycling,
        M::Esports => EpgSportModality::Esports,
    }
}

#[cfg(test)]
mod url_tests {
    use super::url::is_http;

    #[test]
    fn is_http_alinha_com_o_app() {
        for ok in ["http://a.com/l.m3u", " HTTPS://host:8080/get.php?username=u&password=p ", "http://u:p@host/x"] {
            assert!(is_http(ok), "{ok}");
        }
        for bad in ["", "   ", "ftp://x.com/a", "exemplo.com/lista", "http://", "https:///x", "http://a b.com", "http://.x", "http://ab.com", "http://<x>"] {
            assert!(!is_http(bad), "{bad:?}");
        }
    }
}

struct DeletionViews {
    sources: Vec<(String, String)>,
    profiles: Vec<account::LocalProfileView>,
    active: String,
    main: String,
}

impl DeletionViews {
    fn context(&self) -> account::DeletionContext<'_> {
        account::DeletionContext { sources: &self.sources, profiles: &self.profiles, active_profile: &self.active, main_profile: &self.main }
    }
}

impl Engine {
    /// Variante a abrir quando `url` é uma playlist mestre HLS (para os cascos com player próprio).
    /// Bloqueia enquanto baixa (poucos segundos, menos se `cancel` for ligado); `None` = reproduzir
    /// `url` como está.
    pub fn hls_variant(&self, url: &str, user_agent: &str, max_height: u32, cancel: &AtomicBool) -> Option<String> {
        self.rt.hls_variant(url, user_agent, None, max_height, cancel)
    }

    pub fn hls_target(
        &self,
        url: &str,
        user_agent: &str,
        max_height: u32,
        live: bool,
        cancel: &AtomicBool,
    ) -> iptv_core::hls::HlsProbe {
        self.rt.hls_target(url, user_agent, None, max_height, live, cancel)
    }

    pub fn retry_live_hls_target(
        &self,
        url: &str,
        user_agent: &str,
        max_height: u32,
        failed_variant: &str,
        cancel: &AtomicBool,
    ) -> iptv_core::hls::HlsProbe {
        self.rt
            .retry_live_hls_target(url, user_agent, max_height, failed_variant, cancel)
    }
}

#[cfg(test)]
impl Engine {
    fn snapshot_source_ids(&self) -> Vec<String> {
        self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect()
    }
}

#[cfg(test)]
mod account_vault_tests {
    use super::AccountSessionVault;

    #[test]
    fn contador_local_pendente_nao_conta_como_visto_no_servidor() {
        let dirty = AccountSessionVault::from_json_str(r#"{"logical_clock":7,"dirty":true}"#).unwrap();
        assert_eq!(dirty.max_seen_clock, 0);
        let clean = AccountSessionVault::from_json_str(r#"{"logical_clock":7}"#).unwrap();
        assert_eq!(clean.max_seen_clock, 7);
        let kept = AccountSessionVault::from_json_str(r#"{"logical_clock":9,"max_seen_clock":7,"dirty":true}"#).unwrap();
        assert_eq!(kept.max_seen_clock, 7);
    }

    #[derive(Default)]
    struct Secrets(std::sync::Mutex<std::collections::HashMap<String, String>>, std::sync::atomic::AtomicBool);

    impl super::SecretStore for Secrets {
        fn set(&self, key: String, secret: String) -> bool {
            // falha uma vez quando pedido
            if self.1.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return false;
            }
            self.0.lock().unwrap().insert(key, secret);
            true
        }
        fn get(&self, key: String) -> Option<String> {
            self.0.lock().unwrap().get(&key).cloned()
        }
        fn delete(&self, key: String) -> bool {
            self.0.lock().unwrap().remove(&key);
            true
        }
    }

    #[test]
    fn sessao_antiga_mais_um_ajuste_nao_fica_presa_na_versao_antiga() {
        let dir = tempfile::tempdir().unwrap();
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), std::sync::Arc::new(Secrets::default()), "Teste".into()).unwrap();
        // gravada pela versão anterior: o contador local (15) copiado como visto no servidor (que está em 10)
        let old = r#"{"account_id":"a","write_token":"t","device_id":"D","dek_b64":"k","logical_clock":15,"max_seen_clock":15,"last_synced_version":3,"dirty":true}"#;
        eng.save_account_vault(&AccountSessionVault::from_json_str(old).unwrap()).unwrap();
        eng.account_session_mark_dirty(true).unwrap();
        let v = eng.load_account_vault().unwrap().unwrap();
        assert_eq!((v.logical_clock, v.max_seen_clock), (16, 0));
    }

    #[test]
    fn troca_de_senha_so_grava_o_cofre_depois_da_confirmacao() {
        let dir = tempfile::tempdir().unwrap();
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), std::sync::Arc::new(Secrets::default()), "Teste".into()).unwrap();
        let created: serde_json::Value =
            serde_json::from_str(&eng.account_tv_create_json("ana", "casa verde lago frio", "Sala", 1, "").unwrap()).unwrap();
        eng.account_session_commit("").unwrap();
        let before = eng.load_account_vault().unwrap().unwrap();
        let next: serde_json::Value = serde_json::from_str(
            &eng.account_tv_rewrap_password_json(&created["envelope"].to_string(), "ana", "nuvem barco folha vento", "").unwrap(),
        )
        .unwrap();
        // o servidor ainda não confirmou (ou recusou): o cofre continua na conta antiga
        let kept = eng.load_account_vault().unwrap().unwrap();
        assert_eq!((&kept.account_id, &kept.write_token), (&before.account_id, &before.write_token));
        assert_ne!(next["new_account_id"], before.account_id.as_str());
        let patch = serde_json::json!({"account_id": next["new_account_id"], "write_token": next["new_write_token"]});
        eng.account_session_update_json(&patch.to_string(), "").unwrap();
        assert_eq!(next["new_account_id"], eng.load_account_vault().unwrap().unwrap().account_id.as_str());
    }

    #[test]
    fn conta_e_aparelho_so_entram_no_cofre_depois_da_confirmacao() {
        let dir = tempfile::tempdir().unwrap();
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), std::sync::Arc::new(Secrets::default()), "Teste".into()).unwrap();
        let created: serde_json::Value =
            serde_json::from_str(&eng.account_tv_create_json("ana", "casa verde lago frio", "Sala", 1, "").unwrap()).unwrap();
        assert!(!eng.account_has_session());
        assert!(eng.load_account_vault().unwrap().is_none());
        eng.account_session_commit("").unwrap();
        assert!(eng.account_has_session());
        let first = eng.load_account_vault().unwrap().unwrap().device_id;
        eng.account_tv_bind_device_json(&created["envelope"].to_string(), "", "Quarto", 2, "").unwrap();
        // o servidor não confirmou: o aparelho do cofre continua o mesmo
        assert_eq!(eng.load_account_vault().unwrap().unwrap().device_id, first);
        eng.account_session_commit("").unwrap();
        let v = eng.load_account_vault().unwrap().unwrap();
        assert_eq!(v.device_name, "Quarto");
        assert_ne!(v.device_id, first);
    }

    #[test]
    fn renomear_nao_desliga_a_protecao_contra_versao_antiga() {
        let dir = tempfile::tempdir().unwrap();
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), std::sync::Arc::new(Secrets::default()), "Teste".into()).unwrap();
        let synced = r#"{"account_id":"a","write_token":"t","device_id":"D","dek_b64":"k","logical_clock":10,"max_seen_clock":10,"last_synced_version":3}"#;
        eng.save_account_vault(&AccountSessionVault::from_json_str(synced).unwrap()).unwrap();
        // o que a TV grava ao renomear: relógio e visto explícitos
        eng.account_session_update_json(r#"{"device_name":"Sala","dirty":true,"logical_clock":11,"max_seen_clock":10}"#, "").unwrap();
        let v = eng.load_account_vault().unwrap().unwrap();
        assert_eq!((v.logical_clock, v.max_seen_clock, v.dirty), (11, 10, true));
    }

    #[test]
    fn gaveta_sem_informacao_nao_apaga_favoritos() {
        use iptv_core::account;
        let dir = tempfile::tempdir().unwrap();
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), std::sync::Arc::new(Secrets::default()), "Teste".into()).unwrap();
        let dek = [7u8; 32];
        let vault = serde_json::json!({"account_id": "a", "write_token": "t", "device_id": "D", "dek_b64": account::encode_dek_b64(&dek)});
        eng.save_account_vault(&AccountSessionVault::from_json_str(&vault.to_string()).unwrap()).unwrap();
        let name = eng.export_ffi_drawer_profiles().unwrap()[0].name.clone();
        let apply = |extra: serde_json::Value| {
            let mut profile = serde_json::json!({"id": "x", "name": name});
            profile.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let payload: account::DrawerPayload = serde_json::from_value(serde_json::json!({
                "v": 1, "device_id": "D", "device_name": "Sala", "logical_clock": 2, "updated_at": 1,
                "config": {"version": 1, "sources": [], "preferences": {}}, "profiles": [profile],
            }))
            .unwrap();
            let blob = account::seal_drawer_base64(&dek, "D", &payload).unwrap();
            eng.account_tv_apply_drawer_json("D", &blob, "", "").unwrap();
            eng.export_ffi_drawer_profiles().unwrap()[0].favorites.len()
        };
        assert_eq!(apply(serde_json::json!({"favorites": [{"source_id": "p1", "kind": "live", "id": "c1"}]})), 1);
        assert_eq!(apply(serde_json::json!({})), 1);
        assert_eq!(apply(serde_json::json!({"favorites": []})), 1);
        assert_eq!(apply(serde_json::json!({"favorites_cleared": true})), 0);
    }

    #[test]
    fn falha_do_cofre_mantem_a_conta_pendente_para_repetir() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = std::sync::Arc::new(Secrets::default());
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), secrets.clone(), "Teste".into()).unwrap();
        eng.account_tv_create_json("ana", "casa verde lago frio", "Sala", 1, "").unwrap();
        secrets.1.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(eng.account_session_commit("").is_err());
        assert!(!eng.account_has_session());
        eng.account_session_commit("").unwrap();
        assert!(eng.account_has_session());
    }

    const DEK: [u8; 32] = [7u8; 32];

    fn tv(dir: &tempfile::TempDir, device: &str) -> std::sync::Arc<super::Engine> {
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), std::sync::Arc::new(Secrets::default()), "Teste".into()).unwrap();
        connect(&eng, device, 1);
        eng
    }

    fn connect(eng: &super::Engine, device: &str, synced: u64) {
        let vault = serde_json::json!({"account_id": "a", "write_token": "t", "device_id": device,
            "dek_b64": iptv_core::account::encode_dek_b64(&DEK), "last_synced_version": synced});
        eng.save_account_vault(&AccountSessionVault::from_json_str(&vault.to_string()).unwrap()).unwrap();
    }

    fn blob(profiles: serde_json::Value, sources: serde_json::Value, deletions: serde_json::Value) -> String {
        use iptv_core::account;
        let payload: account::DrawerPayload = serde_json::from_value(serde_json::json!({
            "v": 1, "device_id": "D", "device_name": "Sala", "logical_clock": 2, "updated_at": super::unix_now(),
            "config": {"version": 1, "sources": sources, "preferences": {}}, "profiles": profiles, "deletions": deletions,
        }))
        .unwrap();
        account::seal_drawer_base64(&DEK, "D", &payload).unwrap()
    }

    fn sealed(eng: &super::Engine) -> serde_json::Value {
        let raw = eng.account_tv_seal_drawer_json("", 3, super::unix_now(), "").unwrap();
        let reply: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(reply.get("payload").is_none(), "a gaveta em claro não volta para a página");
        let device = eng.load_account_vault().unwrap().unwrap().device_id;
        let payload = iptv_core::account::open_drawer_base64(&DEK, &device, reply["blob_b64"].as_str().unwrap()).unwrap();
        serde_json::to_value(payload).unwrap()
    }

    fn names(eng: &super::Engine) -> Vec<String> {
        eng.profiles().unwrap().into_iter().map(|p| p.name).collect()
    }

    fn mark_of(profile: &serde_json::Value) -> serde_json::Value {
        serde_json::json!({"kind": "profile", "id": profile["id"], "gid": profile["gid"], "name": profile["name"],
            "at": super::unix_now(), "waiting": true})
    }

    fn delete(eng: &super::Engine, blob: &str, items: &[String]) {
        let answer = serde_json::json!({"choice": "delete", "items": items}).to_string();
        eng.account_tv_apply_drawer_json("D", blob, "", &answer).unwrap();
    }

    #[test]
    fn exclusoes_da_conta_so_apagam_o_que_foi_confirmado() {
        let dir = tempfile::tempdir().unwrap();
        let eng = tv(&dir, "D");
        let id = eng.add_profile("Ana".into()).unwrap();
        eng.add_profile("Bia".into()).unwrap();
        let ana = sealed(&eng)["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").unwrap().clone();
        assert!(ana["gid"].as_str().is_some_and(|g| !g.is_empty()));
        let drawer = blob(serde_json::json!([]), serde_json::json!([]), serde_json::json!([mark_of(&ana)]));
        let preview = eng.account_tv_preview_drawer_json("D", &drawer, "").unwrap();
        assert!(preview.contains("\"deletions\":[{"), "{preview}");
        eng.account_tv_apply_drawer_json("D", &drawer, "", "").unwrap();
        delete(&eng, &drawer, &[]);
        assert!(names(&eng).contains(&"Ana".to_string()), "sem o item confirmado nada é apagado");
        delete(&eng, &drawer, &[format!("profile:{id}")]);
        assert!(!names(&eng).contains(&"Ana".to_string()));
        assert_eq!(sealed(&eng)["deletions"][0]["gid"], ana["gid"]);
    }

    #[test]
    fn perfil_copiado_de_outra_tv_com_id_repetido_nao_apaga_o_errado() {
        use iptv_core::account;
        let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (a, b) = (tv(&dir_a, "A"), tv(&dir_b, "B"));
        a.add_profile("Ana".into()).unwrap();
        b.add_profile("Bia".into()).unwrap();
        let drawer_a: account::DrawerPayload = serde_json::from_value(sealed(&a)).unwrap();
        let drawer_b: account::DrawerPayload = serde_json::from_value(sealed(&b)).unwrap();
        // "2" é Ana em A e Bia em B
        let copied = account::transfer_drawer(&drawer_b, &drawer_a, &account::TransferScope::Profiles, super::unix_now());
        let ana = serde_json::to_value(copied.profiles.iter().find(|p| p.name == "Ana").unwrap()).unwrap();
        assert_eq!(ana["id"], "2");
        b.account_tv_apply_drawer_json("D", &account::seal_drawer_base64(&DEK, "D", &copied).unwrap(), "", "").unwrap();
        assert_eq!(names(&b).len(), 3, "{:?}", names(&b));
        // o painel apaga Ana antes de a TV B enviar o estado dela: a marca ainda usa o id "2"
        let drawer = blob(serde_json::json!([]), serde_json::json!([]), serde_json::json!([mark_of(&ana)]));
        let ana_here = b.profiles().unwrap().into_iter().find(|p| p.name == "Ana").unwrap().id;
        delete(&b, &drawer, &["profile:2".into(), format!("profile:{ana_here}")]);
        assert_eq!(names(&b).iter().filter(|n| *n == "Bia" || *n == "Ana").collect::<Vec<_>>(), ["Bia"]);
    }

    #[test]
    fn principal_de_outra_tv_nao_toma_o_lugar_do_daqui() {
        use iptv_core::account;
        let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (a, b) = (tv(&dir_a, "A"), tv(&dir_b, "B"));
        a.rt.write(|st| st.rename_profile(1, "João")).unwrap();
        b.rt.write(|st| st.rename_profile(1, "Maria")).unwrap();
        b.rt.write(|st| st.replace_profile_favorites(1, &[("p".into(), iptv_core::model::CategoryKind::Live, "maria".into())])).unwrap();
        let drawer_a: account::DrawerPayload = serde_json::from_value(sealed(&a)).unwrap();
        let drawer_b: account::DrawerPayload = serde_json::from_value(sealed(&b)).unwrap();
        let mut copied = account::transfer_drawer(&drawer_b, &drawer_a, &account::TransferScope::Full, super::unix_now());
        copied.profiles[0].favorites_cleared = true;
        b.account_tv_apply_drawer_json("D", &account::seal_drawer_base64(&DEK, "D", &copied).unwrap(), "", "").unwrap();
        assert_eq!(names(&b), ["Maria", "João"]);
        assert_eq!(b.rt.read(|st| st.list_profile_favorites(1)).unwrap().len(), 1);
    }

    #[test]
    fn principal_so_casa_por_id_com_o_mesmo_nome_padrao_em_qualquer_idioma() {
        let dir = tempfile::tempdir().unwrap();
        let eng = tv(&dir, "D");
        // o nome que o app semeia em cada idioma é reconhecido
        for lang in iptv_app::i18n::Lang::ALL {
            let name = iptv_app::i18n::t(lang, "profile.default");
            assert!(iptv_core::account::DEFAULT_PROFILE_NAMES.contains(&name), "{name}");
        }
        let apply = |profile: serde_json::Value| {
            let drawer = blob(serde_json::json!([profile]), serde_json::json!([]), serde_json::json!([]));
            eng.account_tv_apply_drawer_json("D", &drawer, "", "").unwrap();
            names(&eng)
        };
        assert_eq!(apply(serde_json::json!({"id": "default", "name": "Predeterminado"})), ["Padrão"]);
        assert_eq!(apply(serde_json::json!({"id": "1", "gid": "0000000000000000", "name": "Default"})), ["Padrão"]);
        assert_eq!(apply(serde_json::json!({"id": "default", "name": "João"})), ["Padrão", "João"]);
    }

    #[test]
    fn tres_tvs_trocando_gavetas_em_qualquer_ordem_chegam_a_mesma_identidade() {
        // cada passo lê as gavetas antes de aplicar; um par no mesmo passo é uma troca cruzada
        let orders: [&[&[(usize, usize)]]; 3] = [
            &[&[(0, 1)], &[(1, 2)], &[(2, 0)], &[(0, 1)], &[(1, 2)]],
            &[&[(2, 1)], &[(1, 0)], &[(0, 2)], &[(2, 1)], &[(1, 0)]],
            &[&[(0, 1), (1, 0)], &[(1, 2), (2, 1)], &[(0, 2), (2, 0)]],
        ];
        // quem tem a menor identidade muda o caminho: todas as distribuições
        let ranks = [[1, 2, 3], [1, 3, 2], [2, 1, 3], [2, 3, 1], [3, 1, 2], [3, 2, 1]];
        for (order, rank) in orders.iter().flat_map(|o| ranks.iter().map(move |r| (o, r))) {
            let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
            let tvs: Vec<_> = dirs.iter().zip(["A", "B", "C"]).map(|(dir, device)| tv(dir, device)).collect();
            let ids: Vec<i64> = tvs.iter().map(|t| t.add_profile("Ana".into()).unwrap()).collect();
            for i in 0..3 {
                tvs[i].rt.write(|st| st.set_profile_gid(ids[i], &format!("GID{}", rank[i]))).unwrap();
            }
            for step in order.iter() {
                let sent: Vec<_> = step
                    .iter()
                    .map(|&(from, to)| (blob(sealed(&tvs[from])["profiles"].clone(), serde_json::json!([]), serde_json::json!([])), to))
                    .collect();
                for (drawer, to) in sent {
                    tvs[to].account_tv_apply_drawer_json("D", &drawer, "", "").unwrap();
                }
            }
            for (eng, id) in tvs.iter().zip(&ids) {
                assert_eq!(eng.profile_gid(*id).unwrap(), "GID1", "{order:?} {rank:?}");
                assert_eq!(names(eng), ["Padrão", "Ana"], "{order:?} {rank:?}");
            }
        }
    }

    #[test]
    fn perfil_casado_por_nome_converge_a_identidade_e_a_exclusao_o_alcanca() {
        let dir = tempfile::tempdir().unwrap();
        let eng = tv(&dir, "D");
        let id = eng.add_profile("Ana".into()).unwrap();
        let local = eng.profile_gid(id).unwrap();
        for incoming in ["0000000000000000", "ZZZZZZZZZZZZZZZZ"] {
            let drawer = serde_json::json!([{"id": "p_painel", "gid": incoming, "name": "Ana"}]);
            eng.account_tv_apply_drawer_json("D", &blob(drawer, serde_json::json!([]), serde_json::json!([])), "", "").unwrap();
        }
        // fica a menor, venha em que ordem vier
        assert_eq!(eng.profile_gid(id).unwrap(), "0000000000000000");
        assert_ne!(local, "0000000000000000");
        // apagado no painel com a identidade que não ficou, antes de a TV enviar a gaveta
        let mark = serde_json::json!([{"kind": "profile", "id": "p_painel", "gid": "ZZZZZZZZZZZZZZZZ", "name": "Ana", "at": super::unix_now(), "waiting": true}]);
        delete(&eng, &blob(serde_json::json!([]), serde_json::json!([]), mark), &[format!("profile:{id}")]);
        assert!(!names(&eng).contains(&"Ana".to_string()));
    }

    #[test]
    fn pagina_nao_escolhe_qual_segredo_a_lista_usa() {
        let dir = tempfile::tempdir().unwrap();
        let eng = tv(&dir, "D");
        for (id, kind, expected) in [("sx", "xtream", true), ("sm", "m3u_url", false)] {
            let action = serde_json::json!({"type": "add_source", "source": {"id": id, "name": id, "kind": kind, "url": "http://x.invalid",
                "username": "u", "secret_ref": "account:session", "user_agent": null, "refresh_hours": 24}});
            let reply = eng.web_call("dispatch".into(), serde_json::json!([action.to_string()]).to_string());
            assert!(reply.starts_with('s'), "{reply}");
            let stored = eng.source_of(id).unwrap().secret_ref;
            assert_eq!(stored, expected.then(|| iptv_core::secrets::secret_key_for_source(id)));
        }
    }

    #[test]
    fn falha_no_meio_da_aplicacao_nao_grava_a_resposta() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = std::sync::Arc::new(Secrets::default());
        let eng = super::Engine::new(dir.path().to_string_lossy().into_owned(), secrets.clone(), "Teste".into()).unwrap();
        connect(&eng, "D", 1);
        let source = |id: &str| serde_json::json!({"id": id, "name": id, "kind": "xtream", "url": "http://x.invalid", "username": "u", "secret_required": false, "secret": "s"});
        let none = serde_json::json!([]);
        eng.account_tv_apply_drawer_json("D", &blob(none.clone(), serde_json::json!([source("velha")]), none.clone()), "", "").unwrap();
        let mark = serde_json::json!([{"kind": "source", "id": "velha", "name": "velha", "at": super::unix_now(), "waiting": true}]);
        let drawer = blob(none, serde_json::json!([source("nova")]), mark);
        let answer = serde_json::json!({"choice": "delete", "items": ["source:velha"]}).to_string();
        secrets.1.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(eng.account_tv_apply_drawer_json("D", &drawer, "", &answer).is_err());
        assert!(eng.deletion_ledger().unwrap().resolved.is_empty());
        assert!(eng.account_tv_preview_drawer_json("D", &drawer, "").unwrap().contains("velha"), "a pergunta volta");
        eng.account_tv_apply_drawer_json("D", &drawer, "", &answer).unwrap();
        assert_eq!(eng.snapshot_source_ids(), ["nova"]);
    }

    #[test]
    fn apagar_sem_conta_ou_em_outra_conta_nao_marca_nem_barra() {
        let dir = tempfile::tempdir().unwrap();
        let eng = tv(&dir, "D");
        let id = eng.add_profile("Ana".into()).unwrap();
        // pedido pendente nesta conta
        let ana = sealed(&eng)["profiles"].as_array().unwrap()[1].clone();
        let drawer = blob(serde_json::json!([]), serde_json::json!([]), serde_json::json!([mark_of(&ana)]));
        eng.account_tv_apply_drawer_json("D", &drawer, "", "").unwrap();
        assert!(eng.deletion_ledger().unwrap().entries.iter().any(|e| e.pending));
        // sair apaga o pedido; o que se apaga fora da conta não é registrado
        eng.account_session_clear("").unwrap();
        assert!(eng.deletion_ledger().unwrap().entries.is_empty());
        eng.remove_profile(id).unwrap();
        connect(&eng, "D", 0);
        assert!(sealed(&eng).get("deletions").is_none());
        // entrar de novo: o que está na conta volta
        let back = blob(serde_json::json!([ana]), serde_json::json!([]), serde_json::json!([]));
        eng.account_tv_apply_drawer_json("D", &back, "", "").unwrap();
        assert!(names(&eng).contains(&"Ana".to_string()));
        // outro aparelho da conta começa sem pedidos
        eng.account_tv_apply_drawer_json("D", &drawer, "", "").unwrap();
        connect(&eng, "OUTRO", 1);
        assert!(eng.deletion_ledger().unwrap().entries.is_empty());
    }

    #[test]
    fn lista_recriada_e_app_anterior_nao_perdem_nada() {
        let dir = tempfile::tempdir().unwrap();
        let eng = tv(&dir, "D");
        let demo = serde_json::json!({"id": "demo", "name": "Demo", "kind": "m3u_url", "url": "http://demo.invalid/a.m3u", "secret_required": false});
        let mark = serde_json::json!([{"kind": "source", "id": "demo", "name": "Demo", "at": super::unix_now() - 60, "waiting": true}]);
        eng.account_tv_apply_drawer_json("D", &blob(serde_json::json!([]), serde_json::json!([demo]), serde_json::json!([])), "", "").unwrap();
        let drawer = blob(serde_json::json!([]), serde_json::json!([]), mark);
        eng.account_tv_apply_drawer_json("D", &drawer, "", "").unwrap();
        // app anterior grava por cima, sem as marcas: o pedido pendente é esquecido e nada é apagado
        eng.account_tv_apply_drawer_json("D", &blob(serde_json::json!([]), serde_json::json!([demo]), serde_json::json!([])), "", "").unwrap();
        assert!(eng.deletion_ledger().unwrap().entries.is_empty());
        delete(&eng, &drawer, &["source:demo".into()]);
        assert!(eng.snapshot_source_ids().is_empty());
        // recriada com o mesmo id, a marca já respondida não apaga de novo
        eng.register_source(iptv_core::model::Source {
            id: "demo".into(),
            name: "Demo".into(),
            kind: iptv_core::model::SourceKind::M3uUrl,
            url: "http://demo.invalid/a.m3u".into(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        });
        delete(&eng, &drawer, &["source:demo".into()]);
        assert_eq!(eng.snapshot_source_ids(), ["demo"]);
    }
}
