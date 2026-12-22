// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Seletores: funções puras do estado para a UI (e para o redutor).

use iptv_core::model::Channel;

use crate::focus::{Grid, Zone, ZoneId};
use crate::i18n::t;
use crate::sessions::Session;
use crate::state::{AppState, Screen};

/// Itens da zona de conteúdo em Configurações (índices usados pelo redutor).
pub const SETTINGS_ITEMS: usize = 4;
pub const SETTINGS_LIGHT_MODE: usize = 0;
pub const SETTINGS_LANGUAGE: usize = 1;
pub const SETTINGS_PAIRING: usize = 2;
pub const SETTINGS_RESET_KEYS: usize = 3;
/// Controles do player: reproduzir/pausar, áudio, legendas, multiview.
pub const PLAYER_CONTROLS: usize = 4;
/// Colunas das telas de pôsteres.
pub const POSTER_COLS: usize = 5;

/// Grade lógica de foco da tela atual.
pub fn focus_grid(s: &AppState) -> Grid {
    let nav = Zone::new(ZoneId::Nav, Screen::NAV.len(), 1);
    let list = |len| Zone::new(ZoneId::Content, len, 1);
    Grid::new(match s.screen {
        Screen::Onboarding => vec![Zone::new(ZoneId::Buttons, 2, 2)],
        Screen::Home => vec![nav, list(s.sources.len())],
        Screen::Live | Screen::Guide | Screen::Search => vec![nav, list(s.catalog.visible.len())],
        Screen::Movies | Screen::Series => vec![
            nav,
            Zone::new(ZoneId::Content, s.catalog.visible.len(), POSTER_COLS),
        ],
        Screen::Player => vec![Zone::new(
            ZoneId::Controls,
            PLAYER_CONTROLS,
            PLAYER_CONTROLS,
        )],
        Screen::Settings => vec![nav, list(SETTINGS_ITEMS)],
    })
}

pub fn visible_channels(s: &AppState) -> &[Channel] {
    &s.catalog.visible
}

/// Canal sob o foco (telas de lista/grade de canais).
pub fn focused_channel(s: &AppState) -> Option<&Channel> {
    let grid = focus_grid(s);
    let z = grid.zones.get(s.focus.zone)?;
    let lists_channels = matches!(
        s.screen,
        Screen::Live | Screen::Guide | Screen::Search | Screen::Movies | Screen::Series
    );
    if z.id == ZoneId::Content && lists_channels {
        s.catalog.visible.get(s.focus.index)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageInfo {
    /// Página atual (base 0).
    pub page: usize,
    pub pages: usize,
    pub total: usize,
    pub has_prev: bool,
    pub has_next: bool,
}

pub fn page_info(s: &AppState) -> PageInfo {
    let size = s.settings.effective_page_size();
    let pages = s.catalog.total.div_ceil(size);
    PageInfo {
        page: s.catalog.page,
        pages,
        total: s.catalog.total,
        has_prev: s.catalog.page > 0,
        has_next: s.catalog.page + 1 < pages,
    }
}

/// Estado vazio: chaves i18n para explicar o que mostrar quando não há conteúdo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyState {
    pub title_key: &'static str,
    pub body_key: Option<&'static str>,
    pub hint_key: Option<&'static str>,
}

pub fn empty_state(s: &AppState) -> Option<EmptyState> {
    let content_screen = matches!(
        s.screen,
        Screen::Home
            | Screen::Live
            | Screen::Guide
            | Screen::Movies
            | Screen::Series
            | Screen::Search
    );
    if !content_screen {
        return None;
    }
    if s.sources.is_empty() {
        return Some(EmptyState {
            title_key: "empty.title",
            body_key: Some("empty.body"),
            hint_key: Some("empty.hint"),
        });
    }
    if s.screen != Screen::Home && s.catalog.visible.is_empty() && !s.catalog.loading {
        return Some(EmptyState {
            title_key: "empty.no_results",
            body_key: None,
            hint_key: None,
        });
    }
    None
}

pub fn active_session(s: &AppState) -> Option<&Session> {
    s.sessions.active()
}

/// Texto do aviso atual, no idioma da interface.
pub fn notice_text(s: &AppState) -> Option<&'static str> {
    s.notice.as_ref().map(|n| t(s.settings.language, n.key()))
}

/// Dígitos de canal em digitação (para sobrepor na tela).
pub fn channel_entry_text(s: &AppState) -> Option<&str> {
    (!s.entry.is_empty()).then(|| s.entry.digits())
}

/// Código de pareamento a exibir enquanto estiver válido.
pub fn pairing_code(s: &AppState) -> Option<&str> {
    s.pairing
        .as_ref()
        .filter(|p| !p.is_expired(s.now_ms))
        .map(|p| p.token())
}

pub fn logos_enabled(s: &AppState) -> bool {
    s.settings.logos_enabled()
}
