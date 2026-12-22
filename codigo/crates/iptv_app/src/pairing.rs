// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Pareamento local de configuração: só o estado e a validação.
//! A página/servidor local efêmero pertence à plataforma; ela entrega aqui o token digitado
//! e o JSON recebido.

use iptv_core::config_export::{import_json, ConfigError, ConfigExport};

/// Dígitos do token.
pub const TOKEN_LEN: usize = 6;
/// Validade do token (5 minutos), em ms.
pub const TOKEN_TTL_MS: i64 = 5 * 60 * 1_000;
/// Tentativas erradas toleradas antes do bloqueio.
pub const MAX_FAILED_ATTEMPTS: u8 = 5;
/// Tamanho máximo aceito do JSON de configuração.
pub const MAX_PAYLOAD_BYTES: usize = 1 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum PairingError {
    InvalidFormat,
    Expired,
    Mismatch,
    /// Excedeu [`MAX_FAILED_ATTEMPTS`]; é preciso gerar outro token.
    Locked,
    PayloadTooLarge,
    Payload(ConfigError),
}

/// Converte entropia (fornecida pela plataforma) em token de 6 dígitos (com zeros à esquerda).
pub fn token_from_entropy(entropy: u64) -> String {
    format!("{:0width$}", entropy % 1_000_000, width = TOKEN_LEN)
}

/// O texto tem exatamente 6 dígitos ASCII?
pub fn is_well_formed(token: &str) -> bool {
    token.len() == TOKEN_LEN && token.bytes().all(|b| b.is_ascii_digit())
}

/// Comparação sem saída antecipada (evita vazar a posição do primeiro erro).
fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// Sessão de pareamento ativa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    token: String,
    expires_at_ms: i64,
    failed_attempts: u8,
}

impl Pairing {
    /// Cria a sessão a partir de um token de 6 dígitos, válida por [`TOKEN_TTL_MS`].
    pub fn new(token: String, now_ms: i64) -> Result<Self, PairingError> {
        if !is_well_formed(&token) {
            return Err(PairingError::InvalidFormat);
        }
        Ok(Self {
            token,
            expires_at_ms: now_ms + TOKEN_TTL_MS,
            failed_attempts: 0,
        })
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn expires_at_ms(&self) -> i64 {
        self.expires_at_ms
    }

    pub fn is_expired(&self, now_ms: i64) -> bool {
        now_ms >= self.expires_at_ms
    }

    /// Valida o token apresentado. Erros de token incrementam o contador de falhas.
    pub fn verify(&mut self, candidate: &str, now_ms: i64) -> Result<(), PairingError> {
        if self.failed_attempts >= MAX_FAILED_ATTEMPTS {
            return Err(PairingError::Locked);
        }
        if self.is_expired(now_ms) {
            return Err(PairingError::Expired);
        }
        if !is_well_formed(candidate) || !ct_eq(&self.token, candidate) {
            self.failed_attempts += 1;
            return Err(if self.failed_attempts >= MAX_FAILED_ATTEMPTS {
                PairingError::Locked
            } else if is_well_formed(candidate) {
                PairingError::Mismatch
            } else {
                PairingError::InvalidFormat
            });
        }
        Ok(())
    }
}

/// Valida o JSON de configuração recebido (versão, estrutura, tamanho).
pub fn parse_payload(json: &str) -> Result<ConfigExport, PairingError> {
    if json.len() > MAX_PAYLOAD_BYTES {
        return Err(PairingError::PayloadTooLarge);
    }
    import_json(json).map_err(PairingError::Payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_token_pareamento() {
        // formato
        assert_eq!(token_from_entropy(42), "000042");
        assert_eq!(token_from_entropy(1_234_567), "234567");
        assert!(is_well_formed("012345"));
        assert!(
            !is_well_formed("12345") && !is_well_formed("12345a") && !is_well_formed("1234567")
        );
        assert_eq!(
            Pairing::new("abc".into(), 0),
            Err(PairingError::InvalidFormat)
        );

        // validade e expiração
        let mut p = Pairing::new("123456".into(), 1_000).unwrap();
        assert_eq!(p.expires_at_ms(), 1_000 + TOKEN_TTL_MS);
        assert_eq!(p.verify("123456", 2_000), Ok(()));
        assert_eq!(
            p.verify("123456", 1_000 + TOKEN_TTL_MS),
            Err(PairingError::Expired)
        );

        // token errado e bloqueio após 5 falhas (mesmo o token certo é recusado depois)
        let mut p = Pairing::new("123456".into(), 0).unwrap();
        for _ in 0..4 {
            assert_eq!(p.verify("654321", 1), Err(PairingError::Mismatch));
        }
        assert_eq!(p.verify("654321", 1), Err(PairingError::Locked));
        assert_eq!(p.verify("123456", 1), Err(PairingError::Locked));
    }

    #[test]
    fn payload_json_validado() {
        let ok = r#"{"version":1,"sources":[],"preferences":{}}"#;
        assert!(parse_payload(ok).is_ok());
        assert!(matches!(
            parse_payload("{"),
            Err(PairingError::Payload(ConfigError::InvalidJson(_)))
        ));
        assert_eq!(
            parse_payload(r#"{"version":99,"sources":[],"preferences":{}}"#),
            Err(PairingError::Payload(ConfigError::FutureVersion {
                found: 99,
                supported: 1
            }))
        );
        let big = " ".repeat(MAX_PAYLOAD_BYTES + 1);
        assert_eq!(parse_payload(&big), Err(PairingError::PayloadTooLarge));
    }
}
