// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Lista HLS: uma URL `.m3u8` que é playlist mestre (variantes) ou de mídia (segmentos) de UM
//! stream vira um único canal. Detecta pelo conteúdo, nunca pela extensão, para não confundir
//! com M3U de canais (`#EXTINF` seguido de URL de canal).
//!
//! Função pura (sem rede): quem chama já baixou os bytes. A URL da lista (`base`) é a URL do
//! canal, então sem `base` (arquivo enviado) não há o que tocar e a lista sai vazia.

use std::collections::BTreeMap;

use url::Url;

use crate::m3u::{decode_text, M3uEntry, Playlist};
use crate::model::StreamOptions;

/// Quanto do começo do arquivo basta para decidir (as etiquetas de cabeçalho vêm antes).
const SNIFF: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HlsKind {
    /// Lista mestre: `#EXT-X-STREAM-INF` (variantes de qualidade).
    Master,
    /// Lista de mídia: `#EXT-X-TARGETDURATION` (segmentos de um stream).
    Media,
}

/// Começa com `prefix`, sem diferenciar maiúsculas e sem alocar.
fn starts_ci(line: &str, prefix: &str) -> bool {
    line.len() >= prefix.len() && line.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// Contém `needle` (ASCII), sem diferenciar maiúsculas e sem alocar.
fn contains_ci(line: &str, needle: &str) -> bool {
    line.as_bytes().windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// `#EXTINF` típico de lista de canais: duração ≤ 0 (ao vivo) ou atributos `tvg-`/`group-title=`.
/// Segmento HLS tem duração positiva e nenhum atributo.
fn channel_style_extinf(line: &str) -> bool {
    let rest = &line["#EXTINF:".len()..];
    let token = rest.split([',', ' ', '\t']).next().unwrap_or("");
    if token.trim().is_empty() {
        return false; // linha cortada no fim do trecho lido: nada a concluir
    }
    let live = token.trim().parse::<f64>().map_or(true, |d| d <= 0.0);
    live || contains_ci(rest, "tvg-") || contains_ci(rest, "group-title=")
}

/// Decide pelo conteúdo se os bytes são uma playlist HLS. Uma lista de canais (`#EXTINF` de
/// canal) nunca é HLS, mesmo com uma etiqueta `#EXT-X-...` solta no meio.
pub fn detect(bytes: &[u8]) -> Option<HlsKind> {
    let head = &bytes[..bytes.len().min(SNIFF)];
    let text = String::from_utf8_lossy(head);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next()?.trim_start_matches('\u{feff}');
    if !starts_ci(first, "#EXTM3U") {
        return None;
    }
    let mut master = false;
    let mut media = false;
    for line in lines {
        if starts_ci(line, "#EXTINF:") {
            if channel_style_extinf(line) {
                return None;
            }
        } else if starts_ci(line, "#EXT-X-STREAM-INF") || starts_ci(line, "#EXT-X-I-FRAME-STREAM-INF") {
            master = true;
        } else if starts_ci(line, "#EXT-X-TARGETDURATION") || starts_ci(line, "#EXT-X-MEDIA-SEQUENCE") {
            media = true;
        }
    }
    if master {
        return Some(HlsKind::Master);
    }
    media.then_some(HlsKind::Media)
}

fn attr_value(line: &str, key: &str) -> Option<String> {
    let up = line.to_ascii_uppercase();
    let pat = format!("{}=", key.to_ascii_uppercase());
    let mut from = 0;
    while let Some(pos) = up[from..].find(&pat) {
        let at = from + pos;
        let boundary = at == 0 || matches!(up.as_bytes()[at - 1], b',' | b':' | b' ');
        if boundary {
            let rest = &line[at + pat.len()..];
            return if let Some(q) = rest.strip_prefix('"') {
                q.split('"').next().map(str::to_string)
            } else {
                Some(rest.split(',').next().unwrap_or("").trim().to_string())
            }
            .filter(|v| !v.is_empty());
        }
        from = at + pat.len();
    }
    None
}

fn title_from_tags(text: &str) -> Option<String> {
    for raw in text.lines().take(2000) {
        let line = raw.trim();
        let up = line.to_ascii_uppercase();
        if up.starts_with("#PLAYLIST:") {
            let t = line["#PLAYLIST:".len()..].trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
        if up.starts_with("#EXT-X-SESSION-DATA:") {
            let id = attr_value(line, "DATA-ID").unwrap_or_default().to_ascii_lowercase();
            if id.ends_with("title") || id.ends_with("name") {
                if let Some(v) = attr_value(line, "VALUE") {
                    return Some(v);
                }
            }
        }
        if up.starts_with("#EXT-X-STREAM-INF") {
            if let Some(n) = attr_value(line, "NAME") {
                return Some(n);
            }
        }
    }
    None
}

/// Nome legível derivado da URL: último trecho do caminho sem extensão; nomes genéricos
/// (`index`, `playlist`...) cedem ao trecho anterior; sem caminho útil, o host.
pub fn name_from_url(url: &Url) -> String {
    const GENERIC: [&str; 9] = [
        "index", "playlist", "master", "main", "stream", "chunklist", "manifest", "live", "hls",
    ];
    let clean = |s: &str| -> String {
        let decoded: String =
            url::form_urlencoded::parse(format!("v={}", s.replace('+', "%2B")).as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or_else(|| s.to_string());
        let lower = decoded.to_ascii_lowercase();
        let stem = if lower.ends_with(".m3u8") || lower.ends_with(".m3u") {
            &decoded[..decoded.rfind('.').unwrap_or(decoded.len())]
        } else {
            decoded.as_str()
        };
        stem.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let segs: Vec<String> = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).map(clean).filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    for seg in segs.iter().rev() {
        if !GENERIC.contains(&seg.to_ascii_lowercase().as_str()) {
            return seg.clone();
        }
    }
    url.host_str().unwrap_or("HLS").to_string()
}

/// Interpreta a lista como HLS (um único canal). `None` se não for HLS.
pub fn parse(bytes: &[u8], base: Option<&Url>) -> Option<Playlist> {
    detect(bytes)?;
    let mut pl = Playlist::default();
    let Some(base) = base else { return Some(pl) };
    let (text, _) = decode_text(bytes);
    let title = title_from_tags(&text).unwrap_or_else(|| name_from_url(base));
    pl.entries.push(M3uEntry {
        attrs: BTreeMap::new(),
        duration: -1.0,
        title,
        url: base.to_string(),
        group: None,
        options: StreamOptions::default(),
        props: Vec::new(),
        line: 1,
    });
    Some(pl)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    const MESTRA: &str = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2000000\nhigh/index.m3u8\n";
    const MIDIA: &str = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:10.0,\nseg0.ts\n#EXTINF:10.0,\nseg1.ts\n#EXT-X-ENDLIST\n";

    #[test]
    fn detecta_mestre_e_midia_pelo_conteudo() {
        assert_eq!(detect(MESTRA.as_bytes()), Some(HlsKind::Master));
        assert_eq!(detect(MIDIA.as_bytes()), Some(HlsKind::Media));
        assert_eq!(detect(b"\xEF\xBB\xBF#EXTM3U\r\n#EXT-X-TARGETDURATION:6\r\n"), Some(HlsKind::Media));
    }

    #[test]
    fn m3u_de_canais_nao_e_hls() {
        let canais = "#EXTM3U\n#EXTINF:-1 tvg-id=\"a\",Canal A\nhttp://s.invalid/a.m3u8\n#EXTINF:-1,Canal B\nhttp://s.invalid/b.m3u8\n";
        assert_eq!(detect(canais.as_bytes()), None);
        assert!(parse(canais.as_bytes(), Some(&u("http://x.invalid/l.m3u"))).is_none());
        assert_eq!(detect(b"http://s.invalid/a.m3u8\n"), None);
        assert_eq!(detect(b""), None);
    }

    #[test]
    fn mestre_e_midia_viram_um_canal_com_a_url_da_lista() {
        for txt in [MESTRA, MIDIA] {
            let base = u("http://cdn.invalid/canais/Aurora_News/index.m3u8");
            let pl = parse(txt.as_bytes(), Some(&base)).unwrap();
            assert_eq!(pl.entries.len(), 1, "um canal só, sem os segmentos");
            assert_eq!(pl.entries[0].url, base.as_str());
            assert_eq!(pl.entries[0].title, "Aurora News");
            assert_eq!(pl.channels("s").len(), 1);
        }
    }

    #[test]
    fn nome_vem_das_etiquetas_quando_existem() {
        let t = "#EXTM3U\n#PLAYLIST:Meu Canal\n#EXT-X-TARGETDURATION:4\n";
        let pl = parse(t.as_bytes(), Some(&u("http://c.invalid/a.m3u8"))).unwrap();
        assert_eq!(pl.entries[0].title, "Meu Canal");
        let t = "#EXTM3U\n#EXT-X-SESSION-DATA:DATA-ID=\"com.exemplo.title\",VALUE=\"Arena HD\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n";
        let pl = parse(t.as_bytes(), Some(&u("http://c.invalid/a.m3u8"))).unwrap();
        assert_eq!(pl.entries[0].title, "Arena HD");
        let t = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,NAME=\"720p\"\nv.m3u8\n";
        assert_eq!(parse(t.as_bytes(), Some(&u("http://c.invalid/a.m3u8"))).unwrap().entries[0].title, "720p");
    }

    #[test]
    fn nome_da_url_pula_nomes_genericos_e_cai_no_host() {
        assert_eq!(name_from_url(&u("http://c.invalid/live/Canal%20Um/master.m3u8")), "Canal Um");
        assert_eq!(name_from_url(&u("http://c.invalid/index.m3u8")), "c.invalid");
        assert_eq!(name_from_url(&u("http://c.invalid/tv_serra-hd.m3u8?token=x")), "tv serra hd");
    }

    #[test]
    fn sem_url_da_lista_nao_ha_canal() {
        let pl = parse(MESTRA.as_bytes(), None).unwrap();
        assert!(pl.entries.is_empty());
    }

    #[test]
    fn parse_do_m3u_e_o_catalogo_usam_o_hls() {
        let base = u("http://cdn.invalid/ao-vivo/Canal_X.m3u8");
        let pl = crate::m3u::parse(MIDIA.as_bytes(), Some(&base));
        assert_eq!(pl.entries.len(), 1);
        let got = crate::m3u::parse_channels(MIDIA.as_bytes(), Some(&base), "s");
        assert_eq!(got.channels.len(), 1);
        assert_eq!(got.channels[0].name, "Canal X");
        let cat = crate::m3u::parse_catalog(MESTRA.as_bytes(), Some(&base), "s");
        assert_eq!(cat.catalog.channels.len(), 1);
        assert!(!cat.incomplete);
    }
}
