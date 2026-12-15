use std::sync::{Arc, Mutex};
use std::sync::atomic::AtomicBool;
use iptv_net::{HttpClient, NetConfig};
use iptv_net::imdb::download_resumable;

#[test]
fn retoma_arquivo_no_primeiro_byte_que_falta() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/data", server.server_addr().to_ip().unwrap().port());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let handle = std::thread::spawn(move || {
        let req = server.recv().unwrap();
        let range = req.headers().iter().find(|h| h.field.equiv("Range")).unwrap().value.to_string();
        let validator = req.headers().iter().find(|h| h.field.equiv("If-Range")).unwrap().value.to_string();
        seen.lock().unwrap().push((range, validator));
        let headers = [
            tiny_http::Header::from_bytes("ETag", "\"v1\"").unwrap(),
            tiny_http::Header::from_bytes("Content-Range", "bytes 3-5/6").unwrap(),
        ];
        let _ = req.respond(tiny_http::Response::from_data(b"def".to_vec()).with_status_code(206).with_header(headers[0].clone()).with_header(headers[1].clone()));
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.gz");
    std::fs::write(&path, b"abc").unwrap();
    std::fs::write(path.with_extension("resume.json"), serde_json::to_vec(&serde_json::json!({"url":url,"validator":"\"v1\"","total":6})).unwrap()).unwrap();
    let mut client = HttpClient::new(&[], NetConfig::default());
    client.allow_host("127.0.0.1");
    download_resumable(&client, &url, &path, &AtomicBool::new(false), None, &mut |_, _| {}).unwrap();
    handle.join().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"abcdef");
    assert_eq!(*calls.lock().unwrap(), vec![("bytes=3-".into(), "\"v1\"".into())]);
}

#[test]
fn servidor_que_mudou_a_versao_nao_mistura_arquivos() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/data", server.server_addr().to_ip().unwrap().port());
    let handle = std::thread::spawn(move || {
        for _ in 0..2 {
            let req = server.recv().unwrap();
            let h = tiny_http::Header::from_bytes("ETag", "\"v2\"").unwrap();
            let _ = req.respond(tiny_http::Response::from_data(b"novo".to_vec()).with_header(h));
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.gz");
    std::fs::write(&path, b"vel").unwrap();
    std::fs::write(path.with_extension("resume.json"), serde_json::to_vec(&serde_json::json!({"url":url,"validator":"\"v1\"","total":10})).unwrap()).unwrap();
    let mut client = HttpClient::new(&[], NetConfig::default()); client.allow_host("127.0.0.1");
    download_resumable(&client, &url, &path, &AtomicBool::new(false), None, &mut |_, _| {}).unwrap();
    handle.join().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"novo");
}

#[test]
fn cancelamento_guarda_progresso_e_reabertura_retoma() {
    use std::sync::atomic::Ordering;
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/data", server.server_addr().to_ip().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let observed = seen.clone();
    let bytes = Arc::new(vec![42u8; 2_000_000]);
    let data = bytes.clone();
    let handle = std::thread::spawn(move || {
        for req in server.incoming_requests().take(2) {
            let range = req.headers().iter().find(|h| h.field.equiv("Range")).unwrap().value.to_string();
            let start: usize = range.trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap();
            observed.lock().unwrap().push(start);
            let etag = tiny_http::Header::from_bytes("ETag", "\"v1\"").unwrap();
            let content = tiny_http::Header::from_bytes("Content-Range", format!("bytes {start}-{}/{}", data.len()-1, data.len())).unwrap();
            let _ = req.respond(tiny_http::Response::from_data(data[start..].to_vec()).with_status_code(206).with_header(etag).with_header(content));
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.gz");
    let mut client = HttpClient::new(&[], NetConfig::default()); client.allow_host("127.0.0.1");
    let cancel = AtomicBool::new(false);
    assert!(download_resumable(&client, &url, &path, &cancel, None, &mut |_, _| cancel.store(true, Ordering::Relaxed)).is_err());
    let saved = std::fs::metadata(&path).unwrap().len();
    assert!(saved > 0 && saved < bytes.len() as u64);
    cancel.store(false, Ordering::Relaxed);
    download_resumable(&client, &url, &path, &cancel, None, &mut |_, _| {}).unwrap();
    handle.join().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![0, saved as usize]);
    assert_eq!(std::fs::read(path).unwrap(), *bytes);
}

#[test]
fn arquivo_completo_valida_com_sonda_de_um_byte() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/data", server.server_addr().to_ip().unwrap().port());
    let handle = std::thread::spawn(move || {
        let req = server.recv().unwrap();
        assert_eq!(req.headers().iter().find(|h| h.field.equiv("Range")).unwrap().value.as_str(), "bytes=0-0");
        let etag = tiny_http::Header::from_bytes("ETag", "\"v1\"").unwrap();
        let content = tiny_http::Header::from_bytes("Content-Range", "bytes 0-0/6").unwrap();
        let _ = req.respond(tiny_http::Response::from_data(b"a".to_vec()).with_status_code(206).with_header(etag).with_header(content));
    });
    let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("notes.gz");
    std::fs::write(&path, b"abcdef").unwrap();
    std::fs::write(path.with_extension("resume.json"), serde_json::to_vec(&serde_json::json!({"url":url,"validator":"\"v1\"","total":6})).unwrap()).unwrap();
    let mut client = HttpClient::new(&[], NetConfig::default()); client.allow_host("127.0.0.1");
    download_resumable(&client, &url, &path, &AtomicBool::new(false), None, &mut |_, _| {}).unwrap();
    handle.join().unwrap(); assert_eq!(std::fs::read(path).unwrap(), b"abcdef");
}
