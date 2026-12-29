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

/// O endereço pede uma playlist HLS (`.m3u8` no caminho ou o formato pedido na consulta)? Só nesses
/// vale baixar antes de reproduzir: um fluxo contínuo (`.ts`) nunca termina de baixar.
pub fn looks_like_hls(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else { return false };
    let asked = url.query_pairs().any(|(key, value)| {
        ["output", "type", "extension", "format"].iter().any(|k| key.eq_ignore_ascii_case(k))
            && value.eq_ignore_ascii_case("m3u8")
    });
    asked || url.path().to_ascii_lowercase().ends_with(".m3u8")
}

/// Codecs (prefixo do `CODECS`) que o player decodifica em software ou hardware.
const CODECS: [&str; 16] = [
    "avc1", "avc3", "hvc1", "hev1", "av01", "vp09", "vp8", "mp4a", "ac-3", "ec-3", "opus", "flac", "mp3", "vorbis",
    "wvtt", "stpp",
];
const VIDEO_CODECS: [&str; 7] = ["avc1", "avc3", "hvc1", "hev1", "av01", "vp09", "vp8"];

struct Variant {
    bandwidth: u64,
    height: Option<u32>,
    has_video: bool,
    supported: bool,
    audio_group: Option<String>,
    uri: String,
}

/// Resultado da inspeção de uma playlist HLS já baixada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsTarget {
    /// A playable variant was selected by excluding separate subtitle renditions.
    pub subtitles_dropped: bool,
    /// Variant URL from the master, before any redirects when opening the variant.
    pub selected_variant: Option<String>,
    /// Endereço final após redirecionamentos (mídia) ou variante escolhida (mestre).
    pub url: String,
    /// `true` quando o corpo analisado é uma playlist mestre.
    pub master: bool,
    /// Endereços resolvidos de segmentos, chaves e mapas de inicialização da playlist.
    pub segments: Vec<String>,
    /// `true` quando todos os endereços referenciados ficam no mesmo esquema, host e porta do
    /// endereço final (requisito para reutilizar uma única conexão com `libcurl` no ao vivo).
    pub same_origin: bool,
}

/// Resultado da inspeção de rede no runtime: inclui o status HTTP visto pelo núcleo caso a
/// playlist ou a variante responda erro sem que o player emita código próprio (ex.: `401` no FFmpeg).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HlsProbe {
    pub target: Option<HlsTarget>,
    pub status: Option<u16>,
}

/// Se `a` e `b` têm o mesmo esquema, host e porta (incluindo porta padrão de http/https).
pub fn same_origin(a: &str, b: &str) -> bool {
    let (Ok(a), Ok(b)) = (Url::parse(a), Url::parse(b)) else { return false };
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str().zip(b.host_str()).is_some_and(|(ha, hb)| ha.eq_ignore_ascii_case(hb))
        && a.port_or_known_default() == b.port_or_known_default()
}

fn collect_refs(text: &str, base: &Url, master: bool) -> (Vec<String>, bool) {
    let mut refs = Vec::new();
    let mut same = matches!(base.scheme(), "http" | "https");
    let mut expect_variant = false;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if starts_ci(line, "#EXT-X-DEFINE") || line.contains("{$") {
            same = false;
            continue;
        }
        if line.starts_with('#') {
            expect_variant = master && starts_ci(line, "#EXT-X-STREAM-INF:");
            let tag_uri = if starts_ci(line, "#EXT-X-KEY:") {
                if attr_value(line, "METHOD").is_some_and(|m| m.eq_ignore_ascii_case("NONE")) {
                    None
                } else {
                    attr_value(line, "URI")
                }
            } else if starts_ci(line, "#EXT-X-MAP:")
                || starts_ci(line, "#EXT-X-SESSION-KEY:")
                || starts_ci(line, "#EXT-X-PART:")
                || starts_ci(line, "#EXT-X-PRELOAD-HINT:")
                || (master && (starts_ci(line, "#EXT-X-MEDIA:") || starts_ci(line, "#EXT-X-I-FRAME-STREAM-INF:")))
            {
                attr_value(line, "URI")
            } else {
                None
            };
            if let Some(raw) = tag_uri {
                match base.join(&raw).ok().filter(|u| matches!(u.scheme(), "http" | "https")) {
                    Some(u) => {
                        same &= same_origin(u.as_str(), base.as_str());
                        refs.push(u.into());
                    }
                    None => same = false,
                }
            }
        } else if !master || expect_variant {
            expect_variant = false;
            match base.join(line).ok().filter(|u| matches!(u.scheme(), "http" | "https")) {
                Some(u) => {
                    same &= same_origin(u.as_str(), base.as_str());
                    refs.push(u.into());
                }
                None => same = false,
            }
        }
    }
    (refs, same)
}

/// Analisa uma playlist HLS já baixada (com endereço final `final_url` pós-redirecionamentos),
/// devolvendo a variante ou o endereço final, os endereços dos segmentos e se todos compartilham
/// esquema, host e porta com o endereço final.
pub fn inspect_target(bytes: &[u8], final_url: &str, max_height: u32) -> Option<HlsTarget> {
    inspect_playback_target(bytes, final_url, max_height, false, None)
}

/// Live playback can choose a self-contained variant without the separate subtitle renditions.
pub fn inspect_playback_target(
    bytes: &[u8],
    final_url: &str,
    max_height: u32,
    live: bool,
    failed_variant: Option<&str>,
) -> Option<HlsTarget> {
    let kind = detect(bytes)?;
    let base = Url::parse(final_url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let (text, _) = decode_text(bytes);
    match kind {
        HlsKind::Media => {
            let (segments, same_origin) = collect_refs(&text, &base, false);
            Some(HlsTarget {
                url: final_url.to_string(),
                master: false,
                segments,
                same_origin,
                subtitles_dropped: false,
                selected_variant: None,
            })
        }
        HlsKind::Master => {
            let mut subtitles_dropped = false;
            if let Some(variant) = select_playback_variant(
                bytes,
                final_url,
                max_height,
                live,
                failed_variant,
                &mut subtitles_dropped,
            ) {
                return Some(HlsTarget {
                    url: variant.clone(),
                    selected_variant: Some(variant),
                    master: true,
                    segments: Vec::new(),
                    same_origin: false,
                    subtitles_dropped,
                });
            }
            let (segments, _) = collect_refs(&text, &base, true);
            Some(HlsTarget {
                url: final_url.to_string(),
                master: true,
                segments,
                same_origin: false,
                subtitles_dropped: false,
                selected_variant: None,
            })
        }
    }
}

/// A variante de uma playlist mestre que vale abrir sozinha, para o player não sondar todas (cada uma
/// é uma conexão a mais com o provedor): a de maior banda com altura até `max_height` (0 = sem limite),
/// entre as de codec conhecido e com o áudio dentro dela. Sem nenhuma que caiba, a de menor altura.
///
/// `None` = na dúvida, abrir a mestre: não é mestre, há variáveis, legendas ou câmeras em faixas
/// separadas (abrir a variante as perderia), todas as variantes têm o áudio à parte, ou o endereço
/// da escolhida não é http(s). `base` é o endereço final da mestre (depois dos redirecionamentos).
pub fn select_variant(master: &[u8], base: &str, max_height: u32) -> Option<String> {
    select_playback_variant(master, base, max_height, false, None, &mut false)
}

fn select_playback_variant(
    master: &[u8],
    base: &str,
    max_height: u32,
    live: bool,
    failed_variant: Option<&str>,
    subtitles_dropped: &mut bool,
) -> Option<String> {
    if detect(master) != Some(HlsKind::Master) {
        return None;
    }
    let (text, _) = decode_text(master);
    let mut separate_audio: Vec<String> = Vec::new();
    let mut muxed_audio: Vec<String> = Vec::new();
    let mut variants: Vec<Variant> = Vec::new();
    let mut pending: Option<Variant> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if starts_ci(line, "#EXT-X-DEFINE") || line.contains("{$") {
            return None;
        }
        if starts_ci(line, "#EXT-X-MEDIA:") {
            let kind = attr_value(line, "TYPE").unwrap_or_default().to_ascii_uppercase();
            let has_uri = attr_value(line, "URI").is_some();
            match kind.as_str() {
                "SUBTITLES" if has_uri && live => *subtitles_dropped = true,
                "SUBTITLES" | "VIDEO" if has_uri => return None,
                "AUDIO" => {
                    let group = attr_value(line, "GROUP-ID").unwrap_or_default();
                    if has_uri { separate_audio.push(group) } else { muxed_audio.push(group) }
                }
                _ => {}
            }
        } else if starts_ci(line, "#EXT-X-STREAM-INF:") {
            let codecs: Vec<String> = attr_value(line, "CODECS")
                .map(|c| c.split(',').map(|x| x.trim().to_ascii_lowercase()).filter(|x| !x.is_empty()).collect())
                .unwrap_or_default();
            let starts_with_any = |codec: &String, list: &[&str]| list.iter().any(|p| codec.starts_with(p));
            let height = attr_value(line, "RESOLUTION")
                .and_then(|r| r.split(['x', 'X']).nth(1).and_then(|h| h.parse().ok()));
            pending = Some(Variant {
                bandwidth: attr_value(line, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0),
                height,
                has_video: height.is_some() || codecs.is_empty() || codecs.iter().any(|c| starts_with_any(c, &VIDEO_CODECS)),
                supported: codecs.iter().all(|c| starts_with_any(c, &CODECS)),
                audio_group: attr_value(line, "AUDIO"),
                uri: String::new(),
            });
        } else if !line.starts_with('#') {
            if let Some(mut variant) = pending.take() {
                variant.uri = line.to_string();
                variants.push(variant);
            }
        }
    }
    // só áudio não substitui vídeo
    let any_video = variants.iter().any(|v| v.has_video);
    variants.retain(|v| {
        let self_contained = v
            .audio_group
            .as_ref()
            .is_none_or(|group| !separate_audio.contains(group) || muxed_audio.contains(group));
        v.supported && self_contained && (v.has_video || !any_video)
    });
    let base = Url::parse(base).ok()?;
    if let Some(mut failed) = failed_variant.and_then(|url| Url::parse(url).ok()) {
        failed.set_query(None);
        let alternative = |variant: &Variant| {
            base.join(&variant.uri).ok().is_some_and(|mut url| {
                url.set_query(None);
                matches!(url.scheme(), "http" | "https") && url != failed
            })
        };
        // If there is no alternative, the refreshed URL can still carry a usable one-time token.
        if variants.iter().any(alternative) {
            variants.retain(alternative);
        }
    }
    let fits = |v: &&Variant| max_height == 0 || v.height.is_none_or(|h| h <= max_height);
    let chosen = variants
        .iter()
        .filter(fits)
        .max_by_key(|v| v.bandwidth)
        .or_else(|| variants.iter().min_by_key(|v| (v.height.unwrap_or(0), u64::MAX - v.bandwidth)))?;
    let url = base.join(&chosen.uri).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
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
    fn live_subtitle_filter_uses_the_master_parser() {
        let base = "https://example.test/master.m3u8";
        let subtitle =
            "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"English\",URI=\"text.m3u8\"";
        let mixed_case =
            "#ext-x-media:TyPe=\"sUbTiTlEs\",gRoUp-Id=\"s\",Name=\"English, CC\",uRi=\"text.m3u8\"";
        let audio = "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",URI=\"audio.m3u8\"";
        let camera = "#EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"v\",NAME=\"Other\",URI=\"camera.m3u8\"";
        let define = "#EXT-X-DEFINE:NAME=\"name\",VALUE=\"value\"";
        for (tags, attributes, live, drops) in [
            (subtitle.to_string(), "", true, true),
            (mixed_case.to_string(), "", true, true),
            (subtitle.to_string(), "", false, false),
            (format!("{subtitle}\n{audio}"), ",AUDIO=\"a\"", true, false),
            (format!("{subtitle}\n{camera}"), ",VIDEO=\"v\"", true, false),
            (format!("{subtitle}\n{define}"), "", true, false),
        ] {
            let master = format!("#EXTM3U\n{tags}\n#EXT-X-STREAM-INF:BANDWIDTH=1,SUBTITLES=\"s\"{attributes}\nvideo.m3u8\n");
            let target =
                inspect_playback_target(master.as_bytes(), base, 0, live, None).expect("master");
            assert_eq!(target.subtitles_dropped, drops, "{tags}");
            assert_eq!(
                target.url,
                if drops {
                    "https://example.test/video.m3u8"
                } else {
                    base
                }
            );
        }
    }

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

    const QUALIDADES: &str = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\"\nsd/p.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1280x720\n/hd/p.m3u8?t=1\n\
        #EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080\nhttps://cdn.invalid/fhd.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=9000000,RESOLUTION=1920x1080,CODECS=\"dvh1.05.06\"\ndv.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.2\"\nradio.m3u8\n";
    const BASE: &str = "http://s.invalid/live/master.m3u8";

    #[test]
    fn escolhe_a_maior_banda_que_cabe_na_tela() {
        let pick = |height| select_variant(QUALIDADES.as_bytes(), BASE, height);
        assert_eq!(pick(2160).as_deref(), Some("https://cdn.invalid/fhd.m3u8"), "o codec sem suporte fica de fora");
        assert_eq!(pick(0), pick(2160));
        assert_eq!(pick(900).as_deref(), Some("http://s.invalid/hd/p.m3u8?t=1"));
        assert_eq!(pick(720), pick(900));
        assert_eq!(pick(360).as_deref(), Some("http://s.invalid/live/sd/p.m3u8"));
        assert_eq!(pick(100).as_deref(), Some("http://s.invalid/live/sd/p.m3u8"), "nada cabe: a menor com vídeo");
    }

    #[test]
    fn audio_junto_e_preferido_e_na_duvida_fica_a_mestre() {
        let audio = "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sep\",NAME=\"a\",URI=\"a.m3u8\"\n";
        let separate = "#EXT-X-STREAM-INF:BANDWIDTH=5,AUDIO=\"sep\"\nv.m3u8\n";
        let muxed = "#EXT-X-STREAM-INF:BANDWIDTH=1\nm.m3u8\n";
        let pick = |body: String| select_variant(format!("#EXTM3U\n{body}").as_bytes(), BASE, 1080);
        assert_eq!(pick(format!("{audio}{separate}{muxed}")).as_deref(), Some("http://s.invalid/live/m.m3u8"));
        assert_eq!(pick(format!("{audio}{separate}")), None);
        // um idioma embutido na variante: ela serve
        let embedded = "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sep\",NAME=\"b\",DEFAULT=YES\n";
        assert_eq!(pick(format!("{embedded}{audio}{separate}")).as_deref(), Some("http://s.invalid/live/v.m3u8"));
        for doubt in [
            "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"pt\",URI=\"s.m3u8\"\n",
            "#EXT-X-DEFINE:NAME=\"host\",VALUE=\"a\"\n",
        ] {
            assert_eq!(pick(format!("{doubt}{muxed}")), None, "{doubt}");
        }
        assert_eq!(pick("#EXT-X-STREAM-INF:BANDWIDTH=1\nfile:///etc/passwd\n".into()), None);
        assert_eq!(pick("#EXT-X-STREAM-INF:BANDWIDTH=1\n{$host}/v.m3u8\n".into()), None);
        assert_eq!(select_variant(MIDIA.as_bytes(), BASE, 1080), None);
    }

    #[test]
    fn so_enderecos_de_playlist_sao_baixados_antes() {
        for url in ["http://a.invalid/x.M3U8?t=1", "http://a.invalid/play?output=m3u8"] {
            assert!(looks_like_hls(url), "{url}");
        }
        for url in ["http://a.invalid/live/u/p/1.ts", "http://a.invalid/live/u/p/1", "http://a.invalid/f.mp4", "x"] {
            assert!(!looks_like_hls(url), "{url}");
        }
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

    #[test]
    fn inspeciona_midia_com_segmentos_chaves_e_mapas_mesma_e_outra_origem() {
        assert!(same_origin("http://A.invalid:80/x.m3u8", "HTTP://a.invalid/seg.ts"));
        assert!(!same_origin("http://a.invalid:8080/x.m3u8", "http://a.invalid:8081/seg.ts"));
        assert!(!same_origin("https://a.invalid/x.m3u8", "http://a.invalid/seg.ts"));

        let base = "http://cdn.invalid:8080/live/stream.m3u8";
        let local = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"/k.key\"\n#EXTINF:2,\nseg0.ts\n";
        let target = inspect_target(local.as_bytes(), base, 1080).unwrap();
        assert!(!target.master);
        assert_eq!(target.url, base);
        assert!(target.same_origin);
        assert_eq!(
            target.segments,
            vec![
                "http://cdn.invalid:8080/live/init.mp4",
                "http://cdn.invalid:8080/k.key",
                "http://cdn.invalid:8080/live/seg0.ts",
            ]
        );

        let split_seg = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nhttp://other.invalid:8080/seg0.ts\n";
        assert!(!inspect_target(split_seg.as_bytes(), base, 1080).unwrap().same_origin);

        let split_key = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-KEY:METHOD=AES-128,URI=\"http://keys.invalid/k.key\"\n#EXTINF:2,\nseg0.ts\n";
        assert!(!inspect_target(split_key.as_bytes(), base, 1080).unwrap().same_origin);

        let split_map = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"https://cdn.invalid:8080/init.mp4\"\n#EXTINF:2,\nseg0.ts\n";
        assert!(!inspect_target(split_map.as_bytes(), base, 1080).unwrap().same_origin);

        assert_eq!(inspect_target(b"not an hls playlist", base, 1080), None);
    }

    #[test]
    fn mestre_sem_variante_escolhida_nunca_marca_same_origin() {
        let base = "http://panel.invalid/live/master.m3u8";
        let sub_master = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"pt\",URI=\"sub.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1000000,SUBTITLES=\"s\"\nvideo.m3u8\n";
        let cam_master = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"c\",NAME=\"cam\",URI=\"cam.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1000000,VIDEO=\"c\"\nvideo.m3u8\n";
        let audio_master = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"pt\",URI=\"audio.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1000000,AUDIO=\"a\"\nvideo.m3u8\n";
        for body in [sub_master, cam_master, audio_master] {
            let target = inspect_target(body.as_bytes(), base, 1080).unwrap();
            assert!(target.master, "{body}");
            assert_eq!(target.url, base);
            assert!(!target.same_origin, "segments were not read: {body}");
        }
    }
}
