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

fn mask_query(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else { return url.to_string() };
    let masked: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((k, _)) if ["username", "password", "user", "pass", "pwd", "token"].contains(&k.to_ascii_lowercase().as_str()) => format!("{k}=***"),
            _ => pair.to_string(),
        })
        .collect();
    format!("{base}?{}", masked.join("&"))
}

/// Esconde `usuário:senha@` de qualquer endereço dentro do texto (defesa extra: as linhas de
/// diagnóstico já não levam URL).
pub fn mask_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("://") {
        let (head, tail) = rest.split_at(pos + 3);
        out.push_str(head);
        let end = tail.find(|c: char| c.is_whitespace() || c == '"' || c == '\'').unwrap_or(tail.len());
        let (url, after) = tail.split_at(end);
        let authority_end = url.find(['/', '?', '#']).unwrap_or(url.len());
        let url = match url[..authority_end].rfind('@') {
            Some(at) => format!("***@{}", &url[at + 1..]),
            None => url.to_string(),
        };
        out.push_str(&mask_query(&url));
        rest = after;
    }
    out.push_str(rest);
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
