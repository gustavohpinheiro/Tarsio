// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Seleção automática de faixas de áudio/legenda por lista de idiomas preferidos.

/// Faixa disponível no player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    /// Código BCP-47 / ISO 639 (`pt-BR`, `por`, `en`...).
    pub language: Option<String>,
    pub label: Option<String>,
    pub is_default: bool,
    /// Legenda forçada (só diálogos em outro idioma).
    pub is_forced: bool,
}

/// Normaliza um código de idioma para `(primário_2_letras, região_minúscula?)`.
fn parse_lang(tag: &str) -> Option<(String, Option<String>)> {
    let t = tag.trim().replace('_', "-").to_ascii_lowercase();
    let mut parts = t.split('-');
    let primary = parts.next().filter(|p| !p.is_empty())?;
    let primary = match primary {
        "por" | "pt" | "ptb" => "pt",
        "eng" | "en" => "en",
        "spa" | "es" => "es",
        "fra" | "fre" | "fr" => "fr",
        "deu" | "ger" | "de" => "de",
        "ita" | "it" => "it",
        "jpn" | "ja" => "ja",
        "zho" | "chi" | "zh" => "zh",
        "rus" | "ru" => "ru",
        other => other,
    }
    .to_string();
    let region = parts
        .find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(str::to_string);
    Some((primary, region))
}

/// Escolhe a faixa conforme a lista de preferências (em ordem de prioridade).
///
/// Para cada preferência: primeiro correspondência exata (idioma + região, se ambos
/// informados), depois só o idioma. Entre candidatas, prefere a marcada como padrão e
/// as não forçadas; persistindo o empate, a primeira. Retorna o índice em `tracks` ou
/// `None` quando nenhuma preferência casa (o chamador mantém o padrão do player).
pub fn select_preferred(tracks: &[Track], preferred_langs: &[String]) -> Option<usize> {
    for pref in preferred_langs {
        let Some((plang, pregion)) = parse_lang(pref) else {
            continue;
        };
        let mut best: Option<(u8, usize)> = None;
        for (i, t) in tracks.iter().enumerate() {
            let Some((tlang, tregion)) = t.language.as_deref().and_then(parse_lang) else {
                continue;
            };
            if tlang != plang {
                continue;
            }
            let mut score = 0u8;
            if pregion.is_some() && pregion == tregion {
                score += 4;
            }
            if t.is_default {
                score += 2;
            }
            if !t.is_forced {
                score += 1;
            }
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, i));
            }
        }
        if let Some((_, i)) = best {
            return Some(i);
        }
    }
    None
}
