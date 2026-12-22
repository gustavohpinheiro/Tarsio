// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Regressões das recomendações: assistidos e 👎 além do limite de sinais, séries por episódios,
//! anonimato e reaproveitamento do contexto.
use std::collections::HashSet;

use iptv_core::m3u::parse_catalog;
use iptv_core::metadata::{MediaMetadata, MetadataKind};
use iptv_core::model::{CategoryKind, Source, SourceKind};
use iptv_store::{Catalog, RecommendedCatalogItem, Store};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn store_from(text: &str) -> (Store, Catalog) {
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
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    store.refresh_source("s", &catalog).unwrap();
    (store, catalog)
}

fn ids(rows: &[iptv_store::RecommendationMatch]) -> Vec<String> {
    rows.iter()
        .map(|r| match &r.item {
            RecommendedCatalogItem::Movie(v) => v.id.clone(),
            RecommendedCatalogItem::Series(s) => s.id.clone(),
        })
        .collect()
}

fn movies(n: usize) -> String {
    let mut text = String::from("#EXTM3U\n");
    for i in 0..n {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Ação\",Filme {i:04}\nhttp://h/movie/m{i}.mp4\n"
        ));
    }
    text
}

/// A "semente" tem o maior peso (concluída, curtida e favorita) e fica de fora do resultado.
fn seed(store: &mut Store, id: &str) {
    store.set_progress(1, "s", CategoryKind::Vod, id, 100, Some(100)).unwrap();
    store.set_preference(1, "s", CategoryKind::Vod, id, 1).unwrap();
    store.add_favorite(1, "s", CategoryKind::Vod, id).unwrap();
}

#[test]
fn assistidos_alem_do_limite_de_sinais_nao_voltam() {
    let (mut store, catalog) = store_from(&movies(320));
    // Empates de pontuação vencem pelo menor id: os inéditos têm os maiores, então qualquer
    // assistido que escapasse da exclusão ganharia deles.
    let mut sorted: Vec<String> = catalog.vod.iter().map(|v| v.id.clone()).collect();
    sorted.sort();
    let watched: Vec<String> = sorted[..300].to_vec();
    seed(&mut store, &watched[0]);
    for id in &watched[1..] {
        store.set_progress(1, "s", CategoryKind::Vod, id, 95, Some(100)).unwrap();
    }
    let unseen: HashSet<String> = sorted[300..].iter().cloned().collect();
    let rows = store.recommendations(1, now(), 20).unwrap();
    let got = ids(&rows);
    assert!(!got.is_empty(), "restam 20 filmes inéditos");
    assert!(got.iter().all(|id| unseen.contains(id)), "assistido voltou: {got:?}");
}

#[test]
fn votos_negativos_alem_do_limite_de_sinais_nao_voltam() {
    let (mut store, catalog) = store_from(&movies(330));
    let all: Vec<String> = catalog.vod.iter().map(|v| v.id.clone()).collect();
    // 300 sinais fortes (concluído, curtido e favorito) ocupam as 256 vagas; os 👎 pesam menos.
    for id in &all[..300] {
        seed(&mut store, id);
    }
    for id in &all[300..310] {
        store.set_preference(1, "s", CategoryKind::Vod, id, -1).unwrap();
    }
    let unseen: HashSet<String> = all[310..].iter().cloned().collect();
    let got = ids(&store.recommendations(1, now(), 20).unwrap());
    assert!(!got.is_empty());
    assert!(got.iter().all(|id| unseen.contains(id)), "👎 voltou: {got:?}");
}

fn series_text(series: usize, episodes: usize) -> String {
    let mut text = String::from("#EXTM3U\n");
    for s in 0..series {
        for e in 1..=episodes {
            text.push_str(&format!(
                "#EXTINF:-1 group-title=\"Séries | Drama\",Serie {s:04} S01E{e:02}\nhttp://h/series/s{s}e{e}.mp4\n"
            ));
        }
    }
    text
}

#[test]
fn series_vistas_por_episodios_alem_do_limite_nao_voltam() {
    let (mut store, catalog) = store_from(&series_text(320, 3));
    let by_series = |series_id: &str| -> Vec<String> {
        catalog.episodes.iter().filter(|e| e.series_id == series_id).map(|e| e.id.clone()).collect()
    };
    let all: Vec<String> = catalog.series.iter().map(|s| s.id.clone()).collect();
    assert_eq!(all.len(), 320);
    // Semente: série terminada, curtida e favorita.
    for ep in by_series(&all[0]) {
        store.set_progress(1, "s", CategoryKind::Series, &ep, 100, Some(100)).unwrap();
    }
    store.set_preference(1, "s", CategoryKind::Series, &all[0], 1).unwrap();
    store.add_favorite(1, "s", CategoryKind::Series, &all[0]).unwrap();
    for id in &all[1..300] {
        for ep in by_series(id) {
            store.set_progress(1, "s", CategoryKind::Series, &ep, 100, Some(100)).unwrap();
        }
    }
    let unseen: HashSet<String> = all[300..].iter().cloned().collect();
    let got = ids(&store.recommendations(1, now(), 20).unwrap());
    assert!(!got.is_empty());
    assert!(got.iter().all(|id| unseen.contains(id)), "série vista voltou: {got:?}");
}

fn taste_scenario() -> (Store, Vec<String>) {
    let text = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Origem\nhttp://h/movie/a.mp4\n#EXTINF:-1 group-title=\"Drama\",Mesmo gênero\nhttp://h/movie/b.mp4\n#EXTINF:-1 group-title=\"Drama\",Outro gênero\nhttp://h/movie/c.mp4\n";
    let (store, catalog) = store_from(text);
    let ids = ["Origem", "Mesmo gênero", "Outro gênero"]
        .iter()
        .map(|t| catalog.vod.iter().find(|v| v.title == *t).unwrap().id.clone())
        .collect();
    (store, ids)
}

fn learn(store: &mut Store, id: &str, genre: u32) {
    // data atual: a abertura do banco descarta o gosto com mais de 180 dias
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let mut meta = MediaMetadata::empty(MetadataKind::Vod, now);
    meta.genre_ids = vec![genre];
    store.save_media_metadata(MetadataKind::Vod, "s", id, &meta, Some(now)).unwrap();
}

#[test]
fn sessao_anonima_nao_alimenta_candidatos_pelo_gosto_guardado() {
    let (mut store, ids_) = taste_scenario();
    store.set_record_taste(false);
    for (id, genre) in [(&ids_[0], 28), (&ids_[1], 28), (&ids_[2], 35)] {
        learn(&mut store, id, genre);
    }
    assert!(store.item_taste(MetadataKind::Vod, "s", &ids_[1]).unwrap().is_none(), "anônimo não grava");
    store.set_progress(1, "s", CategoryKind::Vod, &ids_[0], 50, Some(100)).unwrap();
    assert!(store.recommendations(1, 1000, 20).unwrap().is_empty());
    // Fora do modo anônimo, o mesmo cenário recomenda pelo gênero em comum.
    store.set_record_taste(true);
    for (id, genre) in [(&ids_[0], 28), (&ids_[1], 28), (&ids_[2], 35)] {
        learn(&mut store, id, genre);
    }
    let got = ids(&store.recommendations(1, 1000, 20).unwrap());
    assert_eq!(got, vec![ids_[1].clone()]);
}

#[test]
fn contexto_e_reaproveitado_e_invalidado_quando_o_gosto_muda() {
    let (mut store, ids_) = taste_scenario();
    learn(&mut store, &ids_[0], 28);
    learn(&mut store, &ids_[1], 35);
    learn(&mut store, &ids_[2], 35);
    store.set_progress(1, "s", CategoryKind::Vod, &ids_[0], 50, Some(100)).unwrap();
    assert!(store.recommendations(1, 1000, 20).unwrap().is_empty());
    // Sem mudança no banco a segunda chamada devolve o mesmo, a partir do contexto guardado.
    assert!(store.recommendations(1, 1000, 20).unwrap().is_empty());
    // Um detalhe novo muda o gosto: o contexto guardado não pode mascarar isso.
    learn(&mut store, &ids_[1], 28);
    let got = ids(&store.recommendations(1, 1000, 20).unwrap());
    assert_eq!(got, vec![ids_[1].clone()]);
}

#[test]
fn votos_negativos_em_series_alem_do_limite_nao_voltam() {
    let (mut store, catalog) = store_from(&series_text(330, 1));
    let mut all: Vec<String> = catalog.series.iter().map(|s| s.id.clone()).collect();
    all.sort();
    // Os 👎 têm os menores ids (vencem empates) e pesam menos que os 300 sinais fortes.
    let disliked: HashSet<String> = all[..10].iter().cloned().collect();
    for id in &all[..10] {
        store.set_preference(1, "s", CategoryKind::Series, id, -1).unwrap();
    }
    for id in &all[10..310] {
        store.set_preference(1, "s", CategoryKind::Series, id, 1).unwrap();
        store.add_favorite(1, "s", CategoryKind::Series, id).unwrap();
    }
    let got = ids(&store.recommendations(1, now(), 20).unwrap());
    assert!(!got.is_empty());
    assert!(got.iter().all(|id| !disliked.contains(id)), "série 👎 voltou: {got:?}");
}

#[test]
fn contexto_guardado_acompanha_outro_store_no_mesmo_arquivo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recs.sqlite");
    let mut writer = Store::open(&path).unwrap();
    writer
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
    let text = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Origem\nhttp://h/movie/a.mp4\n#EXTINF:-1 group-title=\"Drama\",Alvo\nhttp://h/movie/b.mp4\n";
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    writer.refresh_source("s", &catalog).unwrap();
    let id = |t: &str| catalog.vod.iter().find(|v| v.title == t).unwrap().id.clone();
    let (origin, target) = (id("Origem"), id("Alvo"));
    learn(&mut writer, &origin, 28);
    learn(&mut writer, &target, 35);
    writer.set_progress(1, "s", CategoryKind::Vod, &origin, 50, Some(100)).unwrap();
    let reader = Store::open(&path).unwrap();
    assert!(reader.recommendations(1, 1000, 20).unwrap().is_empty());
    // O escritor muda o gosto: o leitor, com contexto já guardado, precisa ver.
    learn(&mut writer, &target, 28);
    assert_eq!(ids(&reader.recommendations(1, 1000, 20).unwrap()), vec![target.clone()]);
    // E também um voto negativo, dado por outra conexão.
    writer.set_preference(1, "s", CategoryKind::Vod, &target, -1).unwrap();
    assert!(reader.recommendations(1, 1000, 20).unwrap().is_empty());
    // Mudança de progresso do outro lado.
    writer.set_preference(1, "s", CategoryKind::Vod, &target, 1).unwrap();
    writer.set_progress(1, "s", CategoryKind::Vod, &origin, 100, Some(100)).unwrap();
    let again = ids(&reader.recommendations(1, 1000, 20).unwrap());
    assert!(!again.contains(&origin));
}

#[test]
fn favorito_ou_voto_da_serie_nao_vira_episodio_de_outra_quando_os_ids_colidem() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("colisao.sqlite");
    let mut store = Store::open(&path).unwrap();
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
    let catalog = Catalog::from_m3u(parse_catalog(series_text(12, 2).as_bytes(), None, "s").catalog);
    store.refresh_source("s", &catalog).unwrap();
    let mut all: Vec<String> = catalog.series.iter().map(|s| s.id.clone()).collect();
    all.sort();
    let (seed_id, disliked, other) = (all[0].clone(), all[1].clone(), all[2].clone());
    // Xtream: o id de um episódio de `other` passa a ser igual ao id da série `disliked`.
    let episode = catalog.episodes.iter().find(|e| e.series_id == other).unwrap().id.clone();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE episodes SET id = ?1 WHERE id = ?2", [&disliked, &episode])
        .unwrap();
    for ep in catalog.episodes.iter().filter(|e| e.series_id == seed_id) {
        store.set_progress(1, "s", CategoryKind::Series, &ep.id, 100, Some(100)).unwrap();
    }
    store.set_preference(1, "s", CategoryKind::Series, &seed_id, 1).unwrap();
    store.add_favorite(1, "s", CategoryKind::Series, &seed_id).unwrap();
    store.set_preference(1, "s", CategoryKind::Series, &disliked, -1).unwrap();
    let got = ids(&store.recommendations(1, now(), 20).unwrap());
    assert!(!got.is_empty());
    assert!(!got.contains(&disliked), "série com 👎 voltou: {got:?}");
}
