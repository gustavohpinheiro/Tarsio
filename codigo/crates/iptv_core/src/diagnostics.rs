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

/// Chave estável para localização na interface; não expõe endereço nem credenciais.
pub fn diagnostic_key(e: &DiagnosticEvidence) -> &'static str {
    let message = e.message.to_ascii_lowercase();
    if e.offline {
        return "offline";
    }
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
    let http = e.http_status.or_else(|| {
        let text = message
            .strip_prefix("http ")
            .or_else(|| message.strip_prefix("http:"))?;
        text.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    });
    match http {
        Some(401) => "auth",
        Some(403) => "forbidden",
        Some(404 | 410) => "removed",
        Some(429) => "rate_limited",
        Some(500..=599) => "provider_down",
        _ if message.contains("network")
            || message.contains("failed to fetch")
            || message.contains("connection_failed")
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
        ] {
            assert_eq!(diagnostic_key(&input), expected);
        }
    }
}
