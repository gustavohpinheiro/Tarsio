// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Catálogos de textos (pt-BR, en, es) em tabelas estáticas.

use serde::{Deserialize, Serialize};

/// Idioma da interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Lang {
    #[default]
    PtBr,
    En,
    Es,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::PtBr, Lang::En, Lang::Es];

    /// Etiqueta BCP-47.
    pub fn tag(self) -> &'static str {
        match self {
            Lang::PtBr => "pt-BR",
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    /// Interpreta uma etiqueta (`pt`, `pt-BR`, `en-US`, `es-419`...); `None` se desconhecida.
    pub fn parse(tag: &str) -> Option<Lang> {
        let t = tag.trim().to_ascii_lowercase().replace('_', "-");
        match t.split('-').next()? {
            "pt" => Some(Lang::PtBr),
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            _ => None,
        }
    }

    /// Próximo idioma, em ciclo (usado pelo seletor de idioma).
    pub fn next(self) -> Lang {
        match self {
            Lang::PtBr => Lang::En,
            Lang::En => Lang::Es,
            Lang::Es => Lang::PtBr,
        }
    }
}

/// Todas as chaves de texto; cada idioma precisa ter exatamente este conjunto.
pub const KEYS: &[&str] = &[
    "app.name",
    "profile.default",
    "nav.home",
    "nav.live",
    "nav.guide",
    "nav.movies",
    "nav.series",
    "nav.search",
    "nav.settings",
    "empty.title",
    "empty.body",
    "empty.hint",
    "empty.no_results",
    "onboarding.welcome.title",
    "onboarding.welcome.body",
    "onboarding.language.title",
    "onboarding.language.body",
    "onboarding.source.title",
    "onboarding.source.body",
    "onboarding.done.title",
    "onboarding.done.body",
    "onboarding.next",
    "onboarding.back",
    "onboarding.skip",
    "onboarding.finish",
    "settings.light_mode",
    "settings.language",
    "settings.pairing",
    "settings.reset_keys",
    "pairing.title",
    "pairing.expires",
    "notice.session_limit",
    "notice.pairing_expired",
    "notice.pairing_invalid",
    "notice.pairing_locked",
    "notice.home_clear_failed",
    "notice.fetch_failed",
    "notice.config_imported",
    "notice.channel_not_found",
    "notice.playback_failed",
    "action.add_source",
    "action.refresh",
    "epg.err.epg_invalid_url",
    "epg.err.epg_unknown_source",
    "epg.err.epg_unknown_channel",
    "epg.err.epg_empty_channel_id",
    "epg.err.epg_unknown_topic",
    "epg.err.epg_unknown_modality",
    "epg.err.epg_empty_keyword",
    "epg.err.epg_import_not_started",
    "epg.err.epg_import_incomplete",
    "epg.err.epg_catalog_changed",
    "epg.err.epg_invalid_xml",
    "epg.err.epg_io_error",
    "epg.err.epg_too_large",
];

pub const PT_BR: &[(&str, &str)] = &[
    ("app.name", "Player IPTV"),
    ("profile.default", "Padrão"),
    ("nav.home", "Início"),
    ("nav.live", "Ao vivo"),
    ("nav.guide", "Guia"),
    ("nav.movies", "Filmes"),
    ("nav.series", "Séries"),
    ("nav.search", "Busca"),
    ("nav.settings", "Configurações"),
    ("empty.title", "Nenhuma lista configurada"),
    (
        "empty.body",
        "Este aplicativo é apenas um player: ele não fornece conteúdo, canais nem listas. Você precisa de uma lista própria e legítima.",
    ),
    (
        "empty.hint",
        "Para começar, abra Configurações > Listas e adicione a URL de uma lista M3U, um arquivo M3U ou os dados Xtream do seu provedor.",
    ),
    ("empty.no_results", "Nada encontrado nesta página."),
    ("onboarding.welcome.title", "Bem-vindo"),
    (
        "onboarding.welcome.body",
        "O Tarsio é apenas um reprodutor: não fornece canais, listas nem conteúdo. 1. Peça ao seu provedor uma lista M3U (um endereço ou arquivo) ou dados Xtream. 2. Em Listas, informe a lista ou endereço, usuário e senha. 3. Atualize a lista e escolha o que assistir.",
    ),
    ("onboarding.language.title", "Escolha o idioma"),
    ("onboarding.language.body", "Escolha o idioma da interface."),
    ("onboarding.source.title", "Adicione sua lista"),
    (
        "onboarding.source.body",
        "Informe a URL ou o arquivo da sua lista M3U, ou os dados Xtream do seu provedor.",
    ),
    ("onboarding.done.title", "Tudo pronto"),
    (
        "onboarding.done.body",
        "Você pode alterar tudo depois em Configurações.",
    ),
    ("onboarding.next", "Avançar"),
    ("onboarding.back", "Voltar"),
    ("onboarding.skip", "Pular"),
    ("onboarding.finish", "Concluir"),
    ("settings.light_mode", "Modo leve"),
    ("settings.language", "Idioma"),
    ("settings.pairing", "Configurar pelo celular"),
    ("settings.reset_keys", "Restaurar teclas"),
    ("pairing.title", "Código de pareamento"),
    ("pairing.expires", "O código expira em poucos minutos."),
    (
        "notice.session_limit",
        "Limite de 4 reproduções simultâneas atingido.",
    ),
    ("notice.pairing_expired", "O código de pareamento expirou."),
    (
        "notice.pairing_invalid",
        "Código de pareamento ou configuração inválidos.",
    ),
    (
        "notice.pairing_locked",
        "Muitas tentativas. Gere um novo código.",
    ),
    ("notice.home_clear_failed", "Não foi possível limpar a tela inicial."),
    ("notice.fetch_failed", "Não foi possível atualizar a lista."),
    ("notice.config_imported", "Configuração importada."),
    ("notice.channel_not_found", "Canal não encontrado."),
    ("notice.playback_failed", "Falha na reprodução."),
    ("action.add_source", "Adicionar lista"),
    ("action.refresh", "Atualizar"),
    ("epg.err.epg_invalid_url", "Informe uma URL de EPG http(s) válida."),
    ("epg.err.epg_unknown_source", "Fonte de EPG não encontrada."),
    ("epg.err.epg_unknown_channel", "Canal não encontrado."),
    ("epg.err.epg_empty_channel_id", "Identificador do canal EPG vazio."),
    ("epg.err.epg_unknown_topic", "Tema do guia desconhecido."),
    ("epg.err.epg_unknown_modality", "Modalidade esportiva desconhecida."),
    ("epg.err.epg_empty_keyword", "Informe uma palavra-chave."),
    ("epg.err.epg_import_not_started", "Importação de EPG não iniciada."),
    ("epg.err.epg_import_incomplete", "Importação de EPG incompleta."),
    ("epg.err.epg_catalog_changed", "Catálogo alterado durante a importação do EPG."),
    ("epg.err.epg_invalid_xml", "Arquivo XMLTV inválido ou corrompido."),
    ("epg.err.epg_io_error", "Falha ao ler os dados do EPG."),
    ("epg.err.epg_too_large", "O guia descomprimido passa do limite permitido (possível arquivo malicioso ou corrompido)."),
];

pub const EN: &[(&str, &str)] = &[
    ("app.name", "IPTV Player"),
    ("profile.default", "Default"),
    ("nav.home", "Home"),
    ("nav.live", "Live"),
    ("nav.guide", "Guide"),
    ("nav.movies", "Movies"),
    ("nav.series", "Series"),
    ("nav.search", "Search"),
    ("nav.settings", "Settings"),
    ("empty.title", "No playlist configured"),
    (
        "empty.body",
        "This app is only a player: it does not provide content, channels or playlists. You need your own legitimate playlist.",
    ),
    (
        "empty.hint",
        "To start, open Settings > Playlists and add an M3U playlist URL, an M3U file or the Xtream details from your provider.",
    ),
    ("empty.no_results", "Nothing found on this page."),
    ("onboarding.welcome.title", "Welcome"),
    (
        "onboarding.welcome.body",
        "Tarsio is only a player: it provides no channels, playlists or content. 1. Ask your provider for an M3U playlist (URL or file) or Xtream details. 2. In Playlists, enter the playlist or server, username and password. 3. Refresh the playlist and choose what to watch.",
    ),
    ("onboarding.language.title", "Choose a language"),
    ("onboarding.language.body", "Choose the interface language."),
    ("onboarding.source.title", "Add your playlist"),
    (
        "onboarding.source.body",
        "Enter the URL or file of your M3U playlist, or the Xtream details from your provider.",
    ),
    ("onboarding.done.title", "All set"),
    (
        "onboarding.done.body",
        "You can change everything later in Settings.",
    ),
    ("onboarding.next", "Next"),
    ("onboarding.back", "Back"),
    ("onboarding.skip", "Skip"),
    ("onboarding.finish", "Finish"),
    ("settings.light_mode", "Light mode"),
    ("settings.language", "Language"),
    ("settings.pairing", "Set up from phone"),
    ("settings.reset_keys", "Reset keys"),
    ("pairing.title", "Pairing code"),
    ("pairing.expires", "The code expires in a few minutes."),
    (
        "notice.session_limit",
        "Limit of 4 simultaneous playbacks reached.",
    ),
    ("notice.pairing_expired", "The pairing code has expired."),
    (
        "notice.pairing_invalid",
        "Invalid pairing code or configuration.",
    ),
    (
        "notice.pairing_locked",
        "Too many attempts. Generate a new code.",
    ),
    ("notice.home_clear_failed", "Could not clear the home screen."),
    ("notice.fetch_failed", "Could not update the playlist."),
    ("notice.config_imported", "Configuration imported."),
    ("notice.channel_not_found", "Channel not found."),
    ("notice.playback_failed", "Playback failed."),
    ("action.add_source", "Add playlist"),
    ("action.refresh", "Refresh"),
    ("epg.err.epg_invalid_url", "Enter a valid http(s) EPG URL."),
    ("epg.err.epg_unknown_source", "EPG source not found."),
    ("epg.err.epg_unknown_channel", "Channel not found."),
    ("epg.err.epg_empty_channel_id", "Empty EPG channel identifier."),
    ("epg.err.epg_unknown_topic", "Unknown guide topic."),
    ("epg.err.epg_unknown_modality", "Unknown sport modality."),
    ("epg.err.epg_empty_keyword", "Enter a keyword."),
    ("epg.err.epg_import_not_started", "EPG import has not started."),
    ("epg.err.epg_import_incomplete", "Incomplete EPG import."),
    ("epg.err.epg_catalog_changed", "Catalog changed during EPG import."),
    ("epg.err.epg_invalid_xml", "Invalid or corrupted XMLTV file."),
    ("epg.err.epg_io_error", "Failed to read EPG data."),
    ("epg.err.epg_too_large", "The decompressed guide exceeds the allowed limit (possibly malicious or corrupted file)."),
];

pub const ES: &[(&str, &str)] = &[
    ("app.name", "Reproductor IPTV"),
    ("profile.default", "Predeterminado"),
    ("nav.home", "Inicio"),
    ("nav.live", "En vivo"),
    ("nav.guide", "Guía"),
    ("nav.movies", "Películas"),
    ("nav.series", "Series"),
    ("nav.search", "Búsqueda"),
    ("nav.settings", "Ajustes"),
    ("empty.title", "Ninguna lista configurada"),
    (
        "empty.body",
        "Esta aplicación es solo un reproductor: no proporciona contenido, canales ni listas. Necesitas tu propia lista legítima.",
    ),
    (
        "empty.hint",
        "Para empezar, abre Ajustes > Listas y añade la URL de una lista M3U, un archivo M3U o los datos Xtream de tu proveedor.",
    ),
    ("empty.no_results", "No se encontró nada en esta página."),
    ("onboarding.welcome.title", "Bienvenido"),
    (
        "onboarding.welcome.body",
        "Tarsio es solo un reproductor: no ofrece canales, listas ni contenido. 1. Pide a tu proveedor una lista M3U (URL o archivo) o datos Xtream. 2. En Listas, introduce la lista o servidor, usuario y contraseña. 3. Actualiza la lista y elige qué ver.",
    ),
    ("onboarding.language.title", "Elige el idioma"),
    ("onboarding.language.body", "Elige el idioma de la interfaz."),
    ("onboarding.source.title", "Añade tu lista"),
    (
        "onboarding.source.body",
        "Indica la URL o el archivo de tu lista M3U, o los datos Xtream de tu proveedor.",
    ),
    ("onboarding.done.title", "Todo listo"),
    (
        "onboarding.done.body",
        "Puedes cambiarlo todo después en Ajustes.",
    ),
    ("onboarding.next", "Siguiente"),
    ("onboarding.back", "Atrás"),
    ("onboarding.skip", "Omitir"),
    ("onboarding.finish", "Terminar"),
    ("settings.light_mode", "Modo ligero"),
    ("settings.language", "Idioma"),
    ("settings.pairing", "Configurar desde el móvil"),
    ("settings.reset_keys", "Restablecer teclas"),
    ("pairing.title", "Código de emparejamiento"),
    ("pairing.expires", "El código caduca en pocos minutos."),
    (
        "notice.session_limit",
        "Se alcanzó el límite de 4 reproducciones simultáneas.",
    ),
    ("notice.pairing_expired", "El código de emparejamiento caducó."),
    (
        "notice.pairing_invalid",
        "Código de emparejamiento o configuración no válidos.",
    ),
    (
        "notice.pairing_locked",
        "Demasiados intentos. Genera un código nuevo.",
    ),
    ("notice.home_clear_failed", "No se pudo limpiar la pantalla de inicio."),
    ("notice.fetch_failed", "No se pudo actualizar la lista."),
    ("notice.config_imported", "Configuración importada."),
    ("notice.channel_not_found", "Canal no encontrado."),
    ("notice.playback_failed", "Error de reproducción."),
    ("action.add_source", "Añadir lista"),
    ("action.refresh", "Actualizar"),
    ("epg.err.epg_invalid_url", "Introduce una URL de EPG http(s) válida."),
    ("epg.err.epg_unknown_source", "Fuente de EPG no encontrada."),
    ("epg.err.epg_unknown_channel", "Canal no encontrado."),
    ("epg.err.epg_empty_channel_id", "Identificador de canal EPG vacío."),
    ("epg.err.epg_unknown_topic", "Tema de la guía desconocido."),
    ("epg.err.epg_unknown_modality", "Modalidad deportiva desconocida."),
    ("epg.err.epg_empty_keyword", "Introduce una palabra clave."),
    ("epg.err.epg_import_not_started", "La importación de EPG no se ha iniciado."),
    ("epg.err.epg_import_incomplete", "Importación de EPG incompleta."),
    ("epg.err.epg_catalog_changed", "El catálogo cambió durante la importación de la EPG."),
    ("epg.err.epg_invalid_xml", "Archivo XMLTV no válido o dañado."),
    ("epg.err.epg_io_error", "Error al leer los datos de la EPG."),
    ("epg.err.epg_too_large", "La guía descomprimida supera el límite permitido (posible archivo malicioso o dañado)."),
];

fn table(lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang {
        Lang::PtBr => PT_BR,
        Lang::En => EN,
        Lang::Es => ES,
    }
}

/// Texto da chave no idioma. Se faltar, tenta inglês e, por fim, devolve a própria chave.
pub fn t(lang: Lang, key: &str) -> &str {
    let find = |l: Lang| table(l).iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    find(lang).or_else(|| find(Lang::En)).unwrap_or(key)
}

/// Traduz um código de erro EPG (`epg_*` ou `epg_invalid_xml: ...`). Se não for um código conhecido,
/// devolve o texto original.
pub fn translate_epg_error(lang: Lang, err: &str) -> String {
    let trimmed = err.trim();
    let code = trimmed.split(':').next().unwrap_or(trimmed).trim();
    if code.starts_with("epg_") {
        let key = format!("epg.err.{code}");
        let translated = t(lang, &key);
        if translated != key {
            return translated.to_string();
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn t_chaves_i18n_completas() {
        let esperado: BTreeSet<&str> = KEYS.iter().copied().collect();
        assert_eq!(esperado.len(), KEYS.len(), "KEYS tem duplicatas");
        for lang in Lang::ALL {
            let tabela = table(lang);
            let chaves: BTreeSet<&str> = tabela.iter().map(|(k, _)| *k).collect();
            assert_eq!(chaves.len(), tabela.len(), "{lang:?}: chaves duplicadas");
            assert_eq!(chaves, esperado, "{lang:?}: conjunto de chaves difere");
            for key in KEYS {
                assert!(
                    !t(lang, key).trim().is_empty() && t(lang, key) != *key,
                    "{lang:?}: {key} sem texto"
                );
            }
        }
    }

    #[test]
    fn idioma_desconhecido_e_chave_ausente() {
        assert_eq!(Lang::parse("pt_BR"), Some(Lang::PtBr));
        assert_eq!(Lang::parse("en-US"), Some(Lang::En));
        assert_eq!(Lang::parse("es-419"), Some(Lang::Es));
        assert_eq!(Lang::parse("fr"), None);
        assert_eq!(t(Lang::Es, "nao.existe"), "nao.existe");
        assert_eq!(Lang::PtBr.next().next().next(), Lang::PtBr);
    }
}
