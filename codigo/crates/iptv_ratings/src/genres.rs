// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Dicas de gênero extraídas do nome da categoria da playlist (dirigidas por tabela).

use crate::text::normalize;

/// Gêneros do IMDb, um bit cada (`title.basics`, coluna `genres`).
pub const IMDB_GENRES: &[&str] = &[
    "Action",
    "Adventure",
    "Animation",
    "Biography",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Music",
    "Musical",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Sport",
    "Thriller",
    "War",
    "Western",
    "Film-Noir",
    "Reality-TV",
    "Talk-Show",
    "Game-Show",
    "News",
];

/// Bit de um gênero do IMDb (0 se desconhecido).
pub fn genre_bit(name: &str) -> u32 {
    IMDB_GENRES
        .iter()
        .position(|g| g.eq_ignore_ascii_case(name))
        .map_or(0, |i| 1u32 << i)
}

/// Máscara a partir da coluna `genres` do IMDb (`Action,Drama`).
pub fn genre_mask(csv: &str) -> u32 {
    csv.split(',').fold(0, |m, g| m | genre_bit(g.trim()))
}

/// Nome de categoria (normalizado: sem acento, minúsculas) -> gêneros do IMDb.
/// Para outro provedor basta acrescentar linhas; vale para nomes em português e inglês.
pub const CATEGORY_GENRES: &[(&str, &[&str])] = &[
    // português
    ("drama", &["Drama"]),
    ("comedia", &["Comedy"]),
    ("acao", &["Action"]),
    ("terror", &["Horror"]),
    ("ficcao e fantasia", &["Sci-Fi", "Fantasy"]),
    ("ficcao cientifica", &["Sci-Fi"]),
    ("fantasia", &["Fantasy"]),
    ("infantis", &["Family", "Animation"]),
    ("infantil", &["Family", "Animation"]),
    ("documentarios", &["Documentary"]),
    ("documentario", &["Documentary"]),
    ("suspense", &["Thriller", "Mystery"]),
    ("romance", &["Romance"]),
    ("animacao", &["Animation"]),
    ("animacoes", &["Animation"]),
    ("comedia romantica", &["Comedy", "Romance"]),
    ("aventura", &["Adventure"]),
    ("misterio", &["Mystery", "Thriller"]),
    ("crime", &["Crime"]),
    ("biografia", &["Biography", "History"]),
    ("guerra", &["War", "History"]),
    ("faroeste", &["Western"]),
    ("policial", &["Crime", "Action"]),
    ("herois", &["Action", "Sci-Fi", "Adventure"]),
    ("religiosos", &["Drama", "Biography", "History"]),
    ("musical", &["Musical", "Music"]),
    ("esporte", &["Sport"]),
    // inglês
    ("action", &["Action"]),
    ("adventure", &["Adventure"]),
    ("animation", &["Animation"]),
    ("biography", &["Biography", "History"]),
    ("comedy", &["Comedy"]),
    ("romantic comedy", &["Comedy", "Romance"]),
    ("documentary", &["Documentary"]),
    ("documentaries", &["Documentary"]),
    ("family", &["Family"]),
    ("kids", &["Family", "Animation"]),
    ("children", &["Family", "Animation"]),
    ("fantasy", &["Fantasy"]),
    ("sci fi", &["Sci-Fi"]),
    ("science fiction", &["Sci-Fi"]),
    ("sci fi and fantasy", &["Sci-Fi", "Fantasy"]),
    ("history", &["History"]),
    ("horror", &["Horror"]),
    ("mystery", &["Mystery", "Thriller"]),
    ("thriller", &["Thriller", "Mystery"]),
    ("war", &["War", "History"]),
    ("western", &["Western"]),
    ("music", &["Music", "Musical"]),
    ("sport", &["Sport"]),
    ("sports", &["Sport"]),
    ("superheroes", &["Action", "Sci-Fi", "Adventure"]),
];

/// Trechos (no nome normalizado) de categorias que não se casam com o IMDb: adultos, shows,
/// esportes. "tv shows" (séries em inglês) é exceção.
pub const SKIP_CATEGORIES: &[&str] = &["adult", "xxx", "shows", "esporte", "sports"];

/// Marcadores de categoria que não são gênero.
const NACIONAL: &[&str] = &[
    "nacional",
    "nacionais",
    "mazzaropi",
    "brasileiros",
    "brazilian",
];
const RECENTE: &[&str] = &[
    "lancamentos cinema",
    "lancamento cinema",
    "cinema",
    "new releases",
];

/// Dicas de uma categoria.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hints {
    /// União dos gêneros sugeridos (bits de [`IMDB_GENRES`]).
    pub genres: u32,
    pub nacional: bool,
    pub recente: bool,
}

impl Hints {
    pub fn merge(&mut self, o: Hints) {
        self.genres |= o.genres;
        self.nacional |= o.nacional;
        self.recente |= o.recente;
    }
}

/// Parte útil do nome da categoria: o sufixo depois de `|` (ou ` - `).
fn tag_of(group: &str) -> &str {
    let g = group.rsplit('|').next().unwrap_or(group);
    g.rsplit(" - ").next().unwrap_or(g).trim()
}

fn mask_of(names: &[&str]) -> u32 {
    names.iter().fold(0, |m, n| m | genre_bit(n))
}

/// A categoria deve ser ignorada (conteúdo adulto, shows, esportes)?
pub fn is_skipped_category(group: &str) -> bool {
    let n = normalize(group).replace("tv shows", "tv");
    SKIP_CATEGORIES.iter().any(|k| n.contains(k))
}

/// Dicas a partir do nome da categoria (`FILMES | DRAMA` -> Drama).
pub fn hints_for(group: &str) -> Hints {
    let tag = normalize(tag_of(group));
    let mut h = Hints::default();
    if tag.is_empty() {
        return h;
    }
    h.nacional = NACIONAL.contains(&tag.as_str());
    h.recente = RECENTE.contains(&tag.as_str());
    if let Some((_, g)) = CATEGORY_GENRES.iter().find(|(k, _)| *k == tag) {
        h.genres = mask_of(g);
        return h;
    }
    // nome composto ("Filmes Drama", "Ação e Aventura"): procura palavras/pares conhecidos
    let toks: Vec<&str> = tag.split(' ').collect();
    for n in (1..=3).rev() {
        for w in toks.windows(n) {
            let cand = w.join(" ");
            if let Some((_, g)) = CATEGORY_GENRES.iter().find(|(k, _)| *k == cand) {
                h.genres |= mask_of(g);
            }
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dicas_por_sufixo_da_categoria() {
        let h = hints_for("FILMES | DRAMA");
        assert_eq!(h.genres, genre_bit("Drama"));
        let h = hints_for("FILMES | FICÇÃO E FANTASIA");
        assert_eq!(h.genres, genre_bit("Sci-Fi") | genre_bit("Fantasy"));
        assert!(hints_for("FILMES | NACIONAL").nacional);
        assert!(hints_for("FILMES | LANÇAMENTOS CINEMA").recente);
        assert_eq!(hints_for("Movies | Action").genres, genre_bit("Action"));
        assert_eq!(hints_for("FILMES | LEGENDADOS").genres, 0);
    }

    #[test]
    fn nome_composto_e_ignorados() {
        let h = hints_for("Filmes Ação e Aventura");
        assert_eq!(h.genres, genre_bit("Action") | genre_bit("Adventure"));
        assert!(is_skipped_category("FILMES | ADULTOS"));
        assert!(is_skipped_category("SHOWS | STAND UP"));
        assert!(is_skipped_category("ESPORTES | FUTEBOL"));
        assert!(!is_skipped_category("FILMES | DRAMA"));
    }
}
