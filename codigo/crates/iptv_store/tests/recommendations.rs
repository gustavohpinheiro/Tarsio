// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_core::m3u::parse_catalog;
use iptv_core::metadata::{MediaMetadata, MetadataKind};
use iptv_core::model::{CategoryKind, Source, SourceKind};
use iptv_store::{Catalog, RecommendedCatalogItem, Store};

#[test]
fn generos_compartilhados_encontram_candidato_em_outra_categoria() {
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
    let text = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Origem\nhttp://h/movie/a.mp4\n#EXTINF:-1 group-title=\"Drama\",Mesmo gênero\nhttp://h/movie/b.mp4\n#EXTINF:-1 group-title=\"Drama\",Outro gênero\nhttp://h/movie/c.mp4\n";
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    let id = |title: &str| {
        catalog
            .vod
            .iter()
            .find(|v| v.title == title)
            .unwrap()
            .id
            .clone()
    };
    let origin = id("Origem");
    let target = id("Mesmo gênero");
    let other = id("Outro gênero");
    store.refresh_source("s", &catalog).unwrap();
    for (id, genre) in [(&origin, 28), (&target, 28), (&other, 35)] {
        let mut metadata = MediaMetadata::empty(MetadataKind::Vod, 1000);
        metadata.genre_ids = vec![genre];
        store
            .save_media_metadata(MetadataKind::Vod, "s", id, &metadata, Some(1000))
            .unwrap();
    }
    store
        .set_progress(1, "s", CategoryKind::Vod, &origin, 50, Some(100))
        .unwrap();
    let rows = store.recommendations(1, 1000, 20).unwrap();
    assert_eq!(rows.len(), 1);
    let RecommendedCatalogItem::Movie(item) = &rows[0].item else {
        panic!("esperava filme")
    };
    assert_eq!(item.id, target);
    assert_eq!(rows[0].because.as_deref(), Some("Origem"));
    // Meio assistido pesa 0,75; tipo igual e gênero comum somam afinidade 2,5.
    assert!((rows[0].score - 1.875).abs() < 1e-9);
    assert_eq!(
        store
            .recommendations(1, 1000 + 31 * 86400, 20)
            .unwrap()
            .len(),
        1,
        "gêneros vencidos continuam utilizáveis offline como no web"
    );
}

#[test]
fn categorias_sem_afinidade_nao_entram_no_ranqueamento() {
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
    for i in 0..5 {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Ação\",Ação {i}\nhttp://h/movie/a{i}.mp4\n"
        ));
    }
    for i in 0..5000 {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Comédia\",Comédia {i}\nhttp://h/movie/c{i}.mp4\n"
        ));
    }
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    let origin = catalog.vod[0].id.clone();
    store.refresh_source("s", &catalog).unwrap();
    store
        .set_watched(1, "s", CategoryKind::Vod, &origin, true, Some(100))
        .unwrap();
    let rows = store.recommendations(1, 0, 20).unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| matches!(&row.item, RecommendedCatalogItem::Movie(item) if item.title.starts_with("Ação "))));
}

#[test]
fn progresso_de_episodios_alimenta_a_serie_sem_considera_la_inteiramente_concluida() {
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
    let text = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Serie A S01E01\nhttp://h/series/a1.mp4\n#EXTINF:-1 group-title=\"Ação\",Serie A S01E02\nhttp://h/series/a2.mp4\n#EXTINF:-1 group-title=\"Ação\",Serie B S01E01\nhttp://h/series/b1.mp4\n";
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    let series = catalog
        .series
        .iter()
        .find(|s| s.title == "Serie A")
        .unwrap();
    let episode = catalog
        .episodes
        .iter()
        .find(|ep| ep.series_id == series.id && ep.number == 1)
        .unwrap()
        .id
        .clone();
    let second = catalog
        .episodes
        .iter()
        .find(|ep| ep.series_id == series.id && ep.number == 2)
        .unwrap()
        .id
        .clone();
    store.refresh_source("s", &catalog).unwrap();
    store
        .set_progress(1, "s", CategoryKind::Series, &episode, 50, Some(100))
        .unwrap();
    let rows = store.recommendations(1, 0, 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].because.as_deref(), Some("Serie A"));
    // 50% de um episódio em dois representa 25% da série: peso 0,375 e afinidade 3,5.
    assert!((rows[0].score - 1.3125).abs() < 1e-9);
    store
        .set_progress(1, "s", CategoryKind::Series, &second, 50, Some(100))
        .unwrap();
    let rows = store.recommendations(1, 0, 10).unwrap();
    assert!(
        (rows[0].score - 2.625).abs() < 1e-9,
        "duas metades representam 50% da série"
    );
}

#[test]
fn identificadores_iguais_em_fontes_distintas_nao_colidem() {
    let mut store = Store::open_in_memory().unwrap();
    let text = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Mesmo\nhttp://h/movie/shared.mp4\n";
    for source in ["a", "b"] {
        store
            .add_source(&Source {
                id: source.into(),
                name: source.into(),
                kind: SourceKind::M3uFile,
                url: "file".into(),
                username: None,
                secret_ref: None,
                user_agent: None,
                refresh_hours: None,
            })
            .unwrap();
        let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, source).catalog);
        store.refresh_source(source, &catalog).unwrap();
    }
    let id = store.vod_page("a", None, 0, 10).unwrap()[0].id.clone();
    assert_eq!(store.vod_page("b", None, 0, 10).unwrap()[0].id, id);
    store
        .set_watched(1, "a", CategoryKind::Vod, &id, true, Some(100))
        .unwrap();
    let rows = store.recommendations(1, 0, 10).unwrap();
    assert_eq!(rows.len(), 1);
    let RecommendedCatalogItem::Movie(item) = &rows[0].item else {
        panic!("esperava filme")
    };
    assert_eq!(item.source_id, "b");
}
