//! Exportação/importação de configuração em JSON versionado.
//!
//! O arquivo contém fontes **sem senhas** (nem referências ao cofre) e as preferências.
//! Parâmetros de consulta sensíveis nas URLs (`password`, `token`...) também são removidos.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::model::{Source, SourceKind};
use crate::playback::PlaybackPrefs;

/// Versão atual do formato.
pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("JSON inválido: {0}")]
    InvalidJson(String),
    #[error("arquivo sem campo `version`")]
    MissingVersion,
    #[error(
        "o arquivo é da versão {found}, mais nova que a suportada ({supported}); atualize o app"
    )]
    FutureVersion { found: u64, supported: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSource {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    pub url: String,
    pub username: Option<String>,
    pub user_agent: Option<String>,
    pub refresh_hours: Option<u32>,
    /// A senha não foi exportada: o usuário precisa informá-la após importar.
    pub secret_required: bool,
}

impl ExportedSource {
    /// Converte para [`Source`] (sem referência de segredo; a senha deve ser pedida ao usuário).
    pub fn into_source(self) -> Source {
        Source {
            id: self.id,
            name: self.name,
            kind: self.kind,
            url: self.url,
            username: self.username,
            secret_ref: None,
            user_agent: self.user_agent,
            refresh_hours: self.refresh_hours,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub ui_language: String,
    /// Ajuste global do EPG, em horas.
    pub epg_shift_hours: f64,
    pub playback: PlaybackPrefs,
    /// Hosts com HTTP simples liberados pelo usuário.
    pub allowed_cleartext_hosts: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            ui_language: "pt-BR".to_string(),
            epg_shift_hours: 0.0,
            playback: PlaybackPrefs::default(),
            allowed_cleartext_hosts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigExport {
    pub version: u32,
    pub sources: Vec<ExportedSource>,
    pub preferences: Preferences,
}

const SENSITIVE_PARAMS: [&str; 6] = ["password", "pass", "pwd", "token", "secret", "apikey"];

/// Remove senha embutida (userinfo e parâmetros sensíveis). Retorna a URL e se algo foi removido.
pub fn redact_url(raw: &str) -> (String, bool) {
    let Ok(mut u) = Url::parse(raw) else {
        return (raw.to_string(), false);
    };
    let mut redacted = false;
    if u.password().is_some() {
        let _ = u.set_password(None);
        redacted = true;
    }
    if u.query().is_some() {
        let pairs: Vec<(String, String)> = u
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let kept: Vec<&(String, String)> = pairs
            .iter()
            .filter(|(k, _)| !SENSITIVE_PARAMS.contains(&k.to_ascii_lowercase().as_str()))
            .collect();
        if kept.len() != pairs.len() {
            redacted = true;
            if kept.is_empty() {
                u.set_query(None);
            } else {
                u.query_pairs_mut()
                    .clear()
                    .extend_pairs(kept.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
        }
    }
    (
        if redacted {
            u.to_string()
        } else {
            raw.to_string()
        },
        redacted,
    )
}

impl ConfigExport {
    /// Monta o documento de exportação a partir das fontes e preferências atuais.
    pub fn new(sources: &[Source], preferences: Preferences) -> Self {
        let sources = sources
            .iter()
            .map(|s| {
                let (url, redacted) = redact_url(&s.url);
                ExportedSource {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    kind: s.kind,
                    url,
                    username: s.username.clone(),
                    user_agent: s.user_agent.clone(),
                    refresh_hours: s.refresh_hours,
                    secret_required: redacted
                        || s.kind == SourceKind::Xtream
                        || s.secret_ref.is_some(),
                }
            })
            .collect();
        Self {
            version: CONFIG_VERSION,
            sources,
            preferences,
        }
    }
}

/// Serializa em JSON legível.
pub fn export_json(cfg: &ConfigExport) -> String {
    serde_json::to_string_pretty(cfg).expect("ConfigExport é sempre serializável")
}

/// Lê um JSON exportado. Rejeita versões futuras antes de interpretar o restante.
pub fn import_json(text: &str) -> Result<ConfigExport, ConfigError> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| ConfigError::InvalidJson(e.to_string()))?;
    let found = v
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or(ConfigError::MissingVersion)?;
    if found > CONFIG_VERSION as u64 {
        return Err(ConfigError::FutureVersion {
            found,
            supported: CONFIG_VERSION,
        });
    }
    serde_json::from_value(v).map_err(|e| ConfigError::InvalidJson(e.to_string()))
}
