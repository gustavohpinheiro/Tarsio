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

    pub fn valid(&self) -> bool {
        self.gallery < Self::GALLERY_SIZE && self.tmdb_path.as_ref().map_or(true, |path| {
            path.starts_with('/') && path.len() > 1 && path.len() <= 256 && !path[1..].starts_with('.')
                && path[1..].bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        })
    }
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
}
