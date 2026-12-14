//! Contratos entre o núcleo e o player da plataforma (Media3 / libmpv).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::Channel;

/// Pedido de reprodução: URL final e cabeçalhos HTTP por item (`#EXTVLCOPT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackRequest {
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

impl PlaybackRequest {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: BTreeMap::new(),
        }
    }

    /// Pedido para um canal ao vivo, levando `User-Agent` e `Referer` configurados.
    pub fn for_channel(channel: &Channel) -> Self {
        Self::for_url(&channel.url, &channel.options)
    }

    /// Pedido para uma URL arbitrária (p.ex. catch-up) com as opções do canal.
    pub fn for_url(url: &str, options: &crate::model::StreamOptions) -> Self {
        let mut req = Self::new(url);
        if let Some(ua) = &options.user_agent {
            req.headers.insert("User-Agent".to_string(), ua.clone());
        }
        if let Some(r) = &options.referrer {
            req.headers.insert("Referer".to_string(), r.clone());
        }
        req
    }
}

/// Teto do buffer inicial (ms), conforme referência interna05 §5.5.
pub const MAX_BUFFER_MS: u32 = 50_000;

/// Preferências de reprodução persistidas pelo usuário.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackPrefs {
    pub buffer_ms: u32,
    pub audio_passthrough: bool,
    /// Usar decodificador de áudio por software (AC-3/E-AC-3/DTS...).
    pub sw_audio_decoder: bool,
    pub preferred_audio_langs: Vec<String>,
    pub preferred_sub_langs: Vec<String>,
}

impl Default for PlaybackPrefs {
    fn default() -> Self {
        Self {
            buffer_ms: 2_500,
            audio_passthrough: false,
            sw_audio_decoder: false,
            preferred_audio_langs: Vec::new(),
            preferred_sub_langs: Vec::new(),
        }
    }
}

impl PlaybackPrefs {
    /// Buffer efetivo, limitado a [`MAX_BUFFER_MS`].
    pub fn effective_buffer_ms(&self) -> u32 {
        self.buffer_ms.min(MAX_BUFFER_MS)
    }
}

/// Tempo máximo de espera do buffer para os perfis disponíveis na interface.
pub fn buffer_timeout_seconds(buffer_ms: u32) -> u32 {
    if buffer_ms <= 1000 {
        12
    } else if buffer_ms <= 2500 {
        20
    } else {
        40
    }
}

/// Incremento do avanço acelerado em milissegundos, a cada três repetições.
pub fn seek_step_ms(repetitions: u32) -> u32 {
    [10_000, 30_000, 60_000, 120_000, 300_000][(repetitions / 3).min(4) as usize]
}

#[cfg(test)]
mod seek_tests {
    #[test]
    fn degraus_do_avanco() {
        assert_eq!([0, 2, 3, 5, 6, 9, 12, 30, u32::MAX].map(super::seek_step_ms),
                   [10_000, 10_000, 30_000, 30_000, 60_000, 120_000, 300_000, 300_000, 300_000]);
    }
}

#[cfg(test)]
mod buffer_preset_tests {
    use super::*;
    #[test]
    fn perfis_de_buffer() {
        assert_eq!(
            [1000, 2500, 10000].map(buffer_timeout_seconds),
            [12, 20, 40]
        );
        assert_eq!(PlaybackPrefs::default().buffer_ms, 2500);
    }
}
