// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `Effect`: pedidos de I/O descritos como dados; um executor da plataforma os realiza e
//! devolve o resultado como `Action`.

use std::sync::Arc;

use iptv_core::model::Source;
use iptv_core::playback::PlaybackRequest;

use crate::sessions::SessionId;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Baixa a fonte (rede). Resultado: `SourceFetched`/`SourceFetchFailed`.
    FetchSource {
        source: Source,
    },
    /// Interpreta e grava o M3U. Resultado: `PlaylistParsed`.
    ParseM3u {
        source_id: String,
        bytes: Arc<[u8]>,
    },
    /// Lê uma página do catálogo no armazenamento local. Resultado: `PageLoaded { seq, .. }`.
    LoadPage {
        seq: u64,
        query: String,
        page: usize,
        page_size: usize,
        profile_id: String,
    },
    /// Procura um canal pelo número. Resultado: `ChannelResolved`.
    ResolveChannel {
        number: u32,
    },
    PersistSettings(Box<Settings>),
    PersistSources(Vec<Source>),
    PersistActiveProfile {
        profile_id: String,
    },
    Play {
        session: SessionId,
        request: PlaybackRequest,
    },
    Stop {
        session: SessionId,
    },
    /// Pede entropia à plataforma. Resultado: `PairingTokenReady`.
    GeneratePairingToken,
    StartPairingServer {
        token: String,
        expires_at_ms: i64,
    },
    StopPairingServer,
}

impl Effect {
    /// O efeito acessa a rede externa? Só `FetchSource` — e só pode ser emitido após ação do
    /// usuário ou agendamento (`Tick` com atualização vencida).
    pub fn is_network(&self) -> bool {
        matches!(self, Effect::FetchSource { .. })
    }
}
