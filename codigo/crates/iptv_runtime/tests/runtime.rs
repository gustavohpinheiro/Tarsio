// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes do executor nativo com servidor HTTP local (tiny_http) e SQLite em arquivo temporário.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use iptv_app::{Action, Screen};
use iptv_core::model::{CategoryKind, Source, SourceKind};
use iptv_core::access::{CategoryGrant, ChildPolicy};
use iptv_core::secrets::{MemorySecretStore, SecretStore};
use iptv_net::NetConfig;
use iptv_runtime::{Runtime, RuntimeEvent, PASSWORD_PLACEHOLDER};

/// Servidor de testes: `handler(path_e_query) -> (status, corpo)`.
struct Srv {
    base: String,
    hits: Arc<Mutex<Vec<String>>>,
}

fn serve(handler: impl Fn(&str) -> (u16, String) + Send + 'static) -> Srv {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    let hits = Arc::new(Mutex::new(Vec::new()));
    let h2 = Arc::clone(&hits);
    thread::spawn(move || {
        for req in server.incoming_requests() {
            let url = req.url().to_string();
            h2.lock().unwrap().push(url.clone());
            let (status, body) = handler(&url);
            let _ = req.respond(tiny_http::Response::from_string(body).with_status_code(status));
        }
    });
    Srv { base, hits }
}

const M3U: &str = "#EXTM3U url-tvg=\"http://epg.invalid/guia.xml\"\n\
#EXTINF:-1 tvg-id=\"a.br\" tvg-chno=\"1\" group-title=\"Notícias\",Canal Um\nhttp://127.0.0.1:9/um.ts\n\
#EXTINF:-1 group-title=\"Esportes\",Canal Dois\nhttp://127.0.0.1:9/dois.ts\n\
#EXTINF:-1 group-title=\"Esportes\",Canal Três\nhttp://127.0.0.1:9/tres.ts\n";

fn m3u_source(id: &str, url: &str) -> Source {
    Source {
        id: id.into(),
        name: format!("Lista {id}"),
        kind: SourceKind::M3uUrl,
        url: url.into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

fn open(dir: &std::path::Path, secrets: Arc<dyn SecretStore>) -> Runtime {
    Runtime::open(&Runtime::db_path_in(dir), secrets, NetConfig::default()).unwrap()
}

fn idle(rt: &Runtime) {
    assert!(
        rt.wait_idle(Duration::from_secs(20)),
        "trabalhos não terminaram"
    );
}

#[test]
fn perfil_infantil_filtra_pagina_e_resolucao_por_numero() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = m3u_source("s1", "http://127.0.0.1:9/lista");
    rt.write(|st| st.add_source(&source).unwrap());
    rt.dispatch(Action::SourcesLoaded(vec![source]));
    rt.dispatch(Action::SourceFetched { source_id: "s1".into(), bytes: Arc::from(M3U.as_bytes()) });
    idle(&rt);
    let (id, category) = rt.write(|st| {
        let id = st.add_profile("Criança").unwrap();
        st.set_pin("1234").unwrap();
        let cat = st.categories("s1", CategoryKind::Live, false).unwrap().into_iter().find(|c| c.name == "Esportes").unwrap().id;
        st.set_child_policy(id, &ChildPolicy { child: true, allowed: vec![CategoryGrant { source_id: "s1".into(), kind: CategoryKind::Live, category_id: cat.clone() }] }, "1234").unwrap();
        (id, cat)
    });
    rt.dispatch(Action::SelectProfile { id: id.to_string(), name: "Criança".into() });
    assert_eq!(rt.read(|st| st.get_setting("active_profile").unwrap()), Some(id.to_string()));
    idle(&rt);
    let snap = rt.snapshot();
    assert_eq!(snap.catalog.total, 2);
    assert!(snap.catalog.visible.iter().all(|c| c.category_id.as_deref() == Some(category.as_str())));
    rt.dispatch(Action::Navigate(Screen::Live));
    rt.dispatch(Action::Key(iptv_app::keys::Key::Digit(1)));
    rt.dispatch(Action::Key(iptv_app::keys::Key::Ok));
    idle(&rt);
    assert!(rt.snapshot().sessions.is_empty());
    rt.dispatch(Action::SelectProfile { id: "1".into(), name: "Padrão".into() });
    assert_eq!(rt.snapshot().profile.id, id.to_string());
    assert!(rt.select_profile(1, "Padrão".into(), Some("0000")).is_err());
    rt.select_profile(1, "Padrão".into(), Some("1234")).unwrap();
    assert_eq!(rt.snapshot().profile.id, "1");
    rt.set_child_policy(1, &ChildPolicy { child: true, allowed: vec![] }, "1234").unwrap();
    assert!(rt.snapshot().catalog.visible.is_empty());
    assert!(rt.snapshot().last_channel.is_none());
    idle(&rt);
    assert_eq!(rt.snapshot().catalog.total, 0);
}

#[test]
fn perfil_infantil_sem_pin_filtra_e_permite_sair() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = m3u_source("s1", "http://127.0.0.1:9/lista");
    rt.write(|st| st.add_source(&source).unwrap());
    rt.dispatch(Action::SourcesLoaded(vec![source]));
    rt.dispatch(Action::SourceFetched { source_id: "s1".into(), bytes: Arc::from(M3U.as_bytes()) });
    idle(&rt);
    let id = rt.write(|st| {
        let id = st.add_profile("Criança").unwrap();
        st.set_child_policy(id, &ChildPolicy { child: true, allowed: vec![] }, "").unwrap();
        id
    });
    rt.select_profile(id, "Criança".into(), None).unwrap();
    idle(&rt);
    assert_eq!(rt.snapshot().catalog.total, 0);
    rt.select_profile(1, "Padrão".into(), None).unwrap();
    assert_eq!(rt.snapshot().profile.id, "1");
}

#[test]
fn alternativo_falho_tenta_o_principal_em_sequencia() {
    let principal = serve(|_| (200, M3U.to_string()));
    let alt = serve(|_| (503, "indisponivel".to_string()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let src = m3u_source("s1", &format!("{}/lista.m3u", principal.base));
    rt.dispatch(Action::AddSource(src.clone()));
    idle(&rt);
    principal.hits.lock().unwrap().clear();
    rt.set_alt_server("s1", Some(alt.base.trim_start_matches("http://"))).unwrap();

    let cancel = Arc::new(AtomicBool::new(false));
    let stats = rt.refresh_source_blocking(&src, &cancel).expect("o principal deve salvar a atualização");
    assert_eq!(stats.channels, 3);
    assert_eq!(alt.hits.lock().unwrap().len(), 1);
    assert_eq!(principal.hits.lock().unwrap().len(), 1);
}

#[test]
fn adicionar_fonte_m3u_baixa_grava_e_reinjeta_actions() {
    let srv = serve(|_| (200, M3U.to_string()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let ev = Arc::clone(&events);
    rt.set_listener(Some(Arc::new(move |e| ev.lock().unwrap().push(e))));

    rt.dispatch(Action::AddSource(m3u_source(
        "s1",
        &format!("{}/lista.m3u", srv.base),
    )));
    idle(&rt);

    // catálogo no SQLite
    let (n, cats) = rt.read(|st| {
        (
            st.channel_count("s1", None).unwrap(),
            st.categories("s1", CategoryKind::Live, false).unwrap(),
        )
    });
    assert_eq!(n, 3);
    assert_eq!(cats.len(), 2);
    // as URLs de EPG declaradas ficam guardadas, mas não são baixadas sozinhas
    let epg = rt.read(|st| st.get_setting("epg_urls:s1").unwrap().unwrap());
    assert!(epg.contains("epg.invalid"));
    assert_eq!(srv.hits.lock().unwrap().len(), 1);

    // PlaylistParsed foi reinjetado: o reduzidor pediu a página e o estado a recebeu
    let snap = rt.snapshot();
    assert_eq!(snap.catalog.total, 3);
    assert_eq!(snap.catalog.visible.len(), 3);
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, RuntimeEvent::SourceRefreshed { channels: 3, .. })));

    // fontes persistidas sobrevivem à reabertura
    drop(rt);
    let rt2 = open(dir.path(), Arc::new(MemorySecretStore::new()));
    assert_eq!(rt2.snapshot().sources.len(), 1);
    assert_eq!(rt2.read(|st| st.channel_count("s1", None).unwrap()), 3);
    idle(&rt2);
    assert_eq!(rt2.snapshot().catalog.total, 3);
}

#[test]
fn painel_detecta_guia_e_guarda_url_no_cofre() {
    let srv = serve(|url| if url.starts_with("/get.php") {
        (200, "#EXTM3U\n#EXTINF:-1,Canal FHD\nhttp://127.0.0.1:9/live/u/p/123.ts\n".into())
    } else if url.starts_with("/xmltv.php") { (200, "<tv></tv>".into()) } else { (404, String::new()) });
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    let rt = open(dir.path(), Arc::clone(&secrets));
    let source = m3u_source("s", &format!("{}/get.php?username=user&password=secret", srv.base));
    rt.dispatch(Action::AddSource(source)); idle(&rt);
    let sources = rt.read(|st| st.epg_sources().unwrap());
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].name, "Automático do provedor");
    assert!(!sources[0].url.contains("password="));
    let key = sources[0].url.strip_prefix("epg-secret://").unwrap();
    assert!(secrets.get(key).unwrap().unwrap().contains("password=secret"));
    assert_eq!(srv.hits.lock().unwrap().iter().filter(|url| url.starts_with("/xmltv.php")).count(), 1);
}

#[test]
fn configuracoes_persistem() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    rt.dispatch(Action::SetLightMode(true));
    rt.dispatch(Action::SetLanguage(iptv_app::i18n::Lang::Es));
    idle(&rt);
    drop(rt);
    let rt2 = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let s = rt2.snapshot();
    assert!(s.settings.light_mode);
    assert_eq!(s.settings.language, iptv_app::i18n::Lang::Es);
    let _ = Screen::Home;
}

#[test]
fn falha_http_gera_aviso_e_mantem_catalogo_anterior() {
    let fail = Arc::new(AtomicBool::new(false));
    let f2 = Arc::clone(&fail);
    let srv = serve(move |_| {
        if f2.load(Ordering::Relaxed) {
            (500, "erro".into())
        } else {
            (200, M3U.to_string())
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let src = m3u_source("s1", &format!("{}/l.m3u", srv.base));
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = Arc::clone(&events);
    rt.set_listener(Some(Arc::new(move |event| captured.lock().unwrap().push(event))));
    rt.dispatch(Action::AddSource(src.clone()));
    idle(&rt);
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);

    fail.store(true, Ordering::Relaxed);
    rt.dispatch(Action::RefreshSource("s1".into()));
    idle(&rt);
    assert!(rt.last_error("s1").is_some());
    assert_eq!(rt.last_error_details("s1").unwrap().1, "provider_down");
    assert!(events.lock().unwrap().iter().any(|event| matches!(event,
        RuntimeEvent::SourceRefreshFailed { code, .. } if code == "provider_down")));
    assert!(matches!(
        rt.snapshot().notice,
        Some(iptv_app::state::Notice::FetchFailed { .. })
    ));
    // catálogo antigo intacto
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
    assert!(rt.busy_sources().is_empty());
}

#[test]
fn lista_desligada_nao_conecta_ao_provedor_e_mantem_catalogo() {
    let srv = serve(move |_| (200, M3U.to_string()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    rt.dispatch(Action::AddSource(m3u_source("s1", &format!("{}/l.m3u", srv.base))));
    idle(&rt);
    let hits = srv.hits.lock().unwrap().len();
    assert!(hits > 0);
    rt.write(|st| {
        let mut selection = st.source_selection().unwrap();
        selection.set("s1", false);
        st.save_source_selection(&selection).unwrap();
    });
    rt.dispatch(Action::RefreshSource("s1".into()));
    idle(&rt);
    assert_eq!(srv.hits.lock().unwrap().len(), hits, "lista desligada não pode abrir conexão");
    assert!(rt.busy_sources().is_empty());
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
    rt.write(|st| {
        let mut selection = st.source_selection().unwrap();
        selection.all();
        st.save_source_selection(&selection).unwrap();
    });
    rt.dispatch(Action::RefreshSource("s1".into()));
    idle(&rt);
    assert!(srv.hits.lock().unwrap().len() > hits);
}

#[test]
fn atualizacao_entrega_codigo_tipado_para_cada_http_sem_expor_segredo() {
    use std::sync::atomic::AtomicU16;
    use std::time::Instant;
    let status = Arc::new(AtomicU16::new(200));
    let response = Arc::clone(&status);
    let srv = serve(move |_| {
        let code = response.load(Ordering::Relaxed);
        (code, if code == 200 { M3U.into() } else { "erro".into() })
    });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&events);
    rt.set_listener(Some(Arc::new(move |event| captured.lock().unwrap().push((event, Instant::now())))));
    rt.dispatch(Action::AddSource(m3u_source("s1", &format!("{}/l.m3u?password=SEGREDO", srv.base))));
    idle(&rt);
    for (http, expected) in [(401, "auth"), (403, "forbidden"), (404, "removed"),
        (429, "rate_limited"), (500, "provider_down"), (503, "provider_down")] {
        events.lock().unwrap().clear();
        status.store(http, Ordering::Relaxed);
        let start = Instant::now();
        rt.dispatch(Action::RefreshSource("s1".into()));
        idle(&rt);
        let (message, code) = rt.last_error_details("s1").unwrap();
        assert_eq!(code, expected);
        assert!(!message.contains("SEGREDO"));
        let captured = events.lock().unwrap();
        let (_, when) = captured.iter().find(|(event, _)| matches!(event,
            RuntimeEvent::SourceRefreshFailed { code, message, .. }
                if code == expected && !message.contains("SEGREDO"))).unwrap();
        if std::env::var_os("FALHAS_MEDIR").is_some() {
            println!("TEMPO android_evento {http} {:.1}", when.duration_since(start).as_secs_f64() * 1000.0);
        }
        drop(captured);
        assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
    }
}

#[test]
fn atualizacao_por_timeout_emite_codigo_e_preserva_catalogo() {
    let stalled = Arc::new(AtomicBool::new(false));
    let response = Arc::clone(&stalled);
    let srv = serve(move |_| {
        if response.load(Ordering::Relaxed) { thread::sleep(Duration::from_millis(2500)); }
        (200, M3U.into())
    });
    let dir = tempfile::tempdir().unwrap();
    let cfg = NetConfig { timeout: Duration::from_millis(1500), connect_timeout: Duration::from_millis(1500), ..NetConfig::default() };
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), cfg).unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&events);
    rt.set_listener(Some(Arc::new(move |event| captured.lock().unwrap().push(event))));
    rt.dispatch(Action::AddSource(m3u_source("s1", &format!("{}/l.m3u", srv.base))));
    idle(&rt);
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
    stalled.store(true, Ordering::Relaxed);
    let start = std::time::Instant::now();
    rt.dispatch(Action::RefreshSource("s1".into()));
    idle(&rt);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(rt.last_error_details("s1").unwrap().1, "timeout");
    assert!(events.lock().unwrap().iter().any(|event| matches!(event,
        RuntimeEvent::SourceRefreshFailed { code, .. } if code == "timeout")));
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
}

#[test]
fn novo_trabalho_com_a_mesma_chave_cancela_o_anterior() {
    // servidor lento: a primeira atualização é cancelada ao disparar a segunda
    let calls = Arc::new(Mutex::new(0u32));
    let c2 = Arc::clone(&calls);
    let srv = serve(move |_| {
        let n = {
            let mut g = c2.lock().unwrap();
            *g += 1;
            *g
        };
        if n == 1 {
            thread::sleep(Duration::from_millis(1500));
        }
        (200, M3U.to_string())
    });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let src = m3u_source("s1", &format!("{}/l.m3u", srv.base));
    rt.dispatch(Action::AddSource(src));
    thread::sleep(Duration::from_millis(300));
    rt.dispatch(Action::RefreshSource("s1".into()));
    idle(&rt);
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
    // sem aviso de falha: o cancelamento não é erro
    assert!(rt.snapshot().notice.is_none());
}

#[test]
fn cancelar_pela_chave_interrompe_download() {
    let srv = serve(|_| {
        thread::sleep(Duration::from_millis(800));
        (200, M3U.to_string())
    });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    rt.dispatch(Action::AddSource(m3u_source(
        "s1",
        &format!("{}/l.m3u", srv.base),
    )));
    thread::sleep(Duration::from_millis(200));
    rt.cancel("fetch:s1");
    idle(&rt);
    // o cancelamento só é observado entre leituras; o catálogo ou está completo ou ausente
    let n = rt.read(|st| st.channel_count("s1", None).unwrap());
    assert!(n == 0 || n == 3);
    assert!(rt.last_error("s1").is_none());
}

fn xtream_handler(url: &str) -> (u16, String) {
    let q = url.split('?').nth(1).unwrap_or("");
    let has = |k: &str| q.contains(k);
    if !has("password=segredo") {
        return (200, r#"{"user_info":{"auth":0}}"#.into());
    }
    let body = if has("action=get_live_categories") {
        r#"[{"category_id":"1","category_name":"Abertos"}]"#
    } else if has("action=get_live_streams") {
        r#"[{"num":7,"name":"Canal Xt","stream_id":101,"category_id":"1","epg_channel_id":"xt.br","tv_archive":1,"tv_archive_duration":3}]"#
    } else if has("action=get_vod_categories") {
        r#"[{"category_id":"20","category_name":"Drama"}]"#
    } else if has("action=get_vod_streams") {
        r#"[{"name":"Filme X","stream_id":5,"category_id":"20","container_extension":"mkv","rating":"7.5"}]"#
    } else if has("action=get_series_categories") {
        r#"[{"category_id":"30","category_name":"Séries"}]"#
    } else if has("action=get_series_info") {
        r#"{"info":{"plot":"Sinopse boa","cover":"http://c/capa.jpg"},"episodes":{"1":[{"id":"9001","episode_num":1,"title":"Piloto","container_extension":"mp4"},{"id":"9002","episode_num":2,"title":"Dois","container_extension":"mp4"}]}}"#
    } else if has("action=get_series") {
        r#"[{"series_id":77,"name":"Série Y","category_id":"30"}]"#
    } else if has("action=get_vod_info") {
        r#"{"info":{"plot":"Enredo","releasedate":"2019-05-01","duration_secs":3600}}"#
    } else {
        r#"{"user_info":{"auth":1,"status":"Active"},"server_info":{}}"#
    };
    (200, body.to_string())
}

fn xtream_source(base: &str) -> Source {
    Source {
        id: "xt".into(),
        name: "Painel".into(),
        kind: SourceKind::Xtream,
        url: base.into(),
        username: Some("joao".into()),
        secret_ref: Some("source:xt:password".into()),
        user_agent: None,
        refresh_hours: None,
    }
}

#[test]
fn xtream_catalogo_completo_sem_senha_no_banco() {
    let srv = serve(xtream_handler);
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    secrets.set("source:xt:password", "segredo").unwrap();
    let rt = open(dir.path(), Arc::clone(&secrets));
    rt.dispatch(Action::AddSource(xtream_source(&srv.base)));
    idle(&rt);

    let (ch, vod, series) = rt.read(|st| {
        (
            st.channels_page("xt", None, 0, 10).unwrap(),
            st.vod_page("xt", None, 0, 10).unwrap(),
            st.series_page("xt", None, 0, 10).unwrap(),
        )
    });
    assert_eq!(ch.len(), 1);
    assert_eq!(ch[0].number, Some(7));
    assert_eq!(ch[0].group.as_deref(), Some("Abertos"));
    assert_eq!(vod.len(), 1);
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].id, "77");

    // invariante I4: a senha não está nas URLs gravadas; só o marcador
    assert!(ch[0].url.contains(PASSWORD_PLACEHOLDER));
    assert!(!ch[0].url.contains("segredo"));
    let real = rt.resolve_url("xt", &ch[0].url).unwrap();
    assert!(real.contains("/live/joao/segredo/101.ts"), "{real}");

    // detalhes sob demanda
    rt.load_series_info_blocking("xt", "77").unwrap();
    let eps = rt.read(|st| st.episodes("xt", "77").unwrap());
    assert_eq!(eps.len(), 2);
    assert!(eps[0].url.contains(PASSWORD_PLACEHOLDER));
    let s = rt.read(|st| st.series("xt", "77").unwrap().unwrap());
    assert_eq!(s.plot.as_deref(), Some("Sinopse boa"));
    let vid = vod[0].id.clone();
    rt.load_vod_info_blocking("xt", &vid).unwrap();
    let v = rt.read(|st| st.vod("xt", &vid).unwrap().unwrap());
    assert_eq!(v.plot.as_deref(), Some("Enredo"));
    assert_eq!(v.year, Some(2019));
}

#[test]
fn xtream_senha_errada_vira_falha_sem_vazar_credenciais() {
    let srv = serve(xtream_handler);
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    secrets.set("source:xt:password", "errada").unwrap();
    let rt = open(dir.path(), secrets);
    rt.dispatch(Action::AddSource(xtream_source(&srv.base)));
    idle(&rt);
    let err = rt.last_error("xt").expect("deveria falhar");
    assert!(!err.contains("errada"));
    assert_eq!(rt.read(|st| st.channel_count("xt", None).unwrap()), 0);
}

#[test]
fn importa_epg_em_lotes_e_consulta_agora_proximo() {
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
        "<?xml version=\"1.0\"?><tv><channel id=\"a.br\"><display-name>Canal Um</display-name></channel>\
<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Agora</title></programme>\
<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Depois</title></programme></tv>",
        fmt(now - 600),
        fmt(now + 600),
        fmt(now + 600),
        fmt(now + 3600)
    );
    let srv = serve(move |_| (200, xml.clone()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let cancel = Arc::new(AtomicBool::new(false));
    let n = rt
        .import_epg_url_blocking(&format!("{}/guia.xml", srv.base), &cancel)
        .unwrap();
    assert_eq!(n, 2);
    let (cur, next) = rt.read(|st| st.now_next("a.br", now).unwrap());
    assert_eq!(cur.unwrap().title, "Agora");
    assert_eq!(next.unwrap().title, "Depois");
}

#[test]
fn xmltv_sem_fechamento_importa_programa_e_registra_aviso() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let fmt = |t: i64| {
        let c = iptv_core::timeutil::to_civil(t);
        format!("{:04}{:02}{:02}{:02}{:02}{:02} +0000", c.year, c.month, c.day, c.hour, c.minute, c.second)
    };
    let xml = format!("<tv><channel id=\"a.br\"><display-name>Canal</display-name></channel><programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Agora</title></programme>", fmt(now - 600), fmt(now + 600));
    let srv = serve(move |_| (200, xml.clone()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = rt.write(|store| store.add_manual_epg_source("Guia", &format!("{}/guia", srv.base))).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    assert_eq!(rt.import_epg_source_blocking(&source.id, &cancel).unwrap(), 1);
    let source = rt.read(|store| store.epg_source(&source.id).unwrap().unwrap());
    assert_eq!(source.last_error.as_deref(), Some("epg_incomplete"));
    assert_eq!(source.programme_count, 1);
}

#[test]
fn remover_fonte_apaga_catalogo_e_segredo() {
    let srv = serve(xtream_handler);
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    secrets.set("source:xt:password", "segredo").unwrap();
    let rt = open(dir.path(), Arc::clone(&secrets));
    rt.dispatch(Action::AddSource(xtream_source(&srv.base)));
    idle(&rt);
    rt.dispatch(Action::RemoveSource("xt".into()));
    idle(&rt);
    assert!(rt.read(|st| st.source("xt").unwrap().is_none()));
    assert!(secrets.get("source:xt:password").unwrap().is_none());
}

#[test]
fn importar_m3u_por_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let src = Source {
        kind: SourceKind::M3uFile,
        url: "arquivo.m3u".into(),
        ..m3u_source("f1", "x")
    };
    let stats = rt.import_m3u_bytes(&src, M3U.as_bytes()).unwrap();
    assert_eq!(stats.channels, 3);
    assert_eq!(
        rt.read(|st| st.channel_by_number("f1", 1).unwrap().unwrap().name),
        "Canal Um"
    );
}

#[test]
fn servidor_alternativo_baixa_lista_e_troca_url_de_reproducao() {
    let srv = serve(|_| (200, M3U.to_string()));
    let alt = srv.base.trim_start_matches("http://").to_string();
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    // domínio principal inacessível: só o servidor alternativo responde
    let primary = "http://dominio-inacessivel.invalid:8080/lista.m3u";
    rt.dispatch(Action::AddSource(m3u_source("s1", primary)));
    idle(&rt);
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 0);

    assert!(rt.set_alt_server("s1", Some("http://")).is_err());
    rt.set_alt_server("s1", Some(&alt)).unwrap();
    assert_eq!(rt.alt_server("s1").as_deref(), Some(alt.as_str()));
    rt.dispatch(Action::RefreshSource("s1".into()));
    idle(&rt);
    assert_eq!(rt.read(|st| st.channel_count("s1", None).unwrap()), 3);
    // o banco mantém a URL original da fonte
    assert_eq!(rt.read(|st| st.source("s1").unwrap().unwrap().url), primary);
    // a URL de reprodução usa o host alternativo
    let play = rt
        .resolve_url("s1", "http://dominio-inacessivel.invalid:8080/live/1.ts")
        .unwrap();
    assert_eq!(play, format!("http://{alt}/live/1.ts"));

    // remover volta ao comportamento original
    rt.set_alt_server("s1", None).unwrap();
    assert_eq!(rt.alt_server("s1"), None);
    assert_eq!(
        rt.resolve_url("s1", "http://x.invalid/a").unwrap(),
        "http://x.invalid/a"
    );
}

#[test]
fn importacao_vazia_truncada_e_menor_nao_substitui_catalogo() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = m3u_source("s1", "http://127.0.0.1/list.m3u");
    rt.import_m3u_bytes(&source, M3U.as_bytes()).unwrap();
    for input in [
        "<html>erro</html>",
        "#EXTM3U\n",
        "#EXTM3U\n#EXTINF:-1,truncado\n",
        "#EXTM3U\n#EXTINF:-1,um\nhttp://host/1\n",
    ] {
        assert!(rt.import_m3u_bytes(&source, input.as_bytes()).is_err());
        assert_eq!(rt.read(|s| s.channel_count("s1", None).unwrap()), 3);
    }
}

#[test]
fn importa_mil_entradas_com_um_orfao_no_meio() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = m3u_source("s1", "http://127.0.0.1/list.m3u");
    let mut list = String::from("#EXTM3U\n");
    for i in 0..1000 {
        list.push_str(&format!("#EXTINF:-1,Canal {i}\n"));
        if i != 500 {
            list.push_str(&format!("http://127.0.0.1/{i}.ts\n"));
        }
    }
    assert_eq!(
        rt.import_m3u_bytes(&source, list.as_bytes())
            .unwrap()
            .channels,
        999
    );
    list.push_str("#EXTINF:-1,truncado\n");
    assert!(rt.import_m3u_bytes(&source, list.as_bytes()).is_err());
    assert_eq!(rt.read(|s| s.channel_count("s1", None).unwrap()), 999);
}

#[test]
fn atualizacao_condicional_preserva_catalogo_quando_nao_ha_mudanca() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let address = server.server_addr().to_ip().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&requests);
    thread::spawn(move || {
        for (i, req) in server.incoming_requests().take(3).enumerate() {
            let validator = req.headers().iter().find(|h| h.field.equiv("If-None-Match"))
                .map(|h| h.value.as_str().to_string());
            observed.lock().unwrap().push(validator);
            let response = if i == 1 {
                tiny_http::Response::from_string("").with_status_code(304)
            } else {
                tiny_http::Response::from_string(M3U).with_header(
                    tiny_http::Header::from_bytes("ETag", "\"v1\"").unwrap())
            };
            req.respond(response).unwrap();
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = m3u_source("condicional", &format!("http://{address}/lista"));
    rt.write(|st| st.add_source(&source).unwrap());
    let cancel = Arc::new(AtomicBool::new(false));
    for _ in 0..3 { rt.refresh_source_blocking(&source, &cancel).unwrap(); }
    assert_eq!(rt.read(|st| st.channel_count("condicional", None).unwrap()), 3);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0], None);
    assert_eq!(requests[1].as_deref(), Some("\"v1\""));
    assert_eq!(requests[2].as_deref(), Some("\"v1\""));
}

#[test]
fn migracao_de_intervalo_roda_uma_so_vez() {
    let dir = tempfile::tempdir().unwrap();
    let db = Runtime::db_path_in(dir.path());
    {
        let mut store = iptv_store::Store::open(&db).unwrap();
        let mut antigo = m3u_source("antigo", "http://127.0.0.1:9/a");
        antigo.refresh_hours = Some(12);
        store.add_source(&antigo).unwrap();
    }
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    assert_eq!(rt.read(|s| s.sources().unwrap()[0].refresh_hours), Some(24));
    rt.write(|s| { let mut source = s.sources().unwrap().remove(0); source.refresh_hours = Some(12); s.add_source(&source).unwrap(); });
    drop(rt);
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    assert_eq!(rt.read(|s| s.sources().unwrap()[0].refresh_hours), Some(12));
}

#[test]
fn pin_de_perfil_bloqueia_troca_e_reabertura() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemorySecretStore::new());
    let rt = open(dir.path(), secrets.clone());
    let id = rt.write(|st| {
        let id = st.add_profile("Ana").unwrap();
        st.set_pin("123456").unwrap();
        st.set_profile_pin(id, 1, "123456", "4321", true).unwrap();
        id
    });
    assert!(rt.select_profile(id, "Ana".into(), None).is_err());
    assert!(rt.select_profile(id, "Ana".into(), Some("9999")).is_err());
    rt.select_profile(id, "Ana".into(), Some("4321")).unwrap();
    for _ in 0..5 {
        rt.select_profile(1, "Padrão".into(), None).unwrap();
        rt.select_profile(id, "Ana".into(), Some("4321")).unwrap();
    }
    drop(rt);
    let rt = open(dir.path(), secrets);
    assert_eq!(rt.snapshot().profile.id, "0");
    assert!(rt.select_profile(id, "Ana".into(), None).is_err());
    rt.select_profile(id, "Ana".into(), Some("123456")).unwrap();
    assert_eq!(rt.snapshot().profile.id, id.to_string());
}

#[test]
fn reabertura_infantil_protegida_nao_permite_sair_com_pin_do_perfil() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemorySecretStore::new());
    let rt = open(dir.path(), secrets.clone());
    let id = rt.write(|st| {
        let id = st.add_profile("Criança").unwrap();
        st.set_pin("123456").unwrap();
        st.set_child_policy(id, &ChildPolicy { child: true, allowed: vec![] }, "123456").unwrap();
        st.set_profile_pin(id, 1, "123456", "4321", true).unwrap();
        id
    });
    rt.select_profile(id, "Criança".into(), Some("4321")).unwrap();
    drop(rt);
    let rt = open(dir.path(), secrets);
    assert_eq!(rt.snapshot().profile.id, "0");
    assert!(rt.select_profile(1, "Padrão".into(), Some("4321")).is_err());
    rt.select_profile(1, "Padrão".into(), Some("123456")).unwrap();
}

#[test]
fn perfil_com_pin_e_sem_pedido_direto_abre_na_escolha() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemorySecretStore::new());
    let rt = open(dir.path(), secrets.clone());
    rt.write(|st| { st.set_pin("123456").unwrap(); st.set_profile_pin(1, 1, "123456", "4321", false).unwrap(); });
    drop(rt);
    let rt = open(dir.path(), secrets);
    assert_eq!(rt.snapshot().profile.id, "0");
    assert_eq!(rt.pending_profile_id(), Some(1));
    assert!(rt.select_profile(1, "Padrão".into(), None).is_err());
    rt.select_profile(1, "Padrão".into(), Some("4321")).unwrap();
}

#[test]
fn erros_de_pin_pessoal_nao_bloqueiam_pin_parental_global() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let id = rt.write(|st| { let id = st.add_profile("Ana").unwrap(); st.set_pin("1234").unwrap(); st.set_profile_pin(id, 1, "1234", "4321", true).unwrap(); id });
    for _ in 0..5 { assert!(rt.select_profile(id, "Ana".into(), Some("0000")).is_err()); }
    assert!(rt.read(|st| st.verify_pin("1234").unwrap()));
}

fn xmltv_hits(srv: &Srv) -> usize {
    srv.hits.lock().unwrap().iter().filter(|url| url.starts_with("/xmltv.php")).count()
}

fn painel(srv: &Srv, xmltv_status: u16) -> (String, String) {
    let _ = xmltv_status;
    let playlist = format!("{}/get.php?username=user&password=secret", srv.base);
    let derived = iptv_core::m3u::provider_epg_url(&playlist).unwrap();
    (playlist, derived)
}

#[test]
fn sonda_do_guia_recua_de_15_minutos_a_6_horas_e_respeita_a_reproducao() {
    let srv = serve(|url| if url.starts_with("/get.php") {
        (200, "#EXTM3U\n#EXTINF:-1,Canal FHD\nhttp://127.0.0.1:9/live/user/secret/123.ts\n".into())
    } else { (503, String::new()) });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let (playlist, derived) = painel(&srv, 503);
    let key = format!("epg_probe:{}", iptv_core::m3u::stable_id(&derived));
    let fails = format!("epg_probe_fails:{}", iptv_core::m3u::stable_id(&derived));
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let until = |rt: &Runtime| rt.read(|st| st.get_setting(&key).unwrap()).unwrap().parse::<i64>().unwrap();
    rt.dispatch(Action::AddSource(m3u_source("s", &playlist))); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 1);
    assert!(rt.read(|st| st.epg_sources().unwrap()).is_empty());
    let first = until(&rt) - now();
    assert!((880..=905).contains(&first), "primeiro recuo: {first}");
    // Dentro do recuo não há novo pedido.
    rt.retry_provider_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 1);
    // Vencido o recuo, a falha seguinte dobra o prazo; assistindo, nada é sondado.
    rt.write(|st| st.set_setting(&key, "0").unwrap());
    rt.hold_epg_maintenance(60);
    rt.retry_provider_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 1);
    rt.hold_epg_maintenance(-1);
    rt.retry_provider_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 2);
    let second = until(&rt) - now();
    assert!((1780..=1805).contains(&second), "segundo recuo: {second}");
    assert_eq!(rt.read(|st| st.get_setting(&fails).unwrap()).as_deref(), Some("2"));
    // O teto é de 6 horas.
    for _ in 0..8 { rt.write(|st| st.set_setting(&key, "0").unwrap()); rt.retry_provider_epg(); idle(&rt); }
    assert!(until(&rt) - now() <= 6 * 3600 + 5);
}

#[test]
fn guia_automatico_removido_nao_e_sondado_de_novo_nem_guarda_credencial_em_claro() {
    let srv = serve(|url| if url.starts_with("/get.php") {
        (200, "#EXTM3U\n#EXTINF:-1,Canal FHD\nhttp://127.0.0.1:9/live/user/secret/123.ts\n".into())
    } else if url.starts_with("/xmltv.php") { (200, "<tv></tv>".into()) } else { (404, String::new()) });
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    let rt = open(dir.path(), Arc::clone(&secrets));
    let (playlist, _) = painel(&srv, 200);
    rt.dispatch(Action::AddSource(m3u_source("s", &playlist))); idle(&rt);
    let source = rt.read(|st| st.epg_sources().unwrap()).remove(0);
    assert!(source.panel.as_deref().is_some_and(|p| p.starts_with("127.0.0.1:")));
    assert_eq!(xmltv_hits(&srv), 1);
    rt.write(|st| st.remove_epg_source(&source.id).unwrap());
    rt.dispatch(Action::RefreshSource("s".into())); idle(&rt);
    rt.retry_provider_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 1, "guia dispensado foi sondado de novo");
    assert!(rt.read(|st| st.epg_sources().unwrap()).is_empty());
    // Nenhuma linha de configuração guarda a senha em claro.
    let dump = rt.read(|st| ["epg_urls:s", "epg_pending:s"].iter().filter_map(|k| st.get_setting(k).unwrap()).collect::<Vec<_>>().join(" "));
    assert!(!dump.contains("secret"), "{dump}");
}
#[test]
fn guia_derivado_de_lista_desligada_nao_conecta_e_volta_ao_ligar() {
    let srv = serve(|url| if url.starts_with("/get.php") {
        (200, "#EXTM3U
#EXTINF:-1,Canal FHD
http://127.0.0.1:9/live/user/secret/123.ts
".into())
    } else if url.starts_with("/xmltv.php") { (200, "<tv></tv>".into()) } else { (404, String::new()) });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let (playlist, _) = painel(&srv, 200);
    rt.dispatch(Action::AddSource(m3u_source("s", &playlist))); idle(&rt);
    let epg = rt.read(|st| st.epg_sources().unwrap()).remove(0);
    let before = srv.hits.lock().unwrap().len();
    let set = |on: bool| rt.write(|st| { let mut p = st.source_selection().unwrap(); p.set("s", on); st.save_source_selection(&p).unwrap(); });
    set(false);
    rt.import_epg_source_async(epg.id.clone()); idle(&rt);
    rt.hold_epg_maintenance(60);
    rt.import_epg_source_async(epg.id.clone());
    rt.hold_epg_maintenance(-1);
    rt.resume_deferred_epg(); rt.retry_provider_epg(); idle(&rt);
    assert_eq!(srv.hits.lock().unwrap().len(), before, "lista desligada não pode abrir conexão pelo guia");
    set(true);
    rt.import_epg_source_async(epg.id); idle(&rt);
    assert!(srv.hits.lock().unwrap().len() > before);
}

#[test]
fn atualizacao_manual_do_guia_espera_a_reproducao_e_retoma_depois() {
    let srv = serve(|url| if url.starts_with("/xmltv.php") { (200, "<tv></tv>".into()) } else { (404, String::new()) });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let url = format!("{}/xmltv.php", srv.base);
    let source = rt.write(|st| st.add_manual_epg_source("Guia", &url).unwrap());
    rt.hold_epg_maintenance(60);
    rt.import_epg_source_async(source.id.clone()); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 0, "baixou durante a reprodução");
    rt.resume_deferred_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 0, "retomou antes do fim da reprodução");
    rt.hold_epg_maintenance(-1);
    rt.resume_deferred_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 1);
    rt.resume_deferred_epg(); idle(&rt);
    assert_eq!(xmltv_hits(&srv), 1, "adiamento já cumprido não repete");
}

fn xmltv_ts(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let sod = epoch.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02} +0000", sod / 3600, (sod % 3600) / 60, sod % 60)
}

#[test]
fn guia_vazio_nao_substitui_a_grade_boa_no_android() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let c2 = Arc::clone(&calls);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let good = format!("<tv><channel id=\"a\"><display-name>Canal A</display-name></channel><programme channel=\"a\" start=\"{}\" stop=\"{}\"><title>Jornal</title></programme></tv>", xmltv_ts(now - 60), xmltv_ts(now + 3600));
    let srv = serve(move |url| if url.starts_with("/xmltv.php") {
        if c2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 { (200, good.clone()) } else { (200, "<tv></tv>".into()) }
    } else { (404, String::new()) });
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let source = rt.write(|st| st.add_manual_epg_source("Guia", &format!("{}/xmltv.php", srv.base)).unwrap());
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    assert_eq!(rt.import_epg_source_blocking(&source.id, &cancel).unwrap(), 1);
    assert_eq!(rt.import_epg_source_blocking(&source.id, &cancel).unwrap(), 1, "guia vazio apagou a grade");
    let kept = rt.read(|st| st.epg_sources().unwrap()).remove(0);
    assert_eq!(kept.programme_count, 1);
    assert_eq!(xmltv_hits(&srv), 2);
}

type Entregas = Arc<Mutex<Vec<(PlaybackRequestMarker, u64)>>>;

fn abrir_com_lista(dir: &std::path::Path) -> (Arc<Runtime>, Entregas) {
    let rt = Arc::new(open(dir, Arc::new(MemorySecretStore::new())));
    let entregas = Arc::new(Mutex::new(Vec::new()));
    let saida = Arc::clone(&entregas);
    let alvo = Arc::clone(&rt);
    rt.set_listener(Some(Arc::new(move |event| {
        if let RuntimeEvent::PlayRequested(_, ticket) = event {
            // O evento sai sem nenhuma trava: reentrar no núcleo não pode bloquear.
            let _gate = alvo.profile_guard();
            saida.lock().unwrap().push((PlaybackRequestMarker, ticket));
        }
    })));
    let source = m3u_source("s1", "http://127.0.0.1:9/lista");
    rt.write(|st| st.add_source(&source).unwrap());
    rt.dispatch(Action::SourcesLoaded(vec![source]));
    rt.dispatch(Action::SourceFetched { source_id: "s1".into(), bytes: Arc::from(M3U.as_bytes()) });
    idle(&rt);
    rt.dispatch(Action::Navigate(Screen::Live));
    (rt, entregas)
}
struct PlaybackRequestMarker;

fn abrir_canal_um(rt: &Runtime) {
    rt.dispatch(Action::Key(iptv_app::keys::Key::Digit(1)));
    rt.dispatch(Action::Key(iptv_app::keys::Key::Ok));
    idle(rt);
}

#[test]
fn ticket_de_reproducao_vale_ate_comecar_uma_mudanca_de_acesso() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _) = abrir_com_lista(dir.path());
    let ticket = rt.access_ticket();
    assert!(rt.access_ticket_valid(ticket));
    let mudanca = rt.begin_access_change();
    // Invalidado ao iniciar, antes de qualquer gravação, e nada novo confirma durante a mudança.
    assert!(!rt.access_ticket_valid(ticket));
    let durante = rt.access_ticket();
    assert!(!rt.access_ticket_valid(durante));
    drop(mudanca);
    assert!(!rt.access_ticket_valid(ticket));
    assert!(!rt.access_ticket_valid(durante));
    assert!(rt.access_ticket_valid(rt.access_ticket()));
}

#[test]
fn entrega_de_play_e_recusada_se_a_mudanca_de_acesso_comecou_antes() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, entregas) = abrir_com_lista(dir.path());
    // Sem mudança: entrega com ticket confirmável, e o listener reentrou sem travar.
    abrir_canal_um(&rt);
    let primeiro = {
        let e = entregas.lock().unwrap();
        assert_eq!(e.len(), 1);
        e[0].1
    };
    assert!(rt.access_ticket_valid(primeiro));
    // Mudança em andamento no ponto de entrega: nada é entregue e a sessão é fechada.
    rt.dispatch(Action::Key(iptv_app::keys::Key::Back));
    let mudanca = rt.begin_access_change();
    abrir_canal_um(&rt);
    assert_eq!(entregas.lock().unwrap().len(), 1);
    assert!(rt.snapshot().sessions.is_empty());
    assert!(!rt.access_ticket_valid(primeiro));
    drop(mudanca);
    // Depois da mudança, um novo pedido volta a ser entregue, com ticket novo.
    abrir_canal_um(&rt);
    let e = entregas.lock().unwrap();
    assert_eq!(e.len(), 2);
    assert_ne!(e[1].1, primeiro);
    assert!(rt.access_ticket_valid(e[1].1));
}

#[test]
fn troca_para_perfil_infantil_invalida_ticket_e_para_sem_travas() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, entregas) = abrir_com_lista(dir.path());
    let paradas = Arc::new(Mutex::new(0u32));
    let contagem = Arc::clone(&paradas);
    let alvo = Arc::clone(&rt);
    let anterior = Arc::clone(&entregas);
    rt.set_listener(Some(Arc::new(move |event| match event {
        RuntimeEvent::StopRequested => {
            // A parada sai depois de soltar profile_gate e a mudança: reentra sem bloquear.
            let _gate = alvo.profile_guard();
            assert!(alvo.access_ticket_valid(alvo.access_ticket()));
            *contagem.lock().unwrap() += 1;
        }
        RuntimeEvent::PlayRequested(_, ticket) => anterior.lock().unwrap().push((PlaybackRequestMarker, ticket)),
        _ => {}
    })));
    abrir_canal_um(&rt);
    let ticket = entregas.lock().unwrap()[0].1;
    let kid = rt.write(|st| { let id = st.add_profile("Criança").unwrap(); st.set_pin("1234").unwrap();
        st.set_child_policy(id, &ChildPolicy { child: true, allowed: vec![] }, "1234").unwrap(); id });
    rt.select_profile(kid, "Criança".into(), None).unwrap();
    assert!(!rt.access_ticket_valid(ticket));
    assert!(*paradas.lock().unwrap() >= 1);
    assert!(rt.snapshot().sessions.is_empty());
}

#[test]
fn guia_derivado_antigo_ganha_origem_pelo_painel_na_abertura() {
    use iptv_core::model::{Source, SourceKind};
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemorySecretStore::new());
    let rt = open(dir.path(), secrets.clone());
    let xtream = |id: &str, user: &str| Source { id: id.into(), name: id.into(), kind: SourceKind::Xtream, url: "http://painel.invalid:8080".into(), username: Some(user.into()), secret_ref: None, user_agent: None, refresh_hours: None };
    let (unico, ambiguo) = rt.write(|st| {
        st.add_source(&xtream("a", "ana")).unwrap();
        st.add_source(&xtream("b", "bia")).unwrap();
        st.add_source(&xtream("c", "bia")).unwrap();
        let guia = |st: &mut iptv_store::Store, user: &str| {
            let url = format!("epg-secret://epg-provider:{user}");
            st.register_provider_epg_source(&url, Some(&format!("http://painel.invalid:8080/xmltv.php?username={user}&password=x"))).unwrap();
            st.epg_sources().unwrap().into_iter().find(|s| s.url == url).unwrap().id
        };
        (guia(st, "ana"), guia(st, "bia"))
    });
    drop(rt);
    let rt = open(dir.path(), secrets);
    assert_eq!(rt.read(|st| st.get_setting(&format!("epg_origin:{unico}")).unwrap()).as_deref(), Some("a"));
    assert_eq!(rt.read(|st| st.get_setting(&format!("epg_origin:{ambiguo}")).unwrap()), None);
}

#[test]
fn abertura_limpa_dados_do_tmdb_vencidos_ou_no_futuro_uma_vez_por_dia() {
    use iptv_core::metadata::{MediaMetadata, MetadataKind, MetadataOrigin};
    let dir = tempfile::tempdir().unwrap();
    let path = Runtime::db_path_in(dir.path());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let tmdb_at = |at: i64| {
        let mut m = MediaMetadata::empty(MetadataKind::Vod, at);
        m.origin = MetadataOrigin::Merged;
        m.tmdb_fetched_at = at;
        m.tmdb_id = Some(7);
        m
    };
    {
        let mut st = iptv_store::Store::open(&path).unwrap();
        for (id, at) in [("velho", 1_000), ("futuro", now + 30 * 86_400), ("recente", now - 86_400)] {
            st.save_media_metadata(MetadataKind::Vod, "src", id, &tmdb_at(at), Some(at)).unwrap();
        }
    }
    let present = |rt: &Runtime, id: &str| {
        rt.read(|st| st.get_media_metadata(MetadataKind::Vod, "src", id, None).unwrap().is_some())
    };
    // Sem migração pendente: a limpeza roda mesmo assim, em segundo plano.
    let rt = Runtime::open(&path, Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while rt.read(|st| st.get_setting("tmdb_purge_at").unwrap()).is_none() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!present(&rt, "velho"), "dado com mais de 180 dias some");
    assert!(!present(&rt, "futuro"), "data no futuro vale como vencida");
    assert!(present(&rt, "recente"), "dado recente permanece");
    let stamp = rt.read(|st| st.get_setting("tmdb_purge_at").unwrap()).expect("marca do dia gravada");
    drop(rt);
    // Segunda abertura no mesmo dia: não repete (um vencido plantado agora continua lá).
    {
        let mut st = iptv_store::Store::open_deferred(&path).unwrap();
        st.save_media_metadata(MetadataKind::Vod, "src", "velho2", &tmdb_at(1_000), Some(1_000)).unwrap();
    }
    let rt = Runtime::open(&path, Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    thread::sleep(Duration::from_millis(500));
    assert!(present(&rt, "velho2"), "a limpeza roda no máximo uma vez por dia");
    assert_eq!(rt.read(|st| st.get_setting("tmdb_purge_at").unwrap()), Some(stamp));
}

#[test]
fn trocar_o_servidor_ou_o_usuario_apaga_o_alternativo() {
    let srv = serve(|_| (200, M3U.to_string()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), Arc::new(MemorySecretStore::new()));
    let first = m3u_source("s1", &format!("{}/get.php?username=ana&password=1", srv.base));
    rt.dispatch(Action::AddSource(first.clone()));
    idle(&rt);
    rt.set_alt_server("s1", Some("espelho.invalid:8080")).unwrap();

    // só o nome e a senha mudaram: é o mesmo servidor e a mesma conta
    rt.dispatch(Action::AddSource(Source { name: "Sala".into(), url: format!("{}/get.php?username=ana&password=2", srv.base), ..first.clone() }));
    idle(&rt);
    assert_eq!(rt.alt_server("s1").as_deref(), Some("espelho.invalid:8080"));

    rt.dispatch(Action::AddSource(Source { url: format!("{}/get.php?username=bia&password=2", srv.base), ..first.clone() }));
    idle(&rt);
    assert!(rt.alt_server("s1").is_none(), "outro usuário");

    rt.set_alt_server("s1", Some("espelho.invalid:8080")).unwrap();
    let other = serve(|_| (200, M3U.to_string()));
    rt.dispatch(Action::AddSource(Source { url: format!("{}/get.php?username=bia&password=2", other.base), ..first }));
    assert!(rt.alt_server("s1").is_none(), "outro servidor");
    idle(&rt);
}
