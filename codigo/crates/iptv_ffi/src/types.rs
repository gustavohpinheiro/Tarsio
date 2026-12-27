// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Tipos expostos ao Kotlin (registros, enums, erros e interfaces de retorno de chamada).

use iptv_core::model::{CategoryKind, Channel, Episode, Programme, Series, SourceKind, Vod};
use iptv_core::secrets::{SecretError, SecretStore as CoreSecretStore};
use iptv_runtime::RuntimeError;
use iptv_store::StoreError;

// ----------------------------------------------------------------------- erros

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("{detail}")]
    Store { detail: String },
    #[error("{detail}")]
    Net { detail: String },
    #[error("{detail}")]
    Invalid { detail: String },
    #[error("{detail}")]
    NotFound { detail: String },
    #[error("categoria bloqueada por PIN")]
    Locked,
    #[error("PIN incorreto")]
    WrongPin,
    #[error("nenhum PIN configurado")]
    NoPin,
    #[error("senha da fonte indisponível no cofre")]
    MissingSecret,
    #[error("autenticação recusada pelo servidor")]
    AuthFailed,
    #[error("home_clear_failed")]
    HomeClearFailed,
    #[error("operação cancelada")]
    Cancelled,
}

impl From<StoreError> for FfiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Locked => FfiError::Locked,
            StoreError::WrongPin => FfiError::WrongPin,
            StoreError::NoPin => FfiError::NoPin,
            StoreError::InvalidPin => FfiError::Invalid {
                detail: e.to_string(),
            },
            StoreError::NotFound(m) => FfiError::NotFound { detail: m },
            StoreError::Invalid(m) => FfiError::Invalid { detail: m },
            other => FfiError::Store {
                detail: other.to_string(),
            },
        }
    }
}

impl From<RuntimeError> for FfiError {
    fn from(e: RuntimeError) -> Self {
        match e {
            RuntimeError::Store(s) => s.into(),
            RuntimeError::MissingSecret => FfiError::MissingSecret,
            RuntimeError::AuthFailed => FfiError::AuthFailed,
            RuntimeError::Cancelled => FfiError::Cancelled,
            RuntimeError::Invalid(m) => FfiError::Invalid { detail: m },
            other @ (RuntimeError::TmdbAuth | RuntimeError::TmdbUnavailable(_) | RuntimeError::TmdbPartial) => FfiError::Invalid { detail: other.user_message() },
            other @ RuntimeError::Net(_) => FfiError::Net {
                detail: other.user_message(),
            },
            other => FfiError::Store {
                detail: other.to_string(),
            },
        }
    }
}

// -------------------------------------------------------------------- enums

/// Categoria visual de um selo reconhecido em nome ou grupo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum QualityBadgeKind { Res4k, ResFhd, ResHd, ResSd, Hdr, Codec, Lang }

/// Selo de qualidade, codec ou idioma apresentado pela interface.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QualityBadgeInfo { pub label: String, pub kind: QualityBadgeKind }

/// Título limpo e selos extraídos sem modificar o item original.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QualityInfo { pub title: String, pub badges: Vec<QualityBadgeInfo> }

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MediaKind {
    Live,
    Movie,
    Series,
    Episode,
}

impl MediaKind {
    /// Tipo de categoria/progresso correspondente no armazenamento.
    pub fn store_kind(self) -> CategoryKind {
        match self {
            MediaKind::Live => CategoryKind::Live,
            MediaKind::Movie => CategoryKind::Vod,
            MediaKind::Series | MediaKind::Episode => CategoryKind::Series,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SourceType {
    M3uUrl,
    M3uFile,
    Xtream,
}

impl From<SourceKind> for SourceType {
    fn from(k: SourceKind) -> Self {
        match k {
            SourceKind::M3uUrl => SourceType::M3uUrl,
            SourceKind::M3uFile => SourceType::M3uFile,
            SourceKind::Xtream => SourceType::Xtream,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ScreenId {
    Onboarding,
    Home,
    Live,
    Guide,
    Movies,
    Series,
    Search,
    Player,
    Settings,
}

impl From<iptv_app::Screen> for ScreenId {
    fn from(s: iptv_app::Screen) -> Self {
        use iptv_app::Screen as S;
        match s {
            S::Onboarding => ScreenId::Onboarding,
            S::Home => ScreenId::Home,
            S::Live => ScreenId::Live,
            S::Guide => ScreenId::Guide,
            S::Movies => ScreenId::Movies,
            S::Series => ScreenId::Series,
            S::Search => ScreenId::Search,
            S::Player => ScreenId::Player,
            S::Settings => ScreenId::Settings,
        }
    }
}

impl From<ScreenId> for iptv_app::Screen {
    fn from(s: ScreenId) -> Self {
        use iptv_app::Screen as S;
        match s {
            ScreenId::Onboarding => S::Onboarding,
            ScreenId::Home => S::Home,
            ScreenId::Live => S::Live,
            ScreenId::Guide => S::Guide,
            ScreenId::Movies => S::Movies,
            ScreenId::Series => S::Series,
            ScreenId::Search => S::Search,
            ScreenId::Player => S::Player,
            ScreenId::Settings => S::Settings,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OnboardingStep {
    Welcome,
    Language,
    AddSource,
    Done,
}

impl From<iptv_app::onboarding::Step> for OnboardingStep {
    fn from(s: iptv_app::onboarding::Step) -> Self {
        use iptv_app::onboarding::Step as S;
        match s {
            S::Welcome => OnboardingStep::Welcome,
            S::Language => OnboardingStep::Language,
            S::AddSource => OnboardingStep::AddSource,
            S::Done => OnboardingStep::Done,
        }
    }
}

/// Tecla lógica (independente da plataforma).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeyAction {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    ChUp,
    ChDown,
    Digit { value: u8 },
    LastChannel,
}

impl From<iptv_app::keys::Key> for KeyAction {
    fn from(k: iptv_app::keys::Key) -> Self {
        use iptv_app::keys::Key as K;
        match k {
            K::Up => KeyAction::Up,
            K::Down => KeyAction::Down,
            K::Left => KeyAction::Left,
            K::Right => KeyAction::Right,
            K::Ok => KeyAction::Ok,
            K::Back => KeyAction::Back,
            K::ChUp => KeyAction::ChUp,
            K::ChDown => KeyAction::ChDown,
            K::Digit(d) => KeyAction::Digit { value: d },
            K::LastChannel => KeyAction::LastChannel,
        }
    }
}

impl From<KeyAction> for iptv_app::keys::Key {
    fn from(k: KeyAction) -> Self {
        use iptv_app::keys::Key as K;
        match k {
            KeyAction::Up => K::Up,
            KeyAction::Down => K::Down,
            KeyAction::Left => K::Left,
            KeyAction::Right => K::Right,
            KeyAction::Ok => K::Ok,
            KeyAction::Back => K::Back,
            KeyAction::ChUp => K::ChUp,
            KeyAction::ChDown => K::ChDown,
            KeyAction::Digit { value } => K::Digit(value.min(9)),
            KeyAction::LastChannel => K::LastChannel,
        }
    }
}

/// Subconjunto de intenções do usuário que passam pelo reduzidor (`dispatch`).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum UiAction {
    Navigate {
        screen: ScreenId,
    },
    OnboardingNext,
    OnboardingBack,
    OnboardingSkip,
    RefreshSource {
        source_id: String,
    },
    RemoveSource {
        source_id: String,
    },
    SetLightMode {
        on: bool,
    },
    SetLanguage {
        tag: String,
    },
    /// Código de tecla da plataforma (passa pelo mapa remapeável).
    KeyCode {
        code: u32,
    },
    Tick {
        now_ms: i64,
    },
}

// ------------------------------------------------------------------ registros

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub kind: SourceType,
    pub url: String,
    pub username: Option<String>,
    pub user_agent: Option<String>,
    pub refresh_hours: Option<u32>,
    /// Atualização em andamento.
    pub busy: bool,
    /// Último erro de atualização (mensagem segura, sem credenciais).
    pub error: Option<String>,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SourceStats {
    pub channels: u32,
    pub movies: u32,
    pub series: u32,
    /// Instante Unix da última atualização do catálogo.
    pub last_refresh: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AppSnapshot {
    pub screen: ScreenId,
    pub onboarding_step: OnboardingStep,
    pub onboarding_completed: bool,
    pub language: String,
    pub light_mode: bool,
    pub show_logos: bool,
    pub show_preview: bool,
    pub buffer_ms: u32,
    pub audio_passthrough: bool,
    pub sw_audio_decoder: bool,
    pub epg_shift_hours: f64,
    pub sources: Vec<SourceInfo>,
    /// Chave de texto do aviso transitório, se houver (use `Engine.text`).
    pub notice: Option<String>,
    pub notice_source_id: Option<String>,
    pub profile_id: i64,
    pub child: bool,
    pub active_source_id: Option<String>,
    pub page_size: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CategoryInfo {
    pub id: String,
    pub name: String,
    pub locked: bool,
    pub hidden: bool,
}

/// Item de catálogo genérico (canal, filme, série ou episódio).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MediaItem {
    pub id: String,
    pub source_id: String,
    pub kind: MediaKind,
    pub title: String,
    pub subtitle: Option<String>,
    pub image: Option<String>,
    pub number: Option<u32>,
    pub category_id: Option<String>,
    pub group: Option<String>,
    pub tvg_id: Option<String>,
    pub plot: Option<String>,
    pub year: Option<i32>,
    pub rating: Option<f64>,
    pub duration_secs: Option<i64>,
    pub catchup_days: u32,
    pub favorite: bool,
    pub progress_secs: i64,
    /// Série pai (episódios).
    pub parent_id: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// Nota do IMDb (0 a 10, uma casa) quando o trabalho de notas já casou este item.
    pub imdb_rating: Option<f64>,
    pub imdb_votes: Option<u32>,
    pub imdb_id: Option<String>,
    /// Sem nota ainda porque o item está na fila de casamento ("sem nota ainda").
    pub imdb_pending: bool,
}

/// Recomendação de catálogo com pontuação e título que explica a afinidade.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RecommendationInfo {
    pub item: MediaItem,
    pub score: f64,
    /// Título assistido que mais contribuiu; a interface localiza a frase ao redor dele.
    pub because: Option<String>,
    pub category: String,
}

impl MediaItem {
    fn base(id: String, source_id: String, kind: MediaKind, title: String) -> Self {
        Self {
            id,
            source_id,
            kind,
            title,
            subtitle: None,
            image: None,
            number: None,
            category_id: None,
            group: None,
            tvg_id: None,
            plot: None,
            year: None,
            rating: None,
            duration_secs: None,
            catchup_days: 0,
            favorite: false,
            progress_secs: 0,
            parent_id: None,
            season: None,
            episode: None,
            imdb_rating: None,
            imdb_votes: None,
            imdb_id: None,
            imdb_pending: false,
        }
    }

    pub fn from_channel(c: Channel, favorite: bool) -> Self {
        let mut m = Self::base(c.id, c.source_id, MediaKind::Live, c.name);
        m.image = c.logo;
        m.number = c.number;
        m.category_id = c.category_id;
        m.group = c.group;
        m.tvg_id = c.tvg_id;
        m.catchup_days = c.catchup.map(|k| k.days).unwrap_or(0);
        m.favorite = favorite;
        m
    }

    pub fn from_vod(v: Vod, favorite: bool, progress_secs: i64) -> Self {
        let mut m = Self::base(v.id, v.source_id, MediaKind::Movie, v.title);
        m.image = v.cover;
        m.category_id = v.category_id;
        m.plot = v.plot;
        m.year = v.year;
        m.rating = v.rating;
        m.duration_secs = v.duration_secs;
        m.favorite = favorite;
        m.progress_secs = progress_secs;
        m
    }

    pub fn from_series(s: Series, favorite: bool) -> Self {
        let mut m = Self::base(s.id, s.source_id, MediaKind::Series, s.title);
        m.image = s.cover;
        m.category_id = s.category_id;
        m.plot = s.plot;
        m.rating = s.rating;
        m.favorite = favorite;
        m
    }

    pub fn from_episode(e: Episode, source_id: &str, progress_secs: i64) -> Self {
        let mut m = Self::base(e.id, source_id.to_string(), MediaKind::Episode, e.title);
        m.parent_id = Some(e.series_id);
        m.season = Some(e.season);
        m.episode = Some(e.number);
        m.duration_secs = e.duration_secs;
        m.progress_secs = progress_secs;
        m
    }
}

/// Episódios assistidos de uma série (`watched` de `total` carregados).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeriesWatch {
    pub series_id: String,
    pub watched: u32,
    pub total: u32,
}

/// Resumo local dos assistidos do perfil ativo (ordenado pelo carimbo real de conclusão).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WatchedSummary {
    pub items: Vec<MediaItem>,
    pub movie_ids: Vec<String>,
    pub episode_ids: Vec<String>,
    pub series_counts: Vec<SeriesWatch>,
}

/// Ordem das listas de filmes e séries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ItemSort {
    /// Ordem do provedor.
    Default,
    /// Maior nota do IMDb primeiro (sem nota por último).
    Rating,
}

/// Situação do trabalho de notas do IMDb.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ImdbStatus {
    pub running: bool,
    /// 0 = títulos alternativos, 1 = títulos, 2 = notas.
    pub file: u32,
    /// 0.0 a 1.0 sobre o download total.
    pub fraction: f64,
    /// O que está rodando: 0 = nada, 1 = passagem completa (~770 MB), 2 = só notas (~9 MB),
    /// 3 = casando com o índice local (sem rede).
    pub mode: u32,
    /// Texto do último erro (já em português), se houve.
    pub error: Option<String>,
    /// A última execução não baixou nada porque as bases não mudaram.
    pub up_to_date: bool,
    /// Notas guardadas.
    pub ratings: u32,
    /// Instante Unix da última atualização.
    pub updated_at: Option<i64>,
    pub auto_enabled: bool,
    /// Itens à espera de casamento.
    pub queue: u32,
    /// Tamanho do índice local em disco (0 = não existe).
    pub index_bytes: u64,
    /// "Índice local do IMDb" ligado.
    pub index_enabled: bool,
    /// Há download interrompido aguardando retomada.
    pub resume_pending: bool,
    pub paused_by_player: bool,
    pub stop_until: Option<i64>,
}

/// Situação da confirmação pela capa (TMDb).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TmdbStatus {
    pub running: bool,
    /// 0 = parado, 1 = conferindo capas no TMDb, 2 = baixando as notas dos confirmados (~9 MB).
    pub phase: u32,
    /// Itens conferidos nesta execução e total da fila dela.
    pub done: u32,
    pub total: u32,
    /// Texto do último erro (já em português), se houve.
    pub error: Option<String>,
    /// Há chave do TMDb nesta sessão.
    pub has_key: bool,
    /// Conferir sozinho depois das passagens do IMDb.
    pub auto_enabled: bool,
    /// "Verificar todos pela capa" (inclui os casamentos `ano`/`único`).
    pub verify_all: bool,
    /// Itens confirmados pela capa (guardados).
    pub confirmed: u32,
    /// Itens já conferidos (confirmados e capas não encontradas).
    pub checked: u32,
    /// Itens que a próxima execução conferiria (0 enquanto roda).
    pub queue: u32,
    /// Tempo estimado dessa execução, em segundos.
    pub estimate_secs: u32,
    pub resume_pending: bool,
    pub ready_at: Option<i64>,
    pub paused_by_player: bool,
    pub stop_until: Option<i64>,
}

/// Configuração de DNS (`mode`: `system|google|cloudflare|custom`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DnsSettings {
    pub mode: String,
    /// IPv4 do resolvedor (`1.1.1.1`) ou URL DoH; só vale no modo `custom`.
    pub custom: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ItemsPage {
    pub items: Vec<MediaItem>,
    /// Total de itens visíveis na consulta (sem paginação).
    pub total: u32,
    /// Cursor da próxima página (passe em `items_page*`); `None` = não há mais itens.
    /// A paginação é por chave (`WHERE posição > último`), não por deslocamento.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SearchResults {
    pub channels: Vec<MediaItem>,
    pub movies: Vec<MediaItem>,
    pub series: Vec<MediaItem>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeasonInfo {
    pub number: u32,
    pub episodes: Vec<MediaItem>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeriesDetails {
    pub item: MediaItem,
    pub seasons: Vec<SeasonInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CastMemberInfo {
    pub tmdb_id: Option<u64>,
    pub name: String,
    pub character: Option<String>,
    pub photo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EpisodeDetailInfo {
    pub season: u32,
    pub number: u32,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub rating: Option<f64>,
    pub still: Option<String>,
    pub duration_secs: Option<i64>,
    pub air_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeasonDetailInfo {
    pub season: u32,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub air_date: Option<String>,
    pub poster: Option<String>,
    pub episodes: Vec<EpisodeDetailInfo>,
}

/// Metadados ricos (elenco, direção, gêneros, trailer, temporadas e notas de episódios).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MediaDetails {
    pub uses_tmdb: bool,
    pub tmdb_id: Option<u64>,
    pub imdb_id: Option<String>,
    pub title: Option<String>,
    pub plot: Option<String>,
    pub genres: Vec<String>,
    pub duration_secs: Option<i64>,
    pub release_date: Option<String>,
    pub year: Option<i32>,
    pub tmdb_rating: Option<f64>,
    pub provider_rating: Option<f64>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub cast: Vec<CastMemberInfo>,
    pub directors: Vec<String>,
    pub trailer_youtube_key: Option<String>,
    pub seasons: Vec<SeasonDetailInfo>,
}

impl From<iptv_core::metadata::MediaMetadata> for MediaDetails {
    fn from(m: iptv_core::metadata::MediaMetadata) -> Self {
        Self {
            uses_tmdb: m.origin.uses_tmdb(),
            tmdb_id: m.tmdb_id,
            imdb_id: m.imdb_id,
            title: m.title,
            plot: m.plot,
            genres: m.genres,
            duration_secs: m.duration_secs,
            release_date: m.release_date,
            year: m.year,
            tmdb_rating: m.tmdb_rating,
            provider_rating: m.provider_rating,
            poster: m.poster,
            backdrop: m.backdrop,
            cast: m
                .cast
                .into_iter()
                .map(|c| CastMemberInfo {
                    tmdb_id: c.tmdb_id,
                    name: c.name,
                    character: c.character,
                    photo: c.photo,
                })
                .collect(),
            directors: m.directors,
            trailer_youtube_key: m.trailer_youtube_key,
            seasons: m
                .seasons
                .into_iter()
                .map(|s| SeasonDetailInfo {
                    season: s.season,
                    name: s.name,
                    overview: s.overview,
                    air_date: s.air_date,
                    poster: s.poster,
                    episodes: s
                        .episodes
                        .into_iter()
                        .map(|e| EpisodeDetailInfo {
                            season: e.season,
                            number: e.number,
                            name: e.name,
                            overview: e.overview,
                            rating: e.rating,
                            still: e.still,
                            duration_secs: e.duration_secs,
                            air_date: e.air_date,
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProgrammeItem {
    pub channel_id: String,
    pub title: String,
    pub desc: Option<String>,
    pub category: Option<String>,
    pub start: i64,
    pub stop: i64,
}

impl ProgrammeItem {
    pub fn from_programme(channel_id: &str, p: Programme, shift_secs: i64) -> Self {
        Self {
            channel_id: channel_id.to_string(),
            title: p.title,
            desc: p.desc,
            category: p.category,
            start: p.start + shift_secs,
            stop: p.stop + shift_secs,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NowNext {
    pub channel_id: String,
    pub now: Option<ProgrammeItem>,
    pub next: Option<ProgrammeItem>,
    /// Fração (0 a 1) já exibida do programa atual.
    pub progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EpgSourceOriginKind {
    Manual,
    AutoPlaylist,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EpgSourceInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub origin: EpgSourceOriginKind,
    pub enabled: bool,
    pub offset_minutes: i32,
    pub last_loaded_at: Option<i64>,
    pub channel_count: u64,
    pub programme_count: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EpgChannelCandidateInfo {
    pub epg_id: String,
    pub display_name: String,
    pub source_id: Option<String>,
    pub source_name: Option<String>,
    pub future_programs: u32,
    pub score: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EpgTopic {
    Sports,
    Movies,
    Series,
    News,
    Kids,
    Documentaries,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EpgSportModality {
    Football,
    Basketball,
    Motorsport,
    Tennis,
    Fighting,
    Volleyball,
    AmericanFootball,
    Baseball,
    Golf,
    Cycling,
    Esports,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TopicProgrammeItem {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
    pub channel_logo: Option<String>,
    pub title: String,
    pub desc: Option<String>,
    pub category: Option<String>,
    pub start: i64,
    pub stop: i64,
    pub progress: f32,
    pub sport_modality: Option<EpgSportModality>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TopicGuideResult {
    pub total: u32,
    pub items: Vec<TopicProgrammeItem>,
    pub sport_modalities: Vec<EpgSportModality>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WishlistChannelOptionInfo {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WishlistMatchInfo {
    pub keyword: String,
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
    pub channels: Vec<WishlistChannelOptionInfo>,
    pub programme_title: String,
    pub start: i64,
    pub stop: i64,
    pub is_live: bool,
    pub minutes_until: i32,
    pub alert_key: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HeaderPair {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct XtreamConnections { pub active: i64, pub maximum: i64 }

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlaybackInfo {
    pub access_ticket: u64,
    pub url: String,
    pub headers: Vec<HeaderPair>,
    pub title: String,
    pub is_live: bool,
    /// Onde retomar (segundos); 0 = do início.
    pub resume_secs: i64,
    pub buffer_ms: u32,
    pub audio_passthrough: bool,
    pub sw_audio_decoder: bool,
    pub kind: MediaKind,
    pub source_id: String,
    pub item_id: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProfileInfo {
    pub id: i64,
    pub name: String,
    pub child: bool,
    pub has_pin: bool,
    pub ask_pin_on_open: bool,
    pub avatar_gallery: Option<u8>,
    pub avatar_tmdb_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FavoriteFolderInfo {
    pub id: String,
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FavoriteRef {
    pub source_id: String,
    pub kind: MediaKind,
    pub item_id: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChildCategoryGrant {
    pub source_id: String,
    pub kind: MediaKind,
    pub category_id: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChildProfilePolicy {
    pub child: bool,
    pub allowed: Vec<ChildCategoryGrant>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChildCategoryOption {
    pub id: String,
    pub name: String,
    pub allowed: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ImportReport {
    pub sources: u32,
    /// Fontes que precisam que o usuário informe a senha de novo.
    pub sources_needing_password: Vec<String>,
}

/// Áudio de um perfil: `normalization` = off | light | night; `equalizer` = flat | voice |
/// bass | treble | cinema; `gain_db` de 0 a 12. Valor desconhecido volta ao padrão (como na web).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AudioPrefsInfo {
    pub normalization: String,
    pub equalizer: String,
    pub gain_db: u8,
}

impl From<iptv_core::audio::AudioPrefs> for AudioPrefsInfo {
    fn from(a: iptv_core::audio::AudioPrefs) -> Self {
        Self { normalization: a.normalization.as_str().into(), equalizer: a.equalizer.as_str().into(), gain_db: a.gain_db }
    }
}

impl From<AudioPrefsInfo> for iptv_core::audio::AudioPrefs {
    fn from(a: AudioPrefsInfo) -> Self {
        iptv_core::audio::AudioPrefs::sanitize(&serde_json::json!({"normalization": a.normalization, "equalizer": a.equalizer, "gainDb": a.gain_db}))
    }
}

// --------------------------------------------------- retornos de chamada (Kotlin)

/// Cofre de segredos implementado em Kotlin (Android Keystore). Não pode lançar exceções:
/// devolva `false`/`None` em caso de falha.
#[uniffi::export(with_foreign)]
pub trait SecretStore: Send + Sync {
    fn set(&self, key: String, secret: String) -> bool;
    fn get(&self, key: String) -> Option<String>;
    fn delete(&self, key: String) -> bool;
}

/// Notificação síncrona de mudança nas permissões de conteúdo.
#[uniffi::export(with_foreign)]
pub trait AccessListener: Send + Sync {
    fn before_access_change(&self) -> bool;
    fn after_access_change(&self, revision: u64, changed: bool);
}

/// Ouvinte de mudanças. Chamado de threads de trabalho: publique na thread principal.
#[uniffi::export(with_foreign)]
pub trait StateListener: Send + Sync {
    fn on_state(&self, state: AppSnapshot);
    fn on_event(&self, event: EngineEvent);
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum EngineEvent {
    SourceRefreshStarted {
        source_id: String,
    },
    SourceRefreshed {
        source_id: String,
        channels: u32,
        movies: u32,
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
    /// O trabalho de notas do IMDb mudou (progresso, fim ou erro): leia `imdb_status()`.
    ImdbChanged,
    /// A confirmação pela capa (TMDb) mudou (progresso, fim ou erro): leia `tmdb_status()`.
    TmdbChanged,
}

/// Adaptador do cofre Kotlin para o trait do núcleo.
pub struct VaultAdapter(pub std::sync::Arc<dyn SecretStore>);

impl CoreSecretStore for VaultAdapter {
    fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        if self.0.set(key.to_string(), secret.to_string()) {
            Ok(())
        } else {
            Err(SecretError::Unavailable("falha ao gravar no cofre".into()))
        }
    }

    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.get(key.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        if self.0.delete(key.to_string()) {
            Ok(())
        } else {
            Err(SecretError::Unavailable("falha ao apagar do cofre".into()))
        }
    }
}
