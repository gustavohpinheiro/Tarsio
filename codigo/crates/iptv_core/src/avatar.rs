// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Identificação portátil dos avatares dos perfis.

use serde::{Deserialize, Serialize};

/// A foto remota é apenas um caminho do TMDb; a galeria fornece o fallback offline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Avatar {
    pub gallery: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_path: Option<String>,
}

impl Avatar {
    pub const GALLERY_SIZE: u8 = 24;

    pub fn default_profile() -> Self { Self { gallery: 0, tmdb_path: None } }

    pub fn valid(&self) -> bool {
        self.gallery < Self::GALLERY_SIZE && self.tmdb_path.as_ref().is_none_or(|path| {
            path.starts_with('/') && path.len() > 1 && path.len() <= 256 && !path[1..].starts_with('.')
                && path[1..].bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        })
    }
}

/// Extrai somente imagens que podem ser usadas com segurança no servidor de imagens do TMDb.
pub fn search_results(body: &str) -> Vec<(String, String)> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else { return Vec::new() };
    value.get("results").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|item| {
        let label = item.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
            .or_else(|| item.get("title").and_then(|v| v.as_str()).filter(|s| !s.is_empty()))?;
        let field = if item.get("media_type").and_then(|v| v.as_str()) == Some("person") { "profile_path" } else { "poster_path" };
        let path = item.get(field)?.as_str()?;
        let avatar = Avatar { gallery: 0, tmdb_path: Some(path.to_owned()) };
        avatar.valid().then(|| (label.to_owned(), path.to_owned()))
    }).take(20).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_round_trip_and_rejects_unsafe_paths() {
        let avatar = Avatar { gallery: 3, tmdb_path: Some("/example.jpg".into()) };
        assert_eq!(serde_json::from_str::<Avatar>(&serde_json::to_string(&avatar).unwrap()).unwrap(), avatar);
        assert!(avatar.valid());
        for path in ["https://example.com/a", "//example.com/a", "/../a", "/a?key=x", "/"] {
            assert!(!Avatar { gallery: 0, tmdb_path: Some(path.into()) }.valid());
        }
        assert!(!Avatar { gallery: 24, tmdb_path: None }.valid());
    }

    #[test]
    fn busca_filtra_caminhos_invalidos() {
        let data = r#"{"results":[{"media_type":"person","name":"Ana","profile_path":"/a.jpg"},{"title":"Filme","poster_path":"/b.png"},{"title":"Mau","poster_path":"//evil/x"},{"title":"Outro","poster_path":"/a?x=1"}]}"#;
        assert_eq!(search_results(data), vec![("Ana".into(), "/a.jpg".into()), ("Filme".into(), "/b.png".into())]);
    }
}
