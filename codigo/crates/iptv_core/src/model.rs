// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Modelo de domínio comum a M3U e Xtream.

use serde::{Deserialize, Serialize};

/// Tipo de fonte cadastrada pelo usuário.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    M3uUrl,
    M3uFile,
    Xtream,
}

/// Fonte de conteúdo. A senha **nunca** fica aqui: só uma referência ao cofre (`secret_ref`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    /// URL da playlist, caminho do arquivo ou base do servidor Xtream.
    pub url: String,
    pub username: Option<String>,
    /// Chave no cofre de segredos (ver [`crate::secrets`]).
    pub secret_ref: Option<String>,
    pub user_agent: Option<String>,
    /// Intervalo de atualização automática, em horas.
    pub refresh_hours: Option<u32>,
}

/// Tipo de categoria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryKind {
    Live,
    Vod,
    Series,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub kind: CategoryKind,
    pub order: u32,
    pub hidden: bool,
    pub locked: bool,
}

/// Modo de catch-up (atributo `catchup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchupMode {
    Default,
    Append,
    Shift,
    Flussonic,
    Xc,
    Vod,
}

impl CatchupMode {
    /// Interpreta o valor textual do atributo `catchup` (sem diferenciar maiúsculas).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "default" => Some(Self::Default),
            "append" => Some(Self::Append),
            "shift" | "siptv" => Some(Self::Shift),
            "flussonic" | "fs" | "flussonic-hls" | "flussonic-ts" => Some(Self::Flussonic),
            "xc" => Some(Self::Xc),
            "vod" => Some(Self::Vod),
            _ => None,
        }
    }
}

/// Configuração de catch-up de um canal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatchupConfig {
    pub mode: CatchupMode,
    /// Janela de arquivo em dias (`catchup-days`).
    pub days: u32,
    /// Modelo de URL (`catchup-source`).
    pub source: Option<String>,
    /// Deslocamento, em segundos, do fuso do servidor (usado no modo `xc`). Padrão 0 (UTC).
    #[serde(default)]
    pub server_offset_secs: i32,
}

/// Opções de rede por item (`#EXTVLCOPT`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamOptions {
    pub user_agent: Option<String>,
    pub referrer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: String,
    pub source_id: String,
    pub name: String,
    pub number: Option<u32>,
    pub logo: Option<String>,
    pub group: Option<String>,
    pub category_id: Option<String>,
    pub tvg_id: Option<String>,
    pub tvg_name: Option<String>,
    /// Ajuste manual do canal, em horas (`tvg-shift`).
    pub tvg_shift: Option<f64>,
    pub url: String,
    pub catchup: Option<CatchupConfig>,
    pub options: StreamOptions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vod {
    pub id: String,
    pub source_id: String,
    pub title: String,
    pub cover: Option<String>,
    pub plot: Option<String>,
    pub year: Option<i32>,
    pub rating: Option<f64>,
    pub duration_secs: Option<i64>,
    pub container: Option<String>,
    pub category_id: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub id: String,
    pub source_id: String,
    pub title: String,
    pub cover: Option<String>,
    pub plot: Option<String>,
    pub rating: Option<f64>,
    pub category_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    pub series_id: String,
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub duration_secs: Option<i64>,
    pub container: Option<String>,
    pub url: String,
}

/// Programa de EPG. `start`/`stop` são instantes Unix em UTC (invariante I1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Programme {
    pub channel_id: String,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub desc: Option<String>,
    pub category: Option<String>,
}
