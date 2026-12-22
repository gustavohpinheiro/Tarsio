// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Confirmação pela capa (TMDb) no armazenamento: fila, cache positivo/negativo e aplicação.

use iptv_core::model::{Category, CategoryKind, Source, SourceKind, Vod};
use iptv_ratings::tmdb::{poster_hash, CONFIDENCE_POSTER};
use iptv_ratings::{Kind, RatingRecord, RatingUpdate, TmdbRecord};
use iptv_store::{Catalog, Store};

fn vod(id: &str, title: &str, cover: Option<&str>) -> Vod {
    Vod {
        id: id.into(),
        source_id: "s".into(),
        title: title.into(),
        cover: cover.map(|c| c.to_string()),
        plot: None,
        year: None,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: Some("d".into()),
        url: format!("http://exemplo.invalid/{id}.mp4"),
    }
}

fn tm(file: &str) -> String {
    format!("https://image.tmdb.org/t/p/w500/{file}")
}

fn store(vods: Vec<Vod>) -> Store {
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
    st.refresh_source(
        "s",
        &Catalog {
            categories: vec![Category {
                id: "d".into(),
                name: "FILMES | DRAMA".into(),
                kind: CategoryKind::Vod,
                order: 0,
                hidden: false,
                locked: false,
            }],
            vod: vods,
            ..Catalog::default()
        },
    )
    .unwrap();
    st
}

fn rec(key: &str, id: &str, conf: u8) -> RatingRecord {
    RatingRecord {
        k: "m".into(),
        key: key.into(),
        imdb_id: id.into(),
        rating10: 50,
        votes: 10,
        confidence: conf,
        matched_at: 1,
    }
}

#[test]
fn fila_inclui_itens_novos_sem_capa_e_baixa_confianca() {
    let mut st = store(vec![
        vod("1", "Sem nota", Some(&tm("a.jpg"))),
        vod("2", "Dica", Some(&tm("b.jpg"))),
        vod("3", "Unico", Some(&tm("c.jpg"))),
        vod("4", "Outra capa", Some("https://exemplo.invalid/x.jpg")),
        vod("5", "Sem capa", None),
        vod("6", "Sem nota", Some(&tm("a2.jpg"))), // mesma chave: um item só
    ]);
    st.merge_imdb_matches(
        &[rec("dica|0", "tt1", 3), rec("unico|0", "tt2", 2)],
        &[],
        10,
    )
    .unwrap();
    let q = st.tmdb_queue(false).unwrap();
    let keys: Vec<_> = q.iter().map(|i| i.key.as_str()).collect();
    assert_eq!(keys, ["sem nota|0", "dica|0", "outra capa|0", "sem capa|0"]);
    assert_eq!(q[0].poster, "/a.jpg");
    // "verificar todos" inclui os de confiança alta
    let all = st.tmdb_queue(true).unwrap();
    assert_eq!(all.len(), 5);
}

#[test]
fn cache_negativo_so_refaz_com_capa_nova() {
    let mut st = store(vec![vod("1", "Alvo", Some(&tm("a.jpg")))]);
    let item = st.tmdb_queue(false).unwrap().remove(0);
    st.tmdb_save(&[TmdbRecord {
        k: "m".into(),
        key: item.key.clone(),
        tmdb_id: 0,
        imdb_id: String::new(),
        ph: poster_hash("/a.jpg"),
        at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64,
        by: 0,
    }])
    .unwrap();
    assert!(
        st.tmdb_queue(true).unwrap().is_empty(),
        "negativo não repete"
    );
    assert_eq!(st.tmdb_confirmed_count().unwrap(), 0);
    assert_eq!(st.tmdb_checked_count().unwrap(), 1);
    // a capa mudou na lista
    st.refresh_source(
        "s",
        &Catalog {
            categories: vec![Category {
                id: "d".into(),
                name: "FILMES | DRAMA".into(),
                kind: CategoryKind::Vod,
                order: 0,
                hidden: false,
                locked: false,
            }],
            vod: vec![vod("1", "Alvo", Some(&tm("nova.jpg")))],
            ..Catalog::default()
        },
    )
    .unwrap();
    assert_eq!(st.tmdb_queue(false).unwrap().len(), 1);
    // "conferir de novo"
    st.tmdb_clear().unwrap();
    assert_eq!(st.tmdb_checked_count().unwrap(), 0);
}

fn confirmed(key: &str, imdb: &str) -> TmdbRecord {
    TmdbRecord {
        k: "m".into(),
        key: key.into(),
        tmdb_id: 77,
        imdb_id: imdb.into(),
        ph: poster_hash("/a.jpg"),
        at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64,
        by: 1,
    }
}

#[test]
fn aplicar_sobrepoe_o_casamento_por_titulo_e_adiciona_o_que_faltava() {
    let mut st = store(vec![vod("1", "Chao", Some(&tm("a.jpg")))]);
    // casamento por título errado (popular) e um item sem nota
    st.merge_imdb_matches(&[rec("chao|0", "tt-errado", 4)], &[], 10)
        .unwrap();
    st.tmdb_save(&[
        confirmed("chao|0", "tt9843402"),
        confirmed("novo|0", "tt5035240"),
    ])
    .unwrap();
    assert_eq!(st.tmdb_unapplied_count().unwrap(), 2);
    let mut ids = st.tmdb_ids_without_rating().unwrap();
    ids.sort();
    assert_eq!(ids, ["tt5035240", "tt9843402"]);
    let ups = [
        RatingUpdate {
            imdb_id: "tt9843402".into(),
            rating10: 71,
            votes: 900,
        },
        RatingUpdate {
            imdb_id: "tt5035240".into(),
            rating10: 64,
            votes: 120,
        },
    ];
    let a = st.tmdb_apply(&ups, 99).unwrap();
    assert_eq!(
        (a.overridden, a.added, a.removed, a.confirmed),
        (1, 1, 0, 0)
    );
    let r = st.imdb_for(Kind::Movie, "Chao", None).unwrap().unwrap();
    assert_eq!(r.imdb_id, "tt9843402");
    assert_eq!(r.rating10, 71);
    assert_eq!(r.confidence, CONFIDENCE_POSTER);
    let n = st.imdb_for(Kind::Movie, "Novo", None).unwrap().unwrap();
    assert_eq!(n.imdb_id, "tt5035240");
    assert_eq!(st.tmdb_unapplied_count().unwrap(), 0);
    assert_eq!(st.tmdb_confirmed_count().unwrap(), 2);
    // aplicar de novo não muda nada
    assert_eq!(st.tmdb_apply(&[], 100).unwrap(), Default::default());
    // a fila já não tem o item (confiança "capa")
    assert!(st.tmdb_queue(true).unwrap().is_empty());
}

#[test]
fn titulo_confirmado_sem_nota_remove_a_nota_errada() {
    let mut st = store(vec![vod("1", "Chao", Some(&tm("a.jpg")))]);
    st.merge_imdb_matches(&[rec("chao|0", "tt-errado", 3)], &[], 10)
        .unwrap();
    st.tmdb_save(&[confirmed("chao|0", "tt0000001")]).unwrap();
    let a = st.tmdb_apply(&[], 99).unwrap();
    assert_eq!(a.removed, 1);
    assert!(st.imdb_for(Kind::Movie, "Chao", None).unwrap().is_none());
    // não tenta de novo na próxima vez
    assert_eq!(st.tmdb_unapplied_count().unwrap(), 0);
}

#[test]
fn mesmo_titulo_so_confirma_e_refazer_casamento_reaplica() {
    let mut st = store(vec![vod("1", "Chao", Some(&tm("a.jpg")))]);
    st.merge_imdb_matches(&[rec("chao|0", "tt1", 4)], &[], 10)
        .unwrap();
    st.tmdb_save(&[confirmed("chao|0", "tt1")]).unwrap();
    let a = st.tmdb_apply(&[], 99).unwrap();
    assert_eq!(a.confirmed, 1);
    assert_eq!(
        st.imdb_for(Kind::Movie, "Chao", None)
            .unwrap()
            .unwrap()
            .confidence,
        CONFIDENCE_POSTER
    );
    // "Refazer casamento" apaga as notas, mas a identidade confirmada volta a ser aplicada
    st.clear_imdb_matches().unwrap();
    assert!(st.imdb_for(Kind::Movie, "Chao", None).unwrap().is_none());
    assert_eq!(st.tmdb_unapplied_count().unwrap(), 1);
    st.merge_imdb_matches(&[rec("chao|0", "tt-popular", 4)], &[], 11)
        .unwrap();
    let a = st
        .tmdb_apply(
            &[RatingUpdate {
                imdb_id: "tt1".into(),
                rating10: 80,
                votes: 5,
            }],
            12,
        )
        .unwrap();
    assert_eq!(a.overridden, 1);
    assert_eq!(
        st.imdb_for(Kind::Movie, "Chao", None)
            .unwrap()
            .unwrap()
            .imdb_id,
        "tt1"
    );
}

#[test]
fn nota_surje_depois_para_imdb_id_ja_conhecido() {
    let mut st = store(vec![vod("1", "Novo", None)]);
    st.tmdb_save(&[confirmed("novo|0", "tt5035240")]).unwrap();
    st.tmdb_apply(&[], 10).unwrap();
    assert!(st.imdb_for(Kind::Movie, "Novo", None).unwrap().is_none());
    assert!(st.imdb_known_ids().unwrap().contains(&"tt5035240".to_string()));
    assert_eq!(st.apply_imdb_updates(&[RatingUpdate { imdb_id: "tt5035240".into(), rating10: 64, votes: 120 }], 20).unwrap(), 1);
    let rating = st.imdb_for(Kind::Movie, "Novo", None).unwrap().unwrap();
    assert_eq!((rating.imdb_id.as_str(), rating.rating10), ("tt5035240", 64));
}

#[test]
fn atualizacao_tardia_nao_troca_outro_casamento_existente() {
    let mut st = store(vec![vod("1", "Novo", None)]);
    st.tmdb_save(&[confirmed("novo|0", "tt5035240")]).unwrap();
    st.tmdb_apply(&[], 10).unwrap();
    st.merge_imdb_matches(&[rec("novo|0", "tt0000001", 2)], &[], 11).unwrap();
    st.apply_imdb_updates(&[RatingUpdate { imdb_id: "tt5035240".into(), rating10: 64, votes: 120 }], 20).unwrap();
    assert_eq!(st.imdb_for(Kind::Movie, "Novo", None).unwrap().unwrap().imdb_id, "tt0000001");
}

#[test]
fn lote_aplica_notas_conhecidas_e_preserva_as_demais() {
    let mut st = store(vec![vod("1", "Novo", None), vod("2", "Outro", None)]);
    st.merge_imdb_matches(&[rec("antigo|0", "tt1", 2), rec("outro|0", "ttvelho", 2)], &[], 10).unwrap();
    st.tmdb_save(&[confirmed("novo|0", "tt1"), confirmed("outro|0", "ttdesconhecido")]).unwrap();
    assert_eq!(st.tmdb_apply_known(20).unwrap(), 1);
    assert_eq!(st.imdb_for(Kind::Movie, "Novo", None).unwrap().unwrap().imdb_id, "tt1");
    assert_eq!(st.imdb_for(Kind::Movie, "Outro", None).unwrap().unwrap().imdb_id, "ttvelho");
    assert_eq!(st.tmdb_unapplied_count().unwrap(), 1);
}

#[test]
fn fila_renova_negativos_e_identidades_sem_imdb() {
    let mut st = store(vec![vod("1", "Alvo", None), vod("2", "Outro", None)]);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let records = [TmdbRecord { k: "m".into(), key: "alvo|0".into(), tmdb_id: 0, imdb_id: "".into(), ph: poster_hash(""), at: now, by: 0 },
        TmdbRecord { k: "m".into(), key: "outro|0".into(), tmdb_id: 5, imdb_id: "".into(), ph: poster_hash(""), at: now, by: 2 }];
    st.tmdb_save(&records).unwrap();
    assert!(st.tmdb_queue(false).unwrap().is_empty());
    let mut stale = records.clone(); stale[0].at = now - 31*86400; stale[1].at = now - 8*86400;
    st.tmdb_save(&stale).unwrap();
    assert_eq!(st.tmdb_queue(false).unwrap().len(), 2);
}
