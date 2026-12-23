// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! The few texts of the native shell (menu and dialogs), in the three languages of the app.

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
    pub file: &'static str,
    pub open_playlist: &'static str,
    pub quit: &'static str,
    pub view: &'static str,
    pub fullscreen: &'static str,
    pub playlist_files: &'static str,
    pub open_failed: &'static str,
    pub vault_title: &'static str,
    pub vault_missing: &'static str,
    pub start_failed: &'static str,
}

pub fn texts(lang: Lang) -> &'static Texts {
    match lang {
        Lang::Pt => &Texts {
            file: "Arquivo",
            open_playlist: "Abrir lista M3U…",
            quit: "Sair",
            view: "Exibir",
            fullscreen: "Tela cheia\tF",
            playlist_files: "Listas M3U",
            open_failed: "Não foi possível abrir a lista.",
            vault_title: "Cofre do sistema indisponível",
            vault_missing: "O cofre de senhas do sistema não respondeu. Senhas e códigos de acesso não serão guardados: fontes Xtream e a conta podem pedir os dados de novo.",
            start_failed: "O Tarsio não conseguiu abrir os seus dados.",
        },
        Lang::En => &Texts {
            file: "File",
            open_playlist: "Open M3U playlist…",
            quit: "Quit",
            view: "View",
            fullscreen: "Full screen\tF",
            playlist_files: "M3U playlists",
            open_failed: "The playlist could not be opened.",
            vault_title: "System vault unavailable",
            vault_missing: "The system password vault did not answer. Passwords and access codes will not be saved: Xtream sources and the account may ask for them again.",
            start_failed: "Tarsio could not open your data.",
        },
        Lang::Es => &Texts {
            file: "Archivo",
            open_playlist: "Abrir lista M3U…",
            quit: "Salir",
            view: "Ver",
            fullscreen: "Pantalla completa\tF",
            playlist_files: "Listas M3U",
            open_failed: "No se pudo abrir la lista.",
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
