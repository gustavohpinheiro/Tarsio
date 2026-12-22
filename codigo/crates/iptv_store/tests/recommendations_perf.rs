// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Medição de recomendações com um perfil grande (muitos assistidos, curtidas, favoritos e
//! episódios) em catálogo de dezenas de milhares de itens.
//! Os tempos saem no console (`cargo test --release -p iptv_store --test recommendations_perf -- --nocapture`);
//! o orçamento do teste é folgado porque roda em modo debug e em máquinas carregadas.
use std::time::Instant;

use iptv_core::m3u::parse_catalog;
use iptv_core::model::{CategoryKind, Source, SourceKind};
use iptv_store::{Catalog, Store};

const MOVIES: usize = 40_000;
const MOVIE_CATEGORIES: usize = 200;
const SERIES: usize = 1_500;
const EPISODES: usize = 4;

fn big_store() -> (Store, Catalog) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .add_source(&Source {
            id: "s".into(),
            name: "s".into(),
            kind: SourceKind::M3uFile,
            url: "file".into(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        })
        .unwrap();
    let mut text = String::from("#EXTM3U\n");
    for i in 0..MOVIES {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"FILMES | Categoria {}\",Filme {i} ({})\nhttp://h/movie/m{i}.mp4\n",
            i % MOVIE_CATEGORIES,
            1980 + i % 44
        ));
    }
    for s in 0..SERIES {
        for e in 1..=EPISODES {
            text.push_str(&format!(
                "#EXTINF:-1 group-title=\"SERIES | Série {}\",Serie {s} S01E0{e}\nhttp://h/series/s{s}e{e}.mp4\n",
                s % 30
            ));
        }
    }
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    store.refresh_source("s", &catalog).unwrap();
    (store, catalog)
}

#[test]
fn perfil_grande_calcula_dentro_do_orcamento() {
    let (mut store, catalog) = big_store();
    let started = Instant::now();
    // 1.500 filmes com progresso, 300 curtidas, 300 favoritos e 2 episódios de 150 séries.
    for (i, movie) in catalog.vod.iter().take(1_500).enumerate() {
        let duration = 6_000;
        let position = if i % 3 == 0 { 5_900 } else { 600 + (i as i64 % 40) * 100 };
        store
            .set_progress(1, "s", CategoryKind::Vod, &movie.id, position, Some(duration))
            .unwrap();
    }
    for movie in catalog.vod.iter().skip(1_500).take(300) {
        store
            .set_preference(1, "s", CategoryKind::Vod, &movie.id, if movie.id.len() % 2 == 0 { 1 } else { -1 })
            .unwrap();
    }
    for movie in catalog.vod.iter().skip(1_800).take(300) {
        store.add_favorite(1, "s", CategoryKind::Vod, &movie.id).unwrap();
    }
    for series in catalog.series.iter().take(150) {
        for episode in catalog.episodes.iter().filter(|e| e.series_id == series.id).take(2) {
            store
                .set_progress(1, "s", CategoryKind::Series, &episode.id, 1_200, Some(2_400))
                .unwrap();
        }
    }
    println!("PERF_RECS preparo do perfil: {:?}", started.elapsed());

    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let first = Instant::now();
    let rows = store.recommendations(1, now, 20).unwrap();
    let first_ms = first.elapsed().as_secs_f64() * 1000.0;
    assert!(!rows.is_empty(), "perfil grande precisa gerar recomendações");
    let mut repeats = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        store.recommendations(1, now, 20).unwrap();
        repeats.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!(
        "PERF_RECS catalogo={} filmes, {} series; primeira={first_ms:.1} ms; repeticoes={repeats:.1?} ms; itens={}",
        MOVIES,
        SERIES,
        rows.len()
    );
    assert!(first_ms < 20_000.0, "primeira chamada: {first_ms} ms");
}

#[test]
fn perfil_com_milhares_de_episodios_calcula_dentro_do_orcamento() {
    let (mut store, catalog) = big_store();
    // Todos os episódios de todas as séries: 6.000 linhas de progresso, mas só 1.500 séries.
    for episode in &catalog.episodes {
        store
            .set_progress(1, "s", CategoryKind::Series, &episode.id, 1_200, Some(2_400))
            .unwrap();
    }
    for movie in catalog.vod.iter().take(50) {
        store
            .set_progress(1, "s", CategoryKind::Vod, &movie.id, 3_000, Some(6_000))
            .unwrap();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let started = Instant::now();
    let rows = store.recommendations(1, now, 20).unwrap();
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    println!("PERF_RECS episodios={} series={}; {ms:.1} ms; itens={}", catalog.episodes.len(), SERIES, rows.len());
    assert!(!rows.is_empty());
    assert!(ms < 20_000.0, "perfil com muitos episódios: {ms} ms");
}
