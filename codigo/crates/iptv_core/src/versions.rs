// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Identidade conservadora para versões de um título.
use crate::model::CategoryKind;

fn pop_last_word(s: &str) -> Option<(&str, &str)> {
    let trimmed = s.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.rfind(char::is_whitespace) {
        Some(i) => {
            let wlen = trimmed[i..].chars().next().map_or(1, char::len_utf8);
            Some((&trimmed[..i], &trimmed[i + wlen..]))
        }
        None => Some(("", trimmed)),
    }
}

/// Como [`title_key`], mas reaproveita `out_norm` (zero alocações por linha em ASCII).
pub fn title_key_norm_into(title: &str, year: Option<i32>, out_norm: &mut String) -> Option<i32> {
    let mut rest = title;
    while let Some((head, word)) = pop_last_word(rest) {
        let trimmed = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if matches!(trimmed.to_ascii_lowercase().as_str(), "sd" | "hd" | "fhd" | "uhd" | "4k" | "leg" | "dub") {
            rest = head;
        } else {
            break;
        }
    }
    let embedded = pop_last_word(rest).and_then(|(head, word)| {
        if !(word.starts_with('(') && word.ends_with(')') || word.starts_with('[') && word.ends_with(']')) {
            return None;
        }
        let trimmed = word.trim_matches(|c: char| !c.is_ascii_digit());
        let y = (trimmed.len() == 4).then(|| trimmed.parse::<i32>().ok()).flatten().filter(|y| (1888..=2100).contains(y))?;
        Some((head, y))
    });
    let emb_year = if let Some((head, y)) = embedded {
        rest = head;
        Some(y)
    } else {
        None
    };
    if year.zip(emb_year).is_some_and(|(a, b)| a != b) {
        return None;
    }
    let year = year.or(emb_year)?;
    crate::epg::fold_into(rest, out_norm);
    (!out_norm.is_empty()).then_some(year)
}

/// Retorna None quando falta ano ou quando o título e os metadados discordam.
pub fn title_key(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<(CategoryKind, String, i32)> {
    let mut normalized = String::new();
    let y = title_key_norm_into(title, year, &mut normalized)?;
    Some((kind, normalized, y))
}

/// Chave de agrupamento persistida no SQLite (FNV-1a 64 bits com bit 0 ligado -> nunca zero).
/// Devolve `0` quando não há chave (sem ano ou título discordando). Estável entre versões do compilador.
pub fn stable_tkey(kind: CategoryKind, title: &str, year: Option<i32>) -> i64 {
    let Some((k, norm, y)) = title_key(kind, title, year) else {
        return 0;
    };
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&[match k {
        CategoryKind::Live => 1,
        CategoryKind::Vod => 2,
        CategoryKind::Series => 3,
    }]);
    mix(norm.as_bytes());
    mix(&y.to_le_bytes());
    (h | 1) as i64
}

/// Chave de agrupamento da versão compacta: 8 bytes por item em vez de uma `String` por título.
/// Só serve para achar candidatos; quem agrupa de fato confere a chave exata (`split_exact`),
/// então uma colisão de hash nunca junta títulos diferentes.
pub fn key_hash(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let key = title_key(kind, title, year)?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    Some(hasher.finish())
}

/// Confere um balde de candidatos com a chave exata e devolve só os grupos de 2 ou mais
/// membros (ordem estável: pela primeira posição de cada grupo).
pub fn split_exact<K: Eq + std::hash::Hash + Clone>(members: &[u32], key_of: impl Fn(u32) -> Option<K>) -> Vec<(K, Vec<u32>)> {
    let mut order: Vec<K> = Vec::new();
    let mut groups: std::collections::HashMap<K, Vec<u32>> = std::collections::HashMap::new();
    for &m in members {
        let Some(key) = key_of(m) else { continue };
        let entry = groups.entry(key.clone()).or_default();
        if entry.is_empty() { order.push(key); }
        entry.push(m);
    }
    order.into_iter().filter_map(|k| groups.remove(&k).filter(|v| v.len() >= 2).map(|v| (k, v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agrupa_so_titulo_ano_e_tipo_iguais() {
        let a = title_key(CategoryKind::Vod, "Árvore (2020) HD", None);
        assert_eq!(a, title_key(CategoryKind::Vod, "Arvore (2020) DUB", None));
        assert_ne!(a, title_key(CategoryKind::Vod, "Árvore (2021) HD", None));
        assert_ne!(a, title_key(CategoryKind::Series, "Árvore (2020) HD", None));
        assert_ne!(a, title_key(CategoryKind::Vod, "Outra árvore (2020) HD", None));
        assert_eq!(title_key(CategoryKind::Vod, "Árvore HD", None), None);
        assert_eq!(title_key(CategoryKind::Vod, "Árvore (2020) HD", Some(2021)), None);
        assert_ne!(title_key(CategoryKind::Vod, "Blade Runner 2049", Some(2017)), title_key(CategoryKind::Vod, "Blade Runner", Some(2049)));
    }

    #[test]
    fn hash_compacto_so_acha_candidatos_e_a_chave_exata_decide() {
        let a = key_hash(CategoryKind::Vod, "Árvore (2020) HD", None);
        assert_eq!(a, key_hash(CategoryKind::Vod, "Arvore (2020) DUB", None));
        assert_ne!(a, key_hash(CategoryKind::Vod, "Árvore (2021) HD", None));
        // colisão simulada: o balde recebe de propósito itens de chaves diferentes e a chave exata os separa
        let titles = ["Casa (2000)", "Casa (2001)", "Casa (2000) HD", "Rio (2000)"];
        let groups = split_exact(&[0, 1, 2, 3], |i| title_key(CategoryKind::Vod, titles[i as usize], None));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].1, vec![0, 2]);
    }

    #[test]
    fn title_key_e_fold_into_equivalem_ao_algoritmo_antigo_unicode_e_espacos() {
        use unicode_normalization::char::is_combining_mark;
        use unicode_normalization::UnicodeNormalization;

        fn legacy_fold_once(s: &str) -> String {
            let lowered: String = s.nfkd().filter(|c| !is_combining_mark(*c)).collect();
            let lowered = lowered.to_lowercase();
            let mapped: String = lowered
                .chars()
                .filter(|c| !is_combining_mark(*c))
                .map(|c| if c.is_alphanumeric() { c } else { ' ' })
                .collect();
            mapped.split_whitespace().collect::<Vec<_>>().join(" ")
        }
        fn legacy_fold(s: &str) -> String {
            let mut cur = legacy_fold_once(s);
            for _ in 0..8 {
                let next = legacy_fold_once(&cur);
                if next == cur {
                    break;
                }
                cur = next;
            }
            cur
        }
        fn legacy_title_key(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<(CategoryKind, String, i32)> {
            let mut words: Vec<&str> = title.split_whitespace().collect();
            while words.last().is_some_and(|word| {
                matches!(
                    word.trim_matches(|c: char| !c.is_ascii_alphanumeric())
                        .to_ascii_lowercase()
                        .as_str(),
                    "sd" | "hd" | "fhd" | "uhd" | "4k" | "leg" | "dub"
                )
            }) {
                words.pop();
            }
            let embedded = words.last().and_then(|word| {
                if !(word.starts_with('(') && word.ends_with(')') || word.starts_with('[') && word.ends_with(']')) {
                    return None;
                }
                let trimmed = word.trim_matches(|c: char| !c.is_ascii_digit());
                (trimmed.len() == 4)
                    .then(|| trimmed.parse::<i32>().ok())
                    .flatten()
                    .filter(|y| (1888..=2100).contains(y))
            });
            if embedded.is_some() {
                words.pop();
            }
            if year.zip(embedded).is_some_and(|(a, b)| a != b) {
                return None;
            }
            let year = year.or(embedded)?;
            let normalized = legacy_fold(&words.join(" "));
            (!normalized.is_empty()).then_some((kind, normalized, year))
        }

        let cases: &[(&str, Option<i32>)] = &[
            ("   Árvore   da   Montanha   (2020)   HD  ", None),
            ("Arvore da Montanha (2020) DUB", Some(2020)),
            ("Cafe\u{0301}\u{00a0}\u{2003}Cre\u{0300}me   (2019)\tFHD", None),
            ("Ação!!  —  Reação??   [2021]   4K  LEG ", None),
            ("  ﬁlm   de   ação  ²  ", Some(2022)),
            ("İzmir   Güneşi  (2018)  UHD ", None),
            ("   ---   ...   (2020)  HD", None),
            ("HD", Some(2020)),
            ("  (2020)  ", None),
            ("Amélie Poulain — Le Fabuleux Destin (2001)", Some(2001)),
            ("Straße\t\tzu   Hause", Some(1999)),
            ("Tom & Jerry:   O   Filme!!   (2020) ", Some(2021)),
            ("   Zero   Espaços\n\tExtras   ", Some(2005)),
        ];
        let mut reused_buf = String::from("lixo-previo-grande");
        for &(title, year) in cases {
            for kind in [CategoryKind::Live, CategoryKind::Vod, CategoryKind::Series] {
                let expected = legacy_title_key(kind, title, year);
                let got = title_key(kind, title, year);
                assert_eq!(got, expected, "title_key divergiu para ({kind:?}, {title:?}, {year:?})");

                let got_into = title_key_norm_into(title, year, &mut reused_buf).map(|y| (kind, reused_buf.clone(), y));
                assert_eq!(got_into, expected, "title_key_norm_into divergiu para ({kind:?}, {title:?}, {year:?})");

                assert_eq!(crate::epg::fold(title), legacy_fold(title), "fold divergiu para {title:?}");
                crate::epg::fold_into(title, &mut reused_buf);
                assert_eq!(reused_buf, legacy_fold(title), "fold_into divergiu para {title:?}");
            }
        }
        assert_eq!(
            stable_tkey(CategoryKind::Vod, "Cafe\u{0301}  Cre\u{0300}me (2019) HD", None),
            stable_tkey(CategoryKind::Vod, "Café Crème (2019) DUB", Some(2019)),
        );
    }
}
