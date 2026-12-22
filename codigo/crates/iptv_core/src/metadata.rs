// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Metadados ricos de filmes e séries (Xtream e TMDb), cache com validade e limite de tamanho.
//!
//! Este módulo é puro (sem E/S): interpreta JSONs do painel Xtream (`get_vod_info`,
//! `get_series_info`) e da API v3 do TMDb (`/movie/{id}`, `/tv/{id}`, `/tv/{id}/season/{n}`,
//! `/search/...`), mescla fontes mantendo a procedência (para exibição da atribuição obrigatória
//! do TMDb) e mantém um cache LRU limitado por quantidade, bytes e validade (30 dias).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// Validade padrão do cache de metadados: 30 dias em segundos.
pub const METADATA_TTL_SECS: i64 = 30 * 86_400;
/// Validade máxima do cache local de dados do TMDb: 180 dias (até 6 meses, conforme termos do TMDb).
pub const TMDB_MAX_CACHE_SECS: i64 = 180 * 86_400;

/// 2026-12-01 UTC, anterior à primeira versão pública: um relógio antes disto está errado (TV que
/// liga com a data de fábrica) e não serve para dizer que um dado "veio do futuro".
pub const CLOCK_FLOOR_SECS: i64 = 1_796_083_200;

/// Data adiantada em mais de 1 dia, julgada só por um relógio plausível.
pub fn is_future_date(at: i64, now: i64) -> bool {
    now >= CLOCK_FLOOR_SECS && at > now.saturating_add(86_400)
}
/// Cache negativo para buscas no TMDb sem resultado: 7 dias em segundos.
pub const METADATA_NEGATIVE_SEARCH_TTL_SECS: i64 = 7 * 86_400;
/// Limite padrão de entradas no cache em memória / persistido.
pub const METADATA_MAX_ENTRIES: usize = 400;
/// Limite aproximado de tamanho serializado do cache (4 MiB).
pub const METADATA_MAX_BYTES: usize = 4 * 1024 * 1024;

pub const TMDB_IMG_CAST: &str = "https://image.tmdb.org/t/p/w185";
pub const TMDB_IMG_STILL: &str = "https://image.tmdb.org/t/p/w300";
pub const TMDB_IMG_POSTER: &str = "https://image.tmdb.org/t/p/w342";
pub const TMDB_IMG_BACKDROP: &str = "https://image.tmdb.org/t/p/w780";

const MAX_CAST: usize = 20;
const MAX_DIRECTORS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataKind {
    Vod,
    Series,
}

impl MetadataKind {
    pub fn tmdb_media(self) -> &'static str {
        match self {
            Self::Vod => "movie",
            Self::Series => "tv",
        }
    }

    pub fn from_str_kind(s: &str) -> Option<Self> {
        match s {
            "vod" | "movie" | "movies" | "m" => Some(Self::Vod),
            "series" | "tv" | "s" => Some(Self::Series),
            _ => None,
        }
    }
}

/// Origem dos metadados exibidos (determina quando mostrar a atribuição do TMDb).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataOrigin {
    #[default]
    Provider,
    Tmdb,
    Merged,
}

impl MetadataOrigin {
    pub fn uses_tmdb(self) -> bool {
        matches!(self, Self::Tmdb | Self::Merged)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastMember {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u64>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeMeta {
    pub season: u32,
    pub number: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeasonMeta {
    pub season: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tmdb_loaded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<EpisodeMeta>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaMetadata {
    pub kind: MetadataKind,
    #[serde(default)]
    pub origin: MetadataOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genre_ids: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_rating: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_rating: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cast: Vec<CastMember>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub directors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailer_youtube_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<SeasonMeta>,
    #[serde(default)]
    pub fetched_at: i64,
    #[serde(default)]
    pub tmdb_fetched_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_search_missed_at: Option<i64>,
    #[serde(default)]
    pub last_accessed: i64,
}

impl MediaMetadata {
    pub fn empty(kind: MetadataKind, now: i64) -> Self {
        Self {
            kind,
            origin: MetadataOrigin::Provider,
            tmdb_id: None,
            imdb_id: None,
            title: None,
            plot: None,
            genres: Vec::new(),
            genre_ids: Vec::new(),
            duration_secs: None,
            release_date: None,
            year: None,
            tmdb_rating: None,
            provider_rating: None,
            poster: None,
            backdrop: None,
            cast: Vec::new(),
            directors: Vec::new(),
            trailer_youtube_key: None,
            seasons: Vec::new(),
            fetched_at: now,
            tmdb_fetched_at: 0,
            tmdb_search_missed_at: None,
            last_accessed: now,
        }
    }

    pub fn has_rich_tmdb(&self) -> bool {
        self.tmdb_fetched_at > 0
    }

    pub fn is_fresh(&self, now: i64) -> bool {
        self.fetched_at > 0 && now.saturating_sub(self.fetched_at) <= METADATA_TTL_SECS
    }

    /// Verdadeiro quando o item contém dados vindos do TMDb com idade superior a 180 dias (6 meses).
    pub fn is_tmdb_cache_expired(&self, now: i64) -> bool {
        if !self.origin.uses_tmdb() || now <= 0 {
            return false;
        }
        let ts = if self.tmdb_fetched_at > 0 {
            self.tmdb_fetched_at
        } else {
            self.fetched_at
        };
        // Data no futuro também vale como vencida, salvo com o relógio do aparelho claramente atrasado.
        ts > 0 && (now.saturating_sub(ts) > TMDB_MAX_CACHE_SECS || is_future_date(ts, now))
    }

    pub fn has_negative_search(&self, now: i64) -> bool {
        self.tmdb_search_missed_at
            .is_some_and(|t| t > 0 && now.saturating_sub(t) <= METADATA_NEGATIVE_SEARCH_TTL_SECS)
    }
}

// ---------------------------------------------------------------------------
// Utilitários de normalização, gênero, duração e YouTube
// ---------------------------------------------------------------------------

fn norm_text(s: &str) -> String {
    s.trim()
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Mapeia nome de gênero (pt-BR, en, es) para id compatível com TMDb (ou hash estável >= 100_000).
pub fn genre_name_to_id(name: &str) -> Option<u32> {
    let n = norm_text(name);
    if n.is_empty() {
        return None;
    }
    let id = match n.as_str() {
        "acao" | "action" | "accion" => 28,
        "aventura" | "adventure" => 12,
        "animacao" | "animacoes" | "animation" | "animacion" | "desenho" => 16,
        "comedia" | "comedy" => 35,
        "crime" | "crimen" | "policial" => 80,
        "documentario" | "documentarios" | "documentary" | "documental" => 99,
        "drama" => 18,
        "familia" | "family" | "infantil" | "infantis" => 10751,
        "fantasia" | "fantasy" => 14,
        "historia" | "history" | "historico" => 36,
        "terror" | "horror" => 27,
        "musica" | "musical" | "music" => 10402,
        "misterio" | "mystery" => 9648,
        "romance" => 10749,
        "ficcao cientifica" | "science fiction" | "sci fi" | "ciencia ficcion" => 878,
        "suspense" | "thriller" => 53,
        "guerra" | "war" | "belica" => 10752,
        "faroeste" | "western" => 37,
        "cinema tv" | "tv movie" | "pelicula de tv" => 10770,
        "action adventure" | "acao e aventura" | "accion y aventura" => 10759,
        "kids" | "criancas" => 10762,
        "news" | "noticias" => 10763,
        "reality" | "reality tv" => 10764,
        "sci fi fantasy" | "ficcao e fantasia" | "ciencia ficcion y fantasia" => 10765,
        "soap" | "novela" => 10766,
        "talk" | "talk show" => 10767,
        "war politics" | "guerra e politica" => 10768,
        _ => {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for b in n.bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x100_0000_01b3);
            }
            100_000 + (h % 900_000) as u32
        }
    };
    Some(id)
}

fn collect_genre_ids(genres: &[String]) -> Vec<u32> {
    let mut ids = Vec::new();
    for g in genres {
        if let Some(id) = genre_name_to_id(g) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn split_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split([',', '/', ';']) {
        let t = part.trim();
        if !t.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

fn valid_yt_id(s: &str) -> Option<String> {
    let clean = s
        .trim()
        .split(['&', '?', '#', '/'])
        .next()
        .unwrap_or("")
        .trim();
    if (6..=20).contains(&clean.len())
        && clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Some(clean.to_string())
    } else {
        None
    }
}

/// Extrai a chave de vídeo do YouTube de um id puro ou de uma URL (`youtube.com`, `youtu.be`).
pub fn extract_youtube_key(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if !s.contains('/') && !s.contains(':') && !s.contains('.') {
        return valid_yt_id(s);
    }
    if let Some((_, rest)) = s.split_once("youtu.be/") {
        return valid_yt_id(rest);
    }
    if let Some((_, rest)) = s.split_once("youtube.com/") {
        if let Some((_, v)) = rest.split_once("v=") {
            return valid_yt_id(v);
        }
        for prefix in ["embed/", "shorts/", "v/", "live/"] {
            if let Some((_, tail)) = rest.split_once(prefix) {
                return valid_yt_id(tail);
            }
        }
    }
    None
}

/// Interpreta duração em segundos (`6480`, `"01:48:00"`, `"108 min"`, `"45"` como minutos se < 600?).
/// Para inteiros diretos de `duration_secs` use `val_i64`; para `duration` textual use esta função.
pub fn parse_duration_text(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains(':') {
        let parts: Vec<i64> = s
            .split(':')
            .map(|p| p.trim().parse::<i64>())
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let secs = match parts.as_slice() {
            [h, m, sec] => h * 3600 + m * 60 + sec,
            [m, sec] => m * 60 + sec,
            _ => return None,
        };
        return (secs > 0).then_some(secs);
    }
    let lower = s.to_ascii_lowercase();
    if let Some(num) = lower
        .strip_suffix("min")
        .or_else(|| lower.strip_suffix("mins"))
        .or_else(|| lower.strip_suffix('m'))
    {
        let mins = num.trim().parse::<i64>().ok()?;
        return (mins > 0).then_some(mins * 60);
    }
    if let Ok(n) = s.parse::<i64>() {
        if n <= 0 {
            return None;
        }
        // Xtream `episode_run_time` / `duration` numérico pequeno costuma ser minutos
        return Some(if n < 600 { n * 60 } else { n });
    }
    None
}

fn year_from_date(s: Option<&str>) -> Option<i32> {
    let d = s?.trim();
    if d.len() < 4 {
        return None;
    }
    let y: i32 = d.get(..4)?.parse().ok()?;
    (1880..=2100).contains(&y).then_some(y)
}

fn val_str(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(x) = v.get(*k) {
            match x {
                Value::String(s) => {
                    let t = s.trim();
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                }
                Value::Number(n) => return Some(n.to_string()),
                _ => {}
            }
        }
    }
    None
}

fn val_i64(v: &Value, keys: &[&str]) -> Option<i64> {
    for k in keys {
        if let Some(x) = v.get(*k) {
            if let Some(n) = x.as_i64() {
                return Some(n);
            }
            if let Some(f) = x.as_f64().filter(|f| f.is_finite()) {
                return Some(f.round() as i64);
            }
            if let Some(s) = x.as_str() {
                if let Ok(n) = s.trim().parse::<i64>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn val_u64(v: &Value, keys: &[&str]) -> Option<u64> {
    val_i64(v, keys).and_then(|n| u64::try_from(n).ok()).filter(|&n| n > 0)
}

fn val_f64(v: &Value, keys: &[&str]) -> Option<f64> {
    for k in keys {
        if let Some(x) = v.get(*k) {
            if let Some(f) = x.as_f64().filter(|f| f.is_finite() && *f > 0.0) {
                return Some((f * 10.0).round() / 10.0);
            }
            if let Some(s) = x.as_str() {
                if let Ok(f) = s.trim().replace(',', ".").parse::<f64>() {
                    if f.is_finite() && f > 0.0 {
                        return Some((f * 10.0).round() / 10.0);
                    }
                }
            }
        }
    }
    None
}

fn val_first_url(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(x) = v.get(*k) {
            match x {
                Value::String(s) if !s.trim().is_empty() => return Some(s.trim().to_string()),
                Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            return Some(s.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn parse_rating_from_xtream(info: &Value) -> Option<f64> {
    val_f64(info, &["rating"]).or_else(|| {
        val_f64(info, &["rating_5based"]).map(|r| ((r * 2.0) * 10.0).round() / 10.0)
    })
}

fn parse_xtream_cast(info: &Value) -> Vec<CastMember> {
    if let Some(arr) = info.get("cast").and_then(Value::as_array) {
        return arr
            .iter()
            .filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()))
            .take(MAX_CAST)
            .map(|name| CastMember {
                tmdb_id: None,
                name: name.to_string(),
                character: None,
                photo: None,
            })
            .collect();
    }
    val_str(info, &["cast", "actors"])
        .map(|s| {
            split_list(&s)
                .into_iter()
                .take(MAX_CAST)
                .map(|name| CastMember {
                    tmdb_id: None,
                    name,
                    character: None,
                    photo: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Parsers Xtream
// ---------------------------------------------------------------------------

/// Extrai metadados de `get_vod_info` (Xtream). Tolerante a painéis variados.
pub fn parse_xtream_vod_info(json: &str, now: i64) -> Result<MediaMetadata, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("vod_info inválido: {e}"))?;
    let info = root.get("info").filter(|v| v.is_object()).unwrap_or(&root);
    let movie_data = root.get("movie_data").unwrap_or(&Value::Null);

    let mut m = MediaMetadata::empty(MetadataKind::Vod, now);
    m.tmdb_id = val_u64(info, &["tmdb_id", "tmdb"]);
    m.title = val_str(info, &["name", "o_name"]).or_else(|| val_str(movie_data, &["name"]));
    m.plot = val_str(info, &["plot", "description", "overview"]);
    m.genres = val_str(info, &["genre", "genres"])
        .map(|s| split_list(&s))
        .unwrap_or_default();
    m.genre_ids = collect_genre_ids(&m.genres);
    m.duration_secs = val_i64(info, &["duration_secs"])
        .filter(|&d| d > 0)
        .or_else(|| val_str(info, &["duration"]).and_then(|s| parse_duration_text(&s)));
    m.release_date = val_str(info, &["releasedate", "releaseDate", "release_date"]);
    m.year = year_from_date(m.release_date.as_deref());
    m.provider_rating = parse_rating_from_xtream(info);
    m.poster = val_str(info, &["movie_image", "cover_big", "cover"]);
    m.backdrop = val_first_url(info, &["backdrop_path", "backdrop"]);
    m.cast = parse_xtream_cast(info);
    m.directors = val_str(info, &["director", "directors"])
        .map(|s| split_list(&s).into_iter().take(MAX_DIRECTORS).collect())
        .unwrap_or_default();
    m.trailer_youtube_key =
        val_str(info, &["youtube_trailer", "trailer"]).and_then(|s| extract_youtube_key(&s));
    Ok(m)
}

/// Extrai metadados ricos (série, elenco, direção, temporadas e episódios) de `get_series_info`.
pub fn parse_xtream_series_info(json: &str, now: i64) -> Result<MediaMetadata, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|e| format!("series_info inválido: {e}"))?;
    let info = root.get("info").filter(|v| v.is_object()).unwrap_or(&Value::Null);

    let mut m = MediaMetadata::empty(MetadataKind::Series, now);
    m.tmdb_id = val_u64(info, &["tmdb_id", "tmdb"]);
    m.title = val_str(info, &["name", "title"]);
    m.plot = val_str(info, &["plot", "description", "overview"]);
    m.genres = val_str(info, &["genre", "genres"])
        .map(|s| split_list(&s))
        .unwrap_or_default();
    m.genre_ids = collect_genre_ids(&m.genres);
    m.duration_secs = val_i64(info, &["episode_run_time", "duration_secs"])
        .filter(|&d| d > 0)
        .map(|d| if d < 600 { d * 60 } else { d })
        .or_else(|| val_str(info, &["duration"]).and_then(|s| parse_duration_text(&s)));
    m.release_date = val_str(info, &["releaseDate", "releasedate", "release_date"]);
    m.year = year_from_date(m.release_date.as_deref());
    m.provider_rating = parse_rating_from_xtream(info);
    m.poster = val_str(info, &["cover", "cover_big"]);
    m.backdrop = val_first_url(info, &["backdrop_path", "backdrop"]);
    m.cast = parse_xtream_cast(info);
    m.directors = val_str(info, &["director", "directors"])
        .map(|s| split_list(&s).into_iter().take(MAX_DIRECTORS).collect())
        .unwrap_or_default();
    m.trailer_youtube_key =
        val_str(info, &["youtube_trailer", "trailer"]).and_then(|s| extract_youtube_key(&s));

    let mut season_map: HashMap<u32, SeasonMeta> = HashMap::new();
    if let Some(seasons) = root.get("seasons").and_then(Value::as_array) {
        for s in seasons {
            let Some(num) = val_i64(s, &["season_number", "season"]).and_then(|n| u32::try_from(n).ok()) else {
                continue;
            };
            season_map.insert(
                num,
                SeasonMeta {
                    season: num,
                    name: val_str(s, &["name"]),
                    overview: val_str(s, &["overview", "plot"]),
                    air_date: val_str(s, &["air_date", "releaseDate"]),
                    poster: val_str(s, &["cover", "cover_big"]),
                    tmdb_loaded: false,
                    episodes: Vec::new(),
                },
            );
        }
    }

    if let Some(ep_obj) = root.get("episodes").and_then(Value::as_object) {
        for (s_key, list) in ep_obj {
            let season_num: u32 = s_key.trim().parse().unwrap_or(0);
            let Some(arr) = list.as_array() else { continue };
            let entry = season_map.entry(season_num).or_insert_with(|| SeasonMeta {
                season: season_num,
                name: None,
                overview: None,
                air_date: None,
                poster: None,
                tmdb_loaded: false,
                episodes: Vec::new(),
            });
            for (idx, ep) in arr.iter().enumerate() {
                let number = val_i64(ep, &["episode_num", "number"])
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(idx as u32 + 1);
                let ep_info = ep.get("info").filter(|v| v.is_object()).unwrap_or(&Value::Null);
                let dur = val_i64(ep_info, &["duration_secs"])
                    .filter(|&d| d > 0)
                    .or_else(|| {
                        val_str(ep_info, &["duration"]).and_then(|s| parse_duration_text(&s))
                    });
                entry.episodes.push(EpisodeMeta {
                    season: season_num,
                    number,
                    name: val_str(ep, &["title", "name"]),
                    overview: val_str(ep_info, &["plot", "overview"]),
                    rating: val_f64(ep_info, &["rating"]),
                    still: val_str(ep_info, &["movie_image", "still_path", "cover"]),
                    duration_secs: dur,
                    air_date: val_str(ep_info, &["releasedate", "air_date"]),
                });
            }
            entry.episodes.sort_by_key(|e| e.number);
        }
    }

    let mut seasons: Vec<SeasonMeta> = season_map.into_values().collect();
    seasons.sort_by_key(|s| s.season);
    m.seasons = seasons;
    Ok(m)
}

// ---------------------------------------------------------------------------
// Parsers TMDb
// ---------------------------------------------------------------------------

fn tmdb_img(base: &str, path: Option<&str>) -> Option<String> {
    let p = path?.trim();
    if p.is_empty() {
        return None;
    }
    if p.starts_with("http://") || p.starts_with("https://") {
        return Some(p.to_string());
    }
    if p.starts_with('/') {
        Some(format!("{base}{p}"))
    } else {
        Some(format!("{base}/{p}"))
    }
}

/// Escolhe o melhor resultado de `/search/movie` ou `/search/tv` por capa ou título+ano.
pub fn pick_tmdb_search_hit(
    json: &str,
    title: &str,
    year: Option<i32>,
    poster_file: Option<&str>,
) -> Option<u64> {
    let v: Value = serde_json::from_str(json).ok()?;
    let results = v.get("results")?.as_array()?;
    if results.is_empty() {
        return None;
    }
    if let Some(pf) = poster_file.filter(|p| !p.is_empty()) {
        if let Some(hit) = results.iter().find(|r| {
            r.get("poster_path")
                .and_then(Value::as_str)
                .is_some_and(|p| p == pf)
        }) {
            if let Some(id) = val_u64(hit, &["id"]) {
                return Some(id);
            }
        }
    }
    let target = norm_text(title);
    let mut best: Option<(i32, u64)> = None;
    for (idx, hit) in results.iter().enumerate() {
        let Some(id) = val_u64(hit, &["id"]) else { continue };
        let h_title = val_str(hit, &["title", "name", "original_title", "original_name"])
            .map(|t| norm_text(&t))
            .unwrap_or_default();
        let h_year = year_from_date(
            val_str(hit, &["release_date", "first_air_date"]).as_deref(),
        );
        let mut score = -(idx as i32);
        if !target.is_empty() && h_title == target {
            score += 100;
        } else if !target.is_empty() && (h_title.contains(&target) || target.contains(&h_title)) {
            score += 40;
        }
        if let (Some(y), Some(hy)) = (year, h_year) {
            if y == hy {
                score += 50;
            } else if (y - hy).abs() <= 1 {
                score += 20;
            }
        }
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

/// Constrói caminho de detalhes do TMDb com `credits,videos,external_ids` (sem a chave).
pub fn tmdb_details_path(kind: MetadataKind, tmdb_id: u64, lang: &str) -> String {
    let l = if lang.trim().is_empty() { "pt-BR" } else { lang.trim() };
    format!(
        "/{}/{tmdb_id}?language={l}&append_to_response=credits,videos,external_ids&include_video_language=pt,en,null",
        kind.tmdb_media()
    )
}

/// Constrói caminho de busca do TMDb (sem a chave).
pub fn tmdb_search_path(kind: MetadataKind, title: &str, year: Option<i32>, lang: &str) -> String {
    let l = if lang.trim().is_empty() { "pt-BR" } else { lang.trim() };
    let mut q = String::with_capacity(title.len() + 16);
    for b in title.trim().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            q.push(b as char);
        } else {
            q.push_str(&format!("%{b:02X}"));
        }
    }
    let mut p = format!(
        "/search/{}?query={q}&include_adult=false&page=1&language={l}",
        kind.tmdb_media()
    );
    if let Some(y) = year {
        let param = match kind {
            MetadataKind::Vod => "year",
            MetadataKind::Series => "first_air_date_year",
        };
        p.push_str(&format!("&{param}={y}"));
    }
    p
}

/// Constrói caminho de temporada do TMDb `/tv/{id}/season/{n}` (sem a chave).
pub fn tmdb_season_path(tmdb_id: u64, season: u32, lang: &str) -> String {
    let l = if lang.trim().is_empty() { "pt-BR" } else { lang.trim() };
    format!("/tv/{tmdb_id}/season/{season}?language={l}")
}

fn pick_tmdb_trailer(videos: &Value) -> Option<String> {
    let results = videos.get("results").and_then(Value::as_array)?;
    let mut best: Option<(i32, String)> = None;
    for v in results {
        let site = val_str(v, &["site"]).unwrap_or_default();
        if !site.eq_ignore_ascii_case("YouTube") {
            continue;
        }
        let Some(key) = val_str(v, &["key"]).and_then(|k| valid_yt_id(&k)) else {
            continue;
        };
        let kind = val_str(v, &["type"]).unwrap_or_default();
        let official = v.get("official").and_then(Value::as_bool).unwrap_or(false);
        let iso_639 = val_str(v, &["iso_639_1"]).unwrap_or_default();
        let mut score = if kind.eq_ignore_ascii_case("Trailer") {
            100
        } else if kind.eq_ignore_ascii_case("Teaser") {
            50
        } else {
            10
        };
        if official {
            score += 20;
        }
        if iso_639.eq_ignore_ascii_case("pt") {
            score += 10;
        } else if iso_639.eq_ignore_ascii_case("en") {
            score += 5;
        }
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, key));
        }
    }
    best.map(|(_, k)| k)
}

/// Interpreta `/movie/{id}` ou `/tv/{id}` com `append_to_response=credits,videos,external_ids`.
pub fn parse_tmdb_details(
    kind: MetadataKind,
    json: &str,
    now: i64,
) -> Result<MediaMetadata, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("tmdb inválido: {e}"))?;
    let mut m = MediaMetadata::empty(kind, now);
    m.origin = MetadataOrigin::Tmdb;
    m.tmdb_fetched_at = now;
    m.tmdb_id = val_u64(&v, &["id"]);
    m.imdb_id = val_str(&v, &["imdb_id"])
        .or_else(|| v.get("external_ids").and_then(|e| val_str(e, &["imdb_id"])))
        .filter(|id| id.starts_with("tt"));
    m.title = val_str(&v, &["title", "name"]);
    m.plot = val_str(&v, &["overview"]);
    if let Some(arr) = v.get("genres").and_then(Value::as_array) {
        for g in arr {
            if let Some(name) = val_str(g, &["name"]) {
                let id = val_u64(g, &["id"])
                    .and_then(|n| u32::try_from(n).ok())
                    .or_else(|| genre_name_to_id(&name));
                if !m.genres.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                    m.genres.push(name);
                }
                if let Some(gid) = id {
                    if !m.genre_ids.contains(&gid) {
                        m.genre_ids.push(gid);
                    }
                }
            }
        }
    }
    m.duration_secs = match kind {
        MetadataKind::Vod => val_i64(&v, &["runtime"]).filter(|&r| r > 0).map(|r| r * 60),
        MetadataKind::Series => v
            .get("episode_run_time")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_i64)
            .filter(|&r| r > 0)
            .map(|r| r * 60),
    };
    m.release_date = val_str(&v, &["release_date", "first_air_date"]);
    m.year = year_from_date(m.release_date.as_deref());
    m.tmdb_rating = val_f64(&v, &["vote_average"]);
    m.poster = tmdb_img(TMDB_IMG_POSTER, val_str(&v, &["poster_path"]).as_deref());
    m.backdrop = tmdb_img(
        TMDB_IMG_BACKDROP,
        val_str(&v, &["backdrop_path"]).as_deref(),
    );

    if let Some(credits) = v.get("credits") {
        if let Some(cast) = credits.get("cast").and_then(Value::as_array) {
            for c in cast.iter().take(MAX_CAST) {
                let Some(name) = val_str(c, &["name", "original_name"]) else {
                    continue;
                };
                m.cast.push(CastMember {
                    tmdb_id: val_u64(c, &["id"]),
                    name,
                    character: val_str(c, &["character"]),
                    photo: tmdb_img(TMDB_IMG_CAST, val_str(c, &["profile_path"]).as_deref()),
                });
            }
        }
        if let Some(crew) = credits.get("crew").and_then(Value::as_array) {
            for c in crew {
                let job = val_str(c, &["job"]).unwrap_or_default();
                if job.eq_ignore_ascii_case("Director") {
                    if let Some(name) = val_str(c, &["name"]) {
                        if !m.directors.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                            m.directors.push(name);
                            if m.directors.len() >= MAX_DIRECTORS {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    if m.directors.is_empty() && kind == MetadataKind::Series {
        if let Some(created) = v.get("created_by").and_then(Value::as_array) {
            for c in created.iter().take(MAX_DIRECTORS) {
                if let Some(name) = val_str(c, &["name"]) {
                    if !m.directors.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                        m.directors.push(name);
                    }
                }
            }
        }
    }
    if let Some(videos) = v.get("videos") {
        m.trailer_youtube_key = pick_tmdb_trailer(videos);
    }
    if kind == MetadataKind::Series {
        if let Some(seasons) = v.get("seasons").and_then(Value::as_array) {
            for s in seasons {
                let Some(num) = val_i64(s, &["season_number"]).and_then(|n| u32::try_from(n).ok()) else {
                    continue;
                };
                m.seasons.push(SeasonMeta {
                    season: num,
                    name: val_str(s, &["name"]),
                    overview: val_str(s, &["overview"]),
                    air_date: val_str(s, &["air_date"]),
                    poster: tmdb_img(TMDB_IMG_CAST, val_str(s, &["poster_path"]).as_deref()),
                    tmdb_loaded: false,
                    episodes: Vec::new(),
                });
            }
            m.seasons.sort_by_key(|s| s.season);
        }
    }
    Ok(m)
}

/// Interpreta `/tv/{id}/season/{n}` do TMDb.
pub fn parse_tmdb_season(json: &str) -> Result<SeasonMeta, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("season tmdb inválido: {e}"))?;
    let season = val_i64(&v, &["season_number"])
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| "season_number ausente".to_string())?;
    let mut episodes = Vec::new();
    if let Some(arr) = v.get("episodes").and_then(Value::as_array) {
        for ep in arr {
            let Some(number) = val_i64(ep, &["episode_number"]).and_then(|n| u32::try_from(n).ok()) else {
                continue;
            };
            episodes.push(EpisodeMeta {
                season,
                number,
                name: val_str(ep, &["name"]),
                overview: val_str(ep, &["overview"]),
                rating: val_f64(ep, &["vote_average"]),
                still: tmdb_img(TMDB_IMG_STILL, val_str(ep, &["still_path"]).as_deref()),
                duration_secs: val_i64(ep, &["runtime"]).filter(|&r| r > 0).map(|r| r * 60),
                air_date: val_str(ep, &["air_date"]),
            });
        }
        episodes.sort_by_key(|e| e.number);
    }
    Ok(SeasonMeta {
        season,
        name: val_str(&v, &["name"]),
        overview: val_str(&v, &["overview"]),
        air_date: val_str(&v, &["air_date"]),
        poster: tmdb_img(TMDB_IMG_CAST, val_str(&v, &["poster_path"]).as_deref()),
        tmdb_loaded: true,
        episodes,
    })
}

// ---------------------------------------------------------------------------
// Mescla entre fontes (Provedor + TMDb) e Temporada
// ---------------------------------------------------------------------------

fn pick_opt<T>(dst: &mut Option<T>, src: Option<T>, prefer_src: bool) {
    if let Some(v) = src {
        if prefer_src || dst.is_none() {
            *dst = Some(v);
        }
    }
}

fn merge_season(base: &mut SeasonMeta, incoming: SeasonMeta, prefer_incoming_text: bool) {
    pick_opt(&mut base.name, incoming.name, prefer_incoming_text);
    pick_opt(&mut base.overview, incoming.overview, prefer_incoming_text);
    pick_opt(&mut base.air_date, incoming.air_date, false);
    pick_opt(&mut base.poster, incoming.poster, false);
    if incoming.tmdb_loaded {
        base.tmdb_loaded = true;
    }
    for ep in incoming.episodes {
        if let Some(ex) = base.episodes.iter_mut().find(|e| e.number == ep.number) {
            pick_opt(&mut ex.name, ep.name, prefer_incoming_text);
            pick_opt(&mut ex.overview, ep.overview, prefer_incoming_text);
            pick_opt(&mut ex.rating, ep.rating, prefer_incoming_text);
            pick_opt(&mut ex.still, ep.still, prefer_incoming_text);
            pick_opt(&mut ex.duration_secs, ep.duration_secs, false);
            pick_opt(&mut ex.air_date, ep.air_date, false);
        } else {
            base.episodes.push(ep);
        }
    }
    base.episodes.sort_by_key(|e| e.number);
}

/// Mescla metadados existentes (ex.: provedor Xtream) com novos metadados (ex.: TMDb).
pub fn merge_metadata(existing: Option<MediaMetadata>, incoming: MediaMetadata) -> MediaMetadata {
    let Some(mut base) = existing else {
        return incoming;
    };
    let incoming_tmdb = incoming.origin.uses_tmdb();
    let base_provider = matches!(base.origin, MetadataOrigin::Provider | MetadataOrigin::Merged);
    base.origin = if incoming_tmdb && base_provider {
        MetadataOrigin::Merged
    } else if incoming_tmdb || base.origin.uses_tmdb() {
        if base_provider {
            MetadataOrigin::Merged
        } else {
            MetadataOrigin::Tmdb
        }
    } else {
        MetadataOrigin::Provider
    };
    base.tmdb_id = incoming.tmdb_id.or(base.tmdb_id);
    base.imdb_id = incoming.imdb_id.or(base.imdb_id);
    pick_opt(&mut base.title, incoming.title, false);
    pick_opt(&mut base.plot, incoming.plot, incoming_tmdb);
    if !incoming.genres.is_empty() && (base.genres.is_empty() || incoming_tmdb) {
        base.genres = incoming.genres;
        base.genre_ids = incoming.genre_ids;
    } else if base.genre_ids.is_empty() && !incoming.genre_ids.is_empty() {
        base.genre_ids = incoming.genre_ids;
    }
    if base.duration_secs.is_none() {
        base.duration_secs = incoming.duration_secs;
    }
    if base.release_date.is_none() {
        base.release_date = incoming.release_date;
    }
    if base.year.is_none() {
        base.year = incoming.year;
    }
    if incoming.tmdb_rating.is_some() {
        base.tmdb_rating = incoming.tmdb_rating;
    }
    if incoming.provider_rating.is_some() {
        base.provider_rating = incoming.provider_rating;
    }
    if base.poster.is_none() {
        base.poster = incoming.poster;
    }
    if incoming.backdrop.is_some() && (base.backdrop.is_none() || incoming_tmdb) {
        base.backdrop = incoming.backdrop;
    }
    // Elenco com fotos (TMDb) enriquece elenco sem fotos do provedor
    if !incoming.cast.is_empty()
        && (base.cast.is_empty() || (incoming_tmdb && (base.cast.iter().all(|c| c.photo.is_none()) || base.cast.iter().all(|c| c.tmdb_id.is_none()))))
    {
        base.cast = incoming.cast;
    }
    if base.directors.is_empty() && !incoming.directors.is_empty() {
        base.directors = incoming.directors;
    }
    if base.trailer_youtube_key.is_none() {
        base.trailer_youtube_key = incoming.trailer_youtube_key;
    }
    for s in incoming.seasons {
        if let Some(ex) = base.seasons.iter_mut().find(|x| x.season == s.season) {
            merge_season(ex, s, incoming_tmdb);
        } else {
            base.seasons.push(s);
        }
    }
    base.seasons.sort_by_key(|s| s.season);
    base.fetched_at = base.fetched_at.max(incoming.fetched_at);
    base.tmdb_fetched_at = base.tmdb_fetched_at.max(incoming.tmdb_fetched_at);
    if incoming_tmdb {
        base.tmdb_search_missed_at = None;
    } else if base.tmdb_search_missed_at.is_none() {
        base.tmdb_search_missed_at = incoming.tmdb_search_missed_at;
    }
    base.last_accessed = base.last_accessed.max(incoming.last_accessed);
    base
}

/// Incorpora os detalhes de uma temporada do TMDb aos metadados já em cache.
pub fn apply_season_metadata(meta: &mut MediaMetadata, season: SeasonMeta, now: i64) {
    meta.origin = match meta.origin {
        MetadataOrigin::Provider => MetadataOrigin::Merged,
        other => other,
    };
    meta.fetched_at = meta.fetched_at.max(now);
    if meta.tmdb_fetched_at == 0 {
        meta.tmdb_fetched_at = now;
    }
    meta.last_accessed = meta.last_accessed.max(now);
    if let Some(ex) = meta.seasons.iter_mut().find(|s| s.season == season.season) {
        merge_season(ex, season, true);
    } else {
        meta.seasons.push(season);
        meta.seasons.sort_by_key(|s| s.season);
    }
}

// ---------------------------------------------------------------------------
// Cache local com validade (30 dias) e limite de tamanho
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct MetadataCache {
    ttl_secs: i64,
    max_entries: usize,
    max_bytes: usize,
    entries: HashMap<String, MediaMetadata>,
}

impl Default for MetadataCache {
    fn default() -> Self {
        Self::new(METADATA_TTL_SECS, METADATA_MAX_ENTRIES, METADATA_MAX_BYTES)
    }
}

impl MetadataCache {
    pub fn new(ttl_secs: i64, max_entries: usize, max_bytes: usize) -> Self {
        Self {
            ttl_secs: ttl_secs.max(1),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1024),
            entries: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Todas as entradas guardadas (ordem indefinida); não atualiza o LRU.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &MediaMetadata)> {
        self.entries.iter()
    }

    pub fn is_expired(&self, m: &MediaMetadata, now: i64) -> bool {
        m.fetched_at > 0 && now.saturating_sub(m.fetched_at) > self.ttl_secs
    }

    /// Remove entradas cujo cache do TMDb passou do limite máximo de 180 dias (6 meses).
    pub fn purge_expired(&mut self, now: i64) -> Vec<String> {
        if now <= 0 {
            return Vec::new();
        }
        let expired: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, m)| m.is_tmdb_cache_expired(now))
            .map(|(k, _)| k.clone())
            .collect();
        for k in &expired {
            self.entries.remove(k);
        }
        expired
    }

    /// Lê do cache atualizando LRU (`last_accessed`). Entradas vencidas (30d) seguem disponíveis
    /// offline até o limite máximo de 180 dias (6 meses) para dados do TMDb; depois são descartadas.
    pub fn get(&mut self, id: &str, now: i64) -> Option<&MediaMetadata> {
        if self.entries.get(id).is_some_and(|m| m.is_tmdb_cache_expired(now)) {
            self.entries.remove(id);
            return None;
        }
        if let Some(m) = self.entries.get_mut(id) {
            m.last_accessed = now;
        }
        self.entries.get(id)
    }

    /// Leitura imutável (não atualiza LRU; usada em páginas/resumos e recomendações).
    pub fn peek(&self, id: &str, now: Option<i64>) -> Option<&MediaMetadata> {
        self.entries
            .get(id)
            .filter(|m| !now.is_some_and(|t| m.is_tmdb_cache_expired(t)))
    }

    pub fn put(&mut self, id: String, meta: MediaMetadata, now: i64) {
        self.put_evicting(id, meta, now);
    }

    /// Como `put`, devolvendo os ids que a poda LRU expulsou (para quem guarda dados derivados deles).
    pub fn put_evicting(&mut self, id: String, mut meta: MediaMetadata, now: i64) -> Vec<String> {
        meta.last_accessed = now;
        if meta.fetched_at <= 0 {
            meta.fetched_at = now;
        }
        self.entries.insert(id, meta);
        self.prune()
    }

    pub fn remove_prefix(&mut self, source_prefix: &str) {
        self.entries.retain(|k, _| !k.starts_with(source_prefix));
    }

    fn approx_bytes(m: &MediaMetadata) -> usize {
        serde_json::to_string(m).map_or(256, |s| s.len() + 32)
    }

    fn prune(&mut self) -> Vec<String> {
        let mut evicted = Vec::new();
        if self.entries.len() <= self.max_entries {
            let total: usize = self.entries.values().map(Self::approx_bytes).sum();
            if total <= self.max_bytes {
                return evicted;
            }
        }
        let mut order: Vec<(String, i64, usize)> = self
            .entries
            .iter()
            .map(|(k, m)| (k.clone(), m.last_accessed, Self::approx_bytes(m)))
            .collect();
        // mais antigos primeiro
        order.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        let mut total: usize = order.iter().map(|(_, _, b)| *b).sum();
        let mut count = order.len();
        for (k, _, b) in order {
            if count <= self.max_entries && total <= self.max_bytes {
                break;
            }
            self.entries.remove(&k);
            evicted.push(k);
            count = count.saturating_sub(1);
            total = total.saturating_sub(b);
        }
        evicted
    }

    pub fn export_json(&self) -> String {
        serde_json::to_string(&self.entries).unwrap_or_else(|_| "{}".to_string())
    }

    /// Como [`MetadataCache::export_json`], sem as entradas de `skip` (ex.: abertas em sessão anônima,
    /// que não devem sobreviver a um reinício e virar candidatas de recomendação).
    pub fn export_json_except(&self, skip: &std::collections::HashSet<String>) -> String {
        if skip.is_empty() {
            return self.export_json();
        }
        let kept: HashMap<&String, &MediaMetadata> = self.entries.iter().filter(|(k, _)| !skip.contains(*k)).collect();
        serde_json::to_string(&kept).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn import_json(&mut self, json: &str, now: i64) -> Result<usize, String> {
        let mut map: HashMap<String, MediaMetadata> =
            serde_json::from_str(json).map_err(|e| format!("cache de metadados inválido: {e}"))?;
        if now > 0 {
            map.retain(|_, m| !m.is_tmdb_cache_expired(now));
        }
        self.entries = map;
        self.prune();
        Ok(self.entries.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XTREAM_VOD: &str = r#"{
      "info": {
        "movie_image": "http://prov.invalid/poster.jpg",
        "tmdb_id": "12345",
        "backdrop_path": ["http://prov.invalid/back.jpg"],
        "youtube_trailer": "https://www.youtube.com/watch?v=dQw4w9WgXcQ&feature=share",
        "genre": "Drama / Suspense",
        "plot": "Sinopse ficticia do filme.",
        "cast": "Ana Silva, Joao Souza",
        "director": "Maria Diretora",
        "releasedate": "2024-05-10",
        "duration": "01:48:00",
        "rating_5based": 4.2
      },
      "movie_data": {"stream_id": 99, "name": "Filme Ficticio"}
    }"#;

    const SAMPLE_XTREAM_SERIES: &str = r#"{
      "seasons": [
        {"season_number": 1, "name": "Temporada 1", "overview": "Inicio da historia.", "air_date": "2023-02-01"}
      ],
      "info": {
        "name": "Serie Ficticia",
        "cover": "http://prov.invalid/s.jpg",
        "plot": "Descricao da serie.",
        "cast": "Ator Um, Atriz Dois",
        "director": "Criador Exemplo",
        "genre": "Ficção Científica, Mistério",
        "releaseDate": "2023-02-01",
        "rating": "8.4",
        "episode_run_time": "45",
        "youtube_trailer": "abc123XYZ_0"
      },
      "episodes": {
        "1": [
          {
            "id": "501",
            "episode_num": 1,
            "title": "Piloto",
            "info": {
              "plot": "Primeiro episodio.",
              "rating": "8.1",
              "duration_secs": 2700,
              "movie_image": "http://prov.invalid/ep1.jpg",
              "releasedate": "2023-02-01"
            }
          }
        ]
      }
    }"#;

    const SAMPLE_TMDB_MOVIE: &str = r#"{
      "id": 550,
      "title": "Filme Exemplo TMDb",
      "overview": "Sinopse completa do TMDb.",
      "release_date": "2024-07-19",
      "runtime": 108,
      "vote_average": 7.84,
      "poster_path": "/p123.jpg",
      "backdrop_path": "/b456.jpg",
      "genres": [{"id": 18, "name": "Drama"}, {"id": 53, "name": "Suspense"}],
      "external_ids": {"imdb_id": "tt1234567"},
      "credits": {
        "cast": [
          {"name": "Ator Principal", "character": "Detetive", "profile_path": "/c1.jpg"},
          {"name": "Atriz Sem Foto", "character": "Jornalista", "profile_path": null}
        ],
        "crew": [
          {"name": "Roteirista X", "job": "Writer"},
          {"name": "Diretora Y", "job": "Director"}
        ]
      },
      "videos": {
        "results": [
          {"site": "YouTube", "key": "teaserKey01", "type": "Teaser", "official": true, "iso_639_1": "en"},
          {"site": "YouTube", "key": "trOfficial1", "type": "Trailer", "official": true, "iso_639_1": "pt"}
        ]
      }
    }"#;

    const SAMPLE_TMDB_SEASON: &str = r#"{
      "season_number": 1,
      "name": "Temporada 1",
      "overview": "Resumo da temporada no TMDb.",
      "air_date": "2023-02-01",
      "episodes": [
        {
          "episode_number": 1,
          "name": "Piloto",
          "overview": "Sinopse detalhada do episodio 1.",
          "vote_average": 8.6,
          "runtime": 46,
          "still_path": "/ep1still.jpg",
          "air_date": "2023-02-01"
        }
      ]
    }"#;

    #[test]
    fn extrai_chave_youtube_de_varios_formatos() {
        assert_eq!(extract_youtube_key("dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(
            extract_youtube_key("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=10").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_key("https://youtu.be/abc123XYZ_0?si=foo").as_deref(),
            Some("abc123XYZ_0")
        );
        assert_eq!(
            extract_youtube_key("https://www.youtube.com/embed/trOfficial1").as_deref(),
            Some("trOfficial1")
        );
        assert_eq!(extract_youtube_key(""), None);
        assert_eq!(extract_youtube_key("https://vimeo.com/123456"), None);
    }

    #[test]
    fn interpreta_xtream_vod_e_series() {
        let v = parse_xtream_vod_info(SAMPLE_XTREAM_VOD, 1_000).unwrap();
        assert_eq!(v.origin, MetadataOrigin::Provider);
        assert_eq!(v.tmdb_id, Some(12345));
        assert_eq!(v.genres, vec!["Drama", "Suspense"]);
        assert_eq!(v.genre_ids, vec![18, 53]);
        assert_eq!(v.duration_secs, Some(6480));
        assert_eq!(v.year, Some(2024));
        assert_eq!(v.provider_rating, Some(8.4));
        assert_eq!(v.directors, vec!["Maria Diretora"]);
        assert_eq!(v.cast.len(), 2);
        assert_eq!(v.trailer_youtube_key.as_deref(), Some("dQw4w9WgXcQ"));

        let s = parse_xtream_series_info(SAMPLE_XTREAM_SERIES, 1_000).unwrap();
        assert_eq!(s.duration_secs, Some(2700));
        assert_eq!(s.seasons.len(), 1);
        assert_eq!(s.seasons[0].overview.as_deref(), Some("Inicio da historia."));
        assert_eq!(s.seasons[0].episodes[0].rating, Some(8.1));
        assert_eq!(s.trailer_youtube_key.as_deref(), Some("abc123XYZ_0"));
    }

    #[test]
    fn interpreta_tmdb_detalhes_e_temporada_e_mescla_origem() {
        let tmdb = parse_tmdb_details(MetadataKind::Vod, SAMPLE_TMDB_MOVIE, 2_000).unwrap();
        assert_eq!(tmdb.origin, MetadataOrigin::Tmdb);
        assert_eq!(tmdb.tmdb_id, Some(550));
        assert_eq!(tmdb.imdb_id.as_deref(), Some("tt1234567"));
        assert_eq!(tmdb.duration_secs, Some(6480));
        assert_eq!(tmdb.tmdb_rating, Some(7.8));
        assert_eq!(tmdb.directors, vec!["Diretora Y"]);
        assert_eq!(tmdb.cast[0].photo.as_deref(), Some("https://image.tmdb.org/t/p/w185/c1.jpg"));
        assert_eq!(tmdb.cast[1].photo, None);
        assert_eq!(tmdb.trailer_youtube_key.as_deref(), Some("trOfficial1"));

        let prov = parse_xtream_vod_info(SAMPLE_XTREAM_VOD, 1_000).unwrap();
        let merged = merge_metadata(Some(prov), tmdb);
        assert_eq!(merged.origin, MetadataOrigin::Merged);
        assert!(merged.origin.uses_tmdb());
        // elenco sem foto do provedor é substituído pelo elenco com fotos w185 do TMDb
        assert_eq!(merged.cast[0].name, "Ator Principal");
        // nota do provedor preservada ao lado da nota TMDb
        assert_eq!(merged.provider_rating, Some(8.4));
        assert_eq!(merged.tmdb_rating, Some(7.8));

        let mut ser = parse_xtream_series_info(SAMPLE_XTREAM_SERIES, 1_000).unwrap();
        let sea = parse_tmdb_season(SAMPLE_TMDB_SEASON).unwrap();
        apply_season_metadata(&mut ser, sea, 2_000);
        assert!(ser.origin.uses_tmdb());
        assert_eq!(ser.seasons[0].overview.as_deref(), Some("Resumo da temporada no TMDb."));
        assert_eq!(
            ser.seasons[0].episodes[0].still.as_deref(),
            Some("https://image.tmdb.org/t/p/w300/ep1still.jpg")
        );
        assert_eq!(ser.seasons[0].episodes[0].rating, Some(8.6));
    }

    #[test]
    fn exportacao_sem_as_entradas_anonimas() {
        let mut cache = MetadataCache::new(METADATA_TTL_SECS, 10, 10_000);
        cache.put("normal".into(), MediaMetadata::empty(MetadataKind::Vod, 100), 100);
        cache.put("anonimo".into(), MediaMetadata::empty(MetadataKind::Vod, 100), 100);
        let skip: std::collections::HashSet<String> = ["anonimo".to_string()].into_iter().collect();
        let mut restored = MetadataCache::new(METADATA_TTL_SECS, 10, 10_000);
        restored.import_json(&cache.export_json_except(&skip), 100).unwrap();
        assert!(restored.peek("normal", Some(100)).is_some());
        assert!(restored.peek("anonimo", Some(100)).is_none());
        assert_eq!(cache.export_json_except(&Default::default()), cache.export_json());
    }

    #[test]
    fn cache_respeita_validade_30_dias_e_limite_tamanho() {
        let mut cache = MetadataCache::new(METADATA_TTL_SECS, 2, 10_000);
        cache.put("a".into(), MediaMetadata::empty(MetadataKind::Vod, 100), 100);
        cache.put("b".into(), MediaMetadata::empty(MetadataKind::Vod, 100), 101);
        // toca "a" para torná-lo mais recente que "b"
        assert!(cache.get("a", 200).is_some());
        cache.put("c".into(), MediaMetadata::empty(MetadataKind::Vod, 201), 201);
        assert_eq!(cache.len(), 2);
        assert!(cache.peek("a", Some(201)).is_some());
        assert!(cache.peek("b", Some(201)).is_none(), "LRU despejou o mais antigo");

        // após 30 dias + 1 s, é marcada como vencida mas continua disponível offline
        let after_30d = 201 + METADATA_TTL_SECS + 1;
        let stale_a = cache
            .get("a", after_30d)
            .expect("entrada vencida segue offline")
            .clone();
        assert!(cache.is_expired(&stale_a, after_30d));
        assert!(!stale_a.is_fresh(after_30d));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn cache_tmdb_expira_apos_180_dias() {
        let mut cache = MetadataCache::new(METADATA_TTL_SECS, 10, 10_000);
        let mut tmdb = MediaMetadata::empty(MetadataKind::Vod, 1_000);
        tmdb.origin = MetadataOrigin::Tmdb;
        tmdb.tmdb_fetched_at = 1_000;
        tmdb.tmdb_id = Some(42);
        let prov = MediaMetadata::empty(MetadataKind::Vod, 1_000);
        cache.put("t".into(), tmdb, 1_000);
        cache.put("p".into(), prov, 1_000);

        // Relógio de fábrica (2020) não apaga dado de 2026; relógio plausível descarta data do futuro.
        let factory_clock = 1_577_836_800;
        let mut recent = MediaMetadata::empty(MetadataKind::Vod, CLOCK_FLOOR_SECS + 86_400);
        recent.origin = MetadataOrigin::Merged;
        recent.tmdb_fetched_at = recent.fetched_at;
        assert!(!recent.is_tmdb_cache_expired(factory_clock));
        recent.tmdb_fetched_at = CLOCK_FLOOR_SECS + 30 * 86_400;
        assert!(recent.is_tmdb_cache_expired(CLOCK_FLOOR_SECS));

        let before_6m = 1_000 + TMDB_MAX_CACHE_SECS;
        assert!(cache.peek("t", Some(before_6m)).is_some());
        assert!(cache.get("t", before_6m).is_some());

        let after_6m = 1_000 + TMDB_MAX_CACHE_SECS + 1;
        assert!(cache.peek("t", Some(after_6m)).is_none());
        assert!(cache.get("t", after_6m).is_none());
        assert_eq!(cache.len(), 1, "entrada TMDb vencida >180d foi removida");
        assert!(cache.get("p", after_6m).is_some(), "entrada só do provedor permanece");

        let mut tmdb2 = MediaMetadata::empty(MetadataKind::Vod, 1_000);
        tmdb2.origin = MetadataOrigin::Merged;
        tmdb2.tmdb_fetched_at = 1_000;
        cache.put("m".into(), tmdb2, 1_000);
        let exported = cache.export_json();
        let mut restored = MetadataCache::new(METADATA_TTL_SECS, 10, 10_000);
        assert_eq!(restored.import_json(&exported, after_6m).unwrap(), 1);
        assert!(restored.peek("m", None).is_none());
        assert!(restored.peek("p", None).is_some());
    }

    #[test]
    fn escolhe_candidato_tmdb_por_capa_ou_titulo_e_ano() {
        let search = r#"{"results":[
            {"id":1,"title":"Outro Filme","release_date":"2010-01-01","poster_path":"/x.jpg"},
            {"id":2,"title":"Filme Bom","release_date":"2024-03-01","poster_path":"/abc.jpg"}
        ]}"#;
        assert_eq!(pick_tmdb_search_hit(search, "Filme Bom", Some(2024), Some("/abc.jpg")), Some(2));
        assert_eq!(pick_tmdb_search_hit(search, "Filme Bom", Some(2024), None), Some(2));
    }
}
