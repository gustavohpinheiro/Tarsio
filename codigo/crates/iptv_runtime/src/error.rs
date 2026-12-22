// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Erros do executor.

use iptv_core::secrets::SecretError;
use iptv_net::NetError;
use iptv_store::StoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("armazenamento: {0}")]
    Store(#[from] StoreError),
    #[error("rede: {0}")]
    Net(#[from] NetError),
    #[error("cofre de segredos: {0}")]
    Secret(String),
    #[error("senha da fonte não encontrada no cofre")]
    MissingSecret,
    #[error("autenticação recusada pelo servidor")]
    AuthFailed,
    #[error("operação inválida: {0}")]
    Invalid(String),
    #[error("erro de E/S: {0}")]
    Io(String),
    #[error("operação cancelada")]
    Cancelled,
    #[error("Chave do TMDb recusada. Confira a chave nas configurações.")]
    TmdbAuth,
    #[error("TMDb: {0}")]
    TmdbUnavailable(String),
    #[error("TMDb parcialmente indisponível; tente novamente mais tarde")]
    TmdbPartial,
}

impl From<SecretError> for RuntimeError {
    fn from(e: SecretError) -> Self {
        RuntimeError::Secret(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, RuntimeError>;

impl RuntimeError {
    /// Código estável do núcleo para apresentação de falhas de atualização.
    pub fn diagnostic_code(&self) -> &'static str {
        use iptv_core::diagnostics::{diagnostic_key, DiagnosticEvidence};
        // Conexão encerrada no meio da resposta: código próprio, distinto de "sem rede" e de tempo esgotado.
        if matches!(self, RuntimeError::Net(NetError::ConnectionClosed)) {
            return "server_closed";
        }
        let (message, http_status) = match self {
            RuntimeError::Net(NetError::Http(status)) => (String::new(), Some(*status)),
            RuntimeError::Net(NetError::Dns) => ("dns".into(), None),
            RuntimeError::Net(NetError::Timeout) => ("timeout".into(), None),
            RuntimeError::Net(NetError::Connect | NetError::Io(_)) => ("network".into(), None),
            RuntimeError::Invalid(_) => ("source_invalid".into(), None),
            RuntimeError::AuthFailed | RuntimeError::MissingSecret => ("account_auth".into(), None),
            _ => (String::new(), None),
        };
        diagnostic_key(&DiagnosticEvidence { message, http_status, ..Default::default() })
    }

    /// Mensagem curta e segura para o usuário (sem URLs nem credenciais).
    pub fn user_message(&self) -> String {
        match self {
            RuntimeError::Net(n) => n.diagnose().message,
            other => other.to_string(),
        }
    }

    pub(crate) fn from_net_cancelable(e: NetError, cancel: &std::sync::atomic::AtomicBool) -> Self {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            RuntimeError::Cancelled
        } else {
            RuntimeError::Net(e)
        }
    }
}
