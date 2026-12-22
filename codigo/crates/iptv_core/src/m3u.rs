// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A1 — Parser M3U estendido, tolerante e linear (`O(n)`), sem expressões regulares.

use std::collections::BTreeMap;

use url::Url;

use crate::model::{CatchupConfig, CatchupMode, Channel, StreamOptions};

/// A URL carrega credenciais (usuário/senha na autoridade ou parâmetros sensíveis) e não deve ser gravada em claro.
pub fn is_sensitive_url(input: &str) -> bool {
    Url::parse(input).is_ok_and(|p| {
        !p.username().is_empty() || p.password().is_some()
            || p.query_pairs().any(|(k, _)| ["username", "password", "token", "auth", "key"].iter().any(|s| k.eq_ignore_ascii_case(s)))
    })
}

/// Identificador estável do painel (host, porta e hash do usuário), sem credenciais legíveis.
/// Aceita a URL de um stream `/live/USUARIO/SENHA/ID`, `get.php`/`xmltv.php?username=` ou a forma
/// sintética `xtream-ref://PAINEL/ID` usada para enviar canais a um worker sem expor credenciais.
pub fn panel_key(input: &str) -> Option<String> {
    xtream_stream_ref(input).map(|(panel, _)| panel).or_else(|| panel_of_url(input))
}

fn user_hash(user: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in user.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn decode_component(s: &str) -> Option<String> {
    let encoded = format!("v={}", s.replace('+', "%2B"));
    url::form_urlencoded::parse(encoded.as_bytes()).next().map(|(_, v)| v.into_owned())
}

fn panel_of_url(input: &str) -> Option<String> {
    let source = Url::parse(input).ok()?;
    if !matches!(source.scheme(), "http" | "https") { return None; }
    let host = source.host_str()?.to_ascii_lowercase();
    let host = match source.port() { Some(port) => format!("{host}:{port}"), None => host };
    let parts: Vec<_> = source.path_segments()?.collect();
    let user = if parts.len() == 1 && matches!(parts[0], "get.php" | "xmltv.php") {
        source.query_pairs().find(|(k, _)| k == "username").map(|(_, v)| v.into_owned())?
    } else if parts.len() == 4 && parts[0] == "live" {
        decode_component(parts[1])?
    } else {
        return None;
    };
    if user.is_empty() { return None; }
    Some(format!("{host}|{}", user_hash(&user)))
}

/// Painel de uma fonte: o servidor Xtream (base + usuário) ou a URL M3U de painel.
pub fn source_panel_key(kind: crate::model::SourceKind, url: &str, username: Option<&str>) -> Option<String> {
    if kind == crate::model::SourceKind::Xtream {
        let mut base = Url::parse(url.trim()).ok()?;
        let user = username.filter(|u| !u.is_empty())?;
        base.set_path("/get.php");
        base.set_query(None);
        base.query_pairs_mut().append_pair("username", user);
        return panel_of_url(base.as_str());
    }
    panel_key(url)
}

/// Origem de um guia derivado: a única fonte do mesmo painel. Sem casamento ou com mais de um
/// (ambíguo), não há origem.
pub fn infer_epg_origin(guide_panel: &str, sources: &[(String, Option<String>)]) -> Option<String> {
    let mut found = sources.iter().filter(|(_, panel)| panel.as_deref() == Some(guide_panel));
    let first = found.next()?;
    if found.next().is_some() { return None; }
    Some(first.0.clone())
}

/// (painel, id do stream) de uma URL `/live/USUARIO/SENHA/ID[.ext]` ou da forma sintética `xtream-ref://PAINEL/ID`.
pub fn xtream_stream_ref(input: &str) -> Option<(String, String)> {
    if let Some(rest) = input.strip_prefix("xtream-ref://") {
        let (panel, id) = rest.rsplit_once('/')?;
        return (!panel.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .then(|| (panel.to_string(), id.to_string()));
    }
    if !input.contains("/live/") { return None; }
    let url = Url::parse(input).ok()?;
    let parts: Vec<_> = url.path_segments()?.collect();
    if parts.len() != 4 || parts[0] != "live" || parts[1].is_empty() || parts[2].is_empty() { return None; }
    let id = parts[3].split('.').next().unwrap_or_default();
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) { return None; }
    Some((panel_of_url(input)?, id.to_string()))
}

/// Forma sintética sem credenciais para enviar um canal ao casamento em worker.
pub fn xtream_ref_url(input: &str) -> Option<String> {
    let (panel, id) = xtream_stream_ref(input)?;
    Some(format!("xtream-ref://{panel}/{id}"))
}

/// Propõe o XMLTV do mesmo painel, sem efetuar acesso à rede.
pub fn provider_epg_url(input: &str) -> Option<String> {
    let source = Url::parse(input).ok()?;
    if !matches!(source.scheme(), "http" | "https") || source.host_str().is_none()
        || !source.username().is_empty() || source.password().is_some() {
        return None;
    }
    let parts: Vec<_> = source.path_segments()?.collect();
    let (user, pass) = if parts.len() == 1 && parts[0] == "get.php" {
        let mut user = None;
        let mut pass = None;
        for (key, value) in source.query_pairs() {
            match key.as_ref() {
                "username" if user.is_none() => user = Some(value.into_owned()),
                "password" if pass.is_none() => pass = Some(value.into_owned()),
                "username" | "password" => return None,
                _ => {}
            }
        }
        (user?, pass?)
    } else if parts.len() == 4 && parts[0] == "live"
        && !parts[3].split('.').next().unwrap_or_default().is_empty()
        && parts[3].split('.').next().unwrap_or_default().bytes().all(|b| b.is_ascii_digit()) {
        let decode = |s: &str| {
            let encoded = format!("v={}", s.replace('+', "%2B"));
            url::form_urlencoded::parse(encoded.as_bytes()).next().map(|(_, v)| v.into_owned())
        };
        (decode(parts[1])?, decode(parts[2])?)
    } else {
        return None;
    };
    if user.is_empty() || pass.is_empty() { return None; }
    let mut result = source;
    result.set_path("/xmltv.php");
    result.set_query(None);
    result.set_fragment(None);
    result.query_pairs_mut().append_pair("username", &user).append_pair("password", &pass);
    Some(result.into())
}

#[cfg(test)]
mod provider_epg_tests {
    use super::provider_epg_url;

    #[test]
    fn derives_only_supported_panel_urls() {
        assert_eq!(provider_epg_url("https://example.com/live/user/p%40ss/123.ts").as_deref(),
            Some("https://example.com/xmltv.php?username=user&password=p%40ss"));
        assert_eq!(provider_epg_url("http://example.com:8080/get.php?username=u&password=p%2Bq&type=m3u").as_deref(),
            Some("http://example.com:8080/xmltv.php?username=u&password=p%2Bq"));
        assert_eq!(provider_epg_url("http://example.com:8080/live/u/p/123.ts").as_deref(),
            Some("http://example.com:8080/xmltv.php?username=u&password=p"));
        assert!(provider_epg_url("http://example.com/movie/u/p/123.ts").is_none());
        assert!(provider_epg_url("http://example.com/get.php?username=u&password=p&password=q").is_none());
        assert!(provider_epg_url("ftp://example.com/live/u/p/1.ts").is_none());
    }
}

/// Avisos não fatais emitidos durante o parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// Bytes não eram UTF-8 válido; decodificado como Windows-1252.
    Encoding,
    /// Primeira linha útil não era `#EXTM3U`.
    MissingHeader,
    /// `#EXTINF` sem URL (número da linha, base 1).
    OrphanExtinf(usize),
    /// Linha acima do limite suportado foi descartada (número da linha, base 1).
    LineTooLong(usize),
}

/// Limite máximo de bytes em uma única linha M3U antes do descarte incremental.
pub const MAX_LINE_BYTES: usize = 256 * 1024;

/// Entrada (item) da playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct M3uEntry {
    /// Atributos do `#EXTINF` com chaves em minúsculas.
    pub attrs: BTreeMap<String, String>,
    pub duration: f64,
    pub title: String,
    pub url: String,
    /// `group-title` ou, na ausência, `#EXTGRP`.
    pub group: Option<String>,
    pub options: StreamOptions,
    /// Linhas `#KODIPROP:` (conteúdo após os dois-pontos).
    pub props: Vec<String>,
    /// Linha (base 1) do `#EXTINF`.
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playlist {
    pub header_attrs: BTreeMap<String, String>,
    pub entries: Vec<M3uEntry>,
    pub warnings: Vec<Warning>,
    /// A última diretiva EXTINF não tinha URL quando o texto terminou.
    pub trailing_orphan: bool,
    /// SS IPTV: itens `content-type="playlist"` (atalho para outra lista). Não são canais e
    /// nunca são baixados; ficam aqui só como registro.
    pub nested: Vec<String>,
}

impl Playlist {
    /// URLs de EPG declaradas no cabeçalho (`url-tvg`, `x-tvg-url`), separadas por vírgula.
    pub fn epg_urls(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for key in ["url-tvg", "x-tvg-url"] {
            if let Some(v) = self.header_attrs.get(key) {
                for part in v.split(',') {
                    let p = part.trim();
                    if !p.is_empty() && !out.iter().any(|o| o == p) {
                        out.push(p.to_string());
                    }
                }
            }
        }
        out
    }

    /// Converte as entradas em canais do modelo, herdando padrões do cabeçalho
    /// (`catchup`, `catchup-days`, `catchup-source`, `tvg-shift`).
    pub fn channels(&self, source_id: &str) -> Vec<Channel> {
        self.entries
            .iter()
            .map(|e| entry_to_channel(e, source_id, &self.header_attrs))
            .collect()
    }
}

/// Identificador estável (FNV-1a 64 bits em hexadecimal) derivado de um texto, p.ex. a URL.
pub fn stable_id(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Cria um [`Channel`] a partir de uma entrada M3U.
pub fn entry_to_channel(
    e: &M3uEntry,
    source_id: &str,
    header: &BTreeMap<String, String>,
) -> Channel {
    let get = |k: &str| e.attrs.get(k).filter(|v| !v.is_empty()).cloned();
    let hget = |k: &str| header.get(k).filter(|v| !v.is_empty()).cloned();

    let mode = get("catchup")
        .or_else(|| hget("catchup"))
        .and_then(|m| CatchupMode::parse(&m));
    let catchup = mode.map(|mode| CatchupConfig {
        mode,
        days: get("catchup-days")
            .or_else(|| hget("catchup-days"))
            .and_then(|d| d.trim().parse().ok())
            .unwrap_or(0),
        source: get("catchup-source").or_else(|| hget("catchup-source")),
        server_offset_secs: 0,
    });
    let mut options = e.options.clone();
    if options.user_agent.is_none() {
        options.user_agent = get("user-agent");
    }
    Channel {
        id: stable_id(&e.url),
        source_id: source_id.to_string(),
        name: if e.title.is_empty() {
            get("tvg-name").unwrap_or_else(|| e.url.clone())
        } else {
            e.title.clone()
        },
        number: get("tvg-chno").and_then(|n| n.trim().parse().ok()),
        logo: get("tvg-logo"),
        group: e.group.clone(),
        category_id: None,
        tvg_id: get("tvg-id"),
        tvg_name: get("tvg-name"),
        tvg_shift: get("tvg-shift")
            .or_else(|| hget("tvg-shift"))
            .and_then(|s| s.trim().replace(',', ".").parse().ok()),
        url: e.url.clone(),
        catchup,
        options,
    }
}

/// Resultado de [`parse_channels`].
#[derive(Debug, Clone, Default)]
pub struct ParsedChannels {
    pub channels: Vec<Channel>,
    pub epg_urls: Vec<String>,
    pub warnings: usize,
}

/// Analisa a lista e já converte em canais, em fluxo: não mantém os bytes crus nem todas as
/// entradas intermediárias na memória. O resultado é equivalente a `parse(..).channels(..)`.
pub fn parse_channels(bytes: &[u8], base: Option<&Url>, source_id: &str) -> ParsedChannels {
    parse_channels_reader(std::io::Cursor::new(bytes), base, source_id)
        .expect("leitura em memória não falha")
}

/// Analisa a lista a partir de um leitor em fluxo e converte em canais sem carregar o arquivo inteiro.
pub fn parse_channels_reader<R: std::io::Read>(
    reader: R,
    base: Option<&Url>,
    source_id: &str,
) -> std::io::Result<ParsedChannels> {
    let mut out = ParsedChannels::default();
    let mut header: BTreeMap<String, String> = BTreeMap::new();
    let summary = stream_reader(reader, base, true, |ev| match ev {
        M3uEvent::Header(h) => {
            header = h.clone();
            out.epg_urls = epg_urls_from_header(&header);
        }
        M3uEvent::Entry(e) => out.channels.push(entry_to_channel(&e, source_id, &header)),
        M3uEvent::Nested(_) => {}
        M3uEvent::Warning(_) => out.warnings += 1,
    })?;
    let _ = summary;
    Ok(out)
}

#[cfg(test)]
fn parse_channels_with(
    bytes: &[u8],
    base: Option<&Url>,
    source_id: &str,
    chunk: usize,
) -> ParsedChannels {
    struct ChunkedReader<'a> {
        rest: &'a [u8],
        chunk: usize,
    }
    impl std::io::Read for ChunkedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(self.chunk).min(self.rest.len());
            buf[..n].copy_from_slice(&self.rest[..n]);
            self.rest = &self.rest[n..];
            Ok(n)
        }
    }
    parse_channels_reader(ChunkedReader { rest: bytes, chunk: chunk.max(1) }, base, source_id)
        .expect("leitura em memória não falha")
}

/// Resultado de [`parse_catalog`].
#[derive(Debug, Clone, Default)]
pub struct ParsedCatalog {
    pub catalog: crate::m3u_catalog::M3uCatalog,
    pub epg_urls: Vec<String>,
    pub warnings: usize,
    /// Entrada EXTINF incompleta indica arquivo truncado.
    pub incomplete: bool,
    /// Primeiros bytes indicam HTML/JSON de erro ou conteúdo binário (não é playlist).
    pub invalid_prefix: bool,
    pub invalid_entries: usize,
    pub valid_entries: usize,
}

/// Como [`parse_channels`], mas classifica cada entrada (ao vivo, filme, episódio) e já devolve
/// categorias, canais, filmes, séries e episódios (`m3u_catalog`), sem carregar o texto inteiro.
pub fn parse_catalog(bytes: &[u8], base: Option<&Url>, source_id: &str) -> ParsedCatalog {
    parse_catalog_reader(std::io::Cursor::new(bytes), base, source_id)
        .expect("leitura em memória não falha")
}

/// Lê e classifica o catálogo M3U diretamente de um fluxo (`Read`), mantendo em memória apenas o
/// catálogo resultante e o buffer curto da linha atual.
pub fn parse_catalog_reader<R: std::io::Read>(
    reader: R,
    base: Option<&Url>,
    source_id: &str,
) -> std::io::Result<ParsedCatalog> {
    let mut out = ParsedCatalog::default();
    let mut b = crate::m3u_catalog::M3uCatalogBuilder::new(source_id);
    let summary = stream_reader(reader, base, true, |ev| match ev {
        M3uEvent::Header(h) => {
            out.epg_urls = epg_urls_from_header(h);
            b.set_header(h.clone());
        }
        M3uEvent::Entry(e) => {
            out.valid_entries += 1;
            b.push_entry(&e);
        }
        M3uEvent::Nested(_) => {}
        M3uEvent::Warning(w) => {
            if matches!(w, Warning::OrphanExtinf(_)) {
                out.invalid_entries += 1;
            }
            out.warnings += 1;
        }
    })?;
    out.incomplete = summary.trailing_orphan
        || out.invalid_entries.saturating_mul(5)
            > out.valid_entries.saturating_add(out.invalid_entries);
    out.invalid_prefix = summary.invalid_prefix;
    out.catalog = b.finish();
    Ok(out)
}

const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

/// Decodifica bytes: remove BOM UTF-8; se não for UTF-8 válido usa Windows-1252.
/// Retorna o texto e se houve *fallback*.
pub fn decode_text(bytes: &[u8]) -> (String, bool) {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), false),
        Err(_) => {
            let s: String = bytes
                .iter()
                .map(|&b| match b {
                    0x80..=0x9F => char::from_u32(CP1252_HIGH[(b - 0x80) as usize] as u32)
                        .unwrap_or('\u{FFFD}'),
                    _ => b as char,
                })
                .collect();
            (s, true)
        }
    }
}

/// Lê atributos `chave=valor` a partir de `chars[pos..]`.
/// Retorna os atributos e, se encontrada, a posição logo após a primeira vírgula fora de aspas.
fn parse_attrs(chars: &[char], mut pos: usize) -> (BTreeMap<String, String>, Option<usize>) {
    let mut attrs = BTreeMap::new();
    let n = chars.len();
    while pos < n {
        while pos < n && chars[pos].is_whitespace() {
            pos += 1;
        }
        if pos >= n {
            break;
        }
        if chars[pos] == ',' {
            return (attrs, Some(pos + 1));
        }
        // chave: até '=', espaço ou vírgula
        let ks = pos;
        while pos < n && chars[pos] != '=' && chars[pos] != ',' && !chars[pos].is_whitespace() {
            pos += 1;
        }
        let key: String = chars[ks..pos].iter().collect::<String>().to_lowercase();
        if pos >= n || chars[pos] != '=' {
            // token solto sem valor: ignora
            continue;
        }
        pos += 1; // '='
        let value: String;
        if pos < n && (chars[pos] == '"' || chars[pos] == '\'') {
            let q = chars[pos];
            pos += 1;
            let vs = pos;
            while pos < n && chars[pos] != q {
                pos += 1;
            }
            value = chars[vs..pos].iter().collect();
            if pos < n {
                pos += 1; // aspa de fechamento
            }
        } else {
            let vs = pos;
            while pos < n && chars[pos] != ',' && !chars[pos].is_whitespace() {
                pos += 1;
            }
            value = chars[vs..pos].iter().collect();
        }
        if !key.is_empty() {
            attrs.insert(key, value);
        }
    }
    (attrs, None)
}

struct Pending {
    line: usize,
    duration: f64,
    attrs: BTreeMap<String, String>,
    title: String,
    ext_group: Option<String>,
    options: StreamOptions,
    props: Vec<String>,
}

fn parse_extinf(rest: &str, line: usize) -> Pending {
    let chars: Vec<char> = rest.chars().collect();
    let n = chars.len();
    let mut pos = 0;
    while pos < n && chars[pos].is_whitespace() {
        pos += 1;
    }
    // duração: token até espaço/vírgula; se contiver '=' não é duração.
    let ds = pos;
    while pos < n && chars[pos] != ',' && !chars[pos].is_whitespace() {
        pos += 1;
    }
    let token: String = chars[ds..pos].iter().collect();
    let duration = if token.contains('=') {
        pos = ds;
        -1.0
    } else {
        token.trim().parse::<f64>().unwrap_or(-1.0)
    };
    let (attrs, title_pos) = parse_attrs(&chars, pos);
    let title = title_pos
        .map(|p| chars[p..].iter().collect::<String>().trim().to_string())
        .unwrap_or_default();
    Pending {
        line,
        duration,
        attrs,
        title,
        ext_group: None,
        options: StreamOptions::default(),
        props: Vec::new(),
    }
}

fn resolve_url(raw: &str, base: Option<&Url>) -> String {
    if Url::parse(raw).is_ok() {
        return raw.to_string();
    }
    match base.and_then(|b| b.join(raw).ok()) {
        Some(u) => u.to_string(),
        None => raw.to_string(),
    }
}

/// A lista é HLS (mestre ou de mídia)? Decide pelo conteúdo.
pub fn hls_detect(bytes: &[u8]) -> bool {
    crate::hls::detect(bytes).is_some()
}

/// Detecta respostas HTML/JSON de erro e conteúdo binário que não são playlists.
pub fn invalid_payload_prefix(bytes: &[u8]) -> bool {
    let prefix = &bytes[..bytes.len().min(4096)];
    if prefix.contains(&0) {
        return true;
    }
    let text = String::from_utf8_lossy(prefix);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with('<') || trimmed.starts_with('{') || trimmed.starts_with('[')
}

fn epg_urls_from_header(header: &BTreeMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["url-tvg", "x-tvg-url"] {
        if let Some(v) = header.get(key) {
            for part in v.split(',') {
                let p = part.trim();
                if !p.is_empty() && !out.iter().any(|o| o == p) {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

/// Faz o parsing de uma playlist M3U. `base` (URL da playlist) resolve URLs relativas.
pub fn parse(bytes: &[u8], base: Option<&Url>) -> Playlist {
    parse_reader(std::io::Cursor::new(bytes), base).expect("leitura em memória não falha")
}

/// Faz o parsing incremental de uma playlist M3U a partir de um leitor (`Read`), sem carregar o
/// texto bruto inteiro na memória.
pub fn parse_reader<R: std::io::Read>(
    reader: R,
    base: Option<&Url>,
) -> std::io::Result<Playlist> {
    let mut pl = Playlist::default();
    let summary = stream_reader(reader, base, true, |ev| match ev {
        M3uEvent::Header(h) => pl.header_attrs = h.clone(),
        M3uEvent::Entry(e) => pl.entries.push(e),
        M3uEvent::Nested(u) => pl.nested.push(u),
        M3uEvent::Warning(w) => pl.warnings.push(w),
    })?;
    pl.trailing_orphan = summary.trailing_orphan;
    Ok(pl)
}

/// Como [`parse`], mas sem detectar HLS: para blocos de continuação de uma lista de canais
/// (uma etiqueta `#EXT-X-...` perdida no meio nunca pode transformar o bloco em um canal).
pub fn parse_plain(bytes: &[u8], base: Option<&Url>) -> Playlist {
    let mut pl = Playlist::default();
    let summary = stream_reader(std::io::Cursor::new(bytes), base, false, |ev| match ev {
        M3uEvent::Header(h) => pl.header_attrs = h.clone(),
        M3uEvent::Entry(e) => pl.entries.push(e),
        M3uEvent::Nested(u) => pl.nested.push(u),
        M3uEvent::Warning(w) => pl.warnings.push(w),
    })
    .expect("leitura em memória não falha");
    pl.trailing_orphan = summary.trailing_orphan;
    pl
}

enum M3uEvent<'a> {
    Header(&'a BTreeMap<String, String>),
    Entry(M3uEntry),
    Nested(String),
    Warning(Warning),
}

struct StreamSummary {
    trailing_orphan: bool,
    invalid_prefix: bool,
}

fn decode_cp1252_into(bytes: &[u8], out: &mut String) {
    out.clear();
    out.reserve(bytes.len());
    for &b in bytes {
        let ch = match b {
            0x80..=0x9F => char::from_u32(CP1252_HIGH[(b - 0x80) as usize] as u32)
                .unwrap_or('\u{FFFD}'),
            _ => b as char,
        };
        out.push(ch);
    }
}

struct M3uStreamState<'a> {
    base: Option<&'a Url>,
    invalid_prefix: bool,
    line_no: usize,
    seen_first: bool,
    saw_encoding_warning: bool,
    pending: Option<Pending>,
    pending_cr: bool,
    stripped_bom: bool,
    dropping_line: bool,
    abort_invalid_prefix: bool,
    line_buf: Vec<u8>,
    scratch: String,
    trailing_orphan: bool,
    #[cfg(test)]
    peak_line_cap: usize,
}

impl<'a> M3uStreamState<'a> {
    fn new(base: Option<&'a Url>, invalid_prefix: bool) -> Self {
        Self {
            base,
            invalid_prefix,
            line_no: 0,
            seen_first: false,
            saw_encoding_warning: false,
            pending: None,
            pending_cr: false,
            stripped_bom: false,
            dropping_line: false,
            abort_invalid_prefix: false,
            line_buf: Vec::new(),
            scratch: String::new(),
            trailing_orphan: false,
            #[cfg(test)]
            peak_line_cap: 0,
        }
    }

    #[inline]
    fn record_buf_cap(&mut self) {
        #[cfg(test)]
        {
            self.peak_line_cap = self.peak_line_cap.max(self.line_buf.capacity());
        }
    }

    fn reject_oversized_line(&mut self, still_in_line: bool, on_event: &mut impl FnMut(M3uEvent<'_>)) {
        self.line_buf = Vec::new();
        self.line_no += 1;
        on_event(M3uEvent::Warning(Warning::LineTooLong(self.line_no)));
        self.dropping_line = still_in_line;
        if self.invalid_prefix {
            self.abort_invalid_prefix = true;
        }
    }

    fn process_line_bytes(&mut self, raw: &[u8], on_event: &mut impl FnMut(M3uEvent<'_>)) {
        self.line_no += 1;
        let line_no = self.line_no;
        let raw_str: &str = match std::str::from_utf8(raw) {
            Ok(s) => s,
            Err(_) => {
                if !self.saw_encoding_warning {
                    self.saw_encoding_warning = true;
                    on_event(M3uEvent::Warning(Warning::Encoding));
                }
                decode_cp1252_into(raw, &mut self.scratch);
                &self.scratch
            }
        };
        let line = raw_str.trim();
        if line.is_empty() {
            return;
        }
        let upper_prefix = |p: &str| {
            line.len() >= p.len()
                && line.is_char_boundary(p.len())
                && line[..p.len()].eq_ignore_ascii_case(p)
        };
        if !self.seen_first {
            self.seen_first = true;
            if upper_prefix("#EXTM3U") {
                let rest: Vec<char> = line["#EXTM3U".len()..].chars().collect();
                let header = parse_attrs(&rest, 0).0;
                on_event(M3uEvent::Header(&header));
                return;
            }
            on_event(M3uEvent::Warning(Warning::MissingHeader));
        }
        if upper_prefix("#EXTINF:") {
            if let Some(p) = self.pending.take() {
                on_event(M3uEvent::Warning(Warning::OrphanExtinf(p.line)));
            }
            self.pending = Some(parse_extinf(&line["#EXTINF:".len()..], line_no));
        } else if upper_prefix("#EXTGRP:") {
            if let Some(p) = self.pending.as_mut() {
                let g = line["#EXTGRP:".len()..].trim();
                if !g.is_empty() {
                    p.ext_group = Some(g.to_string());
                }
            }
        } else if upper_prefix("#EXTVLCOPT:") {
            if let Some(p) = self.pending.as_mut() {
                if let Some((k, v)) = line["#EXTVLCOPT:".len()..].split_once('=') {
                    let v = v.trim().trim_matches('"').to_string();
                    match k.trim().to_ascii_lowercase().as_str() {
                        "http-user-agent" => p.options.user_agent = Some(v),
                        "http-referrer" | "http-referer" => p.options.referrer = Some(v),
                        _ => {}
                    }
                }
            }
        } else if upper_prefix("#KODIPROP:") {
            if let Some(p) = self.pending.as_mut() {
                p.props.push(line["#KODIPROP:".len()..].trim().to_string());
            }
        } else if line.starts_with('#') {
            // comentário ou diretiva desconhecida: ignora
        } else {
            let url = resolve_url(line, self.base);
            match self.pending.take() {
                Some(p) => {
                    let group = p
                        .attrs
                        .get("group-title")
                        .filter(|g| !g.is_empty())
                        .cloned()
                        .or(p.ext_group);
                    let nested = ["content-type", "type"]
                        .iter()
                        .any(|k| p.attrs.get(*k).is_some_and(|v| v.eq_ignore_ascii_case("playlist")));
                    if nested {
                        on_event(M3uEvent::Nested(url));
                        return;
                    }
                    on_event(M3uEvent::Entry(M3uEntry {
                        attrs: p.attrs,
                        duration: p.duration,
                        title: p.title,
                        url,
                        group,
                        options: p.options,
                        props: p.props,
                        line: p.line,
                    }));
                }
                None => {
                    on_event(M3uEvent::Entry(M3uEntry {
                        attrs: BTreeMap::new(),
                        duration: -1.0,
                        title: url.clone(),
                        url,
                        group: None,
                        options: StreamOptions::default(),
                        props: Vec::new(),
                        line: line_no,
                    }));
                }
            }
        }
    }

    fn feed(&mut self, mut chunk: &[u8], on_event: &mut impl FnMut(M3uEvent<'_>)) {
        if self.abort_invalid_prefix {
            return;
        }
        if !self.stripped_bom {
            self.stripped_bom = true;
            if let Some(rest) = chunk.strip_prefix(&[0xEF, 0xBB, 0xBF][..]) {
                chunk = rest;
            }
        }
        let mut pos = 0usize;
        if self.pending_cr {
            self.pending_cr = false;
            if chunk.first() == Some(&b'\n') {
                pos = 1;
            }
        }
        while pos < chunk.len() {
            let rest = &chunk[pos..];
            if let Some(rel) = rest.iter().position(|&b| b == b'\n' || b == b'\r') {
                let end = pos + rel;
                if self.dropping_line {
                    self.dropping_line = false;
                    self.line_buf.clear();
                } else if self.line_buf.len() + rel > MAX_LINE_BYTES {
                    self.reject_oversized_line(false, on_event);
                    if self.abort_invalid_prefix {
                        return;
                    }
                } else if self.line_buf.is_empty() {
                    self.process_line_bytes(&chunk[pos..end], on_event);
                } else {
                    self.line_buf.extend_from_slice(&chunk[pos..end]);
                    self.record_buf_cap();
                    let owned = std::mem::take(&mut self.line_buf);
                    self.process_line_bytes(&owned, on_event);
                    self.line_buf = owned;
                    self.line_buf.clear();
                }
                if chunk[end] == b'\r' {
                    if end + 1 < chunk.len() {
                        if chunk[end + 1] == b'\n' {
                            pos = end + 2;
                        } else {
                            pos = end + 1;
                        }
                    } else {
                        self.pending_cr = true;
                        pos = end + 1;
                    }
                } else {
                    pos = end + 1;
                }
            } else {
                if !self.dropping_line {
                    if self.line_buf.len() + rest.len() > MAX_LINE_BYTES {
                        self.reject_oversized_line(true, on_event);
                    } else {
                        self.line_buf.extend_from_slice(rest);
                        self.record_buf_cap();
                    }
                }
                break;
            }
        }
    }

    fn finish(&mut self, on_event: &mut impl FnMut(M3uEvent<'_>)) {
        if self.dropping_line {
            self.dropping_line = false;
            self.line_buf.clear();
        } else if !self.line_buf.is_empty() {
            let owned = std::mem::take(&mut self.line_buf);
            self.process_line_bytes(&owned, on_event);
        }
        if let Some(p) = self.pending.take() {
            self.trailing_orphan = true;
            on_event(M3uEvent::Warning(Warning::OrphanExtinf(p.line)));
        }
    }
}

fn stream_reader<R: std::io::Read>(
    mut reader: R,
    base: Option<&Url>,
    detect_hls: bool,
    mut on_event: impl FnMut(M3uEvent<'_>),
) -> std::io::Result<StreamSummary> {
    const SNIFF_LIMIT: usize = 64 * 1024;
    const HLS_CAP: usize = 256 * 1024;
    let mut buf = [0u8; 64 * 1024];
    let mut sniff = Vec::new();
    let mut eof = false;

    while sniff.len() < SNIFF_LIMIT {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            eof = true;
            break;
        }
        sniff.extend_from_slice(&buf[..n]);
    }
    let invalid_prefix = invalid_payload_prefix(&sniff);

    if detect_hls && crate::hls::detect(&sniff).is_some() {
        while !eof && sniff.len() < HLS_CAP {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                eof = true;
                break;
            }
            sniff.extend_from_slice(&buf[..n]);
        }
        // Drena o restante (se houver) para que LimitReader/CountingReader valide o corpo inteiro.
        if !eof {
            while reader.read(&mut buf)? > 0 {}
        }
        if let Some(hls) = crate::hls::parse(&sniff, base) {
            on_event(M3uEvent::Header(&hls.header_attrs));
            for w in hls.warnings {
                on_event(M3uEvent::Warning(w));
            }
            for e in hls.entries {
                on_event(M3uEvent::Entry(e));
            }
            for u in hls.nested {
                on_event(M3uEvent::Nested(u));
            }
            return Ok(StreamSummary {
                trailing_orphan: hls.trailing_orphan,
                invalid_prefix,
            });
        }
    }

    let mut state = M3uStreamState::new(base, invalid_prefix);
    state.feed(&sniff, &mut on_event);
    drop(sniff);
    if state.abort_invalid_prefix {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "lista inválida: conteúdo HTML ou JSON com linha acima do limite (256 KiB)",
        ));
    }

    if !eof {
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            state.feed(&buf[..n], &mut on_event);
            if state.abort_invalid_prefix {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "lista inválida: conteúdo HTML ou JSON com linha acima do limite (256 KiB)",
                ));
            }
        }
    }
    state.finish(&mut on_event);
    Ok(StreamSummary {
        trailing_orphan: state.trailing_orphan,
        invalid_prefix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origem_do_guia_derivado_so_com_um_painel_casando() {
        use crate::model::SourceKind;
        let guia = panel_key("http://Painel.invalid:8080/xmltv.php?username=ana&password=x").unwrap();
        let xtream = source_panel_key(SourceKind::Xtream, "http://painel.invalid:8080", Some("ana"));
        let m3u = source_panel_key(SourceKind::M3uUrl, "http://painel.invalid:8080/get.php?username=ana&password=y&type=m3u", None);
        let outro = source_panel_key(SourceKind::Xtream, "http://painel.invalid:8080", Some("bia"));
        assert_eq!(xtream.as_deref(), Some(guia.as_str()));
        assert_eq!(m3u, xtream);
        assert_ne!(outro, xtream);
        let fontes = vec![("a".to_string(), outro.clone()), ("b".to_string(), xtream.clone())];
        assert_eq!(infer_epg_origin(&guia, &fontes).as_deref(), Some("b"));
        // duas listas do mesmo painel: ambíguo, sem origem
        let duas = vec![("b".to_string(), xtream), ("c".to_string(), m3u)];
        assert_eq!(infer_epg_origin(&guia, &duas), None);
        assert_eq!(infer_epg_origin(&guia, &[("a".to_string(), outro)]), None);
    }

    #[test]
    fn t_a1_virgula_em_aspas_nao_separa_titulo() {
        let p = parse(
            b"#EXTM3U\n#EXTINF:-1 tvg-name=\"A, B\" group-title=\"X\",Titulo, com virgula\nhttp://exemplo.invalid/a\n",
            None,
        );
        assert_eq!(p.entries[0].title, "Titulo, com virgula");
        assert_eq!(p.entries[0].attrs["tvg-name"], "A, B");
    }
}

#[cfg(test)]
mod chunked_tests {
    use super::*;

    #[test]
    fn t_parse_channels_em_blocos_equivale_ao_parse_inteiro() {
        let mut txt =
            String::from("#EXTM3U catchup=\"append\" x-tvg-url=\"http://epg.invalid/g.xml\"\n");
        for i in 0..300 {
            txt.push_str(&format!(
                "#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"G{}\",Canal {i}\n#EXTVLCOPT:http-referrer=http://r.invalid/\nhttp://s.invalid/live/u/p/{i}.ts\n",
                i % 5
            ));
        }
        let whole = parse(txt.as_bytes(), None);
        for chunk in [1, 100, 777, 5000, 1 << 20] {
            let got = parse_channels_with(txt.as_bytes(), None, "src", chunk);
            assert_eq!(got.channels, whole.channels("src"), "chunk {chunk}");
            assert_eq!(got.epg_urls, whole.epg_urls());
            assert_eq!(got.warnings, whole.warnings.len());
        }
        assert!(parse_channels(b"", None, "s").channels.is_empty());
    }
}

#[cfg(test)]
mod ss_iptv_tests {
    use super::*;

    /// SS IPTV não tem formato próprio além de M3U estendido (docs públicas, "About M3U"):
    /// `#EXTBG`, `#EXTSIZE`, `#EXTCTRL` e atributos de tile são só de interface e são ignorados;
    /// `tvg-*`, `audio-track` e `aspect-ratio` seguem como atributos; `content-type="playlist"`
    /// é atalho para outra lista e não vira canal.
    #[test]
    fn extensoes_do_ss_iptv_sao_tratadas() {
        let txt = "#EXTM3U description=\"Minha lista\" size=\"medium\" background=\"#223344\"
#EXTBG: http://img.invalid/fundo.png
#EXTSIZE: big
#EXTCTRL: http://c.invalid/trocar
#EXTINF:-1 tvg-name=\"aurora\" tvg-logo=\"http://i.invalid/g.png\" tvg-shift=\"+1\" audio-track=\"por,eng\" aspect-ratio=\"16:9\" description=\"Notícias\" content-type=\"stream\",Aurora
http://s.invalid/aurora.ts
#EXTINF:0 content-type=\"playlist\" tvg-logo=\"http://i.invalid/p.png\",Outra lista
http://l.invalid/outra.m3u
#EXTINF:-1,Faixa
http://s.invalid/faixa.ts
";
        let pl = parse(txt.as_bytes(), None);
        assert_eq!(pl.entries.len(), 2, "o atalho de lista não é canal");
        assert_eq!(pl.nested, vec!["http://l.invalid/outra.m3u".to_string()]);
        assert_eq!(pl.header_attrs.get("size").map(String::as_str), Some("medium"));
        let ch = pl.channels("s");
        assert_eq!(ch[0].name, "Aurora");
        assert_eq!(ch[0].logo.as_deref(), Some("http://i.invalid/g.png"));
        assert_eq!(ch[0].tvg_shift, Some(1.0));
        assert_eq!(ch[1].name, "Faixa");
        assert!(pl.warnings.is_empty());
        // o caminho em blocos dá o mesmo resultado
        assert_eq!(parse_channels(txt.as_bytes(), None, "s").channels.len(), 2);
    }
}

#[cfg(test)]
mod hls_nao_confunde_tests {
    use super::*;

    fn canais(n: usize, tag_em: Option<(usize, &str)>) -> String {
        let mut t = String::from("#EXTM3U\n");
        for i in 0..n {
            if let Some((at, tag)) = tag_em {
                if at == i {
                    t.push_str(tag);
                    t.push('\n');
                }
            }
            t.push_str(&format!(
                "#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"G\",Canal {i}\nhttp://s.invalid/live/{i}.ts\n"
            ));
        }
        t
    }

    /// Etiqueta HLS perdida no 1º bloco, no 2º ou no meio nunca vira "um canal só".
    #[test]
    fn etiqueta_hls_perdida_em_lista_de_canais_mantem_todos_os_canais() {
        let base = Url::parse("http://l.invalid/lista.m3u").unwrap();
        for tag in ["#EXT-X-TARGETDURATION:10", "#EXT-X-MEDIA-SEQUENCE:0", "#EXT-X-STREAM-INF:BANDWIDTH=1"] {
            for at in [1usize, 40, 150, 290] {
                let txt = canais(300, Some((at, tag)));
                assert_eq!(parse(txt.as_bytes(), Some(&base)).entries.len(), 300, "inteiro {tag} em {at}");
                for chunk in [64, 700, 4000, 1 << 20] {
                    let got = parse_channels_with(txt.as_bytes(), Some(&base), "s", chunk);
                    assert_eq!(got.channels.len(), 300, "{tag} em {at}, bloco {chunk}");
                }
                assert_eq!(parse_catalog(txt.as_bytes(), Some(&base), "s").catalog.channels.len(), 300);
            }
        }
    }
}

#[cfg(test)]
mod linha_gigante_tests {
    use super::*;

    struct GeneratedRepeatReader {
        prefix: Vec<u8>,
        suffix: Vec<u8>,
        repeat_byte: u8,
        repeat_remaining: usize,
        prefix_pos: usize,
        suffix_pos: usize,
        bytes_read: usize,
    }

    impl GeneratedRepeatReader {
        fn new(prefix: &[u8], repeat_byte: u8, repeat_len: usize, suffix: &[u8]) -> Self {
            Self {
                prefix: prefix.to_vec(),
                suffix: suffix.to_vec(),
                repeat_byte,
                repeat_remaining: repeat_len,
                prefix_pos: 0,
                suffix_pos: 0,
                bytes_read: 0,
            }
        }
    }

    impl std::io::Read for GeneratedRepeatReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let mut written = 0usize;
            if self.prefix_pos < self.prefix.len() {
                let n = (buf.len() - written).min(self.prefix.len() - self.prefix_pos);
                buf[written..written + n]
                    .copy_from_slice(&self.prefix[self.prefix_pos..self.prefix_pos + n]);
                self.prefix_pos += n;
                written += n;
            }
            if written < buf.len() && self.repeat_remaining > 0 {
                let n = (buf.len() - written).min(self.repeat_remaining);
                buf[written..written + n].fill(self.repeat_byte);
                self.repeat_remaining -= n;
                written += n;
            }
            if written < buf.len() && self.repeat_remaining == 0 && self.suffix_pos < self.suffix.len() {
                let n = (buf.len() - written).min(self.suffix.len() - self.suffix_pos);
                buf[written..written + n]
                    .copy_from_slice(&self.suffix[self.suffix_pos..self.suffix_pos + n]);
                self.suffix_pos += n;
                written += n;
            }
            self.bytes_read += written;
            Ok(written)
        }
    }

    #[test]
    fn linha_de_10_mib_sem_quebra_limita_buffer_descarta_e_emite_aviso() {
        let ten_mib = 10 * 1024 * 1024;
        // 10 MiB seguidos por quebra e uma entrada válida: descarta linha 2, avisa e recupera linha 3.
        let mut state = M3uStreamState::new(None, false);
        let mut warnings = Vec::new();
        let mut entries = Vec::new();
        state.feed(b"#EXTM3U\n", &mut |ev| match ev {
            M3uEvent::Warning(w) => warnings.push(w),
            M3uEvent::Entry(e) => entries.push(e),
            _ => {}
        });
        let block = vec![b'a'; 64 * 1024];
        let mut sent = 0usize;
        while sent < ten_mib {
            let n = (ten_mib - sent).min(block.len());
            state.feed(&block[..n], &mut |ev| match ev {
                M3uEvent::Warning(w) => warnings.push(w),
                M3uEvent::Entry(e) => entries.push(e),
                _ => {}
            });
            sent += n;
        }
        state.feed(
            b"\n#EXTINF:-1,Canal Ok\nhttp://exemplo.invalid/ok.ts\n",
            &mut |ev| match ev {
                M3uEvent::Warning(w) => warnings.push(w),
                M3uEvent::Entry(e) => entries.push(e),
                _ => {}
            },
        );
        state.finish(&mut |ev| match ev {
            M3uEvent::Warning(w) => warnings.push(w),
            M3uEvent::Entry(e) => entries.push(e),
            _ => {}
        });

        assert!(
            state.peak_line_cap <= MAX_LINE_BYTES,
            "pico do buffer de linha ({}) passou de {MAX_LINE_BYTES}",
            state.peak_line_cap
        );
        assert_eq!(warnings, vec![Warning::LineTooLong(2)]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "Canal Ok");

        // 10 MiB sem nenhuma quebra de linha em stream_reader não falha nem estoura memória.
        let reader = GeneratedRepeatReader::new(b"", b'x', ten_mib, b"");
        let parsed = parse_catalog_reader(reader, None, "s").expect("lixo sem HTML/JSON segue com aviso");
        assert!(!parsed.invalid_prefix);
        assert_eq!(parsed.warnings, 1);
    }

    #[test]
    fn html_e_json_de_10_mib_sem_quebra_param_cedo_com_erro() {
        let ten_mib = 10 * 1024 * 1024;
        for prefix in [&b"<html><body>erro "[..], &b"  {\"error\":\"big "[..]] {
            let mut reader = GeneratedRepeatReader::new(prefix, b'a', ten_mib, b"");
            let err = stream_reader(&mut reader, None, true, |_| {})
                .err()
                .expect("HTML/JSON gigante sem quebra deve parar cedo com erro");
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
            assert!(
                reader.bytes_read <= MAX_LINE_BYTES + 128 * 1024,
                "deveria parar logo após exceder 256 KiB; leu {} bytes",
                reader.bytes_read
            );
        }
    }
}
