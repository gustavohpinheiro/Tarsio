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
}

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

/// Tamanho dos blocos de [`parse_channels`].
const CHANNELS_CHUNK: usize = 1 << 20;

/// Analisa a lista e já converte em canais, bloco a bloco (cortes sempre antes de `#EXTINF`):
/// as entradas intermediárias de um bloco somem antes do próximo, então o pico de memória é o dos
/// canais mais um bloco, em vez de lista inteira + canais. O resultado é o mesmo de
/// `parse(..).channels(..)`.
pub fn parse_channels(bytes: &[u8], base: Option<&Url>, source_id: &str) -> ParsedChannels {
    parse_channels_with(bytes, base, source_id, CHANNELS_CHUNK)
}

fn parse_channels_with(
    bytes: &[u8],
    base: Option<&Url>,
    source_id: &str,
    chunk: usize,
) -> ParsedChannels {
    let mut out = ParsedChannels::default();
    let mut header: BTreeMap<String, String> = BTreeMap::new();
    scan_chunks(bytes, base, chunk, |pl, first, _last| {
        if first {
            header = pl.header_attrs.clone();
            out.epg_urls = pl.epg_urls();
        }
        out.warnings += pl.warnings.len();
        out.channels.reserve(pl.entries.len());
        for e in &pl.entries {
            out.channels.push(entry_to_channel(e, source_id, &header));
        }
    });
    out
}

/// Percorre a lista em blocos (cortes sempre antes de `#EXTINF`); `f` recebe o bloco já
/// analisado e se é o primeiro (o único com o cabeçalho `#EXTM3U` verdadeiro).
fn scan_chunks(
    bytes: &[u8],
    base: Option<&Url>,
    chunk: usize,
    mut f: impl FnMut(&Playlist, bool, bool),
) {
    const MARK: &[u8] = b"\n#EXTINF";
    // HLS é um canal só e não pode ser cortado em blocos (as `#EXTINF` são segmentos)
    if let Some(pl) = crate::hls::parse(bytes, base) {
        f(&pl, true, true);
        return;
    }
    let mut start = 0usize;
    let mut first = true;
    while start < bytes.len() || first {
        let target = start.saturating_add(chunk);
        let end = if target >= bytes.len() {
            bytes.len()
        } else {
            bytes[target..]
                .windows(MARK.len())
                .position(|w| w == MARK)
                .map_or(bytes.len(), |p| target + p + 1)
        };
        let part = &bytes[start..end];
        // HLS já foi decidido sobre o arquivo inteiro acima: aqui nunca mais
        let pl = if first {
            parse_plain(part, base)
        } else {
            let mut buf = Vec::with_capacity(part.len() + 8);
            buf.extend_from_slice(b"#EXTM3U\n");
            buf.extend_from_slice(part);
            parse_plain(&buf, base)
        };
        f(&pl, first, end == bytes.len());
        first = false;
        start = end;
    }
}

/// Resultado de [`parse_catalog`].
#[derive(Debug, Clone, Default)]
pub struct ParsedCatalog {
    pub catalog: crate::m3u_catalog::M3uCatalog,
    pub epg_urls: Vec<String>,
    pub warnings: usize,
    /// Entrada EXTINF incompleta indica arquivo truncado.
    pub incomplete: bool,
    pub invalid_entries: usize,
    pub valid_entries: usize,
}

/// Como [`parse_channels`], mas classifica cada entrada (ao vivo, filme, episódio) e já devolve
/// categorias, canais, filmes, séries e episódios (`m3u_catalog`). Mesmo percurso em blocos.
pub fn parse_catalog(bytes: &[u8], base: Option<&Url>, source_id: &str) -> ParsedCatalog {
    let mut out = ParsedCatalog::default();
    let mut b = crate::m3u_catalog::M3uCatalogBuilder::new(source_id);
    scan_chunks(bytes, base, CHANNELS_CHUNK, |pl, first, last| {
        if first {
            b.set_header(pl.header_attrs.clone());
            out.epg_urls = pl.epg_urls();
        }
        out.incomplete |= last && pl.trailing_orphan;
        out.invalid_entries += pl
            .warnings
            .iter()
            .filter(|w| matches!(w, Warning::OrphanExtinf(_)))
            .count();
        out.valid_entries += pl.entries.len();
        out.warnings += pl.warnings.len();
        for e in &pl.entries {
            b.push_entry(e);
        }
    });
    out.incomplete |= out.invalid_entries.saturating_mul(5)
        > out.valid_entries.saturating_add(out.invalid_entries);
    out.catalog = b.finish();
    out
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

/// Faz o parsing de uma playlist M3U. `base` (URL da playlist) resolve URLs relativas.
pub fn parse(bytes: &[u8], base: Option<&Url>) -> Playlist {
    match crate::hls::parse(bytes, base) {
        Some(hls) => hls,
        None => parse_plain(bytes, base),
    }
}

/// Como [`parse`], mas sem detectar HLS: para blocos de continuação de uma lista de canais
/// (uma etiqueta `#EXT-X-...` perdida no meio nunca pode transformar o bloco em um canal).
pub fn parse_plain(bytes: &[u8], base: Option<&Url>) -> Playlist {
    let (text, fallback) = decode_text(bytes);
    let mut pl = Playlist::default();
    if fallback {
        pl.warnings.push(Warning::Encoding);
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut pending: Option<Pending> = None;
    let mut seen_first = false;

    for (idx, raw_line) in normalized.split('\n').enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let upper_prefix = |p: &str| {
            line.len() >= p.len()
                && line.is_char_boundary(p.len())
                && line[..p.len()].eq_ignore_ascii_case(p)
        };
        if !seen_first {
            seen_first = true;
            if upper_prefix("#EXTM3U") {
                let rest: Vec<char> = line["#EXTM3U".len()..].chars().collect();
                pl.header_attrs = parse_attrs(&rest, 0).0;
                continue;
            }
            pl.warnings.push(Warning::MissingHeader);
        }
        if upper_prefix("#EXTINF:") {
            if let Some(p) = pending.take() {
                pl.warnings.push(Warning::OrphanExtinf(p.line));
            }
            pending = Some(parse_extinf(&line["#EXTINF:".len()..], line_no));
        } else if upper_prefix("#EXTGRP:") {
            if let Some(p) = pending.as_mut() {
                let g = line["#EXTGRP:".len()..].trim();
                if !g.is_empty() {
                    p.ext_group = Some(g.to_string());
                }
            }
        } else if upper_prefix("#EXTVLCOPT:") {
            if let Some(p) = pending.as_mut() {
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
            if let Some(p) = pending.as_mut() {
                p.props.push(line["#KODIPROP:".len()..].trim().to_string());
            }
        } else if line.starts_with('#') {
            // comentário ou diretiva desconhecida: ignora
        } else {
            let url = resolve_url(line, base);
            match pending.take() {
                Some(p) => {
                    let group = p
                        .attrs
                        .get("group-title")
                        .filter(|g| !g.is_empty())
                        .cloned()
                        .or(p.ext_group);
                    // SS IPTV: `content-type="playlist"` (ou `type="playlist"`) aponta para outra
                    // lista, não para um stream tocável
                    let nested = ["content-type", "type"]
                        .iter()
                        .any(|k| p.attrs.get(*k).is_some_and(|v| v.eq_ignore_ascii_case("playlist")));
                    if nested {
                        pl.nested.push(url);
                        continue;
                    }
                    pl.entries.push(M3uEntry {
                        attrs: p.attrs,
                        duration: p.duration,
                        title: p.title,
                        url,
                        group,
                        options: p.options,
                        props: p.props,
                        line: p.line,
                    });
                }
                None => {
                    // URL solta (M3U simples, sem #EXTINF)
                    pl.entries.push(M3uEntry {
                        attrs: BTreeMap::new(),
                        duration: -1.0,
                        title: url.clone(),
                        url,
                        group: None,
                        options: StreamOptions::default(),
                        props: Vec::new(),
                        line: line_no,
                    });
                }
            }
        }
    }
    if let Some(p) = pending.take() {
        pl.trailing_orphan = true;
        pl.warnings.push(Warning::OrphanExtinf(p.line));
    }
    pl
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
#EXTINF:-1 tvg-name=\"Canal Exemplo\" tvg-logo=\"http://i.invalid/g.png\" tvg-shift=\"+1\" audio-track=\"por,eng\" aspect-ratio=\"16:9\" description=\"Notícias\" content-type=\"stream\",Canal Exemplo
http://s.invalid/Canal Exemplo.ts
#EXTINF:0 content-type=\"playlist\" tvg-logo=\"http://i.invalid/p.png\",Outra lista
http://l.invalid/outra.m3u
#EXTINF:-1,Band
http://s.invalid/band.ts
";
        let pl = parse(txt.as_bytes(), None);
        assert_eq!(pl.entries.len(), 2, "o atalho de lista não é canal");
        assert_eq!(pl.nested, vec!["http://l.invalid/outra.m3u".to_string()]);
        assert_eq!(pl.header_attrs.get("size").map(String::as_str), Some("medium"));
        let ch = pl.channels("s");
        assert_eq!(ch[0].name, "Canal Exemplo");
        assert_eq!(ch[0].logo.as_deref(), Some("http://i.invalid/g.png"));
        assert_eq!(ch[0].tvg_shift, Some(1.0));
        assert_eq!(ch[1].name, "Band");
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
