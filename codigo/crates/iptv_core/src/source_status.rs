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

/// Remove de uma mensagem de erro qualquer credencial: `usuario:senha@` em URLs e parâmetros
/// `username=`, `password=`, `token=` etc. (o valor vira `***`). Nunca devolve a URL completa.
pub fn sanitize_error(message: &str) -> String {
    const KEYS: [&str; 6] = ["username", "password", "user", "pass", "token", "secret"];
    let mut out = String::with_capacity(message.len());
    for (i, word) in message.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&sanitize_word(word, &KEYS));
    }
    out
}

fn sanitize_word(word: &str, keys: &[&str]) -> String {
    let Some(scheme_end) = word.find("://") else {
        return mask_params(word, keys);
    };
    // mantém só esquema e host: caminho e consulta de provedores Xtream carregam usuário e senha
    let rest = &word[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let trailing: String = rest[authority_end..]
        .chars()
        .rev()
        .take_while(|c| matches!(c, ')' | ']' | ',' | '.' | ';' | '"' | '\''))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let scheme_start = scheme_end - leading_len_of_scheme(&word[..scheme_end]);
    let prefix = &word[..scheme_start];
    format!("{prefix}{}://{host}{trailing}", &word[scheme_start..scheme_end])
}

fn leading_len_of_scheme(before: &str) -> usize {
    before.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')).count()
}

fn mask_params(word: &str, keys: &[&str]) -> String {
    let lower = word.to_ascii_lowercase();
    for key in keys {
        let needle = format!("{key}=");
        if let Some(at) = lower.find(&needle) {
            let boundary = at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric();
            if boundary {
                let value_start = at + needle.len();
                let value_end = word[value_start..].find(['&', ';']).map_or(word.len(), |n| value_start + n);
                return format!("{}***{}", &word[..value_start], mask_params(&word[value_end..], keys));
            }
        }
    }
    word.to_string()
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
}
