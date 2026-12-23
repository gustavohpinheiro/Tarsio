// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes da camada de rede contra um servidor local `tiny_http` (127.0.0.1, porta efêmera).
//! Nenhum teste acessa a internet.

use std::io::{BufRead, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use iptv_core::diagnostics::{classify, Fault, PlaybackError};
use iptv_core::model::{Source, SourceKind};
use iptv_net::{HttpClient, NetConfig, NetError, RequestOpts, XtreamClient};
use tiny_http::{Header, Response, Server};

/// Servidor de teste: `handler(url, user_agent, referer) -> (status, corpo, cabeçalhos)`.
struct TestServer {
    server: Arc<Server>,
    port: u16,
    hits: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

type Reply = (u16, Vec<u8>, Vec<(String, String)>);

impl TestServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&str, Option<String>, Option<String>) -> Reply + Send + 'static,
    {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let port = server.server_addr().to_ip().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let (s2, h2) = (server.clone(), hits.clone());
        let thread = std::thread::spawn(move || {
            for req in s2.incoming_requests() {
                h2.fetch_add(1, Ordering::SeqCst);
                let hdr = |name: &'static str| {
                    req.headers()
                        .iter()
                        .find(|h| h.field.equiv(name))
                        .map(|h| h.value.to_string())
                };
                let (status, body, headers) = handler(req.url(), hdr("User-Agent"), hdr("Referer"));
                let mut resp = Response::from_data(body).with_status_code(status);
                for (k, v) in headers {
                    resp =
                        resp.with_header(Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap());
                }
                let _ = req.respond(resp);
            }
        });
        Self {
            server,
            port,
            hits,
            thread: Some(thread),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn ok(body: &str) -> Reply {
    (200, body.as_bytes().to_vec(), vec![])
}

fn src(kind: SourceKind, url: String) -> Source {
    Source {
        id: "s1".into(),
        name: "Teste".into(),
        kind,
        url,
        username: Some("user".into()),
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

fn client_for(sources: &[Source]) -> HttpClient {
    // Prazos folgados de propósito: com a suíte inteira em paralelo (CPU disputada, vários
    // servidores de teste na mesma máquina), 5 s de cabeçalhos/leitura já falharam uma vez em
    // `download_com_content_encoding_gzip`. Os testes de prazo usam configuração própria.
    HttpClient::new(
        sources,
        NetConfig {
            timeout: Duration::from_secs(60),
            idle_timeout: Duration::from_secs(60),
            ..NetConfig::default()
        },
    )
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

#[test]
fn t_sem_rede_alem_das_fontes() {
    let registered = TestServer::start(|_, _, _| ok("#EXTM3U\n"));
    let other = TestServer::start(|_, _, _| ok("x"));
    let client = client_for(&[src(SourceKind::M3uUrl, registered.url("/lista.m3u"))]);

    // Host não cadastrado, HTTP simples: recusado pela política, sem tocar o servidor.
    // (o servidor "other" também é 127.0.0.1, então usamos `localhost` como host distinto)
    let other_url = format!("http://localhost:{}/qualquer", other.port);
    let err = client
        .get(&other_url, &RequestOpts::default())
        .err()
        .expect("deveria recusar");
    assert!(matches!(err, NetError::Policy(_)), "{err:?}");
    assert_eq!(other.hits(), 0, "nenhuma conexão deve ser aberta");
    assert_eq!(
        classify(&err.playback_error().unwrap()).fault,
        Fault::AppOrDevice
    );

    // Host inexistente: erro de política, não de DNS (o nome nunca é resolvido).
    let err = client
        .get("http://exemplo.invalid/x", &RequestOpts::default())
        .err()
        .unwrap();
    assert!(matches!(err, NetError::Policy(_)), "{err:?}");

    // HTTPS para host não cadastrado: recusado pelo escopo de hosts, antes do socket.
    let err = client
        .get("https://exemplo.invalid/x", &RequestOpts::default())
        .err()
        .unwrap();
    assert_eq!(
        err,
        NetError::HostNotAllowed {
            host: "exemplo.invalid".into()
        }
    );
    assert_eq!(err.diagnose().fault, Fault::AppOrDevice);

    // Host cadastrado funciona; liberar explicitamente o outro também.
    assert!(client
        .get(&registered.url("/x"), &RequestOpts::default())
        .is_ok());
    let mut client = client;
    client.allow_host("localhost");
    assert!(client.get(&other_url, &RequestOpts::default()).is_ok());
    assert_eq!(other.hits(), 1);
}

#[test]
fn redirecionamento_para_host_nao_cadastrado_e_recusado() {
    let target = TestServer::start(|_, _, _| ok("segredo"));
    let tport = target.port;
    // O servidor cadastrado (127.0.0.1) redireciona para `localhost`, não cadastrado.
    let origin = TestServer::start(move |_, _, _| {
        (
            302,
            vec![],
            vec![("Location".into(), format!("http://localhost:{tport}/alvo"))],
        )
    });
    let client = client_for(&[src(SourceKind::M3uUrl, origin.url("/l.m3u"))]);
    let err = client
        .get(&origin.url("/l.m3u"), &RequestOpts::default())
        .err()
        .unwrap();
    assert!(matches!(err, NetError::Policy(_)), "{err:?}");
    assert_eq!(target.hits(), 0);
}

#[test]
fn redirecionamento_no_mesmo_host_e_seguido() {
    let s = TestServer::start(|url, _, _| {
        if url == "/a" {
            (301, vec![], vec![("Location".into(), "/b".into())])
        } else {
            ok("destino")
        }
    });
    let client = client_for(&[src(SourceKind::M3uUrl, s.url("/a"))]);
    let bytes = client
        .get_bytes(&s.url("/a"), &RequestOpts::default())
        .unwrap();
    assert_eq!(bytes, b"destino");
}

#[test]
fn download_m3u_com_user_agent_e_referer_por_fonte() {
    let seen: Arc<Mutex<(Option<String>, Option<String>)>> = Arc::new(Mutex::new((None, None)));
    let seen2 = seen.clone();
    let s = TestServer::start(move |_, ua, rf| {
        *seen2.lock().unwrap() = (ua, rf);
        ok("#EXTM3U\n#EXTINF:-1 tvg-id=\"a\",Canal A\nhttp://exemplo.invalid/a.ts\n")
    });
    let mut source = src(SourceKind::M3uUrl, s.url("/lista.m3u"));
    source.user_agent = Some("MeuAgente/9".into());
    let client = client_for(std::slice::from_ref(&source));
    let opts = RequestOpts::for_source(&source).with_referer("http://exemplo.invalid/");
    let pl = client.fetch_m3u_with(&source, &opts).unwrap();
    assert_eq!(pl.entries.len(), 1);
    let (ua, rf) = seen.lock().unwrap().clone();
    assert_eq!(ua.as_deref(), Some("MeuAgente/9"));
    assert_eq!(rf.as_deref(), Some("http://exemplo.invalid/"));

    // Sem user-agent da fonte, vale o padrão do cliente.
    let _ = client
        .fetch_m3u_with(&source, &RequestOpts::default())
        .unwrap();
    assert_eq!(
        seen.lock().unwrap().0.as_deref(),
        Some(NetConfig::default().user_agent.as_str())
    );
}

#[test]
fn download_gzip_por_magic_bytes() {
    let xml = "<tv><channel id=\"a\"><display-name>A</display-name></channel></tv>";
    let compressed = gz(xml.as_bytes());
    let s = TestServer::start(move |url, _, _| {
        if url.ends_with(".gz") {
            // Sem Content-Encoding: o cliente deve detectar pelos bytes mágicos.
            (200, compressed.clone(), vec![])
        } else {
            ok(xml)
        }
    });
    let client = client_for(&[src(SourceKind::M3uUrl, s.url("/"))]);
    for path in ["/epg.xml.gz", "/epg.xml"] {
        let mut r = client.fetch_xmltv(&s.url(path)).unwrap();
        let mut out = String::new();
        r.read_to_string(&mut out).unwrap();
        assert_eq!(out, xml, "{path}");
    }
}

#[test]
fn download_com_content_encoding_gzip() {
    let body = "linha1\nlinha2\n";
    let compressed = gz(body.as_bytes());
    let s = TestServer::start(move |_, _, _| {
        (
            200,
            compressed.clone(),
            vec![("Content-Encoding".into(), "gzip".into())],
        )
    });
    let client = client_for(&[src(SourceKind::M3uUrl, s.url("/"))]);
    let mut r = client.fetch_xmltv(&s.url("/x")).unwrap();
    let mut all = String::new();
    let mut l = String::new();
    while r.read_line(&mut l).unwrap() > 0 {
        all.push_str(&l);
        l.clear();
    }
    assert_eq!(all, body);
}

#[test]
fn m3u_gzip_e_descompactado() {
    let m3u = "#EXTM3U\n#EXTINF:-1,Canal\nhttp://exemplo.invalid/c.ts\n";
    let compressed = gz(m3u.as_bytes());
    let s = TestServer::start(move |_, _, _| (200, compressed.clone(), vec![]));
    let source = src(SourceKind::M3uUrl, s.url("/l.m3u.gz"));
    let client = client_for(std::slice::from_ref(&source));
    assert_eq!(client.fetch_m3u(&source).unwrap().entries.len(), 1);
}

#[test]
fn erros_http_sao_classificados() {
    let s = TestServer::start(|url, _, _| match url {
        "/401" => (401, vec![], vec![]),
        "/404" => (404, vec![], vec![]),
        "/503" => (503, vec![], vec![]),
        _ => ok("ok"),
    });
    let client = client_for(&[src(SourceKind::M3uUrl, s.url("/"))]);
    for (path, code, fault, retry) in [
        ("/401", 401u16, Fault::Provider, false),
        ("/404", 404, Fault::Provider, false),
        ("/503", 503, Fault::Provider, true),
    ] {
        let err = client
            .get(&s.url(path), &RequestOpts::default())
            .err()
            .unwrap();
        assert_eq!(err, NetError::Http(code));
        assert_eq!(err.playback_error(), Some(PlaybackError::HttpStatus(code)));
        let d = err.diagnose();
        assert_eq!(d.fault, fault);
        assert_eq!(d.retryable, retry);
    }
}

#[test]
fn timeout_e_classificado() {
    let s = TestServer::start(|_, _, _| {
        std::thread::sleep(Duration::from_millis(1500));
        ok("tarde demais")
    });
    let client = HttpClient::new(
        &[src(SourceKind::M3uUrl, s.url("/"))],
        NetConfig {
            timeout: Duration::from_millis(300),
            ..NetConfig::default()
        },
    );
    let err = client
        .get(&s.url("/lento"), &RequestOpts::default())
        .err()
        .unwrap();
    assert_eq!(err, NetError::Timeout);
    let d = err.diagnose();
    assert_eq!(d.fault, Fault::Network);
    assert!(d.retryable);
}

#[test]
fn conexao_recusada_e_classificada() {
    // Porta reservada (1, tcpmux): nunca é atribuída como porta efêmera e na prática não há serviço escutando
    // nela (a asserção só vale se a conexão for recusada).
    let url = "http://127.0.0.1:1/x".to_string();
    let client = client_for(&[src(SourceKind::M3uUrl, url.clone())]);
    let err = client.get(&url, &RequestOpts::default()).err().unwrap();
    assert!(
        matches!(err, NetError::Connect | NetError::Io(_) | NetError::Timeout),
        "{err:?}"
    );
    assert_eq!(err.diagnose().fault, Fault::Network);
}

#[test]
fn xtream_tipos_mistos() {
    let s = TestServer::start(|url, _, _| {
        let q = url.split_once('?').map(|x| x.1).unwrap_or("");
        assert!(q.contains("username=user"));
        assert!(q.contains("password=p%40ss+w%26rd") || q.contains("password=p%40ss%20w%26rd"));
        if q.contains("action=get_live_categories") {
            ok(
                r#"[{"category_id":"1","category_name":"Notícias","parent_id":0},
                   {"category_id":2,"category_name":"Esportes","parent_id":"0"}]"#,
            )
        } else if q.contains("action=get_live_streams") {
            ok(
                r#"[{"num":1,"name":"Canal 1","stream_id":"101","stream_icon":"","epg_channel_id":null,
                    "category_id":1,"tv_archive":"1","tv_archive_duration":"3"},
                   {"num":"2","name":"Canal 2","stream_id":102,"category_id":"2","tv_archive":0}]"#,
            )
        } else if q.contains("action=get_vod_streams") {
            ok("{}")
        } else if q.contains("action=get_series_info") {
            ok(r#"{"info":{"name":"Série","series_id":7},
                   "episodes":{"1":[{"id":"501","episode_num":"1","title":"Piloto","container_extension":"mkv",
                                    "info":{"duration_secs":"1800"}}]}}"#)
        } else if q.contains("action=get_short_epg") {
            assert!(q.contains("stream_id=101") && q.contains("limit=2"));
            ok(
                r#"{"epg_listings":[{"title":"Sm9ybmFs","start_timestamp":"1700000000","stop_timestamp":1700003600}]}"#,
            )
        } else {
            ok(
                r#"{"user_info":{"username":"user","auth":1,"status":"Active","exp_date":"1900000000",
                    "max_connections":"2","active_cons":0,"allowed_output_formats":["m3u8","ts"]},
                    "server_info":{"url":"127.0.0.1","port":"80"}}"#,
            )
        }
    });
    let source = src(SourceKind::Xtream, s.url("/"));
    let http = client_for(std::slice::from_ref(&source));
    let xt = XtreamClient::new(&http, &source, "p@ss w&rd").unwrap();

    let auth = xt.authenticate().unwrap();
    assert!(auth.is_authenticated());
    assert_eq!(auth.user_info.max_connections, Some(2));
    assert_eq!(auth.user_info.exp_date, Some(1_900_000_000));

    let cats = xt.live_categories().unwrap();
    assert_eq!(cats.len(), 2);
    assert_eq!(cats[1].category_id.as_deref(), Some("2"));

    let live = xt.live_streams(None).unwrap();
    assert_eq!(live.len(), 2);
    assert_eq!(live[0].stream_id, Some(101));
    assert_eq!(live[0].tv_archive, Some(true));
    assert_eq!(live[0].tv_archive_duration, Some(3));
    assert_eq!(live[1].num, Some(2));

    // Painel devolve `{}` onde esperava lista vazia.
    assert!(xt.vod_streams(None).unwrap().is_empty());

    let info = xt.series_info(7).unwrap();
    let acc = iptv_core::xtream::XtreamAccount {
        base: &source.url,
        username: "user",
        password: "x",
    };
    let eps = info.to_episodes("7", &acc);
    assert_eq!(eps.len(), 1);
    assert_eq!(eps[0].duration_secs, Some(1800));

    let epg = xt.short_epg(101, Some(2)).unwrap();
    let progs = epg.to_programmes("a");
    assert_eq!(progs.len(), 1);
    assert_eq!(progs[0].title, "Jornal");
    assert_eq!(progs[0].start, 1_700_000_000);
}

#[test]
fn xtream_401_e_json_invalido() {
    let s = TestServer::start(|url, _, _| {
        if url.contains("action=get_live_categories") {
            ok("<html>nao e json</html>")
        } else {
            (401, vec![], vec![])
        }
    });
    let source = src(SourceKind::Xtream, s.url("/"));
    let http = client_for(std::slice::from_ref(&source));
    let xt = XtreamClient::new(&http, &source, "x").unwrap();
    assert_eq!(xt.authenticate().err().unwrap(), NetError::Http(401));
    assert!(matches!(
        xt.live_categories().err().unwrap(),
        NetError::Parse(_)
    ));
}

#[test]
fn xtream_nao_vaza_senha_em_erros() {
    let s = TestServer::start(|_, _, _| (500, vec![], vec![]));
    let source = src(SourceKind::Xtream, s.url("/"));
    let http = client_for(std::slice::from_ref(&source));
    let xt = XtreamClient::new(&http, &source, "SENHA-SECRETA").unwrap();
    let err = xt.authenticate().err().unwrap();
    assert!(!format!("{err} {err:?}").contains("SENHA-SECRETA"));
}

#[test]
fn xtream_exige_fonte_xtream() {
    let source = src(SourceKind::M3uUrl, "http://127.0.0.1:1/".into());
    let http = client_for(std::slice::from_ref(&source));
    assert!(matches!(
        XtreamClient::new(&http, &source, "x").err().unwrap(),
        NetError::Unsupported(_)
    ));
}

#[test]
fn listas_e_guia_aceitam_content_encoding_estranho_ou_deflate_sobre_texto_puro() {
    use flate2::{write::{DeflateEncoder, GzEncoder, ZlibEncoder}, Compression};

    let enc_gzip = |b: &[u8]| { let mut e = GzEncoder::new(Vec::new(), Compression::fast()); e.write_all(b).unwrap(); e.finish().unwrap() };
    let enc_zlib = |b: &[u8]| { let mut e = ZlibEncoder::new(Vec::new(), Compression::fast()); e.write_all(b).unwrap(); e.finish().unwrap() };
    let enc_raw_deflate = |b: &[u8]| { let mut e = DeflateEncoder::new(Vec::new(), Compression::fast()); e.write_all(b).unwrap(); e.finish().unwrap() };

    let m3u_body = b"#EXTM3U\n#EXTINF:-1,Canal Teste\nhttp://127.0.0.1/live/1\n";
    let xml_body = b"<tv><channel id=\"c1\"><display-name>Canal 1</display-name></channel></tv>";

    let s = TestServer::start(move |url, _, _| {
        let encoding = if url.contains("enc=gzip") {
            "gzip"
        } else if url.contains("enc=utf8") {
            "UTF-8"
        } else if url.contains("enc=br-raw") || url.contains("enc=br-bin") {
            "br"
        } else {
            "deflate"
        };
        let raw: &[u8] = if url.contains("xmltv.php") { xml_body } else { m3u_body };
        let body = if url.contains("enc=gzip") {
            enc_gzip(raw)
        } else if url.contains("enc=zlib") {
            enc_zlib(raw)
        } else if url.contains("enc=raw") {
            enc_raw_deflate(raw)
        } else if url.contains("enc=br-bin") {
            b"\x8b\x01lixo-brotli".to_vec()
        } else {
            // Texto puro mesmo quando o servidor declara `Content-Encoding: UTF-8`, `deflate` ou `br`.
            raw.to_vec()
        };
        (200, body, vec![("Content-Encoding".into(), encoding.into())])
    });

    // Lista M3U: send() volta ao comportamento do master — texto puro com `Content-Encoding: UTF-8` ou `deflate` funciona.
    for enc in ["gzip", "utf8", "deflate-plain"] {
        let m3u_src = src(SourceKind::M3uUrl, s.url(&format!("/lista.m3u?enc={enc}")));
        let http = client_for(std::slice::from_ref(&m3u_src));
        let pl = http.fetch_m3u(&m3u_src).unwrap();
        assert_eq!(pl.entries.len(), 1, "lista com {enc}");
        assert_eq!(pl.entries[0].title, "Canal Teste");
    }

    // Guia (fetch_xmltv_raw): gzip, deflate comprimido, e texto puro rotulado como UTF-8, deflate ou br funcionam.
    for enc in ["gzip", "zlib", "raw", "utf8", "deflate-plain", "br-raw"] {
        let guia_url = s.url(&format!("/xmltv.php?enc={enc}"));
        let guia_src = src(SourceKind::M3uUrl, guia_url.clone());
        let http = client_for(std::slice::from_ref(&guia_src));
        let iptv_net::Fetched::Body { mut reader, .. } = http.fetch_xmltv_conditional(&guia_url, &RequestOpts::default(), None).unwrap() else {
            panic!("esperava corpo para {enc}");
        };
        let mut got = Vec::new();
        reader.read_to_end(&mut got).unwrap();
        assert_eq!(got, xml_body, "guia com {enc}");
    }

    // Guia com br comprimido de verdade continua sendo recusado com mensagem clara.
    let br_url = s.url("/xmltv.php?enc=br-bin");
    let br_src = src(SourceKind::M3uUrl, br_url.clone());
    let http_br = client_for(std::slice::from_ref(&br_src));
    let err = http_br.fetch_xmltv_conditional(&br_url, &RequestOpts::default(), None).err().unwrap();
    assert!(matches!(err, NetError::Unsupported(ref msg) if msg.contains("br") && msg.contains("gzip e deflate")), "{err:?}");
}

#[test]
fn bomba_de_descompressao_por_tipo_de_recurso_falha_com_erro_claro() {
    use flate2::{write::{DeflateEncoder, GzEncoder, ZlibEncoder}, Compression};
    use iptv_core::limits::DecodedLimits;

    let enc_gzip = |b: &[u8]| { let mut e = GzEncoder::new(Vec::new(), Compression::fast()); e.write_all(b).unwrap(); e.finish().unwrap() };
    let enc_zlib = |b: &[u8]| { let mut e = ZlibEncoder::new(Vec::new(), Compression::fast()); e.write_all(b).unwrap(); e.finish().unwrap() };
    let enc_raw = |b: &[u8]| { let mut e = DeflateEncoder::new(Vec::new(), Compression::fast()); e.write_all(b).unwrap(); e.finish().unwrap() };

    // Bombas sintéticas geradas em memória (~3 MiB descomprimidos -> poucos KB comprimidos).
    let xml_bomb = {
        let mut v = b"<tv>".to_vec();
        v.extend(std::iter::repeat_n(b' ', 3 * 1024 * 1024));
        v.extend_from_slice(b"<channel id=\"a\"><display-name>A</display-name></channel></tv>");
        v
    };
    let m3u_bomb = {
        let mut v = b"#EXTM3U\n#EXTINF:-1,Canal\nhttp://127.0.0.1/live/1\n".to_vec();
        v.extend(std::iter::repeat_n(b' ', 2 * 1024 * 1024));
        v
    };
    let json_bomb = {
        let mut v = br#"[{"num":1,"name":"C1","stream_id":1}]"#.to_vec();
        v.extend(std::iter::repeat_n(b' ', 2 * 1024 * 1024));
        v
    };
    let xml_gz = enc_gzip(&xml_bomb);
    let xml_zlib = enc_zlib(&xml_bomb);
    let xml_raw = enc_raw(&xml_bomb);
    let m3u_gz = enc_gzip(&m3u_bomb);
    let json_gz = enc_gzip(&json_bomb);
    let small_xml_gz = enc_gzip(b"<tv><channel id=\"a\"><display-name>A</display-name></channel></tv>");
    let small_m3u_gz = enc_gzip(b"#EXTM3U\n#EXTINF:-1,Canal\nhttp://127.0.0.1/live/1\n");
    assert!(xml_gz.len() < 32 * 1024 && m3u_gz.len() < 32 * 1024 && json_gz.len() < 32 * 1024);

    let s = TestServer::start(move |url, _, _| {
        if url.starts_with("/epg.xml.gz") {
            (200, xml_gz.clone(), vec![])
        } else if url.starts_with("/epg-ce-gz") {
            (200, xml_gz.clone(), vec![("Content-Encoding".into(), "gzip".into())])
        } else if url.starts_with("/epg-ce-zlib") {
            (200, xml_zlib.clone(), vec![("Content-Encoding".into(), "deflate".into())])
        } else if url.starts_with("/epg-ce-raw") {
            (200, xml_raw.clone(), vec![("Content-Encoding".into(), "deflate".into())])
        } else if url.starts_with("/epg-ok") {
            (200, small_xml_gz.clone(), vec![])
        } else if url.starts_with("/m3u-ce-gz") {
            (200, m3u_gz.clone(), vec![("Content-Encoding".into(), "gzip".into())])
        } else if url.starts_with("/m3u.gz") {
            (200, m3u_gz.clone(), vec![])
        } else if url.starts_with("/m3u-ok") {
            (200, small_m3u_gz.clone(), vec![])
        } else {
            (200, json_gz.clone(), vec![("Content-Encoding".into(), "gzip".into())])
        }
    });

    let cfg = NetConfig {
        timeout: Duration::from_secs(60),
        idle_timeout: Duration::from_secs(60),
        max_decoded: DecodedLimits {
            xmltv: 2 * 1024 * 1024,
            m3u: 1024 * 1024,
            json: 1024 * 1024,
            ..Default::default()
        },
        ..NetConfig::default()
    };

    // Guia XMLTV: `.xml.gz`, `Content-Encoding: gzip`, `deflate` zlib e `deflate` puro.
    let xml_src = src(SourceKind::M3uUrl, s.url("/epg-ok"));
    let http = HttpClient::new(std::slice::from_ref(&xml_src), cfg.clone());
    for path in ["/epg.xml.gz", "/epg-ce-gz"] {
        let mut r = http.fetch_xmltv(&s.url(path)).unwrap();
        let err = r.read_to_string(&mut String::new()).unwrap_err();
        let ne = iptv_core::limits::decoded_too_large(&err).expect("DecodedTooLarge");
        assert_eq!(ne.limit, 2 * 1024 * 1024, "{path}");
    }
    for path in ["/epg-ce-zlib", "/epg-ce-raw"] {
        let iptv_net::Fetched::Body { mut reader, .. } = http.fetch_xmltv_conditional(&s.url(path), &RequestOpts::default(), None).unwrap() else {
            panic!("esperava corpo para {path}");
        };
        let err = reader.read_to_string(&mut String::new()).unwrap_err();
        let ne = iptv_core::limits::decoded_too_large(&err).expect("DecodedTooLarge");
        assert_eq!(ne.limit, 2 * 1024 * 1024, "{path}");
    }
    let mut ok_xml = String::new();
    http.fetch_xmltv(&s.url("/epg-ok")).unwrap().read_to_string(&mut ok_xml).unwrap();
    assert!(ok_xml.contains("<channel id=\"a\">"));

    // Lista M3U: `Content-Encoding: gzip` e `.m3u.gz` (direto e condicional).
    for path in ["/m3u-ce-gz", "/m3u.gz"] {
        let m3u_src = src(SourceKind::M3uUrl, s.url(path));
        let http_m = HttpClient::new(std::slice::from_ref(&m3u_src), cfg.clone());
        let err = http_m.fetch_m3u(&m3u_src).err().unwrap();
        assert_eq!(err, NetError::DecodedTooLarge { limit_mib: 1 }, "{path}");
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let err_cond = http_m.fetch_m3u_conditional(&m3u_src, None, &cancel).err().unwrap();
        assert_eq!(err_cond, NetError::DecodedTooLarge { limit_mib: 1 }, "cond {path}");
    }
    let m3u_ok_src = src(SourceKind::M3uUrl, s.url("/m3u-ok"));
    assert_eq!(HttpClient::new(std::slice::from_ref(&m3u_ok_src), cfg.clone()).fetch_m3u(&m3u_ok_src).unwrap().entries.len(), 1);

    // JSON Xtream: `Content-Encoding: gzip`.
    let xt_src = src(SourceKind::Xtream, s.url("/"));
    let http_x = HttpClient::new(std::slice::from_ref(&xt_src), cfg);
    let xt = XtreamClient::new(&http_x, &xt_src, "p").unwrap();
    let err = xt.vod_streams(None).err().unwrap();
    assert_eq!(err, NetError::DecodedTooLarge { limit_mib: 1 });
}
