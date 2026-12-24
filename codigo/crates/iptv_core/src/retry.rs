// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A7 — Política de nova tentativa com recuo exponencial limitado e *jitter*.

use std::time::Duration;

use rand::Rng;

/// `δ_k = min(δ_max, δ_0 · 2^k) · (1 + U(−j; +j))`, limitado a `δ_max`, para `k < max_attempts`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryPolicy {
    pub base: Duration,
    pub max: Duration,
    pub max_attempts: u32,
    /// Fração de jitter (0,2 = ±20 %).
    pub jitter: f64,
}

impl Default for RetryPolicy {
    /// δ₀ = 0,5 s, δ_max = 8 s, 6 tentativas, ±20 %.
    fn default() -> Self {
        Self {
            base: Duration::from_millis(500),
            max: Duration::from_secs(8),
            max_attempts: 6,
            jitter: 0.2,
        }
    }
}

impl RetryPolicy {
    /// Atraso antes da tentativa `attempt` (base 0). `None` quando esgotou `max_attempts`.
    ///
    /// O resultado nunca excede `max` (o teto vale mesmo com *jitter* positivo).
    pub fn next_delay<R: Rng + ?Sized>(&self, attempt: u32, rng: &mut R) -> Option<Duration> {
        if attempt >= self.max_attempts {
            return None;
        }
        let exp = self.base.as_secs_f64() * 2f64.powi(attempt.min(60) as i32);
        let capped = exp.min(self.max.as_secs_f64());
        let j = self.jitter.clamp(0.0, 1.0);
        // U[0,1) a partir de 53 bits → U(−j, +j)
        let u = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        let factor = 1.0 + (2.0 * u - 1.0) * j;
        let secs = (capped * factor).clamp(0.0, self.max.as_secs_f64());
        Some(Duration::from_secs_f64(secs))
    }

    /// Atraso sem *jitter* (determinístico); útil para exibir ao usuário e para testes.
    pub fn nominal_delay(&self, attempt: u32) -> Option<Duration> {
        if attempt >= self.max_attempts {
            return None;
        }
        let exp = self.base.as_secs_f64() * 2f64.powi(attempt.min(60) as i32);
        Some(Duration::from_secs_f64(exp.min(self.max.as_secs_f64())))
    }
}

const PLAYBACK_DELAYS: [u32; 3] = [1000, 3000, 6000];
/// Recuo determinístico para reconexão de reprodução, em milissegundos.
pub fn playback_retry_delay(attempt: usize) -> Option<u32> {
    PLAYBACK_DELAYS.get(attempt).copied()
}
/// Retorna o número máximo de tentativas automáticas de reprodução.
pub fn playback_retry_count() -> u32 { PLAYBACK_DELAYS.len() as u32 }

/// Espera das primeiras tentativas depois de uma queda; dali em diante, o último valor se repete.
const RECOVERY_DELAYS: [u32; 6] = [1000, 3000, 6000, 10_000, 15_000, 30_000];
/// Abertura que ainda não tocou: poucas tentativas.
const COLD_DELAYS: [u32; 4] = [1000, 3000, 6000, 10_000];
/// Recusa (401/403) logo depois de ter tocado: o provedor ainda pode contar a conexão que caiu.
const REFUSED_DELAYS: [u32; 3] = [10_000, 30_000, 60_000];
/// Prévia no Ao vivo: orçamento pequeno (a metade, se nunca tocou).
const PREVIEW_DELAYS: [u32; 4] = [3000, 10_000, 20_000, 30_000];
/// Tempo total, contado da primeira falha, em que ainda se agenda nova tentativa.
const RECOVERY_BUDGET_MS: f64 = 600_000.0;
/// Trava contra relógio parado ou atrasado.
const RECOVERY_MAX_ATTEMPTS: u32 = 40;

/// Classe de uma falha de reprodução: `"network"` (vale tentar de novo), `"refused"` (o provedor recusou) ou
/// `"never"` (repetir não muda o resultado). `kind` vem de [`player_error_kind`] e `cause` do diagnóstico.
pub fn playback_error_class(kind: &str, cause: &str) -> &'static str {
    match cause {
        "auth" | "forbidden" | "connection_limit" => "refused",
        "account_expired" | "account_disabled" | "removed" | "playlist_invalid" | "unsupported" => "never",
        "network" | "timeout" | "dns" | "offline" | "provider_down" | "rate_limited" => "network",
        _ if retryable_player_error(kind) || kind == "dns" => "network",
        _ => "never",
    }
}

/// Espera antes da tentativa automática `attempt` (base 0) de uma falha da classe `class`. `None` = desistir.
/// A classe `"preview"` é uma falha de rede na prévia. `played`: a queda começou depois de o vídeo tocar (para `"refused"`, há pouco). `elapsed_ms`: desde a
/// primeira falha.
pub fn playback_recovery_delay(class: &str, played: bool, attempt: u32, elapsed_ms: f64) -> Option<u32> {
    let delay = match (class, played) {
        ("refused", true) => *REFUSED_DELAYS.get(attempt as usize)?,
        ("network", false) => *COLD_DELAYS.get(attempt as usize)?,
        ("preview", _) => *PREVIEW_DELAYS.get(..if played { 4 } else { 2 })?.get(attempt as usize)?,
        ("network", true) => RECOVERY_DELAYS[(attempt as usize).min(RECOVERY_DELAYS.len() - 1)],
        _ => return None,
    };
    let within = attempt < RECOVERY_MAX_ATTEMPTS && elapsed_ms.max(0.0) + f64::from(delay) <= RECOVERY_BUDGET_MS;
    within.then_some(delay)
}

/// Escolhe formato alternativo apenas quando a abertura ou o decodificador falham.
pub fn alternate_live_format(live: bool, current: &str, tried: bool, has_open: bool, played: bool, error: &str, online: bool) -> &'static str {
    if !live || current.is_empty() || tried || !has_open || ["dns", "http_client"].contains(&error) || !online || (played && error != "unsupported" && error != "decode") { return ""; }
    if current == "ts" { "hls" } else { "ts" }
}

/// Classifica evidências de erro em um código lógico de reprodução.
pub fn player_error_kind(message: &str, played: bool) -> &'static str {
    let m = message.to_lowercase();
    if m.is_empty() { return "unknown"; }
    let contains = |values: &[&str]| values.iter().any(|v| m.contains(v));
    let dns_word = m.match_indices("dns").any(|(i, _)| {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        !m[..i].chars().next_back().is_some_and(word) && !m[i + 3..].chars().next().is_some_and(word)
    });
    if contains(&["tn-error:dns", "enotfound", "getaddrinfo", "eai_again", "name_not_resolved"]) || dns_word { return "dns"; }
    let code = m.match_indices("erro de m").find_map(|(i, _)| {
            let rest = &m[i + "erro de m".len()..];
            rest.strip_prefix("ídia").or_else(|| rest.strip_prefix("idia"))
                .and_then(|tail| tail.trim_start().chars().next().filter(|c| c.is_ascii_digit()))
        })
        .or_else(|| m.match_indices("media_err").find_map(|(i, _)| {
            let rest = &m[i + 9..];
            let word_end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
            let word = &rest[..word_end];
            rest[word_end..].trim_start().chars().next().filter(|c| c.is_ascii_digit())
                .or_else(|| word.chars().rev().find(|c| c.is_ascii_digit()))
        }));
    match code { Some('1') => return "aborted", Some('2') => return "network", Some('3') => return "decode", Some('4') => return if played { "network" } else { "unsupported" }, _ => {} }
    if contains(&["not_supported", "invalid_uri", "nosupport", "unsupported", "decoding_format", "decoder_init", "parsing_container"]) { return "unsupported"; }
    if contains(&["timeout", "tempo esgotado"]) || m.match_indices("time").any(|(i, _)| m[i + 4..].chars().skip(1).collect::<String>().starts_with("out")) { return "timeout"; }
    if let Some(status) = ["http ", "http:"].iter().find_map(|prefix| {
        m.find(prefix).and_then(|pos| {
            m[pos + prefix.len()..]
                .trim_start()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse::<u16>().ok())
        })
    }) {
        match status {
            408 => return "timeout",
            429 | 500..=599 => return "network",
            400..=499 => return "http_client",
            _ => {}
        }
    }
    let http5 = m.match_indices("http 5").any(|(i, _)| m[i + 6..].chars().take(2).filter(|c| c.is_ascii_digit()).count() == 2);
    if contains(&["network", "connection_failed", "connection_closed", "err_connection", "behind_live_window", "bad_http_status", "manifestload", "levelload", "fragload", "erro de rede", "failed to fetch"]) || http5 { return "network"; }
    if contains(&["decode", "bufferappend", "media_error", "mediaerror", "codec"]) { return "decode"; }
    "unknown"
}

/// Indica se o código de erro permite reconexão automática.
pub fn retryable_player_error(kind: &str) -> bool { ["network", "timeout", "aborted", "unknown"].contains(&kind) }
/// Conta as conexões além da sessão atual quando ela está incluída.
pub fn other_connections(active: f64, includes_self: bool) -> f64 { (active - if includes_self { 1.0 } else { 0.0 }).max(0.0) }
/// Indica se a medição de conexões tem até cinco minutos.
pub fn fresh_connection_info(checked_at: f64, now: f64) -> bool { let age = now - checked_at; (0.0..=300.0).contains(&age) }
/// Decide se uma medição justifica aviso de limite de conexões.
pub fn connection_warning(shown: bool, max: f64, active: f64, checked_at: f64, now: f64) -> bool {
    !shown && fresh_connection_info(checked_at, now) && max > 0.0 && active >= max
}

/// Atualiza exceções de formato por canal mantendo as 500 mais recentes.
pub fn remember_live_format(mut formats: Vec<(String, String)>, id: &str, format: &str, account: &str) -> Option<Vec<(String, String)>> {
    let old = formats.iter().find(|(key, _)| key == id).map(|(_, value)| value.as_str());
    if (format == account && old.is_none()) || (format != account && old == Some(format)) { return None; }
    formats.retain(|(key, _)| key != id);
    if format != account { formats.push((id.to_owned(), format.to_owned())); }
    if formats.len() > 500 { formats.drain(..formats.len() - 500); }
    Some(formats)
}

#[cfg(test)]
mod live_format_tests {
    use super::*;
    #[test]
    fn alterna_e_limita_excecoes() {
        assert_eq!(alternate_live_format(true, "ts", false, true, false, "network", true), "hls");
        assert_eq!(alternate_live_format(true, "ts", false, true, true, "network", true), "");
        assert_eq!(alternate_live_format(true, "hls", false, true, true, "decode", true), "ts");
        assert_eq!(alternate_live_format(true, "ts", false, true, false, "dns", true), "");
        assert_eq!(remember_live_format(vec![], "x", "ts", "ts"), None);
        assert_eq!(remember_live_format(vec![("x".into(), "hls".into())], "x", "ts", "ts"), Some(vec![]));
        let list = (0..500).map(|n| (format!("c{n}"), "hls".into())).collect();
        let updated = remember_live_format(list, "new", "hls", "ts").unwrap();
        assert_eq!(updated.len(), 500);
        assert_eq!(updated[0].0, "c1");
        assert_eq!(player_error_kind("erro de mídia 4", false), "unsupported");
        assert_eq!(player_error_kind("erro de mídia 4", true), "network");
        assert_eq!(player_error_kind("getaddrinfo ENOTFOUND", false), "dns");
        assert_eq!(player_error_kind("manifestLoadError", false), "network");
        assert_eq!(player_error_kind("MEDIA_ERR 3", false), "decode");
        assert_eq!(player_error_kind("erro de mídia x; erro de mídia 3", false), "decode");
        assert_eq!(player_error_kind("erro de midia 2; erro de mídia 4", false), "network");
        assert_eq!(player_error_kind("media_errfoo3bar", false), "decode");
        assert_eq!(player_error_kind("http 404", false), "http_client");
        assert_eq!(player_error_kind("http 403", false), "http_client");
        assert_eq!(player_error_kind("http 503", false), "network");
        assert_eq!(player_error_kind("PLAYER_ERROR_INVALID_OPERATION", false), "unknown");
        assert_eq!(player_error_kind("PLAYER_ERROR_INVALID_OPERATION", true), "unknown");
        assert!(!retryable_player_error("http_client"));
        assert!(retryable_player_error("unknown"));
        assert!(retryable_player_error("timeout"));
        assert!(!retryable_player_error("decode"));
    }
}

#[cfg(test)]
mod playback_retry_tests {
    #[test]
    fn tres_tentativas() {
        assert_eq!(
            (0..4).map(super::playback_retry_delay).collect::<Vec<_>>(),
            vec![Some(1000), Some(3000), Some(6000), None]
        );
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn classifica_quedas_recusas_e_falhas_permanentes() {
        assert_eq!(playback_error_class("unknown", "unknown"), "network");
        assert_eq!(playback_error_class("dns", "dns"), "network");
        assert_eq!(playback_error_class("network", "provider_down"), "network");
        assert_eq!(playback_error_class("unsupported", "network"), "network");
        assert_eq!(playback_error_class("http_client", "auth"), "refused");
        assert_eq!(playback_error_class("http_client", "forbidden"), "refused");
        for cause in ["account_expired", "account_disabled", "removed", "playlist_invalid", "unsupported"] {
            assert_eq!(playback_error_class("unknown", cause), "never", "{cause}");
        }
        assert_eq!(playback_error_class("http_client", "unknown"), "never");
        assert_eq!(playback_error_class("decode", "unknown"), "never");
    }

    #[test]
    fn depois_de_tocar_insiste_por_cerca_de_dez_minutos() {
        let mut elapsed = 0.0;
        let mut delays = Vec::new();
        while let Some(delay) = playback_recovery_delay("network", true, delays.len() as u32, elapsed) {
            delays.push(delay);
            elapsed += f64::from(delay);
        }
        assert_eq!(&delays[..7], &[1000, 3000, 6000, 10_000, 15_000, 30_000, 30_000]);
        // 65 s nas seis primeiras e mais 17 esperas de 30 s: 575 s; a 24ª passaria de 600 s
        assert_eq!((delays.len(), elapsed), (23, 575_000.0));
        assert_eq!(playback_recovery_delay("network", true, 40, 0.0), None);
    }

    #[test]
    fn sem_ter_tocado_e_recusado_tentam_pouco() {
        let all = |class: &str, played: bool| {
            (0..6).map_while(|n| playback_recovery_delay(class, played, n, 0.0)).collect::<Vec<_>>()
        };
        assert_eq!(all("network", false), vec![1000, 3000, 6000, 10_000]);
        assert_eq!(all("refused", true), vec![10_000, 30_000, 60_000]);
        assert!(all("refused", false).is_empty());
        assert_eq!(all("preview", true), vec![3000, 10_000, 20_000, 30_000]);
        assert_eq!(all("preview", false), vec![3000, 10_000]);
        assert!(all("never", true).is_empty());
    }
}
