// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Parcial do download do guia XMLTV, guardado em arquivo para a retomada por `Range`/`If-Range`.
//!
//! Os bytes crus (gzip continua gzip) vão para `epg_partial_<fonte>.bin` enquanto o parser lê o fluxo; um
//! `epg_partial_<fonte>.json` ao lado guarda o validador (ETag ou Last-Modified da primeira resposta), a
//! impressão da URL (nunca a URL, que pode ter credenciais), o tamanho e a hora. Ao retomar, o arquivo vira o
//! começo do fluxo (`File::take(n).chain(resto da rede)`): o descompressor e o parser leem tudo como se fosse um
//! download só, sem guardar o guia na memória e sem segunda conexão.

use iptv_net::RemoteMeta;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Acima disto o parcial deixa de ser guardado (espaço da TV) e a retomada some.
pub const MAX_BYTES: u64 = 96 * 1024 * 1024;
/// Idade máxima de um parcial: depois disso o guia provavelmente já mudou no provedor.
pub const MAX_AGE_SECS: i64 = 8 * 3600;

/// O que o `.json` ao lado do parcial guarda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialInfo {
    pub url_fingerprint: String,
    pub bytes: u64,
    pub saved_at: i64,
    /// Metadados HTTP da primeira resposta (o que vale para o guia inteiro, não o da resposta 206).
    pub http: RemoteMeta,
}

impl PartialInfo {
    /// Validador para `If-Range`: ETag forte, senão Last-Modified. ETag fraco (`W/`) nunca serve.
    pub fn validator(&self) -> Option<&str> { strong_validator(&self.http) }
}

/// ETag forte, senão Last-Modified; `None` quando só há ETag fraco ou nada (sem validador forte não há retomada).
pub fn strong_validator(http: &RemoteMeta) -> Option<&str> {
    http.etag.as_deref().filter(|etag| !etag.trim_start().starts_with("W/")).or(http.last_modified.as_deref())
}

fn safe(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

fn bin_path(dir: &Path, id: &str) -> PathBuf { dir.join(format!("epg_partial_{}.bin", safe(id))) }
fn info_path(dir: &Path, id: &str) -> PathBuf { dir.join(format!("epg_partial_{}.json", safe(id))) }

/// Impressão estável (FNV-1a 64) da URL: só para saber se é a mesma, não para segurança.
pub fn fingerprint(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn clear(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(bin_path(dir, id));
    let _ = std::fs::remove_file(info_path(dir, id));
}

fn read_info(dir: &Path, id: &str) -> Option<PartialInfo> {
    let text = std::fs::read_to_string(info_path(dir, id)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(PartialInfo {
        url_fingerprint: value.get("url")?.as_str()?.to_string(),
        bytes: value.get("bytes")?.as_u64()?,
        saved_at: value.get("saved_at")?.as_i64()?,
        http: serde_json::from_value(value.get("http")?.clone()).ok()?,
    })
}

fn write_info(dir: &Path, id: &str, info: &PartialInfo) -> std::io::Result<()> {
    let value = serde_json::json!({
        "url": info.url_fingerprint, "bytes": info.bytes, "saved_at": info.saved_at,
        "http": serde_json::to_value(&info.http).unwrap_or(serde_json::Value::Null),
    });
    std::fs::write(info_path(dir, id), value.to_string())
}

/// Parcial válido (mesma URL, com validador, dentro da idade e com o arquivo íntegro), ou `None`
/// (e o que sobrou em disco é apagado). O arquivo é truncado ao tamanho registrado.
pub fn load(dir: &Path, id: &str, url: &str, now: i64) -> Option<PartialInfo> {
    let info = read_info(dir, id);
    let valid = info.as_ref().filter(|info| {
        info.url_fingerprint == fingerprint(url)
            && info.validator().is_some()
            && info.bytes > 0
            && info.bytes <= MAX_BYTES
            && info.saved_at <= now + 60
            && now - info.saved_at <= MAX_AGE_SECS
            && std::fs::metadata(bin_path(dir, id)).map(|m| m.len() >= info.bytes).unwrap_or(false)
    });
    match valid {
        Some(info) => {
            let truncated = OpenOptions::new().write(true).open(bin_path(dir, id)).and_then(|f| f.set_len(info.bytes));
            if truncated.is_ok() { return Some(info.clone()); }
            clear(dir, id);
            None
        }
        None => { clear(dir, id); None }
    }
}

/// Apaga parciais de fontes removidas ou vencidos. Nunca apaga um `.bin` recente só por não ter `.json`: ele pode ser
/// o download em andamento de outra fonte (o `.json` só é gravado ao fim). A idade vem do `.json` quando existe,
/// senão da data de modificação do arquivo.
pub fn sweep(dir: &Path, live_ids: &[String], now: i64) {
    let live: Vec<String> = live_ids.iter().map(|id| safe(id)).collect();
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix("epg_partial_") else { continue };
        let Some(id) = [".bin", ".json", ".norange"].iter().find_map(|suffix| rest.strip_suffix(suffix)) else { continue };
        let modified = entry.metadata().and_then(|m| m.modified()).ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|age| age.as_secs() as i64);
        let saved_at = read_info(dir, id).map(|info| info.saved_at).or(modified);
        // O `.norange` vale 7 dias; parcial e metadados, 8 h.
        let max_age = if name.ends_with(".norange") { NO_RANGE_TTL_SECS } else { MAX_AGE_SECS };
        let saved_at = if name.ends_with(".norange") { modified } else { saved_at };
        let expired = saved_at.is_none_or(|at| now - at > max_age);
        if !live.iter().any(|known| known == id) || expired {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn norange_path(dir: &Path, id: &str) -> PathBuf { dir.join(format!("epg_partial_{}.norange", safe(id))) }

/// Lembra que o servidor desta fonte ignora `Range` (responde 200 ao mesmo arquivo): não se guarda parcial nela.
pub fn mark_no_range(dir: &Path, id: &str, url: &str, now: i64) {
    let _ = std::fs::write(norange_path(dir, id), serde_json::json!({ "url": fingerprint(url), "at": now }).to_string());
}

pub fn is_no_range(dir: &Path, id: &str, url: &str, now: i64) -> bool {
    let Ok(text) = std::fs::read_to_string(norange_path(dir, id)) else { return false };
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let current = value.get("url").and_then(|v| v.as_str()) == Some(fingerprint(url).as_str())
        && value.get("at").and_then(|v| v.as_i64()).is_some_and(|at| now - at <= NO_RANGE_TTL_SECS);
    if !current { let _ = std::fs::remove_file(norange_path(dir, id)); }
    current
}

/// Duração da lembrança de que o servidor ignora `Range`.
pub const NO_RANGE_TTL_SECS: i64 = 7 * 86_400;

/// Trava por fonte: dois downloads da mesma fonte nunca escrevem no mesmo `.bin` ao mesmo tempo
/// (o runtime cancela o job antigo sem esperar que ele termine).
#[derive(Default)]
pub struct SourceLocks {
    held: Mutex<HashSet<String>>,
    released: Condvar,
}

pub struct SourceGuard {
    locks: Arc<SourceLocks>,
    id: String,
}

impl SourceLocks {
    /// Espera a fonte ficar livre (até `max_wait`), ou desiste se `cancel` for acionado. `None` = não obteve.
    pub fn acquire(self: &Arc<Self>, id: &str, cancel: &AtomicBool, max_wait: Duration) -> Option<SourceGuard> {
        let started = std::time::Instant::now();
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        while held.contains(id) {
            if cancel.load(Ordering::Relaxed) || started.elapsed() >= max_wait { return None; }
            held = self.released.wait_timeout(held, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
        held.insert(id.to_string());
        Some(SourceGuard { locks: Arc::clone(self), id: id.to_string() })
    }
}

impl Drop for SourceGuard {
    fn drop(&mut self) {
        self.locks.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
        self.locks.released.notify_all();
    }
}

/// Começo do fluxo: os `bytes` já guardados.
pub fn prefix_reader(dir: &Path, id: &str, bytes: u64) -> std::io::Result<impl Read + Send> {
    Ok(File::open(bin_path(dir, id))?.take(bytes))
}

struct TeeState {
    file: Option<BufWriter<File>>,
    /// Bytes entregues ao arquivo (incluindo o prefixo antigo, no caso de retomada).
    bytes: u64,
    /// Bytes que passaram pelo leitor (mais o prefixo antigo), tenham ou não ido para o arquivo.
    seen: u64,
    /// O leitor de baixo (a rede) devolveu erro: o que veio até aqui continua válido para a retomada.
    network_failed: bool,
    /// O leitor de baixo chegou ao fim (EOF).
    eof: bool,
}

fn state(shared: &Mutex<TeeState>) -> MutexGuard<'_, TeeState> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// Leitor que copia para o arquivo do parcial tudo o que passa.
pub struct Tee<R> {
    inner: R,
    shared: Arc<Mutex<TeeState>>,
}

/// Fim da gravação (chamado pelo dono, qualquer que seja o desfecho do download).
pub struct TeeHandle {
    dir: PathBuf,
    id: String,
    url_fingerprint: String,
    http: RemoteMeta,
    shared: Arc<Mutex<TeeState>>,
    /// Retomada: bytes que o parcial já tinha e a hora em que ele foi criado/estendido pela última vez.
    resumed: Option<(u64, i64)>,
}

/// Começa a guardar `reader`. Com `resume_from = Some(n)` acrescenta ao arquivo existente (já com `n` bytes);
/// senão recomeça o arquivo. `None` quando não há como retomar depois (sem validador, tamanho acima do limite ou
/// disco indisponível): devolve o leitor intacto em `Err` e o download segue normalmente, sem parcial.
pub fn tee<R: Read>(dir: &Path, id: &str, url: &str, http: &RemoteMeta, resume_from: Option<u64>, reader: R) -> Result<(Tee<R>, TeeHandle), R> {
    if strong_validator(http).is_none() || http.length.is_some_and(|length| length > MAX_BYTES) {
        clear(dir, id);
        return Err(reader);
    }
    // A validade (8 h) conta de quando o parcial foi criado ou ganhou bytes novos, não de cada falha: guarda-se a hora anterior.
    let resumed = resume_from.map(|bytes| (bytes, read_info(dir, id).map_or(i64::MAX, |info| info.saved_at)));
    let opened = match resume_from {
        Some(_) => OpenOptions::new().append(true).open(bin_path(dir, id)),
        None => { clear(dir, id); File::create(bin_path(dir, id)) }
    };
    let Ok(file) = opened else { clear(dir, id); return Err(reader) };
    let shared = Arc::new(Mutex::new(TeeState { file: Some(BufWriter::with_capacity(64 * 1024, file)), bytes: resume_from.unwrap_or(0), seen: resume_from.unwrap_or(0), network_failed: false, eof: false }));
    let handle = TeeHandle { dir: dir.to_path_buf(), id: id.to_string(), url_fingerprint: fingerprint(url), http: http.clone(), shared: Arc::clone(&shared), resumed };
    Ok((Tee { inner: reader, shared }, handle))
}

impl<R: Read> Read for Tee<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = match self.inner.read(buf) {
            Ok(count) => { if count == 0 { state(&self.shared).eof = true; } count }
            Err(error) => { state(&self.shared).network_failed = true; return Err(error); }
        };
        if count > 0 {
            let mut st = state(&self.shared);
            st.seen += count as u64;
            if st.bytes + count as u64 > MAX_BYTES {
                st.file = None;
            } else if let Some(file) = st.file.as_mut() {
                // Falha de disco: o download segue, só deixa de guardar.
                if file.write_all(&buf[..count]).is_err() { st.file = None; } else { st.bytes += count as u64; }
            }
        }
        Ok(count)
    }
}

impl TeeHandle {
    /// Total de bytes do documento já lidos nesta tentativa (prefixo reaproveitado incluído).
    pub fn seen_bytes(&self) -> u64 { state(&self.shared).seen }

    /// A leitura da rede falhou no meio do corpo (queda, tempo esgotado): o parcial vale para retomar.
    pub fn network_failed(&self) -> bool { state(&self.shared).network_failed }

    /// O corpo acabou (EOF) antes do tamanho anunciado: conexão caída sem erro. Um erro de XML no meio do corpo
    /// não é isso (o leitor nem chegou ao fim).
    pub fn ended_early(&self, total: u64) -> bool {
        let st = state(&self.shared);
        st.eof && st.seen < total
    }

    /// Termina: com `keep` o parcial fica pronto para a retomada; sem ele (download concluído ou erro que a
    /// retomada não resolve) tudo é apagado.
    pub fn finish(self, keep: bool, now: i64) {
        let (flushed, bytes) = {
            let mut st = state(&self.shared);
            let ok = st.file.as_mut().map(|file| file.flush().is_ok()).unwrap_or(false);
            st.file = None;
            (ok, st.bytes)
        };
        if !keep || !flushed || bytes == 0 {
            clear(&self.dir, &self.id);
            return;
        }
        // Sem bytes novos (a retomada falhou antes de receber algo) a hora de criação/extensão não muda.
        let saved_at = match self.resumed {
            Some((previous_bytes, previous_at)) if bytes <= previous_bytes && previous_at != i64::MAX => previous_at,
            _ => now,
        };
        let info = PartialInfo { url_fingerprint: self.url_fingerprint, bytes, saved_at, http: self.http };
        if write_info(&self.dir, &self.id, &info).is_err() { clear(&self.dir, &self.id); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http() -> RemoteMeta { RemoteMeta { etag: Some("\"v1\"".into()), last_modified: None, length: Some(10) } }

    #[test]
    fn guarda_retoma_e_valida_idade_url_e_tamanho() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://guia.invalid/xmltv.php";
        let (mut reader, handle) = tee(dir.path(), "fonte-1", url, &http(), None, &b"abcdef"[..]).ok().unwrap();
        let mut sink = Vec::new();
        reader.read_to_end(&mut sink).unwrap();
        handle.finish(true, 1000);
        let info = load(dir.path(), "fonte-1", url, 1000 + 60).unwrap();
        assert_eq!(info.bytes, 6);
        assert_eq!(info.validator(), Some("\"v1\""));
        let mut prefix = String::new();
        prefix_reader(dir.path(), "fonte-1", info.bytes).unwrap().read_to_string(&mut prefix).unwrap();
        assert_eq!(prefix, "abcdef");
        // Acrescentar o resto ao mesmo arquivo.
        let (mut rest, handle) = tee(dir.path(), "fonte-1", url, &http(), Some(6), &b"ghij"[..]).ok().unwrap();
        rest.read_to_end(&mut sink).unwrap();
        handle.finish(true, 1100);
        assert_eq!(load(dir.path(), "fonte-1", url, 1200).unwrap().bytes, 10);
        // Outra URL e idade vencida apagam.
        assert!(load(dir.path(), "fonte-1", "http://outra.invalid/", 1200).is_none());
        assert!(!bin_path(dir.path(), "fonte-1").exists());
        let (mut reader, handle) = tee(dir.path(), "fonte-1", url, &http(), None, &b"abc"[..]).ok().unwrap();
        reader.read_to_end(&mut sink).unwrap();
        handle.finish(true, 1000);
        assert!(load(dir.path(), "fonte-1", url, 1000 + MAX_AGE_SECS + 1).is_none());
        assert!(!info_path(dir.path(), "fonte-1").exists());
    }

    #[test]
    fn falha_sem_bytes_novos_nao_renova_a_validade_de_8_horas() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://guia.invalid/xmltv.php";
        let (mut reader, handle) = tee(dir.path(), "f", url, &http(), None, &b"abc"[..]).ok().unwrap();
        reader.read_to_end(&mut Vec::new()).unwrap();
        handle.finish(true, 1000);
        // Três retomadas que falham sem receber nada, de 3 em 3 horas: a hora de criação continua a original.
        let mut now = 1000;
        for _ in 0..2 {
            now += 3 * 3600;
            let info = load(dir.path(), "f", url, now).expect("ainda válido");
            let (mut rest, handle) = tee(dir.path(), "f", url, &http(), Some(info.bytes), &b""[..]).ok().unwrap();
            rest.read_to_end(&mut Vec::new()).unwrap();
            handle.finish(true, now);
            assert_eq!(read_info(dir.path(), "f").unwrap().saved_at, 1000, "falha sem bytes novos mantém a hora de criação");
        }
        // 9 h depois da criação (3 falhas de 3 h): vencido, mesmo com falhas recentes.
        assert!(load(dir.path(), "f", url, 1000 + 9 * 3600).is_none());
        assert!(!bin_path(dir.path(), "f").exists());
    }

    #[test]
    fn retomada_que_recebe_bytes_novos_renova_a_validade() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://guia.invalid/xmltv.php";
        let (mut reader, handle) = tee(dir.path(), "f", url, &http(), None, &b"abc"[..]).ok().unwrap();
        reader.read_to_end(&mut Vec::new()).unwrap();
        handle.finish(true, 1000);
        let now = 1000 + 7 * 3600;
        let info = load(dir.path(), "f", url, now).unwrap();
        let (mut rest, handle) = tee(dir.path(), "f", url, &http(), Some(info.bytes), &b"de"[..]).ok().unwrap();
        rest.read_to_end(&mut Vec::new()).unwrap();
        handle.finish(true, now);
        let info = read_info(dir.path(), "f").unwrap();
        assert_eq!((info.bytes, info.saved_at), (5, now));
        assert!(load(dir.path(), "f", url, now + 7 * 3600).is_some(), "estendido com bytes novos: 8 h novas");
    }

    #[test]
    fn sem_validador_ou_sem_keep_nao_deixa_nada() {
        let dir = tempfile::tempdir().unwrap();
        let none = RemoteMeta::default();
        assert!(tee(dir.path(), "a", "u", &none, None, &b"x"[..]).is_err());
        let (mut reader, handle) = tee(dir.path(), "a", "u", &http(), None, &b"xyz"[..]).ok().unwrap();
        reader.read_to_end(&mut Vec::new()).unwrap();
        handle.finish(false, 1);
        assert!(!bin_path(dir.path(), "a").exists() && !info_path(dir.path(), "a").exists());
    }

    #[test]
    fn varredura_apaga_de_fonte_removida_e_vencido() {
        let dir = tempfile::tempdir().unwrap();
        for id in ["vivo", "velho", "removido"] {
            let (mut reader, handle) = tee(dir.path(), id, "u", &http(), None, &b"xyz"[..]).ok().unwrap();
            reader.read_to_end(&mut Vec::new()).unwrap();
            handle.finish(true, if id == "velho" { 0 } else { 100_000 });
        }
        sweep(dir.path(), &["vivo".to_string(), "velho".to_string()], 100_000);
        assert!(bin_path(dir.path(), "vivo").exists());
        assert!(!bin_path(dir.path(), "velho").exists());
        assert!(!bin_path(dir.path(), "removido").exists());
    }

    #[test]
    fn varredura_preserva_bin_recente_sem_json_de_fonte_viva() {
        let dir = tempfile::tempdir().unwrap();
        // Download em andamento de outra fonte: `.bin` novo e ainda sem `.json`.
        std::fs::write(bin_path(dir.path(), "outra"), b"abc").unwrap();
        std::fs::write(bin_path(dir.path(), "removida"), b"abc").unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        sweep(dir.path(), &["outra".to_string()], now);
        assert!(bin_path(dir.path(), "outra").exists());
        assert!(!bin_path(dir.path(), "removida").exists());
        // Só com idade do arquivo acima do limite o `.bin` solto de fonte viva sai.
        sweep(dir.path(), &["outra".to_string()], now + MAX_AGE_SECS + 120);
        assert!(!bin_path(dir.path(), "outra").exists());
    }

    #[test]
    fn trava_por_fonte_espera_o_job_antigo_e_respeita_cancelamento() {
        let locks = Arc::new(SourceLocks::default());
        let never = AtomicBool::new(false);
        let first = locks.acquire("a", &never, Duration::from_secs(1)).unwrap();
        assert!(locks.acquire("b", &never, Duration::from_secs(1)).is_some(), "outra fonte não espera");
        let cancelled = AtomicBool::new(true);
        assert!(locks.acquire("a", &cancelled, Duration::from_secs(1)).is_none());
        let waiter = { let locks = Arc::clone(&locks); std::thread::spawn(move || locks.acquire("a", &AtomicBool::new(false), Duration::from_secs(5)).is_some()) };
        std::thread::sleep(Duration::from_millis(150));
        drop(first);
        assert!(waiter.join().unwrap());
    }

    #[test]
    fn marca_de_sem_faixa_vale_para_a_url_e_expira() {
        let dir = tempfile::tempdir().unwrap();
        mark_no_range(dir.path(), "a", "http://x/", 100);
        assert!(is_no_range(dir.path(), "a", "http://x/", 200));
        assert!(!is_no_range(dir.path(), "a", "http://y/", 200));
        mark_no_range(dir.path(), "a", "http://x/", 100);
        assert!(!is_no_range(dir.path(), "a", "http://x/", 100 + NO_RANGE_TTL_SECS + 1));
    }

    #[test]
    fn varredura_mantem_norange_por_sete_dias_e_nao_trata_etag_fraco_como_validador() {
        let dir = tempfile::tempdir().unwrap();
        mark_no_range(dir.path(), "a", "u", 0);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        // Arquivo recém-criado: com 9 h de "agora" ainda existe (vale 7 dias), com 8 dias some.
        sweep(dir.path(), &["a".to_string()], now + 9 * 3600);
        assert!(norange_path(dir.path(), "a").exists());
        sweep(dir.path(), &["a".to_string()], now + 8 * 86_400);
        assert!(!norange_path(dir.path(), "a").exists());
        let weak = RemoteMeta { etag: Some("W/\"x\"".into()), last_modified: None, length: Some(1) };
        assert_eq!(strong_validator(&weak), None);
        let both = RemoteMeta { etag: Some("W/\"x\"".into()), last_modified: Some("data".into()), length: Some(1) };
        assert_eq!(strong_validator(&both), Some("data"));
    }
}
