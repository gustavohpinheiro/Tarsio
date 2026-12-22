// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `AppState`: o estado completo e serializável por *snapshot* da aplicação.

use std::collections::BTreeMap;

use iptv_core::model::{Channel, Source};

use crate::focus::{ChannelEntry, FocusPos};
use crate::onboarding::Onboarding;
use crate::pairing::Pairing;
use crate::sessions::Sessions;
use crate::settings::Settings;

/// Telas do app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Screen {
    #[default]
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

impl Screen {
    /// Entradas do menu lateral, em ordem.
    pub const NAV: [Screen; 7] = [
        Screen::Home,
        Screen::Live,
        Screen::Guide,
        Screen::Movies,
        Screen::Series,
        Screen::Search,
        Screen::Settings,
    ];

    /// Chave i18n do nome da tela.
    pub fn title_key(self) -> &'static str {
        match self {
            Screen::Home | Screen::Onboarding => "nav.home",
            Screen::Live | Screen::Player => "nav.live",
            Screen::Guide => "nav.guide",
            Screen::Movies => "nav.movies",
            Screen::Series => "nav.series",
            Screen::Search => "nav.search",
            Screen::Settings => "nav.settings",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "Default".to_string(),
        }
    }
}

/// Aviso transitório ao usuário (limpo na próxima ação do usuário).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    SessionLimit,
    PairingExpired,
    PairingInvalid,
    PairingLocked,
    FetchFailed { source_id: String },
    ConfigImported { sources: usize },
    ChannelNotFound { number: u32 },
    PlaybackFailed,
}

impl Notice {
    /// Chave i18n do texto.
    pub fn key(&self) -> &'static str {
        match self {
            Notice::SessionLimit => "notice.session_limit",
            Notice::PairingExpired => "notice.pairing_expired",
            Notice::PairingInvalid => "notice.pairing_invalid",
            Notice::PairingLocked => "notice.pairing_locked",
            Notice::FetchFailed { .. } => "notice.fetch_failed",
            Notice::ConfigImported { .. } => "notice.config_imported",
            Notice::ChannelNotFound { .. } => "notice.channel_not_found",
            Notice::PlaybackFailed => "notice.playback_failed",
        }
    }
}

/// Onde pôr o foco quando a próxima página chegar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoadFocus {
    /// Manter (ajustando aos limites).
    #[default]
    Keep,
    First,
    Last,
}

/// Catálogo visível (uma página) e o pedido que o originou.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalog {
    pub visible: Vec<Channel>,
    /// Página atual (base 0).
    pub page: usize,
    /// Total de itens que casam com a consulta.
    pub total: usize,
    /// Texto de busca ativo (vazio = tudo).
    pub query: String,
    /// Número do último `LoadPage` emitido; respostas com outro número são descartadas.
    pub seq: u64,
    pub loading: bool,
    pub load_focus: LoadFocus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub screen: Screen,
    /// Tela para a qual voltar ao sair do player.
    pub return_screen: Screen,
    pub sources: Vec<Source>,
    pub catalog: Catalog,
    pub settings: Settings,
    pub profile: Profile,
    pub onboarding: Onboarding,
    pub focus: FocusPos,
    pub entry: ChannelEntry,
    pub sessions: Sessions,
    /// Canal exibido antes do atual (tecla "último canal").
    pub last_channel: Option<Channel>,
    pub pairing: Option<Pairing>,
    pub notice: Option<Notice>,
    /// Relógio lógico (ms), alimentado só por `Action::Tick`.
    pub now_ms: i64,
    /// Última ação do usuário no relógio lógico do redutor.
    pub last_input_ms: i64,
    /// Instante lógico da última busca de cada fonte (base do agendamento).
    pub last_fetch_ms: BTreeMap<String, i64>,
}

impl Default for AppState {
    fn default() -> Self {
        let mut s = Self {
            screen: Screen::Onboarding,
            return_screen: Screen::Home,
            sources: Vec::new(),
            catalog: Catalog::default(),
            settings: Settings::default(),
            profile: Profile::default(),
            onboarding: Onboarding::default(),
            focus: FocusPos::default(),
            entry: ChannelEntry::default(),
            sessions: Sessions::default(),
            last_channel: None,
            pairing: None,
            notice: None,
            now_ms: 0,
            last_input_ms: 0,
            last_fetch_ms: BTreeMap::new(),
        };
        s.focus = crate::selectors::focus_grid(&s)
            .initial()
            .unwrap_or_default();
        s
    }
}
