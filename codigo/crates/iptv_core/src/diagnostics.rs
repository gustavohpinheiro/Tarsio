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
        PlaybackError::HttpStatus(401 | 403) => d(
            Fault::Provider,
            "O provedor recusou o acesso (usuário ou senha inválidos, assinatura vencida ou limite de conexões).",
            "Confira os dados da fonte e a validade da assinatura com o seu provedor.",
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
            "O provedor limitou as requisições (muitas conexões simultâneas).",
            "Feche outras telas ou aparelhos usando a mesma conta e tente de novo.",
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
