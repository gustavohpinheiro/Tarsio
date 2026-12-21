//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! `iptv`: CLI de referência. Opera somente sobre arquivos locais (sem rede).

mod tmdb_cmd;

use std::collections::BTreeMap;
use std::fs;
use std::io::BufReader;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use iptv_app::settings::Settings;
use iptv_core::catchup::build_catchup_url;
use iptv_core::config_export::{export_json, ConfigExport};
use iptv_core::epg::{current_program, next_program, normalize_schedule};
use iptv_core::m3u::{self, Warning};
use iptv_core::model::{Channel, Programme, Source, SourceKind};
use iptv_core::search::{SearchIndex, SearchItem};
use iptv_core::xmltv::{self, XmltvItem};

const USAGE: &str = "\
uso: iptv <comando> [argumentos]

comandos:
  parse-m3u <arquivo.m3u>                       resumo: canais, grupos e avisos
  search <arquivo.m3u> <termo>                  busca canais por nome
  epg-now <guia.xml> <tvg-id> [--now UNIX]      programa atual e o próximo
  catchup-url <arquivo.m3u> <guia.xml> <tvg-id> [--at UNIX] [--now UNIX]
                                                URL de catch-up do programa em exibição em --at
  export-config [--lang TAG] [nome=url ...]     JSON de configuração (sem senhas)
  imdb-ratings <arquivo.m3u> (--imdb-dir PASTA | --download | --index ARQ) [--out ratings.json]
                       [--build-index ARQ] [--year AAAA]
                       [--tmdb-key-env VAR | --dev-local] [--tmdb-cache ARQ] [--tmdb-all]
                       [--tmdb-limit N] [--tmdb-examples N]
                                                notas do IMDb para filmes e séries da lista; lê as
                                                bases .gz da PASTA ou baixa em fluxo (nada é gravado);
                                                imprime a cobertura. Com chave do TMDb (variável de
                                                ambiente VAR ou `.tarsio-local/teste.env` em --dev-local;
                                                sem --dev-local a lista é obrigatória) confirma pela
                                                capa os casamentos incertos e mostra antes/depois;
                                                --tmdb-cache guarda as respostas (fora do repositório)
";

type CliResult = Result<String, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("erro: {msg}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> CliResult {
    let (cmd, rest) = args.split_first().ok_or_else(|| USAGE.to_string())?;
    match cmd.as_str() {
        "parse-m3u" => parse_m3u(rest),
        "search" => search(rest),
        "epg-now" => epg_now(rest),
        "catchup-url" => catchup_url(rest),
        "export-config" => export_config(rest),
        "imdb-ratings" => imdb_ratings(rest),
        "-h" | "--help" | "help" => Ok(USAGE.to_string()),
        other => Err(format!("comando desconhecido: {other}\n\n{USAGE}")),
    }
}

// ------------------------------------------------------------- utilitários

/// Separa `--flag valor` dos argumentos posicionais.
fn split_flags(
    args: &[String],
    known: &[&str],
) -> Result<(Vec<String>, BTreeMap<String, String>), String> {
    let mut pos = Vec::new();
    let mut flags = BTreeMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            if !known.contains(&name) {
                return Err(format!("opção desconhecida: {a}"));
            }
            let v = it
                .next()
                .ok_or_else(|| format!("a opção {a} exige um valor"))?;
            flags.insert(name.to_string(), v.clone());
        } else {
            pos.push(a.clone());
        }
    }
    Ok((pos, flags))
}

fn expect_args(pos: &[String], n: usize, usage: &str) -> Result<(), String> {
    if pos.len() == n {
        Ok(())
    } else {
        Err(format!("uso: iptv {usage}"))
    }
}

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("não foi possível ler {path}: {e}"))
}

fn unix_flag(flags: &BTreeMap<String, String>, name: &str) -> Result<Option<i64>, String> {
    flags
        .get(name)
        .map(|v| {
            v.parse::<i64>()
                .map_err(|_| format!("--{name} deve ser um instante Unix em segundos: {v}"))
        })
        .transpose()
}

fn system_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn load_channels(path: &str) -> Result<(m3u::Playlist, Vec<Channel>), String> {
    let bytes = read_file(path)?;
    let playlist = m3u::parse(&bytes, None);
    let channels = playlist.channels("cli");
    Ok((playlist, channels))
}

/// Lê a grade de um canal do XMLTV (aceita gzip), já normalizada.
fn load_schedule(path: &str, tvg_id: &str) -> Result<Vec<Programme>, String> {
    let file = fs::File::open(path).map_err(|e| format!("não foi possível ler {path}: {e}"))?;
    let mut list = Vec::new();
    xmltv::for_each(BufReader::new(file), |item| {
        if let XmltvItem::Programme(p) = item {
            if p.channel_id == tvg_id {
                list.push(p);
            }
        }
    })
    .map_err(|e| format!("XMLTV inválido em {path}: {e}"))?;
    normalize_schedule(&mut list);
    Ok(list)
}

fn fmt_time(ts: i64) -> String {
    let c = iptv_core::timeutil::to_civil(ts);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}Z",
        c.year, c.month, c.day, c.hour, c.minute
    )
}

fn fmt_programme(p: &Programme) -> String {
    format!("{} - {} {}", fmt_time(p.start), fmt_time(p.stop), p.title)
}

// ------------------------------------------------------------ subcomandos

fn parse_m3u(args: &[String]) -> CliResult {
    expect_args(args, 1, "parse-m3u <arquivo.m3u>")?;
    let (playlist, channels) = load_channels(&args[0])?;
    let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &channels {
        *groups
            .entry(c.group.as_deref().unwrap_or("(sem grupo)"))
            .or_default() += 1;
    }
    let mut out = format!("canais: {}\ngrupos: {}\n", channels.len(), groups.len());
    for (g, n) in &groups {
        out += &format!("  {g}: {n}\n");
    }
    out += &format!("avisos: {}\n", playlist.warnings.len());
    for w in &playlist.warnings {
        out += &match w {
            Warning::Encoding => {
                "  - codificação não UTF-8 (decodificado como Windows-1252)\n".to_string()
            }
            Warning::MissingHeader => "  - cabeçalho #EXTM3U ausente\n".to_string(),
            Warning::OrphanExtinf(l) => format!("  - #EXTINF sem URL na linha {l}\n"),
            Warning::LineTooLong(l) => {
                format!("  - linha {l} acima do limite de 256 KiB foi descartada\n")
            }
        };
    }
    for u in playlist.epg_urls() {
        out += &format!("epg: {u}\n");
    }
    Ok(out)
}

fn search(args: &[String]) -> CliResult {
    expect_args(args, 2, "search <arquivo.m3u> <termo>")?;
    let (_, channels) = load_channels(&args[0])?;
    let index = SearchIndex::build(channels.iter().map(|c| SearchItem {
        id: c.id.clone(),
        name: c.name.clone(),
        number: c.number,
    }));
    let hits = index.search(&args[1], 50);
    let mut out = String::new();
    for h in &hits {
        let num = h
            .item
            .number
            .map(|n| n.to_string())
            .unwrap_or_else(|| "-".into());
        out += &format!("{num}\t{}\n", h.item.name);
    }
    out += &format!("{} resultado(s)\n", hits.len());
    Ok(out)
}

fn epg_now(args: &[String]) -> CliResult {
    let (pos, flags) = split_flags(args, &["now"])?;
    expect_args(&pos, 2, "epg-now <guia.xml> <tvg-id> [--now UNIX]")?;
    let now = unix_flag(&flags, "now")?.unwrap_or_else(system_now);
    let list = load_schedule(&pos[0], &pos[1])?;
    if list.is_empty() {
        return Err(format!("nenhum programa para o tvg-id {}", pos[1]));
    }
    let mut out = String::new();
    match current_program(&list, now) {
        Some(p) => out += &format!("agora: {}\n", fmt_programme(p)),
        None => out += "agora: (nenhum programa em exibição)\n",
    }
    match next_program(&list, now) {
        Some(p) => out += &format!("a seguir: {}\n", fmt_programme(p)),
        None => out += "a seguir: (nenhum)\n",
    }
    Ok(out)
}

fn catchup_url(args: &[String]) -> CliResult {
    let (pos, flags) = split_flags(args, &["now", "at"])?;
    expect_args(
        &pos,
        3,
        "catchup-url <arquivo.m3u> <guia.xml> <tvg-id> [--at UNIX] [--now UNIX]",
    )?;
    let now = unix_flag(&flags, "now")?.unwrap_or_else(system_now);
    let at = unix_flag(&flags, "at")?.unwrap_or(now);
    let (_, channels) = load_channels(&pos[0])?;
    let channel = channels
        .iter()
        .find(|c| c.tvg_id.as_deref() == Some(pos[2].as_str()))
        .ok_or_else(|| format!("canal com tvg-id {} não encontrado na playlist", pos[2]))?;
    let cfg = channel
        .catchup
        .as_ref()
        .ok_or_else(|| format!("o canal {} não declara catch-up", channel.name))?;
    let list = load_schedule(&pos[1], &pos[2])?;
    let programme = current_program(&list, at)
        .ok_or_else(|| format!("nenhum programa em exibição no instante {at}"))?;
    let url = build_catchup_url(channel, programme, now, cfg).map_err(|e| e.to_string())?;
    Ok(format!("{url}\n"))
}

fn export_config(args: &[String]) -> CliResult {
    let (pos, flags) = split_flags(args, &["lang"])?;
    let mut settings = Settings::default();
    if let Some(tag) = flags.get("lang") {
        settings.language = iptv_app::i18n::Lang::parse(tag)
            .ok_or_else(|| format!("idioma não suportado: {tag} (use pt-BR, en ou es)"))?;
    }
    let mut sources = Vec::new();
    for (i, arg) in pos.iter().enumerate() {
        let (name, url) = arg
            .split_once('=')
            .ok_or_else(|| format!("fonte inválida (esperado nome=url): {arg}"))?;
        sources.push(Source {
            id: format!("src{}", i + 1),
            name: name.to_string(),
            kind: SourceKind::M3uUrl,
            url: url.to_string(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        });
    }
    let cfg = ConfigExport::new(&sources, settings.to_preferences());
    Ok(export_json(&cfg) + "\n")
}

// ----------------------------------------------------------- notas do IMDb

/// Filme ou série pela URL (`/movie/`, `/series/`) ou, sem isso, por extensão de vídeo.
fn classify_entry(url: &str, title: &str) -> Option<(iptv_ratings::Kind, String)> {
    use iptv_ratings::{series_name, Kind};
    if url.contains("/series/") {
        return Some((Kind::Series, series_name(title)));
    }
    if url.contains("/movie/") {
        return Some((Kind::Movie, title.to_string()));
    }
    if url.contains("/live/") {
        return None;
    }
    let path = url.split(['?', '#']).next().unwrap_or("");
    let ext = path
        .rsplit('/')
        .next()?
        .rsplit_once('.')?
        .1
        .to_ascii_lowercase();
    if !["mp4", "mkv", "avi", "mov", "m4v", "wmv", "flv", "webm"].contains(&ext.as_str()) {
        return None;
    }
    let sn = series_name(title);
    Some(if sn != title.trim() {
        (Kind::Series, sn)
    } else {
        (Kind::Movie, title.to_string())
    })
}

fn imdb_ratings(args: &[String]) -> CliResult {
    use iptv_net::imdb::{dataset_client, run_job, ImdbProgress, Origin};
    use iptv_ratings::{Kind, NeededSet, RatingsJob};
    use std::sync::atomic::AtomicBool;

    let download = args.iter().any(|a| a == "--download");
    let dev_local = args.iter().any(|a| a == "--dev-local");
    let tmdb_all = args.iter().any(|a| a == "--tmdb-all");
    let rest: Vec<String> = args
        .iter()
        .filter(|a| !["--download", "--dev-local", "--tmdb-all"].contains(&a.as_str()))
        .cloned()
        .collect();
    let (mut pos, flags) = split_flags(
        &rest,
        &[
            "imdb-dir",
            "out",
            "year",
            "index",
            "build-index",
            "tmdb-key-env",
            "tmdb-cache",
            "tmdb-limit",
            "tmdb-examples",
            "tmdb-base",
        ],
    )?;
    // chave do TMDb (opcional): variável de ambiente ou `.tarsio-local/teste.env`
    let mut tmdb_key: Option<String> = None;
    if let Some(var) = flags.get("tmdb-key-env") {
        tmdb_key = Some(
            std::env::var(var)
                .ok()
                .filter(|k| !k.trim().is_empty())
                .ok_or_else(|| format!("a variável de ambiente {var} está vazia ou ausente"))?,
        );
    }
    if dev_local {
        let (key, list) = tmdb_cmd::read_dev_local()?;
        if tmdb_key.is_none() {
            tmdb_key = key;
        }
        if pos.is_empty() {
            pos.extend(list);
        }
    }
    expect_args(
        &pos,
        1,
        "imdb-ratings <arquivo.m3u> (--imdb-dir PASTA | --download) [--out ratings.json]",
    )?;
    if !download && !flags.contains_key("imdb-dir") && !flags.contains_key("index") {
        return Err("informe --imdb-dir PASTA (com os .gz), --download ou --index ARQUIVO".into());
    }
    let year = match flags.get("year") {
        Some(y) => y
            .parse::<i32>()
            .map_err(|_| format!("--year inválido: {y}"))?,
        None => iptv_core::timeutil::to_civil(system_now()).year as i32,
    };
    let t0 = std::time::Instant::now();
    let bytes = read_file(&pos[0])?;
    let pl = m3u::parse(&bytes, None);
    let mut needed = NeededSet::new();
    let mut raw: std::collections::HashSet<(Kind, String)> = Default::default();
    // capas do TMDb (a primeira de cada título, como o catálogo faz com a série)
    let mut posters: Vec<iptv_ratings::TmdbItem> = Vec::new();
    let mut poster_keys: std::collections::HashSet<(Kind, String)> = Default::default();
    for e in &pl.entries {
        if let Some((kind, name)) = classify_entry(&e.url, &e.title) {
            raw.insert((kind, name.clone()));
            needed.add(kind, &name, None, e.group.as_deref().unwrap_or(""));
            if tmdb_key.is_some() {
                if let Some(logo) = e.attrs.get("tvg-logo") {
                    if let Some(it) = iptv_ratings::tmdb::make_item(kind, &name, None, logo) {
                        if poster_keys.insert((kind, it.key.clone())) {
                            posters.push(it);
                        }
                    }
                }
            }
        }
    }
    let n_movies = raw.iter().filter(|(k, _)| *k == Kind::Movie).count();
    let n_series = raw.len() - n_movies;
    let now = system_now();
    let needed_len;
    let mut res;
    if let Some(idx) = flags.get("index") {
        // casamento local contra o índice compacto: sem rede e sem as bases grandes
        needed_len = needed.len();
        let f = fs::File::open(idx).map_err(|e| format!("não foi possível ler {idx}: {e}"))?;
        res = iptv_ratings::match_index(BufReader::new(f), needed, year, now)?;
    } else {
        let build = flags.get("build-index");
        let mut job = if build.is_some() {
            RatingsJob::with_index(needed, year)
        } else {
            RatingsJob::new(needed, year)
        };
        let cancel = AtomicBool::new(false);
        let mut last = -1i32;
        let mut progress = |p: ImdbProgress| {
            let pct = (p.fraction * 100.0) as i32;
            if pct != last {
                last = pct;
                eprint!("\rIMDb: {pct:3}% (arquivo {}/3)  ", p.file + 1);
            }
        };
        let client;
        let origin = if download {
            client = dataset_client(&iptv_net::NetConfig::default());
            Origin::Network(&client, iptv_ratings::DEFAULT_BASE)
        } else {
            Origin::Dir(std::path::Path::new(&flags["imdb-dir"]))
        };
        run_job(&mut job, origin, &cancel, &mut progress).map_err(|e| e.to_string())?;
        eprintln!();
        needed_len = job.needed_len();
        if let Some(path) = build {
            let f = fs::File::create(path)
                .map_err(|e| format!("não foi possível gravar {path}: {e}"))?;
            let mut w = std::io::BufWriter::new(f);
            let (r, st) = job.finish_with_index(now, &mut w)?;
            eprintln!(
                "índice local: {} títulos, {:.1} MB",
                st.titles,
                st.bytes as f64 / 1e6
            );
            res = r;
        } else {
            res = job.finish(now)?;
        }
    }
    let before_stats = res.stats.clone();
    let mut tmdb_report = String::new();
    if let Some(key) = tmdb_key {
        let opts = tmdb_cmd::Opts {
            key,
            cache: flags.get("tmdb-cache").map(std::path::PathBuf::from),
            all: tmdb_all,
            limit: match flags.get("tmdb-limit") {
                Some(n) => Some(
                    n.parse()
                        .map_err(|_| format!("--tmdb-limit inválido: {n}"))?,
                ),
                None => None,
            },
            examples: match flags.get("tmdb-examples") {
                Some(n) => n
                    .parse()
                    .map_err(|_| format!("--tmdb-examples inválido: {n}"))?,
                None => 15,
            },
            imdb_dir: flags.get("imdb-dir").map(std::path::PathBuf::from),
            download,
            base: flags.get("tmdb-base").cloned(),
        };
        tmdb_report = tmdb_cmd::run(posters, &mut res, &opts)?;
    }
    let s = &before_stats;
    let pct = |a: u32, b: u32| {
        if b == 0 {
            0.0
        } else {
            100.0 * a as f64 / b as f64
        }
    };
    let mut out = String::new();
    out += &format!(
        concat!(
            "itens distintos na lista: {} filmes, {} séries (nomes brutos)\n",
            "considerados (sem adultos/shows/esportes, chaves únicas): {}\n",
            "filmes : {}/{} com nota ({:.1} %)\n",
            "séries : {}/{} com nota ({:.1} %)\n",
            "confiança: ano={} único={} dica={} popular={}\n",
            "sem candidato: {}  ano divergente: {}  ambíguos: {}\n",
            "tempo: {:.1} s\n"
        ),
        n_movies,
        n_series,
        needed_len,
        s.movies_matched,
        s.movies_needed,
        pct(s.movies_matched, s.movies_needed),
        s.series_matched,
        s.series_needed,
        pct(s.series_matched, s.series_needed),
        s.by_confidence[0],
        s.by_confidence[1],
        s.by_confidence[2],
        s.by_confidence[3],
        s.no_candidate,
        s.year_rejected,
        s.ambiguous,
        t0.elapsed().as_secs_f64()
    );
    if let Some(path) = flags.get("out") {
        let json = serde_json::to_string(&res).map_err(|e| e.to_string())?;
        fs::write(path, json).map_err(|e| format!("não foi possível gravar {path}: {e}"))?;
        out += &format!(
            "gravado: {path} ({} notas)
",
            res.records.len()
        );
    }
    out += &tmdb_report;
    out += "Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.
";
    Ok(out)
}
