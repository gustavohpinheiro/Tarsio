// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Elenco e direção guardados dos detalhes, categorias iguais às da interface e datas dos sinais.
use iptv_core::m3u::parse_catalog;
use iptv_core::metadata::{CastMember, MediaMetadata, MetadataKind};
use iptv_core::model::{CategoryKind, Source, SourceKind};
use iptv_store::{Catalog, RecommendedCatalogItem, Store};

fn add_source(store: &mut Store, id: &str) {
    store
        .add_source(&Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::M3uFile,
            url: "file".into(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        })
        .unwrap();
}

/// Filmes `(título, categoria)` numa fonte `s`.
fn store_with(movies: &[(&str, &str)]) -> (Store, Catalog) {
    let mut store = Store::open_in_memory().unwrap();
    add_source(&mut store, "s");
    let mut text = String::from("#EXTM3U\n");
    for (i, (title, category)) in movies.iter().enumerate() {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"{category}\",{title}\nhttp://h/movie/{i}.mp4\n"
        ));
    }
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    store.refresh_source("s", &catalog).unwrap();
    (store, catalog)
}

fn id_of(catalog: &Catalog, title: &str) -> String {
    catalog.vod.iter().find(|v| v.title == title).unwrap().id.clone()
}

fn details(store: &mut Store, catalog: &Catalog, title: &str, cast: &[&str], directors: &[&str]) {
    let mut meta = MediaMetadata::empty(MetadataKind::Vod, 1_000);
    meta.cast = cast
        .iter()
        .map(|name| CastMember {
            tmdb_id: None,
            name: (*name).into(),
            character: None,
            photo: None,
        })
        .collect();
    meta.directors = directors.iter().map(|d| (*d).to_string()).collect();
    store
        .save_media_metadata(MetadataKind::Vod, "s", &id_of(catalog, title), &meta, Some(1_000))
        .unwrap();
}

fn titles(rows: &[iptv_store::RecommendationMatch]) -> Vec<String> {
    rows.iter()
        .map(|r| match &r.item {
            RecommendedCatalogItem::Movie(v) => v.title.clone(),
            RecommendedCatalogItem::Series(s) => s.title.clone(),
        })
        .collect()
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[test]
fn direcao_e_elenco_dos_detalhes_aproximam_titulos_de_outra_categoria() {
    let (mut store, catalog) = store_with(&[
        ("Origem", "Ação"),
        ("Mesmo Diretor", "Drama"),
        ("Mesmo Ator", "Drama"),
        ("Sem Relação", "Drama"),
    ]);
    details(&mut store, &catalog, "Origem", &["Atriz Famosa", "Ator Dois"], &["Diretora X"]);
    details(&mut store, &catalog, "Mesmo Diretor", &["Outro"], &["DIRETORA x"]);
    details(&mut store, &catalog, "Mesmo Ator", &["atriz famosa"], &["Alguém"]);
    details(&mut store, &catalog, "Sem Relação", &["Estranho"], &["Desconhecido"]);
    store
        .set_watched(1, "s", CategoryKind::Vod, &id_of(&catalog, "Origem"), true, Some(100))
        .unwrap();
    let rows = store.recommendations(1, 1_000, 10).unwrap();
    // A direção (1,0) pesa mais que um ator (0,4); quem não divide ninguém nem aparece.
    assert_eq!(titles(&rows), vec!["Mesmo Diretor", "Mesmo Ator"]);
    assert_eq!(rows[0].because.as_deref(), Some("Origem"));
    assert!(rows[0].score > rows[1].score);
}

#[test]
fn rejeitar_um_titulo_pesa_contra_quem_divide_o_elenco_dele() {
    let (mut store, catalog) = store_with(&[
        ("Origem", "Ação"),
        ("Rejeitado", "Terror"),
        ("Limpo", "Drama"),
        ("Misturado", "Drama"),
    ]);
    details(&mut store, &catalog, "Origem", &[], &["Diretora X"]);
    details(&mut store, &catalog, "Rejeitado", &["Ator Ruim"], &[]);
    details(&mut store, &catalog, "Limpo", &[], &["Diretora X"]);
    details(&mut store, &catalog, "Misturado", &["Ator Ruim"], &["Diretora X"]);
    store
        .set_watched(1, "s", CategoryKind::Vod, &id_of(&catalog, "Origem"), true, Some(100))
        .unwrap();
    store
        .set_preference(1, "s", CategoryKind::Vod, &id_of(&catalog, "Rejeitado"), -1)
        .unwrap();
    let rows = store.recommendations(1, 1_000, 10).unwrap();
    let limpo = rows.iter().position(|r| matches!(&r.item, RecommendedCatalogItem::Movie(v) if v.title == "Limpo"));
    let misturado = rows.iter().position(|r| matches!(&r.item, RecommendedCatalogItem::Movie(v) if v.title == "Misturado"));
    assert_eq!(limpo, Some(0));
    assert!(misturado.is_none_or(|i| rows[i].score < rows[0].score));
}

#[test]
fn perfis_separados_e_sem_sinais_nada_e_aprendido() {
    let (mut store, catalog) = store_with(&[("Origem", "Ação"), ("Parente", "Drama")]);
    details(&mut store, &catalog, "Origem", &["Atriz"], &[]);
    details(&mut store, &catalog, "Parente", &["Atriz"], &[]);
    let other = store.add_profile("Outra pessoa").unwrap();
    // Sem sinais gravados (é o que acontece no modo anônimo) os detalhes abertos não geram nada.
    assert!(store.recommendations(1, 1_000, 10).unwrap().is_empty());
    store
        .set_watched(1, "s", CategoryKind::Vod, &id_of(&catalog, "Origem"), true, Some(100))
        .unwrap();
    assert_eq!(titles(&store.recommendations(1, 1_000, 10).unwrap()), vec!["Parente"]);
    assert!(
        store.recommendations(other, 1_000, 10).unwrap().is_empty(),
        "o gosto de um perfil não vaza para outro"
    );
}

#[test]
fn gosto_do_titulo_sobrevive_a_poda_do_cache_de_metadados() {
    let (mut store, catalog) = store_with(&[("Origem", "Ação")]);
    details(&mut store, &catalog, "Origem", &["Atriz"], &["Diretora"]);
    for i in 0..410 {
        let mut meta = MediaMetadata::empty(MetadataKind::Vod, 2_000 + i);
        meta.genre_ids = vec![28];
        store
            .save_media_metadata(MetadataKind::Vod, "s", &format!("extra{i}"), &meta, Some(2_000 + i))
            .unwrap();
    }
    let origin = id_of(&catalog, "Origem");
    assert!(store
        .get_media_metadata(MetadataKind::Vod, "s", &origin, None)
        .unwrap()
        .is_none(), "o cache de metadados é podado em 400 entradas");
    let taste = store.item_taste(MetadataKind::Vod, "s", &origin).unwrap().unwrap();
    assert_eq!(taste.credits.cast.len(), 1);
    assert_eq!(taste.credits.directors.len(), 1);
    store.clear_media_metadata().unwrap();
    assert!(store.item_taste(MetadataKind::Vod, "s", &origin).unwrap().is_none());
}

#[test]
fn migracao_preenche_o_gosto_dos_metadados_ja_guardados() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("antigo.sqlite");
    {
        let mut c = rusqlite::Connection::open(&path).unwrap();
        iptv_store::migrations::migrate_to(&mut c, 12).unwrap();
        // data atual: a abertura descarta dados do TMDb com mais de 180 dias
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let mut meta = MediaMetadata::empty(MetadataKind::Series, now);
        meta.genre_ids = vec![18];
        meta.directors = vec!["Diretora".into()];
        c.execute(
            "INSERT INTO media_metadata (kind, source_id, item_id, tmdb_id, fetched_at, accessed_at, payload_json)
             VALUES ('series', 's', 'x', NULL, ?2, ?2, ?1)",
            rusqlite::params![serde_json::to_string(&meta).unwrap(), now],
        )
        .unwrap();
        c.execute(
            "INSERT INTO media_metadata (kind, source_id, item_id, tmdb_id, fetched_at, accessed_at, payload_json)
             VALUES ('vod', 's', 'quebrado', NULL, ?1, ?1, '{nao e json')",
            [now],
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), iptv_store::migrations::LATEST_VERSION);
    let taste = store.item_taste(MetadataKind::Series, "s", "x").unwrap().unwrap();
    assert_eq!(taste.genres, vec![18]);
    assert_eq!(taste.credits.directors.len(), 1);
    assert!(store.item_taste(MetadataKind::Vod, "s", "quebrado").unwrap().is_none());
}

#[test]
fn categorias_seguem_a_regra_de_prefixo_comum_da_interface() {
    let (mut store, catalog) = store_with(&[
        ("Origem", "FILMES | Ação"),
        ("Alvo Ação", "Ação"),
        ("Filme B", "FILMES | Drama"),
        ("Filme C", "FILMES | Terror"),
        ("Filme D", "FILMES | Comédia"),
        ("Gol", "Esportes: Futebol"),
        ("Bola", "Futebol"),
    ]);
    store
        .set_watched(1, "s", CategoryKind::Vod, &id_of(&catalog, "Origem"), true, Some(100))
        .unwrap();
    // "FILMES |" é comum na lista, então "FILMES | Ação" e "Ação" são a mesma categoria.
    assert_eq!(titles(&store.recommendations(1, 1_000, 10).unwrap()), vec!["Alvo Ação"]);
    store
        .set_watched(1, "s", CategoryKind::Vod, &id_of(&catalog, "Gol"), true, Some(100))
        .unwrap();
    let rows = titles(&store.recommendations(1, 1_000, 10).unwrap());
    // "Esportes:" aparece uma vez só: a interface mostra o nome inteiro e "Futebol" é outra coisa.
    assert!(!rows.contains(&"Bola".to_string()), "{rows:?}");
}

#[test]
fn curtidas_e_favoritos_envelhecem_pela_data_em_que_foram_dados() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("datas.sqlite");
    let mut store = Store::open(&path).unwrap();
    add_source(&mut store, "s");
    let text = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Curtido Agora\nhttp://h/movie/1.mp4\n#EXTINF:-1 group-title=\"Drama\",Curtido Antigo\nhttp://h/movie/2.mp4\n#EXTINF:-1 group-title=\"Ação\",Candidato Ação\nhttp://h/movie/3.mp4\n#EXTINF:-1 group-title=\"Drama\",Candidato Drama\nhttp://h/movie/4.mp4\n";
    let catalog = Catalog::from_m3u(parse_catalog(text.as_bytes(), None, "s").catalog);
    store.refresh_source("s", &catalog).unwrap();
    store
        .set_preference(1, "s", CategoryKind::Vod, &id_of(&catalog, "Curtido Agora"), 1)
        .unwrap();
    store
        .set_preference(1, "s", CategoryKind::Vod, &id_of(&catalog, "Curtido Antigo"), 1)
        .unwrap();
    let now = unix_now();
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute(
            "UPDATE preferences SET updated_at = ?1 WHERE item_key = ?2",
            rusqlite::params![now - 120 * 86_400, id_of(&catalog, "Curtido Antigo")],
        )
        .unwrap();
    }
    let rows = store.recommendations(1, now, 10).unwrap();
    assert_eq!(titles(&rows), vec!["Candidato Ação", "Candidato Drama"]);
    // Quatro meias-vidas: a curtida antiga vale 1/16 da recente.
    assert!((rows[1].score / rows[0].score - 1.0 / 16.0).abs() < 1e-6, "{:?}", rows.iter().map(|r| r.score).collect::<Vec<_>>());
}

#[test]
fn banco_novo_chega_a_ultima_versao_com_epg_e_gosto() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("novo.sqlite");
    let store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), iptv_store::migrations::LATEST_VERSION);
    let c = rusqlite::Connection::open(&path).unwrap();
    for table in ["epg_channel_scans", "item_taste"] {
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "{table} deve existir");
    }
}
