// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! The few texts of the native shell (dialogs and the macOS menu), in the three languages of the app.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
    Es,
}

impl Lang {
    pub fn from_tag(tag: &str) -> Lang {
        match tag.get(..2) {
            Some("pt") => Lang::Pt,
            Some("es") => Lang::Es,
            _ => Lang::En,
        }
    }
}

pub struct Texts {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub quit: &'static str,
    pub playlist_files: &'static str,
    pub open_failed: &'static str,
    pub not_a_playlist: &'static str,
    pub too_large: &'static str,
    pub locked: &'static str,
    pub vault_title: &'static str,
    pub vault_missing: &'static str,
    pub start_failed: &'static str,
}

pub fn texts(lang: Lang) -> &'static Texts {
    match lang {
        Lang::Pt => &Texts {
            quit: "Sair",
            playlist_files: "Listas M3U",
            open_failed: "Não foi possível abrir a lista.",
            not_a_playlist: "Só é possível abrir listas .m3u ou .m3u8.",
            too_large: "O arquivo é grande demais.",
            locked: "Digite o PIN do perfil antes de adicionar uma lista.",
            vault_title: "Cofre do sistema indisponível",
            vault_missing: "O cofre de senhas do sistema não respondeu. Senhas e códigos de acesso não serão guardados: fontes Xtream e a conta podem pedir os dados de novo.",
            start_failed: "O Tarsio não conseguiu abrir os seus dados.",
        },
        Lang::En => &Texts {
            quit: "Quit",
            playlist_files: "M3U playlists",
            open_failed: "The playlist could not be opened.",
            not_a_playlist: "Only .m3u or .m3u8 playlists can be opened.",
            too_large: "The file is too large.",
            locked: "Enter the profile PIN before adding a playlist.",
            vault_title: "System vault unavailable",
            vault_missing: "The system password vault did not answer. Passwords and access codes will not be saved: Xtream sources and the account may ask for them again.",
            start_failed: "Tarsio could not open your data.",
        },
        Lang::Es => &Texts {
            quit: "Salir",
            playlist_files: "Listas M3U",
            open_failed: "No se pudo abrir la lista.",
            not_a_playlist: "Solo se pueden abrir listas .m3u o .m3u8.",
            too_large: "El archivo es demasiado grande.",
            locked: "Introduce el PIN del perfil antes de añadir una lista.",
            vault_title: "Almacén del sistema no disponible",
            vault_missing: "El almacén de contraseñas del sistema no respondió. Las contraseñas y los códigos de acceso no se guardarán: las fuentes Xtream y la cuenta pueden volver a pedirlos.",
            start_failed: "Tarsio no pudo abrir sus datos.",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_language_of_the_tag() {
        assert_eq!(Lang::from_tag("pt-BR"), Lang::Pt);
        assert_eq!(Lang::from_tag("es"), Lang::Es);
        assert_eq!(Lang::from_tag("fr"), Lang::En);
    }
}
