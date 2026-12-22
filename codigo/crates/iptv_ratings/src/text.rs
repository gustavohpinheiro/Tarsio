// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Limpeza e normalização de títulos (lado da playlist e lado do IMDb usam a mesma função).

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Anos aceitos como "ano do título" (evita tratar `Blade Runner 2049` como ano 2049).
const MIN_YEAR: i32 = 1900;
const MAX_YEAR: i32 = 2035;

/// Rótulos de qualidade/idioma que não fazem parte do título (um token cada).
const TAG_TOKENS: &[&str] = &[
    "4k",
    "uhd",
    "fhd",
    "hd",
    "sd",
    "hdr",
    "hdr10",
    "dv",
    "dublado",
    "dub",
    "legendado",
    "leg",
    "nacional",
    "dual",
    "imax",
    "remux",
    "3d",
    "h265",
    "hevc",
    "1080p",
    "720p",
    "2160p",
    "cam",
    "ts",
];

fn put(c: char, out: &mut String, pending: &mut bool) {
    if c.is_ascii_alphanumeric() {
        if *pending && !out.is_empty() {
            out.push(' ');
        }
        *pending = false;
        out.push(c.to_ascii_lowercase());
    } else {
        *pending = true;
    }
}

/// Normaliza: NFKD sem acentos, minúsculas, `&` vira ` e `, o resto não alfanumérico vira espaço
/// e os espaços são colapsados. Só `a-z0-9` sobrevivem (igual ao protótipo validado).
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    let mut pending = false;
    let ascii = s.is_ascii();
    for c in s.chars() {
        if c == '&' {
            put(' ', &mut out, &mut pending);
            put('e', &mut out, &mut pending);
            put(' ', &mut out, &mut pending);
        } else if ascii {
            put(c, &mut out, &mut pending);
        } else {
            for d in std::iter::once(c).nfkd() {
                if !is_combining_mark(d) {
                    put(d, &mut out, &mut pending);
                }
            }
        }
    }
    out
}

/// Remove os rótulos de qualidade de um texto já normalizado.
pub fn strip_tags(norm: &str) -> String {
    let toks: Vec<&str> = norm.split(' ').filter(|t| !t.is_empty()).collect();
    let mut out: Vec<&str> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        let next = toks.get(i + 1).copied();
        // sequências de duas palavras primeiro ("dolby vision", "dual audio")
        if (t == "dolby" && next == Some("vision")) || (t == "dual" && next == Some("audio")) {
            i += 2;
            continue;
        }
        if !TAG_TOKENS.contains(&t) {
            out.push(t);
        }
        i += 1;
    }
    out.join(" ")
}

/// Normaliza e remove rótulos: a chave de índice usada nos dois lados do casamento.
pub fn index_key(title: &str) -> String {
    strip_tags(&normalize(title))
}

/// Título limpo da playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub key: String,
    pub year: Option<i32>,
}

fn year_of(s: &str) -> Option<i32> {
    if s.len() != 4 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i32 = s.parse().ok()?;
    ((MIN_YEAR..=MAX_YEAR).contains(&y) && (s.starts_with("19") || s.starts_with("20")))
        .then_some(y)
}

/// Troca por espaço os trechos entre `open` e `close` (com aninhamento).
fn drop_enclosed(s: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0u32;
    for c in s.chars() {
        if c == open {
            if depth == 0 {
                out.push(' ');
            }
            depth += 1;
        } else if c == close && depth > 0 {
            depth -= 1;
        } else if depth == 0 {
            out.push(c);
        }
    }
    out
}

/// Procura `(AAAA)`; devolve o ano e o texto sem esse trecho.
fn paren_year(s: &str) -> Option<(i32, String)> {
    let b = s.as_bytes();
    for i in 0..b.len().saturating_sub(5) {
        if b[i] == b'(' && b[i + 5] == b')' {
            if let Some(y) = s.get(i + 1..i + 5).and_then(year_of) {
                return Some((y, format!("{} {}", &s[..i], &s[i + 6..])));
            }
        }
    }
    None
}

/// Ano no fim (` 2019`, `- 2019`); devolve o ano e o texto sem ele.
fn trailing_year(s: &str) -> Option<(i32, String)> {
    let t = s.trim_end();
    if t.len() < 5 || !t.is_char_boundary(t.len() - 4) {
        return None;
    }
    let (head, tail) = t.split_at(t.len() - 4);
    let y = year_of(tail)?;
    let last = head.chars().last()?;
    (last.is_whitespace() || last == '-').then(|| (y, head.to_string()))
}

/// Limpa o nome de um item da playlist: tira `[...]`, extrai o ano (`(2019)` ou final ` 2019`),
/// descarta outros parênteses e normaliza.
pub fn clean_title(name: &str) -> Cleaned {
    let mut n = drop_enclosed(name.trim(), '[', ']');
    let mut year = None;
    if let Some((y, rest)) = paren_year(&n) {
        year = Some(y);
        n = rest;
    } else if let Some((y, rest)) = trailing_year(&n) {
        year = Some(y);
        n = rest;
    }
    let n = drop_enclosed(&n, '(', ')');
    Cleaned {
        key: index_key(&n),
        year,
    }
}

/// Nome da série a partir do nome de um episódio (`Série S01E02 ...` -> `Série`).
pub fn series_name(episode: &str) -> String {
    let b = episode.as_bytes();
    for i in 0..b.len() {
        // `S` + 1-2 dígitos + (espaços) + `E` + 1-3 dígitos, precedido de espaço (ou início)
        if !((b[i] == b'S' || b[i] == b's') && (i == 0 || b[i - 1].is_ascii_whitespace())) {
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() && j - (i + 1) < 2 {
            j += 1;
        }
        if j == i + 1 {
            continue;
        }
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < b.len() && (b[j] == b'E' || b[j] == b'e') {
            let e0 = j + 1;
            let mut k = e0;
            while k < b.len() && b[k].is_ascii_digit() && k - e0 < 3 {
                k += 1;
            }
            if k > e0 {
                return episode[..i].trim().to_string();
            }
        }
    }
    episode.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_acentos_e_e_comercial() {
        assert_eq!(normalize("Pão & Café!"), "pao e cafe");
        assert_eq!(normalize("  A  --  B "), "a b");
        assert_eq!(normalize("Amélie"), "amelie");
    }

    #[test]
    fn limpa_tags_ano_e_parenteses() {
        let c = clean_title("Grid (1999) [L] [HDR]");
        assert_eq!(c.key, "grid");
        assert_eq!(c.year, Some(1999));
        let c = clean_title("Os Sentinelas 2012 4K");
        assert_eq!(c.key, "os sentinelas 2012");
        assert_eq!(c.year, None, "ano seguido de tag nao e ano final");
        let c = clean_title("Os Sentinelas 2012");
        assert_eq!(c.year, Some(2012));
        let c = clean_title("Filme Qualquer (Dublado) - 2019");
        assert_eq!(c.key, "filme qualquer");
        assert_eq!(c.year, Some(2019));
        assert_eq!(clean_title("Titulo Dolby Vision Dual Audio").key, "titulo");
    }

    #[test]
    fn ano_fora_da_faixa_fica_no_titulo() {
        let c = clean_title("Blade Runner 2049");
        assert_eq!(c.key, "blade runner 2049");
        assert_eq!(c.year, None);
        assert_eq!(clean_title("1917").year, None);
    }

    #[test]
    fn nome_da_serie() {
        assert_eq!(series_name("Dark S01E02 - Pilot"), "Dark");
        assert_eq!(series_name("La Casa de Papel S03 E10"), "La Casa de Papel");
        assert_eq!(series_name("Sem episodio"), "Sem episodio");
    }
}
