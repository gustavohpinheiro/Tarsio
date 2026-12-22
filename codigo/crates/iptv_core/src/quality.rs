// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Reconhecimento puro de selos de qualidade e idioma em títulos/grupos IPTV.
//!
//! Usado pelo núcleo WebAssembly (Tizen/web) e compartilhável com a casca Android.
//! Não altera o `id` nem o estado do item; apenas extrai selos e um título limpo para exibição.

use serde::Serialize;

/// Categoria visual do selo (permite estilização consistente entre plataformas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BadgeKind {
    Res4k,
    ResFhd,
    ResHd,
    ResSd,
    Hdr,
    Codec,
    Lang,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QualityBadge {
    pub label: &'static str,
    pub kind: BadgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QualityInfo {
    /// Nome limpo para exibição (sem as marcas reconhecidas; volta ao original se ficaria vazio).
    pub title: String,
    pub badges: Vec<QualityBadge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Res {
    Sd = 1,
    Hd = 2,
    Fhd = 3,
    Uhd4k = 4,
}

impl Res {
    fn badge(self) -> QualityBadge {
        match self {
            Res::Uhd4k => QualityBadge {
                label: "4K",
                kind: BadgeKind::Res4k,
            },
            Res::Fhd => QualityBadge {
                label: "FHD",
                kind: BadgeKind::ResFhd,
            },
            Res::Hd => QualityBadge {
                label: "HD",
                kind: BadgeKind::ResHd,
            },
            Res::Sd => QualityBadge {
                label: "SD",
                kind: BadgeKind::ResSd,
            },
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Extracted {
    res: Option<Res>,
    dv: bool,
    hdr: bool,
    hevc: bool,
    leg: bool,
    dub: bool,
    dual: bool,
}

impl Extracted {
    fn merge_from(&mut self, other: &Extracted) {
        if other.res.is_some() {
            self.res = other.res;
        }
        self.dv |= other.dv;
        self.hdr |= other.hdr;
        self.hevc |= other.hevc;
        self.leg |= other.leg;
        self.dub |= other.dub;
        self.dual |= other.dual;
    }

    fn has_lang(&self) -> bool {
        self.leg || self.dub || self.dual
    }

    fn any(&self) -> bool {
        self.res.is_some() || self.dv || self.hdr || self.hevc || self.has_lang()
    }
}

fn is_sep_char(c: char) -> bool {
    matches!(c, '|' | '/' | '·' | '•' | '-' | '–' | '—' | ':' | ',')
}

fn fold_upper(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ã' | 'â' | 'Á' | 'À' | 'Ã' | 'Â' => 'A',
            'é' | 'ê' | 'É' | 'Ê' => 'E',
            'í' | 'Í' => 'I',
            'ó' | 'õ' | 'ô' | 'Ó' | 'Õ' | 'Ô' => 'O',
            'ú' | 'ü' | 'Ú' | 'Ü' => 'U',
            'ç' | 'Ç' => 'C',
            _ => c.to_ascii_uppercase(),
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum MatchKind {
    Res(Res),
    Dv,
    Hdr,
    Hevc,
    Leg,
    Dub,
    Dual,
}

impl MatchKind {
    fn apply(self, e: &mut Extracted) {
        match self {
            MatchKind::Res(r) => {
                if e.res.is_none_or(|cur| r >= cur) {
                    e.res = Some(r);
                }
            }
            MatchKind::Dv => e.dv = true,
            MatchKind::Hdr => e.hdr = true,
            MatchKind::Hevc => e.hevc = true,
            MatchKind::Leg => e.leg = true,
            MatchKind::Dub => e.dub = true,
            MatchKind::Dual => e.dual = true,
        }
    }
}

/// Reconhece token simples ou par de tokens. Devolve `(MatchKind, tokens_consumidos, ambiguo)`.
/// Tokens ambíguos só valem dentro de `[]`/`()`, em grupo de categoria, em prefixo com `|` ou
/// na cauda de selos com título restante não vazio.
fn match_words(w1_raw: &str, w2_raw: Option<&str>, allow_bracket_l: bool) -> Option<(MatchKind, usize, bool)> {
    let w1_trim = w1_raw.trim_matches('.');
    let w1 = fold_upper(w1_trim);
    let w2 = w2_raw.map(|x| fold_upper(x.trim_matches('.')));

    if let Some(ref second) = w2 {
        match (w1.as_str(), second.as_str()) {
            ("ULTRA", "HD") => return Some((MatchKind::Res(Res::Uhd4k), 2, false)),
            ("FULL", "HD") => return Some((MatchKind::Res(Res::Fhd), 2, false)),
            ("DOLBY", "VISION") => return Some((MatchKind::Dv, 2, false)),
            ("DUAL", "AUDIO") => return Some((MatchKind::Dual, 2, false)),
            ("HDR", "10") => return Some((MatchKind::Hdr, 2, false)),
            ("H", "265") => return Some((MatchKind::Hevc, 2, false)),
            _ => {}
        }
    }

    match w1.as_str() {
        "4K" | "UHD" | "ULTRAHD" | "2160P" | "3840X2160" => Some((MatchKind::Res(Res::Uhd4k), 1, false)),
        "FHD" | "FULLHD" | "1080P" => Some((MatchKind::Res(Res::Fhd), 1, false)),
        "720P" => Some((MatchKind::Res(Res::Hd), 1, false)),
        "480P" | "360P" => Some((MatchKind::Res(Res::Sd), 1, false)),
        "HD" => Some((MatchKind::Res(Res::Hd), 1, true)),
        "SD" => Some((MatchKind::Res(Res::Sd), 1, true)),
        "HDR10" | "HDR10+" => Some((MatchKind::Hdr, 1, false)),
        "HDR" => Some((MatchKind::Hdr, 1, true)),
        "DOLBYVISION" => Some((MatchKind::Dv, 1, false)),
        "DV" => Some((MatchKind::Dv, 1, true)),
        "HEVC" | "H265" | "H.265" | "X265" => Some((MatchKind::Hevc, 1, false)),
        "LEGENDADO" | "LEGENDADA" | "LEGENDADOS" | "LEGENDADAS" => Some((MatchKind::Leg, 1, true)),
        "DUBLADO" | "DUBLADA" | "DUBLADOS" | "DUBLADAS" => Some((MatchKind::Dub, 1, true)),
        "LEG" => Some((MatchKind::Leg, 1, true)),
        "DUB" => Some((MatchKind::Dub, 1, true)),
        "DUAL" => Some((MatchKind::Dual, 1, true)),
        "L" if allow_bracket_l => Some((MatchKind::Leg, 1, false)),
        _ => None,
    }
}

/// Tokeniza um trecho curto (usado dentro de colchetes).
fn tokenize_words_only(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        let ch = s[i..].chars().next().unwrap();
        let len = ch.len_utf8();
        if ch.is_alphanumeric() || ch == '+' || ch == '.' {
            let start = i;
            i += len;
            while i < bytes.len() {
                let c2 = s[i..].chars().next().unwrap();
                if !(c2.is_alphanumeric() || c2 == '+' || c2 == '.') {
                    break;
                }
                i += c2.len_utf8();
            }
            out.push(&s[start..i]);
        } else {
            i += len;
        }
    }
    out
}

/// Analisa o interior de `[...]` ou `(...)`. Só considera o bloco inteiro como selo se todas as
/// palavras dentro dele forem marcas válidas (evita capturar `(2020)` ou `(Parte 1)`).
fn parse_bracket_inner(inner: &str) -> Option<Extracted> {
    let words = tokenize_words_only(inner);
    if words.is_empty() {
        return None;
    }
    let mut out = Extracted::default();
    let mut wi = 0;
    while wi < words.len() {
        let w1 = words[wi];
        let w2 = words.get(wi + 1).copied();
        if let Some((mk, used, _)) = match_words(w1, w2, true) {
            mk.apply(&mut out);
            wi += used;
        } else {
            return None;
        }
    }
    if out.any() {
        Some(out)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
enum ItemTok {
    Word { start: usize, end: usize },
    MetaBracket { start: usize, end: usize, ext: Extracted },
    Sep { start: usize, end: usize },
    Space,
}

/// Encontra colchetes/parênteses que contêm SOMENTE selos válidos e tokeniza o restante inteiro
/// (tratando `(2020)` como palavra normal, nunca isolando palavras antes dele como cauda).
fn tokenize_unified(s: &str) -> Vec<ItemTok> {
    let mut meta_ranges: Vec<(usize, usize, Extracted)> = Vec::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'[' || b == b'(' {
            let close = if b == b'[' { b']' } else { b')' };
            if let Some(rel) = s[i + 1..].find(close as char) {
                let end = i + 1 + rel + 1;
                let inner = &s[i + 1..end - 1];
                if let Some(ext) = parse_bracket_inner(inner) {
                    meta_ranges.push((i, end, ext));
                    i = end;
                    continue;
                }
            }
        }
        i += s[i..].chars().next().unwrap().len_utf8();
    }

    let mut tokens = Vec::new();
    let mut mi = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        if mi < meta_ranges.len() && pos == meta_ranges[mi].0 {
            let (ms, me, ext) = meta_ranges[mi];
            tokens.push(ItemTok::MetaBracket { start: ms, end: me, ext });
            pos = me;
            mi += 1;
            continue;
        }
        let next_meta = meta_ranges.get(mi).map_or(bytes.len(), |m| m.0);
        let ch = s[pos..next_meta].chars().next().unwrap();
        let len = ch.len_utf8();
        if ch.is_whitespace() {
            let mut end = pos + len;
            while end < next_meta {
                let c2 = s[end..next_meta].chars().next().unwrap();
                if !c2.is_whitespace() {
                    break;
                }
                end += c2.len_utf8();
            }
            tokens.push(ItemTok::Space);
            pos = end;
        } else if is_sep_char(ch) {
            tokens.push(ItemTok::Sep { start: pos, end: pos + len });
            pos += len;
        } else if ch.is_alphanumeric() || ch == '+' || ch == '.' {
            let start = pos;
            pos += len;
            while pos < next_meta {
                let c2 = s[pos..next_meta].chars().next().unwrap();
                if !(c2.is_alphanumeric() || c2 == '+' || c2 == '.') {
                    break;
                }
                pos += c2.len_utf8();
            }
            tokens.push(ItemTok::Word { start, end: pos });
        } else {
            tokens.push(ItemTok::Sep { start: pos, end: pos + len });
            pos += len;
        }
    }
    tokens
}

fn clean_title_from_ranges(original: &str, mut removals: Vec<(usize, usize)>) -> String {
    if removals.is_empty() {
        return original.trim().to_string();
    }
    removals.sort_by_key(|r| r.0);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in removals {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    let mut buf = String::with_capacity(original.len());
    let mut pos = 0;
    for (s, e) in merged {
        if s > pos {
            buf.push_str(&original[pos..s]);
        }
        pos = e;
    }
    if pos < original.len() {
        buf.push_str(&original[pos..]);
    }

    let mut cleaned = buf.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let trimmed = cleaned
            .trim()
            .trim_start_matches(['|', '-', '–', '—', '·', '•', '/'])
            .trim_end_matches(['|', '-', '–', '—', '·', '•', '/', ':'])
            .trim()
            .to_string();
        if trimmed == cleaned {
            break;
        }
        cleaned = trimmed;
    }

    if cleaned.is_empty() {
        original.trim().to_string()
    } else {
        cleaned
    }
}

fn parse_text(s: &str, in_group: bool) -> (Extracted, String) {
    let tokens = tokenize_unified(s);
    if tokens.is_empty() {
        return (Extracted::default(), s.trim().to_string());
    }

    // Lista linear de elementos significativos (palavras e blocos meta), ignorando espaços e separadores.
    #[derive(Clone, Copy)]
    enum Entry {
        Word { tok_idx: usize, start: usize, end: usize },
        Meta { start: usize, end: usize, ext: Extracted },
    }
    let mut entries = Vec::new();
    for (ti, tok) in tokens.iter().enumerate() {
        match *tok {
            ItemTok::Word { start, end } => entries.push(Entry::Word { tok_idx: ti, start, end }),
            ItemTok::MetaBracket { start, end, ext } => entries.push(Entry::Meta { start, end, ext }),
            ItemTok::Sep { .. } | ItemTok::Space => {}
        }
    }

    // Casa palavras ou pares de palavras no fluxo completo.
    // Guarda `(entry_start, entry_end_excl, kind, amb, start_byte, end_byte)`.
    let mut word_matches: Vec<(usize, usize, MatchKind, bool, usize, usize)> = Vec::new();
    let mut ei = 0;
    while ei < entries.len() {
        match entries[ei] {
            Entry::Meta { .. } => {
                ei += 1;
            }
            Entry::Word { tok_idx, start, end } => {
                let w1 = &s[start..end];
                let w2 = match entries.get(ei + 1) {
                    Some(&Entry::Word { tok_idx: ti2, start: s2, end: e2 }) => {
                        let between = &tokens[tok_idx + 1..ti2];
                        let ok = between.iter().all(|t| matches!(t, ItemTok::Space) || matches!(t, ItemTok::Sep { start: ss, end: se } if &s[*ss..*se] == "-"));
                        if ok { Some((&s[s2..e2], e2)) } else { None }
                    }
                    _ => None,
                };
                if let Some((mk, used, amb)) = match_words(w1, w2.map(|x| x.0), false) {
                    let end_byte = if used == 2 { w2.unwrap().1 } else { end };
                    word_matches.push((ei, ei + used, mk, amb, start, end_byte));
                    ei += used;
                } else {
                    ei += 1;
                }
            }
        }
    }

    // Marca quais entradas são cauda de metadados (do fim para o início, atravessando palavras-selo e MetaBrackets).
    let mut is_tail_entry = vec![false; entries.len()];
    let mut cursor = entries.len();
    while cursor > 0 {
        if let Entry::Meta { .. } = entries[cursor - 1] {
            is_tail_entry[cursor - 1] = true;
            cursor -= 1;
            continue;
        }
        if let Some(&(ws, we, _, _, _, _)) = word_matches.iter().find(|m| m.1 == cursor) {
            for flag in &mut is_tail_entry[ws..we] {
                *flag = true;
            }
            cursor = ws;
        } else {
            break;
        }
    }

    // Prefixo explícito antes do primeiro `|` (ex.: "4K | Planeta Terra", "HD | Canal X").
    let mut is_prefix_entry = vec![false; entries.len()];
    if let Some(pipe_tok) = tokens.iter().position(|t| matches!(t, ItemTok::Sep { start, end } if &s[*start..*end] == "|")) {
        let prefix_count = entries
            .iter()
            .take_while(|e| match *e {
                Entry::Word { tok_idx, .. } => *tok_idx < pipe_tok,
                Entry::Meta { end, .. } => {
                    if let ItemTok::Sep { start: ps, .. } = tokens[pipe_tok] {
                        *end <= ps
                    } else {
                        false
                    }
                }
            })
            .count();
        if prefix_count > 0 && prefix_count < entries.len() {
            let mut covered = 0;
            while covered < prefix_count {
                if let Entry::Meta { .. } = entries[covered] {
                    covered += 1;
                } else if let Some(&(_, we, _, _, _, _)) = word_matches.iter().find(|m| m.0 == covered && m.1 <= prefix_count) {
                    covered = we;
                } else {
                    break;
                }
            }
            if covered == prefix_count {
                for flag in &mut is_prefix_entry[0..prefix_count] {
                    *flag = true;
                }
            }
        }
    }

    // Verifica se há pelo menos uma palavra de título não removida quando há marcas fora de colchetes.
    let mut covered_entry = vec![false; entries.len()];
    for (idx, e) in entries.iter().enumerate() {
        if matches!(e, Entry::Meta { .. }) {
            covered_entry[idx] = true;
        }
    }
    for &(ws, we, _, amb, _, _) in &word_matches {
        if in_group || is_tail_entry[ws] || is_prefix_entry[ws] || !amb {
            for flag in &mut covered_entry[ws..we] {
                *flag = true;
            }
        }
    }
    let has_remaining_title_word = covered_entry.iter().any(|&c| !c);

    let mut out = Extracted::default();
    let mut removals: Vec<(usize, usize)> = Vec::new();
    for e in &entries {
        if let Entry::Meta { start, end, ext } = *e {
            out.merge_from(&ext);
            removals.push((start, end));
        }
    }

    for (ws, _we, mk, amb, sb, eb) in word_matches {
        let in_tail = is_tail_entry[ws];
        let in_prefix = is_prefix_entry[ws];
        if !in_group {
            if amb {
                // Token ambíguo no título: exige estar na cauda/prefixo com `|` E restar título real!
                if !((in_tail || in_prefix) && has_remaining_title_word) {
                    continue;
                }
            } else if !(in_tail || in_prefix) {
                // Token inequívoco (4K, 1080p, etc.) no meio do título: reconhece e limpa se restar título.
                if !has_remaining_title_word {
                    mk.apply(&mut out);
                    continue;
                }
            }
        }
        mk.apply(&mut out);
        if in_tail || in_prefix || (!amb && has_remaining_title_word) {
            removals.push((sb, eb));
        }
    }

    let title = clean_title_from_ranges(s, removals);
    (out, title)
}

/// Reconhece marcas de qualidade e idioma em `name` e opcionalmente em `group` (categoria).
/// Função pura: não modifica `id` nem estado de catálogo.
pub fn parse_quality(name: &str, group: Option<&str>) -> QualityInfo {
    let (name_ext, title) = parse_text(name, false);
    let group_ext = group
        .map(|g| parse_text(g, true).0)
        .unwrap_or_default();

    let res = name_ext.res.or(group_ext.res);
    let dv = name_ext.dv || group_ext.dv;
    let hdr = name_ext.hdr || group_ext.hdr;
    let hevc = name_ext.hevc || group_ext.hevc;
    let (leg, dub, dual) = if name_ext.has_lang() {
        (name_ext.leg, name_ext.dub, name_ext.dual)
    } else {
        (group_ext.leg, group_ext.dub, group_ext.dual)
    };

    let mut badges = Vec::new();
    if let Some(r) = res {
        badges.push(r.badge());
    }
    if dv {
        badges.push(QualityBadge {
            label: "DV",
            kind: BadgeKind::Hdr,
        });
    }
    if hdr {
        badges.push(QualityBadge {
            label: "HDR",
            kind: BadgeKind::Hdr,
        });
    }
    if hevc {
        badges.push(QualityBadge {
            label: "HEVC",
            kind: BadgeKind::Codec,
        });
    }
    if dual {
        badges.push(QualityBadge {
            label: "DUAL",
            kind: BadgeKind::Lang,
        });
    } else {
        if dub {
            badges.push(QualityBadge {
                label: "DUB",
                kind: BadgeKind::Lang,
            });
        }
        if leg {
            badges.push(QualityBadge {
                label: "LEG",
                kind: BadgeKind::Lang,
            });
        }
    }

    QualityInfo { title, badges }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(name: &str, group: Option<&str>) -> Vec<&'static str> {
        parse_quality(name, group)
            .badges
            .into_iter()
            .map(|b| b.label)
            .collect()
    }

    #[test]
    fn reconhece_resolucoes_hdr_codec_e_idiomas() {
        assert_eq!(labels("Horizonte Perdido 4K UHD HDR10", None), vec!["4K", "HDR"]);
        assert_eq!(labels("Cidade Invisível [FHD] [L]", None), vec!["FHD", "LEG"]);
        assert_eq!(labels("Operação Noturna (1080p) [DUB]", None), vec!["FHD", "DUB"]);
        assert_eq!(labels("Clássico da Tarde 720p Dual Áudio", None), vec!["HD", "DUAL"]);
        assert_eq!(labels("Canal Regional SD", None), vec!["SD"]);
        assert_eq!(labels("Planeta Azul 2160p Dolby Vision HEVC", None), vec!["4K", "DV", "HEVC"]);
        assert_eq!(labels("Série X [H.265] [LEGENDADO]", None), vec!["HEVC", "LEG"]);
        assert_eq!(labels("Desfile (480p) [DUBLADO]", None), vec!["SD", "DUB"]);
        assert_eq!(labels("Documentário FULL HD [HDR]", None), vec!["FHD", "HDR"]);
        assert_eq!(labels("Canal Esporte | FHD", None), vec!["FHD"]);
        assert_eq!(labels("4K | Planeta Terra", None), vec!["4K"]);
        assert_eq!(labels("Filme Ação (2020) [LEG]", None), vec!["LEG"]);
        assert_eq!(labels("Filme Ação - DUBLADOS", None), vec!["DUB"]);
        assert_eq!(labels("Filme Ação [LEGENDADOS]", None), vec!["LEG"]);
    }

    #[test]
    fn limpa_titulo_e_unifica_variantes() {
        let a = parse_quality("Atraídos Pelo Destino", None);
        let b = parse_quality("Atraídos Pelo Destino [L]", None);
        assert_eq!(a.title, "Atraídos Pelo Destino");
        assert_eq!(b.title, "Atraídos Pelo Destino");
        assert!(a.badges.is_empty());
        assert_eq!(b.badges.iter().map(|x| x.label).collect::<Vec<_>>(), vec!["LEG"]);

        assert_eq!(
            parse_quality("Viagem Estelar (2023) [4K] [HDR10] [DUAL]", None).title,
            "Viagem Estelar (2023)"
        );
        assert_eq!(
            parse_quality("Canal Notícias - FULL HD", None).title,
            "Canal Notícias"
        );
        assert_eq!(parse_quality("4K", None).title, "4K");
    }

    #[test]
    fn herda_grupo_sem_sobrescrever_nome() {
        assert_eq!(labels("Canal Esporte", Some("Esportes | FHD")), vec!["FHD"]);
        assert_eq!(labels("Canal Esporte HD", Some("Esportes | 4K")), vec!["HD"]);
        assert_eq!(labels("Filme Novo", Some("Lançamentos 4K [LEG]")), vec!["4K", "LEG"]);
        assert_eq!(labels("Filme Novo [DUB]", Some("Lançamentos 4K [LEG]")), vec!["4K", "DUB"]);
        assert_eq!(labels("Filme Novo", Some("FILMES | DUBLADOS")), vec!["DUB"]);
        assert_eq!(labels("Série Nova", Some("SÉRIES | LEGENDADOS")), vec!["LEG"]);
        assert_eq!(labels("Filme Novo", Some("DUBLADOS")), vec!["DUB"]);
        assert_eq!(labels("Filme Novo", Some("LEGENDADOS")), vec!["LEG"]);
    }

    #[test]
    fn evita_falsos_positivos() {
        // Leg (2020) e títulos curtos não podem virar selo LEG nem "(2020)"
        let leg2020 = parse_quality("Leg (2020)", None);
        assert_eq!(leg2020.title, "Leg (2020)");
        assert!(leg2020.badges.is_empty());

        let leg_only = parse_quality("Leg", None);
        assert_eq!(leg_only.title, "Leg");
        assert!(leg_only.badges.is_empty());

        let dual_only = parse_quality("Dual", None);
        assert_eq!(dual_only.title, "Dual");
        assert!(dual_only.badges.is_empty());

        // HD dentro de palavras
        assert_eq!(labels("Child's Play", None), Vec::<&str>::new());
        assert_eq!(labels("Shadow Hunters", None), Vec::<&str>::new());
        assert_eq!(labels("ADHD Explained", None), Vec::<&str>::new());
        // 4K colado em palavra
        assert_eq!(labels("4Kids TV", None), Vec::<&str>::new());
        assert_eq!(labels("4Keeps", None), Vec::<&str>::new());
        // Anos / números soltos sem 'p'
        assert_eq!(labels("Ano 1080", None), Vec::<&str>::new());
        assert_eq!(labels("Voo 720", None), Vec::<&str>::new());
        assert_eq!(labels("Rota 480", None), Vec::<&str>::new());
        assert_eq!(labels("1984 (2024)", None), Vec::<&str>::new());
        // DV dentro de palavras (DVD) ou fora de contexto
        assert_eq!(labels("DVD Especial", None), Vec::<&str>::new());
        assert_eq!(labels("Advogado do Diabo", None), Vec::<&str>::new());
        // L solto sem colchetes/parênteses
        assert_eq!(labels("L.A. Confidential", None), Vec::<&str>::new());
        assert_eq!(labels("O Caso L", None), Vec::<&str>::new());
        // Palavras normais parecidas com LEG / DUB / DUAL / SD
        assert_eq!(labels("Legião Urbana", None), Vec::<&str>::new());
        assert_eq!(labels("Leg Day", None), Vec::<&str>::new());
        assert_eq!(labels("O Dublê", None), Vec::<&str>::new());
        assert_eq!(labels("Dual Survival", None), Vec::<&str>::new());
        assert_eq!(labels("USD Market", None), Vec::<&str>::new());
        assert_eq!(labels("SD Card Stories", None), Vec::<&str>::new());
    }
}
