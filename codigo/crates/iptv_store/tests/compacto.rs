// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Catálogo compacto: URLs/imagens como (prefixo, sufixo), textos repetidos como `''`, migração
//! das linhas antigas e manutenção do arquivo. Nenhuma URL aqui é de um provedor real.

use iptv_core::model::{
    CatchupConfig, CatchupMode, Category, CategoryKind, Channel, Episode, Series, Source,
    SourceKind, StreamOptions, Vod,
};
use iptv_store::migrations;
use iptv_store::{Catalog, Store};
use rusqlite::{params, Connection};

fn source(id: &str) -> Source {
    Source {
        id: id.into(),
        name: "Fonte".into(),
        kind: SourceKind::M3uFile,
        url: "lista.m3u".into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

fn channel(i: usize) -> Channel {
    Channel {
        id: format!("c{i}"),
        source_id: "s".into(),
        name: format!("Canal {i}"),
        number: Some(i as u32),
        logo: Some(format!("https://img.exemplo.invalid/logos/{i}.png")),
        group: Some("Abertos".into()),
        category_id: Some("Abertos".into()),
        // metade repete o nome, metade é diferente, um sem tvg-name
        tvg_name: match i % 3 {
            0 => Some(format!("Canal {i}")),
            1 => Some(format!("Outro {i}")),
            _ => None,
        },
        tvg_id: i.is_multiple_of(2).then(|| format!("tv{i}")),
        tvg_shift: None,
        url: format!("http://srv.exemplo.invalid:8080/live/usuario/segredo/{i}.ts"),
        catchup: (i == 1).then_some(CatchupConfig {
            mode: CatchupMode::Default,
            days: 3,
            source: None,
            server_offset_secs: 0,
        }),
        options: StreamOptions::default(),
    }
}

fn catalog() -> Catalog {
    Catalog {
        categories: vec![Category {
            id: "Abertos".into(),
            name: "Abertos".into(),
            kind: CategoryKind::Live,
            order: 0,
            hidden: false,
            locked: false,
        }],
        channels: (0..6).map(channel).collect(),
        vod: vec![Vod {
            id: "v1".into(),
            source_id: "s".into(),
            title: "Filme".into(),
            cover: Some("https://img.exemplo.invalid/capas/f.jpg".into()),
            plot: None,
            year: Some(2020),
            rating: None,
            duration_secs: None,
            container: Some("mp4".into()),
            category_id: None,
            url: "http://srv.exemplo.invalid:8080/movie/usuario/segredo/9.mp4".into(),
        }],
        series: vec![Series {
            id: "se1".into(),
            source_id: "s".into(),
            title: "Série".into(),
            cover: Some("https://img.exemplo.invalid/capas/s.jpg".into()),
            plot: None,
            rating: None,
            category_id: None,
        }],
        episodes: vec![Episode {
            id: "e1".into(),
            series_id: "se1".into(),
            season: 1,
            number: 1,
            title: "Piloto".into(),
            duration_secs: None,
            container: Some("mkv".into()),
            url: "http://srv.exemplo.invalid:8080/series/usuario/segredo/31.mkv".into(),
        }],
    }
}

fn open_with_source(path: &std::path::Path) -> Store {
    let mut st = Store::open(path).unwrap();
    st.add_source(&source("s")).unwrap();
    st
}

#[test]
fn leitura_devolve_os_valores_originais() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.db");
    let cat = catalog();
    let mut st = open_with_source(&path);
    st.refresh_source("s", &cat).unwrap();

    let page = st.channels_page("s", None, 0, 10).unwrap();
    assert_eq!(page, cat.channels, "páginas");
    assert_eq!(st.channel("s", "c3").unwrap().unwrap(), cat.channels[3]);
    assert_eq!(
        st.search_channels("s", "canal 4", 5).unwrap()[0],
        cat.channels[4]
    );
    assert_eq!(
        st.channel_by_number("s", 2).unwrap().unwrap(),
        cat.channels[2]
    );
    assert_eq!(st.vod("s", "v1").unwrap().unwrap(), cat.vod[0]);
    assert_eq!(st.vod_page("s", None, 0, 5).unwrap(), cat.vod);
    assert_eq!(st.series("s", "se1").unwrap().unwrap(), cat.series[0]);
    assert_eq!(st.series_page("s", None, 0, 5).unwrap(), cat.series);
    assert_eq!(st.episodes("s", "se1").unwrap(), cat.episodes);
    assert_eq!(st.episode("s", "e1").unwrap().unwrap(), cat.episodes[0]);
    st.add_favorite(1, "s", CategoryKind::Live, "c0").unwrap();
    assert_eq!(
        st.favorite_channels(1, "s").unwrap(),
        vec![cat.channels[0].clone()]
    );

    // sob o capô: sufixos, ids de prefixo e '' no lugar dos textos repetidos
    let raw = Connection::open(&path).unwrap();
    let (url, pfx, logo, grp, tvg_name): (String, i64, String, String, String) = raw
        .query_row(
            "SELECT url, url_pfx, logo, grp, tvg_name FROM channels WHERE id = 'c0'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(url, "0.ts");
    assert!(pfx > 0);
    assert_eq!(logo, "0.png");
    assert_eq!(grp, "");
    assert_eq!(tvg_name, "");
    let other: String = raw
        .query_row("SELECT tvg_name FROM channels WHERE id = 'c1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(other, "Outro 1");
    let nulo: Option<String> = raw
        .query_row("SELECT tvg_name FROM channels WHERE id = 'c2'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(nulo, None);
    let n: i64 = raw
        .query_row("SELECT COUNT(*) FROM url_prefixes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        n, 5,
        "live, logos, filme, capas, série e episódio: poucos prefixos"
    );
}

#[test]
fn nova_geracao_apaga_os_prefixos_antigos_e_replace_episodes_reusa() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.db");
    let mut st = open_with_source(&path);
    st.refresh_source("s", &catalog()).unwrap();
    let mut cat2 = catalog();
    cat2.channels.truncate(2);
    st.refresh_source("s", &cat2).unwrap();
    let raw = Connection::open(&path).unwrap();
    let gens: Vec<i64> = raw
        .prepare("SELECT DISTINCT generation FROM url_prefixes")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(gens, vec![2]);
    assert_eq!(st.channels_page("s", None, 0, 10).unwrap(), cat2.channels);

    // episódios sob demanda: o mesmo prefixo é reaproveitado
    let before: i64 = raw
        .query_row("SELECT COUNT(*) FROM url_prefixes", [], |r| r.get(0))
        .unwrap();
    let mut e = cat2.episodes[0].clone();
    e.id = "e2".into();
    e.number = 2;
    e.url = "http://srv.exemplo.invalid:8080/series/usuario/segredo/32.mkv".into();
    st.replace_episodes("s", "se1", &[cat2.episodes[0].clone(), e.clone()])
        .unwrap();
    let after: i64 = raw
        .query_row("SELECT COUNT(*) FROM url_prefixes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(before, after);
    let eps = st.episodes("s", "se1").unwrap();
    assert_eq!(eps, vec![cat2.episodes[0].clone(), e]);
}

#[test]
fn migracao_converte_linhas_antigas_sem_mudar_o_que_a_leitura_devolve() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("antigo.db");
    {
        // banco como o app da versão anterior deixou (esquema 3, URLs inteiras)
        let mut c = Connection::open(&path).unwrap();
        c.pragma_update(None, "foreign_keys", true).unwrap();
        migrations::migrate_to(&mut c, 3).unwrap();
        c.execute(
            "INSERT INTO sources (id, name, kind, url, generation) VALUES ('s', 'F', 'm3u_file', 'l.m3u', 1)",
            [],
        )
        .unwrap();
        for i in 0..3 {
            c.execute(
                "INSERT INTO channels (source_id, generation, id, position, name, logo, grp,
                 category_id, tvg_name, url) VALUES ('s', 1, ?1, ?2, ?3, ?4, 'G', 'G', ?3, ?5)",
                params![
                    format!("c{i}"),
                    i,
                    format!("Canal {i}"),
                    format!("https://img.exemplo.invalid/logos/{i}.png"),
                    format!("http://srv.exemplo.invalid/live/u/p/{i}.ts")
                ],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO vod (source_id, generation, id, position, title, cover, url)
             VALUES ('s', 1, 'v', 0, 'Filme', NULL, 'curta')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO episodes (source_id, generation, id, series_id, season, number, title, url)
             VALUES ('s', 1, 'e', 'se', 1, 1, 'Ep', 'http://srv.exemplo.invalid/series/u/p/5.mkv')",
            [],
        )
        .unwrap();
    }
    let st = Store::open(&path).unwrap();
    assert_eq!(st.schema_version().unwrap(), migrations::LATEST_VERSION);
    let chans = st.channels_page("s", None, 0, 10).unwrap();
    assert_eq!(chans.len(), 3);
    assert_eq!(chans[1].url, "http://srv.exemplo.invalid/live/u/p/1.ts");
    assert_eq!(
        chans[1].logo.as_deref(),
        Some("https://img.exemplo.invalid/logos/1.png")
    );
    assert_eq!(chans[1].group.as_deref(), Some("G"));
    assert_eq!(chans[1].tvg_name.as_deref(), Some("Canal 1"));
    let v = st.vod("s", "v").unwrap().unwrap();
    assert_eq!((v.url.as_str(), v.cover.as_deref()), ("curta", None));
    let eps = st.episodes("s", "se").unwrap();
    assert_eq!(eps[0].url, "http://srv.exemplo.invalid/series/u/p/5.mkv");
    let raw = Connection::open(&path).unwrap();
    let url: String = raw
        .query_row("SELECT url FROM channels WHERE id = 'c1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(url, "1.ts");
    // abrir de novo não converte nada de novo
    drop(st);
    let st = Store::open(&path).unwrap();
    assert_eq!(st.channels_page("s", None, 0, 10).unwrap(), chans);
}

#[test]
fn manutencao_esvazia_o_wal_e_compacta_quando_ha_muito_espaco_livre() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    let mut st = open_with_source(&path);
    let mut big = catalog();
    big.channels = (0..4000).map(channel).collect();
    st.refresh_source("s", &big).unwrap();
    // troca por um catálogo minúsculo: a geração antiga vira páginas livres
    st.refresh_source("s", &catalog()).unwrap();
    assert!(st.free_bytes().unwrap() > 0);
    st.optimize_after_import().unwrap();
    assert_eq!(
        st.free_bytes().unwrap(),
        0,
        "VACUUM devolveu as páginas livres"
    );
    let wal = std::fs::metadata(dir.path().join("m.db-wal"))
        .map(|m| m.len())
        .unwrap_or(0);
    assert_eq!(wal, 0);
    assert_eq!(st.channels_page("s", None, 0, 10).unwrap().len(), 6);
}

#[test]
fn cache_negativo_guarda_so_o_que_nao_tem_nota() {
    use iptv_ratings::{Kind, RatingRecord};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.db");
    let mut st = open_with_source(&path);
    st.refresh_source("s", &catalog()).unwrap();
    let key = iptv_ratings::item_key("Filme", Some(2020)).unwrap();
    let rec = RatingRecord {
        k: "m".into(),
        key: key.clone(),
        imdb_id: "tt0000001".into(),
        rating10: 78,
        votes: 1000,
        confidence: 3,
        matched_at: 5,
    };
    st.merge_imdb_matches(
        &[rec],
        &[
            (Kind::Movie, key.clone()),
            (Kind::Movie, "sem nota|0".into()),
        ],
        10,
    )
    .unwrap();
    let raw = Connection::open(&path).unwrap();
    let seen: Vec<String> = raw
        .prepare("SELECT k FROM imdb_seen")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        seen,
        vec!["sem nota|0".to_string()],
        "a chave com nota não repete o texto"
    );
    // para a fila, as duas contam como já processadas
    assert!(!st.imdb_is_queued(Kind::Movie, "Filme", Some(2020)));
    assert_eq!(
        st.imdb_queue().unwrap().len(),
        1,
        "só a série continua na fila"
    );
    assert_eq!(
        st.imdb_for(Kind::Movie, "Filme", Some(2020))
            .unwrap()
            .unwrap()
            .rating10,
        78
    );
}
