//! `iptv`: CLI de referência. Opera somente sobre arquivos locais (sem rede).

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
