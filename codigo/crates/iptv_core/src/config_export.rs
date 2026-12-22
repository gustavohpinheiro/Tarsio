// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Exportação/importação de configuração em JSON versionado.
//!
//! O arquivo contém fontes **sem senhas** (nem referências ao cofre) e as preferências.
//! Parâmetros de consulta sensíveis nas URLs (`password`, `token`...) também são removidos.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::audio::AudioPrefs;
use crate::model::{Source, SourceKind};
use crate::playback::PlaybackPrefs;

/// Versão atual do formato.
pub const CONFIG_VERSION: u32 = 1;

/// Limite máximo do arquivo de configuração importado (antes da desserialização).
pub const MAX_CONFIG_BYTES: usize = 512 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("arquivo de configuração grande demais ({size} bytes; máximo {max})")]
    TooLarge { size: usize, max: usize },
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
    /// Senha Xtream (preenchida apenas no backup cifrado na nuvem; nunca na exportação em texto claro).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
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

/// Preferências transportadas. Campo ausente não é o mesmo que o valor padrão: quem importa mantém o que já tem
/// (o painel, por exemplo, não envia guia, reprodução nem hosts liberados). A ausência sobrevive à regravação.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_language: Option<String>,
    /// Ajuste global do EPG, em horas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epg_shift_hours: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback: Option<PlaybackPrefs>,
    /// Hosts com HTTP simples liberados pelo usuário.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_cleartext_hosts: Option<Vec<String>>,
}

/// Áudio de um perfil. Os ids de perfil mudam de um aparelho para outro; o nome é o que casa na importação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedProfileAudio {
    pub profile: String,
    pub audio: AudioPrefs,
}

/// Máximo de perfis de áudio lidos de um arquivo importado.
const MAX_AUDIO_PROFILES: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigExport {
    pub version: u32,
    pub sources: Vec<ExportedSource>,
    pub preferences: Preferences,
    /// Áudio por perfil. Ausente em arquivos antigos; o formato continua na versão 1
    /// (campo novo opcional: leitores antigos o ignoram).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_profiles: Vec<ExportedProfileAudio>,
    /// Preferências da casca web (player/tema/idioma), preservadas no mesmo JSON de exportação.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_prefs: Option<serde_json::Value>,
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
                    secret: None,
                }
            })
            .collect();
        Self {
            version: CONFIG_VERSION,
            sources,
            preferences,
            audio_profiles: Vec::new(),
            player_prefs: None,
        }
    }

    /// Monta o documento para backup cifrado na nuvem, preservando credenciais de URL e senhas Xtream.
    pub fn new_with_secrets(
        sources: &[Source],
        preferences: Preferences,
        mut secret_of: impl FnMut(&Source) -> Option<String>,
    ) -> Self {
        let sources = sources
            .iter()
            .map(|s| {
                let secret = if s.kind == SourceKind::Xtream {
                    secret_of(s).filter(|v| !v.is_empty())
                } else {
                    None
                };
                ExportedSource {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    kind: s.kind,
                    url: s.url.clone(),
                    username: s.username.clone(),
                    user_agent: s.user_agent.clone(),
                    refresh_hours: s.refresh_hours,
                    secret_required: s.kind == SourceKind::Xtream && secret.is_none(),
                    secret,
                }
            })
            .collect();
        Self {
            version: CONFIG_VERSION,
            sources,
            preferences,
            audio_profiles: Vec::new(),
            player_prefs: None,
        }
    }

    /// Anexa preferências da casca web (somente objeto JSON válido).
    pub fn with_player_prefs(mut self, player_prefs: Option<serde_json::Value>) -> Self {
        self.player_prefs = player_prefs.filter(|v| v.is_object());
        self
    }

    /// Acrescenta apenas perfis com áudio não neutro (perfis no padrão, inclusive infantis sem
    /// ajuste, ficam de fora para não expor nomes à toa).
    pub fn with_audio(mut self, profiles: impl IntoIterator<Item = (String, AudioPrefs)>) -> Self {
        self.audio_profiles = profiles
            .into_iter()
            .filter(|(_, audio)| !audio.is_neutral())
            .map(|(profile, audio)| ExportedProfileAudio { profile, audio })
            .collect();
        self
    }

    /// Áudio exportado para cada nome de perfil conhecido (sem diferenciar maiúsculas, espaços nas
    /// pontas ignorados). Nomes repetidos: vale o primeiro; o que não casa com nenhum perfil é ignorado.
    pub fn audio_for_profiles<'a, T>(&self, profiles: impl IntoIterator<Item = (&'a str, T)>) -> Vec<(T, AudioPrefs)> {
        let wanted: Vec<(String, AudioPrefs)> = self
            .audio_profiles
            .iter()
            .take(MAX_AUDIO_PROFILES)
            .map(|e| (e.profile.trim().to_lowercase(), e.audio))
            .collect();
        profiles
            .into_iter()
            .filter_map(|(name, id)| {
                let name = name.trim().to_lowercase();
                wanted.iter().find(|(n, _)| !n.is_empty() && *n == name).map(|(_, a)| (id, *a))
            })
            .collect()
    }
}

/// Serializa em JSON legível.
pub fn export_json(cfg: &ConfigExport) -> String {
    serde_json::to_string_pretty(cfg).expect("ConfigExport é sempre serializável")
}

/// Lê um JSON exportado. Limita o tamanho e rejeita versões futuras antes de interpretar o restante.
pub fn import_json(text: &str) -> Result<ConfigExport, ConfigError> {
    if text.len() > MAX_CONFIG_BYTES {
        return Err(ConfigError::TooLarge {
            size: text.len(),
            max: MAX_CONFIG_BYTES,
        });
    }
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
