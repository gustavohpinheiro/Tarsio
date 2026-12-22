// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Diagnóstico de transferências: contagem de bytes lidos e tempo, sem URL nem credenciais.

use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

type LogHook = fn(&str);

static HOOK: OnceLock<LogHook> = OnceLock::new();

/// Registra o destino das linhas de diagnóstico (no Android, o logcat). Só a primeira chamada vale.
pub fn set_log_hook(hook: LogHook) {
    let _ = HOOK.set(hook);
}

/// Envia uma linha de diagnóstico. Nunca inclua URL, usuário ou senha na mensagem.
pub fn log(message: &str) {
    if let Some(hook) = HOOK.get() {
        hook(&mask_credentials(message));
    }
}

const SECRET_KEYS: [&str; 9] = ["username", "password", "user", "pass", "pwd", "token", "api_key", "apikey", "access_token"];

/// Mascara o valor de `chave=valor` para as chaves sensíveis (em URL completa ou query solta).
fn mask_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < text.len() {
        let at_start = i == 0 || matches!(bytes[i - 1], b'?' | b'&' | b';' | b',' | b' ' | b'"' | b'\'' | b'(');
        if at_start {
            let rest = &text[i..];
            let hit = SECRET_KEYS.iter().find(|k| {
                rest.len() > k.len() && rest.as_bytes()[k.len()] == b'=' && rest[..k.len()].eq_ignore_ascii_case(k)
            });
            if let Some(k) = hit {
                out.push_str(&rest[..k.len() + 1]);
                out.push_str("***");
                let skip = rest[k.len() + 1..].find(|c: char| c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ';' | ')')).unwrap_or(rest.len() - k.len() - 1);
                i += k.len() + 1 + skip;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Padrão Xtream no caminho: `/live|movie|series|timeshift/USUÁRIO/SENHA/...`.
fn mask_xtream_path(token: &str) -> String {
    let (path, query) = match token.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (token, None),
    };
    let mut segs: Vec<String> = path.split('/').map(str::to_string).collect();
    for i in 0..segs.len() {
        if matches!(segs[i].as_str(), "live" | "movie" | "series" | "timeshift") && i + 3 < segs.len() {
            segs[i + 1] = "***".into();
            segs[i + 2] = "***".into();
            break;
        }
    }
    let path = segs.join("/");
    match query {
        Some(q) => format!("{path}?{q}"),
        None => path,
    }
}

/// Esconde credenciais em qualquer texto: `usuário:senha@` de URLs, `username=`/`password=`
/// (e afins) em consultas e o padrão Xtream `/live/USUÁRIO/SENHA/ID.ext` (defesa extra: as linhas
/// de diagnóstico já não levam URL).
pub fn mask_credentials(text: &str) -> String {
    mask_json(&mask_tokens(text))
}

/// Mascara `"chave":"valor"` (JSON) para as chaves sensíveis.
fn mask_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'outer: while !rest.is_empty() {
        if rest.starts_with('"') {
            for k in SECRET_KEYS {
                let key = format!("\"{k}\"");
                if rest.len() >= key.len() && rest[..key.len()].eq_ignore_ascii_case(&key) {
                    let after = rest[key.len()..].trim_start();
                    if let Some(v) = after.strip_prefix(':') {
                        let v = v.trim_start();
                        if let Some(v) = v.strip_prefix('"') {
                            let mut end = v.len();
                            let mut esc = false;
                            for (i, c) in v.char_indices() {
                                if esc { esc = false; continue; }
                                if c == '\\' { esc = true; } else if c == '"' { end = i; break; }
                            }
                            out.push_str(&key);
                            out.push_str(":\"***\"");
                            rest = if end < v.len() { &v[end + 1..] } else { "" };
                            continue 'outer;
                        }
                    }
                }
            }
        }
        let ch = rest.chars().next().unwrap_or(' ');
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

fn mask_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (token, after) = rest.split_at(end);
        let mut t = token.to_string();
        if let Some(pos) = t.find("://") {
            let (head, tail) = t.split_at(pos + 3);
            let authority_end = tail.find(['/', '?', '#']).unwrap_or(tail.len());
            let tail = match tail[..authority_end].rfind('@') {
                Some(at) => format!("***@{}", &tail[at + 1..]),
                None => tail.to_string(),
            };
            t = format!("{head}{tail}");
        }
        if t.contains('/') {
            t = mask_xtream_path(&t);
        }
        out.push_str(&mask_query(&t));
        if after.is_empty() {
            break;
        }
        let ws_end = after.find(|c: char| !c.is_whitespace()).unwrap_or(after.len());
        out.push_str(&after[..ws_end]);
        rest = &after[ws_end..];
        if rest.is_empty() {
            break;
        }
    }
    out
}

/// Medidor compartilhado de uma transferência: bytes recebidos e tempo desde a abertura.
#[derive(Clone)]
pub struct TransferProbe {
    bytes: Arc<AtomicU64>,
    started: Instant,
    expected: Option<u64>,
}

impl TransferProbe {
    pub fn new(expected: Option<u64>) -> Self {
        Self { bytes: Arc::new(AtomicU64::new(0)), started: Instant::now(), expected }
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    /// Linha de diagnóstico para o fim da transferência (`ok` ou o tipo do erro).
    pub fn report(&self, what: &str, outcome: &str) -> String {
        let total = self.expected.map(|n| n.to_string()).unwrap_or_else(|| "?".into());
        format!(
            "{what}: resultado={outcome} bytes_lidos={} bytes_esperados={total} tempo_ms={}",
            self.bytes(),
            self.elapsed_ms()
        )
    }
}

/// Leitor que soma no [`TransferProbe`] os bytes recebidos.
pub struct CountingReader<R> {
    inner: R,
    probe: TransferProbe,
}

impl<R> CountingReader<R> {
    pub fn new(inner: R, probe: TransferProbe) -> Self {
        Self { inner, probe }
    }
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.probe.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascara_usuario_e_senha_de_urls() {
        let m = mask_credentials("falha em http://joao:s3nha@host.exemplo:8080/get.php?username=joao&password=x e depois https://a.b/c");
        assert!(!m.contains("joao:s3nha"), "{m}");
        assert!(m.contains("http://***@host.exemplo:8080/get.php"), "{m}");
        assert!(m.contains("https://a.b/c"), "{m}");
        assert!(m.contains("username=***&password=***"), "{m}");
        assert_eq!(mask_credentials("sem url"), "sem url");
        let x = mask_credentials("erro em http://h.exemplo:80/live/joao/s3nha/123.ts e /movie/joao/s3nha/9.mkv");
        assert!(!x.contains("joao") && !x.contains("s3nha"), "{x}");
        assert!(x.contains("/live/***/***/123.ts"), "{x}");
        let q = mask_credentials("falhou ?username=joao&password=s3nha&action=x ou password=abc");
        assert!(!q.contains("joao") && !q.contains("s3nha") && !q.contains("abc"), "{q}");
        assert!(q.contains("action=x"), "{q}");
        let k = mask_credentials("GET /x?api_key=ABC123&access_token=XYZ&a=1");
        assert!(!k.contains("ABC123") && !k.contains("XYZ") && k.contains("a=1"), "{k}");
        let j = mask_credentials(r#"corpo {"username":"joao","password": "s3\"nha","ok":true}"#);
        assert!(!j.contains("joao") && !j.contains("s3"), "{j}");
        assert!(j.contains(r#""ok":true"#), "{j}");
    }

    #[test]
    fn conta_bytes_e_descreve_sem_url() {
        let probe = TransferProbe::new(Some(10));
        let mut r = CountingReader::new(&b"abcdef"[..], probe.clone());
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(probe.bytes(), 6);
        let line = probe.report("m3u", "conexao_encerrada");
        assert!(line.contains("bytes_lidos=6"));
        assert!(line.contains("bytes_esperados=10"));
        assert!(!line.contains("http"));
    }
}
