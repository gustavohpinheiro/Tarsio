// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes da exposição UniFFI da v2 de EPG robusto (`iptv_ffi::Engine`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use iptv_ffi::{ChildCategoryGrant, ChildProfilePolicy, Engine, EpgSportModality, EpgTopic, MediaKind, SecretStore};

struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn set(&self, key: String, secret: String) -> bool {
        self.0.lock().unwrap().insert(key, secret);
        true
    }
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn delete(&self, key: String) -> bool {
        self.0.lock().unwrap().remove(&key).is_some()
    }
}

fn spawn_xmltv_server(xml: String) -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    spawn_xmltv_server_gated(xml, Arc::new(AtomicBool::new(true)))
}

fn spawn_xmltv_server_gated(xml: String, ready: Arc<AtomicBool>) -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // No Windows, o socket aceito pode herdar o modo não bloqueante
                    // do listener; ler antes de chegar a requisição causaria reset.
                    stream.set_nonblocking(false).unwrap();
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let mut buf = [0u8; 1024];
                    let mut request = Vec::new();
                    while request.len() < 16 * 1024 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    }
                    while !ready.load(Ordering::Relaxed) && !stop_srv.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        xml.len(),
                        xml
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://{addr}/epg.xml"), stop, handle)
}

#[test]
fn consulta_antes_da_importacao_nao_congela_cache_sem_listener() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemSecrets(Mutex::new(HashMap::new())));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    let xml = format!("<tv><channel id=\"c\"><display-name>Canal</display-name></channel><programme channel=\"c\" start=\"{}\" stop=\"{}\"><title>Programa</title></programme></tv>", xmltv_timestamp_utc(now - 60), xmltv_timestamp_utc(now + 3600));
    let ready = Arc::new(AtomicBool::new(false));
    let (url, stop, server) = spawn_xmltv_server_gated(xml, Arc::clone(&ready));
    let eng = Engine::new(dir.path().to_string_lossy().into_owned(), secrets, "Teste".into()).unwrap();
    eng.add_source_m3u_bytes("Lista".into(), b"#EXTM3U\n#EXTINF:-1 tvg-id=\"c\",Canal\nhttp://srv.invalid/c.ts\n".to_vec()).unwrap();
    eng.set_allowed_cleartext_hosts(vec!["127.0.0.1".into()]);
    eng.set_epg_url(Some(url));
    let ids: Vec<_> = eng.items_page(MediaKind::Live, None, None, 10).unwrap().items.into_iter().map(|c| c.id).collect();
    assert!(eng.now_next(ids.clone()).unwrap()[0].now.is_none());
    ready.store(true, Ordering::Relaxed);
    // Espera a condição observável (o programa aparece na consulta), não um tempo fixo:
    // `wait_idle` também aguarda outros trabalhos de fundo e estourava sob carga. Se o cache
    // tivesse congelado no vazio, a consulta nunca mudaria e o prazo estoura.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let now = eng.now_next(ids.clone()).unwrap()[0].now.as_ref().map(|p| p.title.clone());
        if now.is_some() {
            assert_eq!(now.as_deref(), Some("Programa"));
            break;
        }
        assert!(std::time::Instant::now() < deadline, "programa não apareceu em 60 s; fontes: {:?}", eng.epg_sources().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}

fn xmltv_timestamp_utc(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let sod = epoch_secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;
    format!("{y:04}{m:02}{d:02}{hh:02}{mm:02}{ss:02} +0000")
}

#[test]
fn ffi_expoe_fontes_fuso_vinculo_temas_e_desejos() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemSecrets(Mutex::new(HashMap::new())));
    let eng = Engine::new(
        dir.path().to_string_lossy().into_owned(),
        secrets,
        "TestAgent/1.0".into(),
    )
    .unwrap();

    let m3u = b"#EXTM3U url-tvg=\"http://auto.invalid/epg.xml\"\n\
#EXTINF:-1 tvg-id=\"aurora.rj\",BR | Aurora RJ HD\nhttp://srv.invalid/1.ts\n\
#EXTINF:-1,ARENA\nhttp://srv.invalid/2.ts\n";
    let src_id = eng
        .add_source_m3u_bytes("Lista".into(), m3u.to_vec())
        .unwrap();

    let srcs = eng.epg_sources().unwrap();
    assert_eq!(srcs.len(), 1);
    assert_eq!(srcs[0].url, "http://auto.invalid/epg.xml");

    let manual = eng
        .add_epg_source("Manual".into(), "http://manual.invalid/epg.xml.gz".into())
        .unwrap();
    assert_eq!(
        eng.set_epg_source_offset(manual.id.clone(), -180).unwrap(),
        -180
    );
    eng.move_epg_source(manual.id.clone(), -1).unwrap();
    assert_eq!(eng.epg_sources().unwrap()[0].id, manual.id);

    // Lista de desejos + persistência de alerta já visto
    let wl = eng.add_epg_wishlist("Time Azul".into()).unwrap();
    assert_eq!(wl, vec!["Time Azul"]);
    assert_eq!(eng.epg_wishlist().unwrap(), vec!["Time Azul"]);
    eng.mark_epg_wishlist_seen("time azul|100".into()).unwrap();
    assert!(eng.remove_epg_wishlist("Time Azul".into()).unwrap().is_empty());

    // Tradução de códigos de erro (idioma atual e alternância via set_language)
    let pt = eng.epg_error_text("epg_invalid_url".into());
    assert_ne!(pt, "epg_invalid_url");
    eng.set_language("en".into());
    let en = eng.epg_error_text("epg_invalid_url".into());
    assert_ne!(en, "epg_invalid_url");
    assert_ne!(en, pt);
    eng.set_language("es".into());
    let es = eng.epg_error_text("epg_invalid_url".into());
    assert_ne!(es, en);

    // Tema sem programas não falha e devolve vazio
    let chs = eng.items_page(MediaKind::Live, None, None, 10).unwrap();
    assert_eq!(chs.total, 2);
    let _ = src_id;
    let topic_page = eng
        .epg_topic_now(EpgTopic::Sports, Some(EpgSportModality::Football), 0, 20)
        .unwrap();
    assert_eq!(topic_page.total, 0);
}

#[test]
fn ffi_android_set_epg_url_legacy_popula_guia_e_cache_ao_reabrir() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemSecrets(Mutex::new(HashMap::new())));

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let start_s = now - 600;
    let stop_s = now + 3000;
    let next_stop_s = now + 6600;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
        <tv>\
          <channel id=\"aurora.rj\"><display-name>Aurora RJ</display-name></channel>\
          <channel id=\"arena.br\"><display-name>ARENA</display-name></channel>\
          <programme channel=\"aurora.rj\" start=\"{}\" stop=\"{}\"><title>Jornal Ao Vivo</title><category>Noticias</category></programme>\
          <programme channel=\"aurora.rj\" start=\"{}\" stop=\"{}\"><title>Novela das Nove</title><category>Series</category></programme>\
          <programme channel=\"arena.br\" start=\"{}\" stop=\"{}\"><title>Time Azul x Time Verde</title><category>Futebol</category></programme>\
        </tv>",
        xmltv_timestamp_utc(start_s),
        xmltv_timestamp_utc(stop_s),
        xmltv_timestamp_utc(stop_s),
        xmltv_timestamp_utc(next_stop_s),
        xmltv_timestamp_utc(start_s),
        xmltv_timestamp_utc(stop_s),
    );
    let (epg_url, stop, srv) = spawn_xmltv_server(xml);

    let eng = Engine::new(
        dir.path().to_string_lossy().into_owned(),
        Arc::clone(&secrets),
        "TestAgent/1.0".into(),
    )
    .unwrap();

    let m3u = b"#EXTM3U\n\
#EXTINF:-1 tvg-id=\"aurora.rj\" group-title=\"Permitido\",BR | Aurora RJ HD\nhttp://srv.invalid/1.ts\n\
#EXTINF:-1 group-title=\"Restrito\",BR | ARENA HD\nhttp://srv.invalid/2.ts\n";
    let src_id = eng
        .add_source_m3u_bytes("Lista Android".into(), m3u.to_vec())
        .unwrap();

    eng.set_allowed_cleartext_hosts(vec!["127.0.0.1".into()]);

    // Uma consulta antes da carga não pode deixar um cache vazio válido para sempre,
    // mesmo sem listener de eventos registrado pela aplicação Android.
    let initial = eng.items_page(MediaKind::Live, None, None, 10).unwrap().items;
    let initial_ids: Vec<_> = initial.iter().map(|item| item.id.clone()).collect();
    assert!(eng.now_next(initial_ids).unwrap().iter().all(|entry| entry.now.is_none()));

    // Caminho legado Android (`set_epg_url` + `refresh_epg`)
    eng.set_epg_url(Some(epg_url.clone()));
    assert_eq!(eng.epg_url().as_deref(), Some(epg_url.as_str()));
    eng.refresh_epg();

    // Aguarda conclusão do import assíncrono pelo job
    for _ in 0..80 {
        let srcs = eng.epg_sources().unwrap();
        if srcs.iter().any(|s| s.programme_count > 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let items = eng.items_page(MediaKind::Live, None, None, 10).unwrap().items;
    assert_eq!(items.len(), 2);
    let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
    let nn = eng.now_next(ids.clone()).unwrap();
    assert_eq!(nn.len(), 2);
    assert_eq!(
        nn[0].now.as_ref().map(|p| p.title.as_str()),
        Some("Jornal Ao Vivo")
    );
    assert_eq!(
        nn[0].next.as_ref().map(|p| p.title.as_str()),
        Some("Novela das Nove")
    );
    assert_eq!(
        nn[1].now.as_ref().map(|p| p.title.as_str()),
        Some("Time Azul x Time Verde")
    );

    let win = eng.epg_window(ids.clone(), now - 1200, now + 7200).unwrap();
    let win_ch0: Vec<_> = win.iter().filter(|p| p.channel_id == ids[0]).collect();
    assert_eq!(win_ch0.len(), 2);

    // Tema + lista de desejos funcionam a partir das mesmas fontes migradas
    let sports = eng
        .epg_topic_now(EpgTopic::Sports, Some(EpgSportModality::Football), 0, 20)
        .unwrap();
    assert_eq!(sports.total, 1);
    eng.add_epg_wishlist("Time Azul".into()).unwrap();
    let wl = eng.epg_wishlist_matches().unwrap();
    assert_eq!(wl.len(), 1);
    assert_eq!(wl[0].programme_title, "Time Azul x Time Verde");
    eng.set_pin("1234".into()).unwrap();
    let kid = eng.add_profile("Criança".into()).unwrap();
    let adult = eng.snapshot().profile_id;
    let cat = eng.categories_for_source(src_id.clone(), MediaKind::Live, true).unwrap().into_iter().find(|c| c.name == "Permitido").unwrap();
    eng.set_child_policy(kid, ChildProfilePolicy { child: true, allowed: vec![ChildCategoryGrant { source_id: src_id, kind: MediaKind::Live, category_id: cat.id }] }, "1234".into()).unwrap();
    eng.select_profile(kid).unwrap();
    eng.add_epg_wishlist("Time Azul".into()).unwrap();
    assert_eq!(eng.epg_topic_now(EpgTopic::Sports, None, 0, 20).unwrap().total, 0);
    assert!(eng.epg_wishlist_matches().unwrap().is_empty());
    eng.select_profile_with_pin(adult, "1234".into()).unwrap();
    eng.mark_epg_wishlist_seen(wl[0].alert_key.clone()).unwrap();
    assert!(eng.epg_wishlist_matches().unwrap().is_empty());

    drop(eng);

    // Reabre o banco: cache de vínculos e já-avisado persistem
    let eng2 = Engine::new(
        dir.path().to_string_lossy().into_owned(),
        secrets,
        "TestAgent/1.0".into(),
    )
    .unwrap();
    let nn2 = eng2.now_next(ids).unwrap();
    assert_eq!(
        nn2[0].now.as_ref().map(|p| p.title.as_str()),
        Some("Jornal Ao Vivo")
    );
    assert!(eng2.epg_wishlist_matches().unwrap().is_empty());

    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();
}
