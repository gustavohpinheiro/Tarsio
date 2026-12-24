// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Diagnóstico de falhas: transforma erros técnicos em mensagens pt-BR orientadas ao usuário,
//! distinguindo "problema do provedor" de "problema do app/aparelho".

use crate::netpolicy::NetPolicyError;

/// Erro técnico observado pela camada de rede ou de reprodução.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackError {
    HttpStatus(u16),
    Timeout,
    Dns,
    Tls,
    /// HTTP sem criptografia bloqueado pela política (host informado).
    CleartextBlocked(String),
    /// Codec que o aparelho não decodifica (ex.: `ac3`, `hevc`).
    UnsupportedCodec(String),
    EmptyPlaylist,
}

impl From<NetPolicyError> for PlaybackError {
    fn from(e: NetPolicyError) -> Self {
        match e {
            NetPolicyError::CleartextBlocked { host } => PlaybackError::CleartextBlocked(host),
            NetPolicyError::InvalidUrl(_) => PlaybackError::EmptyPlaylist,
        }
    }
}

/// De quem é, provavelmente, a responsabilidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Servidor/lista do provedor (conta, canal fora do ar, lista vazia).
    Provider,
    /// Este aplicativo ou o aparelho (codec, certificados, política de segurança).
    AppOrDevice,
    /// Conexão de internet do usuário.
    Network,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub fault: Fault,
    /// Mensagem curta em português, voltada ao usuário final.
    pub message: String,
    /// Sugestão do que fazer em seguida.
    pub hint: String,
    /// Vale tentar de novo automaticamente (política de [`crate::retry`])?
    pub retryable: bool,
}

fn d(fault: Fault, message: &str, hint: &str, retryable: bool) -> Diagnosis {
    Diagnosis {
        fault,
        message: message.to_string(),
        hint: hint.to_string(),
        retryable,
    }
}

/// Classifica um erro e produz a explicação para o usuário.
pub fn classify(err: &PlaybackError) -> Diagnosis {
    match err {
        PlaybackError::HttpStatus(401) => d(
            Fault::Provider,
            "O provedor recusou o acesso (usuário ou senha inválidos, assinatura vencida ou limite de conexões).",
            "Confira os dados da fonte e a validade da assinatura com o seu provedor.",
            false,
        ),
        PlaybackError::HttpStatus(403) => d(
            Fault::Provider,
            "Acesso negado pelo servidor: pode ser bloqueio da conta, da região ou do IP.",
            "Fale com o provedor para verificar o acesso.",
            false,
        ),
        PlaybackError::HttpStatus(404 | 410) => d(
            Fault::Provider,
            "O canal ou o conteúdo não existe mais no servidor do provedor.",
            "Atualize a lista; se persistir, avise o provedor.",
            false,
        ),
        PlaybackError::HttpStatus(429) => d(
            Fault::Provider,
            "O servidor do provedor limitou as requisições.",
            "Aguarde e tente novamente; se persistir, fale com o provedor.",
            true,
        ),
        PlaybackError::HttpStatus(c) if (500..=599).contains(c) => d(
            Fault::Provider,
            "O servidor do provedor está com problema no momento.",
            "Aguarde alguns minutos; o app tentará novamente.",
            true,
        ),
        PlaybackError::HttpStatus(c) => d(
            Fault::Provider,
            &format!("O servidor respondeu com um erro inesperado (código {c})."),
            "Tente novamente mais tarde ou consulte o provedor.",
            false,
        ),
        PlaybackError::Timeout => d(
            Fault::Network,
            "O servidor demorou demais para responder.",
            "Verifique a sua internet; se outros serviços funcionam, o provedor pode estar lento.",
            true,
        ),
        PlaybackError::Dns => d(
            Fault::Network,
            "Não foi possível encontrar o endereço do servidor.",
            "Verifique a internet e se o endereço da fonte está correto.",
            true,
        ),
        PlaybackError::Tls => d(
            Fault::AppOrDevice,
            "Falha na conexão segura (certificado inválido ou data/hora do aparelho incorretas).",
            "Ajuste a data e a hora do aparelho; se persistir, o servidor pode ter um certificado inválido.",
            false,
        ),
        PlaybackError::CleartextBlocked(host) => d(
            Fault::AppOrDevice,
            &format!(
                "Conexão sem criptografia bloqueada para {host}: o app só permite HTTP simples para servidores das suas fontes."
            ),
            "Use o endereço https da fonte ou cadastre o servidor como fonte.",
            false,
        ),
        PlaybackError::UnsupportedCodec(codec) => d(
            Fault::AppOrDevice,
            &format!("Este aparelho não consegue decodificar o formato de mídia ({codec})."),
            "Ative o decodificador de áudio por software ou desligue o passthrough de áudio nas configurações.",
            false,
        ),
        PlaybackError::EmptyPlaylist => d(
            Fault::Provider,
            "A lista foi baixada, mas não contém nenhum canal.",
            "Confira o endereço da lista e se a assinatura está ativa.",
            false,
        ),
    }
}

/// Heurística sobre texto de erro de bibliotecas (ExoPlayer, libmpv, clientes HTTP).
pub fn classify_message(msg: &str) -> Option<PlaybackError> {
    let m = msg.to_lowercase();
    if m.contains("cleartext") {
        return Some(PlaybackError::CleartextBlocked(String::new()));
    }
    if m.contains("timed out") || m.contains("timeout") {
        return Some(PlaybackError::Timeout);
    }
    if m.contains("unknownhost")
        || m.contains("failed to lookup")
        || m.contains("name resolution")
        || m.contains("dns")
    {
        return Some(PlaybackError::Dns);
    }
    if m.contains("certificate") || m.contains("ssl") || m.contains("tls") {
        return Some(PlaybackError::Tls);
    }
    if m.contains("decoder")
        && (m.contains("init") || m.contains("unsupported") || m.contains("failed"))
    {
        return Some(PlaybackError::UnsupportedCodec("desconhecido".to_string()));
    }
    for code in [401u16, 403, 404, 410, 429, 500, 502, 503, 504] {
        if m.contains(&code.to_string()) {
            return Some(PlaybackError::HttpStatus(code));
        }
    }
    None
}

/// Evidências já observadas pela plataforma; nenhum teste de rede é feito aqui.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct DiagnosticEvidence {
    pub offline: bool,
    pub has_played: bool,
    pub message: String,
    pub http_status: Option<u16>,
    pub account_status: Option<String>,
    pub expires_at: Option<i64>,
    pub now: Option<i64>,
    pub active_connections: Option<u32>,
    pub max_connections: Option<u32>,
}

fn parse_http_status(message: &str) -> Option<u16> {
    for prefix in ["http ", "http:", "status ", "status:", "code ", "code:"] {
        let mut rest = message;
        while let Some(pos) = rest.find(prefix) {
            let after = rest[pos + prefix.len()..].trim_start();
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() == 3 {
                if let Ok(code) = digits.parse::<u16>() {
                    if (100..=599).contains(&code) {
                        return Some(code);
                    }
                }
            }
            rest = &rest[pos + prefix.len()..];
        }
    }
    None
}

/// Indica se o limite de conexões conhecido explica uma falha antes do início da reprodução.
pub fn connection_limit_explains(
    diagnosis: &str,
    max: u32,
    active: u32,
    checked_at: i64,
    now: i64,
    has_played: bool,
) -> bool {
    !has_played
        && max > 0
        && active >= max
        && crate::retry::fresh_connection_info(checked_at as f64, now as f64)
        && matches!(diagnosis, "auth" | "forbidden" | "network" | "timeout")
}

/// Chave estável para localização na interface; não expõe endereço nem credenciais.
pub fn diagnostic_key(e: &DiagnosticEvidence) -> &'static str {
    let key = evidence_key(e);
    // "sem conexão" informado pelo aparelho é só uma dica (em algumas TVs o valor fica preso): não
    // encobre uma causa que o próprio erro já mostra
    if e.offline && matches!(key, "unknown" | "network" | "timeout" | "dns") {
        return "offline";
    }
    key
}

fn evidence_key(e: &DiagnosticEvidence) -> &'static str {
    let message = e.message.to_ascii_lowercase();
    if let Some(status) = &e.account_status {
        let status = status.to_ascii_lowercase();
        if status == "expired" {
            return "account_expired";
        }
        if status == "disabled" || status == "banned" || status == "blocked" {
            return "account_disabled";
        }
    }
    if e.expires_at
        .zip(e.now)
        .is_some_and(|(expires, now)| expires > 0 && expires <= now)
    {
        return "account_expired";
    }
    if message.contains("account_expired") {
        return "account_expired";
    }
    if message.contains("account_disabled") {
        return "account_disabled";
    }
    if message.contains("account_auth") {
        return "auth";
    }
    if message.contains("source_empty")
        || message.contains("source_invalid")
        || message.contains("source_truncated")
    {
        return "playlist_invalid";
    }
    if message.contains("dns")
        || message.contains("enotfound")
        || message.contains("eai_again")
        || message.contains("unknownhost")
        || message.contains("name_not_resolved")
    {
        return "dns";
    }
    if e.has_played
        && (message.contains("erro de mídia 4") || message.contains("media_err_src_not_supported"))
    {
        return "network";
    }
    if message.contains("not_supported")
        || message.contains("nosupport")
        || message.contains("unsupported")
        || message.contains("decoding_format")
        || message.contains("decoder_init")
        || message.contains("parsing_container")
        || message.contains("codec")
        || message.contains("erro de mídia 4")
        || message.contains("media_err_src_not_supported")
        || message.contains("player_error_not_supported")
    {
        return "unsupported";
    }
    if message.contains("timeout")
        || message.contains("timed out")
        || message.contains("tempo esgotado")
    {
        return "timeout";
    }
    let http = e.http_status.or_else(|| parse_http_status(&message));
    match http {
        Some(401) => "auth",
        Some(403) => "forbidden",
        Some(404 | 410) => "removed",
        Some(429) => "rate_limited",
        // usados por alguns painéis quando a conta está no limite de conexões
        Some(456 | 458) => "connection_limit",
        Some(500..=599) => "provider_down",
        _ if message.contains("file_not_found") => "removed",
        _ if message.contains("network")
            || message.contains("failed to fetch")
            || message.contains("connection_failed")
            || message.contains("connection_closed")
            || message.contains("err_connection")
            || message.contains("behind_live_window")
            || message.contains("bad_http_status")
            || message.contains("erro de rede") =>
        {
            "network"
        }
        _ => "unknown",
    }
}

#[cfg(test)]
mod human_diagnostic_tests {
    use super::*;
    #[test]
    fn conexoes_sao_aviso_e_erro_ambiguo_apos_reproducao_e_rede() {
        let e = DiagnosticEvidence {
            active_connections: Some(1),
            max_connections: Some(1),
            http_status: Some(503),
            ..Default::default()
        };
        assert_eq!(diagnostic_key(&e), "provider_down");
        let e = DiagnosticEvidence {
            has_played: true,
            message: "erro de mídia 4".into(),
            ..Default::default()
        };
        assert_eq!(diagnostic_key(&e), "network");
        let e = DiagnosticEvidence {
            message: "erro de mídia 4".into(),
            ..Default::default()
        };
        assert_eq!(diagnostic_key(&e), "unsupported");
        let e = DiagnosticEvidence {
            http_status: Some(401),
            ..Default::default()
        };
        assert_eq!(diagnostic_key(&e), "auth");
        let e = DiagnosticEvidence {
            http_status: Some(403),
            ..Default::default()
        };
        assert_eq!(diagnostic_key(&e), "forbidden");
    }
    #[test]
    fn sem_conexao_nao_encobre_a_causa_do_erro() {
        let offline = |message: &str| {
            diagnostic_key(&DiagnosticEvidence { offline: true, message: message.into(), ..Default::default() })
        };
        assert_eq!(offline("HTTP 404"), "removed");
        assert_eq!(offline("HTTP 403"), "forbidden");
        assert_eq!(offline("PLAYER_ERROR_NOT_SUPPORTED_FILE"), "unsupported");
        assert_eq!(offline("PLAYER_ERROR_CONNECTION_FAILED"), "offline");
        assert_eq!(offline("getaddrinfo ENOTFOUND"), "offline");
    }
    #[test]
    fn classifica_evidencias_sem_inventar_causa() {
        for (input, expected) in [
            (
                DiagnosticEvidence {
                    offline: true,
                    ..Default::default()
                },
                "offline",
            ),
            (
                DiagnosticEvidence {
                    message: "getaddrinfo ENOTFOUND".into(),
                    ..Default::default()
                },
                "dns",
            ),
            (
                DiagnosticEvidence {
                    message: "timeout".into(),
                    ..Default::default()
                },
                "timeout",
            ),
            (
                DiagnosticEvidence {
                    http_status: Some(403),
                    ..Default::default()
                },
                "forbidden",
            ),
            (
                DiagnosticEvidence {
                    http_status: Some(410),
                    ..Default::default()
                },
                "removed",
            ),
            (
                DiagnosticEvidence {
                    http_status: Some(503),
                    ..Default::default()
                },
                "provider_down",
            ),
            (
                DiagnosticEvidence {
                    account_status: Some("Disabled".into()),
                    ..Default::default()
                },
                "account_disabled",
            ),
            (
                DiagnosticEvidence {
                    expires_at: Some(100),
                    now: Some(101),
                    ..Default::default()
                },
                "account_expired",
            ),
            (
                DiagnosticEvidence {
                    active_connections: Some(2),
                    max_connections: Some(2),
                    ..Default::default()
                },
                "unknown",
            ),
            (
                DiagnosticEvidence {
                    message: "PLAYER_ERROR_NOT_SUPPORTED_FORMAT".into(),
                    ..Default::default()
                },
                "unsupported",
            ),
            (
                DiagnosticEvidence {
                    message: "source_empty".into(),
                    ..Default::default()
                },
                "playlist_invalid",
            ),
            (
                DiagnosticEvidence {
                    message: "ERROR_CODE_DECODING_FORMAT_UNSUPPORTED".into(),
                    ..Default::default()
                },
                "unsupported",
            ),
            (
                DiagnosticEvidence {
                    message: "ERROR_CODE_IO_BAD_HTTP_STATUS HTTP 403".into(),
                    ..Default::default()
                },
                "forbidden",
            ),
            (
                DiagnosticEvidence {
                    message: "ERROR_CODE_IO_FILE_NOT_FOUND".into(),
                    ..Default::default()
                },
                "removed",
            ),
            (
                DiagnosticEvidence {
                    message: "net::ERR_NAME_NOT_RESOLVED".into(),
                    ..Default::default()
                },
                "dns",
            ),
            (
                DiagnosticEvidence {
                    message: "PLAYER_ERROR_INVALID_OPERATION".into(),
                    ..Default::default()
                },
                "unknown",
            ),
        ] {
            assert_eq!(diagnostic_key(&input), expected);
        }
        assert!(connection_limit_explains("auth", 1, 1, 100, 200, false));
        assert!(connection_limit_explains("network", 2, 2, 100, 200, false));
        assert!(!connection_limit_explains("auth", 1, 1, 100, 200, true));
        assert!(!connection_limit_explains("unknown", 1, 1, 100, 200, false));
        assert!(!connection_limit_explains("dns", 1, 1, 100, 200, false));
        assert!(!connection_limit_explains("unsupported", 1, 1, 100, 200, false));
        assert!(!connection_limit_explains("auth", 1, 1, 100, 500, false));
        assert!(!connection_limit_explains("auth", 2, 1, 100, 200, false));
    }
}

#[cfg(test)]
mod connection_limit_tests {
    use super::*;
    #[test]
    fn codigos_de_painel_sao_recusa_por_limite() {
        for message in ["HTTP 456", "ERROR_CODE_IO_BAD_HTTP_STATUS HTTP 458"] {
            let evidence = DiagnosticEvidence { message: message.into(), has_played: true, ..Default::default() };
            let cause = diagnostic_key(&evidence);
            assert_eq!(cause, "connection_limit");
            assert_eq!(crate::retry::playback_error_class("http_client", cause), "refused");
        }
    }
}
