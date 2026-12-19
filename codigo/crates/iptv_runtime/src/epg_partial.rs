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
use std::sync::{Arc, Mutex, MutexGuard};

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
    /// Validador para `If-Range`: ETag, senão Last-Modified.
    pub fn validator(&self) -> Option<&str> {
        self.http.etag.as_deref().or(self.http.last_modified.as_deref())
    }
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

/// Apaga parciais vencidos ou de fontes que não existem mais.
pub fn sweep(dir: &Path, live_ids: &[String], now: i64) {
    let live: Vec<String> = live_ids.iter().map(|id| safe(id)).collect();
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix("epg_partial_") else { continue };
        let Some(id) = rest.strip_suffix(".bin").or_else(|| rest.strip_suffix(".json")) else { continue };
        let expired = read_info(dir, id).map(|info| now - info.saved_at > MAX_AGE_SECS).unwrap_or(true);
        if !live.iter().any(|known| known == id) || expired {
            let _ = std::fs::remove_file(bin_path(dir, id));
            let _ = std::fs::remove_file(info_path(dir, id));
        }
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
}

/// Começa a guardar `reader`. Com `resume_from = Some(n)` acrescenta ao arquivo existente (já com `n` bytes);
/// senão recomeça o arquivo. `None` quando não há como retomar depois (sem validador, tamanho acima do limite ou
/// disco indisponível): devolve o leitor intacto em `Err` e o download segue normalmente, sem parcial.
pub fn tee<R: Read>(dir: &Path, id: &str, url: &str, http: &RemoteMeta, resume_from: Option<u64>, reader: R) -> Result<(Tee<R>, TeeHandle), R> {
    let has_validator = http.etag.is_some() || http.last_modified.is_some();
    if !has_validator || http.length.is_some_and(|length| length > MAX_BYTES) {
        clear(dir, id);
        return Err(reader);
    }
    let opened = match resume_from {
        Some(_) => OpenOptions::new().append(true).open(bin_path(dir, id)),
        None => { clear(dir, id); File::create(bin_path(dir, id)) }
    };
    let Ok(file) = opened else { clear(dir, id); return Err(reader) };
    let shared = Arc::new(Mutex::new(TeeState { file: Some(BufWriter::with_capacity(64 * 1024, file)), bytes: resume_from.unwrap_or(0) }));
    let handle = TeeHandle { dir: dir.to_path_buf(), id: id.to_string(), url_fingerprint: fingerprint(url), http: http.clone(), shared: Arc::clone(&shared) };
    Ok((Tee { inner: reader, shared }, handle))
}

impl<R: Read> Read for Tee<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buf)?;
        if count > 0 {
            let mut st = state(&self.shared);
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
        let info = PartialInfo { url_fingerprint: self.url_fingerprint, bytes, saved_at: now, http: self.http };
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
}
