// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Reconhecimento de episódios de série em playlists M3U (títulos "Nome S01E02 - Título",
//! "Nome T01 E02", "Nome 1x02") e classificação do tipo de item pela URL.
//!
//! Este é o único classificador do projeto: o motor wasm (web/Tizen) e o catálogo nativo
//! (SQLite, Android) usam estas mesmas funções, então uma lista M3U vira os mesmos filmes,
//! séries e episódios nas duas plataformas.

/// Episódio reconhecido a partir de um título.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEpisode {
    /// Nome da série (sem o marcador de episódio), como aparece no título.
    pub series: String,
    pub season: u32,
    pub number: u32,
    /// Título do episódio (o que vem depois do marcador); vazio se não houver.
    pub title: String,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

fn digits(b: &[u8], from: usize, max: usize) -> Option<(u32, usize)> {
    let mut i = from;
    while i < b.len() && i - from < max && b[i].is_ascii_digit() {
        i += 1;
    }
    (i > from).then(|| {
        let n = std::str::from_utf8(&b[from..i])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (n, i)
    })
}

/// Tenta casar um marcador de episódio começando em `i`; devolve (temporada, episódio, fim).
fn marker_at(b: &[u8], i: usize) -> Option<(u32, u32, usize)> {
    let c = b[i].to_ascii_lowercase();
    if c == b's' || c == b't' {
        let (season, mut j) = digits(b, i + 1, 3)?;
        // separador opcional entre temporada e episódio ("T01 E02", "S01.E02", "S01-E02")
        while j < b.len() && matches!(b[j], b' ' | b'.' | b'_' | b'-') {
            j += 1;
        }
        if j < b.len() && b[j].eq_ignore_ascii_case(&b'e') {
            let (ep, end) = digits(b, j + 1, 4)?;
            if end == b.len() || !is_word(b[end]) {
                return Some((season, ep, end));
            }
        }
        return None;
    }
    if c.is_ascii_digit() {
        let (season, j) = digits(b, i, 2)?;
        if j < b.len() && b[j].eq_ignore_ascii_case(&b'x') {
            let (ep, end) = digits(b, j + 1, 3)?;
            if end == b.len() || !is_word(b[end]) {
                return Some((season, ep, end));
            }
        }
    }
    None
}

fn trim_sep(s: &str) -> &str {
    s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | '|' | '.' | '_')
    })
}

/// Reconhece "Série S01E02 - Título" e variações. Exige nome de série não vazio.
pub fn parse_episode(title: &str) -> Option<ParsedEpisode> {
    let b = title.as_bytes();
    for i in 1..b.len() {
        if is_word(b[i - 1]) || !title.is_char_boundary(i) {
            continue;
        }
        if let Some((season, number, end)) = marker_at(b, i) {
            if !title.is_char_boundary(end) {
                continue;
            }
            let series = trim_sep(&title[..i]);
            if series.is_empty() {
                continue;
            }
            return Some(ParsedEpisode {
                series: series.to_string(),
                season,
                number,
                title: trim_sep(&title[end..]).to_string(),
            });
        }
    }
    None
}

/// Tipo de item de uma entrada M3U.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryClass {
    Live,
    Movie,
    Episode,
}

/// Extensão (minúscula, até 5 letras) do arquivo da URL, sem consulta nem fragmento.
pub fn extension_of(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    (!ext.is_empty() && ext.len() <= 5).then(|| ext.to_ascii_lowercase())
}

/// Chave de agrupamento de uma série M3U: o nome dobrado (sem acento/caixa/pontuação).
pub fn series_key(name: &str) -> String {
    crate::epg::fold(name)
}

/// Hash estável (hex) da chave de série; compõe o id da série em cada plataforma.
pub fn series_hash(key: &str) -> String {
    crate::m3u::stable_id(&format!("series|{key}"))
}

const VOD_EXT: [&str; 8] = ["mp4", "mkv", "avi", "mov", "m4v", "wmv", "flv", "webm"];

/// Classifica pela URL (`/movie/`, `/series/`); sem esses padrões, um título com marcador de
/// episódio só conta como série se a URL parecer um arquivo de vídeo (não um canal ao vivo).
pub fn classify(url: &str, title: &str) -> (EntryClass, Option<ParsedEpisode>) {
    if url.contains("/series/") {
        return (EntryClass::Episode, parse_episode(title));
    }
    if url.contains("/movie/") {
        return (EntryClass::Movie, None);
    }
    if !url.contains("/live/") {
        let path = url.split(['?', '#']).next().unwrap_or("");
        let ext = path
            .rsplit('/')
            .next()
            .and_then(|f| f.rsplit_once('.'))
            .map(|(_, e)| e.to_ascii_lowercase());
        if ext.is_some_and(|e| VOD_EXT.contains(&e.as_str())) {
            if let Some(p) = parse_episode(title) {
                return (EntryClass::Episode, Some(p));
            }
            return (EntryClass::Movie, None);
        }
    }
    (EntryClass::Live, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padroes_de_titulo() {
        let p = parse_episode("Casa de Papel S01E02 - O Plano").unwrap();
        assert_eq!(
            (p.series.as_str(), p.season, p.number, p.title.as_str()),
            ("Casa de Papel", 1, 2, "O Plano")
        );
        let p = parse_episode("Dark T02 E10").unwrap();
        assert_eq!((p.series.as_str(), p.season, p.number), ("Dark", 2, 10));
        let p = parse_episode("The Office - 3x07 Casino Night").unwrap();
        assert_eq!(
            (p.series.as_str(), p.season, p.number),
            ("The Office", 3, 7)
        );
        assert_eq!(p.title, "Casino Night");
        assert!(parse_episode("S01E02").is_none(), "sem nome de série");
        assert!(parse_episode("Filme 2020").is_none());
        assert!(parse_episode("Show S1E3x").is_none());
    }

    #[test]
    fn classificacao_por_url() {
        let c = |u: &str, t: &str| classify(u, t).0;
        assert_eq!(
            c("http://h/series/u/p/1.mkv", "X S01E01"),
            EntryClass::Episode
        );
        assert_eq!(
            c("http://h/series/u/p/1.mkv", "Sem marcador"),
            EntryClass::Episode
        );
        assert_eq!(
            c("http://h/movie/u/p/1.mp4", "Filme S01E01"),
            EntryClass::Movie
        );
        assert_eq!(c("http://h/u/p/1.mp4", "Série S02E03"), EntryClass::Episode);
        assert_eq!(c("http://h/u/p/1.mp4", "Um Filme"), EntryClass::Movie);
        assert_eq!(
            c("http://h/live/u/p/1.ts", "Canal S01E01"),
            EntryClass::Live
        );
        assert_eq!(c("http://h/u/p/1.m3u8", "Canal 1x02"), EntryClass::Live);
    }
}
