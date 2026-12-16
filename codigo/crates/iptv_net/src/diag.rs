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
        hook(message);
    }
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
