// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Falhas de transporte reproduzidas sem servidor ou dependência externa.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use iptv_core::model::{Source, SourceKind};
use iptv_net::{Fetched, HttpClient, NetConfig, NetError, RequestOpts};

fn source(url: String) -> Source {
    Source {
        id: "falhas".into(),
        name: "Teste".into(),
        kind: SourceKind::M3uUrl,
        url,
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

fn server(reply: &'static [u8], pause: Duration) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let _ = socket.read(&mut [0; 2048]);
        let _ = socket.write_all(reply);
        thread::sleep(pause);
    });
    (url, handle)
}

fn client(url: &str) -> HttpClient {
    HttpClient::new(
        &[source(url.into())],
        NetConfig {
            timeout: Duration::from_millis(1500),
            connect_timeout: Duration::from_millis(1500),
            ..NetConfig::default()
        },
    )
}

#[test]
fn corpo_truncado_nao_e_publicado() {
    let (url, handle) = server(
        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n#EXTM3U\n",
        Duration::ZERO,
    );
    assert!(client(&url).fetch_m3u(&source(url.clone())).is_err());
    handle.join().unwrap();
}

#[test]
fn interrupcao_apos_primeiros_bytes_retorna_erro() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let (received, close) = std::sync::mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        // O fechamento ocorre com parte do pedido ainda não lida.
        socket.read_exact(&mut [0; 1]).unwrap();
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n#EXTM3U\n").unwrap();
        close.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig { timeout: Duration::from_secs(2), ..NetConfig::default() });
    let mut reader = http.fetch_xmltv(&url).unwrap();
    let mut first = [0; 8]; reader.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"#EXTM3U\n");
    received.send(()).unwrap();
    assert!(reader.read_to_end(&mut Vec::new()).is_err());
    handle.join().unwrap();
}

#[cfg(windows)]
#[test]
fn reset_tcp_apos_primeiros_bytes_retorna_erro() {
    use std::os::windows::io::AsRawSocket;
    #[repr(C)]
    struct Linger { enabled: u16, seconds: u16 }
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(socket: usize, level: i32, option: i32, value: *const u8, len: i32) -> i32;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let (received, close) = std::sync::mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = Vec::new(); let mut block = [0; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            let n = socket.read(&mut block).unwrap(); assert_ne!(n, 0);
            request.extend_from_slice(&block[..n]);
        }
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n#EXTM3U\n").unwrap();
        close.recv_timeout(Duration::from_secs(5)).unwrap();
        // SO_LINGER ativo com zero segundos solicita fechamento abortivo (RST).
        let linger = Linger { enabled: 1, seconds: 0 };
        let result = unsafe { setsockopt(socket.as_raw_socket() as usize, 0xffff, 0x0080,
            (&linger as *const Linger).cast(), std::mem::size_of::<Linger>() as i32) };
        assert_eq!(result, 0, "falha ao configurar fechamento abortivo");
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig { timeout: Duration::from_secs(2), ..NetConfig::default() });
    let mut reader = http.fetch_xmltv(&url).unwrap();
    let mut first = [0; 8]; reader.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"#EXTM3U\n");
    received.send(()).unwrap();
    assert!(reader.read_to_end(&mut Vec::new()).is_err());
    handle.join().unwrap();
}

#[test]
fn nova_tentativa_apos_interrupcao_baixa_lista_completa() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0; 2048]);
            if attempt == 0 {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n#EXTM3U\n").unwrap();
            } else {
                let body = "#EXTM3U\n#EXTINF:-1,Canal\nhttp://example.invalid/1.ts\n";
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        }
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig { timeout: Duration::from_secs(2), ..NetConfig::default() });
    assert!(http.fetch_m3u(&source(url.clone())).is_err());
    assert_eq!(http.fetch_m3u(&source(url.clone())).unwrap().channels("falhas").len(), 1);
    handle.join().unwrap();
}

#[test]
fn leitor_interrompido_pode_continuar_por_faixa_http() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let body = b"#EXTM3U\n#EXTINF:-1,Canal\nhttp://example.invalid/1.ts\n";
    let split = body.len() / 2;
    let handle = thread::spawn(move || {
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = Vec::new(); let mut block = [0; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let n = socket.read(&mut block).unwrap(); assert_ne!(n, 0);
                request.extend_from_slice(&block[..n]);
            }
            if attempt == 0 {
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                socket.write_all(&body[..split]).unwrap();
            } else {
                let request = String::from_utf8_lossy(&request).to_ascii_lowercase();
                assert!(request.contains(&format!("range: bytes={split}-")));
                write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n", body.len() - split, split, body.len() - 1, body.len()).unwrap();
                socket.write_all(&body[split..]).unwrap();
            }
        }
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig { timeout: Duration::from_secs(2), ..NetConfig::default() });
    let mut partial = Vec::new();
    match http.get_large(&url, &RequestOpts::default(), None).unwrap() {
        Fetched::Body { mut reader, .. } => assert!(reader.read_to_end(&mut partial).is_err()),
        Fetched::NotModified => panic!("resposta inesperada"),
    }
    assert_eq!(partial.len(), split);
    let range = format!("bytes={split}-");
    let rest = http.get_api(&url, &[("Range", &range)]).unwrap();
    assert_eq!(rest.status, 206);
    partial.extend_from_slice(&rest.body);
    assert_eq!(partial, body);
    handle.join().unwrap();
}

#[test]
fn espera_no_corpo_respeita_limite() {
    let (url, handle) = server(
        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n#EXTM3U\n",
        Duration::from_millis(3000),
    );
    let start = Instant::now();
    let result = client(&url).get_bytes(&url, &RequestOpts::default());
    assert!(result.is_err());
    assert!(start.elapsed() < Duration::from_secs(15));
    handle.join().unwrap();
}

#[test]
fn servidor_que_nao_envia_cabecalhos_respeita_limite() {
    let (url, handle) = server(b"", Duration::from_millis(3000));
    let start = Instant::now();
    let result = client(&url).get_bytes(&url, &RequestOpts::default());
    assert_eq!(result.unwrap_err(), NetError::Timeout);
    assert!(start.elapsed() < Duration::from_secs(15));
    handle.join().unwrap();
}

#[test]
fn api_recusa_corpo_acima_de_oito_mib() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/api", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0; 2048]);
        let size = 8 * 1024 * 1024 + 1;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").unwrap();
        let block = [b'x'; 65536];
        for _ in 0..128 {
            if socket.write_all(&block).is_err() {
                return;
            }
        }
        let _ = socket.write_all(b"x");
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig::default());
    assert!(http.get_api(&url, &[]).is_err());
    handle.join().unwrap();
}

#[test]
fn lista_acima_de_512_mib_e_interrompida_em_fluxo() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0; 2048]);
        let length = 512_u64 * 1024 * 1024 + 1;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n").unwrap();
        let block = [b'x'; 65536];
        for _ in 0..8192 {
            if socket.write_all(&block).is_err() { return; }
        }
        let _ = socket.write_all(b"x");
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig { timeout: Duration::from_secs(120), ..NetConfig::default() });
    let result = http.fetch_xmltv(&url).and_then(|mut reader| {
        std::io::copy(&mut reader, &mut std::io::sink()).map_err(|e| NetError::Io(e.to_string()))
    });
    let err = result.unwrap_err();
    assert!(matches!(&err, NetError::TooLarge) || matches!(&err, NetError::Io(message) if message.contains("536870912")), "erro inesperado: {err:?}");
    handle.join().unwrap();
}

#[test]
fn gotejamento_lento_nao_ultrapassa_limite_total() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0; 2048]);
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3072\r\n\r\n");
        let block = [b'x'; 1024];
        for _ in 0..3 {
            if socket.write_all(&block).is_err() {
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
    let http = HttpClient::new(
        &[source(url.clone())],
        NetConfig {
            timeout: Duration::from_millis(1500),
            ..NetConfig::default()
        },
    );
    let start = Instant::now();
    assert!(http.get_bytes(&url, &RequestOpts::default()).is_err());
    assert!(start.elapsed() < Duration::from_secs(15));
    handle.join().unwrap();
}

#[test]
fn codigos_http_chegam_ao_diagnostico_sem_credenciais() {
    for code in [401, 403, 404, 429, 500, 503] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/lista?password=SEGREDO",
            listener.local_addr().unwrap()
        );
        let handle = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0; 2048]);
            write!(socket, "HTTP/1.1 {code} Error\r\nContent-Length: 0\r\n\r\n").unwrap();
        });
        let err = client(&url)
            .get_bytes(&url, &RequestOpts::default())
            .unwrap_err();
        assert_eq!(err, NetError::Http(code));
        assert!(!format!("{err:?} {}", err.diagnose().message).contains("SEGREDO"));
        handle.join().unwrap();
    }
}

#[test]
fn gzip_truncado_nao_produz_lista_nem_epg_completo() {
    for epg in [false, true] {
        let (url, handle) = server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n\x1f\x8b\x08\x00\x00",
            Duration::ZERO,
        );
        let http = client(&url);
        if epg {
            let mut reader = http.fetch_xmltv(&url).unwrap();
            assert!(reader.read_to_end(&mut Vec::new()).is_err());
        } else {
            assert!(http.fetch_m3u(&source(url.clone())).is_err());
        }
        handle.join().unwrap();
    }
}

#[test]
fn loop_de_redirecionamento_tem_limite() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        for _ in 0..6 {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0; 2048]);
            socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: /lista\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        }
    });
    let http = HttpClient::new(&[source(url.clone())], NetConfig::default());
    assert_eq!(
        http.get_bytes(&url, &RequestOpts::default()).unwrap_err(),
        NetError::TooManyRedirects
    );
    handle.join().unwrap();
}

#[test]
fn corpo_truncado_vira_conexao_encerrada() {
    let (url, handle) = server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n#EXTM3U\n", Duration::ZERO);
    let err = client(&url).fetch_m3u(&source(url.clone())).unwrap_err();
    assert_eq!(err, NetError::ConnectionClosed, "erro: {err:?}");
    handle.join().unwrap();
}

#[test]
fn recusa_de_conexao_continua_sendo_falta_de_rede() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    drop(listener);
    let err = client(&url).fetch_m3u(&source(url.clone())).unwrap_err();
    // No Windows a recusa pode aparecer como tempo esgotado de conexão; nunca como "encerrada".
    assert!(matches!(err, NetError::Connect | NetError::Timeout), "erro: {err:?}");
}

/// Regressão: o limite de 30 s valia também para ler o corpo; uma lista grande em rede lenta era
/// cortada. O corpo agora tem prazo próprio (`body_timeout`), enquanto `timeout` vale só para
/// conexão e cabeçalhos.
#[test]
fn download_lento_maior_que_o_timeout_de_resposta_conclui() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0; 2048]);
        let line = "#EXTINF:-1,Canal\nhttp://example.invalid/1.ts\n";
        let parts = 6;
        let body_len = "#EXTM3U\n".len() + line.len() * parts;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n#EXTM3U\n").unwrap();
        for _ in 0..parts {
            socket.write_all(line.as_bytes()).unwrap();
            socket.flush().unwrap();
            thread::sleep(Duration::from_millis(400));
        }
    });
    let cfg = NetConfig { timeout: Duration::from_millis(1000), connect_timeout: Duration::from_millis(1000), ..NetConfig::default() };
    let http = HttpClient::new(&[source(url.clone())], cfg);
    let started = Instant::now();
    let playlist = http.fetch_m3u(&source(url.clone())).unwrap();
    assert!(started.elapsed() > Duration::from_millis(1000), "o teste precisa passar do timeout de resposta");
    assert_eq!(playlist.channels("falhas").len(), 6);
    handle.join().unwrap();
}

#[test]
fn corpo_que_passa_do_prazo_do_corpo_vira_tempo_esgotado() {
    let (url, handle) = server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n#EXTM3U\n", Duration::from_millis(3000));
    let cfg = NetConfig { body_timeout: Duration::from_millis(800), ..NetConfig::default() };
    let http = HttpClient::new(&[source(url.clone())], cfg);
    let err = http.get_bytes_bulk(&url, &RequestOpts::default(), None).unwrap_err();
    assert_eq!(err, NetError::Timeout, "erro: {err:?}");
    handle.join().unwrap();
}

#[test]
fn sondagem_usa_get_com_faixa_de_1_kib_e_aceita_206() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/xmltv.php", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut request = [0u8; 2048];
        let n = socket.read(&mut request).unwrap();
        let _ = socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-4/100\r\nContent-Length: 5\r\n\r\n<tv/>");
        String::from_utf8_lossy(&request[..n]).to_string()
    });
    let meta = client(&url).probe_range(&url, &RequestOpts { user_agent: Some("Teste/1".into()), ..RequestOpts::default() });
    assert!(meta.is_ok());
    let request = handle.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("get /xmltv.php"), "{request}");
    assert!(request.contains("range: bytes=0-1023"), "{request}");
    assert!(request.contains("user-agent: teste/1"), "{request}");
}

/// Corpo parado (cabeçalhos chegam, depois silêncio): o prazo por espera sem dados (`idle_timeout`)
/// aborta em segundos, muito antes do `body_timeout` padrão de 15 min.
#[test]
fn corpo_parado_com_body_timeout_padrao_aborta_pelo_prazo_ocioso() {
    let (url, handle) = server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{", Duration::from_millis(6000));
    let cfg = NetConfig { idle_timeout: Duration::from_millis(800), ..NetConfig::default() };
    assert_eq!(cfg.body_timeout, Duration::from_secs(15 * 60));
    let http = HttpClient::new(&[source(url.clone())], cfg);
    let started = Instant::now();
    let err = http.get_bytes_bulk(&url, &RequestOpts::default(), None).unwrap_err();
    assert_eq!(err, NetError::Timeout, "erro: {err:?}");
    assert!(started.elapsed() < Duration::from_millis(4000), "demorou {:?}", started.elapsed());
    handle.join().unwrap();
}

/// A API (agente curto) não usa o prazo longo de download: limite total de `timeout`.
#[test]
fn api_com_corpo_parado_respeita_o_timeout_curto() {
    let (url, handle) = server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{", Duration::from_millis(6000));
    let cfg = NetConfig { timeout: Duration::from_millis(800), ..NetConfig::default() };
    let http = HttpClient::new(&[source(url.clone())], cfg);
    let started = Instant::now();
    assert!(http.get_bytes(&url, &RequestOpts::default()).is_err());
    assert!(started.elapsed() < Duration::from_millis(4000));
    handle.join().unwrap();
}

/// API e download grande compartilham o pool: a segunda requisição reutiliza a conexão keep-alive
/// (provedores com limite de 1 conexão não podem ver duas).
#[test]
fn api_e_download_grande_reutilizam_a_mesma_conexao() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        for _ in 0..2 {
            let mut buf = [0u8; 2048];
            let n = socket.read(&mut buf).expect("segunda requisição deve chegar na mesma conexão");
            assert!(n > 0);
            socket.write_all(b"HTTP/1.1 200 OK
Content-Length: 2

[]").unwrap();
        }
    });
    let http = client(&url);
    assert_eq!(http.get_bytes(&url, &RequestOpts::default()).unwrap(), b"[]");
    assert_eq!(http.get_bytes_bulk(&url, &RequestOpts::default(), None).unwrap(), b"[]");
    handle.join().unwrap();
}
