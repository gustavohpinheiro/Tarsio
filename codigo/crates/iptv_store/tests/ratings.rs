// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Notas do IMDb no armazenamento: migração, ordenação, filtro, novos itens.

use iptv_core::model::{Category, CategoryKind, Series, Source, SourceKind, Vod};
use iptv_ratings::{Kind, RatingRecord, RatingUpdate};
use iptv_store::{Catalog, PageOpts, Store};

fn vod(id: &str, title: &str, cat: &str) -> Vod {
    Vod {
        id: id.into(),
        source_id: "s".into(),
        title: title.into(),
        cover: None,
        plot: None,
        year: None,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: Some(cat.into()),
        url: format!("http://exemplo.invalid/{id}.mp4"),
    }
}

fn series(id: &str, title: &str) -> Series {
    Series {
        id: id.into(),
        source_id: "s".into(),
        title: title.into(),
        cover: None,
        plot: None,
        rating: None,
        category_id: Some("g".into()),
    }
}

fn rec(k: &str, key: &str, id: &str, r: u16, v: u32) -> RatingRecord {
    RatingRecord {
        k: k.into(),
        key: key.into(),
        imdb_id: id.into(),
        rating10: r,
        votes: v,
        confidence: 2,
        matched_at: 0,
    }
}

fn store() -> Store {
    let mut st = Store::open_in_memory().unwrap();
    st.add_source(&Source {
        id: "s".into(),
        name: "S".into(),
        kind: SourceKind::Xtream,
        url: "http://exemplo.invalid".into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    })
    .unwrap();
    let cat = |id: &str, name: &str, kind| Category {
        id: id.into(),
        name: name.into(),
        kind,
        order: 0,
        hidden: false,
        locked: false,
    };
    st.refresh_source(
        "s",
        &Catalog {
            categories: vec![
                cat("d", "FILMES | DRAMA", CategoryKind::Vod),
                cat("a", "FILMES | ADULTOS", CategoryKind::Vod),
                cat("g", "SÉRIES | DRAMA", CategoryKind::Series),
            ],
            vod: vec![
                vod("1", "Alfa (2001) [L]", "d"),
                vod("2", "Beta", "d"),
                vod("3", "Gama", "d"),
                vod("4", "Proibido", "a"),
            ],
            series: vec![series("s1", "Zeta S"), series("s2", "Teta")],
            ..Catalog::default()
        },
    )
    .unwrap();
    st
}

#[test]
fn necessarios_excluem_adultos_e_levam_a_categoria() {
    let st = store();
    let n = st.ratings_needed().unwrap();
    assert_eq!(n.len(), 5, "3 filmes + 2 séries; adultos ficam de fora");
    let keys: Vec<_> = n.keys().map(|(_, k)| k).collect();
    assert!(keys.contains(&"alfa|2001".to_string()));
}

#[test]
fn ordena_filtra_e_lista_por_nota() {
    let mut st = store();
    st.merge_imdb_matches(
        &[
            rec("m", "alfa|2001", "tt1", 62, 1000),
            rec("m", "beta|0", "tt2", 91, 5000),
            rec("s", "teta|0", "tt3", 80, 10),
        ],
        &[(Kind::Movie, "gama|0".into())],
        1_700_000_000,
    )
    .unwrap();
    assert_eq!(st.imdb_rating_count().unwrap(), 3);
    assert_eq!(st.imdb_updated_at().unwrap(), Some(1_700_000_000));
    let by = PageOpts {
        by_rating: true,
        min_rating10: 0,
    };
    let ids: Vec<_> = st
        .vod_page_by("s", None, 0, 10, by)
        .unwrap()
        .into_iter()
        .map(|v| v.id)
        .collect();
    // 91, 62, sem nota (gama), e o item adulto continua oculto? (categoria visível: aparece)
    assert_eq!(&ids[..3], ["2", "1", "3"]);
    let min = PageOpts {
        by_rating: true,
        min_rating10: 70,
    };
    let ids: Vec<_> = st
        .vod_page_by("s", None, 0, 10, min)
        .unwrap()
        .into_iter()
        .map(|v| v.id)
        .collect();
    assert_eq!(ids, ["2"]);
    assert_eq!(st.vod_count_by("s", None, min).unwrap(), 1);
    assert_eq!(st.series_count_by("s", None, min).unwrap(), 1);
    let s = st.series_page_by("s", None, 0, 10, by).unwrap();
    assert_eq!(s[0].id, "s2");
    // consulta por título
    let r = st
        .imdb_for(Kind::Movie, "Beta [HDR]", None)
        .unwrap()
        .unwrap();
    assert_eq!((r.imdb_id.as_str(), r.rating10, r.votes), ("tt2", 91, 5000));
    assert!((r.rating() - 9.1).abs() < 1e-9);
    assert!(st.imdb_for(Kind::Series, "Beta", None).unwrap().is_none());
}

#[test]
fn novos_itens_so_depois_do_trabalho() {
    let mut st = store();
    assert_eq!(st.imdb_new_item_count().unwrap(), 5);
    let seen: Vec<(Kind, String)> = st.ratings_needed().unwrap().keys().collect();
    st.merge_imdb_matches(&[], &seen, 1).unwrap();
    assert_eq!(st.imdb_new_item_count().unwrap(), 0);
    // chega um filme novo
    let mut cat = Catalog {
        categories: vec![Category {
            id: "d".into(),
            name: "FILMES | DRAMA".into(),
            kind: CategoryKind::Vod,
            order: 0,
            hidden: false,
            locked: false,
        }],
        ..Catalog::default()
    };
    cat.vod.push(vod("9", "Novo Filme", "d"));
    st.refresh_source("s", &cat).unwrap();
    assert_eq!(st.imdb_new_item_count().unwrap(), 1);
}

#[test]
fn backfill_preenche_linhas_antigas() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    {
        let mut st = Store::open(&path).unwrap();
        st.add_source(&Source {
            id: "s".into(),
            name: "S".into(),
            kind: SourceKind::Xtream,
            url: "http://exemplo.invalid".into(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        })
        .unwrap();
        st.refresh_source(
            "s",
            &Catalog {
                vod: vec![vod("1", "Alfa (2001)", "x")],
                ..Catalog::default()
            },
        )
        .unwrap();
    }
    {
        // simula um banco criado antes da migração 3: rkey nulo
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute("UPDATE vod SET rkey = NULL", []).unwrap();
    }
    let mut st = Store::open(&path).unwrap();
    st.merge_imdb_matches(&[rec("m", "alfa|2001", "tt1", 70, 1)], &[], 1)
        .unwrap();
    let ids: Vec<_> = st
        .vod_page_by(
            "s",
            None,
            0,
            5,
            PageOpts {
                by_rating: true,
                min_rating10: 50,
            },
        )
        .unwrap()
        .into_iter()
        .map(|v| v.id)
        .collect();
    assert_eq!(ids, ["1"]);
}

#[test]
fn cache_negativo_fila_e_refazer() {
    let mut st = store();
    // processa 4 dos 5 itens: 1 com nota, 3 sem (cache negativo)
    let all: Vec<(Kind, String)> = st.ratings_needed().unwrap().keys().collect();
    let done: Vec<_> = all.iter().filter(|(_, k)| k != "teta|0").cloned().collect();
    st.merge_imdb_matches(&[rec("m", "beta|0", "tt2", 91, 5000)], &done, 1_000)
        .unwrap();
    // a fila só tem o que nunca foi processado; os sem nota NÃO voltam
    let q: Vec<_> = st.imdb_queue().unwrap().keys().map(|(_, k)| k).collect();
    assert_eq!(q, ["teta|0"]);
    assert_eq!(st.imdb_new_item_count().unwrap(), 1);
    assert_eq!(st.imdb_queue_unrated(1000).unwrap().len(), 1);
    assert_eq!(st.imdb_queue_unrated(1001).unwrap().len(), 4);
    // um novo casamento não mexe no que já estava casado
    st.merge_imdb_matches(
        &[rec("s", "teta|0", "tt3", 80, 10)],
        &[(Kind::Series, "teta|0".into())],
        2_000,
    )
    .unwrap();
    let beta = st.imdb_for(Kind::Movie, "Beta", None).unwrap().unwrap();
    assert_eq!((beta.imdb_id.as_str(), beta.matched_at), ("tt2", 1_000));
    let teta = st.imdb_for(Kind::Series, "Teta", None).unwrap().unwrap();
    assert_eq!(teta.matched_at, 2_000);
    assert_eq!(st.imdb_new_item_count().unwrap(), 0);
    // "Refazer casamento" devolve tudo à fila
    st.clear_imdb_matches().unwrap();
    assert_eq!(st.imdb_rating_count().unwrap(), 0);
    assert_eq!(st.imdb_new_item_count().unwrap(), 5);
}

#[test]
fn atualizacao_diferencial_so_muda_nota_e_votos() {
    let mut st = store();
    st.merge_imdb_matches(
        &[
            rec("m", "beta|0", "tt2", 91, 5000),
            rec("s", "teta|0", "tt3", 80, 10),
        ],
        &[
            (Kind::Movie, "beta|0".into()),
            (Kind::Series, "teta|0".into()),
        ],
        1_000,
    )
    .unwrap();
    let mut ids = st.imdb_known_ids().unwrap();
    ids.sort();
    assert_eq!(ids, ["tt2", "tt3"]);
    let up = [
        RatingUpdate {
            imdb_id: "tt2".into(),
            rating10: 92,
            votes: 6000,
        },
        RatingUpdate {
            imdb_id: "tt3".into(),
            rating10: 80,
            votes: 10, // igual: não conta como mudança
        },
        RatingUpdate {
            imdb_id: "tt9".into(),
            rating10: 50,
            votes: 1, // desconhecido: ignorado
        },
    ];
    assert_eq!(st.apply_imdb_updates(&up, 5_000).unwrap(), 1);
    let b = st.imdb_for(Kind::Movie, "Beta", None).unwrap().unwrap();
    assert_eq!(
        (b.rating10, b.votes, b.imdb_id.as_str(), b.matched_at),
        (92, 6000, "tt2", 1_000)
    );
    assert_eq!(st.imdb_updated_at().unwrap(), Some(5_000));
    assert_eq!(st.imdb_new_item_count().unwrap(), 3, "a fila não muda");
}
