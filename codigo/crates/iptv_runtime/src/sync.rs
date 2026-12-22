// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Download e conversão do catálogo de uma fonte (M3U ou Xtream) em [`Catalog`].
//!
//! Nada aqui toca o banco: o resultado é gravado pelo chamador em uma única transação
//! (`Store::refresh_source`), então o catálogo anterior continua visível até o fim.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iptv_core::model::{Category, CategoryKind, Series, Source, SourceKind};
use iptv_core::secrets::SecretStore;
use iptv_core::xtream::XtreamAccount;
use iptv_net::{HttpClient, NetConfig, XtreamClient};
use iptv_store::Catalog;

use crate::error::{Result, RuntimeError};

/// Senha provisória gravada nas URLs de reprodução do catálogo Xtream. A senha verdadeira
/// fica só no cofre e é injetada por [`resolve_secret_url`] na hora de tocar (invariante I4).
pub const PASSWORD_PLACEHOLDER: &str = "TNSECRETPLACEHOLDER";

/// Detalhes de um filme: (capa, sinopse, ano, duração em segundos).
pub type VodDetails = (Option<String>, Option<String>, Option<i32>, Option<i64>);

/// Detalhes de uma série: (episódios, capa, sinopse).
pub type SeriesDetails = (
    Vec<iptv_core::model::Episode>,
    Option<String>,
    Option<String>,
);

/// Resultado de uma busca de catálogo.
pub struct Fetched {
    pub catalog: Catalog,
    /// URLs de EPG declaradas na lista (apenas informativo; o usuário decide usá-las).
    pub epg_urls: Vec<String>,
    pub provider_epg_url: Option<String>,
    pub warnings: usize,
    pub incomplete: bool,
    /// Contagem de conexões da conta Xtream (`active_cons`, `max_connections`) lida na autenticação.
    pub xtream_connections: Option<(i64, i64)>,
}

fn percent_encode(seg: &str) -> String {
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

/// Troca a senha provisória pela real (codificada para URL).
pub fn resolve_secret_url(url: &str, secret: &str) -> String {
    url.replace(PASSWORD_PLACEHOLDER, &percent_encode(secret))
}

/// Cliente HTTP restrito à fonte (e aos hosts liberados pelo usuário).
pub fn client_for(source: &Source, cfg: &NetConfig, extra_hosts: &[String]) -> HttpClient {
    let mut http = HttpClient::new(std::slice::from_ref(source), cfg.clone());
    for h in extra_hosts {
        http.allow_host(h);
    }
    http
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(RuntimeError::Cancelled)
    } else {
        Ok(())
    }
}

/// Busca o catálogo completo da fonte.
pub fn fetch_catalog(
    source: &Source,
    secrets: &Arc<dyn SecretStore>,
    cfg: &NetConfig,
    extra_hosts: &[String],
    cancel: &Arc<AtomicBool>,
) -> Result<Fetched> {
        match source.kind {
        SourceKind::M3uUrl => {
            let http = client_for(source, cfg, extra_hosts);
            let parsed = http
                .fetch_m3u_catalog_cancel(source, cancel)
                .map_err(|e| RuntimeError::from_net_cancelable(e, cancel))?;
            Ok(from_parsed_catalog(source, parsed))
        }
        SourceKind::M3uFile => {
            let file = std::fs::File::open(&source.url).map_err(|e| RuntimeError::Io(e.to_string()))?;
            let limited = iptv_core::limits::LimitReader::new(std::io::BufReader::new(file), cfg.max_decoded.m3u);
            let base = url::Url::parse(&source.url).ok();
            let parsed = iptv_core::m3u::parse_catalog_reader(limited, base.as_ref(), &source.id)
                .map_err(|e| {
                    if let Some(too_large) = iptv_core::limits::decoded_too_large(&e) {
                        RuntimeError::Net(iptv_net::NetError::DecodedTooLarge {
                            limit_mib: too_large.limit / (1024 * 1024),
                        })
                    } else {
                        RuntimeError::Io(e.to_string())
                    }
                })?;
            Ok(from_parsed_catalog(source, parsed))
        }
        SourceKind::Xtream => fetch_xtream(source, secrets, cfg, extra_hosts, cancel),
    }
}

/// Converte um [`ParsedCatalog`] em [`Fetched`].
pub fn from_parsed_catalog(source: &Source, p: iptv_core::m3u::ParsedCatalog) -> Fetched {
    let provider_epg_url = if p.epg_urls.is_empty() {
        iptv_core::m3u::provider_epg_url(&source.url).or_else(|| p.catalog.channels.iter().find_map(|ch| iptv_core::m3u::provider_epg_url(&ch.url)))
    } else { None };
    Fetched {
        catalog: Catalog::from_m3u(p.catalog),
        epg_urls: p.epg_urls,
        provider_epg_url,
        warnings: p.warnings,
        incomplete: p.incomplete || p.invalid_prefix,
        xtream_connections: None,
    }
}

/// Interpreta bytes de uma lista M3U já em memória.
pub fn from_m3u_bytes(source: &Source, bytes: &[u8]) -> Fetched {
    let base = url::Url::parse(&source.url).ok();
    from_parsed_catalog(source, iptv_core::m3u::parse_catalog(bytes, base.as_ref(), &source.id))
}

fn categories(
    list: Vec<iptv_core::xtream::XtCategory>,
    kind: CategoryKind,
    group_names: &mut std::collections::HashMap<(CategoryKind, String), String>,
) -> Vec<Category> {
    list.into_iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let id = c.category_id?;
            let name = c.category_name.unwrap_or_else(|| id.clone());
            group_names.insert((kind, id.clone()), name.clone());
            Some(Category {
                id,
                name,
                kind,
                order: i as u32,
                hidden: false,
                locked: false,
            })
        })
        .collect()
}

fn fetch_xtream(
    source: &Source,
    secrets: &Arc<dyn SecretStore>,
    cfg: &NetConfig,
    extra_hosts: &[String],
    cancel: &Arc<AtomicBool>,
) -> Result<Fetched> {
    let key = source
        .secret_ref
        .as_deref()
        .ok_or(RuntimeError::MissingSecret)?;
    let password = secrets.get(key)?.ok_or(RuntimeError::MissingSecret)?;
    let http = client_for(source, cfg, extra_hosts);
    let xt = XtreamClient::new(&http, source, &password)?.with_cancel(cancel);
    let net = |e| RuntimeError::from_net_cancelable(e, cancel);

    let auth = xt.authenticate().map_err(net)?;
    if !auth.is_authenticated() {
        return Err(RuntimeError::AuthFailed);
    }
    let xtream_connections = auth.user_info.active_cons.zip(auth.user_info.max_connections);
    check(cancel)?;

    let mut names = std::collections::HashMap::new();
    let mut cats = categories(
        xt.live_categories().map_err(net)?,
        CategoryKind::Live,
        &mut names,
    );
    check(cancel)?;
    let live = xt.live_streams(None).map_err(net)?;
    check(cancel)?;
    cats.extend(categories(
        xt.vod_categories().map_err(net)?,
        CategoryKind::Vod,
        &mut names,
    ));
    let vod = xt.vod_streams(None).map_err(net)?;
    check(cancel)?;
    cats.extend(categories(
        xt.series_categories().map_err(net)?,
        CategoryKind::Series,
        &mut names,
    ));
    let series = xt.series(None).map_err(net)?;
    check(cancel)?;

    let acc = XtreamAccount {
        base: &source.url,
        username: source.username.as_deref().unwrap_or(""),
        password: PASSWORD_PLACEHOLDER,
    };
    let channels = live
        .iter()
        .filter_map(|s| s.to_channel(&source.id, &acc))
        .map(|mut c| {
            if let Some(cat) = &c.category_id {
                c.group = names.get(&(CategoryKind::Live, cat.clone())).cloned();
            }
            c
        })
        .collect();
    let vod = vod
        .iter()
        .filter_map(|v| v.to_vod(&source.id, &acc))
        .collect();
    let series = series
        .iter()
        .filter_map(|s| {
            Some(Series {
                id: s.series_id?.to_string(),
                source_id: source.id.clone(),
                title: s.name.clone().unwrap_or_default(),
                cover: s.cover.clone(),
                plot: s.plot.clone(),
                rating: s.rating,
                category_id: s.category_id.clone(),
            })
        })
        .collect();

    let provider_url = iptv_core::xtream::live_url(&source.url, source.username.as_deref().unwrap_or(""), &password, 1, "ts");
    let provider_epg_url = iptv_core::m3u::provider_epg_url(&provider_url);
    Ok(Fetched {
        catalog: Catalog {
            categories: cats,
            channels,
            vod,
            series,
            episodes: Vec::new(),
        },
        epg_urls: Vec::new(),
        provider_epg_url,
        warnings: 0,
        incomplete: false,
        xtream_connections,
    })
}

/// Consulta `get_series_info` e devolve episódios + detalhes (capa, sinopse).
pub fn fetch_series_info(
    source: &Source,
    series_id: &str,
    secrets: &Arc<dyn SecretStore>,
    cfg: &NetConfig,
    extra_hosts: &[String],
) -> Result<SeriesDetails> {
    let (details, _) = fetch_series_info_rich(source, series_id, secrets, cfg, extra_hosts, 0)?;
    Ok(details)
}

/// Consulta `get_series_info` e devolve também metadados ricos extraídos do JSON bruto.
pub fn fetch_series_info_rich(
    source: &Source,
    series_id: &str,
    secrets: &Arc<dyn SecretStore>,
    cfg: &NetConfig,
    extra_hosts: &[String],
    now: i64,
) -> Result<(SeriesDetails, Option<iptv_core::metadata::MediaMetadata>)> {
    if source.kind != SourceKind::Xtream {
        return Ok(((Vec::new(), None, None), None));
    }
    let key = source
        .secret_ref
        .as_deref()
        .ok_or(RuntimeError::MissingSecret)?;
    let password = secrets.get(key)?.ok_or(RuntimeError::MissingSecret)?;
    let http = client_for(source, cfg, extra_hosts);
    let xt = XtreamClient::new(&http, source, &password)?;
    let id: i64 = series_id
        .parse()
        .map_err(|_| RuntimeError::Invalid("id de série não numérico".into()))?;
    let raw_val = xt.series_info_raw(id)?;
    let raw_json = raw_val.to_string();
    let info: iptv_core::xtream::XtSeriesInfo = serde_json::from_value(raw_val)
        .map_err(|e| RuntimeError::Net(iptv_net::NetError::Parse(e.to_string())))?;
    let acc = XtreamAccount {
        base: &source.url,
        username: source.username.as_deref().unwrap_or(""),
        password: PASSWORD_PLACEHOLDER,
    };
    let eps = info.to_episodes(series_id, &acc);
    let (cover, plot) = info.info.map(|i| (i.cover, i.plot)).unwrap_or((None, None));
    let meta = iptv_core::metadata::parse_xtream_series_info(&raw_json, now).ok();
    Ok(((eps, cover, plot), meta))
}

/// Consulta `get_vod_info` e extrai (capa, sinopse, ano, duração em segundos).
pub fn fetch_vod_info(
    source: &Source,
    vod_id: &str,
    secrets: &Arc<dyn SecretStore>,
    cfg: &NetConfig,
    extra_hosts: &[String],
) -> Result<VodDetails> {
    let (details, _) = fetch_vod_info_rich(source, vod_id, secrets, cfg, extra_hosts, 0)?;
    Ok(details)
}

/// Consulta `get_vod_info` e devolve também metadados ricos extraídos do JSON bruto.
pub fn fetch_vod_info_rich(
    source: &Source,
    vod_id: &str,
    secrets: &Arc<dyn SecretStore>,
    cfg: &NetConfig,
    extra_hosts: &[String],
    now: i64,
) -> Result<(VodDetails, Option<iptv_core::metadata::MediaMetadata>)> {
    if source.kind != SourceKind::Xtream {
        return Ok(((None, None, None, None), None));
    }
    let key = source
        .secret_ref
        .as_deref()
        .ok_or(RuntimeError::MissingSecret)?;
    let password = secrets.get(key)?.ok_or(RuntimeError::MissingSecret)?;
    let http = client_for(source, cfg, extra_hosts);
    let xt = XtreamClient::new(&http, source, &password)?;
    // ids de filme do catálogo são "{fonte}:{stream_id}"
    let raw = vod_id.rsplit(':').next().unwrap_or(vod_id);
    let id: i64 = raw
        .parse()
        .map_err(|_| RuntimeError::Invalid("id de filme não numérico".into()))?;
    let v = xt.vod_info_raw(id)?;
    let meta = iptv_core::metadata::parse_xtream_vod_info(&v.to_string(), now).ok();
    let info = v.get("info").cloned().unwrap_or_default();
    let text = |k: &str| {
        info.get(k)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    let num = |k: &str| {
        info.get(k).and_then(|x| {
            x.as_i64()
                .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
        })
    };
    let year = text("releasedate")
        .and_then(|d| d.get(..4).and_then(|y| y.parse::<i32>().ok()))
        .or_else(|| num("year").map(|y| y as i32));
    Ok((
        (
            text("movie_image").or_else(|| text("cover_big")),
            text("plot").or_else(|| text("description")),
            year,
            num("duration_secs"),
        ),
        meta,
    ))
}

#[cfg(test)]
mod provider_tests {
    use super::*;

    #[test]
    fn detecta_painel_sem_sobrepor_guia_declarado() {
        let source = Source { id: "s".into(), name: "s".into(), kind: SourceKind::M3uUrl,
            url: "https://provider.invalid/list".into(), username: None, secret_ref: None,
            user_agent: None, refresh_hours: None };
        let entry = "#EXTINF:-1,Canal\nhttps://provider.invalid:8443/live/u/p/123.ts\n";
        let fetched = from_m3u_bytes(&source, format!("#EXTM3U\n{entry}").as_bytes());
        assert_eq!(fetched.provider_epg_url.as_deref(), Some("https://provider.invalid:8443/xmltv.php?username=u&password=p"));
        let declared = from_m3u_bytes(&source, format!("#EXTM3U url-tvg=\"https://provider.invalid/guide.xml\"\n{entry}").as_bytes());
        assert!(declared.provider_epg_url.is_none());
        assert_eq!(declared.epg_urls, ["https://provider.invalid/guide.xml"]);
    }
}
