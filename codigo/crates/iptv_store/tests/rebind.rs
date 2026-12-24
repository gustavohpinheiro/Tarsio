// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Numa lista M3U o id é o hash do endereço: trocado o endereço, o histórico segue para o id novo.

use iptv_core::model::{CategoryKind, Channel, Episode, Source, SourceKind, StreamOptions, Vod};
use iptv_store::{Catalog, Store, DEFAULT_PROFILE_ID};

/// Catálogo cujos ids dependem da senha, como os de uma M3U.
fn catalog(pass: &str, twin: bool) -> Catalog {
    let channel = Channel {
        id: format!("canal-{pass}"), source_id: "l".into(), name: "Canal Um".into(), number: None, logo: None,
        group: Some("Canais".into()), category_id: None, tvg_id: None, tvg_name: None, tvg_shift: None,
        url: format!("http://exemplo.invalid/1.ts?password={pass}"), catchup: None, options: StreamOptions::default(),
    };
    let film = |id: String, title: &str| Vod {
        id, source_id: "l".into(), title: title.into(), cover: None, plot: None, year: None, rating: None,
        duration_secs: None, container: None, category_id: None, url: format!("http://exemplo.invalid/{title}?password={pass}"),
    };
    let mut vod = vec![film(format!("um-{pass}"), "Filme Um"), film(format!("dois-{pass}"), "Filme Dois")];
    if twin {
        vod.push(film(format!("gemeo-{pass}"), "Filme Dois"));
    }
    let episode = |number: u32| Episode {
        id: format!("ep{number}-{pass}"), series_id: "s".into(), season: 1, number, title: format!("E{number}"),
        duration_secs: None, container: None, url: format!("http://exemplo.invalid/s/{number}?password={pass}"),
    };
    Catalog { channels: vec![channel], vod, episodes: vec![episode(1), episode(2)], ..Catalog::default() }
}

fn store() -> Store {
    let mut st = Store::open_in_memory().unwrap();
    let source = Source {
        id: "l".into(), name: "Lista".into(), kind: SourceKind::M3uUrl, url: "http://exemplo.invalid/get.php".into(),
        username: None, secret_ref: None, user_agent: None, refresh_hours: None,
    };
    st.add_source(&source).unwrap();
    st.refresh_source("l", &catalog("a", false)).unwrap();
    st
}

fn position(st: &Store, profile: i64, kind: CategoryKind, id: &str) -> Option<i64> {
    st.get_progress(profile, "l", kind, id).unwrap().map(|p| p.position_secs)
}

#[test]
fn historico_segue_o_endereco_novo_em_todos_os_perfis() {
    let mut st = store();
    let other = st.add_profile("Dois").unwrap();
    st.set_progress(DEFAULT_PROFILE_ID, "l", CategoryKind::Vod, "um-a", 100, Some(1000)).unwrap();
    st.set_progress(other, "l", CategoryKind::Vod, "um-a", 300, Some(1000)).unwrap();
    st.set_progress(DEFAULT_PROFILE_ID, "l", CategoryKind::Series, "ep2-a", 200, Some(1000)).unwrap();
    st.set_recommendation_watched(DEFAULT_PROFILE_ID, "l", "vod", "dois-a", true, 10).unwrap();
    st.set_preference(DEFAULT_PROFILE_ID, "l", CategoryKind::Vod, "um-a", 1).unwrap();
    st.set_setting("pref:recent_live", "l|canal-a\noutra|x").unwrap();
    st.set_setting("pref:last_live", "l|canal-a").unwrap();
    st.set_tracked_ids(&["ep1-a".into()]).unwrap();

    st.refresh_source("l", &catalog("b", false)).unwrap();

    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "um-b"), Some(100));
    assert_eq!(position(&st, other, CategoryKind::Vod, "um-b"), Some(300));
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "um-a"), None);
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Series, "ep2-b"), Some(200));
    assert!(st.recommendation_watched_at(DEFAULT_PROFILE_ID, "l", "vod", "dois-b").unwrap().is_some());
    assert_eq!(st.get_setting("pref:recent_live").unwrap().as_deref(), Some("l|canal-b\noutra|x"));
    assert_eq!(st.get_setting("pref:last_live").unwrap().as_deref(), Some("l|canal-b"));
    let map: std::collections::BTreeMap<String, String> = serde_json::from_str(&st.take_rebound_ids().unwrap()).unwrap();
    assert_eq!(map["ep1-a"], "ep1-b", "o que só a casca guarda também é trocado");
    assert_eq!(map["um-a"], "um-b");
    assert_eq!(st.take_rebound_ids().unwrap(), "");

    // voltando a senha, voltam
    st.refresh_source("l", &catalog("a", false)).unwrap();
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "um-a"), Some(100));
    assert_eq!(position(&st, other, CategoryKind::Vod, "um-a"), Some(300));
}

#[test]
fn candidato_ambiguo_nao_e_religado_nem_apagado() {
    let mut st = store();
    st.set_progress(DEFAULT_PROFILE_ID, "l", CategoryKind::Vod, "dois-a", 100, Some(1000)).unwrap();
    st.refresh_source("l", &catalog("b", true)).unwrap();
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "dois-a"), Some(100));
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "dois-b"), None);
}

#[test]
fn posicao_mais_nova_no_id_novo_nao_e_coberta() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tarsio.db");
    let mut st = Store::open(&path).unwrap();
    let source = Source {
        id: "l".into(), name: "Lista".into(), kind: SourceKind::M3uUrl, url: "http://exemplo.invalid/get.php".into(),
        username: None, secret_ref: None, user_agent: None, refresh_hours: None,
    };
    st.add_source(&source).unwrap();
    st.refresh_source("l", &catalog("a", false)).unwrap();
    st.set_progress(DEFAULT_PROFILE_ID, "l", CategoryKind::Vod, "um-a", 10, Some(1000)).unwrap();
    st.set_progress(DEFAULT_PROFILE_ID, "l", CategoryKind::Vod, "um-b", 900, Some(1000)).unwrap();
    rusqlite::Connection::open(&path).unwrap().execute("UPDATE progress SET updated_at = 1 WHERE item_key = 'um-a'", []).unwrap();
    st.refresh_source("l", &catalog("b", false)).unwrap();
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "um-b"), Some(900));
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "um-a"), None);
}

/// Medição: `cargo test --release -p iptv_store --test rebind -- --ignored --nocapture`.
#[test]
#[ignore = "medição"]
fn mede_200_mil_itens() {
    let big = |pass: &str| {
        let mut cat = catalog(pass, false);
        let film = cat.vod[0].clone();
        cat.vod = (0..200_000)
            .map(|i| Vod { id: format!("f{i}-{pass}"), title: format!("Filme {i}"), ..film.clone() })
            .collect();
        cat
    };
    let mut st = store();
    st.refresh_source("l", &big("a")).unwrap();
    let start = std::time::Instant::now();
    st.refresh_source("l", &big("b")).unwrap();
    println!("sem histórico: {:?}", start.elapsed());
    for i in 0..500 {
        st.set_progress(DEFAULT_PROFILE_ID, "l", CategoryKind::Vod, &format!("f{}-b", i * 100), 100, Some(1000)).unwrap();
    }
    let start = std::time::Instant::now();
    st.refresh_source("l", &big("c")).unwrap();
    println!("500 itens com progresso religados: {:?}", start.elapsed());
    assert_eq!(position(&st, DEFAULT_PROFILE_ID, CategoryKind::Vod, "f100-c"), Some(100));
}
