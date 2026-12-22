// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Regras puras e modelos de domínio da gravação.
//!
//! Nenhuma operação de rede ou disco fica aqui: este módulo valida política de perfil
//! (proibido para perfil infantil e perfil pendente), aceite explícito do aviso legal,
//! limite de conexões da conta (`max_connections`), orçamento de espaço em disco e
//! transições de estado das gravações.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Reserva mínima deixada livre no armazenamento para não travar o sistema (100 MiB).
pub const MIN_FREE_RESERVE_BYTES: u64 = 100 * 1024 * 1024;
/// Espaço útil mínimo exigido para iniciar uma nova gravação (32 MiB).
pub const MIN_START_FREE_BYTES: u64 = 32 * 1024 * 1024;
/// Limite padrão configurável (2048 MiB = 2 GiB).
pub const DEFAULT_RECORDING_LIMIT_MB: u64 = 2048;
/// Limite mínimo configurável em MiB (quando não é 0 = sem teto próprio além da reserva livre).
pub const MIN_RECORDING_LIMIT_MB: u64 = 256;
/// Limite máximo configurável em MiB (1 TiB).
pub const MAX_RECORDING_LIMIT_MB: u64 = 1024 * 1024;
/// Máximo de entradas mantidas no histórico por perfil.
pub const MAX_RECORDING_ENTRIES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingStatus {
    Scheduled,
    Recording,
    Completed,
    Stopped,
    Failed,
}

impl RecordingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Recording => "recording",
            Self::Completed => "completed",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "scheduled" => Some(Self::Scheduled),
            "recording" => Some(Self::Recording),
            "completed" => Some(Self::Completed),
            "stopped" => Some(Self::Stopped),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Recording)
    }

    pub fn is_playable(self) -> bool {
        matches!(self, Self::Completed | Self::Stopped)
    }
}

/// Preferências de gravação de um perfil (desligada e sem aceite por padrão).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingPrefs {
    pub enabled: bool,
    pub notice_accepted: bool,
    /// Teto em MiB (0 = usa apenas o espaço livre menos [`MIN_FREE_RESERVE_BYTES`]).
    pub limit_mb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_id: Option<String>,
}

impl Default for RecordingPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            notice_accepted: false,
            limit_mb: DEFAULT_RECORDING_LIMIT_MB,
            storage_id: None,
        }
    }
}

impl RecordingPrefs {
    pub fn is_default(&self) -> bool {
        !self.enabled
            && !self.notice_accepted
            && self.limit_mb == DEFAULT_RECORDING_LIMIT_MB
            && self.storage_id.is_none()
    }

    /// Normaliza os valores: sem aceite do aviso, `enabled` é sempre `false`.
    pub fn sanitize(mut self) -> Self {
        if !self.notice_accepted {
            self.enabled = false;
        }
        if self.limit_mb != 0 {
            self.limit_mb = self
                .limit_mb
                .clamp(MIN_RECORDING_LIMIT_MB, MAX_RECORDING_LIMIT_MB);
        }
        self.storage_id = self
            .storage_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 128);
        self
    }

    pub fn parse_json(json: &str) -> Result<Self, String> {
        let mut parsed: Self =
            serde_json::from_str(json).map_err(|e| format!("gravação inválida: {e}"))?;
        if parsed.limit_mb != 0 {
            parsed.limit_mb = parsed
                .limit_mb
                .clamp(MIN_RECORDING_LIMIT_MB, MAX_RECORDING_LIMIT_MB);
        }
        parsed.storage_id = parsed
            .storage_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 128);
        Ok(parsed)
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// Metadados de uma gravação (agendada, em curso ou concluída).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingEntry {
    pub id: String,
    pub source_id: String,
    pub channel_id: String,
    pub channel_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_title: Option<String>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled_end_at: Option<i64>,
    #[serde(default)]
    pub duration_secs: i64,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub size_bytes: u64,
    pub status: RecordingStatus,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

fn default_format() -> String {
    "ts".to_string()
}

/// Atualização parcial de uma gravação em curso ou encerrada.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingUpdate {
    pub duration_secs: Option<i64>,
    pub file_path: Option<String>,
    pub size_bytes: Option<u64>,
    pub status: Option<RecordingStatus>,
    pub format: Option<String>,
    pub error: Option<String>,
    pub updated_at: Option<i64>,
}

/// Orçamento de armazenamento disponível para gravações.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageBudget {
    pub can_start: bool,
    pub max_write_bytes: u64,
    pub reason: Option<&'static str>,
}

/// Verifica se o perfil tem permissão estrutural de usar o recurso de gravação.
pub fn validate_profile_access(is_child: bool, pending_profile: bool) -> Result<(), &'static str> {
    if pending_profile {
        return Err("perfil pendente");
    }
    if is_child {
        return Err("perfil infantil não pode gravar");
    }
    Ok(())
}

/// Verifica se o perfil pode iniciar/agendar uma gravação (acesso + opção ligada + aceite explícito).
pub fn validate_recording_ready(
    prefs: &RecordingPrefs,
    is_child: bool,
    pending_profile: bool,
) -> Result<(), &'static str> {
    validate_profile_access(is_child, pending_profile)?;
    if !prefs.notice_accepted {
        return Err("aviso de gravação não aceito");
    }
    if !prefs.enabled {
        return Err("gravação desativada");
    }
    Ok(())
}

/// Detecta proteção DRM / cifra em manifestos HLS (`#EXT-X-KEY`, `#EXT-X-SESSION-KEY`) ou DASH (`ContentProtection`).
pub fn detect_protected_manifest(text: &str) -> Option<&'static str> {
    let mut is_mpd = false;
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("#EXT-X-SESSION-KEY") {
            return Some("drm_protected");
        }
        if upper.starts_with("#EXT-X-KEY") {
            let attrs = upper.split_once(':').map(|(_, rhs)| rhs).unwrap_or("");
            let method = attrs
                .split(',')
                .find_map(|part| {
                    let p = part.trim();
                    let rest = p.strip_prefix("METHOD")?;
                    let eq = rest.trim_start().strip_prefix('=')?;
                    Some(eq.trim().trim_matches('"').trim_matches('\''))
                })
                .unwrap_or("");
            if method != "NONE" {
                return Some("drm_protected");
            }
        }
        if upper.contains("<MPD") {
            is_mpd = true;
        }
        if (is_mpd || upper.contains("URN:MPEG:DASH") || upper.contains("CONTENTPROTECTION"))
            && (upper.contains("<CONTENTPROTECTION") || upper.contains("CONTENTPROTECTION"))
        {
            return Some("drm_protected");
        }
    }
    None
}

/// Verifica a regra inviolável de rede e o limite `max_connections` do provedor.
///
/// - Nunca permite mais de 1 gravação simultânea.
/// - Ao reaproveitar a conexão ativa do player (`reusing_player_conn`), nenhuma conexão nova é
///   aberta, portanto não deve ser bloqueada por `active >= max`.
/// - Sem reaproveitar (`!reusing_player_conn`), nunca inicia se o player ainda estiver ocupando
///   conexão ao provedor, e respeita `max_connections` recente (descontando 1 conexão apenas se
///   o próprio player acabou de fechá-la nesta origem).
#[allow(clippy::too_many_arguments)]
pub fn check_connection_allowance(
    reusing_player_conn: bool,
    active_recordings: usize,
    max_connections: Option<u32>,
    active_cons: Option<u32>,
    checked_at: Option<i64>,
    now: i64,
    player_busy_other: bool,
) -> Result<(), &'static str> {
    check_connection_allowance_with_freed(
        reusing_player_conn,
        active_recordings,
        max_connections,
        active_cons,
        checked_at,
        now,
        player_busy_other,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn check_connection_allowance_with_freed(
    reusing_player_conn: bool,
    active_recordings: usize,
    max_connections: Option<u32>,
    active_cons: Option<u32>,
    checked_at: Option<i64>,
    now: i64,
    player_busy_other: bool,
    freed_player_conn: bool,
) -> Result<(), &'static str> {
    if active_recordings > 0 {
        return Err("recording_already_active");
    }
    if reusing_player_conn {
        return Ok(());
    }
    if player_busy_other {
        return Err("parallel_connection_forbidden");
    }
    if let (Some(max), Some(active), Some(at)) = (max_connections, active_cons, checked_at) {
        let effective_active = if freed_player_conn {
            active.saturating_sub(1)
        } else {
            active
        };
        if max > 0
            && effective_active >= max
            && crate::retry::fresh_connection_info(at as f64, now as f64)
        {
            return Err("connection_limit_reached");
        }
    }
    Ok(())
}

/// Calcula quanto ainda pode ser gravado em bytes respeitando espaço livre, reserva e teto.
pub fn storage_budget(
    free_bytes: u64,
    used_recordings_bytes: u64,
    limit_mb: u64,
) -> StorageBudget {
    let free_after_reserve = free_bytes.saturating_sub(MIN_FREE_RESERVE_BYTES);
    let cap_remaining = if limit_mb > 0 {
        let cap_bytes = limit_mb.saturating_mul(1024 * 1024);
        cap_bytes.saturating_sub(used_recordings_bytes)
    } else {
        free_after_reserve
    };
    let max_write_bytes = free_after_reserve.min(cap_remaining);
    if free_after_reserve < MIN_START_FREE_BYTES {
        return StorageBudget {
            can_start: false,
            max_write_bytes,
            reason: Some("insufficient_storage"),
        };
    }
    if limit_mb > 0 && cap_remaining < MIN_START_FREE_BYTES {
        return StorageBudget {
            can_start: false,
            max_write_bytes,
            reason: Some("storage_limit_reached"),
        };
    }
    StorageBudget {
        can_start: true,
        max_write_bytes,
        reason: None,
    }
}

/// Decide se uma gravação em curso deve parar com segurança por falta de espaço ou teto atingido.
pub fn should_stop_for_space(
    free_bytes: u64,
    used_recordings_bytes: u64,
    limit_mb: u64,
) -> bool {
    if free_bytes <= MIN_FREE_RESERVE_BYTES {
        return true;
    }
    if limit_mb > 0 {
        let cap_bytes = limit_mb.saturating_mul(1024 * 1024);
        if used_recordings_bytes >= cap_bytes {
            return true;
        }
    }
    false
}

/// Gera um nome de arquivo seguro (ASCII simples) a partir de um título/canal.
pub fn sanitize_filename(raw: &str) -> String {
    let mut out = String::with_capacity(48);
    let mut last_dash = false;
    for c in raw.chars() {
        if out.len() >= 48 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('_');
            last_dash = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "gravacao".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_desligado_e_exige_aceite() {
        let p = RecordingPrefs::default();
        assert!(!p.enabled);
        assert!(!p.notice_accepted);
        assert_eq!(
            validate_recording_ready(&p, false, false),
            Err("aviso de gravação não aceito")
        );

        let sanitized = RecordingPrefs {
            enabled: true,
            notice_accepted: false,
            limit_mb: 50,
            storage_id: Some("  ".into()),
        }
        .sanitize();
        assert!(!sanitized.enabled, "sem aceite não pode ficar ligada");
        assert_eq!(sanitized.limit_mb, MIN_RECORDING_LIMIT_MB);
        assert_eq!(sanitized.storage_id, None);
    }

    #[test]
    fn perfil_infantil_e_pendente_bloqueados() {
        let ready = RecordingPrefs {
            enabled: true,
            notice_accepted: true,
            limit_mb: 2048,
            storage_id: None,
        };
        assert_eq!(
            validate_recording_ready(&ready, true, false),
            Err("perfil infantil não pode gravar")
        );
        assert_eq!(
            validate_recording_ready(&ready, false, true),
            Err("perfil pendente")
        );
        assert!(validate_recording_ready(&ready, false, false).is_ok());
    }

    #[test]
    fn respeita_limite_conexoes_e_nao_abre_paralela() {
        let now = 10_000;
        assert_eq!(
            check_connection_allowance(false, 0, Some(1), Some(1), Some(now - 60), now, false),
            Err("connection_limit_reached")
        );
        assert_eq!(
            check_connection_allowance(false, 0, Some(2), Some(0), Some(now - 60), now, true),
            Err("parallel_connection_forbidden")
        );
        assert_eq!(
            check_connection_allowance(true, 1, Some(2), Some(0), Some(now - 60), now, false),
            Err("recording_already_active")
        );
        // Reaproveitar a conexão do player quando max=1 e active=1 (a própria conexão do player) funciona.
        assert!(check_connection_allowance(true, 0, Some(1), Some(1), Some(now - 60), now, false).is_ok());
        // Logo após parar o player que usava a única conexão da fonte, libera 1 gravação; se havia outra ativa, bloqueia.
        assert!(check_connection_allowance_with_freed(false, 0, Some(1), Some(1), Some(now - 60), now, false, true).is_ok());
        assert_eq!(
            check_connection_allowance_with_freed(false, 0, Some(1), Some(2), Some(now - 60), now, false, true),
            Err("connection_limit_reached")
        );
        // Medição velha (> 5 min) não bloqueia indevidamente.
        assert!(check_connection_allowance(false, 0, Some(1), Some(1), Some(now - 600), now, false).is_ok());
    }

    #[test]
    fn recusa_conteudo_protegido_drm_ou_cifrado() {
        assert_eq!(detect_protected_manifest("#EXTM3U\n#EXTINF:4,\nseg.ts\n"), None);
        assert_eq!(detect_protected_manifest("#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:4,\nseg.ts\n"), None);
        assert_eq!(
            detect_protected_manifest("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://k.invalid/k\"\n"),
            Some("drm_protected")
        );
        assert_eq!(
            detect_protected_manifest("#EXTM3U\n#EXT-X-KEY:METHOD=\"SAMPLE-AES\",URI=\"skd://x\"\n"),
            Some("drm_protected")
        );
        assert_eq!(
            detect_protected_manifest("#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=AES-128\n"),
            Some("drm_protected")
        );
        assert_eq!(
            detect_protected_manifest("<MPD><Period><AdaptationSet><ContentProtection schemeIdUri=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"/></AdaptationSet></Period></MPD>"),
            Some("drm_protected")
        );
    }

    #[test]
    fn orcamento_de_espaco_e_parada_segura() {
        let mb = 1024 * 1024;
        let low = storage_budget(110 * mb, 0, 2048);
        assert!(!low.can_start);
        assert_eq!(low.reason, Some("insufficient_storage"));

        let capped = storage_budget(10_000 * mb, 2030 * mb, 2048);
        assert!(!capped.can_start);
        assert_eq!(capped.reason, Some("storage_limit_reached"));

        let ok = storage_budget(5000 * mb, 500 * mb, 2048);
        assert!(ok.can_start);
        assert_eq!(ok.max_write_bytes, (2048 - 500) * mb);

        assert!(should_stop_for_space(MIN_FREE_RESERVE_BYTES, 0, 0));
        assert!(should_stop_for_space(5000 * mb, 2048 * mb, 2048));
        assert!(!should_stop_for_space(5000 * mb, 1024 * mb, 2048));
    }
}
