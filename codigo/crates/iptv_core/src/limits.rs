// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Tetos para o fluxo DESCOMPRIMIDO de recursos baixados (defesa contra bomba de descompressão).
//!
//! O teto de corpo da rede vale para os bytes comprimidos que chegam; um `.gz` de poucos MB pode virar GB. Cada
//! tipo de recurso tem o seu teto sobre o que sai do descompressor (gzip/deflate do `Content-Encoding` e `.gz`
//! do guia). Estourar é ERRO claro (`DecodedTooLarge`), nunca truncamento silencioso.

use std::fmt;
use std::io::{self, Read};

/// Guia XMLTV descomprimido: 1 GiB (guias reais de vários dias passam de 200 MB, com folga).
pub const MAX_DECODED_XMLTV: u64 = 1024 * 1024 * 1024;
/// Lista M3U descomprimida: 512 MiB (uma lista de 300 mil títulos tem ~100 MB).
pub const MAX_DECODED_M3U: u64 = 512 * 1024 * 1024;
/// JSON de catálogo Xtream descomprimido: 384 MiB (listas muito grandes sem cortar em falsos positivos).
pub const MAX_DECODED_JSON: u64 = 384 * 1024 * 1024;

/// Programas de um guia guardados em memória antes de gravar (cerca de 500 MB no pior caso).
pub const MAX_EPG_PROGRAMMES: usize = 1_000_000;

/// Tipo de recurso baixado (decide o teto descomprimido).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Xmltv,
    M3u,
    Json,
}

impl ResourceKind {
    /// Nome usado na mensagem de erro.
    pub fn label(self) -> &'static str {
        match self {
            ResourceKind::Xmltv => "guia XMLTV",
            ResourceKind::M3u => "lista M3U",
            ResourceKind::Json => "JSON do catálogo",
        }
    }
}

/// Tetos descomprimidos por tipo de recurso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedLimits {
    pub xmltv: u64,
    pub m3u: u64,
    pub json: u64,
    /// Programas do guia dentro da janela guardada.
    pub programmes: usize,
}

impl Default for DecodedLimits {
    fn default() -> Self {
        Self { xmltv: MAX_DECODED_XMLTV, m3u: MAX_DECODED_M3U, json: MAX_DECODED_JSON, programmes: MAX_EPG_PROGRAMMES }
    }
}

impl DecodedLimits {
    pub fn for_kind(&self, kind: ResourceKind) -> u64 {
        match kind {
            ResourceKind::Xmltv => self.xmltv,
            ResourceKind::M3u => self.m3u,
            ResourceKind::Json => self.json,
        }
    }
}

/// O fluxo descomprimido passou do teto. Vai dentro de um `io::Error` (`InvalidData`) e é reconhecido por
/// [`decoded_too_large`], para a camada de cima trocar por um erro próprio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedTooLarge {
    pub limit: u64,
}

impl fmt::Display for DecodedTooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "o conteúdo descomprimido passa do limite de {} MiB (arquivo grande demais); nada foi aproveitado",
            self.limit / (1024 * 1024)
        )
    }
}

impl std::error::Error for DecodedTooLarge {}

impl DecodedTooLarge {
    pub fn into_io(self) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, self)
    }
}

/// Se o erro de E/S é o estouro do teto descomprimido, devolve o teto.
pub fn decoded_too_large(error: &io::Error) -> Option<DecodedTooLarge> {
    error.get_ref().and_then(|inner| inner.downcast_ref::<DecodedTooLarge>()).copied()
}

/// Leitor que falha com [`DecodedTooLarge`] ao passar de `limit` bytes (sem truncar em silêncio: um corpo com
/// exatamente `limit` bytes passa; um byte a mais é erro).
pub struct LimitReader<R> {
    inner: R,
    limit: u64,
    read: u64,
}

impl<R> LimitReader<R> {
    pub fn new(inner: R, limit: u64) -> Self {
        Self { inner, limit, read: 0 }
    }
}

impl<R: Read> Read for LimitReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Pede no máximo `limit - read + 1`: se vier o byte extra, o corpo passou do teto.
        let room = self.limit.saturating_sub(self.read).saturating_add(1);
        let take = usize::try_from(room).unwrap_or(usize::MAX).min(buf.len());
        let n = self.inner.read(&mut buf[..take])?;
        self.read = self.read.saturating_add(n as u64);
        if self.read > self.limit {
            return Err(DecodedTooLarge { limit: self.limit }.into_io());
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exatamente_no_teto_passa_e_um_byte_a_mais_e_erro() {
        let mut out = Vec::new();
        LimitReader::new(&[7u8; 100][..], 100).read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), 100);
        let error = LimitReader::new(&[7u8; 101][..], 100).read_to_end(&mut Vec::new()).unwrap_err();
        assert_eq!(decoded_too_large(&error), Some(DecodedTooLarge { limit: 100 }));
        assert!(error.to_string().contains("arquivo grande demais"));
    }

    #[test]
    fn limites_por_tipo() {
        let limits = DecodedLimits::default();
        assert_eq!(limits.for_kind(ResourceKind::Xmltv), MAX_DECODED_XMLTV);
        assert_eq!(limits.for_kind(ResourceKind::M3u), MAX_DECODED_M3U);
        assert_eq!(limits.for_kind(ResourceKind::Json), MAX_DECODED_JSON);
    }
}
