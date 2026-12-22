// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Estado legível de cada lista (fonte): funcionando, com erro, desatualizada ou desligada.
//!
//! Regra pura e compartilhada por Tizen e Android: quem chama informa o que sabe (ligada?, última
//! atualização bem-sucedida, último erro, intervalo configurado) e recebe o estado a mostrar.
use serde::{Deserialize, Serialize};

/// Estado de uma lista na tela de Configurações.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceHealth {
    /// Atualizou dentro do prazo e sem erro pendente.
    Working,
    /// A última atualização falhou.
    Error,
    /// Nunca atualizou ou passou do prazo (duas vezes o intervalo) sem atualizar.
    Stale,
    /// Desligada pelo usuário: fora do catálogo e sem acessar o provedor.
    Disabled,
}

impl SourceHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Error => "error",
            Self::Stale => "stale",
            Self::Disabled => "disabled",
        }
    }
}

const HOUR_SECS: i64 = 3_600;
/// Listas só manuais (`refresh_hours = 0`) ficam "desatualizadas" depois de 14 dias.
const MANUAL_STALE_SECS: i64 = 14 * 24 * HOUR_SECS;
/// "Ao abrir" (valor 1) vale 48 h de tolerância: o intervalo real é por abertura.
const ON_OPEN_STALE_SECS: i64 = 48 * HOUR_SECS;

/// Prazo (em segundos) para considerar a lista desatualizada.
pub fn stale_after_secs(refresh_hours: Option<u32>) -> i64 {
    match refresh_hours.unwrap_or(24) {
        0 => MANUAL_STALE_SECS,
        1 => ON_OPEN_STALE_SECS,
        h => i64::from(h).saturating_mul(2).saturating_mul(HOUR_SECS),
    }
}

/// Decide o estado. `last_ok_secs` é o instante Unix da última atualização bem-sucedida.
/// Desligada vence tudo; depois erro pendente; depois prazo.
pub fn health(
    enabled: bool,
    last_ok_secs: Option<i64>,
    has_error: bool,
    refresh_hours: Option<u32>,
    now_secs: i64,
) -> SourceHealth {
    if !enabled {
        return SourceHealth::Disabled;
    }
    if has_error {
        return SourceHealth::Error;
    }
    match last_ok_secs {
        Some(last) if now_secs.saturating_sub(last) <= stale_after_secs(refresh_hours) => SourceHealth::Working,
        _ => SourceHealth::Stale,
    }
}

const SECRET_KEYS: [&str; 10] = ["username", "password", "user", "pass", "passwd", "pwd", "token", "secret", "apikey", "api_key"];
const XTREAM_PATHS: [&str; 4] = ["live", "movie", "series", "timeshift"];

/// Remove de uma mensagem de erro qualquer credencial: userinfo de URLs (até o último `@`, mesmo com
/// `/` ou `?` na senha), caminho e consulta de URLs com esquema, pares `chave=valor` sensíveis em
/// qualquer ordem e os dois segmentos (usuário/senha) depois de `/live|movie|series|timeshift/`.
pub fn sanitize_error(message: &str) -> String {
    message.split(' ').map(sanitize_word).collect::<Vec<_>>().join(" ")
}

fn trailing_punct(word: &str) -> (&str, &str) {
    let cut = word.trim_end_matches([')', ']', '}', ',', '.', ';', '"', '\'', '>']).len();
    word.split_at(cut)
}

fn sanitize_word(word: &str) -> String {
    if let Some(at) = word.find("://") {
        let start = at - word[..at].chars().rev().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')).count();
        let rest = &word[at + 3..];
        let host_part = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
        let host_end = host_part.find(['/', '?', '#']).unwrap_or(host_part.len());
        let (_, tail) = trailing_punct(word);
        let tail = if host_end == host_part.len() { "" } else { tail };
        return format!("{}{}://{}{}", &word[..start], &word[start..at], &host_part[..host_end], tail);
    }
    mask_xtream_path(&mask_pairs(word))
}

/// Máscara dos pares `chave=valor` sensíveis, um a um.
fn mask_pairs(word: &str) -> String {
    let (body, tail) = trailing_punct(word);
    let parts: Vec<String> = body.split(['&', ';']).map(|part| {
        let Some(eq) = part.find('=') else { return part.to_string() };
        let key: String = part[..eq].chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        if SECRET_KEYS.contains(&key.to_ascii_lowercase().as_str()) { format!("{}***", &part[..=eq]) } else { part.to_string() }
    }).collect();
    // `&` e `;` voltam como estavam: reconstrói pelos separadores originais
    let mut out = String::new();
    let mut idx = 0;
    for ch in body.chars() {
        if ch == '&' || ch == ';' {
            out.push_str(&parts[idx]);
            out.push(ch);
            idx += 1;
        }
    }
    out.push_str(&parts[idx]);
    out.push_str(tail);
    out
}

/// `host:porta/live/USUARIO/SENHA/id.ts` -> `host:porta/live/***/***/id.ts` (também sem esquema).
fn mask_xtream_path(word: &str) -> String {
    let segs: Vec<&str> = word.split('/').collect();
    let Some(i) = segs.iter().position(|s| XTREAM_PATHS.contains(&s.to_ascii_lowercase().as_str())) else { return word.to_string() };
    if segs.len() < i + 3 { return word.to_string(); }
    let mut out: Vec<String> = segs.iter().map(|s| s.to_string()).collect();
    out[i + 1] = "***".into();
    out[i + 2] = "***".into();
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desligada_vence_erro_e_prazo() {
        assert_eq!(health(false, None, true, Some(24), 0), SourceHealth::Disabled);
    }

    #[test]
    fn erro_pendente_e_prazo() {
        let now = 1_000_000;
        assert_eq!(health(true, Some(now - 10), true, Some(24), now), SourceHealth::Error);
        assert_eq!(health(true, Some(now - 10), false, Some(24), now), SourceHealth::Working);
        assert_eq!(health(true, Some(now - 48 * HOUR_SECS), false, Some(24), now), SourceHealth::Working);
        assert_eq!(health(true, Some(now - 48 * HOUR_SECS - 1), false, Some(24), now), SourceHealth::Stale);
        assert_eq!(health(true, None, false, Some(24), now), SourceHealth::Stale);
    }

    #[test]
    fn intervalos_especiais() {
        let now = 100 * 24 * HOUR_SECS;
        assert_eq!(health(true, Some(now - 10 * 24 * HOUR_SECS), false, Some(0), now), SourceHealth::Working);
        assert_eq!(health(true, Some(now - 15 * 24 * HOUR_SECS), false, Some(0), now), SourceHealth::Stale);
        assert_eq!(health(true, Some(now - 47 * HOUR_SECS), false, Some(1), now), SourceHealth::Working);
        assert_eq!(health(true, Some(now - 49 * HOUR_SECS), false, Some(1), now), SourceHealth::Stale);
        assert_eq!(health(true, Some(now - 49 * HOUR_SECS), false, None, now), SourceHealth::Stale);
    }

    #[test]
    fn erro_nao_vaza_credencial() {
        let m = sanitize_error("falha em http://joao:segredo@srv.exemplo:8080/get.php?username=joao&password=segredo&type=m3u (timeout)");
        assert!(!m.contains("segredo") && !m.contains("joao"), "{m}");
        assert!(m.contains("http://srv.exemplo:8080"), "{m}");
        assert!(m.ends_with("(timeout)"), "{m}");
        let m = sanitize_error("erro com password=abc123&x=1");
        assert_eq!(m, "erro com password=***&x=1");
        assert_eq!(sanitize_error("tempo esgotado"), "tempo esgotado");
        let m = sanitize_error("(https://a.b/player_api.php?username=u&password=p)");
        assert!(!m.contains("=p") && m.starts_with("(https://a.b"), "{m}");
    }

    #[test]
    fn mascara_pares_em_qualquer_ordem_e_caminho_xtream() {
        assert_eq!(sanitize_error("password=S&username=U"), "password=***&username=***");
        assert_eq!(sanitize_error("?user=U&password=P"), "?user=***&password=***");
        assert_eq!(sanitize_error("falha (a=1&pass=x&b=2)."), "falha (a=1&pass=***&b=2).");
        assert_eq!(sanitize_error("erro em srv.com:8080/live/joao/segredo/12.ts"), "erro em srv.com:8080/live/***/***/12.ts");
        assert_eq!(sanitize_error("/movie/joao/segredo/9.mkv"), "/movie/***/***/9.mkv");
        assert_eq!(sanitize_error("/timeshift/u/p/60/2026/7.ts"), "/timeshift/***/***/60/2026/7.ts");
        let m = sanitize_error("GET http://u:pa/ss?w@host.invalid:80/live/u/p/1.ts falhou");
        assert!(!m.contains("pa/ss") && !m.contains("u/p") && m.contains("http://host.invalid:80"), "{m}");
        let m = sanitize_error("http://a@b:c@host/x");
        assert_eq!(m, "http://host");
    }
}
