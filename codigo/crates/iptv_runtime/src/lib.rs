//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Executor nativo de efeitos (Android/desktop): liga `iptv_app::reduce` ao armazenamento
//! SQLite (`iptv_store`) e à rede (`iptv_net`).
//!
//! * `dispatch(Action)` aplica `reduce`, publica o novo estado e executa os `Effect`s.
//! * Efeitos pesados (rede, importação) rodam em threads próprias, com **cancelamento por
//!   chave**: um novo trabalho com a mesma chave cancela o anterior (ex.: duas atualizações
//!   da mesma fonte; páginas de catálogo obsoletas).
//! * Efeitos de persistência passam por uma fila única e ordenada (nunca na thread da UI).
//! * Resultados voltam como `Action`s (`PlaylistParsed`, `PageLoaded`, ...) e como
//!   [`RuntimeEvent`]s para a casca.
//! * Dois acessos ao SQLite (WAL): `reader` para a UI e `writer` para o trabalho em segundo
//!   plano — a UI continua lendo o catálogo antigo enquanto uma atualização grava o novo.

pub mod epg_partial;
pub mod error;
pub mod metadata;
pub mod ratings;
pub mod sync;
pub mod tmdb;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use iptv_app::settings::Settings;
use iptv_app::state::AppState;
use iptv_app::{Action, Core, Effect};
use iptv_core::access::ChildPolicy;
use iptv_core::model::{CategoryKind, Channel, Source, SourceKind};
use iptv_core::playback::PlaybackRequest;
use iptv_core::secrets::SecretStore;
use iptv_core::xmltv::{self, XmltvItem};
use iptv_net::{CancelReader, NetConfig, RequestOpts};
use iptv_store::{RefreshStats, Store};

pub use error::{Result, RuntimeError};
pub use sync::{resolve_secret_url, PASSWORD_PLACEHOLDER};

const SETTING_APP: &str = "app_settings";
const SETTING_PROFILE: &str = "active_profile";

struct SourceHttpCache {
    signature: u64, meta: iptv_net::RemoteMeta, fingerprint: String,
    generation: i64, categories: usize, channels: usize, vod: usize, series: usize, episodes: usize,
}
impl SourceHttpCache {
    fn parse(json: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        Some(Self { signature: v["signature"].as_u64()?, meta: serde_json::from_value(v["meta"].clone()).ok()?,
            fingerprint: v["fingerprint"].as_str()?.to_string(), generation: v["generation"].as_i64()?,
            categories: v["categories"].as_u64()? as usize, channels: v["channels"].as_u64()? as usize,
            vod: v["vod"].as_u64()? as usize, series: v["series"].as_u64()? as usize, episodes: v["episodes"].as_u64()? as usize })
    }
    fn json(&self) -> String {
        serde_json::json!({"signature":self.signature,"meta":self.meta,"fingerprint":self.fingerprint,
            "generation":self.generation,"categories":self.categories,"channels":self.channels,
            "vod":self.vod,"series":self.series,"episodes":self.episodes}).to_string()
    }
    fn stats(&self) -> RefreshStats {
        RefreshStats { generation: self.generation, categories: self.categories, channels: self.channels,
            vod: self.vod, series: self.series, episodes: self.episodes, favorites_rebound: 0 }
    }
}
fn source_http_signature(source: &Source) -> u64 {
    // FNV-1a estável: versão do parser e separadores evitam colisões de concatenação.
    let mut hash = 0xcbf29ce484222325u64;
    for bytes in [b"m3u-parser-v1".as_slice(), source.url.as_bytes(), source.user_agent.as_deref().unwrap_or("").as_bytes()] {
        for byte in bytes.iter().copied().chain(std::iter::once(0xff)) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    hash
}

/// Eventos para a casca (além dos snapshots de estado).
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEvent {
    /// O estado mudou: peça `snapshot()`.
    StateChanged,
    SourceRefreshStarted {
        source_id: String,
    },
    SourceRefreshed {
        source_id: String,
        channels: u32,
        vod: u32,
        series: u32,
    },
    SourceRefreshFailed {
        source_id: String,
        message: String,
        code: String,
    },
    SourceRefreshEnded {
        source_id: String,
    },
    EpgImported {
        programmes: u64,
    },
    EpgFailed {
        message: String,
    },
    /// O reduzidor pediu para tocar (a casca decide se usa).
    /// O segundo campo é o ticket de acesso capturado antes da validação; a casca o confirma
    /// com `Runtime::access_ticket_valid` imediatamente antes de iniciar o player.
    PlayRequested(PlaybackRequest, u64),
    StopRequested,
    /// O reduzidor pediu o servidor de pareamento local (não há servidor nesta fase).
    PairingServerRequested {
        token: String,
    },
    PairingServerStopped,
    /// O estado do trabalho de notas do IMDb mudou (progresso, fim ou erro): peça `imdb_status()`.
    ImdbChanged,
    /// O estado da conferência pela capa (TMDb) mudou: peça `tmdb_status()`.
    TmdbChanged,
}

/// Mudança de acesso em andamento. Ao ser criada, a geração sobe (invalida os tickets em voo) e
/// nenhuma confirmação passa, nem a de tickets emitidos durante a mudança, até ela ser solta.
/// Nunca chama o ouvinte: a parada é emitida pelo chamador, fora das travas.
pub struct AccessChangeGuard {
    inner: Arc<Inner>,
}
impl Drop for AccessChangeGuard {
    fn drop(&mut self) {
        self.inner.access_changing.fetch_sub(1, Ordering::SeqCst);
    }
}

pub type Listener = Arc<dyn Fn(RuntimeEvent) + Send + Sync>;

struct Job {
    id: u64,
    cancel: Arc<AtomicBool>,
}

struct Inner {
    /// Geração de acesso: sobe ao iniciar cada mudança de acesso (tickets anteriores deixam de valer).
    access_generation: AtomicU64,
    /// Mudanças de acesso em andamento; enquanto houver alguma, nenhum ticket é válido.
    access_changing: AtomicUsize,
    profile_gate: Mutex<()>,
    locked_previous_profile: Mutex<Option<i64>>,
    reader: Mutex<Store>,
    writer: Mutex<Store>,
    secrets: Arc<dyn SecretStore>,
    net_cfg: NetConfig,
    core: Mutex<Core>,
    jobs: Mutex<HashMap<String, Job>>,
    latest_jobs: Mutex<HashMap<String, u64>>,
    /// Conexões dos downloads de fundo (guia, sondagem, lista), por chave de trabalho.
    background: Mutex<HashMap<String, Arc<iptv_net::AbortGroup>>>,
    /// "Deferred" settings still waiting for the writer: an abort never waits for the database.
    deferred_marks: Mutex<BTreeSet<String>>,
    /// Enquanto assiste ou grava: listas também não são baixadas até este instante (Unix).
    lists_hold_until: AtomicI64,
    next_job: AtomicU64,
    running: (Mutex<usize>, Condvar),
    listener: Mutex<Option<Listener>>,
    persist_tx: Mutex<Sender<PersistItem>>,
    /// Fontes com atualização em andamento.
    busy: Mutex<BTreeSet<String>>,
    /// Fontes com aviso de download aberto na página (garante um único fim por aviso).
    active_notices: Mutex<HashSet<String>>,
    /// Último erro por fonte (limpo quando uma atualização termina bem).
    errors: Mutex<HashMap<String, (String, String)>>,
    /// Trabalho de notas do IMDb.
    imdb: Mutex<ratings::ImdbRuntimeState>,
    /// Conferência pela capa (TMDb) e a chave da sessão (só na memória).
    tmdb: Mutex<tmdb::TmdbRuntimeState>,
    tmdb_key: Mutex<Option<String>>,
    tmdb_embedded_key: Mutex<Option<String>>,
    tmdb_user_key_rejected: AtomicBool,
    /// Modo anônimo ligado: os detalhes abertos não alimentam o gosto por título.
    anonymous: AtomicBool,
    tmdb_embedded_key_rejected: AtomicBool,
    /// Índice local compacto do IMDb (ao lado do banco).
    index_path: PathBuf,
    /// Até quando (unix) o guia fica em espera por haver reprodução.
    epg_hold_until: AtomicI64,
    /// Trava por fonte do parcial do guia.
    epg_locks: Arc<epg_partial::SourceLocks>,
}

/// Item na fila ordenada de persistência (`iptv-persist`).
enum PersistItem {
    Effect(Effect),
    Flush(Sender<()>),
}

/// Executor. Barato de clonar (contagem de referências).
#[derive(Clone)]
pub struct Runtime {
    inner: Arc<Inner>,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A partir deste total de itens a atualização termina com `Store::optimize_after_import`.
const BIG_IMPORT: usize = 20_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Runtime {
    pub fn protect_epg_url(&self, url: &str) -> Option<String> {
        if let Some(key) = url.strip_prefix("epg-secret://") {
            return self.inner.secrets.get(key).ok().flatten().map(|_| url.to_string());
        }
        self.inner.protect_epg_url(url)
    }
    /// Abre (ou cria) o banco em `db_path`, carrega configurações e fontes e as injeta no estado.
    pub fn open(db_path: &Path, secrets: Arc<dyn SecretStore>, net_cfg: NetConfig) -> Result<Self> {
        // os passos longos de uma migração (reclassificar a lista M3U, compactar) rodam numa
        // thread (`spawn_upgrades`): abrir o app nunca espera por eles
        let writer = Store::open_deferred(db_path)?;
        let reader = Store::open_deferred(db_path)?;
        let (tx, rx) = channel::<PersistItem>();
        let inner = Arc::new(Inner {
            access_generation: AtomicU64::new(0),
            access_changing: AtomicUsize::new(0),
            profile_gate: Mutex::new(()),
            locked_previous_profile: Mutex::new(None),
            reader: Mutex::new(reader),
            writer: Mutex::new(writer),
            secrets,
            net_cfg,
            core: Mutex::new(Core::default()),
            jobs: Mutex::new(HashMap::new()),
            latest_jobs: Mutex::new(HashMap::new()),
            background: Mutex::new(HashMap::new()),
            deferred_marks: Mutex::new(BTreeSet::new()),
            lists_hold_until: AtomicI64::new(0),
            next_job: AtomicU64::new(1),
            running: (Mutex::new(0), Condvar::new()),
            listener: Mutex::new(None),
            persist_tx: Mutex::new(tx),
            busy: Mutex::new(BTreeSet::new()),
            active_notices: Mutex::default(),
            errors: Mutex::new(HashMap::new()),
            imdb: Mutex::new(ratings::ImdbRuntimeState::default()),
            tmdb: Mutex::new(tmdb::TmdbRuntimeState::default()),
            tmdb_key: Mutex::new(None),
            tmdb_embedded_key: Mutex::new(None),
            tmdb_user_key_rejected: AtomicBool::new(false),
            anonymous: AtomicBool::new(false),
            tmdb_embedded_key_rejected: AtomicBool::new(false),
            index_path: db_path.with_file_name("imdb_index.tsv.gz"),
            epg_hold_until: AtomicI64::new(0),
            epg_locks: Arc::new(epg_partial::SourceLocks::default()),
        });
        // Fila de persistência: uma thread, ordem preservada; encerra quando o executor some.
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("iptv-persist".into())
            .spawn(move || {
                while let Ok(item) = rx.recv() {
                    let Some(inner) = weak.upgrade() else { break };
                    match item {
                        PersistItem::Effect(fx) => {
                            inner.persist(fx);
                            inner.job_done_marker();
                        }
                        PersistItem::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })
            .map_err(|e| RuntimeError::Io(e.to_string()))?;
        let rt = Runtime { inner };
        rt.load_initial_state()?;
        rt.imdb_prepare_resume();
        // Credenciais de guia gravadas em texto claro por versões antigas passam para o cofre.
        let _ = lock(&rt.inner.writer).migrate_plain_epg_urls(&|url| rt.inner.protect_epg_url(url));
        rt.infer_epg_origins();
        rt.spawn_upgrades();
        Ok(rt)
    }

    /// Guias derivados registrados antes da correção não têm `epg_origin`: infere a lista pelo painel
    /// (host, porta e usuário) e grava a origem. Se casar com mais de uma lista, não grava.
    fn infer_epg_origins(&self) {
        let mut w = lock(&self.inner.writer);
        let Ok(guides) = w.epg_sources() else { return };
        let Ok(sources) = w.sources() else { return };
        let panels: Vec<(String, Option<String>)> = sources.iter()
            .map(|s| (s.id.clone(), iptv_core::m3u::source_panel_key(s.kind, &s.url, s.username.as_deref())))
            .collect();
        for guide in guides {
            let key = format!("epg_origin:{}", guide.id);
            if w.get_setting(&key).ok().flatten().is_some_and(|o| !o.is_empty()) { continue; }
            let Some(panel) = guide.panel.as_deref() else { continue };
            if let Some(origin) = iptv_core::m3u::infer_epg_origin(panel, &panels) {
                let _ = w.set_setting(&key, &origin);
            }
        }
    }

    /// Termina, em segundo plano, o que uma migração deixou pendente (ver
    /// `Store::run_pending_upgrades`). As fontes M3U afetadas aparecem como ocupadas (⟳) até
    /// acabar; a UI continua lendo o catálogo antigo (outra conexão) e o novo vale de uma vez.
    fn spawn_upgrades(&self) {
        let me = self.clone();
        let pending = lock(&me.inner.writer).has_pending_upgrades();
        let _ = std::thread::Builder::new()
            .name("iptv-upgrade".into())
            .spawn(move || {
                if pending {
                    me.finish_pending_upgrades();
                }
                me.purge_expired_tmdb_daily();
            });
    }

    /// Descarta os dados do TMDb com mais de 180 dias (ou datados no futuro) em segundo plano, no
    /// máximo uma vez por dia, mesmo sem migração pendente: a abertura (`open_deferred`) não o faz.
    fn purge_expired_tmdb_daily(&self) {
        const KEY: &str = "tmdb_purge_at";
        const DAY: i64 = 86_400;
        let now = unix_now();
        let mut writer = lock(&self.inner.writer);
        let last = writer.get_setting(KEY).ok().flatten().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        // Marca no futuro (relógio errado) não segura a limpeza; quem protege o cache de um relógio atrasado é a própria limpeza.
        if last > 0 && last <= now && now - last < DAY {
            return;
        }
        // Falha na limpeza não grava a marca: a próxima abertura tenta de novo.
        if writer.purge_expired_tmdb_metadata(now).is_ok() {
            let _ = writer.set_setting(KEY, &now.to_string());
        }
    }

    fn finish_pending_upgrades(&self) {
        let ids = lock(&self.inner.writer)
            .pending_reclass_sources()
            .unwrap_or_default();
        for id in &ids {
            lock(&self.inner.busy).insert(id.clone());
            self.inner.emit_refresh_started(id);
        }
        let _ = lock(&self.inner.writer).run_pending_upgrades();
        for id in ids {
            lock(&self.inner.busy).remove(&id);
            lock(&self.inner.active_notices).remove(&id);
            let (channels, vod, series) = {
                let st = lock(&self.inner.reader);
                (
                    st.channel_count(&id, None).unwrap_or(0),
                    st.vod_count(&id, None).unwrap_or(0),
                    st.series_count(&id, None).unwrap_or(0),
                )
            };
            self.inner.emit(RuntimeEvent::SourceRefreshed {
                source_id: id,
                channels: channels as u32,
                vod: vod as u32,
                series: series as u32,
            });
        }
        self.inner.emit(RuntimeEvent::StateChanged);
    }

    fn migrate_refresh_hours(&self) -> Result<()> {
        let mut store = lock(&self.inner.writer);
        if store.get_setting("refresh_24h_migrated")?.as_deref() == Some("1") { return Ok(()); }
        for mut source in store.sources()? {
            if source.refresh_hours == Some(12) || source.refresh_hours.is_none() {
                source.refresh_hours = Some(24);
                store.add_source(&source)?;
            }
        }
        store.set_setting("refresh_24h_migrated", "1")?;
        Ok(())
    }
    fn load_initial_state(&self) -> Result<()> {
        self.migrate_refresh_hours()?;
        let (settings, sources, profile) = {
            let st = lock(&self.inner.reader);
            let settings = st
                .get_setting(SETTING_APP)?
                .and_then(|j| serde_json::from_str::<Settings>(&j).ok());
            (settings, st.sources()?, st.get_setting(SETTING_PROFILE)?)
        };
        let id = profile.unwrap_or_else(|| "1".into());
        let requires_pin = id.parse::<i64>().ok().is_some_and(|id| lock(&self.inner.reader).has_profile_pin(id).unwrap_or(true));
        if requires_pin {
            *lock(&self.inner.locked_previous_profile) = id.parse().ok();
            // O perfil zero não existe: as consultas sensíveis falham fechadas até a autenticação.
            lock(&self.inner.core).dispatch(Action::SelectProfile { id: "0".into(), name: String::new() });
        } else {
            self.inner.dispatch(Action::SelectProfile { name: id.clone(), id });
        }
        if let Some(s) = settings {
            self.dispatch(Action::SettingsLoaded(Box::new(s)));
        }
        self.dispatch(Action::SourcesLoaded(sources));
        Ok(())
    }

    /// Define o ouvinte de eventos (substitui o anterior). Chamado em threads de trabalho.
    pub fn set_listener(&self, l: Option<Listener>) {
        *lock(&self.inner.listener) = l;
    }

    /// Estado atual (barato).
    pub fn snapshot(&self) -> Arc<AppState> {
        lock(&self.inner.core).snapshot()
    }

    pub fn set_anonymous(&self, enabled: bool) {
        self.inner.anonymous.store(enabled, Ordering::SeqCst);
        lock(&self.inner.core).set_anonymous(enabled);
        // Detalhes abertos em sessão anônima não alimentam o gosto por título nem os candidatos.
        lock(&self.inner.writer).set_record_taste(!enabled);
    }

    /// Estado anônimo agora; quem inicia uma busca de detalhes o captura e o repassa a
    /// `save_metadata`, para que sair do anônimo no meio dela não grave o gosto.
    pub(crate) fn is_anonymous(&self) -> bool {
        self.inner.anonymous.load(Ordering::SeqCst)
    }

    pub(crate) fn save_metadata(
        &self,
        started_anonymous: bool,
        kind: iptv_core::metadata::MetadataKind,
        source_id: &str,
        item_id: &str,
        meta: &iptv_core::metadata::MediaMetadata,
        now: i64,
    ) -> Result<()> {
        let record = !started_anonymous && !self.is_anonymous();
        lock(&self.inner.writer).save_media_metadata_opts(kind, source_id, item_id, meta, Some(now), record)?;
        Ok(())
    }

    pub fn take_last_channel(&self, source: &str, id: &str) -> Option<iptv_core::model::Channel> {
        lock(&self.inner.core).take_last_channel(source, id)
    }

    pub fn restore_last_channel(&self, channel: iptv_core::model::Channel) {
        lock(&self.inner.core).restore_last_channel(channel);
    }

    /// Perfil aguardando autenticação após a abertura, se houver.
    pub fn pending_profile_id(&self) -> Option<i64> { *lock(&self.inner.locked_previous_profile) }

    /// Ticket de acesso para um pedido de reprodução: a geração atual, ou um valor que nunca
    /// confirma quando há uma mudança de acesso em andamento.
    pub fn access_ticket(&self) -> u64 { self.inner.access_ticket() }

    /// O ticket só vale se nenhuma mudança de acesso está em andamento e a geração não mudou.
    pub fn access_ticket_valid(&self, ticket: u64) -> bool { self.inner.access_ticket_valid(ticket) }

    /// Inicia uma mudança de acesso: invalida na hora os tickets em voo.
    pub fn begin_access_change(&self) -> AccessChangeGuard { self.inner.begin_access_change() }

    /// Impede troca de perfil enquanto uma consulta de catálogo captura e filtra seus dados.
    pub fn profile_guard(&self) -> MutexGuard<'_, ()> {
        lock(&self.inner.profile_gate)
    }

    /// Aplica a ação, publica o estado e executa os efeitos resultantes.
    pub fn dispatch(&self, action: Action) {
        if let Action::SelectProfile { id, name } = &action {
            if let Ok(id) = id.parse() { let _ = self.select_profile(id, name.clone(), None); }
            return;
        }
        if matches!(&action, Action::AddSource(_) | Action::RemoveSource(_) | Action::Navigate(iptv_app::Screen::Settings)) {
            let current = self.snapshot().profile.id.parse().unwrap_or(1);
            if lock(&self.inner.reader).child_policy(current).map_or(true, |p| p.child) { return; }
        }
        if matches!(&action, Action::Key(_) | Action::KeyCode(_)) {
            let snapshot = self.snapshot();
            let key = match &action { Action::Key(key) => Some(*key), Action::KeyCode(code) => snapshot.settings.keys.resolve(*code), _ => None };
            if key == Some(iptv_app::keys::Key::Ok) {
                let current = snapshot.profile.id.parse().unwrap_or(1);
                if lock(&self.inner.reader).child_policy(current).map_or(true, |p| p.child) {
                    let mut preview = (*snapshot).clone();
                    iptv_app::reduce(&mut preview, action.clone());
                    if preview.screen == iptv_app::Screen::Settings { return; }
                }
            }
        }
        if let Action::AddSource(source) = &action { self.forget_stale_alt_server(source); }
        self.inner.dispatch(action);
    }

    /// Antes de usar a fonte alterada: o alternativo do servidor ou usuário anterior não pode receber a senha nova.
    fn forget_stale_alt_server(&self, source: &Source) {
        let owner = |s: &Source| iptv_core::altserver::owner(&s.url, s.username.as_deref());
        if self.snapshot().sources.iter().any(|old| old.id == source.id && owner(old) != owner(source)) {
            let _ = self.set_alt_server(&source.id, None);
        }
    }

    /// Valida a troca de perfil (existência e PIN) sem invalidar tickets; devolve o perfil atual.
    /// Exige `profile_gate` já adquirida pelo chamador.
    fn check_select_profile(&self, id: i64, pin: Option<&str>) -> Result<i64> {
        let current = self.snapshot().profile.id.parse().unwrap_or(1);
        let st = lock(&self.inner.reader);
        if !st.profiles()?.iter().any(|p| p.id == id) {
            return Err(iptv_store::StoreError::NotFound(format!("perfil {id}")).into());
        }
        if current != id {
            let previous = if current == 0 { *lock(&self.inner.locked_previous_profile) } else { Some(current) };
            let leaving_child = previous.is_some_and(|previous| previous != id && st.child_policy(previous).map_or(true, |policy| policy.child)) && st.has_pin()?;
            let target_locked = st.has_profile_pin(id)?;
            if leaving_child || target_locked {
                let pin = pin.unwrap_or("");
                if pin.is_empty() { return Err(iptv_store::StoreError::WrongPin.into()); }
                // Uma entrada válida no perfil não conta como erro no PIN parental.
                let own = !leaving_child && target_locked && st.verify_profile_pin(id, pin)?;
                let parental = !own && st.has_pin()? && if target_locked { st.verify_parental_for_profile(id, pin)? } else { st.verify_pin(pin)? };
                if !own && !parental { return Err(iptv_store::StoreError::WrongPin.into()); }
            }
        }
        Ok(current)
    }

    /// Diz se a troca mudaria de perfil, depois de validá-la, sem invalidar tickets: tentativas
    /// que falham (PIN errado) ou escolhem o mesmo perfil não são mudança de acesso.
    pub fn precheck_select_profile(&self, id: i64, pin: Option<&str>) -> Result<bool> {
        let _gate = lock(&self.inner.profile_gate);
        Ok(self.check_select_profile(id, pin)? != id)
    }

    /// Troca de perfil com autenticação quando o perfil atual é infantil.
    /// Devolve `true` se o perfil ativo mudou (ou seja, houve mudança de acesso).
    pub fn select_profile(&self, id: i64, name: String, pin: Option<&str>) -> Result<bool> {
        let gate = lock(&self.inner.profile_gate);
        // Valida antes de abrir a mudança de acesso: falha ou perfil igual não invalidam tickets.
        let current = self.check_select_profile(id, pin)?;
        let change = (current != id).then(|| self.inner.begin_access_change());
        let st = lock(&self.inner.reader);
        let target_child = st.child_policy(id)?.child;
        drop(st);
        // A seleção infantil precisa sobreviver a uma interrupção antes da fila assíncrona.
        lock(&self.inner.writer).set_setting(SETTING_PROFILE, &id.to_string())?;
        *lock(&self.inner.locked_previous_profile) = None;
        let mut effects = Vec::new();
        if current != id && target_child {
            let sessions: Vec<_> = self.snapshot().sessions.items().iter().map(|s| s.id).collect();
            for session in sessions { effects.extend(lock(&self.inner.core).dispatch(Action::CloseSession(session))); }
            effects.extend(lock(&self.inner.core).dispatch(Action::ClearSensitiveView));
            if self.snapshot().screen == iptv_app::Screen::Settings {
                effects.extend(lock(&self.inner.core).dispatch(Action::Navigate(iptv_app::Screen::Home)));
            }
        }
        effects.extend(lock(&self.inner.core).dispatch(Action::SelectProfile { id: id.to_string(), name }));
        drop(gate);
        drop(change);
        for effect in effects { self.inner.execute(effect); }
        self.inner.emit(RuntimeEvent::StateChanged);
        Ok(current != id)
    }

    /// Ao remover o perfil ativo, mantém a escolha protegida até a autenticação.
    pub fn choose_after_profile_removal(&self, next: i64) -> Result<()> {
        let gate = lock(&self.inner.profile_gate);
        let change = self.inner.begin_access_change();
        if !lock(&self.inner.reader).has_profile_pin(next)? { return Err(iptv_store::StoreError::Invalid("perfil não protegido".into()).into()); }
        lock(&self.inner.writer).set_setting(SETTING_PROFILE, &next.to_string())?;
        *lock(&self.inner.locked_previous_profile) = None;
        let effects = lock(&self.inner.core).dispatch(Action::SelectProfile { id: "0".into(), name: String::new() });
        drop(gate);
        drop(change);
        for effect in effects { if !matches!(effect, Effect::PersistActiveProfile { .. }) { self.inner.execute(effect); } }
        self.inner.emit(RuntimeEvent::StateChanged);
        Ok(())
    }

    pub fn verify_current_profile_access(&self, id: i64, pin: &str) -> Result<bool> {
        let _gate = lock(&self.inner.profile_gate);
        if self.pending_profile_id().is_some() || self.snapshot().profile.id.parse::<i64>().ok() != Some(id) { return Ok(false); }
        let st = lock(&self.inner.reader);
        if !st.has_profile_pin(id)? { return Ok(false); }
        if st.verify_profile_pin(id, pin)? { return Ok(true); }
        Ok(st.has_pin()? && st.verify_parental_for_profile(id, pin)?)
    }

    /// Verifica o PIN do perfil principal (ou recuperação parental), se o perfil principal tiver PIN.
    pub fn verify_main_profile_pin(&self, pin: &str) -> Result<bool> {
        let _gate = lock(&self.inner.profile_gate);
        if self.pending_profile_id().is_some() {
            return Ok(false);
        }
        let st = lock(&self.inner.reader);
        let profiles = st.profiles()?;
        let main_id = profiles
            .iter()
            .find(|p| p.id == iptv_store::DEFAULT_PROFILE_ID)
            .or_else(|| profiles.first())
            .map(|p| p.id)
            .unwrap_or(iptv_store::DEFAULT_PROFILE_ID);
        if !st.has_profile_pin(main_id)? {
            return Ok(true);
        }
        if st.verify_profile_pin(main_id, pin)? {
            return Ok(true);
        }
        Ok(st.has_pin()? && st.verify_parental_for_profile(main_id, pin)?)
    }

    pub fn set_parental_pin(&self, pin: &str, proofs: Option<&[(i64, String)]>) -> Result<()> {
        let _gate = lock(&self.inner.profile_gate);
        let _change = self.inner.begin_access_change();
        let mut writer = lock(&self.inner.writer);
        match proofs { Some(proofs) => writer.set_pin_with_profiles(pin, proofs)?, None => writer.set_pin(pin)? }
        Ok(())
    }

    /// Serializa alterações de PIN com todas as rotas de troca de perfil.
    pub fn set_profile_pin(&self, id: i64, auth: &str, new_pin: &str, ask_on_open: bool) -> Result<()> {
        let _gate = lock(&self.inner.profile_gate);
        let _change = self.inner.begin_access_change();
        let current = self.snapshot().profile.id.parse().unwrap_or(0);
        lock(&self.inner.writer).set_profile_pin(id, current, auth, new_pin, ask_on_open)?;
        Ok(())
    }

    pub fn set_child_policy(&self, id: i64, policy: &ChildPolicy, pin: &str) -> Result<()> {
        let gate = lock(&self.inner.profile_gate);
        let change = self.inner.begin_access_change();
        lock(&self.inner.writer).set_child_policy(id, policy, pin)?;
        let current = self.snapshot().profile.id.parse().unwrap_or(1);
        let mut effects = Vec::new();
        if policy.child && current == id {
            let sessions: Vec<_> = self.snapshot().sessions.items().iter().map(|s| s.id).collect();
            for session in sessions { effects.extend(lock(&self.inner.core).dispatch(Action::CloseSession(session))); }
            effects.extend(lock(&self.inner.core).dispatch(Action::ClearSensitiveView));
            if self.snapshot().screen == iptv_app::Screen::Settings {
                effects.extend(lock(&self.inner.core).dispatch(Action::Navigate(iptv_app::Screen::Home)));
            }
            let query = self.snapshot().catalog.query.clone();
            effects.extend(lock(&self.inner.core).dispatch(Action::SetSearchQuery(query)));
        }
        drop(gate);
        drop(change);
        for effect in effects { self.inner.execute(effect); }
        self.inner.emit(RuntimeEvent::StateChanged);
        Ok(())
    }

    /// Leitura no banco (conexão da UI; nunca espera atualizações em segundo plano).
    pub fn read<R>(&self, f: impl FnOnce(&Store) -> R) -> R {
        f(&lock(&self.inner.reader))
    }

    /// Escrita curta no banco (favoritos, progresso, PIN...). A conexão de trabalho pesado é a
    /// mesma; escritas curtas só esperam a transação de uma atualização em curso.
    pub fn write<R>(&self, f: impl FnOnce(&mut Store) -> R) -> R {
        f(&mut lock(&self.inner.writer))
    }

    pub fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.inner.secrets
    }

    pub fn net_config(&self) -> &NetConfig {
        &self.inner.net_cfg
    }

    /// Hosts com HTTP simples liberados pelo usuário nas configurações.
    pub fn allowed_hosts(&self) -> Vec<String> {
        self.snapshot().settings.allowed_cleartext_hosts.clone()
    }

    fn fetch_hls(
        &self,
        url: &str,
        user_agent: &str,
        referer: Option<&str>,
        deadline: Duration,
        cancel: &AtomicBool,
    ) -> std::result::Result<(String, Vec<u8>), iptv_net::NetError> {
        /// Uma playlist mestre tem poucos KiB; acima disso não é o caso que se quer resolver.
        const MASTER_LIMIT: u64 = 1024 * 1024;
        if !iptv_core::hls::looks_like_hls(url) {
            return Err(iptv_net::NetError::Parse("not hls".into()));
        }
        let sources = lock(&self.inner.reader)
            .sources()
            .map_err(|_| iptv_net::NetError::Timeout)?;
        let cfg = self.inner.net_cfg.clone();
        let limit = cfg.max_decoded.for_kind(iptv_core::limits::ResourceKind::M3u).min(MASTER_LIMIT);
        let mut http = iptv_net::HttpClient::new(&sources, cfg);
        // pedido explícito de reprodução: o host do endereço está liberado, como no guia por URL
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .ok_or_else(|| iptv_net::NetError::Parse("bad url".into()))?;
        http.allow_host(&host);
        for allowed in self.allowed_hosts() {
            http.allow_host(&allowed);
        }
        let opts = RequestOpts {
            user_agent: Some(user_agent.to_string()),
            referer: referer.map(str::to_string),
            ..RequestOpts::default()
        };
        http.fetch_playlist(url, &opts, limit, deadline, cancel)
    }

    /// Endereço da variante a reproduzir quando `url` é uma playlist mestre HLS (ver
    /// [`iptv_core::hls::select_variant`]). Usa a rede das fontes (DNS escolhido, política de texto
    /// puro) e não deixa conexão aberta. `None` em qualquer dúvida: reproduzir `url` como está. Há um
    /// prazo total curto, e `cancel` desiste entre um pedaço e outro da resposta.
    pub fn hls_variant(
        &self,
        url: &str,
        user_agent: &str,
        referer: Option<&str>,
        max_height: u32,
        cancel: &AtomicBool,
    ) -> Option<String> {
        const MASTER_DEADLINE: Duration = Duration::from_secs(5);
        let (address, body) = self.fetch_hls(url, user_agent, referer, MASTER_DEADLINE, cancel).ok()?;
        iptv_core::hls::select_variant(&body, &address, max_height)
    }

    /// Inspeção da playlist HLS em `url`: lê a playlist inicial e, em fluxos ao vivo cuja mestre
    /// escolhe uma variante, lê sequencialmente também a variante escolhida dentro do mesmo prazo
    /// total (fechando cada conexão ao terminar) para verificar redirecionamentos e origem dos
    /// segmentos antes de ligar `libcurl`. Filmes (`!live`) continuam em pedido único. Preserva
    /// o status HTTP quando uma das etapas falha por HTTP.
    pub fn hls_target(
        &self,
        url: &str,
        user_agent: &str,
        referer: Option<&str>,
        max_height: u32,
        live: bool,
        cancel: &AtomicBool,
    ) -> iptv_core::hls::HlsProbe {
        self.probe_hls_target(url, user_agent, (referer, max_height), live, None, cancel)
    }

    /// Resolve a fresh live variant for playback without spending its first request on a probe.
    pub fn retry_live_hls_target(
        &self,
        url: &str,
        user_agent: &str,
        max_height: u32,
        failed_variant: &str,
        cancel: &AtomicBool,
    ) -> iptv_core::hls::HlsProbe {
        self.probe_hls_target(
            url,
            user_agent,
            (None, max_height),
            true,
            Some(failed_variant),
            cancel,
        )
    }

    fn probe_hls_target(
        &self,
        url: &str,
        user_agent: &str,
        (referer, max_height): (Option<&str>, u32),
        live: bool,
        failed_variant: Option<&str>,
        cancel: &AtomicBool,
    ) -> iptv_core::hls::HlsProbe {
        use iptv_core::hls::HlsProbe;
        const MASTER_DEADLINE: Duration = Duration::from_secs(5);
        let http_code = |err: &iptv_net::NetError| match err {
            iptv_net::NetError::Http(code) => Some(*code),
            _ => None,
        };
        let started = std::time::Instant::now();
        let (address, body) =
            match self.fetch_hls(url, user_agent, referer, MASTER_DEADLINE, cancel) {
                Ok(ok) => ok,
                Err(err) => {
                    return HlsProbe {
                        target: None,
                        status: http_code(&err),
                    }
                }
            };
        let Some(mut target) = iptv_core::hls::inspect_playback_target(
            &body,
            &address,
            max_height,
            live,
            failed_variant,
        ) else {
            return HlsProbe::default();
        };
        if failed_variant.is_some() {
            let target = (!target.master || target.url != address).then_some(target);
            return HlsProbe {
                target,
                status: None,
            };
        }
        if !live || !target.master || target.url == address {
            return HlsProbe { target: Some(target), status: None };
        }
        if cancel.load(Ordering::SeqCst) {
            return HlsProbe::default();
        }
        let left = MASTER_DEADLINE.saturating_sub(started.elapsed());
        if left.is_zero() {
            return HlsProbe {
                target: Some(target),
                status: None,
            };
        }
        match self.fetch_hls(&target.url, user_agent, referer, left, cancel) {
            Ok((var_address, var_body)) => {
                if cancel.load(Ordering::SeqCst) {
                    return HlsProbe::default();
                }
                if let Some(inspected) = iptv_core::hls::inspect_target(&var_body, &var_address, max_height) {
                    if !inspected.master {
                        target.segments = inspected.segments;
                        target.same_origin = inspected.same_origin;
                    }
                }
                target.url = var_address;
                HlsProbe {
                    target: Some(target),
                    status: None,
                }
            }
            Err(_) if cancel.load(Ordering::SeqCst) => HlsProbe::default(),
            Err(err) => HlsProbe {
                target: Some(target),
                status: http_code(&err),
            },
        }
    }

    /// Fontes em atualização neste momento.
    pub fn busy_sources(&self) -> Vec<String> {
        lock(&self.inner.busy).iter().cloned().collect()
    }

    /// Último erro de atualização da fonte, se houver.
    pub fn last_error(&self, source_id: &str) -> Option<String> {
        lock(&self.inner.errors).get(source_id).map(|(message, _)| message.clone())
    }

    pub fn last_error_details(&self, source_id: &str) -> Option<(String, String)> {
        lock(&self.inner.errors).get(source_id).cloned()
    }

    /// Altera as configurações (cópia do estado atual), publica e persiste.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.snapshot().settings.clone();
        f(&mut s);
        self.dispatch(Action::SettingsLoaded(Box::new(s.clone())));
        self.inner.execute(Effect::PersistSettings(Box::new(s)));
    }

    /// Grava a lista de fontes como está, sem atualizar o conteúdo (ex.: só o intervalo mudou). Quem não estiver
    /// na lista é apagado: parta sempre da lista atual.
    pub fn save_sources(&self, sources: Vec<Source>) {
        self.dispatch(Action::SourcesLoaded(sources.clone()));
        self.inner.execute(Effect::PersistSources(sources));
    }

    /// Recarrega a lista de fontes do banco para o estado (após importações diretas).
    pub fn reload_sources(&self) -> Result<()> {
        let sources = lock(&self.inner.reader).sources()?;
        self.dispatch(Action::SourcesLoaded(sources));
        Ok(())
    }

    /// Cancela o trabalho de chave `key` (ex.: `"fetch:ID"`).
    pub fn cancel(&self, key: &str) {
        if let Some(j) = lock(&self.inner.jobs).get(key) {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Cancela todos os trabalhos em andamento.
    pub fn cancel_all(&self) {
        for j in lock(&self.inner.jobs).values() {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Espera os trabalhos terminarem (testes e encerramento). `false` se estourou o prazo.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let (m, cv) = &self.inner.running;
        let deadline = Instant::now() + timeout;
        let mut n = lock(m);
        while *n > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            n = cv
                .wait_timeout(n, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    // ---------------------------------------------------------- operações diretas

    /// Atualiza uma fonte de forma síncrona (a thread chamadora faz o trabalho).
    pub fn refresh_source_blocking(
        &self,
        source: &Source,
        cancel: &Arc<AtomicBool>,
    ) -> Result<RefreshStats> {
        let profile = self.snapshot().profile.id.parse().unwrap_or(1);
        if lock(&self.inner.reader).child_policy(profile).map_or(true, |p| p.child) {
            return Err(iptv_store::StoreError::Locked.into());
        }
        self.inner.refresh_source(source, cancel)
    }

    /// Importa uma lista M3U a partir de bytes (arquivo escolhido pelo usuário).
    pub fn import_m3u_bytes(&self, source: &Source, bytes: &[u8]) -> Result<RefreshStats> {
        self.import_m3u_reader(source, bytes)
    }

    /// Imports a local playlist without buffering the input in memory.
    pub fn import_m3u_reader(&self, source: &Source, reader: impl std::io::Read) -> Result<RefreshStats> {
        self.inner.flush_persist();
        let profile = self.snapshot().profile.id.parse().unwrap_or(1);
        if lock(&self.inner.reader).child_policy(profile).map_or(true, |p| p.child) {
            return Err(iptv_store::StoreError::Locked.into());
        }
        let base = url::Url::parse(&source.url).ok();
        let parsed = iptv_core::m3u::parse_catalog_reader(reader, base.as_ref(), &source.id)
            .map_err(|e| RuntimeError::Io(e.to_string()))?;
        let fetched = sync::from_parsed_catalog(source, parsed);
        self.inner.store_fetched(source, fetched, &Arc::new(AtomicBool::new(false)))
    }

    /// Importa um XMLTV (corpo já aberto) em lotes; devolve o número de programas gravados.
    pub fn import_epg_reader(
        &self,
        reader: impl std::io::BufRead,
        cancel: &Arc<AtomicBool>,
    ) -> Result<u64> {
        self.inner.import_epg(reader, cancel)
    }

    /// Baixa e importa um XMLTV de `url` (o host é liberado por ser pedido explícito do usuário).
    pub fn import_epg_url_blocking(&self, url: &str, cancel: &Arc<AtomicBool>) -> Result<u64> {
        let sources = lock(&self.inner.reader).sources()?;
        let mut http = iptv_net::HttpClient::new(&sources, self.inner.job_net("epg".into(), Inner::epg_on_hold, cancel));
        if let Some(h) = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
        {
            http.allow_host(&h);
        }
        for h in self.allowed_hosts() {
            http.allow_host(&h);
        }
        let body = http
            .fetch_xmltv_with(url, &RequestOpts::default())
            .map_err(|e| RuntimeError::from_net_cancelable(e, cancel))?;
        let r = std::io::BufReader::new(CancelReader::new(body, Arc::clone(cancel)));
        self.inner.import_epg(r, cancel)
    }

    /// Dispara a importação de EPG em segundo plano (chave `epg`).
    pub fn import_epg_url_async(&self, url: String) {
        let me = self.clone();
        self.inner.spawn_job("epg".into(), move |cancel| {
            match me.import_epg_url_blocking(&url, cancel) {
                Ok(n) => me.inner.emit(RuntimeEvent::EpgImported { programmes: n }),
                Err(RuntimeError::Cancelled) => {}
                Err(e) => me.inner.emit(RuntimeEvent::EpgFailed {
                    message: e.user_message(),
                }),
            }
        });
    }

    /// Baixa e importa um XMLTV para uma fonte específica da tabela `epg_sources`.
    pub fn import_epg_source_blocking(
        &self,
        epg_source_id: &str,
        cancel: &Arc<AtomicBool>,
    ) -> Result<u64> {
        if self.inner.epg_origin_disabled(epg_source_id) { return Ok(0); }
        let src = lock(&self.inner.reader)
            .epg_source(epg_source_id)?
            .ok_or_else(|| RuntimeError::Invalid(iptv_core::epg::epg_err::UNKNOWN_SOURCE.into()))?;
        // Dois jobs da mesma fonte nunca escrevem no mesmo parcial ao mesmo tempo (o job antigo é cancelado sem espera).
        let Some(_source_guard) = self.inner.epg_locks.acquire(epg_source_id, cancel, Duration::from_secs(60)) else {
            return Err(if cancel.load(Ordering::Relaxed) { RuntimeError::Cancelled } else { RuntimeError::Io(iptv_core::epg::epg_err::IO_ERROR.into()) });
        };
        // Fim da gravação do parcial (com `true` quando este download foi uma retomada).
        let mut tee_handle: Option<(epg_partial::TeeHandle, bool)> = None;
        let mut expected_total: Option<u64> = None;
        let res = (|| -> Result<u64> {
            let sources = lock(&self.inner.reader).sources()?;
            let mut http = iptv_net::HttpClient::new(&sources, self.inner.job_net(format!("epg-src:{epg_source_id}"), Inner::epg_on_hold, cancel));
            let epg_url = if let Some(key) = src.url.strip_prefix("epg-secret://") {
                self.inner.secrets.get(key)?.ok_or(RuntimeError::MissingSecret)?
            } else { src.url.clone() };
            if let Some(h) = url::Url::parse(&epg_url)
                .ok()
                .and_then(|u| u.host_str().map(String::from))
            {
                http.allow_host(&h);
            }
            for h in self.allowed_hosts() {
                http.allow_host(&h);
            }
            let meta_key = format!("epg_http:{epg_source_id}");
            let prior = if src.last_loaded_at.is_some() {
                lock(&self.inner.reader).get_setting(&meta_key).ok().flatten().and_then(|s| serde_json::from_str::<iptv_net::RemoteMeta>(&s).ok())
            } else { None };
            // Parcial do download interrompido (pela reprodução, p.ex.): retoma com `Range`/`If-Range` em UMA conexão.
            let partial_dir = self.inner.index_path.parent().map(Path::to_path_buf).unwrap_or_default();
            // Se a lista de fontes não pôde ser lida, não se varre nada (poderia apagar o parcial de outra fonte).
            if let Ok(known) = lock(&self.inner.reader).epg_sources() {
                let known_ids: Vec<String> = known.into_iter().map(|s| s.id).collect();
                epg_partial::sweep(&partial_dir, &known_ids, unix_now());
            }
            // Servidor que ignora `Range`: sem parcial nesta fonte (nada a reler nem a guardar).
            let no_range = epg_partial::is_no_range(&partial_dir, epg_source_id, &epg_url, unix_now());
            if no_range { epg_partial::clear(&partial_dir, epg_source_id); }
            let resume_info = if no_range { None } else { epg_partial::load(&partial_dir, epg_source_id, &epg_url, unix_now()) };
            let resume = resume_info.as_ref().and_then(|info| info.validator().map(|validator| iptv_net::ResumePoint { validator, offset: info.bytes, total: info.http.length }));
            let opts = RequestOpts::default();
            let attempt = match http.fetch_xmltv_raw(&epg_url, &opts, prior.as_ref(), resume) {
                Err(iptv_net::NetError::Connect | iptv_net::NetError::ConnectionClosed) if !cancel.load(Ordering::Relaxed) && !self.inner.epg_on_hold() => {
                    // Uma conexão interrompida antes dos cabeçalhos pode ser transitória.
                    // Repete uma única vez, sem repetir autenticação ou erros de formato.
                    std::thread::sleep(Duration::from_millis(100));
                    if cancel.load(Ordering::Relaxed) || self.inner.epg_on_hold() { return Err(RuntimeError::Cancelled); }
                    http.fetch_xmltv_raw(&epg_url, &opts, prior.as_ref(), resume)
                        .map_err(|e| RuntimeError::from_net_cancelable(e, cancel))
                }
                result => result.map_err(|e| RuntimeError::from_net_cancelable(e, cancel)),
            };
            // Retomada recusada ou resposta de faixa incoerente: o parcial não serve mais e a próxima vez começa limpa.
            // Erro HTTP passageiro (429, 5xx) não apaga: só 416/412, validador mudado (200) e faixa incoerente.
            if resume.is_some() && matches!(&attempt, Err(RuntimeError::Net(iptv_net::NetError::Http(412 | 416) | iptv_net::NetError::Parse(_)))) {
                epg_partial::clear(&partial_dir, epg_source_id);
            }
            let mut fetched = attempt?;
            if matches!(fetched, iptv_net::RawXmltv::RangeUnusable) {
                // 206 em pedaços (sem `Content-Length`) ou codificado: o corpo não é o arquivo cru, então não dá para
                // continuar nem guardar. Não é falha do guia (nada de erro, contador ou recuo): marca "sem faixa" por 7
                // dias, como o servidor que ignora `Range`, solta a conexão sem ler o corpo e baixa o guia inteiro em
                // seguida (sequencial, uma conexão por vez), sem guardar parcial.
                epg_partial::clear(&partial_dir, epg_source_id);
                epg_partial::mark_no_range(&partial_dir, epg_source_id, &epg_url, unix_now());
                if cancel.load(Ordering::Relaxed) || self.inner.epg_on_hold() { return Err(RuntimeError::Cancelled); }
                fetched = http.fetch_xmltv_raw(&epg_url, &opts, prior.as_ref(), None).map_err(|e| RuntimeError::from_net_cancelable(e, cancel))?;
            }
            let (raw_body, meta): (Box<dyn std::io::Read + Send>, iptv_net::RemoteMeta) = match fetched {
                iptv_net::RawXmltv::NotModified => {
                    epg_partial::clear(&partial_dir, epg_source_id);
                    let _ = lock(&self.inner.writer).set_setting(&format!("epg_checked:{epg_source_id}"), &unix_now().to_string());
                    return Ok(src.programme_count);
                }
                // Só sai de `fetch_xmltv_raw` com `resume`, e o `RangeUnusable` já foi tratado acima (a nova chamada é sem faixa).
                iptv_net::RawXmltv::RangeUnusable => return Err(RuntimeError::Io(iptv_core::epg::epg_err::IO_ERROR.into())),
                iptv_net::RawXmltv::Full { reader, meta, encoded } => {
                    // Guia novo inteiro (200): o parcial antigo não vale mais.
                    if let Some(point) = resume {
                        // 200 ao mesmo arquivo (mesmo validador) = o servidor ignora `Range`: não guardar parcial aqui.
                        if meta.etag.as_deref() == Some(point.validator) || meta.last_modified.as_deref() == Some(point.validator) {
                            epg_partial::mark_no_range(&partial_dir, epg_source_id, &epg_url, unix_now());
                        }
                    }
                    let ranges_ignored = epg_partial::is_no_range(&partial_dir, epg_source_id, &epg_url, unix_now());
                    if !encoded { expected_total = meta.length; }
                    // Resposta com `Content-Encoding`: os bytes lidos não são os do arquivo, então não há retomada.
                    if encoded || ranges_ignored {
                        epg_partial::clear(&partial_dir, epg_source_id);
                        (reader, meta)
                    } else {
                        match epg_partial::tee(&partial_dir, epg_source_id, &epg_url, &meta, None, reader) {
                            Ok((tee, handle)) => { tee_handle = Some((handle, false)); (Box::new(tee), meta) }
                            Err(reader) => (reader, meta),
                        }
                    }
                }
                iptv_net::RawXmltv::Resumed { reader, meta: _, total } => {
                    expected_total = Some(total);
                    let Some(info) = resume_info.as_ref() else { return Err(RuntimeError::Invalid(iptv_core::epg::epg_err::IO_ERROR.into())) };
                    let prefix = epg_partial::prefix_reader(&partial_dir, epg_source_id, info.bytes).map_err(|_| RuntimeError::Io(iptv_core::epg::epg_err::IO_ERROR.into()))?;
                    let http_meta = info.http.clone();
                    match epg_partial::tee(&partial_dir, epg_source_id, &epg_url, &http_meta, Some(info.bytes), reader) {
                        Ok((tee, handle)) => { tee_handle = Some((handle, true)); (Box::new(std::io::Read::chain(prefix, tee)), http_meta) }
                        Err(_) => return Err(RuntimeError::Io(iptv_core::epg::epg_err::IO_ERROR.into())),
                    }
                }
            };
            let body = iptv_net::decode_xmltv_with(raw_body, http.config().max_decoded.xmltv).map_err(|e| RuntimeError::from_net_cancelable(e, cancel))?;
            let mut r = std::io::BufReader::new(CancelReader::new(body, Arc::clone(cancel)));
            let now = unix_now();
            let offset_secs = i64::from(src.offset_minutes) * 60;
            let keep_from = (now - 6 * 3600) - offset_secs;
            let keep_to = (now + 7 * 86400) - offset_secs;
            let mut channels = Vec::new();
            let mut by_ch: HashMap<String, Vec<iptv_core::model::Programme>> = HashMap::new();
            let mut failure: Option<RuntimeError> = None;
            let max_programmes = http.config().max_decoded.programmes;
            let mut kept = 0usize;
            let parsed = xmltv::for_each(&mut r, |item| {
                if failure.is_some() {
                    return;
                }
                if cancel.load(Ordering::Relaxed) {
                    failure = Some(RuntimeError::Cancelled);
                    return;
                }
                match item {
                    XmltvItem::Channel(c) => channels.push(c),
                    XmltvItem::Programme(mut p) => {
                        if p.stop < keep_from || p.start > keep_to {
                            return;
                        }
                        if let Some(d) = p.desc.as_mut() {
                            if d.chars().count() > 240 {
                                *d = d.chars().take(240).collect();
                            }
                        }
                        // acima do teto o guia inteiro é recusado: um guia parcial não troca o que já existe
                        kept += 1;
                        if kept > max_programmes {
                            failure = Some(RuntimeError::Io(iptv_core::epg::epg_err::TOO_LARGE.into()));
                            by_ch = HashMap::new();
                            return;
                        }
                        by_ch.entry(p.channel_id.clone()).or_default().push(p);
                    }
                }
            });
            if let Some(e) = failure {
                return Err(e);
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(RuntimeError::Cancelled);
            }
            // Lê o que sobrou (cauda do gzip) para que a contagem de bytes seja a do documento inteiro. Depois de
            // erro de XML não drena: para e fecha a conexão.
            if parsed.is_ok() {
                let _ = std::io::copy(&mut r, &mut std::io::sink());
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(RuntimeError::Cancelled);
            }
            let stats = parsed.map_err(|e| match e {
                xmltv::XmltvError::Xml(_) => {
                    RuntimeError::Invalid(iptv_core::epg::epg_err::INVALID_XML.into())
                }
                // Bomba de descompressão: erro próprio e claro (nunca guia truncado publicado).
                xmltv::XmltvError::Io(e) if iptv_core::limits::decoded_too_large(&e).is_some() => {
                    RuntimeError::Io(iptv_core::epg::epg_err::TOO_LARGE.into())
                }
                xmltv::XmltvError::Io(_) => {
                    RuntimeError::Io(iptv_core::epg::epg_err::IO_ERROR.into())
                }
            })?;
            // Guia truncado (menos bytes que o total anunciado) nunca é publicado.
            if let (Some(total), Some((handle, _))) = (expected_total, tee_handle.as_ref()) {
                if handle.seen_bytes() != total {
                    return Err(RuntimeError::Io(iptv_core::epg::epg_err::IO_ERROR.into()));
                }
            }
            let mut declared: HashSet<String> = channels.iter().map(|c| c.id.clone()).collect();
            for cid in by_ch.keys() {
                if declared.insert(cid.clone()) {
                    channels.push(xmltv::XmltvChannel {
                        id: cid.clone(),
                        display_names: Vec::new(),
                        icon: None,
                    });
                }
            }
            let mut all_progs = Vec::new();
            for mut list in by_ch.into_values() {
                iptv_core::epg::normalize_schedule(&mut list);
                all_progs.extend(list);
            }
            let mut writer = lock(&self.inner.writer);
            if channels.is_empty() && all_progs.is_empty() && src.programme_count > 0 {
                // Guia vazio (`<tv></tv>`) não substitui uma grade boa: mantém a anterior e a validação antiga.
                let _ = writer.set_setting(&format!("epg_checked:{epg_source_id}"), &now.to_string());
                return Ok(src.programme_count);
            }
            let (_, prog_count) = writer.replace_epg_source_data(epg_source_id, channels, all_progs, now)?;
            let _ = writer.set_setting(&meta_key, &serde_json::to_string(&meta).unwrap_or_default());
            let _ = writer.set_setting(&format!("epg_checked:{epg_source_id}"), &now.to_string());
            let _ = writer.set_setting(&format!("epg_backoff:{epg_source_id}"), "0");
            let _ = writer.set_setting(&format!("epg_fails:{epg_source_id}"), "0");
            if stats.incomplete {
                writer.record_epg_source_error(epg_source_id, "epg_incomplete")?;
            }
            Ok(prog_count as u64)
        })();
        // Derrubado pela reprodução: não é falha do guia, qualquer que seja o erro que o corte provocou.
        let res = match res {
            Err(_) if cancel.load(Ordering::Relaxed) || self.inner.epg_on_hold() => Err(RuntimeError::Cancelled),
            other => other,
        };
        if let Some((handle, _resumed)) = tee_handle {
            // Reprodução (cancelamento) e queda de rede no meio do corpo (também de um 206) deixam o parcial para
            // a próxima vez continuar; erro de formato ou de descompressão o apaga, para não repetir o mesmo erro.
            let keep = match &res {
                Ok(_) => false,
                Err(RuntimeError::Cancelled) => true,
                // O erro de leitura da rede chega do parser como `Io`, `Net` ou até `Invalid` (XML cortado): o que decide é
                // o leitor de baixo ter falhado ou acabado antes do tamanho anunciado.
                Err(_) => handle.network_failed() || expected_total.is_some_and(|total| handle.ended_early(total)),
            };
            handle.finish(keep, unix_now());
        }
        if let Err(ref e) = res {
            if !matches!(e, RuntimeError::Cancelled) {
                let code = match e {
                    RuntimeError::Invalid(m) if m.starts_with("epg_") => m.clone(),
                    RuntimeError::Io(m) if m.starts_with("epg_") => m.clone(),
                    _ => e.user_message(),
                };
                let _ = lock(&self.inner.writer).record_epg_source_error(epg_source_id, &code);
                let fails_key = format!("epg_fails:{epg_source_id}");
                self.inner.record_epg_failure(&fails_key, &format!("epg_backoff:{epg_source_id}"));
            }
        }
        res
    }

    /// Dispara a importação de uma fonte específica de EPG em segundo plano.
    pub fn import_epg_source_async(&self, epg_source_id: String) {
        if lock(&self.inner.jobs).contains_key(&format!("epg-src:{epg_source_id}")) { return; }
        if self.inner.epg_origin_disabled(&epg_source_id) { return; }
        // Reprodução em andamento: também a atualização manual cede. Fica marcada e retoma em `resume_deferred_epg`.
        let deferred_key = format!("epg_deferred:{epg_source_id}");
        if self.inner.epg_on_hold() {
            self.inner.set_deferred(&deferred_key, true);
            return;
        }
        self.inner.set_deferred(&deferred_key, false);
        let me = self.clone();
        self.inner.spawn_job(format!("epg-src:{epg_source_id}"), move |cancel| {
            match me.import_epg_source_blocking(&epg_source_id, cancel) {
                Ok(n) => {
                    me.inner.emit(RuntimeEvent::EpgImported { programmes: n });
                    me.inner.emit(RuntimeEvent::StateChanged);
                }
                Err(RuntimeError::Cancelled) => {
                    // the video arrived between the check above and this job: nothing else would mark it
                    if !cancel.load(Ordering::Relaxed) && me.inner.epg_on_hold() {
                        me.inner.set_deferred(&format!("epg_deferred:{epg_source_id}"), true);
                    }
                }
                Err(e) => {
                    let lang = lock(&me.inner.core).snapshot().settings.language;
                    let msg = match &e {
                        RuntimeError::Invalid(m) | RuntimeError::Io(m) if m.starts_with("epg_") => {
                            iptv_app::i18n::translate_epg_error(lang, m)
                        }
                        _ => e.user_message(),
                    };
                    // o aviso aparece sozinho na atualização automática: diz de qual guia é
                    let name = me.read(|st| st.epg_source(&epg_source_id).ok().flatten().map(|source| source.name));
                    let msg = match name.as_deref().map(guide_label) {
                        Some(label) => format!("{label}: {msg}"),
                        None => msg,
                    };
                    me.inner.emit(RuntimeEvent::EpgFailed { message: msg });
                    me.inner.emit(RuntimeEvent::StateChanged);
                }
            }
        });
    }

    pub fn retry_provider_epg(&self) {
        self.inner.spawn_provider_probes();
    }

    /// Chamado enquanto o usuário assiste: adia sondagens e atualizações automáticas do guia por `secs` segundos.
    /// Retoma as atualizações de guia adiadas por reprodução (manuais ou não). Sem efeito enquanto há pausa.
    pub fn resume_deferred_epg(&self) {
        if self.inner.epg_on_hold() { return; }
        let pending: Vec<String> = {
            let st = lock(&self.inner.reader);
            st.epg_sources().unwrap_or_default().into_iter()
                .filter(|s| s.enabled && self.inner.is_deferred(&st, &format!("epg_deferred:{}", s.id)))
                .map(|s| s.id).collect()
        };
        for id in pending { self.import_epg_source_async(id); }
        if self.inner.lists_on_hold() { return; }
        let lists: Vec<Source> = {
            let st = lock(&self.inner.reader);
            st.sources().unwrap_or_default().into_iter()
                .filter(|s| self.inner.is_deferred(&st, &format!("fetch_deferred:{}", s.id)))
                .collect()
        };
        for source in lists { self.inner.execute(Effect::FetchSource { source }); }
    }

    pub fn hold_epg_maintenance(&self, secs: i64) {
        self.inner.epg_hold_until.store(unix_now() + secs, Ordering::Relaxed);
    }

    pub fn epg_maintenance_on_hold(&self) -> bool { self.inner.epg_on_hold() }

    pub fn list_refresh_on_hold(&self) -> bool { self.inner.lists_on_hold() }

    /// Antes de abrir um vídeo ou gravar: fecha na hora as conexões de fundo com o provedor (guia, sondagem e lista)
    /// e adia os próximos downloads por `secs` segundos. O que foi interrompido volta em `resume_deferred_epg`.
    pub fn hold_for_playback(&self, secs: i64) {
        self.inner.lists_hold_until.store(unix_now() + secs, Ordering::Relaxed);
        self.hold_epg_maintenance(secs);
        self.abort_background(&["epg-src:", "epg-probe:", "epg", "fetch:"]);
    }

    /// Fim da reprodução: os downloads voltam a ser permitidos sem esperar o prazo.
    pub fn release_playback_hold(&self) {
        self.inner.lists_hold_until.store(0, Ordering::Relaxed);
        self.inner.epg_hold_until.store(0, Ordering::Relaxed);
    }

    /// Cancela e desconecta os trabalhos de fundo cujas chaves começam por um dos prefixos. O soquete é desligado na
    /// hora; a thread pode demorar a notar (no Windows, até o servidor fechar ou o prazo vencer), por isso o trabalho
    /// já sai da lista e pode ser refeito.
    pub fn abort_background(&self, prefixes: &[&str]) {
        let wanted = |key: &str| prefixes.iter().any(|p| if p.ends_with(':') { key.starts_with(p) } else { key == *p });
        // Sockets first, and never behind the database: a long import can hold the writer for seconds while the video
        // (and the screen) waits for this to return.
        let (running, groups) = {
            let mut jobs = lock(&self.inner.jobs);
            let running: Vec<String> = jobs.keys().filter(|key| wanted(key)).cloned().collect();
            for key in &running {
                if let Some(job) = jobs.remove(key) { job.cancel.store(true, Ordering::Relaxed); }
            }
            let mut all = lock(&self.inner.background);
            let keys: Vec<String> = all.keys().filter(|key| wanted(key)).cloned().collect();
            let groups: Vec<Arc<iptv_net::AbortGroup>> = keys.iter().filter_map(|key| all.remove(key)).collect();
            (running, groups)
        };
        for group in groups { group.abort(); }
        let marks = running.iter().filter_map(|key| {
            key.strip_prefix("epg-src:").map(|id| format!("epg_deferred:{id}"))
                .or_else(|| key.strip_prefix("fetch:").map(|id| format!("fetch_deferred:{id}")))
        }).collect();
        self.inner.defer_later(marks);
    }

    /// Carrega episódios (e sinopse) de uma série Xtream sob demanda e grava no catálogo.
    pub fn load_series_info_blocking(&self, source_id: &str, series_id: &str) -> Result<()> {
        if !lock(&self.inner.reader).source_selection().map_or(true, |p| p.enabled(source_id)) {
            return Err(iptv_store::StoreError::Locked.into());
        }
        let started_anonymous = self.is_anonymous();
        let source = lock(&self.inner.reader)
            .source(source_id)?
            .ok_or_else(|| RuntimeError::Invalid(format!("fonte {source_id} não existe")))?;
        let source = self.inner.with_alt(&source);
        let now = unix_now();
        let ((eps, cover, plot), meta) = sync::fetch_series_info_rich(
            &source,
            series_id,
            &self.inner.secrets,
            &self.inner.net_cfg,
            &self.allowed_hosts(),
            now,
        )?;
        let mut w = lock(&self.inner.writer);
        if !eps.is_empty() {
            w.replace_episodes(source_id, series_id, &eps)?;
        }
        w.update_series_details(source_id, series_id, cover.as_deref(), plot.as_deref())?;
        if let Some(m) = meta {
            let prev = w.get_media_metadata(
                iptv_core::metadata::MetadataKind::Series,
                source_id,
                series_id,
                Some(now),
            )?;
            let merged = iptv_core::metadata::merge_metadata(prev, m);
            let _ = w.save_media_metadata_opts(
                iptv_core::metadata::MetadataKind::Series,
                source_id,
                series_id,
                &merged,
                Some(now),
                !started_anonymous && !self.is_anonymous(),
            );
        }
        Ok(())
    }

    /// Carrega detalhes (sinopse, ano...) de um filme Xtream sob demanda.
    pub fn load_vod_info_blocking(&self, source_id: &str, vod_id: &str) -> Result<()> {
        if !lock(&self.inner.reader).source_selection().map_or(true, |p| p.enabled(source_id)) {
            return Err(iptv_store::StoreError::Locked.into());
        }
        let started_anonymous = self.is_anonymous();
        let source = lock(&self.inner.reader)
            .source(source_id)?
            .ok_or_else(|| RuntimeError::Invalid(format!("fonte {source_id} não existe")))?;
        let source = self.inner.with_alt(&source);
        let now = unix_now();
        let ((cover, plot, year, dur), meta) = sync::fetch_vod_info_rich(
            &source,
            vod_id,
            &self.inner.secrets,
            &self.inner.net_cfg,
            &self.allowed_hosts(),
            now,
        )?;
        let mut w = lock(&self.inner.writer);
        w.update_vod_details(
            source_id,
            vod_id,
            (cover.as_deref(), plot.as_deref(), year, dur),
        )?;
        if let Some(m) = meta {
            let prev = w.get_media_metadata(
                iptv_core::metadata::MetadataKind::Vod,
                source_id,
                vod_id,
                Some(now),
            )?;
            let merged = iptv_core::metadata::merge_metadata(prev, m);
            let _ = w.save_media_metadata_opts(
                iptv_core::metadata::MetadataKind::Vod,
                source_id,
                vod_id,
                &merged,
                Some(now),
                !started_anonymous && !self.is_anonymous(),
            );
        }
        Ok(())
    }

    /// Consulta a contagem atual da conta sem expor credenciais à interface.
    pub fn xtream_connections(&self, source_id: &str) -> Result<Option<(i64, i64)>> {
        let source = lock(&self.inner.reader).source(source_id)?
            .ok_or_else(|| RuntimeError::Invalid("fonte não encontrada".into()))?;
        if source.kind != iptv_core::model::SourceKind::Xtream { return Ok(None); }
        let source = self.inner.with_alt(&source);
        let key = source.secret_ref.as_deref().ok_or(RuntimeError::MissingSecret)?;
        let password = self.inner.secrets.get(key)?.ok_or(RuntimeError::MissingSecret)?;
        let http = sync::client_for(&source, &self.inner.net_cfg, &self.allowed_hosts());
        let client = iptv_net::XtreamClient::new(&http, &source, &password)?;
        let auth = client.authenticate()?;
        if !auth.is_authenticated() { return Err(RuntimeError::AuthFailed); }
        Ok(auth.user_info.active_cons.zip(auth.user_info.max_connections))
    }

    fn resolve_secret(&self, source_id: &str, url: &str) -> Result<String> {
        if !url.contains(PASSWORD_PLACEHOLDER) {
            return Ok(url.to_string());
        }
        let source = lock(&self.inner.reader)
            .source(source_id)?
            .ok_or_else(|| RuntimeError::Invalid(format!("fonte {source_id} não existe")))?;
        let key = source.secret_ref.ok_or(RuntimeError::MissingSecret)?;
        let secret = self
            .inner
            .secrets
            .get(&key)?
            .ok_or(RuntimeError::MissingSecret)?;
        Ok(resolve_secret_url(url, &secret))
    }

    /// Completa a URL de reprodução com a senha do cofre (catálogos Xtream) e aplica o
    /// "servidor alternativo" da fonte, se houver.
    pub fn resolve_url(&self, source_id: &str, url: &str) -> Result<String> {
        let base = self.resolve_secret(source_id, url)?;
        Ok(iptv_core::altserver::apply_alt_server_or_same(
            &base,
            self.alt_server(source_id).as_deref(),
        ))
    }

    /// Variantes permitidas pelo núcleo para um item (servidor alternativo configurado + URL principal).
    pub fn allowed_urls(&self, source_id: &str, url: &str) -> Result<Vec<String>> {
        let base = self.resolve_secret(source_id, url)?;
        let alt = iptv_core::altserver::apply_alt_server_or_same(
            &base,
            self.alt_server(source_id).as_deref(),
        );
        let mut out = vec![alt];
        if !out.contains(&base) {
            out.push(base);
        }
        Ok(out)
    }

    /// Servidor alternativo configurado para a fonte (`host[:porta]` ou URL base).
    pub fn alt_server(&self, source_id: &str) -> Option<String> {
        self.inner.alt_server(source_id)
    }

    /// Define (ou remove, com `None`/vazio) o servidor alternativo da fonte. O valor é validado.
    pub fn set_alt_server(&self, source_id: &str, value: Option<&str>) -> Result<()> {
        let key = iptv_core::altserver::setting_key(source_id);
        let v = value.map(str::trim).unwrap_or("");
        if v.is_empty() {
            lock(&self.inner.writer).set_setting(&key, "")?;
            return Ok(());
        }
        iptv_core::altserver::parse_alt_server(v)
            .map_err(|e| RuntimeError::Invalid(e.to_string()))?;
        lock(&self.inner.writer).set_setting(&key, v)?;
        Ok(())
    }

    /// Caminho padrão do banco dentro de um diretório de dados.
    pub fn db_path_in(dir: &Path) -> PathBuf {
        dir.join("tarsio.db")
    }
}

impl Inner {
    fn active_policy(&self, st: &Store) -> ChildPolicy {
        let id = lock(&self.core).snapshot().profile.id.parse().unwrap_or(1);
        st.child_policy(id).unwrap_or(ChildPolicy { child: true, allowed: Vec::new() })
    }

    fn channel_allowed(policy: &ChildPolicy, channel: &Channel) -> bool {
        policy.allows(&channel.source_id, CategoryKind::Live, channel.category_id.as_deref(), false)
    }

    fn can_play(&self, channel: &Channel) -> bool {
        let st = lock(&self.reader);
        let policy = self.active_policy(&st);
        if !policy.child { return true; }
        if let Ok(Some(c)) = st.channel(&channel.source_id, &channel.id) {
            return Self::channel_allowed(&policy, &c);
        }
        if let Ok(Some(v)) = st.vod(&channel.source_id, &channel.id) {
            return policy.allows(&channel.source_id, CategoryKind::Vod, v.category_id.as_deref(), false);
        }
        if let Ok(Some(e)) = st.episode(&channel.source_id, &channel.id) {
            return st.series(&channel.source_id, &e.series_id).ok().flatten().is_some_and(|s| {
                policy.allows(&channel.source_id, CategoryKind::Series, s.category_id.as_deref(), false)
            });
        }
        false
    }
    fn alt_server(&self, source_id: &str) -> Option<String> {
        lock(&self.reader)
            .get_setting(&iptv_core::altserver::setting_key(source_id))
            .ok()
            .flatten()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    /// Cópia da fonte com a URL trocada pelo servidor alternativo (só para baixar; o que vai
    /// para o banco continua sendo a fonte original).
    fn with_alt(&self, source: &Source) -> Source {
        let mut s = source.clone();
        s.url = iptv_core::altserver::apply_alt_server_or_same(
            &source.url,
            self.alt_server(&source.id).as_deref(),
        );
        s
    }

    fn access_ticket(&self) -> u64 {
        let before = self.access_generation.load(Ordering::SeqCst);
        let changing = self.access_changing.load(Ordering::SeqCst);
        if changing != 0 || before != self.access_generation.load(Ordering::SeqCst) { return u64::MAX; }
        before
    }

    fn access_ticket_valid(&self, ticket: u64) -> bool {
        self.access_changing.load(Ordering::SeqCst) == 0 && self.access_generation.load(Ordering::SeqCst) == ticket
    }

    fn begin_access_change(self: &Arc<Self>) -> AccessChangeGuard {
        self.access_changing.fetch_add(1, Ordering::SeqCst);
        self.access_generation.fetch_add(1, Ordering::SeqCst);
        AccessChangeGuard { inner: Arc::clone(self) }
    }

    fn emit(&self, ev: RuntimeEvent) {
        let l = lock(&self.listener).clone();
        if let Some(l) = l {
            l(ev);
        }
    }

    fn emit_refresh_started(&self, source_id: &str) {
        let show = lock(&self.active_notices).insert(source_id.to_string());
        if show {
            self.emit(RuntimeEvent::SourceRefreshStarted {
                source_id: source_id.to_string(),
            });
        }
    }

    fn emit_refresh_ended(&self, source_id: &str) {
        let end = lock(&self.active_notices).remove(source_id);
        if end {
            self.emit(RuntimeEvent::SourceRefreshEnded {
                source_id: source_id.to_string(),
            });
        }
    }

    fn job_done_marker(&self) {
        let (m, cv) = &self.running;
        let mut n = lock(m);
        *n = n.saturating_sub(1);
        cv.notify_all();
    }

    fn dispatch(self: &Arc<Self>, action: Action) {
        if let Action::PlayChannel(ch) | Action::AddSession(ch) = &action {
            if !self.can_play(ch) { return; }
        }
        let snap = lock(&self.core).snapshot();
        let key = match &action {
            Action::Key(k) => Some(*k),
            Action::KeyCode(code) => snap.settings.keys.resolve(*code),
            _ => None,
        };
        if let Some(key) = key {
            use iptv_app::keys::Key;
            if key == Key::LastChannel && snap.last_channel.as_ref().is_some_and(|ch| !self.can_play(ch)) { return; }
            if key == Key::Ok && snap.entry.is_empty() && iptv_app::selectors::focused_channel(&snap).is_some_and(|ch| !self.can_play(ch)) { return; }
        }
        let action = match action {
            Action::ChannelResolved { number, channel } => {
                let st = lock(&self.reader);
                let policy = self.active_policy(&st);
                Action::ChannelResolved { number, channel: channel.filter(|ch| Self::channel_allowed(&policy, ch)) }
            }
            Action::PageLoaded { seq, page, total, channels } => {
                let st = lock(&self.reader);
                let policy = self.active_policy(&st);
                let channels = channels.into_iter().filter(|ch| Self::channel_allowed(&policy, ch)).collect();
                Action::PageLoaded { seq, page, total, channels }
            }
            other => other,
        };
        let effects = lock(&self.core).dispatch(action);
        self.emit(RuntimeEvent::StateChanged);
        for fx in effects {
            self.execute(fx);
        }
    }

    /// Executa em uma thread própria, cancelando o trabalho anterior de mesma chave.
    /// Mantém `epg-probe:*` cancelável e fora da reprodução: a sonda nunca roda dentro da atualização da lista.
    fn spawn_provider_probes(self: &Arc<Self>) {
        if self.epg_on_hold() { return; }
        let work = {
            let st = lock(&self.reader);
            let selection = st.source_selection().unwrap_or_default();
            st.sources().unwrap_or_default().into_iter().filter(|source| selection.enabled(&source.id)).filter_map(|source| {
                let key = st.get_setting(&format!("epg_pending:{}", source.id)).ok().flatten()?;
                if key.is_empty() { None } else { Some((source, key)) }
            }).collect::<Vec<_>>()
        };
        for (source, key) in work {
            let job_key = format!("epg-probe:{}", source.id);
            if lock(&self.jobs).contains_key(&job_key) { continue; }
            let me = Arc::clone(self);
            self.spawn_job(job_key, move |cancel| {
                if me.epg_on_hold() { return; }
                if let Ok(Some(url)) = me.secrets.get(&key) { me.probe_provider_epg(&source, &url, cancel); }
            });
        }
    }

    /// Guia derivado de uma lista desligada: nunca baixa nem sonda enquanto ela estiver desligada.
    fn epg_origin_disabled(&self, epg_source_id: &str) -> bool {
        let st = lock(&self.reader);
        let Some(origin) = st.get_setting(&format!("epg_origin:{epg_source_id}")).ok().flatten().filter(|o| !o.is_empty()) else { return false; };
        !st.source_selection().map_or(true, |p| p.enabled(&origin))
    }

    /// Writes the marks on another thread, as soon as the writer is free.
    fn defer_later(self: &Arc<Self>, marks: Vec<String>) {
        if marks.is_empty() { return; }
        lock(&self.deferred_marks).extend(marks);
        *lock(&self.running.0) += 1;
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("iptv-defer".into()).spawn(move || {
            me.write_marks();
            me.job_done_marker();
        });
        if spawned.is_err() {
            self.write_marks();
            self.job_done_marker();
        }
    }

    fn write_marks(&self) {
        // writer before marks, as in `set_deferred`: a newer answer for the same key is never overwritten
        let mut writer = lock(&self.writer);
        for key in std::mem::take(&mut *lock(&self.deferred_marks)) {
            let _ = writer.set_setting(&key, "1");
        }
    }

    fn set_deferred(&self, key: &str, deferred: bool) {
        let mut writer = lock(&self.writer);
        lock(&self.deferred_marks).remove(key);
        let _ = writer.set_setting(key, if deferred { "1" } else { "0" });
    }

    fn is_deferred(&self, store: &Store, key: &str) -> bool {
        lock(&self.deferred_marks).contains(key) || store.get_setting(key).ok().flatten().as_deref() == Some("1")
    }

    fn epg_on_hold(&self) -> bool { self.epg_hold_until.load(Ordering::Relaxed) > unix_now() }

    fn lists_on_hold(&self) -> bool { self.lists_hold_until.load(Ordering::Relaxed) > unix_now() }

    /// Rede de um trabalho de fundo, que a reprodução pode derrubar. Com o prazo de espera correndo, já nasce encerrada.
    /// A job that was replaced or cancelled gets a closed group too: it must not join the one of its successor.
    fn job_net(&self, key: String, held: fn(&Self) -> bool, cancel: &AtomicBool) -> iptv_net::NetConfig {
        let mut all = lock(&self.background);
        let group = if held(self) || cancel.load(Ordering::Relaxed) {
            let closed = Arc::new(iptv_net::AbortGroup::default());
            closed.abort();
            closed
        } else {
            Arc::clone(all.entry(key).or_default())
        };
        iptv_net::NetConfig { abort: Some(group), ..self.net_cfg.clone() }
    }

    fn is_current_job(&self, key: &str, id: u64) -> bool {
        lock(&self.latest_jobs).get(key).copied() == Some(id)
    }

    fn spawn_job(self: &Arc<Self>, key: String, f: impl FnOnce(&Arc<AtomicBool>) + Send + 'static) {
        self.spawn_job_id(key, move |_, cancel| f(cancel));
    }

    fn spawn_job_id(self: &Arc<Self>, key: String, f: impl FnOnce(u64, &Arc<AtomicBool>) + Send + 'static) {
        let id = self.next_job.fetch_add(1, Ordering::Relaxed);
        lock(&self.latest_jobs).insert(key.clone(), id);
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(old) = lock(&self.jobs).insert(
            key.clone(),
            Job {
                id,
                cancel: Arc::clone(&cancel),
            },
        ) {
            old.cancel.store(true, Ordering::Relaxed);
            // o pedido substituído fecha já: esperando o servidor, ele seria uma segunda conexão
            if let Some(group) = lock(&self.background).remove(&key) {
                group.abort();
            }
        }
        *lock(&self.running.0) += 1;
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name(format!("iptv-job-{key}"))
            .spawn({
                let me = Arc::clone(&me);
                move || {
                    f(id, &cancel);
                    let mut jobs = lock(&me.jobs);
                    if jobs.get(&key).is_some_and(|j| j.id == id) {
                        jobs.remove(&key);
                        lock(&me.background).remove(&key);
                    }
                    drop(jobs);
                    me.job_done_marker();
                }
            });
        if spawned.is_err() {
            me.job_done_marker();
        }
    }

    fn execute(self: &Arc<Self>, fx: Effect) {
        match fx {
            Effect::FetchSource { source } => {
                let key = format!("fetch:{}", source.id);
                // lista desligada não atualiza nem fala com o provedor (o catálogo guardado fica intacto)
                if !lock(&self.reader).source_selection().map_or(true, |p| p.enabled(&source.id)) {
                    let has_job = lock(&self.jobs).contains_key(&key);
                    if !has_job {
                        self.emit_refresh_ended(&source.id);
                    }
                    return;
                }
                let deferred = format!("fetch_deferred:{}", source.id);
                if self.lists_on_hold() {
                    self.set_deferred(&deferred, true);
                    let has_job = lock(&self.jobs).contains_key(&key);
                    if !has_job {
                        self.emit_refresh_ended(&source.id);
                    }
                    return;
                }
                self.set_deferred(&deferred, false);
                let me = Arc::clone(self);
                let job_key = key.clone();
                lock(&self.busy).insert(source.id.clone());
                self.spawn_job_id(key, move |job_id, cancel| {
                    while lock(&me.imdb).running && !cancel.load(Ordering::Relaxed) { std::thread::sleep(Duration::from_millis(250)); }
                    if cancel.load(Ordering::Relaxed) {
                        if me.is_current_job(&job_key, job_id) {
                            lock(&me.busy).remove(&source.id);
                            me.emit_refresh_ended(&source.id);
                        }
                    } else if me.lists_on_hold() {
                        // the video arrived while this job was starting
                        if me.is_current_job(&job_key, job_id) {
                            lock(&me.busy).remove(&source.id);
                            me.emit_refresh_ended(&source.id);
                        }
                        me.set_deferred(&deferred, true);
                        me.emit(RuntimeEvent::StateChanged);
                    } else {
                        me.run_fetch(source, cancel, &job_key, job_id);
                    }
                    me.spawn_provider_probes();
                });
            }
            Effect::ParseM3u { source_id, bytes } => {
                let me = Arc::clone(self);
                self.spawn_job(format!("parse:{source_id}"), move |cancel| {
                    let source = lock(&me.reader).source(&source_id).ok().flatten();
                    if let Some(source) = source {
                        let fetched = sync::from_m3u_bytes(&source, &bytes);
                        let (ch, w) = (fetched.catalog.channels.len(), fetched.warnings);
                        if me.store_fetched(&source, fetched, cancel).is_ok() {
                            me.dispatch(Action::PlaylistParsed {
                                source_id,
                                channels: ch,
                                warnings: w,
                            });
                        }
                    }
                });
            }
            Effect::LoadPage {
                seq,
                query,
                page,
                page_size,
                ..
            } => {
                let me = Arc::clone(self);
                self.spawn_job("page".into(), move |cancel| {
                    let (channels, total) = me.load_page(&query, page, page_size);
                    if !cancel.load(Ordering::Relaxed) {
                        me.dispatch(Action::PageLoaded {
                            seq,
                            page,
                            total,
                            channels,
                        });
                    }
                });
            }
            Effect::ResolveChannel { number } => {
                let me = Arc::clone(self);
                self.spawn_job("resolve".into(), move |_| {
                    let channel = {
                        let st = lock(&me.reader);
                        let policy = me.active_policy(&st);
                        st.sources().ok().and_then(|ss| {
                            ss.iter()
                                .find_map(|s| st.channel_by_number(&s.id, number).ok().flatten()
                                    .filter(|ch| Self::channel_allowed(&policy, ch)))
                        })
                    };
                    me.dispatch(Action::ChannelResolved { number, channel });
                });
            }
            Effect::PersistActiveProfile { .. } => {
                // `select_profile` já persiste sincronamente sob o mesmo bloqueio da troca.
            }
            fx @ (Effect::PersistSettings(_) | Effect::PersistSources(_)) => {
                *lock(&self.running.0) += 1;
                if lock(&self.persist_tx).send(PersistItem::Effect(fx)).is_err() {
                    self.job_done_marker();
                }
            }
            Effect::Play { session, request } => {
                // O ticket é capturado antes de validar; a confirmação ocorre no ponto de entrega,
                // sem nenhuma trava, logo antes de o evento sair.
                let ticket = self.access_ticket();
                let snap = lock(&self.core).snapshot();
                if snap.sessions.items().iter().find(|s| s.id == session).is_some_and(|s| self.can_play(&s.channel))
                    && self.access_ticket_valid(ticket)
                {
                    self.emit(RuntimeEvent::PlayRequested(request, ticket));
                } else {
                    self.dispatch(Action::CloseSession(session));
                }
            }
            Effect::Stop { .. } => self.emit(RuntimeEvent::StopRequested),
            Effect::GeneratePairingToken => {
                let me = Arc::clone(self);
                self.spawn_job("pairing-token".into(), move |_| {
                    let entropy: u64 = rand::random();
                    me.dispatch(Action::PairingTokenReady {
                        token: iptv_app::pairing::token_from_entropy(entropy),
                    });
                });
            }
            Effect::StartPairingServer { token, .. } => {
                self.emit(RuntimeEvent::PairingServerRequested { token })
            }
            Effect::StopPairingServer => self.emit(RuntimeEvent::PairingServerStopped),
        }
    }

    // ------------------------------------------------------------- persistência

    fn flush_persist(&self) {
        let (done_tx, done_rx) = channel();
        if lock(&self.persist_tx).send(PersistItem::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv();
        }
    }

    fn persist(&self, fx: Effect) {
        let mut w = lock(&self.writer);
        match fx {
            Effect::PersistSettings(s) => {
                if let Ok(json) = serde_json::to_string(&*s) {
                    let _ = w.set_setting(SETTING_APP, &json);
                }
            }
            Effect::PersistActiveProfile { profile_id } => {
                let _ = w.set_setting(SETTING_PROFILE, &profile_id);
            }
            Effect::PersistSources(list) => {
                let keep: BTreeSet<&str> = list.iter().map(|s| s.id.as_str()).collect();
                if let Ok(old) = w.sources() {
                    for s in old.iter().filter(|s| !keep.contains(s.id.as_str())) {
                        let _ = w.remove_source(&s.id);
                        if let Some(k) = &s.secret_ref {
                            let _ = self.secrets.delete(k);
                        }
                    }
                }
                for s in &list {
                    let _ = w.add_source(s);
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ fontes

    fn run_fetch(self: &Arc<Self>, source: Source, cancel: &Arc<AtomicBool>, job_key: &str, job_id: u64) {
        self.emit_refresh_started(&source.id);
        let result = self.refresh_source(&source, cancel);
        if self.is_current_job(job_key, job_id) {
            lock(&self.busy).remove(&source.id);
        }
        match result {
            Ok(stats) => {
                lock(&self.errors).remove(&source.id);
                lock(&self.active_notices).remove(&source.id);
                self.emit(RuntimeEvent::SourceRefreshed {
                    source_id: source.id.clone(),
                    channels: stats.channels as u32,
                    vod: stats.vod as u32,
                    series: stats.series as u32,
                });
                self.dispatch(Action::PlaylistParsed {
                    source_id: source.id,
                    channels: stats.channels,
                    warnings: 0,
                });
            }
            Err(RuntimeError::Cancelled) => {
                if self.is_current_job(job_key, job_id) {
                    self.emit_refresh_ended(&source.id);
                    self.emit(RuntimeEvent::StateChanged);
                }
            }
            // o corte pela reprodução chega como erro de rede: não é falha da lista
            Err(_) if cancel.load(Ordering::Relaxed) => {
                if self.is_current_job(job_key, job_id) {
                    self.emit_refresh_ended(&source.id);
                    self.emit(RuntimeEvent::StateChanged);
                }
            }
            Err(_) if self.lists_on_hold() => {
                if self.is_current_job(job_key, job_id) {
                    self.set_deferred(&format!("fetch_deferred:{}", source.id), true);
                    self.emit_refresh_ended(&source.id);
                    self.emit(RuntimeEvent::StateChanged);
                }
            }
            Err(e) => {
                if !self.is_current_job(job_key, job_id) {
                    return;
                }
                lock(&self.active_notices).remove(&source.id);
                let message = e.user_message();
                let code = e.diagnostic_code().to_string();
                lock(&self.errors).insert(source.id.clone(), (message.clone(), code.clone()));
                self.emit(RuntimeEvent::SourceRefreshFailed {
                    source_id: source.id.clone(),
                    message,
                    code,
                });
                self.dispatch(Action::SourceFetchFailed {
                    source_id: source.id,
                });
            }
        }
    }

    /// Tenta o servidor alternativo; se falhar (e não for cancelamento), tenta o principal
    /// depois, em sequência (uma conexão por vez ao provedor).
    fn refresh_source(&self, source: &Source, cancel: &Arc<AtomicBool>) -> Result<RefreshStats> {
        match self.refresh_source_via(source, cancel, true) {
            Err(e) if !matches!(e, RuntimeError::Cancelled)
                && !cancel.load(Ordering::Relaxed)
                && self.alt_server(&source.id).is_some() =>
            {
                self.refresh_source_via(source, cancel, false)
            }
            other => other,
        }
    }

    fn refresh_source_via(&self, source: &Source, cancel: &Arc<AtomicBool>, use_alt: bool) -> Result<RefreshStats> {
        let hosts = lock(&self.core)
            .snapshot()
            .settings
            .allowed_cleartext_hosts
            .clone();
        let effective = if use_alt { self.with_alt(source) } else { source.clone() };
        if effective.kind == SourceKind::M3uUrl {
            let key = format!("source_http:{}", source.id);
            let signature = source_http_signature(&effective);
            let previous = {
                let reader = lock(&self.reader);
                let valid = reader.source_catalog_count(&source.id).unwrap_or(0) > 0;
                if valid { reader.get_setting(&key).ok().flatten().and_then(|s| SourceHttpCache::parse(&s)).filter(|s| s.signature == signature) } else { None }
            };
            let http = sync::client_for(&effective, &self.job_net(format!("fetch:{}", source.id), Inner::lists_on_hold, cancel), &hosts);
            match http.fetch_m3u_catalog_conditional(&effective, previous.as_ref().map(|p| &p.meta), cancel)
                .map_err(|e| RuntimeError::from_net_cancelable(e, cancel))? {
                iptv_net::ConditionalM3uCatalog::NotModified => {
                    return previous.map(|p| p.stats()).ok_or_else(|| RuntimeError::Invalid("resposta condicional sem cache".into()));
                }
                iptv_net::ConditionalM3uCatalog::Body { parsed, meta, fingerprint } => {
                    if cancel.load(Ordering::Relaxed) { return Err(RuntimeError::Cancelled); }
                    if let Some(mut old) = previous {
                        if old.fingerprint == fingerprint {
                            old.meta = meta;
                            let _ = lock(&self.writer).set_setting(&key, &old.json());
                            return Ok(old.stats());
                        }
                    }
                    let fetched = sync::from_parsed_catalog(&effective, *parsed);
                    let stats = self.store_fetched(source, fetched, cancel)?;
                    let saved = SourceHttpCache { signature, meta, fingerprint, generation: stats.generation,
                        categories: stats.categories, channels: stats.channels, vod: stats.vod, series: stats.series, episodes: stats.episodes };
                    let _ = lock(&self.writer).set_setting(&key, &saved.json());
                    return Ok(stats);
                }
            }
        }
        let net = self.job_net(format!("fetch:{}", source.id), Inner::lists_on_hold, cancel);
        let fetched = sync::fetch_catalog(&effective, &self.secrets, &net, &hosts, cancel)?;
        if cancel.load(Ordering::Relaxed) { return Err(RuntimeError::Cancelled); }
        self.store_fetched(source, fetched, cancel)
    }

    fn store_fetched(&self, source: &Source, fetched: sync::Fetched, cancel: &Arc<AtomicBool>) -> Result<RefreshStats> {
        let candidate = fetched.provider_epg_url.clone();
        let epg_urls: Vec<String> = fetched.epg_urls.iter().filter_map(|url| self.protect_epg_url(url)).collect();
        let mut w = lock(&self.writer);
        let old = if w.source(&source.id)?.is_some() { w.source_catalog_count(&source.id)? } else { 0 };
        let next = fetched.catalog.channels.len()
            + fetched.catalog.vod.len()
            + fetched.catalog.series.len();
        if fetched.incomplete || next == 0 || next.saturating_mul(2) < old {
            return Err(RuntimeError::Invalid(
                "lista inválida, vazia ou com menos da metade dos itens anteriores".into(),
            ));
        }
        // só depois de validada: uma lista recusada não deixa fonte sem conteúdo
        w.add_source(source)?;
        let stats = w.refresh_source(&source.id, &fetched.catalog)?;
        if source.kind == SourceKind::Xtream {
            let conn_key = format!("xtream_conn:{}", source.id);
            if let Some((active, max)) = fetched.xtream_connections.filter(|&(_, max)| max > 0) {
                let playing = iptv_app::selectors::active_session(&lock(&self.core).snapshot())
                    .is_some_and(|se| se.channel.source_id == source.id);
                let others = iptv_core::retry::other_connections(active as f64, playing) as i64;
                let _ = w.set_setting(
                    &conn_key,
                    &serde_json::json!({ "max": max, "active": others, "checkedAt": unix_now() })
                        .to_string(),
                );
            } else {
                let _ = w.set_setting(&conn_key, "");
            }
        }
        // importação grande: esvazia o WAL e devolve as páginas da geração antiga ao sistema
        // (melhor-esforço; nunca falha a atualização)
        if stats.channels + stats.vod + stats.series + stats.episodes >= BIG_IMPORT {
            let _ = w.optimize_after_import();
        }
        let _ = w.set_setting(
            &format!("epg_urls:{}", source.id),
            &serde_json::to_string(&epg_urls).unwrap_or_else(|_| "[]".into()),
        );
        let _ = w.register_auto_epg_sources(&epg_urls);
        if !fetched.epg_urls.is_empty() { let _ = w.set_setting(&format!("epg_pending:{}", source.id), ""); }
        let _ = w.update_epg_bindings(&source.id, unix_now());
        if let Some(url) = candidate.as_deref() { self.stash_provider_candidate(&mut w, source, url); }
        drop(w);
        let _ = cancel;
        Ok(stats)
    }

    /// Guarda a URL derivada no cofre e marca a fonte como pendente de sondagem (sem rede aqui).
    fn stash_provider_candidate(&self, w: &mut Store, source: &Source, url: &str) {
        let hash = iptv_core::m3u::stable_id(url);
        let secret_key = format!("epg-provider:{hash}");
        let stored_url = format!("epg-secret://{secret_key}");
        if w.epg_sources().ok().is_some_and(|sources| sources.iter().any(|s| s.url == stored_url)) { return; }
        // Guia automático que a pessoa removeu não volta a ser sondado.
        if w.epg_source_dismissed(&stored_url).unwrap_or(false) { return; }
        if self.secrets.set(&secret_key, url).is_err() { return; }
        let _ = w.set_setting(&format!("epg_pending:{}", source.id), &secret_key);
    }

    fn protect_epg_url(&self, url: &str) -> Option<String> {
        let parsed = url::Url::parse(url).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") { return None; }
        let sensitive = !parsed.username().is_empty() || parsed.password().is_some()
            || parsed.query_pairs().any(|(key, _)| ["username", "password", "token", "auth", "key"].iter().any(|s| key.eq_ignore_ascii_case(s)));
        if !sensitive { return Some(url.to_string()); }
        let key = format!("epg-provider:{}", iptv_core::m3u::stable_id(url));
        self.secrets.set(&key, url).ok()?;
        Some(format!("epg-secret://{key}"))
    }

    fn probe_provider_epg(&self, source: &Source, url: &str, cancel: &Arc<AtomicBool>) {
        if cancel.load(Ordering::Relaxed) || self.epg_on_hold() { return; }
        let hash = iptv_core::m3u::stable_id(url);
        let secret_key = format!("epg-provider:{hash}");
        let stored_url = format!("epg-secret://{secret_key}");
        let backoff_key = format!("epg_probe:{hash}");
        let fails_key = format!("epg_probe_fails:{hash}");
        let pending_key = format!("epg_pending:{}", source.id);
        let sources = {
            let reader = lock(&self.reader);
            let known = reader.epg_sources().unwrap_or_default();
            if known.iter().any(|s| s.url == stored_url) || reader.epg_source_dismissed(&stored_url).unwrap_or(false) {
                drop(reader);
                let _ = lock(&self.writer).set_setting(&pending_key, "");
                return;
            }
            if reader.get_setting(&backoff_key).ok().flatten().and_then(|s| s.parse::<i64>().ok()).is_some_and(|until| until > unix_now()) { return; }
            reader.sources().unwrap_or_default()
        };
        // Mesmo cliente, user agent e política de redirecionamento do download do guia.
        let mut http = iptv_net::HttpClient::new(&sources, self.job_net(format!("epg-probe:{}", source.id), Inner::epg_on_hold, cancel));
        if let Ok(parsed) = url::Url::parse(url) {
            if let Some(host) = parsed.host_str() { http.allow_host(host); }
        }
        if self.secrets.set(&secret_key, url).is_err() { return; }
        let _ = lock(&self.writer).set_setting(&pending_key, &secret_key);
        if http.probe_range(url, &RequestOpts::default()).is_err() {
            if cancel.load(Ordering::Relaxed) { return; }
            self.record_epg_failure(&fails_key, &backoff_key);
            return;
        }
        if cancel.load(Ordering::Relaxed) || self.epg_on_hold() { return; }
        {
            let reader = lock(&self.reader);
            if reader.source(&source.id).ok().flatten().is_none()
                || reader.get_setting(&pending_key).ok().flatten().as_deref() != Some(secret_key.as_str()) { return; }
        }
        let mut writer = lock(&self.writer);
        if writer.register_provider_epg_source(&stored_url, Some(url)).is_ok() {
            // guarda de qual lista o guia derivou: lista desligada não atualiza o guia dela
            if let Some(epg) = writer.epg_sources().unwrap_or_default().into_iter().find(|s| s.url == stored_url) {
                let _ = writer.set_setting(&format!("epg_origin:{}", epg.id), &source.id);
            }
            let _ = writer.set_setting(&pending_key, "");
            let _ = writer.set_setting(&fails_key, "0");
            let _ = writer.set_setting(&backoff_key, "0");
        }
    }

    /// Recuo exponencial persistente: 15 min, 30 min, 1 h, 2 h, 4 h e no máximo 6 h.
    fn record_epg_failure(&self, fails_key: &str, backoff_key: &str) {
        // Leitura e gravação sob a mesma trava do escritor: duas falhas simultâneas não perdem contagem.
        let mut w = lock(&self.writer);
        let fails = w.get_setting(fails_key).ok().flatten().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0).saturating_add(1).min(6);
        let wait = (900i64 << (fails - 1)).min(6 * 3600);
        let _ = w.set_setting(fails_key, &fails.to_string());
        let _ = w.set_setting(backoff_key, &(unix_now() + wait).to_string());
    }

    // --------------------------------------------------------------------- EPG

    fn import_epg(&self, reader: impl std::io::BufRead, cancel: &Arc<AtomicBool>) -> Result<u64> {
        const BATCH: usize = 5_000;
        let mut channels = Vec::new();
        let mut batch = Vec::with_capacity(BATCH);
        let mut total = 0u64;
        let mut failure: Option<RuntimeError> = None;
        let mut flush = |batch: &mut Vec<iptv_core::model::Programme>| -> Result<()> {
            if batch.is_empty() {
                return Ok(());
            }
            let n = lock(&self.writer).import_programmes(std::mem::take(batch))?;
            total += n as u64;
            Ok(())
        };
        let parsed = xmltv::for_each(reader, |item| {
            if failure.is_some() {
                return;
            }
            if cancel.load(Ordering::Relaxed) {
                failure = Some(RuntimeError::Cancelled);
                return;
            }
            match item {
                XmltvItem::Channel(c) => channels.push(c),
                XmltvItem::Programme(p) => {
                    batch.push(p);
                    if batch.len() >= BATCH {
                        if let Err(e) = flush(&mut batch) {
                            failure = Some(e);
                        }
                    }
                }
            }
        });
        if let Some(e) = failure {
            return Err(e);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(RuntimeError::Cancelled);
        }
        parsed.map_err(|e| RuntimeError::Io(e.to_string()))?;
        flush(&mut batch)?;
        let mut w = lock(&self.writer);
        w.import_epg_channels(channels)?;
        // programas que já terminaram há mais de um dia não interessam
        let _ = w.purge_programmes_before(unix_now() - 86_400);
        Ok(total)
    }

    // ----------------------------------------------------------------- páginas

    /// Página do catálogo ao vivo da primeira fonte (ou resultados de busca, se `query`).
    fn load_page(
        &self,
        query: &str,
        page: usize,
        page_size: usize,
    ) -> (Vec<iptv_core::model::Channel>, usize) {
        let st = lock(&self.reader);
        let policy = self.active_policy(&st);
        let Some(source) = st.sources().ok().and_then(|s| s.into_iter().next()) else {
            return (Vec::new(), 0);
        };
        let offset = page * page_size;
        if policy.child {
            if query.trim().is_empty() {
                let id = lock(&self.core).snapshot().profile.id.parse().unwrap_or(1);
                let total = st.count_items_for_profile(Some(id), CategoryKind::Live, &source.id, None, Default::default()).unwrap_or(0);
                let items = st.channels_page_for_profile(id, &source.id, None, offset, page_size).unwrap_or_default();
                (items, total)
            } else {
                let id = lock(&self.core).snapshot().profile.id.parse().unwrap_or(1);
                let all = st.search_channels_for_profile(id, &source.id, None, query, 1000).unwrap_or_default();
                let total = all.len();
                (all.into_iter().skip(offset).take(page_size).collect(), total)
            }
        } else if query.trim().is_empty() {
            let total = st.channel_count(&source.id, None).unwrap_or(0);
            let items = st
                .channels_page(&source.id, None, offset, page_size)
                .unwrap_or_default();
            (items, total)
        } else {
            // a busca devolve no máximo 1000 itens; a paginação é feita sobre esse recorte
            let all = st
                .search_channels(&source.id, query, 1000)
                .unwrap_or_default();
            let total = all.len();
            (
                all.into_iter().skip(offset).take(page_size).collect(),
                total,
            )
        }
    }
}

/// Nome do guia para um aviso: um nome tirado do endereço não leva usuário, senha nem caminho.
pub(crate) fn guide_label(name: &str) -> String {
    if name.contains("://") {
        let url = name.rsplit("://").next().unwrap_or_default();
        return guide_label(url.split(['/', '?', '#']).next().unwrap_or_default());
    }
    match name.rsplit_once('@') {
        Some((_, host)) if !name.contains(' ') => host.to_string(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod job_net_tests {
    use super::*;

    #[test]
    fn a_replaced_job_does_not_join_the_group_of_its_successor() {
        let dir = tempfile::tempdir().unwrap();
        let rt = Runtime::open(&Runtime::db_path_in(dir.path()),
            Arc::new(iptv_core::secrets::MemorySecretStore::new()), NetConfig::default()).unwrap();
        let replaced = AtomicBool::new(true);
        let net = rt.inner.job_net("fetch:s".into(), Inner::lists_on_hold, &replaced);
        assert!(lock(&rt.inner.background).is_empty());
        let group = net.abort.expect("group");
        let current = rt.inner.job_net("fetch:s".into(), Inner::lists_on_hold, &AtomicBool::new(false));
        assert!(!Arc::ptr_eq(&group, &current.abort.expect("group")));
    }
}

#[cfg(test)]
mod guide_label_tests {
    #[test]
    fn a_guide_name_never_carries_credentials() {
        assert_eq!(super::guide_label("Meu guia"), "Meu guia");
        assert_eq!(super::guide_label("user:secret@host.invalid:8080"), "host.invalid:8080");
        assert_eq!(super::guide_label("http://user:secret@host.invalid/xmltv.php?password=secret"), "host.invalid");
    }
}

#[cfg(test)]
mod source_signature_tests {
    use super::*;
    #[test]
    fn assinatura_de_cache_e_estavel_e_inclui_agente() {
        let source = Source { id: "s".into(), name: "s".into(), kind: SourceKind::M3uUrl,
            url: "https://example.invalid/list".into(), username: None, secret_ref: None,
            user_agent: None, refresh_hours: None };
        let first = source_http_signature(&source);
        assert_eq!(first, source_http_signature(&source));
        let mut other = source.clone(); other.user_agent = Some("agent".into());
        assert_ne!(first, source_http_signature(&other));
    }
}

#[cfg(test)]
mod anonymous_tests {
    use super::*;
    #[test]
    fn set_anonymous_e_lido_por_quem_inicia_buscas() {
        let dir = tempfile::tempdir().unwrap();
        let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(iptv_core::secrets::MemorySecretStore::new()), iptv_net::NetConfig::default()).unwrap();
        assert!(!rt.is_anonymous());
        rt.set_anonymous(true);
        assert!(rt.is_anonymous());
        rt.set_anonymous(false);
        assert!(!rt.is_anonymous());
    }
}

#[cfg(test)]
mod hls_target_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    type RequestLog = Arc<Mutex<Vec<(&'static str, String, Vec<String>)>>>;

    fn serve_hls(
        name: &'static str,
        log: RequestLog,
        responder: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> (String, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_accept = Arc::clone(&stop);
        let responder = Arc::new(responder);
        std::thread::spawn(move || {
            while !stop_accept.load(Ordering::SeqCst) {
                let socket = match listener.accept() {
                    Ok((s, _)) => s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => break,
                };
                // on Windows the accepted socket inherits the non-blocking mode of the listener
                let _ = socket.set_nonblocking(false);
                let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = socket.set_write_timeout(Some(Duration::from_secs(2)));
                let log = Arc::clone(&log);
                let responder = Arc::clone(&responder);
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(socket.try_clone().unwrap());
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                        return;
                    }
                    let req_line = req_line.trim_end_matches(['\r', '\n']).to_string();
                    let path = req_line.split(' ').nth(1).unwrap_or("").to_string();
                    let mut headers = Vec::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.len() <= 2 {
                            break;
                        }
                        headers.push(line.trim_end_matches(['\r', '\n']).to_string());
                    }
                    lock(&log).push((name, req_line, headers));
                    let resp = responder(&path);
                    let mut s = socket;
                    let _ = s.write_all(resp.as_bytes());
                });
            }
        });
        (base, stop)
    }

    #[test]
    fn the_test_server_waits_for_a_request_that_arrives_late() {
        use std::io::Read;
        let log = Arc::new(Mutex::new(Vec::new()));
        let (base, _stop) =
            serve_hls("late", Arc::clone(&log), |_| "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".into());
        let mut client = std::net::TcpStream::connect(base.trim_start_matches("http://")).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        let _ = client.write_all(b"GET /late HTTP/1.1\r\n\r\n");
        let mut answer = [0u8; 12];
        client.read_exact(&mut answer).expect("the server hung up before the request arrived");
        assert_eq!(&answer, b"HTTP/1.1 200");
    }

    #[test]
    fn hls_target_never_sends_master_address_as_referer() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (cdn_base, _stop_cdn) = serve_hls("cdn", Arc::clone(&log), |path| {
            if path == "/cdn/media.m3u8" {
                let body = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nseg0.ts\n";
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into()
            }
        });
        let cdn_target = format!("{cdn_base}/cdn/media.m3u8");
        let (var_base, _stop_var) = serve_hls("variant", Arc::clone(&log), move |path| {
            if path == "/live/var.m3u8" {
                format!("HTTP/1.1 302 Found\r\nLocation: {cdn_target}\r\nContent-Length: 0\r\n\r\n")
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into()
            }
        });
        let var_target = format!("{var_base}/live/var.m3u8");
        let (panel_base, _stop_panel) = serve_hls("panel", Arc::clone(&log), move |path| {
            if path == "/alice-secret/s3cr3t-pw/m.m3u8" {
                let body = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000000\n{var_target}\n");
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into()
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let rt = Runtime::open(
            &Runtime::db_path_in(dir.path()),
            Arc::new(iptv_core::secrets::MemorySecretStore::new()),
            NetConfig::default(),
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        let probe = rt.hls_target(
            &format!("{panel_base}/alice-secret/s3cr3t-pw/m.m3u8"),
            "Tarsio/0.1",
            None,
            1080,
            true,
            &cancel,
        );
        let target = probe.target.expect("resolved target");
        assert_eq!(target.url, format!("{cdn_base}/cdn/media.m3u8"));
        assert!(target.same_origin);

        let recorded = lock(&log);
        assert_eq!(recorded.len(), 3, "{recorded:?}");
        for (srv, req_line, headers) in recorded.iter() {
            for h in headers {
                assert!(
                    !h.to_ascii_lowercase().starts_with("referer:"),
                    "{srv} received Referer header: {h} (headers={headers:?})"
                );
                for secret in ["alice-secret", "s3cr3t-pw", "m.m3u8", panel_base.as_str()] {
                    assert!(!h.contains(secret), "{srv} header leaked {secret:?}: {h}");
                }
            }
            if *srv != "panel" {
                for secret in ["alice-secret", "s3cr3t-pw", "m.m3u8", panel_base.as_str()] {
                    assert!(
                        !req_line.contains(secret),
                        "{srv} request line leaked {secret:?}: {req_line}"
                    );
                }
            }
        }
    }
}
