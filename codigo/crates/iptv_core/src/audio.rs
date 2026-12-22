// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Preferência de áudio por perfil: normalização de volume ("modo noturno"), equalizador e amplificador.
//!
//! O núcleo só **guarda e valida** a escolha. As tabelas do processamento (compressor,
//! bandas do equalizador, limitador) ficam na interface web e são enviadas ao casco Android como
//! "plano" (`src/core/audio.ts`); aqui valem apenas os nomes dos valores e o limite do amplificador.
//! O JSON usa as mesmas chaves da web (`normalization`, `equalizer`, `gainDb`) e é sempre
//! **tolerante**: qualquer valor não reconhecido volta ao padrão em vez de falhar.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

/// Amplificação máxima (dB). O limitador final nunca deixa o som passar do teto.
pub const MAX_GAIN_DB: u8 = 12;

/// Máximo de entradas lidas de um mapa antigo (perfis por id); o resto é ignorado.
const MAX_LEGACY_ENTRIES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Normalization {
    #[default]
    Off,
    Light,
    Night,
}

impl Normalization {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "off" => Self::Off,
            "light" => Self::Light,
            "night" => Self::Night,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Night => "night",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EqPreset {
    #[default]
    Flat,
    Voice,
    Bass,
    Treble,
    Cinema,
}

impl EqPreset {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "flat" => Self::Flat,
            "voice" => Self::Voice,
            "bass" => Self::Bass,
            "treble" => Self::Treble,
            "cinema" => Self::Cinema,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Voice => "voice",
            Self::Bass => "bass",
            Self::Treble => "treble",
            Self::Cinema => "cinema",
        }
    }
}

/// Escolha de áudio de um perfil. O padrão (tudo desligado) é o "neutro": não é guardado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct AudioPrefs {
    pub normalization: Normalization,
    pub equalizer: EqPreset,
    /// Amplificação em dB, de 0 a [`MAX_GAIN_DB`].
    #[serde(rename = "gainDb")]
    pub gain_db: u8,
}

impl AudioPrefs {
    pub fn new(normalization: Normalization, equalizer: EqPreset, gain_db: u8) -> Self {
        Self { normalization, equalizer, gain_db: gain_db.min(MAX_GAIN_DB) }
    }

    /// Sem normalização, equalizador plano e sem amplificação (padrão; não é guardado).
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    /// Lê qualquer JSON (valor desconhecido, tipo errado, ganho fora da faixa) sem falhar.
    pub fn sanitize(v: &Value) -> Self {
        let field = |k: &str| v.get(k).and_then(Value::as_str);
        let gain = v.get("gainDb").and_then(Value::as_f64).filter(|g| g.is_finite()).unwrap_or(0.0);
        Self {
            normalization: field("normalization").and_then(Normalization::parse).unwrap_or_default(),
            equalizer: field("equalizer").and_then(EqPreset::parse).unwrap_or_default(),
            gain_db: gain.round().clamp(0.0, f64::from(MAX_GAIN_DB)) as u8,
        }
    }

    /// Texto JSON inválido (não é JSON) é erro; JSON de forma errada vira padrão.
    pub fn parse_json(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("áudio inválido: {e}"))?;
        Ok(Self::sanitize(&v))
    }

    pub fn to_value(&self) -> Value {
        json!({"normalization": self.normalization.as_str(), "equalizer": self.equalizer.as_str(), "gainDb": self.gain_db})
    }

    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }

    /// Mapa antigo da web (`Prefs.audioByProfile`: id do perfil -> valores): só as entradas de perfis
    /// que não são neutros, na ordem do arquivo. Qualquer outra forma de JSON não rende nada.
    pub fn legacy_map(v: &Value) -> Vec<(String, Self)> {
        let Some(map) = v.as_object() else { return Vec::new() };
        map.iter()
            .take(MAX_LEGACY_ENTRIES)
            .filter(|(_, value)| value.is_object())
            .map(|(id, value)| (id.clone(), Self::sanitize(value)))
            .filter(|(_, prefs)| !prefs.is_neutral())
            .collect()
    }
}

impl<'de> Deserialize<'de> for AudioPrefs {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::sanitize(&Value::deserialize(d)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_e_neutro() {
        assert!(AudioPrefs::default().is_neutral());
        assert!(!AudioPrefs::new(Normalization::Night, EqPreset::Flat, 0).is_neutral());
        assert!(!AudioPrefs::new(Normalization::Off, EqPreset::Bass, 0).is_neutral());
        assert!(!AudioPrefs::new(Normalization::Off, EqPreset::Flat, 2).is_neutral());
    }

    #[test]
    fn valor_invalido_volta_ao_padrao_e_ganho_fica_na_faixa() {
        let p = |v: Value| AudioPrefs::sanitize(&v);
        assert_eq!(p(json!(null)), AudioPrefs::default());
        assert_eq!(p(json!("x")), AudioPrefs::default());
        assert_eq!(p(json!({"normalization": "turbo", "equalizer": "rock", "gainDb": "alto"})), AudioPrefs::default());
        assert_eq!(p(json!({"normalization": "night", "equalizer": "cinema", "gainDb": 5})), AudioPrefs::new(Normalization::Night, EqPreset::Cinema, 5));
        assert_eq!(p(json!({"gainDb": 40})).gain_db, 12);
        assert_eq!(p(json!({"gainDb": -3})).gain_db, 0);
        assert_eq!(p(json!({"gainDb": 5.6})).gain_db, 6);
        assert_eq!(p(json!({"gainDb": 1e300})).gain_db, 12);
        assert_eq!(p(json!({"normalization": 3, "equalizer": ["flat"]})), AudioPrefs::default());
    }

    #[test]
    fn json_ida_e_volta_usa_as_chaves_da_web() {
        let a = AudioPrefs::new(Normalization::Light, EqPreset::Voice, 4);
        assert_eq!(a.to_json(), r#"{"equalizer":"voice","gainDb":4,"normalization":"light"}"#);
        assert_eq!(AudioPrefs::parse_json(&a.to_json()).unwrap(), a);
        assert_eq!(serde_json::to_value(a).unwrap(), a.to_value());
        assert_eq!(serde_json::from_value::<AudioPrefs>(a.to_value()).unwrap(), a);
        assert!(AudioPrefs::parse_json("{não é json").is_err());
        assert_eq!(AudioPrefs::parse_json("[]").unwrap(), AudioPrefs::default());
    }

    #[test]
    fn mapa_antigo_ignora_neutros_e_formas_erradas() {
        let v = json!({
            "1": {"normalization": "night", "equalizer": "voice", "gainDb": 4},
            "2": {"normalization": "off", "equalizer": "flat", "gainDb": 0},
            "3": "lixo",
            "4": {"gainDb": 99}
        });
        let list = AudioPrefs::legacy_map(&v);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0], ("1".to_string(), AudioPrefs::new(Normalization::Night, EqPreset::Voice, 4)));
        assert_eq!(list[1], ("4".to_string(), AudioPrefs::new(Normalization::Off, EqPreset::Flat, 12)));
        assert!(AudioPrefs::legacy_map(&json!([1, 2])).is_empty());
        assert!(AudioPrefs::legacy_map(&json!(null)).is_empty());
    }
}
