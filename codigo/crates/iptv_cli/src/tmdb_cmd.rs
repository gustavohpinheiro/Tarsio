// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Parte do TMDb de `iptv imdb-ratings`: confirma pela capa os casamentos incertos, mostra a
//! cobertura antes/depois por confiança, as requisições feitas e exemplos de notas trocadas.
//! A chave vem de uma variável de ambiente (`--tmdb-key-env`) ou de `.tarsio-local/teste.env`
//! (`--dev-local`) e nunca é impressa nem gravada; o cache de respostas fica onde o usuário disser
//! (`--tmdb-cache`), fora do repositório.
//!
//! Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use iptv_net::imdb::{fetch_ratings_only, ImdbError, RatingsFetch};
use iptv_net::tmdb::{check_items, TmdbClient};
use iptv_ratings::gz::GzLines;
use iptv_ratings::tmdb::{needs_check, poster_hash, Outcome, TmdbItem, TmdbRecord, BY_POSTER};
use iptv_ratings::{DataFile, Kind, RatingRecord, RatingUpdate, RatingsOnlyJob, RatingsResult};
use serde::{Deserialize, Serialize};

/// Opções vindas da linha de comando.
pub struct Opts {
    pub key: String,
    pub cache: Option<PathBuf>,
    pub all: bool,
    pub limit: Option<usize>,
    pub examples: usize,
    pub imdb_dir: Option<PathBuf>,
    pub download: bool,
    /// Base alternativa da API (testes).
    pub base: Option<String>,
}

/// Entrada do cache de respostas (arquivo JSON fora do repositório).
#[derive(Serialize, Deserialize, Clone)]
struct Cached {
    rec: TmdbRecord,
    /// Título e ano no TMDb (só para conferência humana).
    #[serde(default)]
    title: String,
    #[serde(default)]
    year: Option<i32>,
}

/// Lê `TMDB_API_KEY` e `TEST_PLAYLIST` de `.tarsio-local/teste.env`, procurando da pasta atual para
/// cima. Devolve (chave, lista).
pub fn read_dev_local() -> Result<(Option<String>, Option<String>), String> {
    let mut dir = std::env::current_dir().map_err(|e| e.to_string())?;
    loop {
        let f = dir.join(".tarsio-local").join("teste.env");
        if f.is_file() {
            let text = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
            let (mut key, mut list) = (None, None);
            for l in text.lines() {
                let l = l.trim();
                if l.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = l.split_once('=') {
                    let v = v.trim().trim_matches('"').to_string();
                    match k.trim() {
                        "TMDB_API_KEY" if !v.is_empty() => key = Some(v),
                        "TEST_PLAYLIST" if !v.is_empty() => list = Some(v),
                        _ => {}
                    }
                }
            }
            return Ok((key, list));
        }
        if !dir.pop() {
            return Err("`.tarsio-local/teste.env` não encontrado (de {cwd} para cima)".into());
        }
    }
}

fn load_cache(path: &Path) -> HashMap<(String, String), Cached> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let list: Vec<Cached> = serde_json::from_str(&text).unwrap_or_default();
    list.into_iter()
        .map(|c| ((c.rec.k.clone(), c.rec.key.clone()), c))
        .collect()
}

fn save_cache(path: &Path, cache: &HashMap<(String, String), Cached>) {
    let mut v: Vec<&Cached> = cache.values().collect();
    v.sort_by(|a, b| (&a.rec.k, &a.rec.key).cmp(&(&b.rec.k, &b.rec.key)));
    if let Ok(s) = serde_json::to_string(&v) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Nota atual dos `ids` (do `title.ratings` local ou baixado).
fn ratings_of(
    ids: &[String],
    dir: Option<&Path>,
    download: bool,
) -> Result<Vec<RatingUpdate>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(d) = dir {
        let f = std::fs::File::open(d.join(DataFile::Ratings.file_name()))
            .map_err(|e| format!("title.ratings.tsv.gz: {e}"))?;
        let mut job = RatingsOnlyJob::new(ids.iter().map(String::as_str));
        job.feed_reader(f, &mut |_| true)?;
        return job.finish();
    }
    if download {
        let client = iptv_net::imdb::dataset_client(&iptv_net::NetConfig::default());
        let cancel = AtomicBool::new(false);
        return match fetch_ratings_only(
            &client,
            iptv_ratings::DEFAULT_BASE,
            ids,
            None,
            &cancel,
            &mut |_| {},
        ) {
            Ok(RatingsFetch::Updated { updates, .. }) => Ok(updates),
            Ok(RatingsFetch::NotModified) => Ok(Vec::new()),
            Err(ImdbError::Cancelled) => Err("cancelado".into()),
            Err(e) => Err(e.to_string()),
        };
    }
    Err("para aplicar a capa é preciso --imdb-dir (ou --download) com title.ratings".into())
}

/// Título e ano de `ids` em `title.basics` (só exemplos; lê o arquivo uma vez).
fn basics_of(dir: &Path, ids: &HashSet<String>) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Ok(mut f) = std::fs::File::open(dir.join(DataFile::Basics.file_name())) else {
        return out;
    };
    let mut gz = GzLines::new();
    let mut line = |l: &[u8]| {
        let Ok(s) = std::str::from_utf8(l) else {
            return;
        };
        let mut it = s.split('\t');
        let Some(id) = it.next() else { return };
        if !ids.contains(id) {
            return;
        }
        let ty = it.next().unwrap_or("");
        let title = it.next().unwrap_or("");
        let _orig = it.next();
        let _adult = it.next();
        let year = it.next().unwrap_or("");
        out.insert(
            id.to_string(),
            (format!("{title} [{ty}]"), year.to_string()),
        );
    };
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match std::io::Read::read(&mut f, &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if gz.push(&buf[..n], &mut line).is_err() {
                    break;
                }
            }
        }
    }
    let _ = gz.finish(&mut line);
    out
}

fn tier_name(conf: u8) -> &'static str {
    match conf {
        1 => "ano",
        2 => "único",
        3 => "dica",
        4 => "popular",
        5 => "capa",
        _ => "?",
    }
}

/// Contagem por confiança (índice 0..5) e por tipo.
fn tiers(records: &[RatingRecord], kind: char) -> [u32; 6] {
    let mut t = [0u32; 6];
    for r in records.iter().filter(|r| r.k.starts_with(kind)) {
        t[(r.confidence as usize).min(5)] += 1;
    }
    t
}

struct Example {
    kind: char,
    key: String,
    before: Option<RatingRecord>,
    after: (String, Option<(u16, u32)>),
    tmdb_title: String,
    tmdb_year: Option<i32>,
    removed: bool,
}

/// Executa a conferência pela capa e aplica o resultado em `res.records`. Devolve o relatório.
pub fn run(items: Vec<TmdbItem>, res: &mut RatingsResult, o: &Opts) -> Result<String, String> {
    let t0 = Instant::now();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let considered: HashSet<(String, String)> = res.processed.iter().cloned().collect();
    let items: Vec<TmdbItem> = items
        .into_iter()
        .filter(|i| considered.contains(&(i.kind.as_char().to_string(), i.key.clone())))
        .collect();
    let by_key: HashMap<(String, String), usize> = res
        .records
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.k.clone(), r.key.clone()), i))
        .collect();

    let before_m = tiers(&res.records, 'm');
    let before_s = tiers(&res.records, 's');
    let (needed_m, needed_s) = (res.stats.movies_needed, res.stats.series_needed);
    let with_poster_m = items.iter().filter(|i| i.kind == Kind::Movie).count();
    let with_poster_s = items.len() - with_poster_m;

    // fila: baixa confiança (ou todos) e ainda não conferida com esta capa
    let mut cache = o.cache.as_deref().map(load_cache).unwrap_or_default();
    let mut queue = Vec::new();
    let mut from_cache = 0usize;
    let mut eligible = 0usize;
    let mut used: Vec<(TmdbItem, Cached)> = Vec::new();
    for it in items {
        let id = (it.kind.as_char().to_string(), it.key.clone());
        let conf = by_key.get(&id).map(|&i| res.records[i].confidence);
        if !needs_check(conf, o.all) {
            continue;
        }
        eligible += 1;
        match cache.get(&id) {
            Some(c) if c.rec.ph == poster_hash(&it.poster) => {
                from_cache += 1;
                used.push((it, c.clone()));
            }
            _ => queue.push(it),
        }
    }
    if let Some(n) = o.limit {
        queue.truncate(n);
    }
    let queue_len = queue.len();
    eprintln!(
        "TMDb: {eligible} itens para conferir, {from_cache} já no cache, {queue_len} a consultar"
    );

    let cancel = Arc::new(AtomicBool::new(false));
    let client = TmdbClient::with_base(
        &iptv_net::NetConfig::default(),
        &o.key,
        cancel,
        o.base.as_deref().unwrap_or(iptv_ratings::tmdb::API_BASE),
        iptv_ratings::tmdb::MAX_REQUESTS_PER_SEC,
    );
    let mut done = 0usize;
    let mut fresh: Vec<(TmdbItem, Cached)> = Vec::new();
    let mut last_save = 0usize;
    let cache_path = o.cache.clone();
    let summary = {
        let mut sink = |it: &TmdbItem, out: &Outcome, _reqs: u32| {
            let (title, year) = match out {
                Outcome::Confirmed(c) => (c.title.clone(), c.year),
                Outcome::NotFound => (String::new(), None),
            };
            let c = Cached {
                rec: TmdbRecord::from_outcome(it, out, now),
                title,
                year,
            };
            cache.insert((c.rec.k.clone(), c.rec.key.clone()), c.clone());
            fresh.push((it.clone(), c));
            done += 1;
            if done.is_multiple_of(250) {
                eprint!(
                    "\rTMDb: {done}/{queue_len} ({:.0}%), {} requisições, {:.0}s   ",
                    100.0 * done as f64 / queue_len.max(1) as f64,
                    client.requests(),
                    t0.elapsed().as_secs_f64()
                );
            }
            if let Some(p) = &cache_path {
                if done - last_save >= 1000 {
                    last_save = done;
                    save_cache(p, &cache);
                }
            }
        };
        check_items(&client, queue, 8, &mut sink)
    };
    eprintln!();
    if let Some(p) = &o.cache {
        save_cache(p, &cache);
    }
    let summary = summary.map_err(|e| e.to_string())?;
    used.extend(fresh);

    // identidades confirmadas (com IMDb)
    let confirmed: Vec<&(TmdbItem, Cached)> =
        used.iter().filter(|(_, c)| c.rec.confirmed()).collect();
    let not_found = used.iter().filter(|(_, c)| c.rec.tmdb_id == 0).count();
    let no_imdb = used
        .iter()
        .filter(|(_, c)| c.rec.tmdb_id != 0 && c.rec.imdb_id.is_empty())
        .count();

    // notas dos ids confirmados que o casamento por título não conhecia
    let known: HashMap<&str, (u16, u32)> = res
        .records
        .iter()
        .map(|r| (r.imdb_id.as_str(), (r.rating10, r.votes)))
        .collect();
    let mut need_ids: Vec<String> = confirmed
        .iter()
        .map(|(_, c)| c.rec.imdb_id.clone())
        .filter(|id| !known.contains_key(id.as_str()))
        .collect();
    need_ids.sort();
    need_ids.dedup();
    let fetched = ratings_of(&need_ids, o.imdb_dir.as_deref(), o.download)?;
    let mut rating_of: HashMap<String, (u16, u32)> = fetched
        .into_iter()
        .map(|u| (u.imdb_id, (u.rating10, u.votes)))
        .collect();
    for r in &res.records {
        rating_of
            .entry(r.imdb_id.clone())
            .or_insert((r.rating10, r.votes));
    }

    let (mut overridden, mut added, mut same, mut removed, mut unrated) = (0, 0, 0, 0, 0);
    let mut examples: Vec<Example> = Vec::new();
    let mut remove_idx: HashSet<usize> = HashSet::new();
    let mut new_records: Vec<RatingRecord> = Vec::new();
    for (it, c) in &confirmed {
        let id = (it.kind.as_char().to_string(), it.key.clone());
        let prior = by_key.get(&id).copied();
        let rating = rating_of.get(&c.rec.imdb_id).copied();
        let mut ex = |before: Option<&RatingRecord>, removed: bool| {
            if examples.len() < 4000 {
                examples.push(Example {
                    kind: it.kind.as_char(),
                    key: it.key.clone(),
                    before: before.cloned(),
                    after: (c.rec.imdb_id.clone(), rating),
                    tmdb_title: c.title.clone(),
                    tmdb_year: c.year,
                    removed,
                });
            }
        };
        match (prior, rating) {
            (Some(i), Some((r, v))) => {
                let old = &res.records[i];
                if old.imdb_id == c.rec.imdb_id {
                    same += 1;
                } else {
                    overridden += 1;
                    ex(Some(old), false);
                }
                remove_idx.insert(i);
                new_records.push(RatingRecord {
                    k: id.0.clone(),
                    key: id.1.clone(),
                    imdb_id: c.rec.imdb_id.clone(),
                    rating10: r,
                    votes: v,
                    confidence: 5,
                    matched_at: now,
                });
            }
            (None, Some((r, v))) => {
                added += 1;
                ex(None, false);
                new_records.push(RatingRecord {
                    k: id.0.clone(),
                    key: id.1.clone(),
                    imdb_id: c.rec.imdb_id.clone(),
                    rating10: r,
                    votes: v,
                    confidence: 5,
                    matched_at: now,
                });
            }
            (Some(i), None) => {
                let old = &res.records[i];
                if old.imdb_id == c.rec.imdb_id {
                    same += 1;
                } else {
                    removed += 1;
                    ex(Some(old), true);
                    remove_idx.insert(i);
                }
            }
            (None, None) => unrated += 1,
        }
    }
    // aplica
    let mut kept: Vec<RatingRecord> = res
        .records
        .iter()
        .enumerate()
        .filter(|(i, _)| !remove_idx.contains(i))
        .map(|(_, r)| r.clone())
        .collect();
    kept.extend(new_records);
    kept.sort_by(|a, b| (&a.k, &a.key).cmp(&(&b.k, &b.key)));
    res.records = kept;
    let after_m = tiers(&res.records, 'm');
    let after_s = tiers(&res.records, 's');

    // exemplos: títulos do IMDb para os ids antigos e novos (uma leitura de title.basics)
    let mut shown: Vec<&Example> = Vec::new();
    // mistura os tipos de exemplo: trocas primeiro, depois acréscimos, depois remoções
    for pass in 0..3 {
        for e in &examples {
            let sel = match pass {
                0 => e.before.is_some() && !e.removed,
                1 => e.before.is_none(),
                _ => e.removed,
            };
            if sel && shown.len() < o.examples * (pass + 1) / 3 + 1 && shown.len() < o.examples {
                shown.push(e);
            }
        }
    }
    let mut want: HashSet<String> = HashSet::new();
    for e in &shown {
        want.insert(e.after.0.clone());
        if let Some(b) = &e.before {
            want.insert(b.imdb_id.clone());
        }
    }
    let titles = match &o.imdb_dir {
        Some(d) if !want.is_empty() => basics_of(d, &want),
        _ => HashMap::new(),
    };
    let name_of = |id: &str| -> String {
        titles
            .get(id)
            .map(|(t, y)| format!("{id} \"{t}\" {y}"))
            .unwrap_or_else(|| id.to_string())
    };
    let fmt_rating = |r: Option<(u16, u32)>| match r {
        Some((r, v)) => format!("{:.1} ({v} votos)", f64::from(r) / 10.0),
        None => "sem nota".into(),
    };

    let pct = |a: u32, b: u32| {
        if b == 0 {
            0.0
        } else {
            100.0 * a as f64 / b as f64
        }
    };
    let matched = |t: &[u32; 6]| t.iter().sum::<u32>();
    let row = |t: &[u32; 6], needed: u32| {
        format!(
            "ano={} único={} dica={} popular={} capa={} | sem nota={}",
            t[1],
            t[2],
            t[3],
            t[4],
            t[5],
            needed.saturating_sub(matched(t))
        )
    };
    let mut out = String::new();
    out += "\n== Confirmação pela capa (TMDb) ==\n";
    out += &format!(
        "itens com capa do TMDb entre os considerados: {with_poster_m} filmes, {with_poster_s} séries\n"
    );
    out += &format!(
        "conferidos: {eligible} elegíveis ({}), {from_cache} do cache, {} consultados agora\n",
        if o.all {
            "todos os não confirmados"
        } else {
            "sem nota, dica e popular"
        },
        summary.done
    );
    out += &format!(
        "resultado: {} confirmados com IMDb, {no_imdb} confirmados sem IMDb no TMDb, {not_found} capas não encontradas, {} falhas de rede\n",
        confirmed.len(),
        summary.failed
    );
    out += &format!(
        "efeito nas notas: {overridden} casamentos por título trocados, {added} filmes/séries sem nota que ganharam nota, {same} confirmados sem mudança, {removed} notas erradas removidas (título certo sem nota), {unrated} confirmados sem nota no IMDb\n"
    );
    out += &format!(
        "filmes antes : {}/{needed_m} ({:.1} %)  {}\n",
        matched(&before_m),
        pct(matched(&before_m), needed_m),
        row(&before_m, needed_m)
    );
    out += &format!(
        "filmes depois: {}/{needed_m} ({:.1} %)  {}\n",
        matched(&after_m),
        pct(matched(&after_m), needed_m),
        row(&after_m, needed_m)
    );
    out += &format!(
        "séries antes : {}/{needed_s} ({:.1} %)  {}\n",
        matched(&before_s),
        pct(matched(&before_s), needed_s),
        row(&before_s, needed_s)
    );
    out += &format!(
        "séries depois: {}/{needed_s} ({:.1} %)  {}\n",
        matched(&after_s),
        pct(matched(&after_s), needed_s),
        row(&after_s, needed_s)
    );
    out += &format!(
        "requisições ao TMDb: {} (repetições por 429/erro: {}), tempo do TMDb: {:.1} s\n",
        client.requests(),
        client.retries(),
        t0.elapsed().as_secs_f64()
    );
    let _ = BY_POSTER;
    if !shown.is_empty() {
        out += "\nexemplos (título da lista | antes -> depois):\n";
        for e in shown {
            let tipo = if e.kind == 'm' { "filme" } else { "série" };
            let before = match &e.before {
                Some(b) => format!(
                    "{} [{}] {}",
                    name_of(&b.imdb_id),
                    tier_name(b.confidence),
                    fmt_rating(Some((b.rating10, b.votes)))
                ),
                None => "sem nota".into(),
            };
            let after = if e.removed {
                format!("{} (sem nota: nota errada removida)", name_of(&e.after.0))
            } else {
                format!("{} {}", name_of(&e.after.0), fmt_rating(e.after.1))
            };
            out += &format!(
                "- {tipo} \"{}\": {before}  ->  {after}  | TMDb: \"{}\" {}\n",
                e.key.rsplit_once('|').map_or(e.key.as_str(), |(t, _)| t),
                e.tmdb_title,
                e.tmdb_year.map(|y| y.to_string()).unwrap_or_default()
            );
        }
    }
    out += "Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.\n";
    Ok(out)
}
