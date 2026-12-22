// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `Action`: intenções do usuário e resultados de efeitos.

use std::sync::Arc;

use iptv_core::model::{Channel, Source};

use crate::i18n::Lang;
use crate::keys::Key;
use crate::sessions::SessionId;
use crate::settings::Settings;
use crate::state::Screen;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    // ---- intenções do usuário ----
    /// Tecla lógica (já traduzida pelo mapa de teclas).
    Key(Key),
    /// Código bruto da plataforma; passa pelo mapa remapeável.
    KeyCode(u32),
    Navigate(Screen),
    AddSource(Source),
    RemoveSource(String),
    RefreshSource(String),
    SetSearchQuery(String),
    NextPage,
    PrevPage,
    PlayChannel(Channel),
    /// Abre mais uma sessão (PiP/multiview); a 5ª é recusada.
    AddSession(Channel),
    CloseSession(SessionId),
    SetActiveSession(SessionId),
    SetLightMode(bool),
    SetLanguage(Lang),
    RemapKey {
        code: u32,
        key: Key,
    },
    ResetKeys,
    SelectProfile {
        id: String,
        name: String,
    },
    /// Limpa conteúdo de uma sessão anterior antes de mudar a política de acesso.
    ClearSensitiveView,
    OnboardingNext,
    OnboardingBack,
    OnboardingSkip,
    StartPairing,
    StopPairing,

    // ---- agendamento ----
    /// Passagem do tempo lógico (ms desde um marco qualquer). Dispara expirações e atualizações agendadas.
    Tick {
        now_ms: i64,
    },

    // ---- resultados de efeitos / eventos da plataforma ----
    SettingsLoaded(Box<Settings>),
    SourcesLoaded(Vec<Source>),
    SourceFetched {
        source_id: String,
        bytes: Arc<[u8]>,
    },
    SourceFetchFailed {
        source_id: String,
    },
    PlaylistParsed {
        source_id: String,
        channels: usize,
        warnings: usize,
    },
    PageLoaded {
        seq: u64,
        page: usize,
        total: usize,
        channels: Vec<Channel>,
    },
    ChannelResolved {
        number: u32,
        channel: Option<Channel>,
    },
    PairingTokenReady {
        token: String,
    },
    PairingPayloadReceived {
        token: String,
        json: String,
    },
    PlaybackFailed {
        session: SessionId,
    },
}

impl Action {
    /// A ação nasce de um gesto do usuário (não de um resultado ou do relógio)?
    pub fn is_user_initiated(&self) -> bool {
        !matches!(
            self,
            Action::Tick { .. }
                | Action::ClearSensitiveView
                | Action::SettingsLoaded(_)
                | Action::SourcesLoaded(_)
                | Action::SourceFetched { .. }
                | Action::SourceFetchFailed { .. }
                | Action::PlaylistParsed { .. }
                | Action::PageLoaded { .. }
                | Action::ChannelResolved { .. }
                | Action::PairingTokenReady { .. }
                | Action::PairingPayloadReceived { .. }
                | Action::PlaybackFailed { .. }
        )
    }
}
