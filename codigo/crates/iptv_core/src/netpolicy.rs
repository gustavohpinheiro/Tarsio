// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Política de rede: HTTPS sempre; HTTP simples (*cleartext*) apenas para hosts das fontes
//! cadastradas (ou hosts explicitamente liberados pelo usuário). Substitui o "cleartext global".

use std::collections::BTreeSet;

use thiserror::Error;
use url::Url;

use crate::model::{Source, SourceKind};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum NetPolicyError {
    #[error("tráfego sem criptografia bloqueado para o host {host}")]
    CleartextBlocked { host: String },
    #[error("URL inválida: {0}")]
    InvalidUrl(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetPolicy {
    cleartext_hosts: BTreeSet<String>,
}

fn host_of(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()?
        .host_str()
        .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
}

impl NetPolicy {
    /// Política vazia: só HTTPS.
    pub fn new() -> Self {
        Self::default()
    }

    /// Libera HTTP simples para os hosts das fontes de rede (M3U por URL e Xtream).
    pub fn from_sources(sources: &[Source]) -> Self {
        let mut p = Self::new();
        for s in sources {
            if matches!(s.kind, SourceKind::M3uUrl | SourceKind::Xtream) {
                if let Some(h) = host_of(&s.url) {
                    p.cleartext_hosts.insert(h);
                }
            }
        }
        p
    }

    /// Libera um host adicional (decisão explícita do usuário).
    pub fn allow_host(&mut self, host: &str) {
        self.cleartext_hosts
            .insert(host.trim().to_ascii_lowercase());
    }

    pub fn allowed_hosts(&self) -> impl Iterator<Item = &str> {
        self.cleartext_hosts.iter().map(String::as_str)
    }

    /// Verifica se uma requisição para `url` é permitida.
    pub fn check(&self, url: &str) -> Result<(), NetPolicyError> {
        let u = Url::parse(url).map_err(|e| NetPolicyError::InvalidUrl(e.to_string()))?;
        if u.scheme() == "https" {
            return Ok(());
        }
        let host = u
            .host_str()
            .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
            .ok_or_else(|| NetPolicyError::InvalidUrl(url.to_string()))?;
        if self.cleartext_hosts.contains(&host) {
            Ok(())
        } else {
            Err(NetPolicyError::CleartextBlocked { host })
        }
    }
}
