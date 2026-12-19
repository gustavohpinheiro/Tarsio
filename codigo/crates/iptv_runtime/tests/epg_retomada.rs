//! Retomada do download do guia (Range/If-Range) depois de interrompido pela reprodução.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iptv_core::secrets::MemorySecretStore;
use iptv_net::NetConfig;
use iptv_runtime::{error::RuntimeError, Runtime};

const CHANNELS: usize = 3000;

fn civil(days: i64) -> (i64, i64, i64) {
    // Algoritmo de Howard Hinnant (dias desde 1970 para data civil).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn stamp(secs: i64) -> String {
    let (year, month, day) = civil(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!("{year:04}{month:02}{day:02}{:02}{:02}{:02} +0000", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn xml() -> Vec<u8> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    let mut out = String::from("<tv>");
    for index in 0..CHANNELS {
        out.push_str(&format!(
            "<channel id=\"c{index}\"><display-name>Canal {index}</display-name></channel><programme channel=\"c{index}\" start=\"{}\" stop=\"{}\"><title>Programa {index} {}</title></programme>",
            stamp(now - 300), stamp(now + 3300), "x".repeat(40)
        ));
    }
    out.push_str("</tv>");
    out.into_bytes()
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// Corpo que, na primeira conexão, para na metade até o teste liberar (simula o download em andamento).
struct Gated {
    data: Vec<u8>,
    pos: usize,
    stop_at: Option<usize>,
    gate: Arc<(Mutex<bool>, Condvar)>,
    reached: Arc<AtomicBool>,
}

impl Read for Gated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.data.len() { return Ok(0); }
        let mut end = (self.pos + 4096).min(self.data.len());
        if let Some(stop) = self.stop_at {
            if self.pos >= stop {
                self.reached.store(true, Ordering::SeqCst);
                let (lock, cvar) = &*self.gate;
                let mut open = lock.lock().unwrap();
                while !*open {
                    let (guard, timeout) = cvar.wait_timeout(open, Duration::from_secs(10)).unwrap();
                    open = guard;
                    if timeout.timed_out() { break; }
                }
                self.stop_at = None;
            } else {
                end = end.min(stop);
            }
        }
        let count = (end - self.pos).min(buf.len());
        buf[..count].copy_from_slice(&self.data[self.pos..self.pos + count]);
        self.pos += count;
        Ok(count)
    }
}

#[derive(Debug, Clone)]
struct Seen { range: Option<String>, if_range: Option<String>, status: u16, sent: usize }

struct Guide {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    gate: Arc<(Mutex<bool>, Condvar)>,
    reached: Arc<AtomicBool>,
    etag: Arc<Mutex<String>>,
    total: usize,
}

impl Guide {
    fn open_gate(&self) {
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
    }
}

#[derive(Clone, Copy, Default)]
struct Tweaks {
    /// Troca o `Content-Range` do 206 (resposta incoerente).
    content_range: Option<fn(usize, usize) -> String>,
    /// Anuncia `Content-Encoding` na resposta.
    content_encoding: Option<&'static str>,
}

fn start(body: Vec<u8>, honor_range: bool) -> Guide { start_with(body, honor_range, Tweaks::default()) }

fn start_with(body: Vec<u8>, honor_range: bool, tweaks: Tweaks) -> Guide {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/xmltv.php", server.server_addr().to_ip().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let reached = Arc::new(AtomicBool::new(false));
    let etag = Arc::new(Mutex::new("\"v1\"".to_string()));
    let total = body.len();
    let (seen2, gate2, reached2, etag2) = (Arc::clone(&seen), Arc::clone(&gate), Arc::clone(&reached), Arc::clone(&etag));
    thread::spawn(move || {
        let mut first = true;
        for request in server.incoming_requests() {
            let header = |name: &'static str| request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_string());
            let range = header("Range"); let if_range = header("If-Range");
            let current = etag2.lock().unwrap().clone();
            let from = match (&range, honor_range) {
                (Some(value), true) if if_range.as_deref().is_none_or(|v| v == current) => value.trim_start_matches("bytes=").trim_end_matches('-').parse::<usize>().unwrap_or(0),
                _ => 0,
            };
            let status: u16 = if from > 0 { 206 } else { 200 };
            let mut headers = vec![tiny_http::Header::from_bytes("ETag", current.as_str()).unwrap()];
            if status == 206 {
                let value = tweaks.content_range.map_or_else(|| format!("bytes {from}-{}/{}", body.len() - 1, body.len()), |make| make(from, body.len()));
                headers.push(tiny_http::Header::from_bytes("Content-Range", value).unwrap());
            }
            if let Some(encoding) = tweaks.content_encoding {
                headers.push(tiny_http::Header::from_bytes("Content-Encoding", encoding).unwrap());
            }
            let stop_at = if first { Some(body.len() / 2) } else { None };
            first = false;
            seen2.lock().unwrap().push(Seen { range, if_range, status, sent: body.len() - from });
            let reader = Gated { data: body.clone(), pos: from, stop_at, gate: Arc::clone(&gate2), reached: Arc::clone(&reached2) };
            let _ = request.respond(tiny_http::Response::new(tiny_http::StatusCode(status), headers, reader, Some(body.len() - from), None).with_chunked_threshold(usize::MAX));
        }
    });
    Guide { url, seen, gate, reached, etag, total }
}

fn runtime(dir: &std::path::Path) -> Runtime {
    Runtime::open(&Runtime::db_path_in(dir), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap()
}

/// Primeira tentativa: cancela no meio (como a reprodução faz) e devolve o que ficou guardado.
fn interrupted(rt: &Runtime, guide: &Guide, id: &str) {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker = { let rt = rt.clone(); let id = id.to_string(); let cancel = Arc::clone(&cancel); thread::spawn(move || rt.import_epg_source_blocking(&id, &cancel)) };
    for _ in 0..200 {
        if guide.reached.load(Ordering::SeqCst) { break; }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(guide.reached.load(Ordering::SeqCst), "o servidor não chegou à metade");
    thread::sleep(Duration::from_millis(200));
    cancel.store(true, Ordering::SeqCst);
    guide.open_gate();
    let outcome = worker.join().unwrap();
    assert!(matches!(outcome, Err(RuntimeError::Cancelled)), "{outcome:?}");
}

/// Mesmo nome de arquivo que o runtime usa (o id pode ter caracteres que não servem em nome de arquivo).
fn safe(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

fn partial_bytes(dir: &std::path::Path, id: &str) -> Option<u64> {
    let text = std::fs::read_to_string(dir.join(format!("epg_partial_{}.json", safe(id)))).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?.get("bytes")?.as_u64()
}

fn add(rt: &Runtime, url: &str) -> String {
    rt.write(|store| store.add_manual_epg_source("Guia", url).unwrap()).id
}

fn finish(rt: &Runtime, id: &str) -> u64 {
    rt.import_epg_source_blocking(id, &Arc::new(AtomicBool::new(false))).unwrap()
}

#[test]
fn retoma_com_206_e_so_baixa_o_resto() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), true);
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    let kept = partial_bytes(dir.path(), &id).expect("parcial guardado");
    assert!(kept > 0 && (kept as usize) < guide.total);
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    let seen = guide.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "uma conexão por tentativa: {seen:?}");
    assert_eq!(seen[1].range.as_deref(), Some(format!("bytes={kept}-").as_str()));
    assert_eq!(seen[1].if_range.as_deref(), Some("\"v1\""));
    assert_eq!(seen[1].status, 206);
    assert_eq!(seen[1].sent, guide.total - kept as usize);
    assert!(partial_bytes(dir.path(), &id).is_none(), "parcial apagado ao concluir");
    assert!(!dir.path().join(format!("epg_partial_{}.bin", safe(&id))).exists());
}

#[test]
fn servidor_que_ignora_a_faixa_responde_200_e_o_guia_recomeca_limpo() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), false);
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    assert!(partial_bytes(dir.path(), &id).is_some());
    assert_eq!(finish(&rt, &id), CHANNELS as u64, "sem canais duplicados");
    let seen = guide.seen.lock().unwrap().clone();
    assert!(seen[1].range.is_some());
    assert_eq!((seen[1].status, seen[1].sent), (200, guide.total));
    assert!(partial_bytes(dir.path(), &id).is_none());
}

#[test]
fn etag_mudado_manda_o_arquivo_novo_inteiro() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), true);
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    *guide.etag.lock().unwrap() = "\"v2\"".into();
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    let seen = guide.seen.lock().unwrap().clone();
    assert_eq!((seen[1].status, seen[1].sent), (200, guide.total));
    assert_eq!(seen[1].if_range.as_deref(), Some("\"v1\""));
}

#[test]
fn gzip_retoma_com_o_descompressor_alimentado_do_comeco() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let compressed = gzip(&xml());
    let guide = start(compressed, true);
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    let kept = partial_bytes(dir.path(), &id).expect("parcial guardado");
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    let seen = guide.seen.lock().unwrap().clone();
    assert_eq!((seen[1].status, seen[1].range.clone()), (206, Some(format!("bytes={kept}-"))));
}

#[test]
fn parcial_vencido_e_ignorado_e_apagado() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), true);
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    let path = dir.path().join(format!("epg_partial_{}.json", safe(&id)));
    let mut value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["saved_at"] = serde_json::json!(1);
    std::fs::write(&path, value.to_string()).unwrap();
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    let seen = guide.seen.lock().unwrap().clone();
    assert_eq!(seen[1].range, None);
    assert_eq!(seen[1].status, 200);
}

#[test]
fn o_json_do_parcial_nao_guarda_a_url_com_credenciais() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), true);
    let url = format!("{}?username=fulano&password=segredo", guide.url);
    let id = add(&rt, &url);
    interrupted(&rt, &guide, &id);
    let text = std::fs::read_to_string(dir.path().join(format!("epg_partial_{}.json", safe(&id)))).unwrap();
    assert!(!text.contains("segredo") && !text.contains("fulano") && !text.contains("127.0.0.1"), "{text}");
    // E o validador e o tamanho da primeira resposta voltam depois da retomada: o próximo refresh vê o guia igual.
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    let seen = guide.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[2].range, None);
}

#[test]
fn content_range_incompleto_ou_com_inicio_errado_e_erro_e_descarta_o_parcial() {
    let cases: [fn(usize, usize) -> String; 3] = [
        |from, total| format!("bytes {from}-{}/{total}", total - 2),
        |from, total| format!("bytes {from}-{}/{}", total - 1, total + 7),
        |from, total| format!("bytes {}-{}/{total}", from + 5, total - 1),
    ];
    for content_range in cases {
        let dir = tempfile::tempdir().unwrap();
        let rt = runtime(dir.path());
        let guide = start_with(xml(), true, Tweaks { content_range: Some(content_range), ..Tweaks::default() });
        let id = add(&rt, &guide.url);
        interrupted(&rt, &guide, &id);
        let failed = rt.import_epg_source_blocking(&id, &Arc::new(AtomicBool::new(false)));
        assert!(failed.is_err(), "faixa incoerente não pode virar guia");
        assert!(rt.read(|store| store.epg_source(&id).unwrap().unwrap()).programme_count == 0, "nada publicado");
        assert!(partial_bytes(dir.path(), &id).is_none());
        assert!(!dir.path().join(format!("epg_partial_{}.bin", safe(&id))).exists());
        // Na próxima vez recomeça limpo e completo.
        assert_eq!(finish(&rt, &id), CHANNELS as u64);
        assert_eq!(guide.seen.lock().unwrap()[2].range, None);
    }
}

#[test]
fn resposta_com_content_encoding_nao_guarda_parcial() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start_with(gzip(&xml()), true, Tweaks { content_encoding: Some("gzip"), ..Tweaks::default() });
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    assert!(partial_bytes(dir.path(), &id).is_none(), "offsets de corpo decodificado não servem para Range");
    assert!(!dir.path().join(format!("epg_partial_{}.bin", safe(&id))).exists());
}

#[test]
fn fonte_marcada_como_sem_faixa_nao_guarda_nem_le_parcial() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), true);
    let id = add(&rt, &guide.url);
    iptv_runtime::epg_partial::mark_no_range(dir.path(), &id, &guide.url, SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64);
    interrupted(&rt, &guide, &id);
    assert!(partial_bytes(dir.path(), &id).is_none());
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    assert_eq!(guide.seen.lock().unwrap()[1].range, None);
}

#[test]
fn servidor_que_ignora_a_faixa_no_mesmo_arquivo_vira_sem_faixa() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let guide = start(xml(), false);
    let id = add(&rt, &guide.url);
    interrupted(&rt, &guide, &id);
    assert_eq!(finish(&rt, &id), CHANNELS as u64);
    assert!(dir.path().join(format!("epg_partial_{}.norange", safe(&id))).exists());
}
