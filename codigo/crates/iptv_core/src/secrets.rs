// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Cofre de segredos (senhas Xtream). Invariante I4: nunca em texto claro fora do cofre.
//!
//! O núcleo só define o contrato; Android Keystore / chaveiro do SO implementam o trait
//! nas camadas de plataforma. [`MemorySecretStore`] serve a testes.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SecretError {
    #[error("cofre indisponível: {0}")]
    Unavailable(String),
}

pub trait SecretStore: Send + Sync {
    fn set(&self, key: &str, secret: &str) -> Result<(), SecretError>;
    fn get(&self, key: &str) -> Result<Option<String>, SecretError>;
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Chave de cofre usada para a senha de uma fonte.
pub fn secret_key_for_source(source_id: &str) -> String {
    format!("source:{source_id}:password")
}

/// Implementação em memória (somente testes e protótipos).
#[derive(Default)]
pub struct MemorySecretStore {
    inner: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemorySecretStore {
    // Nunca imprime os valores guardados.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.inner.lock().map(|m| m.len()).unwrap_or(0);
        write!(f, "MemorySecretStore({n} segredos)")
    }
}

impl SecretStore for MemorySecretStore {
    fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        self.inner
            .lock()
            .map_err(|e| SecretError::Unavailable(e.to_string()))?
            .insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self
            .inner
            .lock()
            .map_err(|e| SecretError::Unavailable(e.to_string()))?
            .get(key)
            .cloned())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.inner
            .lock()
            .map_err(|e| SecretError::Unavailable(e.to_string()))?
            .remove(key);
        Ok(())
    }
}
