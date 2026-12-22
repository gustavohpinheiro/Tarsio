// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A2 — Modelo Xtream (API JSON de painel) com desserialização tolerante e construção de URLs.
//!
//! Painéis diferentes enviam números como texto, textos vazios no lugar de `null`,
//! booleanos como `"0"`/`"1"` e listas vazias no lugar de objetos. Os desserializadores
//! deste módulo absorvem essas variações sem falhar.

use std::collections::BTreeMap;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

use crate::model::{CatchupConfig, CatchupMode, Channel, Episode, Programme, StreamOptions, Vod};
use crate::timeutil::to_civil;

// ---------------------------------------------------------------------------
// Desserializadores tolerantes
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(untagged)]
enum Lax {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

fn lax_i64(v: Lax) -> Option<i64> {
    match v {
        Lax::Bool(b) => Some(b as i64),
        Lax::Int(i) => Some(i),
        Lax::Float(f) if f.is_finite() => Some(f as i64),
        Lax::Float(_) => None,
        Lax::Str(s) => {
            let s = s.trim();
            if s.is_empty() {
                None
            } else {
                s.parse::<i64>().ok().or_else(|| {
                    s.parse::<f64>()
                        .ok()
                        .filter(|f| f.is_finite())
                        .map(|f| f as i64)
                })
            }
        }
    }
}

/// número-ou-texto → `Option<i64>`; texto vazio → `None`.
pub fn de_opt_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(Option::<Lax>::deserialize(d)?.and_then(lax_i64))
}

/// número-ou-texto → `Option<f64>`; texto vazio ou inválido → `None`.
pub fn de_opt_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Option::<Lax>::deserialize(d)?.and_then(|v| match v {
        Lax::Bool(b) => Some(b as i64 as f64),
        Lax::Int(i) => Some(i as f64),
        Lax::Float(f) => Some(f),
        Lax::Str(s) => s.trim().parse::<f64>().ok(),
    }))
}

/// `1`/`"1"`/`true` → `Some(true)`; `0`/`"0"`/`false` → `Some(false)`; vazio → `None`.
pub fn de_opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(Option::<Lax>::deserialize(d)?.and_then(|v| match v {
        Lax::Bool(b) => Some(b),
        Lax::Int(i) => Some(i != 0),
        Lax::Float(f) => Some(f != 0.0),
        Lax::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "sim" => Some(true),
            "0" | "false" | "no" | "não" | "nao" => Some(false),
            _ => None,
        },
    }))
}

/// texto-ou-número → `Option<String>`; texto vazio → `None`.
pub fn de_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<Lax>::deserialize(d)?.and_then(|v| match v {
        Lax::Bool(b) => Some((b as i64).to_string()),
        Lax::Int(i) => Some(i.to_string()),
        Lax::Float(f) => Some(f.to_string()),
        Lax::Str(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
    }))
}

/// texto-ou-lista → `Vec<String>` (`backdrop_path`, `allowed_output_formats`...).
pub fn de_string_list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) if !s.trim().is_empty() => vec![s],
        serde_json::Value::Array(a) => a
            .into_iter()
            .filter_map(|x| match x {
                serde_json::Value::String(s) if !s.is_empty() => Some(s),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    })
}

fn de_lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

fn de_episodes<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<XtEpisode>>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let mut out = BTreeMap::new();
    if let serde_json::Value::Object(map) = v {
        for (season, list) in map {
            if let serde_json::Value::Array(items) = list {
                let eps: Vec<XtEpisode> = items
                    .into_iter()
                    .filter_map(|e| serde_json::from_value(e).ok())
                    .collect();
                out.insert(season, eps);
            }
        }
    }
    Ok(out)
}

/// Tenta decodificar Base64 (títulos de `get_short_epg`); se falhar, não for UTF-8
/// ou parecer texto simples, devolve o original.
pub fn decode_epg_text(s: &str) -> String {
    let t = s.trim();
    let looks_b64 = !t.is_empty()
        && t.len().is_multiple_of(4)
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=');
    if looks_b64 {
        if let Ok(bytes) = STANDARD.decode(t) {
            if let Ok(text) = String::from_utf8(bytes) {
                if !text.is_empty() && !text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
                    return text;
                }
            }
        }
    }
    s.to_string()
}

fn de_epg_text<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(de_opt_string(d)?.map(|s| decode_epg_text(&s)))
}

// ---------------------------------------------------------------------------
// Tipos da API
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct UserInfo {
    pub username: Option<String>,
    #[serde(default, deserialize_with = "de_opt_bool")]
    pub auth: Option<bool>,
    pub status: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub exp_date: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_bool")]
    pub is_trial: Option<bool>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub active_cons: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub max_connections: Option<i64>,
    #[serde(default, deserialize_with = "de_string_list")]
    pub allowed_output_formats: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ServerInfo {
    #[serde(default, deserialize_with = "de_opt_string")]
    pub url: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub port: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub https_port: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub server_protocol: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub timezone: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub timestamp_now: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct AuthResponse {
    pub user_info: UserInfo,
    #[serde(default)]
    pub server_info: Option<ServerInfo>,
}

impl AuthResponse {
    /// `true` se o painel aceitou as credenciais (`auth` = 1).
    pub fn is_authenticated(&self) -> bool {
        self.user_info.auth == Some(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtCategory {
    #[serde(default, deserialize_with = "de_opt_string")]
    pub category_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub category_name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub parent_id: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtLiveStream {
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub num: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub stream_id: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub stream_icon: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub epg_channel_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub category_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_bool")]
    pub tv_archive: Option<bool>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub tv_archive_duration: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub direct_source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtVod {
    #[serde(default, deserialize_with = "de_opt_string")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub stream_id: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub stream_icon: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub category_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub container_extension: Option<String>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub rating: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub direct_source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtSeries {
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub series_id: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub cover: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub plot: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub category_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub rating: Option<f64>,
    #[serde(default, deserialize_with = "de_string_list")]
    pub backdrop_path: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtEpisodeInfo {
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub duration_secs: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub plot: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtEpisode {
    #[serde(default, deserialize_with = "de_opt_string")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub episode_num: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub container_extension: Option<String>,
    #[serde(default, deserialize_with = "de_lenient")]
    pub info: Option<XtEpisodeInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct XtSeriesInfo {
    #[serde(default, deserialize_with = "de_lenient")]
    pub info: Option<XtSeries>,
    /// Temporada (chave textual) → episódios. Aceita `[]` no lugar de objeto.
    #[serde(default, deserialize_with = "de_episodes")]
    pub episodes: BTreeMap<String, Vec<XtEpisode>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct EpgListing {
    #[serde(default, deserialize_with = "de_epg_text")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_epg_text")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub start_timestamp: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub stop_timestamp: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ShortEpg {
    #[serde(default)]
    pub epg_listings: Vec<EpgListing>,
}

impl ShortEpg {
    /// Converte as entradas com carimbos válidos em [`Programme`] (UTC).
    pub fn to_programmes(&self, channel_id: &str) -> Vec<Programme> {
        self.epg_listings
            .iter()
            .filter_map(|l| {
                let (start, stop) = (l.start_timestamp?, l.stop_timestamp?);
                Some(Programme {
                    channel_id: channel_id.to_string(),
                    start,
                    stop,
                    title: l.title.clone().unwrap_or_default(),
                    desc: l.description.clone(),
                    category: None,
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// URLs de reprodução (funções puras)
// ---------------------------------------------------------------------------

/// Credenciais e base de um painel (referências emprestadas).
#[derive(Debug, Clone, Copy)]
pub struct XtreamAccount<'a> {
    pub base: &'a str,
    pub username: &'a str,
    pub password: &'a str,
}

fn pct(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn base_of(base: &str) -> &str {
    base.trim().trim_end_matches('/')
}

fn ext_or<'a>(ext: &'a str, default: &'a str) -> &'a str {
    let e = ext.trim().trim_start_matches('.');
    if e.is_empty() {
        default
    } else {
        e
    }
}

/// `{base}/live/{U}/{P}/{stream_id}.{ext}` (padrão de extensão: `ts`).
pub fn live_url(base: &str, user: &str, pass: &str, stream_id: i64, ext: &str) -> String {
    format!(
        "{}/live/{}/{}/{}.{}",
        base_of(base),
        pct(user),
        pct(pass),
        stream_id,
        ext_or(ext, "ts")
    )
}

/// `{base}/movie/{U}/{P}/{stream_id}.{container_extension}` (padrão: `mp4`).
pub fn movie_url(base: &str, user: &str, pass: &str, stream_id: i64, ext: &str) -> String {
    format!(
        "{}/movie/{}/{}/{}.{}",
        base_of(base),
        pct(user),
        pct(pass),
        stream_id,
        ext_or(ext, "mp4")
    )
}

/// `{base}/series/{U}/{P}/{episode_id}.{container_extension}` (padrão: `mp4`).
pub fn series_url(base: &str, user: &str, pass: &str, episode_id: &str, ext: &str) -> String {
    format!(
        "{}/series/{}/{}/{}.{}",
        base_of(base),
        pct(user),
        pct(pass),
        pct(episode_id),
        ext_or(ext, "mp4")
    )
}

/// `{base}/timeshift/{U}/{P}/{duração_min}/{AAAA-MM-DD:HH-MM}/{stream_id}.{ext}`.
///
/// `start_utc` é convertido para o fuso do servidor somando `server_offset_secs`.
pub fn timeshift_url(
    acc: &XtreamAccount<'_>,
    duration_min: u32,
    start_utc: i64,
    server_offset_secs: i32,
    stream_id: &str,
    ext: &str,
) -> String {
    let c = to_civil(start_utc + server_offset_secs as i64);
    format!(
        "{}/timeshift/{}/{}/{}/{:04}-{:02}-{:02}:{:02}-{:02}/{}.{}",
        base_of(acc.base),
        pct(acc.username),
        pct(acc.password),
        duration_min,
        c.year,
        c.month,
        c.day,
        c.hour,
        c.minute,
        pct(stream_id),
        ext_or(ext, "ts")
    )
}

// ---------------------------------------------------------------------------
// Conversões para o modelo
// ---------------------------------------------------------------------------

impl XtLiveStream {
    /// Converte para [`Channel`]; `None` se faltar `stream_id`.
    pub fn to_channel(&self, source_id: &str, acc: &XtreamAccount<'_>) -> Option<Channel> {
        let id = self.stream_id?;
        let url = self
            .direct_source
            .clone()
            .unwrap_or_else(|| live_url(acc.base, acc.username, acc.password, id, "ts"));
        let catchup = (self.tv_archive == Some(true)).then(|| CatchupConfig {
            mode: CatchupMode::Xc,
            days: self.tv_archive_duration.unwrap_or(0).max(0) as u32,
            source: None,
            server_offset_secs: 0,
        });
        Some(Channel {
            id: format!("{source_id}:{id}"),
            source_id: source_id.to_string(),
            name: self.name.clone().unwrap_or_default(),
            number: self.num.and_then(|n| u32::try_from(n).ok()),
            logo: self.stream_icon.clone(),
            group: None,
            category_id: self.category_id.clone(),
            tvg_id: self.epg_channel_id.clone(),
            tvg_name: self.name.clone(),
            tvg_shift: None,
            url,
            catchup,
            options: StreamOptions::default(),
        })
    }
}

impl XtVod {
    pub fn to_vod(&self, source_id: &str, acc: &XtreamAccount<'_>) -> Option<Vod> {
        let id = self.stream_id?;
        let ext = self.container_extension.clone();
        let url = self.direct_source.clone().unwrap_or_else(|| {
            movie_url(
                acc.base,
                acc.username,
                acc.password,
                id,
                ext.as_deref().unwrap_or(""),
            )
        });
        Some(Vod {
            id: format!("{source_id}:{id}"),
            source_id: source_id.to_string(),
            title: self.name.clone().unwrap_or_default(),
            cover: self.stream_icon.clone(),
            plot: None,
            year: None,
            rating: self.rating,
            duration_secs: None,
            container: ext,
            category_id: self.category_id.clone(),
            url,
        })
    }
}

impl XtSeriesInfo {
    /// Achata `episodes` em [`Episode`]s ordenados por temporada e número.
    pub fn to_episodes(&self, series_id: &str, acc: &XtreamAccount<'_>) -> Vec<Episode> {
        let mut out = Vec::new();
        for (season_key, eps) in &self.episodes {
            let season: u32 = season_key.trim().parse().unwrap_or(0);
            for (i, e) in eps.iter().enumerate() {
                let Some(id) = e.id.clone() else { continue };
                let ext = e.container_extension.clone().unwrap_or_default();
                out.push(Episode {
                    url: series_url(acc.base, acc.username, acc.password, &id, &ext),
                    id,
                    series_id: series_id.to_string(),
                    season,
                    number: e
                        .episode_num
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(i as u32 + 1),
                    title: e.title.clone().unwrap_or_default(),
                    duration_secs: e.info.as_ref().and_then(|i| i.duration_secs),
                    container: e.container_extension.clone(),
                });
            }
        }
        out.sort_by_key(|e| (e.season, e.number));
        out
    }
}

/// Troca apenas extensões reconhecidas de uma URL ao vivo Xtream.
pub fn with_live_format(input: &str, format: &str) -> Option<String> {
    let mut url = url::Url::parse(input).ok()?;
    let ext = match format {
        "ts" => "ts",
        "hls" => "m3u8",
        _ => return None,
    };
    let segments: Vec<_> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() < 4 || segments[segments.len() - 4] != "live" {
        return None;
    }
    let name = segments.last()?;
    let stem = name
        .strip_suffix(".ts")
        .or_else(|| name.strip_suffix(".m3u8"))?;
    if stem.is_empty() {
        return None;
    }
    let prefix = url.path().rsplit_once('/')?.0;
    let path = format!("{prefix}/{stem}.{ext}");
    url.set_path(&path);
    Some(url.into())
}

#[cfg(test)]
mod live_format_tests {
    use super::*;
    #[test]
    fn muda_formato_sem_tocar_em_outros_fluxos() {
        assert_eq!(
            with_live_format("http://exemplo.invalid/live/u/p/12.ts?q=1", "hls").unwrap(),
            "http://exemplo.invalid/live/u/p/12.m3u8?q=1"
        );
        assert_eq!(
            with_live_format("http://exemplo.invalid/live/u/p/12.m3u8", "ts").unwrap(),
            "http://exemplo.invalid/live/u/p/12.ts"
        );
        assert!(with_live_format("http://exemplo.invalid/movie/u/p/12.ts", "hls").is_none());
        assert_eq!(
            with_live_format("http://exemplo.invalid/live/u%40x/p%2Fz/12.ts", "hls").unwrap(),
            "http://exemplo.invalid/live/u%40x/p%2Fz/12.m3u8"
        );
    }
}

/// Preferência do canal sobrepõe a da conta; desconhecidos usam TS.
pub fn preferred_live_format(account: Option<&str>, channel: Option<&str>) -> &'static str {
    match channel.or(account) {
        Some("hls") => "hls",
        _ => "ts",
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;
    #[test]
    fn canal_sobrepoe_conta() {
        assert_eq!(preferred_live_format(None, None), "ts");
        assert_eq!(preferred_live_format(Some("hls"), None), "hls");
        assert_eq!(preferred_live_format(Some("hls"), Some("ts")), "ts");
        assert_eq!(preferred_live_format(Some("ts"), Some("hls")), "hls");
    }
}
