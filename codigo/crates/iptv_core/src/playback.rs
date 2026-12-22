// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Contratos entre o núcleo e o player da plataforma (Media3 / libmpv).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::Channel;

/// Pedido de reprodução: URL final e cabeçalhos HTTP por item (`#EXTVLCOPT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackRequest {
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

impl PlaybackRequest {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: BTreeMap::new(),
        }
    }

    /// Pedido para um canal ao vivo, levando `User-Agent` e `Referer` configurados.
    pub fn for_channel(channel: &Channel) -> Self {
        Self::for_url(&channel.url, &channel.options)
    }

    /// Pedido para uma URL arbitrária (p.ex. catch-up) com as opções do canal.
    pub fn for_url(url: &str, options: &crate::model::StreamOptions) -> Self {
        let mut req = Self::new(url);
        if let Some(ua) = &options.user_agent {
            req.headers.insert("User-Agent".to_string(), ua.clone());
        }
        if let Some(r) = &options.referrer {
            req.headers.insert("Referer".to_string(), r.clone());
        }
        req
    }
}

/// Teto do buffer inicial (ms).
pub const MAX_BUFFER_MS: u32 = 50_000;

/// Preferências de reprodução persistidas pelo usuário.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackPrefs {
    pub buffer_ms: u32,
    pub audio_passthrough: bool,
    /// Usar decodificador de áudio por software (AC-3/E-AC-3/DTS...).
    pub sw_audio_decoder: bool,
    pub preferred_audio_langs: Vec<String>,
    pub preferred_sub_langs: Vec<String>,
}

impl Default for PlaybackPrefs {
    fn default() -> Self {
        Self {
            buffer_ms: 2_500,
            audio_passthrough: false,
            sw_audio_decoder: false,
            preferred_audio_langs: Vec::new(),
            preferred_sub_langs: Vec::new(),
        }
    }
}

impl PlaybackPrefs {
    /// Buffer efetivo, limitado a [`MAX_BUFFER_MS`].
    pub fn effective_buffer_ms(&self) -> u32 {
        self.buffer_ms.min(MAX_BUFFER_MS)
    }
}

/// Tempo máximo de espera do buffer para os perfis disponíveis na interface.
pub fn buffer_timeout_seconds(buffer_ms: u32) -> u32 {
    if buffer_ms <= 1000 {
        12
    } else if buffer_ms <= 2500 {
        20
    } else {
        40
    }
}

/// Incremento do avanço acelerado em milissegundos, a cada três repetições.
pub fn seek_step_ms(repetitions: u32) -> u32 {
    [10_000, 30_000, 60_000, 120_000, 300_000][(repetitions / 3).min(4) as usize]
}

/// Resolve a prioridade entre a ação padrão e a remapeada.
pub fn resolve_logical_key<'a>(base: &'a str, override_key: &'a str) -> &'a str {
    if ["up", "down", "left", "right", "ok", "back"].contains(&base) { base }
    else if !override_key.is_empty() { override_key } else { base }
}

/// Valida uma associação sem substituir ações conflitantes ou Voltar.
pub fn allow_key_remap(valid_code: bool, back_code: bool, existing: &str, action: &str) -> bool {
    valid_code && !back_code && (existing.is_empty() || existing == action)
}

/// Identifica o perfil lógico a partir do ambiente e do agente do navegador.
pub fn key_profile(ua: &str, tizen: bool, webos: bool) -> &'static str {
    let ua = ua.to_ascii_lowercase();
    if tizen || ua.contains("tizen") { "tizen" }
    else if webos || ["webos", "web0s", "webs", "netcast"].iter().any(|s| ua.contains(s)) { "webos" }
    else if ["android", "aftb", "afts", "aftt", "aftm"].iter().any(|s| ua.contains(s)) { "android" }
    else { "pc" }
}

/// Fala de legenda e limites em milissegundos na linha do vídeo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCue { pub text: String, pub start_ms: f64, pub end_ms: f64 }

/// Adiciona uma fala a uma fila limitada e deduplicada.
pub fn subtitle_add(cues: &mut Vec<SubtitleCue>, cue: SubtitleCue) {
    if cue.text.is_empty() || !cue.start_ms.is_finite() || !cue.end_ms.is_finite() || cue.end_ms <= cue.start_ms { return; }
    if !cues.contains(&cue) { cues.push(cue); }
    if cues.len() > 200 { cues.drain(..cues.len() - 200); }
}

/// Consulta as falas visíveis de uma fila com atraso.
pub fn subtitle_text(cues: &[SubtitleCue], position: f64, delay: f64) -> String {
    let t = position - delay.clamp(-5000.0, 5000.0);
    cues.iter().filter(|c| c.start_ms <= t && t < c.end_ms).map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// Calcula o atraso efetivo conforme a capacidade do player.
pub fn subtitle_delay(delay: f64, avplay: bool) -> f64 { if avplay { delay.max(0.0) } else { delay } }

/// Plano de atualização de notas conforme a política web.
#[derive(Debug, Serialize)]
pub struct RatingsPlan { pub redo: bool, pub full: bool, pub ratings: bool }
/// Indica se o plano de notas não tem ações. Política web; o runtime Android não a usa automaticamente.
pub fn ratings_plan_is_empty(redo: bool, full: bool, ratings: bool) -> bool { !(redo || full || ratings) }
/// Estima em megabytes o download de um plano de notas. Política web; o runtime Android não a usa automaticamente.
pub fn ratings_estimated_mb(full: bool, ratings: bool) -> u32 { if full { 770 } else if ratings { 9 } else { 0 } }
/// Calcula o plano de atualização manual de notas. Política web; o runtime Android não a usa automaticamente.
pub fn ratings_user_plan(redo: bool, queue: u32, known: u32) -> RatingsPlan {
    RatingsPlan { redo, full: redo || queue > 0, ratings: !redo && known > 0 }
}
/// Calcula o plano automático de notas. Política web; o runtime Android não a usa automaticamente.
pub fn ratings_auto_plan(auto: bool, updated: f64, checked: f64, full_at: f64, queue: u32, known: u32, now: f64) -> RatingsPlan {
    if !auto { return RatingsPlan { redo: false, full: false, ratings: false }; }
    // A primeira passagem deve cobrir qualquer quantidade de itens, não só lotes de 25.
    if updated <= 0.0 { return RatingsPlan { redo: false, full: queue > 0, ratings: false }; }
    RatingsPlan { redo: false, full: queue >= 25 && now - full_at >= 30.0 * 86400.0,
        ratings: known > 0 && now - if checked == 0.0 { updated } else { checked } >= 86400.0 }
}
#[allow(clippy::too_many_arguments)]
/// Decide se a varredura automática TMDb pode começar. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_auto_eligible(supported: bool, running: bool, auth_failed: bool, has_user_key: bool, auto: bool, imdb_updated: bool, imdb_running: bool, queue: u32, unapplied: u32) -> bool {
    supported && !running && !auth_failed && has_user_key && auto && imdb_updated && !imdb_running && (queue > 0 || unapplied > 0)
}
/// Estima a duração da conferência de itens TMDb em segundos. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_estimate_secs(n: f64) -> f64 { (n * 4.0 / 20.0).ceil() }
/// Retorna em JSON os limites padrão da conferência TMDb. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_default_limits() -> &'static str { r#"{"workers":6,"rate":20,"detail_rate":10,"flush":200,"tries":6,"steps":40}"# }
/// Classifica a resposta HTTP TMDb em uma ação lógica. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_response(status: u32, ok: bool, attempt: u32, tries: u32) -> &'static str {
    if status == 200 || (200..300).contains(&status) || ok { "ok" }
    else if status == 404 { "missing" }
    else if status == 401 { "auth" }
    else if attempt.saturating_add(1) >= tries { "skip" }
    else if status == 429 { "throttle" } else { "retry" }
}
/// Limita o número de trabalhadores TMDb ao tamanho da fila. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_worker_count(configured: u32, queue: u32) -> u32 { configured.min(queue).max(1) }
/// Indica se falhas consecutivas sem sucesso devem encerrar a conferência. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_stop_failures(failures: u32, successes: u32) -> bool { failures >= 20 && successes == 0 }
/// Calcula o recuo limitado para uma tentativa HTTP TMDb. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_retry_secs(retry_after: Option<f64>, attempt: u32, throttled: bool) -> f64 {
    if throttled { retry_after.map_or_else(|| (2.0 * 2f64.powf(attempt as f64)).min(60.0), |v| v.ceil().clamp(0.0, 60.0)) }
    else { (0.5 * 2f64.powf(attempt as f64)).min(8.0) }
}
/// Estado do balde de taxa e espera necessária em milissegundos.
#[derive(Serialize)]
pub struct RateStep { pub tokens: f64, pub wait_ms: f64 }
/// Avança o balde de taxa TMDb e retorna fichas e espera. Política web; o runtime Android não a usa automaticamente.
pub fn tmdb_rate_step(rate: f64, tokens: f64, last: f64, now: f64) -> Result<RateStep, &'static str> {
    if !rate.is_finite() || rate <= 0.0 || !tokens.is_finite() || !last.is_finite() || !now.is_finite() {
        return Err("parâmetros inválidos do limitador");
    }
    let available = rate.min(tokens + ((now - last) / 1000.0) * rate);
    let step = if available >= 1.0 { RateStep { tokens: available - 1.0, wait_ms: 0.0 } }
    else { RateStep { tokens: available, wait_ms: (((1.0 - available) / rate) * 1000.0).ceil() } };
    if step.tokens.is_finite() && step.wait_ms.is_finite() { Ok(step) } else { Err("resultado inválido do limitador") }
}

/// Resolução efetiva informada pelo decodificador, não pelo título da lista.
pub fn video_resolution(width: f64, height: f64) -> &'static str {
    if width == 0.0 || height == 0.0 { "" }
    else if width >= 3800.0 || height >= 2000.0 { "4K" }
    else if width >= 1900.0 || height >= 1000.0 { "FULL HD" }
    else if width >= 1200.0 || height >= 700.0 { "HD" }
    else { "SD" }
}

/// Normaliza o nome do codec informado pelo player.
pub fn video_codec(codec: &str) -> &'static str {
    let s = codec.to_ascii_lowercase();
    if ["hevc", "hvc1", "hev1", "h.265", "h265"].iter().any(|v| s.contains(v)) { "HEVC" }
    else if ["avc", "h.264", "h264"].iter().any(|v| s.contains(v)) { "H.264" }
    else { "" }
}

/// Identifica HDR nos campos de metadados do decodificador.
pub fn video_hdr(info: &serde_json::Value) -> bool {
    fn js_string(value: &serde_json::Value, array_element: bool) -> String {
        match value {
            serde_json::Value::Null if array_element => String::new(),
            serde_json::Value::Null => "null".to_owned(),
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Object(_) => "[object Object]".to_owned(),
            serde_json::Value::Array(values) => values.iter().map(|v| js_string(v, true)).collect::<Vec<_>>().join(","),
            _ => value.to_string(),
        }
    }
    fn marker(s: &str, prefix: &str, suffix: &str) -> bool {
        s.match_indices(prefix).any(|(i, _)| {
            let rest = &s[i + prefix.len()..];
            rest.starts_with(suffix) || rest.chars().next().is_some_and(|c| rest[c.len_utf8()..].starts_with(suffix))
        })
    }
    info.as_object().is_some_and(|o| o.iter().any(|(key, value)| {
        let s = js_string(value, false).to_ascii_lowercase();
        (key.eq_ignore_ascii_case("hdr") && ["true", "1", "hdr"].contains(&s.as_str()))
            || s.contains("hdr10") || s.contains("hlg") || marker(&s, "smpte", "2084") || s.match_indices("arib").any(|(i, _)| {
                let rest = &s[i + 4..];
                [rest, rest.chars().next().map_or(rest, |c| &rest[c.len_utf8()..])].iter().any(|r| r.strip_prefix("std").is_some_and(|tail| tail.starts_with("b67") || tail.chars().next().is_some_and(|c| tail[c.len_utf8()..].starts_with("b67"))))
            })
    }))
}

/// Retângulo de vídeo em coordenadas do player.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VideoRect { pub x: f64, pub y: f64, pub w: f64, pub h: f64 }

/// Geometria e códigos lógicos para os métodos de exibição da plataforma.
#[derive(Debug, Serialize)]
pub struct VideoLayout { pub rect: VideoRect, pub avplay_method: &'static str, pub object_fit: &'static str }

fn js_round(n: f64) -> f64 { (n + 0.5).floor() }

fn fit_rect(r: VideoRect, ratio: f64) -> VideoRect {
    let w = js_round(r.w.min(r.h * ratio));
    let h = js_round(r.h.min(r.w / ratio));
    VideoRect { x: js_round(r.x + (r.w - w) / 2.0), y: js_round(r.y + (r.h - h) / 2.0), w, h }
}

/// Geometria e métodos lógicos; a casca aplica os valores à API de vídeo.
pub fn video_layout(r: VideoRect, mode: &str, width: f64, height: f64, sar: Option<f64>, automatic: bool) -> VideoLayout {
    let ratio = match mode { "16:9" => 16.0 / 9.0, "4:3" => 4.0 / 3.0, "21:9" => 2.39, _ => 0.0 };
    let anamorphic = (height <= 576.0 && [720.0, 704.0, 544.0, 528.0, 480.0, 352.0].contains(&width))
        || (height == 1080.0 && [1440.0, 960.0, 1280.0].contains(&width));
    let rect = if mode == "auto" && automatic && width > 0.0 && height > 0.0 && !(sar.is_none() && anamorphic) {
        let sar = sar.unwrap_or(1.0);
        if sar > 0.0 { fit_rect(r, width * sar / height) } else { r }
    } else if ratio > 0.0 { fit_rect(r, ratio) } else { r };
    let avplay_method = if mode == "auto" && rect == r { "letterbox" } else if mode == "zoom" { "auto_aspect" } else { "fullscreen" };
    let object_fit = match mode { "zoom" => "cover", "fill" => "fill", _ => "contain" };
    VideoLayout { rect, avplay_method, object_fit }
}

#[cfg(test)]
mod seek_tests {
    #[test]
    fn degraus_do_avanco() {
        assert_eq!([0, 2, 3, 5, 6, 9, 12, 30, u32::MAX].map(super::seek_step_ms),
                   [10_000, 10_000, 30_000, 30_000, 60_000, 120_000, 300_000, 300_000, 300_000]);
    }

    #[test]
    fn teclas_logicas_protegem_navegacao_e_rejeitam_conflitos() {
        use super::*;
        assert_eq!(resolve_logical_key("left", "pause"), "left");
        assert_eq!(resolve_logical_key("", "pause"), "pause");
        assert!(!allow_key_remap(true, true, "back", "pause"));
        assert!(!allow_key_remap(true, false, "play", "pause"));
        assert!(allow_key_remap(true, false, "", "pause"));
        assert_eq!(key_profile("Mozilla Web0S", false, false), "webos");
        assert_eq!(key_profile("Android TV", false, false), "android");
    }

    #[test]
    fn fila_de_legendas_limita_e_desloca() {
        use super::*;
        let mut q = Vec::new();
        let cue = SubtitleCue { text: "Olá".into(), start_ms: 10_000., end_ms: 12_000. };
        subtitle_add(&mut q, cue.clone());
        subtitle_add(&mut q, cue);
        assert_eq!(q.len(), 1);
        assert_eq!(subtitle_text(&q, 11_000., 1_000.), "Olá");
        assert_eq!(subtitle_text(&q, 10_500., 1_000.), "");
        assert_eq!(subtitle_delay(-3000., true), 0.);
        for i in 0..200 { subtitle_add(&mut q, SubtitleCue { text: format!("{i}"), start_ms: i as f64, end_ms: i as f64 + 1. }); }
        assert_eq!(q.len(), 200);
        assert_eq!(subtitle_text(&q, 11_000., 1_000.), "");
    }

    #[test]
    fn agenda_de_notas_respeita_limites_e_chave_do_usuario() {
        use super::*;
        let now = 10_000_000.;
        assert!(ratings_user_plan(true, 0, 10).full);
        assert!(ratings_plan_is_empty(false, false, false));
        assert!(!ratings_plan_is_empty(false, false, true));
        assert!(ratings_auto_plan(true, 0., 0., 0., 1, 0, now).full);
        assert!(!ratings_auto_plan(true, 0., 0., 0., 0, 0, now).full);
        assert!(!ratings_auto_plan(false, 0., 0., 0., 1, 0, now).full);
        assert!(!ratings_auto_plan(true, 1., now, now - 30. * 86400., 24, 10, now).full);
        assert!(ratings_auto_plan(true, 1., now, now - 30. * 86400., 25, 10, now).full);
        assert!(ratings_auto_plan(true, 1., now - 86400., now, 0, 10, now).ratings);
        assert!(!tmdb_auto_eligible(true, false, false, false, true, true, false, 5, 0));
        assert!(tmdb_auto_eligible(true, false, false, true, true, true, false, 5, 0));
        assert_eq!(tmdb_estimate_secs(100.), 20.);
        assert_eq!(tmdb_retry_secs(None, 2, true), 8.);
        assert_eq!(tmdb_retry_secs(Some(999.), 0, true), 60.);
        assert_eq!(tmdb_response(401, false, 0, 6), "auth");
        assert_eq!(tmdb_response(429, false, 5, 6), "skip");
        assert_eq!(tmdb_response(429, false, 0, 6), "throttle");
        assert_eq!(tmdb_worker_count(6, 3), 3);
        assert!(!tmdb_stop_failures(19, 0));
        assert!(tmdb_stop_failures(20, 0));
        assert!(!tmdb_stop_failures(20, 1));
        let step = tmdb_rate_step(20., 0., 0., 0.).unwrap();
        assert_eq!(step.wait_ms, 50.);
        assert_eq!(tmdb_rate_step(20., step.tokens, 0., 50.).unwrap().tokens, 0.);
        assert!(tmdb_rate_step(0., 0., 0., 0.).is_err());
        assert!(tmdb_rate_step(20., f64::NAN, 0., 0.).is_err());
    }

    #[test]
    fn qualidade_e_aspecto_preservam_os_limiares_da_web() {
        use super::*;
        assert_eq!([(3840., 1600.), (1920., 800.), (1280., 720.), (720., 480.), (0., 480.)].map(|(w, h)| video_resolution(w, h)), ["4K", "FULL HD", "HD", "SD", ""]);
        assert_eq!(video_codec("hvc1"), "HEVC");
        assert_eq!(video_codec("AVC1"), "H.264");
        assert!(video_hdr(&serde_json::json!({"transfer": "SMPTE-2084"})));
        assert!(!video_hdr(&serde_json::json!({"hdr": false})));
        assert!(!video_hdr(&serde_json::json!({"transfer": {"mode": "HDR10"}})));
        assert!(video_hdr(&serde_json::json!({"transfer": [null, ["SMPTE-2084"]]})));
        let r = VideoRect { x: 0., y: 0., w: 1920., h: 1080. };
        assert_eq!(video_layout(r, "4:3", 0., 0., None, false).rect, VideoRect { x: 240., y: 0., w: 1440., h: 1080. });
        assert_eq!(video_layout(r, "auto", 720., 576., None, true).rect, r);
        assert_eq!(video_layout(r, "auto", 1920., 800., None, true).rect, VideoRect { x: 0., y: 140., w: 1920., h: 800. });
        assert_eq!(video_layout(r, "auto", 720., 576., Some(1.), true).rect, VideoRect { x: 285., y: 0., w: 1350., h: 1080. });
        assert_eq!(video_layout(r, "auto", 720., 576., None, true).avplay_method, "letterbox");
        assert_eq!(video_layout(r, "zoom", 0., 0., None, false).object_fit, "cover");
    }
}

#[cfg(test)]
mod buffer_preset_tests {
    use super::*;
    #[test]
    fn perfis_de_buffer() {
        assert_eq!(
            [1000, 2500, 10000].map(buffer_timeout_seconds),
            [12, 20, 40]
        );
        assert_eq!(PlaybackPrefs::default().buffer_ms, 2500);
    }
}
