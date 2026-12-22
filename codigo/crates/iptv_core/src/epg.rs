// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A4 — Normalização de nomes, casamento canal ↔ EPG (indexado/incremental),
//! fontes múltiplas, busca de candidatos e consultas de programação.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::model::{Channel, Programme};

/// Limiar de similaridade (Jaccard de trigramas / tokens) para o casamento aproximado.
pub const FUZZY_THRESHOLD: f64 = 0.8;

/// Códigos de erro estáveis emitidos pelo módulo de EPG (traduzíveis na UI).
pub mod epg_err {
    pub const INVALID_URL: &str = "epg_invalid_url";
    pub const UNKNOWN_SOURCE: &str = "epg_unknown_source";
    pub const UNKNOWN_CHANNEL: &str = "epg_unknown_channel";
    pub const EMPTY_CHANNEL_ID: &str = "epg_empty_channel_id";
    pub const UNKNOWN_TOPIC: &str = "epg_unknown_topic";
    pub const UNKNOWN_MODALITY: &str = "epg_unknown_modality";
    pub const EMPTY_KEYWORD: &str = "epg_empty_keyword";
    pub const IMPORT_NOT_STARTED: &str = "epg_import_not_started";
    pub const IMPORT_INCOMPLETE: &str = "epg_import_incomplete";
    pub const CATALOG_CHANGED: &str = "epg_catalog_changed";
    pub const INVALID_XML: &str = "epg_invalid_xml";
    pub const IO_ERROR: &str = "epg_io_error";
    /// O guia descomprimido passou do teto (bomba de descompressão).
    pub const TOO_LARGE: &str = "epg_too_large";
}

const QUALITY_TOKENS: [&str; 28] = [
    "hd", "fhd", "4k", "uhd", "8k", "sd", "h265", "h264", "hevc", "av1", "1080p", "1080i",
    "720p", "480p", "60fps", "30fps", "fullhd", "ultrahd", "alt", "backup", "bkp", "raw",
    "aac", "ac3", "+1", "+2", "leg", "tv",
];

/// UFs brasileiras: nunca devem ser removidas como código de país antes de `-` ou entre parênteses
/// (ex.: "SP - Aurora" não vira "aurora", "(RJ) Orion" mantém "rj").
const BR_UFS: [&str; 27] = [
    "ac", "al", "am", "ap", "ba", "ce", "df", "es", "go", "ma", "mg", "ms", "mt", "pa", "pb",
    "pe", "pi", "pr", "rj", "rn", "ro", "rr", "rs", "sc", "se", "sp", "to",
];

/// Códigos de país inequívocos (sem colisão com UFs brasileiras).
const UNAMBIGUOUS_COUNTRY_CODES: [&str; 28] = [
    "br", "bra", "pt", "us", "usa", "uk", "gb", "arg", "mx", "mex", "cl", "co", "uy", "py",
    "bo", "ec", "ve", "ca", "fr", "de", "it", "jp", "au", "nz", "ch", "nl", "be", "pl",
];

/// Códigos de país permitidos em delimitadores de cabeçalho explícitos (`[ES]`, `ES |`, `ES:`).
const HEADER_COUNTRY_CODES: [&str; 33] = [
    "br", "bra", "pt", "us", "usa", "uk", "gb", "es", "esp", "ar", "arg", "mx", "mex", "cl",
    "co", "pe", "uy", "py", "bo", "ec", "ve", "ca", "fr", "de", "it", "jp", "au", "nz", "ch",
    "nl", "be", "pl", "lat",
];

const CATEGORY_PREFIXES: [&str; 31] = [
    "brasil", "brazil", "portugal", "latam", "esportes", "esporte", "sports", "sport",
    "deportes", "filmes", "filme", "movies", "movie", "peliculas", "series", "noticias",
    "news", "infantil", "kids", "documentarios", "docs", "canais", "abertos", "variedades",
    "ao vivo", "live", "vip", "novelas", "musicas", "religiosos", "educativos",
];

/// Tokens diferenciadores (regiões, sufixos editoriais, variantes): se um lado possui e o outro não,
/// o casamento aproximado é vetado para evitar falsos positivos (ex.: Aurora RJ vs Aurora SP).
const DISTINGUISHING_TOKENS: [&str; 71] = [
    "rj", "sp", "mg", "rs", "ba", "pr", "pe", "ce", "df", "go", "sc", "pa", "am", "es", "ma",
    "pb", "rn", "al", "se", "pi", "mt", "ms", "to", "ro", "ac", "ap", "rr", "uk", "us", "ca",
    "fr", "de", "it", "jp", "east", "west", "norte", "sul", "nordeste", "sudeste", "centro",
    "leste", "oeste", "nacional", "internacional", "international", "plus", "extra", "kids",
    "news", "sports", "sport", "action", "pipoca", "touch", "cult", "fun", "family", "prime",
    "gold", "max", "pop", "hits", "rock", "classic", "vip", "lite", "junior", "jr", "ii",
    "series",
];

/// Passo único: minúsculas, sem acentos, pontuação vira espaço, espaços colapsados.
fn fold_once(s: &str) -> String {
    let lowered: String = s.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    let lowered = lowered.to_lowercase();
    let mapped: String = lowered
        .chars()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fixpoint(s: &str, f: impl Fn(&str) -> String) -> String {
    let mut cur = f(s);
    for _ in 0..8 {
        let next = f(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

/// Dobra caixa e acentos e remove pontuação, preservando todas as palavras.
/// Usada na busca e no passo "nome normalizado exato".
pub fn fold(s: &str) -> String {
    let mut out = String::new();
    fold_into(s, &mut out);
    out
}

/// Como [`fold`], reaproveitando `out` sem realocar em lotes grandes.
pub fn fold_into(s: &str, out: &mut String) {
    out.clear();
    if s.is_ascii() {
        fold_ascii_into(s, out);
        return;
    }
    *out = fixpoint(s, fold_once);
}

/// Caminho rápido para texto ASCII (equivale a `fold_once`, que já é idempotente nesse caso).
fn fold_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    fold_ascii_into(s, &mut out);
    out
}

fn fold_ascii_into(s: &str, out: &mut String) {
    out.reserve(s.len());
    let mut pending = false;
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push(' ');
            }
            pending = false;
            out.push(b.to_ascii_lowercase() as char);
        } else {
            pending = true;
        }
    }
}

fn is_br_uf(t: &str) -> bool {
    BR_UFS.contains(&t.trim())
}

fn is_prefix_tag(t: &str, allow_header_country: bool) -> bool {
    let t = t.trim();
    if t.is_empty() {
        return false;
    }
    let clean = if t.is_ascii() {
        fold_ascii(t)
    } else {
        fold_once(t)
    };
    if clean.is_empty() {
        return false;
    }
    if !allow_header_country && is_br_uf(&clean) {
        return false;
    }
    if CATEGORY_PREFIXES.contains(&clean.as_str()) {
        return true;
    }
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    let mut has_meaningful = false;
    for w in words {
        if matches!(w, "e" | "and" | "y" | "de" | "do" | "da") {
            continue;
        }
        has_meaningful = true;
        if is_br_uf(w) && !(allow_header_country && HEADER_COUNTRY_CODES.contains(&w)) {
            return false;
        }
        let ok = QUALITY_TOKENS.contains(&w)
            || CATEGORY_PREFIXES.contains(&w)
            || UNAMBIGUOUS_COUNTRY_CODES.contains(&w)
            || (allow_header_country && HEADER_COUNTRY_CODES.contains(&w));
        if !ok {
            return false;
        }
    }
    has_meaningful
}

/// Remove prefixos de país/categoria (`BR:`, `BR |`, `|BR|`, `[BR]`, `ESPORTES |`, etc.)
/// e números de canal no início (`001 - `, `10. `, `CH 12 `).
/// Preserva UFs brasileiras antes de `-` ou entre parênteses (`SP - Aurora`, `(RJ) Aurora`),
/// nomes entre colchetes (`[ZETA 2] ZETA`) e sufixos numéricos após `|` (`BR | ARENA | 2`).
fn strip_channel_prefixes(mut s: &str) -> &str {
    for _ in 0..4 {
        let prev = s;
        s = s.trim_start();

        // 1) Prefixos explícitos entre delimitadores: |BR|, [BR], (BR), [ESPORTES], [FHD]
        //    Nunca remove UFs brasileiras entre parênteses nem nomes de canal como [ZETA 2].
        let mut stripped_bracket = false;
        for (open, close) in [('|', '|'), ('[', ']'), ('(', ')')] {
            if let Some(rest) = s.strip_prefix(open) {
                if let Some(end) = rest.find(close) {
                    let tag = rest[..end].trim();
                    let tail = rest[end + 1..].trim_start();
                    let allow_header = open != '(';
                    if !tail.is_empty() && is_prefix_tag(tag, allow_header) {
                        s = tail;
                        stripped_bracket = true;
                        break;
                    }
                }
            }
        }
        if stripped_bracket {
            continue;
        }

        // 2) Prefixos antes de `|` (ex.: "BR | Aurora", "ESPORTES | Quadra").
        //    Nunca remove nomes de canal ("BR | ARENA | 2" remove "BR |", mas preserva "ARENA | 2").
        if let Some(i) = s.find('|') {
            let left = s[..i].trim();
            let right = s[i + 1..].trim_start();
            let right_only_digits = !right.is_empty()
                && right
                    .chars()
                    .all(|c| c.is_ascii_digit() || c.is_whitespace());
            if !left.is_empty()
                && !right.is_empty()
                && !right_only_digits
                && is_prefix_tag(left, true)
            {
                s = right;
                continue;
            }
        }

        // 3) Prefixos antes de `:` (ex.: "BR: Aurora", "ESPORTES: ARENA")
        if let Some(i) = s.find(':') {
            let left = s[..i].trim();
            let right = s[i + 1..].trim_start();
            if !right.is_empty() && is_prefix_tag(left, true) {
                s = right;
                continue;
            }
        }

        // 4) Prefixo de país antes de `-` (ex.: "BR - Aurora", "US - ARENA").
        //    Duas letras que sejam UF brasileira (SP, RJ, MG...) ou palavra do nome NÃO são removidas.
        if let Some(i) = s.find('-') {
            let left = s[..i].trim();
            let right = s[i + 1..].trim_start();
            if !right.is_empty()
                && !is_br_uf(left)
                && UNAMBIGUOUS_COUNTRY_CODES.contains(&left)
            {
                s = right;
                continue;
            }
        }

        // 5) Número de canal no início: "CH 12 Aurora", "#12 Aurora", "01 - Aurora", "10. Aurora", "001 Aurora"
        if let Some(rest) = s.strip_prefix('#') {
            let d = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if d > 0 {
                let tail = rest[d..].trim_start_matches([' ', '-', '.', ':', '|', ')']);
                if !tail.is_empty() {
                    s = tail;
                    continue;
                }
            }
        }
        if let Some(rest) = s.strip_prefix("ch ").or_else(|| s.strip_prefix("ch.")) {
            let rest = rest.trim_start();
            let d = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if d > 0 {
                let tail = rest[d..].trim_start_matches([' ', '-', '.', ':', '|', ')']);
                if !tail.is_empty() {
                    s = tail;
                    continue;
                }
            }
        }
        let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && digits <= 5 && digits < s.len() {
            let after_digits = &s[digits..];
            let sep_trimmed = after_digits.trim_start();
            let has_sep = sep_trimmed.starts_with('-')
                || sep_trimmed.starts_with('.')
                || sep_trimmed.starts_with(')')
                || sep_trimmed.starts_with('|')
                || sep_trimmed.starts_with(':');
            let zero_padded = digits >= 2 && s.as_bytes()[0] == b'0' && after_digits.starts_with(' ');
            if has_sep {
                let tail = sep_trimmed[1..].trim_start();
                if !tail.is_empty() && tail.chars().any(|c| c.is_alphabetic()) {
                    s = tail;
                    continue;
                }
            } else if zero_padded {
                let tail = after_digits.trim_start();
                if !tail.is_empty() && tail.chars().any(|c| c.is_alphabetic()) {
                    s = tail;
                    continue;
                }
            }
        }

        if s == prev {
            break;
        }
    }
    s
}

fn normalize_lowered(lowered: &str) -> String {
    let body = strip_channel_prefixes(lowered);
    let spaced: String = body
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '+' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let raw_tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(raw_tokens.len());
    let mut i = 0;
    while i < raw_tokens.len() {
        let tok = raw_tokens[i];
        // pares multi-palavra de qualidade ("full hd", "ultra hd", "h 265", "h 264")
        if i + 1 < raw_tokens.len() {
            let next = raw_tokens[i + 1];
            if matches!(
                (tok, next),
                ("full", "hd") | ("ultra", "hd") | ("h", "265") | ("h", "264")
            ) {
                i += 2;
                continue;
            }
        }
        if QUALITY_TOKENS.contains(&tok) {
            i += 1;
            continue;
        }
        out.extend(tok.split('+').filter(|t| !t.is_empty()).map(str::to_string));
        i += 1;
    }
    out.join(" ")
}

fn normalize_once(s: &str) -> String {
    if s.is_ascii() {
        let lowered = s.to_ascii_lowercase();
        return normalize_lowered(&lowered);
    }
    let lowered: String = s
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();
    normalize_lowered(&lowered)
}

/// Normalização de nome de canal: minúsculas, sem acentos (NFKD),
/// sem prefixo de país/categoria, sem número de canal inicial, sem sufixos de qualidade
/// (`HD`, `FHD`, `4K`, `UHD`, `SD`, `H265`, `(Alt)`, `+1`), sem pontuação e com espaços
/// colapsados. É idempotente: `N(N(x)) = N(x)`.
pub fn normalize(name: &str) -> String {
    let cleaned = name.replace('²', " ").replace("[L]", " ").replace("[l]", " ");
    fixpoint(&cleaned, normalize_once)
}

/// Extrai deslocamento de timeshift explícito no nome/id do canal (`+1`, `+2`, `+3` em horas -> segundos).
pub fn extract_timeshift_secs(name: &str) -> i64 {
    let lowered = if name.is_ascii() {
        name.to_ascii_lowercase()
    } else {
        name.to_lowercase()
    };
    for tok in lowered.split(|c: char| {
        c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '|' | ':' | '-' | '/' | '.' | '_')
    }) {
        if matches!(tok, "+1" | "+1h" | "plus1")
            || tok.ends_with("+1")
            || tok.ends_with("+1h")
        {
            return 3600;
        }
        if matches!(tok, "+2" | "+2h" | "plus2")
            || tok.ends_with("+2")
            || tok.ends_with("+2h")
        {
            return 7200;
        }
        if matches!(tok, "+3" | "+3h" | "plus3")
            || tok.ends_with("+3")
            || tok.ends_with("+3h")
        {
            return 10800;
        }
    }
    0
}

/// Normalização de `tvg-id`: minúsculas, sem acentos, separadores (`.`, `_`, `-`) viram espaço e
/// tokens puros de qualidade (`hd`, `fhd`, `4k`, `sd`, `h265`, `hevc`, `alt`) são removidos.
/// Preserva números e identificadores regionais (`aurora.rj` != `aurora.sp`, `arena` != `arena2`).
pub fn normalize_tvg_id(id: &str) -> String {
    let folded = fold(id);
    let tokens: Vec<&str> = folded.split_whitespace().collect();
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if i + 1 < tokens.len() && matches!((tok, tokens[i + 1]), ("h", "265") | ("h", "264")) {
            i += 2;
            continue;
        }
        if QUALITY_TOKENS.contains(&tok) {
            i += 1;
            continue;
        }
        out.push(tok);
        i += 1;
    }
    out.join(" ")
}

/// Conjunto ordenado de trigramas empacotados (`u64` de 3 chars de 21 bits, com espaço nas pontas).
fn sorted_trigrams(s: &str) -> Vec<u64> {
    let mut out = Vec::with_capacity(s.len().saturating_add(1));
    let mut c0 = ' ';
    let mut has1 = false;
    let mut c1 = ' ';
    for c in s.chars().chain(std::iter::once(' ')) {
        if !has1 {
            c1 = c;
            has1 = true;
        } else {
            out.push(((c0 as u64) << 42) | ((c1 as u64) << 21) | (c as u64));
            c0 = c1;
            c1 = c;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Jaccard sem alocações sobre vetores ordenados e deduplicados de trigramas.
fn jaccard_sorted(a: &[u64], b: &[u64]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (mut i, mut j, mut inter) = (0usize, 0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                inter += 1;
                i += 1;
                j += 1;
            }
        }
    }
    let union = (a.len() + b.len()) - inter;
    if union == 0 {
        0.0
    } else {
        inter as f64 / union as f64
    }
}

/// Índice de Jaccard entre os trigramas de `a` e `b` (já normalizados).
pub fn jaccard(a: &str, b: &str) -> f64 {
    jaccard_sorted(&sorted_trigrams(a), &sorted_trigrams(b))
}

/// Extrai números presentes no nome (tokens numéricos ou dígitos no fim de um token como `arena2`).
fn extract_numbers(norm: &str) -> Vec<String> {
    let mut nums = Vec::new();
    for tok in norm.split_whitespace() {
        if tok.bytes().all(|b| b.is_ascii_digit()) {
            nums.push(tok.to_string());
        } else {
            let tail_digits: String = tok
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if !tail_digits.is_empty() {
                nums.push(tail_digits);
            }
        }
    }
    nums
}

/// Forma singular canônica para casamento de singular/plural (e índice invertido).
fn singular_stem(tok: &str) -> String {
    let len = tok.len();
    if tok.is_ascii() && len >= 4 {
        if let Some(base) = tok.strip_suffix("ies") {
            if base.len() >= 2 {
                return format!("{base}y");
            }
        }
        if let Some(base) = tok.strip_suffix("ais") {
            if base.len() >= 2 {
                return format!("{base}al");
            }
        }
        if let Some(base) = tok.strip_suffix("oes") {
            if base.len() >= 2 {
                return format!("{base}ao");
            }
        }
        if let Some(base) = tok.strip_suffix("es") {
            if base.len() >= 3
                && (base.ends_with('r')
                    || base.ends_with('z')
                    || base.ends_with('n')
                    || base.ends_with('l')
                    || base.ends_with("ss"))
            {
                return base.to_string();
            }
        }
        if let Some(base) = tok.strip_suffix('s') {
            if base.len() >= 3 && !base.ends_with('s') {
                return base.to_string();
            }
        }
    }
    tok.to_string()
}

fn is_singular_plural(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if a.chars().count() < 4 || b.chars().count() < 4 {
        return false;
    }
    singular_stem(a) == singular_stem(b)
}

/// Verifica se dois nomes normalizados são compatíveis para casamento aproximado (evita falsos
/// positivos como "Aurora RJ" <-> "Aurora SP", "ARENA" <-> "ARENA 2", "Canal Desconhecido" <->
/// "Canal Conhecido") e calcula o score combinado.
pub fn conservative_similarity(a: &str, b: &str) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    if a == b {
        return Some(1.0);
    }
    // 1) Números diferentes vetam o casamento aproximado ("ARENA" vs "ARENA 2", "Quadra 2" vs "Quadra 3")
    if extract_numbers(a) != extract_numbers(b) {
        return None;
    }
    let ta: Vec<&str> = a.split_whitespace().collect();
    let tb: Vec<&str> = b.split_whitespace().collect();

    // 2) Tokens diferenciadores de região/variante presentes em apenas um dos lados vetam
    for tok in &ta {
        if DISTINGUISHING_TOKENS.contains(tok) && !tb.contains(tok) {
            return None;
        }
    }
    for tok in &tb {
        if DISTINGUISHING_TOKENS.contains(tok) && !ta.contains(tok) {
            return None;
        }
    }

    // 3) Casamento 1-a-1 de tokens: exige igualdade exata ou variação singular/plural;
    //    palavras diferentes nunca casam por Jaccard parcial.
    let mut used_b = vec![false; tb.len()];
    let mut matched_weight = 0.0f64;
    for &wa in &ta {
        if let Some(j) = tb.iter().enumerate().position(|(j, &wb)| !used_b[j] && wb == wa) {
            used_b[j] = true;
            matched_weight += 1.0;
            continue;
        }
        let j = tb
            .iter()
            .enumerate()
            .position(|(j, &wb)| !used_b[j] && is_singular_plural(wa, wb))?;
        used_b[j] = true;
        matched_weight += 0.92;
    }
    // Qualquer token curto não casado em `b` também veta
    for (j, &wb) in tb.iter().enumerate() {
        if !used_b[j] && wb.chars().count() < 4 {
            return None;
        }
    }

    let union_tokens = (ta.len() + tb.len()) as f64 - matched_weight;
    if union_tokens <= 0.0 {
        return None;
    }
    let token_score = matched_weight / union_tokens;
    let tri_score = jaccard(a, b);
    if token_score >= FUZZY_THRESHOLD && tri_score >= 0.72 {
        Some((token_score + tri_score) * 0.5)
    } else {
        None
    }
}

/// Canal declarado no EPG, reduzido ao necessário para o casamento.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpgChannel {
    pub id: String,
    pub display_names: Vec<String>,
    /// Número de programas futuros (desempate).
    pub future_programs: usize,
}

impl From<&crate::xmltv::XmltvChannel> for EpgChannel {
    fn from(c: &crate::xmltv::XmltvChannel) -> Self {
        Self {
            id: c.id.clone(),
            display_names: c.display_names.clone(),
            future_programs: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    TvgId,
    Name,
    Fuzzy,
}

/// Regra exata que produziu o casamento canal ↔ EPG (em ordem decrescente de confiança).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchRule {
    Manual,
    TvgIdExact,
    TvgIdNormalized,
    XtreamStreamId,
    NameExact,
    NameStripped,
    Fuzzy,
}

impl MatchRule {
    pub fn kind(self) -> MatchKind {
        match self {
            MatchRule::Manual | MatchRule::TvgIdExact | MatchRule::TvgIdNormalized | MatchRule::XtreamStreamId => {
                MatchKind::TvgId
            }
            MatchRule::NameExact | MatchRule::NameStripped => MatchKind::Name,
            MatchRule::Fuzzy => MatchKind::Fuzzy,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            MatchRule::Manual => "manual",
            MatchRule::TvgIdExact => "tvg_id_exact",
            MatchRule::TvgIdNormalized => "tvg_id_normalized",
            MatchRule::XtreamStreamId => "xtream_stream_id",
            MatchRule::NameExact => "name_exact",
            MatchRule::NameStripped => "name_stripped",
            MatchRule::Fuzzy => "fuzzy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMatch {
    pub channel_id: String,
    pub epg_id: String,
    pub kind: MatchKind,
    pub rule: MatchRule,
    /// Deslocamento em segundos extraído de `+1`/`+2` quando o canal tem timeshift e a grade EPG não.
    pub timeshift_secs: i64,
}

/// Origem de uma fonte de EPG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpgSourceOrigin {
    Manual,
    AutoPlaylist,
}

/// Configuração e estatísticas de uma fonte de EPG (múltiplas fontes com prioridade).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EpgSourceConfig {
    pub id: String,
    pub name: String,
    pub url: String,
    pub origin: EpgSourceOrigin,
    pub enabled: bool,
    /// Deslocamento manual por fonte em minutos (−720..=+840, passos de 30 min).
    pub offset_minutes: i32,
    pub last_loaded_at: Option<i64>,
    pub channel_count: u64,
    pub programme_count: u64,
    pub last_error: Option<String>,
    /// Painel (host e usuário em hash) de onde veio um guia derivado; só ele pode casar por id de stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
}

impl Default for EpgSourceConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            url: String::new(),
            origin: EpgSourceOrigin::Manual,
            enabled: true,
            offset_minutes: 0,
            last_loaded_at: None,
            channel_count: 0,
            programme_count: 0,
            last_error: None,
            panel: None,
        }
    }
}

/// Vínculo manual escolhido pelo usuário para um canal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualEpgBinding {
    pub epg_id: String,
    #[serde(default)]
    pub source_id: Option<String>,
}

/// Limita o deslocamento de fuso da fonte a `[-12h, +14h]` em passos de 30 min.
pub fn clamp_epg_offset_minutes(minutes: i32) -> i32 {
    let rounded = ((minutes as f64) / 30.0).round() as i32 * 30;
    rounded.clamp(-720, 840)
}

/// Candidato de canal EPG para a busca manual ("Escolher programação deste canal").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpgChannelCandidate {
    pub epg_id: String,
    pub display_name: String,
    pub source_id: Option<String>,
    pub source_name: Option<String>,
    pub future_programs: usize,
    pub score: f64,
}

/// Lista canais do EPG ranqueados por semelhança com o canal (ou filtrados por `query`).
pub fn search_epg_channels(
    channel: &Channel,
    query: Option<&str>,
    epg: &[(Option<&str>, Option<&str>, &EpgChannel)],
    limit: usize,
) -> Vec<EpgChannelCandidate> {
    let ch_norm = normalize(&channel.name);
    let ch_fold = fold(&channel.name);
    let ch_tvg_norm = channel
        .tvg_id
        .as_deref()
        .map(normalize_tvg_id)
        .unwrap_or_default();
    let ch_tokens: HashSet<&str> = ch_norm.split_whitespace().collect();
    let q_fold = query.map(fold).unwrap_or_default();
    let q_norm = query.map(normalize).unwrap_or_default();
    let q_tokens: Vec<&str> = q_fold.split_whitespace().collect();

    let mut scored: Vec<EpgChannelCandidate> = Vec::new();
    for &(source_id, source_name, e) in epg {
        let primary_name = e
            .display_names
            .first()
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&e.id);

        // Pré-filtro rápido quando há busca digitada: evita `normalize` + `jaccard` no catálogo inteiro.
        let mut q_best = 0.0f64;
        if !q_fold.is_empty() {
            let mut matched_fast = false;
            for name in e.display_names.iter().chain(std::iter::once(&e.id)) {
                let nf = fold(name);
                if nf == q_fold {
                    q_best = q_best.max(1.0);
                    matched_fast = true;
                } else if nf.starts_with(&q_fold) {
                    q_best = q_best.max(0.92);
                    matched_fast = true;
                } else if nf.contains(&q_fold) {
                    q_best = q_best.max(0.84);
                    matched_fast = true;
                } else if !q_tokens.is_empty() && q_tokens.iter().all(|t| nf.contains(t)) {
                    q_best = q_best.max(0.76);
                    matched_fast = true;
                }
            }
            if !matched_fast {
                if !q_norm.is_empty() {
                    for name in e.display_names.iter().chain(std::iter::once(&e.id)) {
                        let nn = normalize(name);
                        if nn == q_norm {
                            q_best = q_best.max(1.0);
                        } else if !nn.is_empty()
                            && (nn.len() as isize - q_norm.len() as isize).abs() <= 12
                        {
                            let j = jaccard(&q_norm, &nn);
                            if j >= 0.45 {
                                q_best = q_best.max(j * 0.7);
                            }
                        }
                    }
                }
                if q_best <= 0.0 {
                    continue;
                }
            }
        }

        let mut base_sim = 0.0f64;
        if !ch_tvg_norm.is_empty() && normalize_tvg_id(&e.id) == ch_tvg_norm {
            base_sim = 1.0;
        }
        for name in e.display_names.iter().chain(std::iter::once(&e.id)) {
            let nf = fold(name);
            if nf == ch_fold {
                base_sim = base_sim.max(0.98);
                continue;
            }
            let nn = normalize(name);
            if !nn.is_empty() && nn == ch_norm {
                base_sim = base_sim.max(0.95);
            } else if !nn.is_empty()
                && !ch_norm.is_empty()
                && (nn.split_whitespace().any(|t| ch_tokens.contains(t))
                    || epg.len() <= 250)
            {
                base_sim = base_sim.max(jaccard(&ch_norm, &nn) * 0.9);
            }
        }

        let score = if q_fold.is_empty() {
            base_sim + if e.future_programs > 0 { 0.05 } else { 0.0 }
        } else {
            q_best + base_sim * 0.1 + if e.future_programs > 0 { 0.02 } else { 0.0 }
        };

        scored.push(EpgChannelCandidate {
            epg_id: e.id.clone(),
            display_name: primary_name.to_string(),
            source_id: source_id.map(str::to_string),
            source_name: source_name.map(str::to_string),
            future_programs: e.future_programs,
            score,
        });
    }

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.future_programs.cmp(&a.future_programs))
            .then_with(|| a.display_name.cmp(&b.display_name))
    });
    scored.truncate(limit);
    scored
}

/// Calcula o deslocamento de timeshift compatível entre canal (`ch_ts`) e EPG (`epg_ts`).
/// Devolve `None` quando são incompatíveis (ex.: canal sem `+1` tentando casar com EPG `+1`,
/// ou `+1` tentando casar com `+2`).
fn compatible_timeshift(ch_ts: i64, epg_ts: i64) -> Option<i64> {
    if ch_ts == epg_ts {
        Some(0)
    } else if ch_ts > 0 && epg_ts == 0 {
        Some(ch_ts)
    } else {
        None
    }
}

struct EntryToken {
    raw: String,
    stem: String,
    char_len: usize,
    is_distinguishing: bool,
}

struct FuzzyEntry {
    epg_idx: usize,
    norm: String,
    epg_ts: i64,
    num_sig: Vec<String>,
    char_len: usize,
    tokens: Vec<EntryToken>,
    has_distinguishing: bool,
    trigrams: Vec<u64>,
}

fn build_tokens(norm: &str) -> (Vec<EntryToken>, bool) {
    let mut tokens = Vec::with_capacity(6);
    let mut has_dist = false;
    for w in norm.split_whitespace() {
        let is_dist = DISTINGUISHING_TOKENS.contains(&w);
        has_dist |= is_dist;
        tokens.push(EntryToken {
            raw: w.to_string(),
            stem: singular_stem(w),
            char_len: w.chars().count(),
            is_distinguishing: is_dist,
        });
    }
    (tokens, has_dist)
}

fn conservative_similarity_entry(
    cand_norm: &str,
    cand_tokens: &[EntryToken],
    cand_has_dist: bool,
    cand_trigrams: &mut Option<Vec<u64>>,
    entry: &FuzzyEntry,
) -> Option<f64> {
    if cand_norm == entry.norm {
        return Some(1.0);
    }
    let tb = &entry.tokens;
    if cand_tokens.is_empty() || tb.is_empty() {
        return None;
    }
    if cand_has_dist {
        for ct in cand_tokens {
            if ct.is_distinguishing && !tb.iter().any(|et| et.raw == ct.raw) {
                return None;
            }
        }
    }
    if entry.has_distinguishing {
        for et in tb {
            if et.is_distinguishing && !cand_tokens.iter().any(|ct| ct.raw == et.raw) {
                return None;
            }
        }
    }

    let mut used_mask: u64 = 0;
    let mut used_vec: Vec<bool> = Vec::new();
    if tb.len() > 64 {
        used_vec.resize(tb.len(), false);
    }
    let is_used = |j: usize, mask: u64, vec: &[bool]| -> bool {
        if vec.is_empty() {
            (mask & (1u64 << j)) != 0
        } else {
            vec[j]
        }
    };
    let set_used = |j: usize, mask: &mut u64, vec: &mut Vec<bool>| {
        if vec.is_empty() {
            *mask |= 1u64 << j;
        } else {
            vec[j] = true;
        }
    };

    let mut matched_weight = 0.0f64;
    for ct in cand_tokens {
        if let Some(j) = tb
            .iter()
            .enumerate()
            .position(|(j, et)| !is_used(j, used_mask, &used_vec) && et.raw == ct.raw)
        {
            set_used(j, &mut used_mask, &mut used_vec);
            matched_weight += 1.0;
            continue;
        }
        let j = tb.iter().enumerate().position(|(j, et)| {
            !is_used(j, used_mask, &used_vec)
                && ct.char_len >= 4
                && et.char_len >= 4
                && ct.stem == et.stem
        })?;
        set_used(j, &mut used_mask, &mut used_vec);
        matched_weight += 0.92;
    }

    for (j, et) in tb.iter().enumerate() {
        if !is_used(j, used_mask, &used_vec) && et.char_len < 4 {
            return None;
        }
    }

    let union_tokens = (cand_tokens.len() + tb.len()) as f64 - matched_weight;
    if union_tokens <= 0.0 {
        return None;
    }
    let token_score = matched_weight / union_tokens;
    if token_score < FUZZY_THRESHOLD {
        return None;
    }
    let tri_a = cand_trigrams.get_or_insert_with(|| sorted_trigrams(cand_norm));
    let tri_score = jaccard_sorted(tri_a, &entry.trigrams);
    if tri_score >= 0.72 {
        Some((token_score + tri_score) * 0.5)
    } else {
        None
    }
}

#[derive(Clone)]
struct NameTarget {
    idx: usize,
    epg_ts: i64,
}

fn country_tags(s: &str) -> HashSet<&'static str> {
    fold(s).split_whitespace().filter_map(|word| match word {
        "br" | "bra" | "brasil" | "brazil" => Some("br"),
        "pt" | "portugal" => Some("pt"),
        "us" | "usa" | "america" => Some("us"),
        "uk" | "gb" | "britain" => Some("uk"),
        "es" | "esp" | "espanha" | "espana" => Some("es"),
        "fr" | "france" | "franca" => Some("fr"),
        "ger" | "germany" | "deutschland" | "alemanha" => Some("de"),
        "italia" | "italy" => Some("it"),
        "mx" | "mexico" => Some("mx"),
        "latino" | "latam" | "latina" => Some("latam"),
        "en" | "eng" | "english" | "ingles" => Some("en"),
        _ => None,
    }).collect()
}

/// Índice reutilizável sobre os canais de uma fonte de EPG.
/// Permite casar lotes em fatias (≤ 16 ms) ou canais isolados em O(1)/O(log N) sem reconstruir o índice.
pub struct EpgIndex {
    epg_ids: Vec<String>,
    countries: Vec<HashSet<&'static str>>,
    future_programs: Vec<usize>,
    epg_timeshift_secs: Vec<i64>,
    by_id_exact: HashMap<String, usize>,
    by_id_norm: HashMap<String, Option<usize>>,
    by_name_exact: HashMap<String, Vec<(usize, i64)>>,
    by_name_stripped: HashMap<String, Vec<NameTarget>>,
    by_name_compact: HashMap<String, Vec<NameTarget>>,
    entries: Vec<FuzzyEntry>,
    stem_postings: HashMap<String, Vec<u32>>,
    /// Painel do guia derivado: o casamento por id de stream só vale para canais desse painel.
    panel: Option<String>,
}

impl EpgIndex {
    pub fn new(epg: &[EpgChannel]) -> Self {
        let mut idx = Self::with_capacity(epg.len());
        idx.add_range(epg, 0, epg.len());
        idx
    }

    /// Cria um índice vazio para construção em lotes.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            epg_ids: Vec::with_capacity(capacity),
            countries: Vec::with_capacity(capacity),
            future_programs: Vec::with_capacity(capacity),
            epg_timeshift_secs: Vec::with_capacity(capacity),
            by_id_exact: HashMap::with_capacity(capacity),
            by_id_norm: HashMap::with_capacity(capacity),
            by_name_exact: HashMap::with_capacity(capacity * 2),
            by_name_stripped: HashMap::with_capacity(capacity * 2),
            by_name_compact: HashMap::with_capacity(capacity),
            entries: Vec::with_capacity(capacity * 2),
            stem_postings: HashMap::with_capacity(capacity * 2),
            panel: None,
        }
    }

    pub fn set_panel(&mut self, panel: Option<String>) {
        self.panel = panel;
    }

    /// Acrescenta canais em ordem, usando o conjunto completo para desempates.
    pub fn add_range(&mut self, epg: &[EpgChannel], start: usize, limit: usize) {
        let better = |epg: &[EpgChannel], a: usize, b: usize| {
            epg[a].future_programs > epg[b].future_programs
        };

        for (offset, e) in epg[start..start.saturating_add(limit).min(epg.len())].iter().enumerate() {
            let i = start + offset;
            let mut seen_fuzzy: HashSet<(usize, String, i64)> = HashSet::new();
            self.epg_ids.push(e.id.clone());
            let mut countries = country_tags(&e.id);
            for name in &e.display_names { countries.extend(country_tags(name)); }
            self.countries.push(countries);
            self.future_programs.push(e.future_programs);
            let epg_id_ts = std::iter::once(e.id.as_str())
                .chain(e.display_names.iter().map(String::as_str))
                .map(extract_timeshift_secs)
                .find(|&ts| ts > 0)
                .unwrap_or(0);
            self.epg_timeshift_secs.push(epg_id_ts);

            match self.by_id_exact.get(&e.id) {
                Some(&cur) if !better(epg, i, cur) => {}
                _ => {
                    self.by_id_exact.insert(e.id.clone(), i);
                }
            }
            let tid_norm = normalize_tvg_id(&e.id);
            if !tid_norm.is_empty() {
                match self.by_id_norm.get_mut(&tid_norm) {
                    Some(slot @ Some(_)) if slot.is_some_and(|cur| epg[cur].id != e.id) => *slot = None,
                    Some(_) => {}
                    None => { self.by_id_norm.insert(tid_norm, Some(i)); }
                }
            }

            for n in e.display_names.iter().chain(std::iter::once(&e.id)) {
                let epg_ts = extract_timeshift_secs(n);
                let exact = fold(n);
                if !exact.is_empty() {
                    let targets = self.by_name_exact.entry(exact.clone()).or_default();
                    if !targets.contains(&(i, epg_ts)) { targets.push((i, epg_ts)); }
                }

                let norm = normalize(n);
                if norm.is_empty() {
                    continue;
                }
                let targets = self.by_name_stripped.entry(norm.clone()).or_default();
                if !targets.iter().any(|t| t.idx == i && t.epg_ts == epg_ts) {
                    targets.push(NameTarget {
                        idx: i,
                        epg_ts,
                    });
                }

                let compact: String = norm.chars().filter(|c| *c != ' ').collect();
                if compact.chars().count() >= 4 {
                    let ctargets = self.by_name_compact.entry(compact).or_default();
                    if !ctargets.iter().any(|t| t.idx == i && t.epg_ts == epg_ts) {
                        ctargets.push(NameTarget {
                            idx: i,
                            epg_ts,
                        });
                    }
                }

                if seen_fuzzy.insert((i, norm.clone(), epg_ts)) {
                    let eid = self.entries.len() as u32;
                    let num_sig = extract_numbers(&norm);
                    let char_len = norm.chars().count();
                    let (tokens, has_distinguishing) = build_tokens(&norm);
                    let trigrams = sorted_trigrams(&norm);
                    let mut stems: Vec<String> = tokens.iter().map(|t| t.stem.clone()).collect();
                    stems.sort();
                    stems.dedup();
                    for stem in stems {
                        self.stem_postings.entry(stem).or_default().push(eid);
                    }
                    self.entries.push(FuzzyEntry {
                        epg_idx: i,
                        norm,
                        epg_ts,
                        num_sig,
                        char_len,
                        tokens,
                        has_distinguishing,
                        trigrams,
                    });
                }
            }
        }
    }

    pub fn match_one(
        &self,
        ch: &Channel,
        manual_overrides: &HashMap<String, String>,
    ) -> Option<ChannelMatch> {
        let ch_ts = extract_timeshift_secs(&ch.name);
        let mk = |idx: usize, rule: MatchRule, timeshift_secs: i64| ChannelMatch {
            channel_id: ch.id.clone(),
            epg_id: self.epg_ids[idx].clone(),
            kind: rule.kind(),
            rule,
            timeshift_secs,
        };

        // 0) vínculo manual
        if let Some(target_id) = manual_overrides.get(&ch.id) {
            if let Some(&i) = self.by_id_exact.get(target_id) {
                return Some(mk(i, MatchRule::Manual, 0));
            }
        }

        // 1) tvg-id exato
        if let Some(tid) = ch.tvg_id.as_deref().filter(|t| !t.is_empty()) {
            if let Some(&i) = self.by_id_exact.get(tid) {
                let ts = if self.epg_timeshift_secs[i] == 0 {
                    ch_ts
                } else {
                    0
                };
                return Some(mk(i, MatchRule::TvgIdExact, ts));
            }
            // 2) tvg-id normalizado
            let tid_norm = normalize_tvg_id(tid);
            if !tid_norm.is_empty() {
                if matches!(self.by_id_norm.get(&tid_norm), Some(None)) { return None; }
                if let Some(Some(i)) = self.by_id_norm.get(&tid_norm).copied() {
                    let ts = if self.epg_timeshift_secs[i] == 0 {
                        ch_ts
                    } else {
                        0
                    };
                    return Some(mk(i, MatchRule::TvgIdNormalized, ts));
                }
            }
        }

        // 3) identificador numérico de um stream Xtream, só contra o guia derivado do MESMO painel.
        if let (Some(panel), Some((channel_panel, stream_id))) = (self.panel.as_deref(), crate::m3u::xtream_stream_ref(&ch.url)) {
            if panel == channel_panel {
                if let Some(&i) = self.by_id_exact.get(&stream_id) {
                    let ts = if self.epg_timeshift_secs[i] == 0 { ch_ts } else { 0 };
                    return Some(mk(i, MatchRule::XtreamStreamId, ts));
                }
            }
        }

        let raw_names: Vec<&str> = [ch.tvg_name.as_deref(), Some(ch.name.as_str())]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect();

        // 3) nome normalizado exato (`fold`)
        let mut exact_cands: Vec<String> = Vec::with_capacity(2);
        for n in &raw_names {
            let f = fold(n);
            if !f.is_empty() && !exact_cands.contains(&f) {
                exact_cands.push(f);
            }
        }
        let choose = |mut candidates: Vec<(usize, i64)>| -> Result<Option<(usize, i64)>, ()> {
            let mut best: Option<(usize, i64)> = None;
            let mut ambiguous = false;
            // Candidatos sem programação futura só participam se nenhum outro tiver guia.
            if candidates.iter().any(|&(idx, _)| self.future_programs[idx] > 0) {
                candidates.retain(|&(idx, _)| self.future_programs[idx] > 0);
            }
            let mut group = ch.group.as_deref().map(country_tags).unwrap_or_default();
            group.extend(country_tags(&ch.name));
            if let Some(name) = ch.tvg_name.as_deref() { group.extend(country_tags(name)); }
            let rank = |idx: usize, delta: i64| (delta == 0, !group.is_disjoint(&self.countries[idx]));
            for (idx, delta) in candidates {
                match best {
                    None => best = Some((idx, delta)),
                    Some((old_idx, old_delta)) if rank(idx, delta) > rank(old_idx, old_delta) => {
                        best = Some((idx, delta)); ambiguous = false;
                    }
                    Some((old_idx, old_delta)) if rank(idx, delta) == rank(old_idx, old_delta)
                        && self.epg_ids[idx] != self.epg_ids[old_idx] => ambiguous = true,
                    _ => {}
                }
            }
            if ambiguous { Err(()) } else { Ok(best) }
        };
        let exact_match = choose(exact_cands
            .iter()
            .filter_map(|c| self.by_name_exact.get(c))
            .flatten()
            .filter_map(|&(i, epg_ts)| compatible_timeshift(ch_ts, epg_ts).map(|d| (i, d)))
            .collect());

        // 4) nome normalizado sem prefixos/sufixos
        let mut norm_cands: Vec<String> = Vec::with_capacity(2);
        for n in &raw_names {
            let norm = normalize(n);
            if !norm.is_empty() && !norm_cands.contains(&norm) {
                norm_cands.push(norm);
            }
        }
        let stripped_match = choose(norm_cands
            .iter()
            .filter_map(|c| self.by_name_stripped.get(c))
            .flatten()
            .filter_map(|t| compatible_timeshift(ch_ts, t.epg_ts).map(|d| (t.idx, d)))
            .collect());

        let exact_match = match exact_match { Ok(value) => value, Err(()) => return None };
        let stripped_match = match stripped_match { Ok(value) => value, Err(()) if exact_match.is_some() => None, Err(()) => return None };

        match (exact_match, stripped_match) {
            (Some((ei, ed)), Some((si, sd))) => {
                if ed == 0 && sd != 0 {
                    return Some(mk(ei, MatchRule::NameExact, ed));
                } else if (sd == 0 && ed != 0) || self.future_programs[si] > self.future_programs[ei] {
                    return Some(mk(si, MatchRule::NameStripped, sd));
                } else {
                    return Some(mk(ei, MatchRule::NameExact, ed));
                }
            }
            (Some((ei, ed)), None) => return Some(mk(ei, MatchRule::NameExact, ed)),
            (None, Some((si, sd))) => return Some(mk(si, MatchRule::NameStripped, sd)),
            (None, None) => {}
        }

        // Forma compacta sem espaços (ex.: "AuroraNews" <-> "Aurora News")
        let compact_matches = norm_cands.iter().flat_map(|c| {
            let compact: String = c.chars().filter(|ch| *ch != ' ').collect();
            if compact.chars().count() < 4 {
                return Vec::new();
            }
            self.by_name_compact
                .get(&compact).into_iter().flatten()
                .filter_map(|t| compatible_timeshift(ch_ts, t.epg_ts).map(|d| (t.idx, d)))
                .collect::<Vec<_>>()
        }).collect();
        match choose(compact_matches) {
            Ok(Some((i, d))) => return Some(mk(i, MatchRule::NameStripped, d)),
            Err(()) => return None,
            Ok(None) => {}
        }

        // 5) similaridade conservadora usando índice invertido de stems (rarest-first) com corte
        //    e tokens/trigramas pré-computados no índice (zero alocações no laço de candidatos).
        const MAX_FUZZY_CANDIDATES: usize = 64;
        let mut best: Option<(f64, usize, i64)> = None;
        let mut ambiguous_fuzzy = false;
        for c in &norm_cands {
            let (cand_tokens, cand_has_dist) = build_tokens(c);
            if cand_tokens.is_empty() {
                continue;
            }
            let mut stems: Vec<&str> = cand_tokens.iter().map(|t| t.stem.as_str()).collect();
            stems.sort_unstable();
            stems.dedup();
            let mut lists: Vec<&[u32]> = Vec::with_capacity(stems.len());
            let mut missing = false;
            for st in &stems {
                match self.stem_postings.get(*st) {
                    Some(v) if !v.is_empty() => lists.push(v.as_slice()),
                    _ => {
                        missing = true;
                        break;
                    }
                }
            }
            if missing {
                continue;
            }
            lists.sort_by_key(|l| l.len());
            let ch_nums = extract_numbers(c);
            let ch_len = c.chars().count();
            let cand_tok_len = cand_tokens.len();
            let mut cand_trigrams: Option<Vec<u64>> = None;

            // Intersecta a partir do stem mais raro com corte estrito de candidatos
            let mut checked = 0usize;
            'cand: for &eid in lists[0] {
                let entry = &self.entries[eid as usize];
                if entry.tokens.len() * 4 > cand_tok_len * 5
                    || cand_tok_len * 4 > entry.tokens.len() * 5
                {
                    continue;
                }
                if entry.num_sig != ch_nums {
                    continue;
                }
                let Some(ts_delta) = compatible_timeshift(ch_ts, entry.epg_ts) else {
                    continue;
                };
                if entry.char_len * 10 < ch_len * 7 || ch_len * 10 < entry.char_len * 7 {
                    continue;
                }
                for other in &lists[1..] {
                    if other.binary_search(&eid).is_err() {
                        continue 'cand;
                    }
                }
                checked += 1;
                if checked > MAX_FUZZY_CANDIDATES {
                    break;
                }
                let Some(score) = conservative_similarity_entry(
                    c,
                    &cand_tokens,
                    cand_has_dist,
                    &mut cand_trigrams,
                    entry,
                ) else {
                    continue;
                };
                let idx = entry.epg_idx;
                let take = match best {
                    None => true,
                    Some((bs, bi, bd)) => {
                        (ts_delta == 0 && bd != 0)
                            || (ts_delta == bd
                                && (score > bs + 1e-12
                                    || ((score - bs).abs() <= 1e-12
                                        && (self.future_programs[idx] > self.future_programs[bi]
                                            || (self.future_programs[idx]
                                                == self.future_programs[bi]
                                                && idx < bi)))))
                    }
                };
                if take {
                    ambiguous_fuzzy = best.is_some_and(|(bs, bi, bd)| ts_delta == bd && (score - bs).abs() <= 1e-12 && self.epg_ids[idx] != self.epg_ids[bi]);
                    best = Some((score, idx, ts_delta));
                } else if let Some((bs, bi, bd)) = best {
                    if ts_delta == bd && (score - bs).abs() <= 1e-12 && self.epg_ids[idx] != self.epg_ids[bi] { ambiguous_fuzzy = true; }
                }
            }
        }
        if ambiguous_fuzzy { None } else { best.map(|(_, i, d)| mk(i, MatchRule::Fuzzy, d)) }
    }

    pub fn match_batch(
        &self,
        channels: &[Channel],
        manual_overrides: &HashMap<String, String>,
    ) -> Vec<ChannelMatch> {
        let mut out = Vec::with_capacity(channels.len());
        for ch in channels {
            if let Some(m) = self.match_one(ch, manual_overrides) {
                out.push(m);
            }
        }
        out
    }
}

/// Casa canais com canais de EPG seguindo a ordem estrita de regras:
/// 0) vínculo manual (se fornecido),
/// 1) `tvg-id` exato,
/// 2) `tvg-id` normalizado,
/// 3) nome normalizado exato (`fold`),
/// 4) nome normalizado sem prefixos/sufixos (`normalize` e forma sem espaços),
/// 5) similaridade conservadora (`conservative_similarity`).
pub fn match_channels(channels: &[Channel], epg: &[EpgChannel]) -> Vec<ChannelMatch> {
    match_channels_with_overrides(channels, epg, &HashMap::new())
}

pub fn match_channels_with_overrides(
    channels: &[Channel],
    epg: &[EpgChannel],
    manual_overrides: &HashMap<String, String>,
) -> Vec<ChannelMatch> {
    if channels.is_empty() || epg.is_empty() {
        return Vec::new();
    }
    EpgIndex::new(epg).match_batch(channels, manual_overrides)
}

/// Ordena por início, corta sobreposições e remove programas de duração ≤ 0.
pub fn normalize_schedule(list: &mut Vec<Programme>) {
    list.sort_by_key(|p| p.start);
    let mut out: Vec<Programme> = Vec::with_capacity(list.len());
    for p in list.drain(..) {
        if p.stop <= p.start {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.stop > p.start {
                last.stop = p.start;
            }
            if last.stop <= last.start {
                out.pop();
            }
        }
        out.push(p);
    }
    *list = out;
}

/// Programa em exibição em `now` (grade ordenada e normalizada), por busca binária.
pub fn current_program(list: &[Programme], now: i64) -> Option<&Programme> {
    let idx = list.partition_point(|p| p.start <= now);
    let p = list.get(idx.checked_sub(1)?)?;
    (now < p.stop).then_some(p)
}

/// Próximo programa após `now`.
pub fn next_program(list: &[Programme], now: i64) -> Option<&Programme> {
    list.get(list.partition_point(|p| p.start <= now))
}

/// Progresso ρ ∈ [0,1] do programa em `now`.
pub fn progress(p: &Programme, now: i64) -> f64 {
    let dur = (p.stop - p.start) as f64;
    if dur <= 0.0 {
        return 0.0;
    }
    (((now - p.start) as f64) / dur).clamp(0.0, 1.0)
}

/// Programas que intersectam a janela `[from, to)` (grade ordenada e normalizada).
pub fn window(list: &[Programme], from: i64, to: i64) -> &[Programme] {
    let lo = list.partition_point(|p| p.stop <= from);
    let hi = list.partition_point(|p| p.start < to);
    if lo >= hi {
        &[]
    } else {
        &list[lo..hi]
    }
}

/// Aplica ajuste em horas (`tvg-shift` do canal + ajuste global do usuário) aos instantes UTC.
pub fn apply_shift(list: &mut [Programme], channel_shift_h: f64, global_shift_h: f64) {
    let delta = ((channel_shift_h + global_shift_h) * 3600.0).round() as i64;
    for p in list {
        p.start += delta;
        p.stop += delta;
    }
}

/// Instante de exibição: `t_utc + (s + g)·3600 + Δfuso(t_utc)`, com `tz_offset_at`
/// devolvendo o deslocamento do fuso do aparelho **naquele instante** (respeita horário de verão).
pub fn display_instant(
    t_utc: i64,
    channel_shift_h: f64,
    global_shift_h: f64,
    tz_offset_at: impl Fn(i64) -> i64,
) -> i64 {
    t_utc + ((channel_shift_h + global_shift_h) * 3600.0).round() as i64 + tz_offset_at(t_utc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_a4_normalize_basico() {
        assert_eq!(normalize("BR: Aurora HD"), "aurora");
        assert_eq!(normalize("|BR| São Paulo FHD +1"), "sao paulo");
        assert_eq!(normalize("BR | Aurora (Alt) H265"), "aurora");
        assert_eq!(normalize("012 - ESPORTES | Quadra 2 4K"), "quadra 2");
        assert_eq!(normalize("SP - Aurora"), "sp aurora");
        assert_eq!(normalize("BR | ARENA | 2"), "arena 2");
        assert_eq!(normalize("[ZETA 2] ZETA"), "zeta 2 zeta");
    }
}
