// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Erros de rede e ligação com `iptv_core::diagnostics`.

use iptv_core::diagnostics::{classify, classify_message, Diagnosis, Fault, PlaybackError};
use iptv_core::netpolicy::NetPolicyError;
use thiserror::Error;

/// Erro da camada de rede. As mensagens nunca contêm URL completa (podem ter credenciais).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum NetError {
    /// Recusado pela política de rede (HTTP simples não autorizado / URL inválida).
    #[error("recusado pela política de rede: {0}")]
    Policy(#[from] NetPolicyError),
    /// Host fora das fontes cadastradas.
    #[error("host não cadastrado como fonte: {host}")]
    HostNotAllowed { host: String },
    #[error("resposta HTTP {0}")]
    Http(u16),
    #[error("tempo esgotado")]
    Timeout,
    #[error("falha de DNS")]
    Dns,
    #[error("falha TLS")]
    Tls,
    #[error("falha ao conectar")]
    Connect,
    /// O servidor (ou algo no caminho) encerrou a conexão no meio da resposta.
    #[error("conexão encerrada pelo servidor")]
    ConnectionClosed,
    #[error("redirecionamentos demais")]
    TooManyRedirects,
    #[error("resposta maior que o limite permitido")]
    TooLarge,
    /// O fluxo DESCOMPRIMIDO passou do teto do tipo de recurso (arquivo ou resposta grande demais).
    #[error("o conteúdo descomprimido passa do limite de {limit_mib} MiB (arquivo grande demais); nada foi aproveitado")]
    DecodedTooLarge { limit_mib: u64 },
    #[error("erro de E/S: {0}")]
    Io(String),
    #[error("resposta inválida: {0}")]
    Parse(String),
    #[error("não suportado: {0}")]
    Unsupported(String),
}

impl NetError {
    /// Rótulo estável (sem dados sensíveis) para diagnóstico em log.
    pub fn label(&self) -> &'static str {
        match self {
            NetError::Timeout => "tempo_esgotado",
            NetError::ConnectionClosed => "conexao_encerrada",
            NetError::Connect => "sem_conexao",
            NetError::Dns => "dns",
            NetError::Tls => "tls",
            NetError::Http(_) => "http",
            NetError::TooLarge | NetError::DecodedTooLarge { .. } => "grande_demais",
            NetError::TooManyRedirects => "redirecionamentos",
            NetError::Policy(_) | NetError::HostNotAllowed { .. } => "politica",
            NetError::Io(_) => "io",
            NetError::Parse(_) => "resposta_invalida",
            NetError::Unsupported(_) => "nao_suportado",
        }
    }

    /// Equivalente em `PlaybackError`, quando existe um.
    pub fn playback_error(&self) -> Option<PlaybackError> {
        match self {
            NetError::Policy(p) => Some(PlaybackError::from(p.clone())),
            NetError::Http(c) => Some(PlaybackError::HttpStatus(*c)),
            NetError::Timeout => Some(PlaybackError::Timeout),
            NetError::Dns => Some(PlaybackError::Dns),
            NetError::Tls => Some(PlaybackError::Tls),
            _ => None,
        }
    }

    /// Explicação pt-BR para o usuário (usa `diagnostics::classify` quando possível).
    pub fn diagnose(&self) -> Diagnosis {
        if let Some(p) = self.playback_error() {
            return classify(&p);
        }
        let (fault, message, hint, retryable) = match self {
            NetError::HostNotAllowed { host } => (
                Fault::AppOrDevice,
                format!("Acesso bloqueado ao servidor {host}: ele não está entre as suas fontes."),
                "Cadastre o servidor como fonte ou libere-o explicitamente nas configurações.",
                false,
            ),
            NetError::Connect => (
                Fault::Network,
                "Não foi possível conectar ao servidor.".to_string(),
                "Verifique a internet e se o endereço e a porta da fonte estão corretos.",
                true,
            ),
            NetError::ConnectionClosed => (
                Fault::Network,
                "O servidor encerrou a conexão antes de terminar a resposta.".to_string(),
                "Tente novamente em instantes; se persistir, confira a lista com o provedor.",
                true,
            ),
            NetError::TooManyRedirects => (
                Fault::Provider,
                "O servidor redirecionou a requisição vezes demais.".to_string(),
                "Confira o endereço da fonte ou avise o provedor.",
                false,
            ),
            NetError::TooLarge | NetError::DecodedTooLarge { .. } => (
                Fault::Provider,
                "A resposta do servidor é grande demais para ser processada.".to_string(),
                "Confira o endereço da lista ou avise o provedor.",
                false,
            ),
            NetError::Parse(_) => (
                Fault::Provider,
                "O servidor respondeu com dados em formato inesperado.".to_string(),
                "Confira se o endereço é de um painel Xtream/lista válida.",
                false,
            ),
            NetError::Unsupported(_) => (
                Fault::AppOrDevice,
                "Operação não suportada para este tipo de fonte.".to_string(),
                "Use uma fonte por URL.",
                false,
            ),
            _ => (
                Fault::Network,
                "Falha de comunicação com o servidor.".to_string(),
                "Verifique a internet e tente novamente.",
                true,
            ),
        };
        Diagnosis {
            fault,
            message,
            hint: hint.to_string(),
            retryable,
        }
    }
}

/// Mapeia um erro do `ureq` (sem vazar a URL).
pub(crate) fn map_ureq(e: ureq::Error) -> NetError {
    match e {
        ureq::Error::Timeout(_) => NetError::Timeout,
        ureq::Error::HostNotFound => NetError::Dns,
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => NetError::Tls,
        ureq::Error::ConnectionFailed => NetError::Connect,
        ureq::Error::TooManyRedirects => NetError::TooManyRedirects,
        ureq::Error::BodyExceedsLimit(_) => NetError::TooLarge,
        ureq::Error::StatusCode(c) => NetError::Http(c),
        ureq::Error::Io(io) => map_io(&io),
        other => from_text(&other.to_string()),
    }
}

/// Mapeia um erro de E/S ocorrido ao ler o corpo.
pub(crate) fn map_io(e: &std::io::Error) -> NetError {
    use std::io::ErrorKind::*;
    if let Some(too_large) = iptv_core::limits::decoded_too_large(e) {
        return NetError::DecodedTooLarge { limit_mib: too_large.limit / (1024 * 1024) };
    }
    match e.kind() {
        TimedOut | WouldBlock => NetError::Timeout,
        ConnectionReset | ConnectionAborted | BrokenPipe => NetError::ConnectionClosed,
        ConnectionRefused | NotConnected => NetError::Connect,
        _ => from_text(&e.to_string()),
    }
}

fn from_text(msg: &str) -> NetError {
    let lower = msg.to_ascii_lowercase();
    if ["connection closed", "closed before", "reset by peer", "peer disconnected", "broken pipe", "connection aborted"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        return NetError::ConnectionClosed;
    }
    match classify_message(msg) {
        Some(PlaybackError::Timeout) => NetError::Timeout,
        Some(PlaybackError::Dns) => NetError::Dns,
        Some(PlaybackError::Tls) => NetError::Tls,
        Some(PlaybackError::HttpStatus(c)) => NetError::Http(c),
        _ => NetError::Io(msg.to_string()),
    }
}
