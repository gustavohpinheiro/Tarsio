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
}

impl From<SecretError> for RuntimeError {
    fn from(e: SecretError) -> Self {
        RuntimeError::Secret(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, RuntimeError>;

impl RuntimeError {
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
