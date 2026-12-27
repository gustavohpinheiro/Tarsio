// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! "Servidor alternativo" por fonte: troca esquema, host e porta das URLs de uma fonte
//! (lista e streams) por outro endereço, mantendo credenciais, caminho e consulta.
//!
//! Útil quando o provedor disponibiliza um endereço alternativo para confiabilidade.
//! Função pura (sem rede), usada por todas as cascas.
//!
//! Formatos aceitos para o servidor alternativo:
//! - `host`, `host:porta`, `[::1]:porta`
//! - `http://host[:porta][/base]` ou `https://host[:porta][/base]`
//!
//! O esquema original é mantido quando o alternativo não informa um. A porta original **não**
//! é mantida: sem porta no alternativo, vale a padrão do esquema resultante. Um caminho base
//! (`/painel`) é prefixado ao caminho original.

use thiserror::Error;

/// Chave de configuração (tabela de ajustes) do servidor alternativo de uma fonte.
pub fn setting_key(source_id: &str) -> String {
    format!("alt_server:{source_id}")
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AltServerError {
    #[error("servidor alternativo inválido: {0}")]
    Invalid(String),
    #[error("a URL original não é absoluta")]
    BadUrl,
}

/// Servidor alternativo já interpretado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AltServer {
    pub scheme: Option<String>,
    /// Host (IPv6 entre colchetes).
    pub host: String,
    pub port: Option<u16>,
    /// Caminho base, sem barra final (vazio = nenhum).
    pub base_path: String,
}

fn bad(msg: &str) -> AltServerError {
    AltServerError::Invalid(msg.to_string())
}

/// Interpreta o texto digitado pelo usuário.
pub fn parse_alt_server(text: &str) -> Result<AltServer, AltServerError> {
    let t = text.trim();
    if t.is_empty() {
        return Err(bad("vazio"));
    }
    let (scheme, rest) = match t.split_once("://") {
        Some((s, r)) => {
            let s = s.to_ascii_lowercase();
            if s != "http" && s != "https" {
                return Err(bad("esquema deve ser http ou https"));
            }
            (Some(s), r)
        }
        None => (None, t),
    };
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if authority.contains('@') || authority.chars().any(char::is_whitespace) {
        return Err(bad("não use usuário/senha nem espaços"));
    }
    if path.contains(['?', '#']) {
        return Err(bad("sem consulta ou fragmento"));
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let (h, after) = stripped
            .split_once(']')
            .ok_or_else(|| bad("IPv6 sem ']'"))?;
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p),
            None if after.is_empty() => None,
            None => return Err(bad("texto após o IPv6")),
        };
        (format!("[{h}]"), port)
    } else {
        match authority.split_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (authority.to_string(), None),
        }
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().map_err(|_| bad("porta inválida"))?).filter(|p| *p != 0),
        None => None,
    };
    let host_ok = (host.len() > 2 && host.starts_with('['))
        || (!host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')));
    if !host_ok {
        return Err(bad("host inválido"));
    }
    let base_path = path.trim_end_matches('/').to_string();
    Ok(AltServer {
        scheme,
        host: host.to_ascii_lowercase(),
        port,
        base_path,
    })
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

/// Aplica o servidor alternativo `alt` a `url`. Texto `alt` vazio devolve a URL intacta.
pub fn apply_alt_server(url: &str, alt: &str) -> Result<String, AltServerError> {
    if alt.trim().is_empty() {
        return Ok(url.to_string());
    }
    let alt = parse_alt_server(alt)?;
    let (orig_scheme, rest) = url.split_once("://").ok_or(AltServerError::BadUrl)?;
    if orig_scheme.is_empty() {
        return Err(AltServerError::BadUrl);
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    // credenciais embutidas (`user:senha@`) são preservadas
    let userinfo = authority.rfind('@').map(|i| &authority[..=i]).unwrap_or("");
    let scheme = alt
        .scheme
        .clone()
        .unwrap_or_else(|| orig_scheme.to_ascii_lowercase());
    let mut out = String::with_capacity(url.len() + 16);
    out.push_str(&scheme);
    out.push_str("://");
    out.push_str(userinfo);
    out.push_str(&alt.host);
    if let Some(p) = alt.port {
        if Some(p) != default_port(&scheme) {
            out.push(':');
            out.push_str(&p.to_string());
        }
    }
    out.push_str(&alt.base_path);
    out.push_str(tail);
    Ok(out)
}

/// Versão tolerante: sem servidor alternativo (ou com valor inválido) devolve a URL original.
pub fn apply_alt_server_or_same(url: &str, alt: Option<&str>) -> String {
    match alt {
        Some(a) => apply_alt_server(url, a).unwrap_or_else(|_| url.to_string()),
        None => url.to_string(),
    }
}

/// Servidor e usuário de uma fonte: se mudarem, o alternativo guardado era de outra conta.
pub fn owner(url: &str, username: Option<&str>) -> String {
    let Ok(u) = url::Url::parse(url.trim()) else { return url.to_string() };
    let user = username
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| Some(u.username().to_string()).filter(|name| !name.is_empty()))
        .or_else(|| u.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case("username") || k.eq_ignore_ascii_case("user")).map(|(_, v)| v.into_owned()))
        .unwrap_or_default();
    format!("{}\n{user}", u.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troca_host_e_porta_mantendo_caminho_e_consulta() {
        let r = apply_alt_server(
            "http://orig.example:8080/live/u/p/1.ts?x=1",
            "10.0.0.5:9000",
        );
        assert_eq!(r.unwrap(), "http://10.0.0.5:9000/live/u/p/1.ts?x=1");
    }

    #[test]
    fn sem_porta_no_alternativo_descarta_a_original() {
        let r = apply_alt_server("http://orig.example:8080/a", "alt.example").unwrap();
        assert_eq!(r, "http://alt.example/a");
    }

    #[test]
    fn esquema_do_alternativo_prevalece_e_porta_padrao_some() {
        let r = apply_alt_server("http://orig.example:8080/a", "https://alt.example:443").unwrap();
        assert_eq!(r, "https://alt.example/a");
        let r = apply_alt_server("https://orig.example/a", "http://alt.example:8000").unwrap();
        assert_eq!(r, "http://alt.example:8000/a");
    }

    #[test]
    fn caminho_base_e_prefixado() {
        let r =
            apply_alt_server("http://o.example/live/1.ts", "http://alt.example/painel/").unwrap();
        assert_eq!(r, "http://alt.example/painel/live/1.ts");
    }

    #[test]
    fn preserva_credenciais_embutidas_e_marcador_de_senha() {
        let r = apply_alt_server("http://u:p@orig.example:80/x", "alt.example:81").unwrap();
        assert_eq!(r, "http://u:p@alt.example:81/x");
        let r =
            apply_alt_server("http://orig.example/live/u/{{senha}}/1.ts", "alt.example").unwrap();
        assert_eq!(r, "http://alt.example/live/u/{{senha}}/1.ts");
    }

    #[test]
    fn url_sem_caminho() {
        assert_eq!(
            apply_alt_server("http://orig.example:8080", "alt.example:1").unwrap(),
            "http://alt.example:1"
        );
        assert_eq!(
            apply_alt_server("http://orig.example?a=b", "alt.example").unwrap(),
            "http://alt.example?a=b"
        );
    }

    #[test]
    fn ipv6_e_maiusculas() {
        let r = apply_alt_server("http://o.example/a", "[2001:db8::1]:8080").unwrap();
        assert_eq!(r, "http://[2001:db8::1]:8080/a");
        let r = apply_alt_server("HTTP://O.example/a", "ALT.Example").unwrap();
        assert_eq!(r, "http://alt.example/a");
    }

    #[test]
    fn vazio_nao_altera_e_invalidos_falham() {
        assert_eq!(apply_alt_server("http://a/b", "  ").unwrap(), "http://a/b");
        for ruim in [
            "ftp://x", "a b", "x:99999", "u@x", "http://", "x?y=1", "[::1",
        ] {
            assert!(parse_alt_server(ruim).is_err(), "{ruim}");
        }
        assert_eq!(
            apply_alt_server("sem-esquema", "x"),
            Err(AltServerError::BadUrl)
        );
    }

    #[test]
    fn versao_tolerante() {
        assert_eq!(apply_alt_server_or_same("http://a/b", None), "http://a/b");
        assert_eq!(
            apply_alt_server_or_same("http://a/b", Some("%%%")),
            "http://a/b"
        );
        assert_eq!(
            apply_alt_server_or_same("http://a/b", Some("c")),
            "http://c/b"
        );
    }

    #[test]
    fn chave_de_ajuste() {
        assert_eq!(setting_key("s1"), "alt_server:s1");
    }
}
