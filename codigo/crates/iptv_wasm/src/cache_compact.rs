// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Compactação reversível das páginas do cache, antes do gzip de armazenamento.
use std::collections::HashMap;
use serde_json::{json, Value};
use serde::{Deserialize, Serialize};
use iptv_core::model::{Episode, Vod};

#[derive(Serialize, Deserialize)]
struct PackedEpisode {
    i: String, s: usize, a: u32, n: u32, t: String,
    d: Option<i64>, c: Option<String>, u: String, f: u8,
}

#[derive(Serialize, Deserialize)]
struct PackedEpisodes {
    next: usize, done: bool, series: Vec<String>, rows: Vec<PackedEpisode>,
}

#[derive(Serialize, Deserialize)]
struct PackedVod {
    i: String, t: String, c: Option<String>, p: Option<String>, y: Option<i32>,
    r: Option<f64>, d: Option<i64>, f: Option<String>, g: Option<usize>, u: String, z: bool,
}

#[derive(Serialize, Deserialize)]
struct PackedVods { next: usize, done: bool, categories: Vec<String>, rows: Vec<PackedVod> }

pub fn compact_vod(page: Value, prefix: &str) -> Result<Value, String> {
    let next = page["next"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("página inválida")?;
    let done = page["done"].as_bool().ok_or("página inválida")?;
    let rows: Vec<Vod> = serde_json::from_value(page["rows"].clone()).map_err(|e| e.to_string())?;
    let mut categories = Vec::new(); let mut ids = HashMap::<String, usize>::new();
    let mut packed = Vec::with_capacity(rows.len());
    for item in rows {
        let category = item.category_id.map(|category| *ids.entry(category.clone()).or_insert_with(|| { categories.push(category); categories.len() - 1 }));
        let (url, relative) = if prefix.is_empty() { (item.url.clone(), false) } else {
            item.url.strip_prefix(prefix).map_or((item.url.clone(), false), |suffix| (suffix.to_owned(), true))
        };
        packed.push(PackedVod { i:item.id, t:item.title, c:item.cover, p:item.plot, y:item.year,
            r:item.rating, d:item.duration_secs, f:item.container, g:category, u:url, z:relative });
    }
    serde_json::to_value(PackedVods { next, done, categories, rows: packed }).map_err(|e| e.to_string())
}

pub fn expand_vod(data: &str, prefix: &str, source: &str) -> Result<Vec<Vod>, String> {
    let page: PackedVods = serde_json::from_str(data).map_err(|e| e.to_string())?;
    let mut rows = Vec::with_capacity(page.rows.len());
    for item in page.rows {
        let category_id = match item.g { Some(i) => Some(page.categories.get(i).ok_or("índice de categoria inválido")?.clone()), None => None };
        let url = if item.z { format!("{prefix}{}", item.u) } else { item.u };
        rows.push(Vod { id:item.i, source_id:source.into(), title:item.t, cover:item.c, plot:item.p,
            year:item.y, rating:item.r, duration_secs:item.d, container:item.f, category_id, url });
    }
    Ok(rows)
}

pub fn compact_episodes(page: Value, prefix: &str) -> Result<Value, String> {
    let next = page["next"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("página inválida")?;
    let done = page["done"].as_bool().ok_or("página inválida")?;
    let rows: Vec<Episode> = serde_json::from_value(page["rows"].clone()).map_err(|e| e.to_string())?;
    let mut series = Vec::new();
    let mut ids = HashMap::<String, usize>::new();
    let mut packed = Vec::with_capacity(rows.len());
    for ep in rows {
        let index = *ids.entry(ep.series_id.clone()).or_insert_with(|| { series.push(ep.series_id.clone()); series.len() - 1 });
        let id_prefix = format!("ep:{}:", ep.series_id);
        let (id, id_relative) = ep.id.strip_prefix(&id_prefix).map_or((ep.id.clone(), false), |suffix| (suffix.to_owned(), true));
        let (url, url_relative) = if prefix.is_empty() { (ep.url.clone(), false) } else {
            ep.url.strip_prefix(prefix).map_or((ep.url.clone(), false), |suffix| (suffix.to_owned(), true))
        };
        packed.push(PackedEpisode { i: id, s: index, a: ep.season, n: ep.number, t: ep.title,
            d: ep.duration_secs, c: ep.container, u: url, f: u8::from(id_relative) | (u8::from(url_relative) << 1) });
    }
    serde_json::to_value(PackedEpisodes { next, done, series, rows: packed }).map_err(|e| e.to_string())
}

pub fn expand_episodes(data: &str, prefix: &str) -> Result<Vec<Episode>, String> {
    let page: PackedEpisodes = serde_json::from_str(data).map_err(|e| e.to_string())?;
    let mut rows = Vec::with_capacity(page.rows.len());
    for ep in page.rows {
        if ep.f > 3 { return Err("marcadores inválidos".into()); }
        let series_id = page.series.get(ep.s).ok_or("índice de série inválido")?.clone();
        let id = if ep.f & 1 != 0 { format!("ep:{series_id}:{}", ep.i) } else { ep.i };
        let url = if ep.f & 2 != 0 { format!("{prefix}{}", ep.u) } else { ep.u };
        rows.push(Episode { id, series_id, season: ep.a, number: ep.n, title: ep.t, duration_secs: ep.d, container: ep.c, url });
    }
    Ok(rows)
}

fn count_strings(value: &Value, counts: &mut HashMap<String, usize>) {
    match value {
        Value::String(s) if s.len() >= 4 => *counts.entry(s.clone()).or_default() += 1,
        Value::Array(a) => for v in a { count_strings(v, counts); },
        Value::Object(o) => for v in o.values() { count_strings(v, counts); },
        _ => {}
    }
}

fn intern(value: &mut Value, ids: &HashMap<String, usize>) {
    match value {
        Value::String(s) => if let Some(id) = ids.get(s) { *value = json!({"$": id}); },
        Value::Array(a) => for v in a { intern(v, ids); },
        Value::Object(o) => for v in o.values_mut() { intern(v, ids); },
        _ => {}
    }
}

fn restore(value: &mut Value, strings: &[Value]) -> Result<(), String> {
    match value {
        Value::Object(o) if o.len() == 1 && o.contains_key("$") => {
            let i = o["$"].as_u64().and_then(|i| usize::try_from(i).ok()).ok_or("índice inválido")?;
            *value = strings.get(i).filter(|v| v.is_string()).ok_or("índice inválido")?.clone();
        }
        Value::Object(o) => for v in o.values_mut() { restore(v, strings)?; },
        Value::Array(a) => for v in a { restore(v, strings)?; },
        _ => {}
    }
    Ok(())
}

pub fn compact(mut page: Value, prefix: &str) -> Result<Value, String> {
    let rows = page.get_mut("rows").and_then(Value::as_array_mut).ok_or("página inválida")?;
    if !prefix.is_empty() {
        for row in rows.iter_mut() {
            if let Some(url) = row.get_mut("url") {
                if let Some(suffix) = url.as_str().and_then(|s| s.strip_prefix(prefix)) {
                    *url = json!({"$u": suffix});
                }
            }
        }
    }
    let mut counts = HashMap::new();
    for row in rows.iter() { count_strings(row, &mut counts); }
    let mut strings: Vec<String> = counts.into_iter().filter_map(|(s, n)| (n > 1).then_some(s)).collect();
    strings.sort_unstable();
    let ids: HashMap<String, usize> = strings.iter().cloned().enumerate().map(|(i, s)| (s, i)).collect();
    for row in rows.iter_mut() { intern(row, &ids); }
    let object = page.as_object_mut().ok_or("página inválida")?;
    object.insert("compact".into(), json!(1));
    object.insert("strings".into(), json!(strings));
    Ok(page)
}

pub fn expand(mut page: Value, prefix: &str) -> Result<Value, String> {
    let object = page.as_object_mut().ok_or("página inválida")?;
    if object.remove("compact") != Some(json!(1)) { return Err("versão compacta inválida".into()); }
    let strings = object.remove("strings").and_then(|v| v.as_array().cloned()).ok_or("dicionário inválido")?;
    if strings.iter().any(|v| !v.is_string()) { return Err("dicionário inválido".into()); }
    let rows = object.get_mut("rows").and_then(Value::as_array_mut).ok_or("página inválida")?;
    for row in rows {
        restore(row, &strings)?;
        if let Some(url) = row.get_mut("url") {
            if let Some(o) = url.as_object() {
                if o.len() != 1 { return Err("URL inválida".into()); }
                let suffix = o.get("$u").and_then(Value::as_str).ok_or("URL inválida")?;
                *url = Value::String(format!("{prefix}{suffix}"));
            }
        }
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserva_valores_e_rejeita_referencia_invalida() {
        let page = json!({"rows": [
            {"id":"um", "source_id":"fonte", "category_id":"ação", "url":"https://x.invalid/movie/a", "plot":null},
            {"id":"dois", "source_id":"fonte", "category_id":"ação", "url":"https://x.invalid/movie/b", "plot":"enredo"},
            {"id":"três", "source_id":"outra", "url":"https://y.invalid/ao-vivo"}
        ], "next":3, "done":true});
        let packed = compact(page.clone(), "https://x.invalid/").unwrap();
        assert_eq!(expand(packed.clone(), "https://x.invalid/").unwrap(), page);
        let mut invalid = packed;
        invalid["rows"][0]["source_id"] = json!({"$":999});
        assert!(expand(invalid, "https://x.invalid/").is_err());
    }

    #[test]
    fn episodios_tipados_preservam_urls_externas_e_ids_nao_padrao() {
        let episodes = vec![
            Episode { id:"ep:fonte:serie:1".into(), series_id:"fonte:serie".into(), season:1, number:1, title:"Primeiro".into(), duration_secs:Some(42), container:Some("mp4".into()), url:"https://x.invalid/u/1.mp4".into() },
            Episode { id:"externo".into(), series_id:"fonte:serie".into(), season:1, number:2, title:"Segundo".into(), duration_secs:None, container:None, url:"https://y.invalid/2".into() },
        ];
        let page = json!({"next":2, "done":true, "rows":episodes});
        let mut packed = compact_episodes(page, "https://x.invalid/").unwrap();
        assert_eq!(expand_episodes(&packed.to_string(), "https://x.invalid/").unwrap(), episodes);
        packed["rows"][0]["s"] = json!(99);
        assert!(expand_episodes(&packed.to_string(), "https://x.invalid/").is_err());
    }
}
