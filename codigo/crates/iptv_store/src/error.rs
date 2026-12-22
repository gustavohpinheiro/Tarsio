// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Erros do armazenamento.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("erro de banco de dados: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("erro de serialização: {0}")]
    Json(#[from] serde_json::Error),
    #[error("registro não encontrado: {0}")]
    NotFound(String),
    #[error("esquema do banco (v{found}) é mais novo que o suportado (v{supported})")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("PIN inválido: use de 4 a 8 dígitos")]
    InvalidPin,
    #[error("nenhum PIN configurado")]
    NoPin,
    #[error("PIN incorreto")]
    WrongPin,
    #[error("categoria bloqueada por PIN")]
    Locked,
    #[error("operação inválida: {0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;
