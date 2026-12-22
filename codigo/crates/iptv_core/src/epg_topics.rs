// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Classificação de programas do EPG por tema, modalidade esportiva e lista de desejos.
//!
//! Sem servidor externo: opera somente sobre `<category>` e `<title>` vindos do XMLTV.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::epg::fold;
use crate::model::{Channel, Programme};

/// Temas do guia "Agora no ar por tema".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Sports = 0,
    Movies = 1,
    Series = 2,
    News = 3,
    Kids = 4,
    Documentaries = 5,
}

impl Topic {
    pub const ALL: [Topic; 6] = [
        Topic::Sports,
        Topic::Movies,
        Topic::Series,
        Topic::News,
        Topic::Kids,
        Topic::Documentaries,
    ];

    pub fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Topic::Sports => "sports",
            Topic::Movies => "movies",
            Topic::Series => "series",
            Topic::News => "news",
            Topic::Kids => "kids",
            Topic::Documentaries => "documentaries",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sports" | "esporte" | "esportes" | "deportes" => Some(Topic::Sports),
            "movies" | "movie" | "filmes" | "filme" | "peliculas" => Some(Topic::Movies),
            "series" | "serie" => Some(Topic::Series),
            "news" | "noticias" | "noticia" => Some(Topic::News),
            "kids" | "infantil" => Some(Topic::Kids),
            "documentaries" | "documentary" | "documentarios" | "documentales" => {
                Some(Topic::Documentaries)
            }
            _ => None,
        }
    }
}

/// Sub-filtro por modalidade dentro de Esporte (quando o XMLTV trouxer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SportModality {
    Football,
    Basketball,
    Motorsport,
    Tennis,
    Fighting,
    Volleyball,
    AmericanFootball,
    Baseball,
    Golf,
    Cycling,
    Esports,
}

impl SportModality {
    pub const ALL: [SportModality; 11] = [
        SportModality::Football,
        SportModality::Basketball,
        SportModality::Motorsport,
        SportModality::Tennis,
        SportModality::Fighting,
        SportModality::Volleyball,
        SportModality::AmericanFootball,
        SportModality::Baseball,
        SportModality::Golf,
        SportModality::Cycling,
        SportModality::Esports,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SportModality::Football => "football",
            SportModality::Basketball => "basketball",
            SportModality::Motorsport => "motorsport",
            SportModality::Tennis => "tennis",
            SportModality::Fighting => "fighting",
            SportModality::Volleyball => "volleyball",
            SportModality::AmericanFootball => "american_football",
            SportModality::Baseball => "baseball",
            SportModality::Golf => "golf",
            SportModality::Cycling => "cycling",
            SportModality::Esports => "esports",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "football" | "soccer" | "futebol" | "futbol" => Some(SportModality::Football),
            "basketball" | "basquete" | "baloncesto" => Some(SportModality::Basketball),
            "motorsport" | "f1" | "formula1" | "automobilismo" => Some(SportModality::Motorsport),
            "tennis" | "tenis" => Some(SportModality::Tennis),
            "fighting" | "mma" | "ufc" | "lutas" | "boxe" | "boxing" => {
                Some(SportModality::Fighting)
            }
            "volleyball" | "volei" | "voleibol" => Some(SportModality::Volleyball),
            "american_football" | "nfl" => Some(SportModality::AmericanFootball),
            "baseball" | "beisebol" => Some(SportModality::Baseball),
            "golf" | "golfe" => Some(SportModality::Golf),
            "cycling" | "ciclismo" => Some(SportModality::Cycling),
            "esports" | "e_sports" => Some(SportModality::Esports),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProgrammeClassification {
    pub topics_mask: u8,
    pub sport_modality: Option<SportModality>,
}

impl ProgrammeClassification {
    pub fn has_topic(self, topic: Topic) -> bool {
        (self.topics_mask & topic.bit()) != 0
    }
}

/// Verifica se o texto dobrado (`text`, tokens separados por espaço único) contém `phrase`
/// respeitando fronteiras de palavra, sem alocar memória.
fn has_phrase(text: &str, phrase: &str) -> bool {
    let hay = text.as_bytes();
    let needle = phrase.as_bytes();
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = text[start..].find(phrase) {
        let idx = start + rel;
        let end = idx + needle.len();
        let left_ok = idx == 0 || hay[idx - 1] == b' ';
        let right_ok = end == hay.len() || hay[end] == b' ';
        if left_ok && right_ok {
            return true;
        }
        let step = text[idx..].chars().next().map_or(1, char::len_utf8);
        start = idx + step;
    }
    false
}

fn any_phrase(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| has_phrase(text, p))
}

/// Extrai modalidade esportiva a partir de `<category>` (aceita rótulos curtos de categoria).
fn detect_sport_modality_category(cat_fold: &str) -> Option<SportModality> {
    if any_phrase(
        cat_fold,
        &[
            "futebol americano",
            "american football",
            "futbol americano",
            "nfl",
            "super bowl",
            "touchdown",
        ],
    ) {
        return Some(SportModality::AmericanFootball);
    }
    if any_phrase(
        cat_fold,
        &[
            "futebol",
            "soccer",
            "futbol",
            "football",
            "brasileirao",
            "campeonato brasileiro",
            "libertadores",
            "sul americana",
            "champions league",
            "liga dos campeoes",
            "copa do brasil",
            "copa do mundo",
            "world cup",
            "premier league",
            "la liga",
            "bundesliga",
            "serie a",
            "ligue 1",
            "paulistao",
            "carioca",
            "uefa",
            "fifa",
            "futsal",
        ],
    ) {
        return Some(SportModality::Football);
    }
    if any_phrase(
        cat_fold,
        &[
            "basquete",
            "basquetebol",
            "basketball",
            "baloncesto",
            "nba",
            "wnba",
            "nbb",
            "euroleague",
        ],
    ) {
        return Some(SportModality::Basketball);
    }
    if any_phrase(
        cat_fold,
        &[
            "formula 1",
            "formula one",
            "f1",
            "automobilismo",
            "automovilismo",
            "motorsport",
            "motorsports",
            "motogp",
            "moto gp",
            "nascar",
            "indycar",
            "formula indy",
            "stock car",
            "rally",
            "wrc",
            "grande premio",
            "grand prix",
        ],
    ) {
        return Some(SportModality::Motorsport);
    }
    if any_phrase(
        cat_fold,
        &[
            "tenis",
            "tennis",
            "atp",
            "wta",
            "grand slam",
            "wimbledon",
            "roland garros",
            "us open",
            "australian open",
            "davis cup",
        ],
    ) {
        return Some(SportModality::Tennis);
    }
    if any_phrase(
        cat_fold,
        &[
            "ufc",
            "mma",
            "luta",
            "lutas",
            "artes marciais",
            "martial arts",
            "boxe",
            "boxing",
            "boxeo",
            "wrestling",
            "wwe",
            "jiu jitsu",
            "judo",
            "karate",
            "kickboxing",
            "muay thai",
            "bellator",
        ],
    ) {
        return Some(SportModality::Fighting);
    }
    if any_phrase(
        cat_fold,
        &[
            "volei",
            "voleibol",
            "volleyball",
            "superliga",
            "volei de praia",
            "beach volleyball",
        ],
    ) {
        return Some(SportModality::Volleyball);
    }
    if any_phrase(cat_fold, &["beisebol", "baseball", "beisbol", "mlb"]) {
        return Some(SportModality::Baseball);
    }
    if any_phrase(
        cat_fold,
        &["golfe", "golf", "pga", "masters tournament", "ryder cup"],
    ) {
        return Some(SportModality::Golf);
    }
    if any_phrase(
        cat_fold,
        &[
            "ciclismo",
            "cycling",
            "tour de france",
            "giro d italia",
            "vuelta a espana",
        ],
    ) {
        return Some(SportModality::Cycling);
    }
    if any_phrase(
        cat_fold,
        &[
            "esports",
            "e sports",
            "league of legends",
            "cblol",
            "valorant",
            "counter strike",
        ],
    ) {
        return Some(SportModality::Esports);
    }
    None
}

/// Extrai modalidade esportiva a partir do `<title>` com regras conservadoras:
/// palavras ambíguas sozinhas ("luta", "carioca", "grand prix", "grande premio", "rally",
/// "serie a", "golf") não bastam sem `<category>`.
fn detect_sport_modality_title(title_fold: &str) -> Option<SportModality> {
    if any_phrase(
        title_fold,
        &[
            "futebol americano",
            "american football",
            "futbol americano",
            "nfl",
            "super bowl",
        ],
    ) {
        return Some(SportModality::AmericanFootball);
    }
    if any_phrase(
        title_fold,
        &[
            "futebol",
            "soccer",
            "futbol",
            "football",
            "brasileirao",
            "campeonato brasileiro",
            "campeonato carioca",
            "cariocao",
            "paulistao",
            "libertadores",
            "sul americana",
            "champions league",
            "liga dos campeoes",
            "copa do brasil",
            "copa do mundo",
            "world cup",
            "premier league",
            "la liga",
            "bundesliga",
            "brasileirao serie a",
            "ligue 1",
            "uefa",
            "fifa",
            "futsal",
        ],
    ) {
        return Some(SportModality::Football);
    }
    if any_phrase(
        title_fold,
        &[
            "basquete",
            "basquetebol",
            "basketball",
            "baloncesto",
            "nba",
            "wnba",
            "nbb",
            "euroleague",
        ],
    ) {
        return Some(SportModality::Basketball);
    }
    if any_phrase(
        title_fold,
        &[
            "formula 1",
            "formula one",
            "f1",
            "automobilismo",
            "automovilismo",
            "motorsport",
            "motorsports",
            "motogp",
            "moto gp",
            "nascar",
            "indycar",
            "formula indy",
            "stock car",
            "wrc",
            "grande premio de formula",
            "grande premio de f1",
            "grande premio de motogp",
            "f1 grand prix",
            "formula 1 grand prix",
            "motogp grand prix",
            "gp de formula 1",
            "gp de f1",
            "gp de motogp",
        ],
    ) {
        return Some(SportModality::Motorsport);
    }
    if any_phrase(
        title_fold,
        &[
            "tenis",
            "tennis",
            "atp",
            "wta",
            "wimbledon",
            "roland garros",
            "us open",
            "australian open",
            "davis cup",
        ],
    ) {
        return Some(SportModality::Tennis);
    }
    if any_phrase(
        title_fold,
        &[
            "ufc",
            "mma",
            "artes marciais",
            "martial arts",
            "boxe",
            "boxing",
            "boxeo",
            "wwe",
            "jiu jitsu",
            "muay thai",
            "bellator",
            "kickboxing",
            "luta livre",
            "noite de lutas",
        ],
    ) {
        return Some(SportModality::Fighting);
    }
    if any_phrase(
        title_fold,
        &[
            "volei",
            "voleibol",
            "volleyball",
            "superliga de volei",
            "volei de praia",
            "beach volleyball",
        ],
    ) {
        return Some(SportModality::Volleyball);
    }
    if any_phrase(title_fold, &["beisebol", "baseball", "beisbol", "mlb"]) {
        return Some(SportModality::Baseball);
    }
    if any_phrase(
        title_fold,
        &["golfe", "pga tour", "ryder cup", "masters tournament"],
    ) {
        return Some(SportModality::Golf);
    }
    if any_phrase(
        title_fold,
        &[
            "ciclismo",
            "cycling",
            "tour de france",
            "giro d italia",
            "vuelta a espana",
        ],
    ) {
        return Some(SportModality::Cycling);
    }
    if any_phrase(
        title_fold,
        &[
            "esports",
            "e sports",
            "league of legends",
            "cblol",
            "valorant",
            "counter strike",
        ],
    ) {
        return Some(SportModality::Esports);
    }
    None
}

fn has_episode_marker(title_fold: &str) -> bool {
    let bytes = title_fold.as_bytes();
    for i in 0..bytes.len() {
        if matches!(bytes[i], b's' | b't') {
            let mut j = i + 1;
            let mut d1 = 0;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                d1 += 1;
                j += 1;
            }
            if d1 > 0 && d1 <= 2 && j < bytes.len() && bytes[j] == b'e' {
                let mut k = j + 1;
                let mut d2 = 0;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    d2 += 1;
                    k += 1;
                }
                if d2 > 0 && d2 <= 3 {
                    return true;
                }
            }
        }
    }
    false
}

fn classify_category(cat: &str, title_fold: &str) -> (u8, Option<SportModality>) {
    let mut mask = 0u8;
    let mut modality = None;

    for part in cat.split([',', ';', '/', '|']) {
        let cf = fold(part);
        if cf.is_empty() {
            continue;
        }

        if let Some(m) = detect_sport_modality_category(&cf) {
            mask |= Topic::Sports.bit();
            if modality.is_none() {
                modality = Some(m);
            }
        }
        if any_phrase(
            &cf,
            &[
                "esporte",
                "esportes",
                "desporto",
                "desportos",
                "sport",
                "sports",
                "deporte",
                "deportes",
                "olimpiadas",
                "olympics",
                "atletismo",
                "athletics",
                "natacao",
                "swimming",
            ],
        ) {
            mask |= Topic::Sports.bit();
        }
        if any_phrase(
            &cf,
            &[
                "infantil",
                "infantojuvenil",
                "crianca",
                "criancas",
                "kids",
                "children",
                "childrens",
                "juvenil",
                "ninos",
                "desenho",
                "desenhos",
                "cartoon",
                "cartoons",
                "dibujos",
                "dibujos animados",
                "pre school",
                "preschool",
                "junior",
            ],
        ) {
            mask |= Topic::Kids.bit();
        }
        if any_phrase(
            &cf,
            &[
                "documentario",
                "documentarios",
                "documentary",
                "documentaries",
                "documental",
                "documentales",
                "natureza",
                "nature",
                "naturaleza",
                "vida selvagem",
                "wildlife",
                "ciencia",
                "science",
                "historia",
                "history",
                "biografia",
                "biography",
                "educativo",
                "educational",
                "investigacao",
                "investigation",
            ],
        ) {
            mask |= Topic::Documentaries.bit();
        }
        if any_phrase(
            &cf,
            &[
                "noticia",
                "noticias",
                "jornal",
                "jornalismo",
                "telejornal",
                "news",
                "actualidad",
                "informativo",
                "informativos",
                "noticiero",
                "noticieros",
                "telediario",
                "weather",
                "previsao do tempo",
                "politica",
                "politics",
                "economia",
                "economy",
                "debate",
            ],
        ) {
            mask |= Topic::News.bit();
        }
        if any_phrase(
            &cf,
            &[
                "serie",
                "series",
                "seriado",
                "seriados",
                "tv show",
                "tv shows",
                "tv series",
                "sitcom",
                "novela",
                "telenovela",
                "soap",
                "miniserie",
                "miniseries",
                "episodio",
                "episode",
                "anime",
            ],
        ) {
            mask |= Topic::Series.bit();
        }
        if any_phrase(
            &cf,
            &[
                "filme",
                "filmes",
                "cinema",
                "movie",
                "movies",
                "film",
                "films",
                "pelicula",
                "peliculas",
                "cine",
                "longa",
                "feature film",
            ],
        ) {
            mask |= Topic::Movies.bit();
        } else if (mask & (Topic::Series.bit() | Topic::Kids.bit())) == 0
            && any_phrase(
                &cf,
                &[
                    "acao",
                    "action",
                    "accion",
                    "comedia",
                    "comedy",
                    "drama",
                    "terror",
                    "horror",
                    "suspense",
                    "thriller",
                    "ficcao",
                    "sci fi",
                    "science fiction",
                    "romance",
                    "aventura",
                    "adventure",
                    "faroeste",
                    "western",
                ],
            )
        {
            if has_episode_marker(title_fold) {
                mask |= Topic::Series.bit();
            } else {
                mask |= Topic::Movies.bit();
            }
        }
    }

    (mask, modality)
}

fn classify_title_fallback(title_fold: &str) -> (u8, Option<SportModality>) {
    if title_fold.is_empty() {
        return (0, None);
    }
    let mut mask = 0u8;
    let modality = detect_sport_modality_title(title_fold);
    if modality.is_some()
        || any_phrase(
            title_fold,
            &[
                "globo esporte",
                "esporte espetacular",
                "sportscenter",
                "bate bola",
                "jogo aberto",
                "donos da bola",
                "olimpiadas",
                "jogos olimpicos",
                "sportv",
            ],
        )
    {
        mask |= Topic::Sports.bit();
    }
    if any_phrase(
        title_fold,
        &[
            "jornal nacional",
            "jornal hoje",
            "jornal da band",
            "jornal da record",
            "jornal da globo",
            "jornal da cultura",
            "jornal",
            "telejornal",
            "noticiero",
            "telediario",
            "bom dia brasil",
            "hora um",
            "globonews",
            "bandnews",
            "cnn",
            "bbc news",
        ],
    ) {
        mask |= Topic::News.bit();
    }
    if any_phrase(
        title_fold,
        &[
            "patrulha canina",
            "paw patrol",
            "peppa pig",
            "galinha pintadinha",
            "bob esponja",
            "spongebob",
            "turma da monica",
            "ben 10",
            "pokemon",
            "miraculous",
            "bluey",
            "pocoyo",
            "mundo bita",
            "tom e jerry",
            "tom jerry",
            "looney tunes",
            "scooby doo",
            "pica pau",
            "woody woodpecker",
            "hora de aventura",
            "adventure time",
            "gumball",
            "desenho animado",
            "desenhos animados",
            "infantil",
        ],
    ) {
        mask |= Topic::Kids.bit();
    }
    if any_phrase(
        title_fold,
        &[
            "documentario",
            "documentarios",
            "documentary",
            "documental",
            "planeta terra",
            "planet earth",
            "cosmos",
            "national geographic",
            "nat geo",
            "vida selvagem",
            "megaestruturas",
            "alienigenas do passado",
            "ancient aliens",
        ],
    ) {
        mask |= Topic::Documentaries.bit();
    }
    if has_episode_marker(title_fold)
        || any_phrase(
            title_fold,
            &[
                "novela",
                "telenovela",
                "temporada",
                "season",
                "episodio",
                "episode",
                "sitcom",
                "seriado",
            ],
        )
    {
        mask |= Topic::Series.bit();
    }
    if any_phrase(
        title_fold,
        &[
            "filme",
            "movie",
            "pelicula",
            "tela quente",
            "sessao da tarde",
            "temperatura maxima",
            "supercine",
            "corujao",
            "domingo maior",
            "cinema especial",
            "cine band",
            "cine prive",
        ],
    ) {
        mask |= Topic::Movies.bit();
    }

    (mask, modality)
}

/// Classifica um programa em temas e (quando aplicável) modalidade esportiva.
/// Usa `<category>` do XMLTV primeiro (pt/en/es) e cai nas palavras-chave conservadoras do título
/// quando faltar categoria. Quando `<category>` indica Esporte mas não detalha a modalidade,
/// tenta extrair a modalidade do título (também de forma conservadora).
pub fn classify_programme(title: &str, category: Option<&str>) -> ProgrammeClassification {
    let title_fold = fold(title);
    let (mut mask, mut modality) = match category {
        Some(cat) if !cat.trim().is_empty() => classify_category(cat, &title_fold),
        _ => (0, None),
    };
    if mask == 0 {
        let (fb_mask, fb_mod) = classify_title_fallback(&title_fold);
        mask = fb_mask;
        if modality.is_none() {
            modality = fb_mod;
        }
    } else if (mask & Topic::Sports.bit()) != 0 && modality.is_none() {
        modality = detect_sport_modality_title(&title_fold);
    }
    ProgrammeClassification {
        topics_mask: mask,
        sport_modality: modality,
    }
}

// ------------------------------------------------------------------ Lista de desejos

/// Janela de antecedência para alertas da lista de desejos (10 minutos).
pub const WISHLIST_LEAD_SECS: i64 = 10 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WishlistChannelOption {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WishlistMatch {
    pub keyword: String,
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
    pub channels: Vec<WishlistChannelOption>,
    pub programme_title: String,
    pub start: i64,
    pub stop: i64,
    pub is_live: bool,
    pub minutes_until: i32,
    pub alert_key: String,
}

pub fn normalize_wishlist_keyword(kw: &str) -> String {
    fold(kw)
}

/// Verifica se um título de programa casa com uma palavra-chave já dobrada (`kw_fold`).
pub fn title_matches_keyword(title: &str, kw_fold: &str) -> bool {
    if kw_fold.is_empty() {
        return false;
    }
    let tf = fold(title);
    if tf.is_empty() {
        return false;
    }
    if kw_fold.chars().count() <= 3 {
        has_phrase(&tf, kw_fold)
    } else {
        tf.contains(kw_fold)
    }
}

/// Procura programas no ar agora ou começando em até 10 minutos que casem com `keywords`.
/// Agrupa ocorrências de mesmo título dobrado e horário inicial (`(title_fold, start / 60)`)
/// para emitir 1 único alerta com a lista de canais onde o programa passa.
pub fn find_wishlist_matches<'a>(
    keywords: &[String],
    channels: &[Channel],
    now: i64,
    mut schedule_for: impl FnMut(&Channel) -> Option<(&'a [Programme], i64)>,
) -> Vec<WishlistMatch> {
    let mut folded_kws: Vec<(&str, String)> = Vec::new();
    let mut seen_kw: HashSet<String> = HashSet::new();
    for kw in keywords {
        let kf = normalize_wishlist_keyword(kw);
        if !kf.is_empty() && seen_kw.insert(kf.clone()) {
            folded_kws.push((kw.as_str(), kf));
        }
    }
    if folded_kws.is_empty() {
        return Vec::new();
    }

    let mut grouped: HashMap<(String, i64), WishlistMatch> = HashMap::new();
    for ch in channels {
        let Some((list, shift)) = schedule_for(ch) else {
            continue;
        };
        let t = now - shift;
        let win = crate::epg::window(list, t, t + WISHLIST_LEAD_SECS + 1);
        for p in win {
            let eff_start = p.start + shift;
            let eff_stop = p.stop + shift;
            if eff_stop <= now || eff_start > now + WISHLIST_LEAD_SECS {
                continue;
            }
            let is_live = eff_start <= now && now < eff_stop;
            let minutes_until = if is_live {
                0
            } else {
                ((eff_start - now + 59) / 60).max(1) as i32
            };
            let Some((raw_kw, _kf)) = folded_kws
                .iter()
                .find(|(_, kf)| title_matches_keyword(&p.title, kf))
            else {
                continue;
            };
            let title_key = fold(&p.title);
            let start_bucket = eff_start / 60;
            let alert_key = format!("{title_key}|{start_bucket}");
            let opt = WishlistChannelOption {
                channel_id: ch.id.clone(),
                channel_name: ch.name.clone(),
                channel_number: ch.number,
            };
            match grouped.get_mut(&(title_key, start_bucket)) {
                Some(entry) => {
                    if !entry.channels.iter().any(|c| c.channel_id == opt.channel_id) {
                        entry.channels.push(opt);
                    }
                    if is_live && !entry.is_live {
                        entry.is_live = true;
                        entry.minutes_until = 0;
                    }
                }
                None => {
                    grouped.insert(
                        (fold(&p.title), start_bucket),
                        WishlistMatch {
                            keyword: (*raw_kw).to_string(),
                            channel_id: ch.id.clone(),
                            channel_name: ch.name.clone(),
                            channel_number: ch.number,
                            channels: vec![opt],
                            programme_title: p.title.clone(),
                            start: eff_start,
                            stop: eff_stop,
                            is_live,
                            minutes_until,
                            alert_key,
                        },
                    );
                }
            }
        }
    }

    let mut matches: Vec<WishlistMatch> = grouped.into_values().collect();
    for m in &mut matches {
        m.channels.sort_by(|a, b| {
            a.channel_number
                .unwrap_or(u32::MAX)
                .cmp(&b.channel_number.unwrap_or(u32::MAX))
                .then_with(|| a.channel_name.cmp(&b.channel_name))
        });
        if let Some(first) = m.channels.first() {
            m.channel_id = first.channel_id.clone();
            m.channel_name = first.channel_name.clone();
            m.channel_number = first.channel_number;
        }
    }

    matches.sort_by(|a, b| {
        b.is_live
            .cmp(&a.is_live)
            .then_with(|| a.minutes_until.cmp(&b.minutes_until))
            .then_with(|| {
                a.channel_number
                    .unwrap_or(u32::MAX)
                    .cmp(&b.channel_number.unwrap_or(u32::MAX))
            })
            .then_with(|| a.channel_name.cmp(&b.channel_name))
    });
    matches
}
