//! Testes do objeto `Engine` (lado Rust da ponte) com servidor local e cofre em memória.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use iptv_ffi::{
    AppSnapshot, Engine, EngineEvent, FfiError, ItemSort, KeyAction, MediaKind, OnboardingStep,
    ScreenId, SecretStore, StateListener, UiAction,
};

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);

impl SecretStore for Vault {
    fn set(&self, key: String, secret: String) -> bool {
        self.0.lock().unwrap().insert(key, secret);
        true
    }
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn delete(&self, key: String) -> bool {
        self.0.lock().unwrap().remove(&key);
        true
    }
}

#[derive(Default)]
struct Listener {
    states: Mutex<Vec<AppSnapshot>>,
    events: Mutex<Vec<EngineEvent>>,
}

impl StateListener for Listener {
    fn on_state(&self, state: AppSnapshot) {
        self.states.lock().unwrap().push(state);
    }
    fn on_event(&self, event: EngineEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn serve(handler: impl Fn(&str) -> String + Send + 'static) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    thread::spawn(move || {
        for req in server.incoming_requests() {
            let body = handler(req.url());
            let _ = req.respond(tiny_http::Response::from_string(body));
        }
    });
    base
}

const M3U: &str = "#EXTM3U\n\
#EXTINF:-1 tvg-id=\"a.br\" tvg-chno=\"5\" tvg-logo=\"http://l/a.png\" group-title=\"Notícias\",Canal Um\n#EXTVLCOPT:http-user-agent=Agente/1\nhttp://127.0.0.1:9/um.ts\n\
#EXTINF:-1 tvg-chno=\"6\" group-title=\"Esportes\",Canal Dois\nhttp://127.0.0.1:9/dois.ts\n\
#EXTINF:-1 group-title=\"Esportes\",Canal Três\nhttp://127.0.0.1:9/tres.ts\n";

fn engine(dir: &std::path::Path) -> Arc<Engine> {
    Engine::new(
        dir.to_string_lossy().into_owned(),
        Arc::new(Vault::default()),
        "Tarsio/test".into(),
    )
    .unwrap()
}

fn with_m3u(dir: &std::path::Path) -> (Arc<Engine>, String) {
    let base = serve(|_| M3U.to_string());
    let e = engine(dir);
    let id = e
        .add_source_m3u("Minha lista".into(), format!("{base}/l.m3u"), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    (e, id)
}

#[test]
fn onboarding_estado_inicial_e_avanco() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let s = e.snapshot();
    assert_eq!(s.screen, ScreenId::Onboarding);
    assert_eq!(s.onboarding_step, OnboardingStep::Welcome);
    assert!(s.sources.is_empty());
    e.dispatch(UiAction::OnboardingNext);
    assert_eq!(e.snapshot().onboarding_step, OnboardingStep::Language);
    e.dispatch(UiAction::OnboardingSkip);
    assert_eq!(e.snapshot().screen, ScreenId::Home);
    assert!(e.wait_idle(5_000));
    assert!(e.text("nav.live".into()).contains("vivo"));
    e.set_language("en".into());
    assert_eq!(e.text("nav.live".into()), "Live");
    // sem fonte, consultas de catálogo informam claramente
    assert!(matches!(
        e.categories(MediaKind::Live),
        Err(FfiError::NotFound { .. })
    ));
}

#[test]
fn catalogo_paginas_busca_numero_e_listener() {
    let dir = tempfile::tempdir().unwrap();
    let base = serve(|_| M3U.to_string());
    let e = engine(dir.path());
    e.dispatch(UiAction::OnboardingSkip);
    let l = Arc::new(Listener::default());
    e.set_listener(Some(l.clone()));
    let id = e
        .add_source_m3u("Lista".into(), format!("{base}/l.m3u"), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert!(l
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|ev| matches!(ev, EngineEvent::SourceRefreshed { channels: 3, .. })));
    assert!(!l.states.lock().unwrap().is_empty());

    let snap = e.snapshot();
    assert_eq!(snap.screen, ScreenId::Home); // a fonte adicionada tira do assistente
    assert_eq!(snap.sources.len(), 1);
    assert!(!snap.sources[0].busy);
    assert_eq!(snap.active_source_id.as_deref(), Some(id.as_str()));

    let cats = e.categories(MediaKind::Live).unwrap();
    assert_eq!(cats.len(), 2);
    let all = e.items_page(MediaKind::Live, None, None, 2).unwrap();
    assert_eq!((all.items.len(), all.total), (2, 3));
    let esp = e
        .items_page(MediaKind::Live, Some("Esportes".into()), None, 10)
        .unwrap();
    assert_eq!(esp.total, 2);

    let r = e.search("tres".into(), 10).unwrap();
    assert_eq!(r.channels.len(), 1);
    assert_eq!(r.channels[0].title, "Canal Três");
    let ch5 = e.channel_by_number(5).unwrap().unwrap();
    assert_eq!(ch5.title, "Canal Um");
    assert_eq!(ch5.tvg_id.as_deref(), Some("a.br"));
    assert!(e.channel_by_number(99).unwrap().is_none());

    let stats = e.source_stats(id).unwrap();
    assert_eq!(stats.channels, 3);
    assert!(stats.last_refresh.is_some());
    e.shutdown();
}

#[test]
fn reproducao_favoritos_e_cabecalhos() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    let ch = e.channel_by_number(5).unwrap().unwrap();
    let p = e
        .playback_request(MediaKind::Live, id.clone(), ch.id.clone())
        .unwrap();
    assert_eq!(p.url, "http://127.0.0.1:9/um.ts");
    assert!(p.is_live);
    assert!(p
        .headers
        .iter()
        .any(|h| h.name == "User-Agent" && h.value == "Agente/1"));

    assert!(!ch.favorite);
    e.set_favorite(MediaKind::Live, id.clone(), ch.id.clone(), true)
        .unwrap();
    assert_eq!(e.favorites(MediaKind::Live).unwrap().len(), 1);
    assert!(e.channel_by_number(5).unwrap().unwrap().favorite);
    e.set_favorite(MediaKind::Live, id, ch.id, false).unwrap();
    assert!(e.favorites(MediaKind::Live).unwrap().is_empty());
}

#[test]
fn perfis_pin_e_categoria_bloqueada() {
    let dir = tempfile::tempdir().unwrap();
    let (e, _) = with_m3u(dir.path());
    assert!(!e.has_pin().unwrap());
    assert!(matches!(
        e.lock_category(MediaKind::Live, "Esportes".into()),
        Err(FfiError::NoPin)
    ));
    assert!(matches!(
        e.set_pin("12".into()),
        Err(FfiError::Invalid { .. })
    ));
    e.set_pin("1234".into()).unwrap();
    assert!(e.verify_pin("1234".into()).unwrap());
    assert!(!e.verify_pin("0000".into()).unwrap());
    e.lock_category(MediaKind::Live, "Esportes".into()).unwrap();
    // bloqueada: as consultas normais recusam e os itens somem da lista geral
    assert!(matches!(
        e.items_page(MediaKind::Live, Some("Esportes".into()), None, 10),
        Err(FfiError::Locked)
    ));
    assert_eq!(
        e.items_page(MediaKind::Live, None, None, 10).unwrap().total,
        1
    );
    assert!(matches!(
        e.live_page_unlocked("Esportes".into(), 0, 10, "9999".into()),
        Err(FfiError::WrongPin)
    ));
    assert_eq!(
        e.live_page_unlocked("Esportes".into(), 0, 10, "1234".into())
            .unwrap()
            .items
            .len(),
        2
    );
    e.unlock_category(MediaKind::Live, "Esportes".into(), "1234".into())
        .unwrap();

    // perfis
    let p2 = e.add_profile("Crianças".into()).unwrap();
    assert_eq!(e.profiles().unwrap().len(), 2);
    e.select_profile(p2).unwrap();
    assert_eq!(e.snapshot().profile_id, p2);
    e.remove_profile(p2).unwrap();
    assert_eq!(e.snapshot().profile_id, 1);
}

#[test]
fn configuracoes_exportar_importar_e_teclas() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    e.set_buffer_ms(90_000);
    e.set_audio_passthrough(true);
    e.set_light_mode(true);
    assert!(e.wait_idle(5_000));
    let s = e.snapshot();
    assert_eq!(s.buffer_ms, 50_000);
    assert!(s.audio_passthrough && s.light_mode && !s.show_logos);

    assert_eq!(e.map_key(19), Some(KeyAction::Up));
    assert_eq!(e.map_key(10), Some(KeyAction::Digit { value: 3 }));
    e.remap_key(183, KeyAction::Ok);
    assert_eq!(e.map_key(183), Some(KeyAction::Ok));
    e.reset_keys();
    assert_eq!(e.map_key(183), None);

    let json = e.export_config();
    assert!(!json.contains("password"));
    // importa em outra instalação
    let dir2 = tempfile::tempdir().unwrap();
    let e2 = engine(dir2.path());
    let rep = e2.import_config(json).unwrap();
    assert_eq!(rep.sources, 1);
    assert!(e2.wait_idle(20_000));
    assert!(e2.snapshot().audio_passthrough);
    assert_eq!(e2.snapshot().buffer_ms, 50_000);
    assert_eq!(e2.snapshot().sources[0].id, id);
    assert!(matches!(
        e2.import_config("{}".into()),
        Err(FfiError::Invalid { .. })
    ));
}

#[test]
fn xtream_series_filmes_e_progresso() {
    let base = serve(|url| {
        let q = url.split('?').nth(1).unwrap_or("");
        let has = |k: &str| q.contains(k);
        if !has("password=pw") {
            return r#"{"user_info":{"auth":0}}"#.into();
        }
        if has("action=get_live_categories") {
            r#"[{"category_id":"1","category_name":"Abertos"}]"#.into()
        } else if has("action=get_live_streams") {
            r#"[{"num":1,"name":"Canal","stream_id":10,"category_id":"1"}]"#.into()
        } else if has("action=get_vod_categories") {
            r#"[{"category_id":"2","category_name":"Cinema"}]"#.into()
        } else if has("action=get_vod_streams") {
            r#"[{"name":"Filme Bom","stream_id":50,"category_id":"2","container_extension":"mp4"}]"#
                .into()
        } else if has("action=get_series_categories") {
            r#"[{"category_id":"3","category_name":"Séries"}]"#.into()
        } else if has("action=get_series_info") {
            r#"{"info":{"plot":"Enredo"},"episodes":{"1":[{"id":"501","episode_num":1,"title":"Um","container_extension":"mkv","info":{"duration_secs":1200}}],"2":[{"id":"601","episode_num":1,"title":"Dois","container_extension":"mkv"}]}}"#.into()
        } else if has("action=get_series") {
            r#"[{"series_id":9,"name":"Minha Série","category_id":"3"}]"#.into()
        } else if has("action=get_vod_info") {
            r#"{"info":{"plot":"Sinopse do filme","releasedate":"2021-02-03"}}"#.into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let id = e
        .add_source_xtream("Painel".into(), base, "ana".into(), "pw".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert!(e.snapshot().sources[0].error.is_none());

    let movies = e.items_page(MediaKind::Movie, None, None, 10).unwrap();
    assert_eq!(movies.total, 1);
    let m = e
        .vod_info(id.clone(), movies.items[0].id.clone())
        .unwrap()
        .unwrap();
    assert_eq!(m.plot.as_deref(), Some("Sinopse do filme"));
    assert_eq!(m.year, Some(2021));
    let pb = e
        .playback_request(MediaKind::Movie, id.clone(), m.id.clone())
        .unwrap();
    assert!(pb.url.contains("/movie/ana/pw/50.mp4"), "{}", pb.url);
    assert_eq!(pb.resume_secs, 0);

    let series = e.items_page(MediaKind::Series, None, None, 10).unwrap();
    let det = e
        .series_info(id.clone(), series.items[0].id.clone())
        .unwrap()
        .unwrap();
    assert_eq!(det.seasons.len(), 2);
    assert_eq!(det.item.plot.as_deref(), Some("Enredo"));
    let ep = det.seasons[0].episodes[0].clone();
    assert_eq!(ep.title, "Um");

    // progresso -> retomar e "continuar assistindo"
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        300,
        Some(1200),
    )
    .unwrap();
    let pe = e
        .playback_request(MediaKind::Episode, id.clone(), ep.id.clone())
        .unwrap();
    assert_eq!(pe.resume_secs, 300);
    assert!(pe.url.contains("/series/ana/pw/501.mkv"), "{}", pe.url);
    let cw = e.continue_watching(10).unwrap();
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].subtitle.as_deref(), Some("Minha Série"));
    // menos de 30 s assistidos não conta como "em andamento"
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        10,
        Some(1200),
    )
    .unwrap();
    assert!(e.continue_watching(10).unwrap().is_empty());
    // marcar como assistido manualmente: aparece em watched_ids, some de continuar e desmarca
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        300,
        Some(1200),
    )
    .unwrap();
    assert!(e.watched_ids(MediaKind::Episode).unwrap().is_empty());
    e.set_watched(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        true,
        Some(1200),
    )
    .unwrap();
    assert_eq!(
        e.watched_ids(MediaKind::Episode).unwrap(),
        vec![ep.id.clone()]
    );
    assert!(e.continue_watching(10).unwrap().is_empty());
    let w = e.series_watch_counts().unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].watched, w[0].total), (1, 2));
    e.set_watched(MediaKind::Episode, id.clone(), ep.id.clone(), false, None)
        .unwrap();
    assert!(e.watched_ids(MediaKind::Episode).unwrap().is_empty());
    assert!(e.series_watch_counts().unwrap().is_empty());
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        300,
        Some(1200),
    )
    .unwrap();
    // concluído (acima de 95%) sai da lista e retoma do início
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        1190,
        Some(1200),
    )
    .unwrap();
    assert!(e.continue_watching(10).unwrap().is_empty());
    assert_eq!(
        e.playback_request(MediaKind::Episode, id, ep.id)
            .unwrap()
            .resume_secs,
        0
    );
}

#[test]
fn epg_agora_proximo_e_janela() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let fmt = |t: i64| {
        let c = iptv_core::timeutil::to_civil(t);
        format!(
            "{:04}{:02}{:02}{:02}{:02}{:02} +0000",
            c.year, c.month, c.day, c.hour, c.minute, 0
        )
    };
    let xml = format!(
        "<tv><channel id=\"a.br\"><display-name>Um</display-name></channel>\
<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Jornal</title></programme>\
<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Novela</title></programme></tv>",
        fmt(now - 1800),
        fmt(now + 1800),
        fmt(now + 1800),
        fmt(now + 5400)
    );
    assert_eq!(e.import_epg_bytes(xml.into_bytes()).unwrap(), 2);
    let ch = e.channel_by_number(5).unwrap().unwrap();
    let nn = e.now_next(vec![ch.id.clone()]).unwrap();
    assert_eq!(nn[0].now.as_ref().unwrap().title, "Jornal");
    assert_eq!(nn[0].next.as_ref().unwrap().title, "Novela");
    assert!(nn[0].progress > 0.4 && nn[0].progress < 0.6);
    let w = e.epg_window(vec![ch.id], now - 3600, now + 7200).unwrap();
    assert_eq!(w.len(), 2);
    // canal sem tvg-id: sem programação, mas sem erro
    let sem = e.channel_by_number(6).unwrap().unwrap();
    assert!(e.now_next(vec![sem.id]).unwrap()[0].now.is_none());
    let _ = id;
}

#[test]
fn m3u_por_bytes_funciona_offline() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let id = e
        .add_source_m3u_bytes("Arquivo".into(), M3U.as_bytes().to_vec())
        .unwrap();
    assert_eq!(e.snapshot().sources.len(), 1);
    assert_eq!(
        e.items_page(MediaKind::Live, None, None, 10).unwrap().total,
        3
    );
    // atualizar relê o arquivo guardado
    e.refresh_source(id);
    assert!(e.wait_idle(10_000));
    assert!(e.snapshot().sources[0].error.is_none());
    assert!(matches!(
        e.add_source_m3u("x".into(), "ftp://x".into(), None, None),
        Err(FfiError::Invalid { .. })
    ));
}

#[test]
fn busca_dentro_da_categoria() {
    let dir = tempfile::tempdir().unwrap();
    let (e, _id) = with_m3u(dir.path());
    // "canal" casa com os três; restrito a Esportes, só dois
    let todos = e
        .search_in(MediaKind::Live, None, "canal".into(), 50)
        .unwrap();
    assert_eq!(todos.len(), 3);
    let esp = e
        .search_in(MediaKind::Live, Some("Esportes".into()), "canal".into(), 50)
        .unwrap();
    assert_eq!(esp.len(), 2);
    let um = e
        .search_in(MediaKind::Live, Some("Esportes".into()), "dois".into(), 50)
        .unwrap();
    assert_eq!(um.len(), 1);
    assert_eq!(um[0].title, "Canal Dois");
    assert!(e
        .search_in(MediaKind::Live, Some("Notícias".into()), "dois".into(), 50)
        .unwrap()
        .is_empty());
    assert!(e
        .search_in(MediaKind::Movie, None, "x".into(), 5)
        .unwrap()
        .is_empty());
    assert!(matches!(
        e.search_in(MediaKind::Episode, None, "x".into(), 5),
        Err(FfiError::Invalid { .. })
    ));
}

#[test]
fn dns_e_servidor_alternativo_persistem() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    assert_eq!(e.dns_settings().mode, "system");
    e.set_dns("custom".into(), "9.9.9.9".into()).unwrap();
    assert_eq!(e.dns_settings().mode, "custom");
    assert_eq!(e.dns_settings().custom, "9.9.9.9");
    e.set_dns("google".into(), "ignorado".into()).unwrap();
    assert_eq!(e.dns_settings().custom, "");

    assert!(e.alt_server(id.clone()).is_none());
    assert!(e.set_alt_server(id.clone(), Some("a b".into())).is_err());
    e.set_alt_server(id.clone(), Some("10.1.1.1:8080".into()))
        .unwrap();
    let pb = e
        .playback_request(MediaKind::Live, id.clone(), "x".into())
        .err();
    assert!(pb.is_some()); // canal inexistente, mas o servidor alternativo não quebra nada
    e.pref_set("ultimo".into(), Some("canal-1".into())).unwrap();
    assert_eq!(e.pref_get("ultimo".into()).as_deref(), Some("canal-1"));
    e.pref_set("ultimo".into(), None).unwrap();
    assert_eq!(e.pref_get("ultimo".into()), None);
    e.shutdown();
    drop(e);

    // reabrir mantém DNS e servidor alternativo
    let e2 = engine(dir.path());
    assert_eq!(e2.dns_settings().mode, "google");
    assert_eq!(e2.alt_server(id).as_deref(), Some("10.1.1.1:8080"));
}

/// Bases do IMDb sintéticas (gzip) servidas localmente.
fn serve_imdb() -> String {
    use std::io::Write;
    let gz = |t: &str| {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(t.as_bytes()).unwrap();
        e.finish().unwrap()
    };
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    thread::spawn(move || {
        for req in server.incoming_requests() {
            let body = match req.url() {
                "/title.akas.tsv.gz" => gz(
                    "titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n",
                ),
                "/title.basics.tsv.gz" => gz(concat!(
                    "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n",
                    "tt7\tmovie\tFilme Bom\tFilme Bom\t0\t2020\t\\N\t100\tDrama\n",
                    "tt8\ttvSeries\tMinha Serie\tMinha Serie\t0\t2015\t\\N\t40\tDrama\n"
                )),
                "/title.ratings.tsv.gz" => {
                    gz("tconst\taverageRating\tnumVotes\ntt7\t7.8\t151000\ntt8\t8.4\t90000\n")
                }
                _ => Vec::new(),
            };
            if req.method() == &tiny_http::Method::Head {
                let _ = req.respond(tiny_http::Response::empty(200));
            } else {
                let _ = req.respond(tiny_http::Response::from_data(body));
            }
        }
    });
    base
}

#[test]
fn notas_do_imdb_aparecem_nos_itens_e_ordenam() {
    let base = serve(|url| {
        let q = url.split('?').nth(1).unwrap_or("");
        let has = |k: &str| q.contains(k);
        if has("action=get_live_categories") {
            "[]".into()
        } else if has("action=get_vod_categories") {
            r#"[{"category_id":"2","category_name":"FILMES | DRAMA"}]"#.into()
        } else if has("action=get_vod_streams") {
            r#"[{"name":"Filme Bom (2020)","stream_id":50,"category_id":"2"},{"name":"Outro Filme","stream_id":51,"category_id":"2"}]"#.into()
        } else if has("action=get_series_categories") {
            r#"[{"category_id":"3","category_name":"SÉRIES | DRAMA"}]"#.into()
        } else if has("action=get_series") {
            r#"[{"series_id":9,"name":"Minha Série","category_id":"3"}]"#.into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    e.add_source_xtream("Painel".into(), base, "ana".into(), "pw".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert_eq!(e.imdb_status().ratings, 0);
    assert!(!e.imdb_auto_check(), "a primeira vez é sempre a pedido");

    e.imdb_set_mirror(serve_imdb()).unwrap();
    e.imdb_start(false);
    assert!(e.wait_idle(30_000));
    let st = e.imdb_status();
    assert_eq!((st.error, st.ratings), (None, 2));

    let page = e
        .items_page_sorted(MediaKind::Movie, None, None, 10, ItemSort::Rating, 0)
        .unwrap();
    assert_eq!(page.items[0].title, "Filme Bom (2020)");
    assert_eq!(page.items[0].imdb_rating, Some(7.8));
    assert_eq!(page.items[0].imdb_votes, Some(151_000));
    assert_eq!(page.items[1].imdb_rating, None);
    let only = e
        .items_page_sorted(MediaKind::Movie, None, None, 10, ItemSort::Default, 70)
        .unwrap();
    assert_eq!((only.total, only.items.len()), (1, 1));
    let s = e.items_page(MediaKind::Series, None, None, 10).unwrap();
    assert_eq!(s.items[0].imdb_rating, Some(8.4));
    assert!(e.imdb_attribution().contains("IMDb"));
}

#[test]
fn m3u_classificada_filmes_series_episodios_progresso_e_cursor() {
    const LISTA: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Abertos\",Canal Um\nhttp://127.0.0.1:9/live/u/p/1.ts\n\
#EXTINF:-1 group-title=\"Ação\",Filme A\nhttp://127.0.0.1:9/movie/u/p/10.mp4\n\
#EXTINF:-1 group-title=\"Ação\",Filme B\nhttp://127.0.0.1:9/movie/u/p/11.mp4\n\
#EXTINF:-1 group-title=\"Ação\",Filme C\nhttp://127.0.0.1:9/movie/u/p/12.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E02 - Plano\nhttp://127.0.0.1:9/series/u/p/21.mkv\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E01\nhttp://127.0.0.1:9/series/u/p/20.mkv\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S02E01\nhttp://127.0.0.1:9/series/u/p/22.mkv\n";
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let src = e
        .add_source_m3u_bytes("Lista".into(), LISTA.as_bytes().to_vec())
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert_eq!(
        e.items_page(MediaKind::Live, None, None, 10).unwrap().total,
        1
    );
    // filmes por cursor: 2 + 1, sem repetir
    let p1 = e.items_page(MediaKind::Movie, None, None, 2).unwrap();
    assert_eq!((p1.total, p1.items.len()), (3, 2));
    let cur = p1.next_cursor.clone().expect("há mais filmes");
    let p2 = e.items_page(MediaKind::Movie, None, Some(cur), 2).unwrap();
    assert_eq!(p2.items.len(), 1);
    assert!(p2.next_cursor.is_none());
    assert_eq!(p2.items[0].title, "Filme C");
    assert_eq!(e.categories(MediaKind::Movie).unwrap()[0].id, "Ação");
    // série com temporadas e episódios
    let series = e.items_page(MediaKind::Series, None, None, 10).unwrap();
    assert_eq!(series.items.len(), 1);
    let det = e
        .series_info(src.clone(), series.items[0].id.clone())
        .unwrap()
        .unwrap();
    assert_eq!(det.seasons.len(), 2);
    assert_eq!(det.seasons[0].episodes.len(), 2);
    let ep1 = det.seasons[0].episodes[0].clone();
    assert_eq!(ep1.episode, Some(1));
    // reproduz o episódio, grava progresso, marca assistido e aparece em "continuar"
    let info = e
        .playback_request(MediaKind::Episode, src.clone(), ep1.id.clone())
        .unwrap();
    assert!(info.url.ends_with("/series/u/p/20.mkv"));
    e.save_progress(
        MediaKind::Episode,
        src.clone(),
        ep1.id.clone(),
        120,
        Some(2400),
    )
    .unwrap();
    let cont = e.continue_watching(5).unwrap();
    assert_eq!(cont.len(), 1);
    assert_eq!(cont[0].subtitle.as_deref(), Some("Casa de Papel"));
    e.set_watched(
        MediaKind::Episode,
        src.clone(),
        ep1.id.clone(),
        true,
        Some(2400),
    )
    .unwrap();
    assert_eq!(
        e.watched_ids(MediaKind::Episode).unwrap(),
        vec![ep1.id.clone()]
    );
    let w = e.series_watch_counts().unwrap();
    assert_eq!((w[0].watched, w[0].total), (1, 3));
    // filme: busca por categoria com FTS (sem acento) e reprodução
    let achados = e
        .search_in(MediaKind::Movie, Some("Ação".into()), "filme b".into(), 10)
        .unwrap();
    assert_eq!(achados.len(), 1);
    let busca = e.search("casa pap".into(), 10).unwrap();
    assert_eq!(busca.series.len(), 1);
    let pb = e
        .playback_request(MediaKind::Movie, src, achados[0].id.clone())
        .unwrap();
    assert!(pb.url.ends_with("/movie/u/p/11.mp4"));
}
