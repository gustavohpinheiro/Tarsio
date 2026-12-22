// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Configurações do app, incluindo o modo leve.

use iptv_core::config_export::Preferences;
use iptv_core::playback::PlaybackPrefs;
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::keys::KeyMap;

/// Tamanho de página no modo normal.
pub const PAGE_SIZE_NORMAL: usize = 50;
/// Tamanho de página no modo leve.
pub const PAGE_SIZE_LIGHT: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: Lang,
    /// Modo leve: sem logos, sem prévia, páginas menores e sem animações.
    pub light_mode: bool,
    pub show_logos: bool,
    pub show_preview: bool,
    pub page_size: usize,
    pub light_page_size: usize,
    pub epg_shift_hours: f64,
    pub playback: PlaybackPrefs,
    pub allowed_cleartext_hosts: Vec<String>,
    pub keys: KeyMap,
    pub onboarding_completed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Lang::default(),
            light_mode: false,
            show_logos: true,
            show_preview: true,
            page_size: PAGE_SIZE_NORMAL,
            light_page_size: PAGE_SIZE_LIGHT,
            epg_shift_hours: 0.0,
            playback: PlaybackPrefs::default(),
            allowed_cleartext_hosts: Vec::new(),
            keys: KeyMap::default(),
            onboarding_completed: false,
        }
    }
}

impl Settings {
    /// Tamanho de página efetivo (nunca zero).
    pub fn effective_page_size(&self) -> usize {
        if self.light_mode {
            self.light_page_size
        } else {
            self.page_size
        }
        .max(1)
    }

    pub fn logos_enabled(&self) -> bool {
        self.show_logos && !self.light_mode
    }

    pub fn preview_enabled(&self) -> bool {
        self.show_preview && !self.light_mode
    }

    pub fn animations_enabled(&self) -> bool {
        !self.light_mode
    }

    /// Parte exportável (sem teclas nem estado do assistente).
    pub fn to_preferences(&self) -> Preferences {
        Preferences {
            ui_language: Some(self.language.tag().to_string()),
            epg_shift_hours: Some(self.epg_shift_hours),
            playback: Some(self.playback.clone()),
            allowed_cleartext_hosts: Some(self.allowed_cleartext_hosts.clone()),
        }
    }

    /// Aplica preferências importadas; campo ausente (ou idioma desconhecido) mantém o atual.
    pub fn apply_preferences(&mut self, p: &Preferences) {
        if let Some(l) = p.ui_language.as_deref().and_then(Lang::parse) {
            self.language = l;
        }
        if let Some(hours) = p.epg_shift_hours {
            self.epg_shift_hours = hours;
        }
        if let Some(playback) = &p.playback {
            self.playback = playback.clone();
        }
        if let Some(hosts) = &p.allowed_cleartext_hosts {
            self.allowed_cleartext_hosts = hosts.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_modo_leve_reduz_pagina() {
        let mut s = Settings::default();
        assert_eq!(s.effective_page_size(), 50);
        assert!(s.logos_enabled() && s.preview_enabled() && s.animations_enabled());
        s.light_mode = true;
        assert_eq!(s.effective_page_size(), 20);
        assert!(!s.logos_enabled() && !s.preview_enabled() && !s.animations_enabled());
        s.light_page_size = 0;
        assert_eq!(s.effective_page_size(), 1);
    }

    #[test]
    fn preferencias_ida_e_volta() {
        let mut s = Settings {
            language: Lang::Es,
            epg_shift_hours: 1.5,
            ..Settings::default()
        };
        let p = s.to_preferences();
        assert_eq!(p.ui_language.as_deref(), Some("es"));
        let mut other = Settings::default();
        other.apply_preferences(&p);
        assert_eq!(other.language, Lang::Es);
        assert_eq!(other.epg_shift_hours, 1.5);
        // campos ausentes mantêm o que o aparelho já tem
        other.allowed_cleartext_hosts = vec!["exemplo.invalid".into()];
        other.playback.sw_audio_decoder = true;
        other.apply_preferences(&Preferences::default());
        assert_eq!(other.language, Lang::Es);
        assert_eq!(other.epg_shift_hours, 1.5);
        assert!(other.playback.sw_audio_decoder);
        assert_eq!(other.allowed_cleartext_hosts, ["exemplo.invalid"]);
        s.language = Lang::En;
        let mut p2 = p;
        p2.ui_language = Some("xx".into());
        s.apply_preferences(&p2);
        assert_eq!(s.language, Lang::En);
    }
}
