// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! M3U classificada no banco (filmes/séries/episódios), reclassificação de bancos antigos,
//! paginação por cursor (keyset) e busca FTS5 (acentos, prefixos).

use iptv_core::m3u::parse_catalog;
use iptv_core::model::{CategoryKind, Source, SourceKind};
use iptv_ratings::{Kind, RatingRecord};
use iptv_store::{migrations, Catalog, PageOpts, Store};
use rusqlite::{params, Connection};

fn fonte(id: &str) -> Source {
    Source {
        id: id.into(),
        name: id.into(),
        kind: SourceKind::M3uFile,
        url: "lista.m3u".into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

/// Lista sintética: 3 canais, N filmes, 2 séries (3 + 2 episódios).
fn lista(filmes: usize) -> String {
    let mut s = String::from("#EXTM3U\n");
    for i in 0..3 {
        s += &format!(
            "#EXTINF:-1 group-title=\"Abertos\",Canal {i} Notícias\nhttp://h.invalid/live/u/p/{i}.ts\n"
        );
    }
    for i in 0..filmes {
        let (grupo, nome) = match i % 3 {
            0 => ("Ação", format!("Mélodie Marais {i}")),
            1 => ("Drama", format!("Senhor das Marés {i}")),
            _ => ("Ação", format!("Dragão Filme {i}")),
        };
        s += &format!(
            "#EXTINF:-1 tvg-logo=\"http://i.invalid/c/{i}.jpg\" group-title=\"{grupo}\",{nome}\nhttp://h.invalid/movie/u/p/{}.mp4\n",
            1000 + i
        );
    }
    for (nome, eps) in [("Casa de Papel", 3), ("Série Exemplo", 2)] {
        for e in 1..=eps {
            s += &format!(
                "#EXTINF:-1 group-title=\"Séries\",{nome} S01E0{e} - Ep {e}\nhttp://h.invalid/series/u/p/{}{e}.mkv\n",
                nome.len()
            );
        }
    }
    s
}

fn importar(st: &mut Store, src: &str, texto: &str) {
    st.add_source(&fonte(src)).unwrap();
    let p = parse_catalog(texto.as_bytes(), None, src);
    st.refresh_source(src, &Catalog::from_m3u(p.catalog))
        .unwrap();
}

#[test]
fn m3u_vira_filmes_series_e_episodios() {
    let mut st = Store::open_in_memory().unwrap();
    importar(&mut st, "s", &lista(10));
    assert_eq!(st.channel_count("s", None).unwrap(), 3);
    assert_eq!(st.vod_count("s", None).unwrap(), 10);
    assert_eq!(st.series_count("s", None).unwrap(), 2);
    let series = st.series_page("s", None, 0, 10).unwrap();
    assert_eq!(series[0].title, "Casa de Papel");
    let eps = st.episodes("s", &series[0].id).unwrap();
    assert_eq!(eps.len(), 3);
    assert_eq!((eps[0].season, eps[0].number), (1, 1));
    assert_eq!(eps[1].title, "Ep 2");
    // a URL (com prefixo compartilhado) é remontada inteira
    assert!(eps[0].url.starts_with("http://h.invalid/series/u/p/"));
    assert_eq!(eps[0].container.as_deref(), Some("mkv"));
    // o episódio é achado pelo id, para retomar/assistido
    assert_eq!(st.episode("s", &eps[2].id).unwrap().unwrap().number, 3);
    // categorias por tipo
    let nomes = |k| -> Vec<String> {
        st.categories("s", k, false)
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect()
    };
    assert_eq!(nomes(CategoryKind::Live), ["Abertos"]);
    assert_eq!(nomes(CategoryKind::Vod), ["Ação", "Drama"]);
    assert_eq!(nomes(CategoryKind::Series), ["Séries"]);
}

#[test]
fn cursor_percorre_tudo_igual_ao_deslocamento() {
    let mut st = Store::open_in_memory().unwrap();
    importar(&mut st, "s", &lista(250));
    for categoria in [None, Some("Ação")] {
        let esperado: Vec<String> = st
            .vod_page("s", categoria, 0, 1000)
            .unwrap()
            .into_iter()
            .map(|v| v.id)
            .collect();
        let mut vistos = Vec::new();
        let mut cursor: Option<String> = None;
        let mut paginas = 0;
        loop {
            let p = st
                .vod_page_after("s", categoria, cursor.as_deref(), 100, PageOpts::default())
                .unwrap();
            vistos.extend(p.items.into_iter().map(|v| v.id));
            paginas += 1;
            match p.next {
                Some(n) => cursor = Some(n),
                None => break,
            }
        }
        assert_eq!(vistos, esperado, "categoria {categoria:?}");
        assert!(paginas >= 2);
    }
    // cursor inválido ou de outra ordem é recusado
    assert!(st
        .vod_page_after("s", None, Some("xyz"), 10, PageOpts::default())
        .is_err());
    let por_nota = PageOpts {
        by_rating: true,
        min_rating10: 0,
    };
    assert!(st
        .vod_page_after("s", None, Some("p5"), 10, por_nota)
        .is_err());
}

#[test]
fn cursor_na_ordem_por_nota() {
    let mut st = Store::open_in_memory().unwrap();
    importar(&mut st, "s", &lista(30));
    let rec = |key: &str, id: &str, r: u16, v: u32| RatingRecord {
        k: "m".into(),
        key: key.into(),
        imdb_id: id.into(),
        rating10: r,
        votes: v,
        confidence: 2,
        matched_at: 0,
    };
    st.merge_imdb_matches(
        &[
            rec("melodie marais 0|0", "tt1", 80, 100),
            rec("senhor das mares 1|0", "tt2", 90, 50),
            rec("dragao filme 2|0", "tt3", 80, 900),
        ],
        &[(Kind::Movie, "melodie marais 3|0".into())],
        1,
    )
    .unwrap();
    let por_nota = PageOpts {
        by_rating: true,
        min_rating10: 0,
    };
    let esperado: Vec<String> = st
        .vod_page_by("s", None, 0, 100, por_nota)
        .unwrap()
        .into_iter()
        .map(|v| v.title)
        .collect();
    assert_eq!(
        &esperado[..3],
        ["Senhor das Marés 1", "Dragão Filme 2", "Mélodie Marais 0"]
    );
    let mut vistos = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let p = st
            .vod_page_after("s", None, cursor.as_deref(), 7, por_nota)
            .unwrap();
        vistos.extend(p.items.into_iter().map(|v| v.title));
        match p.next {
            Some(n) => cursor = Some(n),
            None => break,
        }
    }
    assert_eq!(vistos, esperado);
}

#[test]
fn busca_fts_com_acentos_e_prefixos() {
    let mut st = Store::open_in_memory().unwrap();
    importar(&mut st, "s", &lista(30));
    let titulos = |q: &str| -> Vec<String> {
        st.search_vod("s", q, 100)
            .unwrap()
            .into_iter()
            .map(|v| v.title)
            .collect()
    };
    // sem acento acha com acento, e vice-versa; prefixo de palavra; todas as palavras
    assert_eq!(titulos("melodie").len(), 10);
    assert_eq!(titulos("MÉLODIE mara").len(), 10);
    assert_eq!(titulos("dragao")[0], "Dragão Filme 2");
    assert_eq!(titulos("senhor mares").len(), 10);
    assert_eq!(titulos("mares senhor").len(), 10);
    assert!(titulos("zzz").is_empty());
    assert!(titulos("%").is_empty());
    assert!(titulos("  ").is_empty());
    // o que começa pela busca vem antes: "marais" não é início de nome, "melodie" é
    assert!(titulos("marais")[0].starts_with("Mélodie"));
    // séries, canais e categoria
    assert_eq!(st.search_series("s", "casa pap", 5).unwrap().len(), 1);
    assert_eq!(st.search_channels("s", "noticias", 10).unwrap().len(), 3);
    assert_eq!(
        st.search_vod_in("s", Some("Drama"), "senhor", 100)
            .unwrap()
            .len(),
        10
    );
    assert!(st
        .search_vod_in("s", Some("Drama"), "melodie", 100)
        .unwrap()
        .is_empty());
    // limite
    assert_eq!(st.search_vod("s", "filme", 4).unwrap().len(), 4);
    // categoria oculta some da busca
    st.hide_category("s", CategoryKind::Vod, "Drama", true)
        .unwrap();
    assert!(st.search_vod("s", "senhor", 10).unwrap().is_empty());
}

#[test]
fn indice_de_busca_acompanha_a_geracao_e_a_remocao() {
    let mut st = Store::open_in_memory().unwrap();
    importar(&mut st, "s", &lista(6));
    importar(
        &mut st,
        "outra",
        "#EXTM3U\n#EXTINF:-1,Mélodie Outra\nhttp://h.invalid/movie/u/p/1.mp4\n",
    );
    assert_eq!(st.search_vod("s", "melodie", 10).unwrap().len(), 2);
    assert_eq!(st.search_vod("outra", "melodie", 10).unwrap().len(), 1);
    // nova geração sem esses filmes: a busca não devolve mais nada
    importar(
        &mut st,
        "s",
        "#EXTM3U\n#EXTINF:-1,Novo Filme\nhttp://h.invalid/movie/u/p/9.mp4\n",
    );
    assert!(st.search_vod("s", "melodie", 10).unwrap().is_empty());
    assert_eq!(st.search_vod("s", "novo", 10).unwrap().len(), 1);
    assert_eq!(st.search_vod("outra", "melodie", 10).unwrap().len(), 1);
    st.remove_source("outra").unwrap();
    st.add_source(&fonte("outra")).unwrap();
    assert!(st.search_vod("outra", "melodie", 10).unwrap().is_empty());
}

/// Id do filme "m1": hash da URL completa, como na importação.
fn filme_id() -> String {
    iptv_core::m3u::stable_id("http://h.invalid/movie/u/p/10.mp4")
}

/// Banco na versão 5 (importação antiga: tudo como canal) com um prefixo de URL compartilhado.
fn banco_antigo(path: &std::path::Path) {
    let mut c = Connection::open(path).unwrap();
    migrations::migrate_to(&mut c, 5).unwrap();
    c.execute(
        "INSERT INTO sources (id, name, kind, url, generation) VALUES ('s', 'S', 'm3u_file', 'l.m3u', 1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO url_prefixes (source_id, generation, id, prefix) VALUES
         ('s', 1, 1, 'http://h.invalid/live/u/p/'),
         ('s', 1, 2, 'http://h.invalid/movie/u/p/'),
         ('s', 1, 3, 'http://h.invalid/series/u/p/')",
        [],
    )
    .unwrap();
    // (id, nome, grupo, sufixo, id do prefixo)
    let linhas = [
        ("c1", "Canal Um", "Abertos", "1.ts", 1),
        ("m1", "Filme Bom", "Ação", "10.mp4", 2),
        ("m2", "Outro Filme", "Ação", "11.mkv", 2),
        ("e1", "Casa de Papel S01E02 - Plano", "Séries", "20.mkv", 3),
        ("e2", "Casa de Papel S01E01", "Séries", "21.mkv", 3),
        ("e3", "Dark S02E05", "Séries", "22.mkv", 3),
    ];
    for (i, (id, nome, grupo, suf, pfx)) in linhas.iter().enumerate() {
        // como a importação antiga: o id do canal é o hash da URL completa
        let id = if *pfx == 2 && *id == "m1" {
            filme_id()
        } else {
            id.to_string()
        };
        c.execute(
            "INSERT INTO channels (source_id, generation, id, position, name, grp, category_id, url, url_pfx)
             VALUES ('s', 1, ?1, ?2, ?3, ?4, ?4, ?5, ?6)",
            params![id, i as i64, nome, grupo, suf, pfx],
        )
        .unwrap();
    }
    for g in ["Abertos", "Ação", "Séries"] {
        c.execute(
            "INSERT INTO categories (source_id, kind, id, name, hidden) VALUES ('s', 'live', ?1, ?1, ?2)",
            params![g, i64::from(g == "Ação")],
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO favorites (profile_id, source_id, kind, item_key, added_at) VALUES (1, 's', 'live', ?1, 0)",
        [filme_id()],
    )
    .unwrap();
}

#[test]
fn banco_antigo_e_reclassificado_na_migracao() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("antigo.db");
    banco_antigo(&path);
    // abrir sem esperar: o esquema novo já vale, mas o catálogo antigo segue como estava
    let mut adiado = Store::open_deferred(&path).unwrap();
    assert!(adiado.has_pending_upgrades());
    assert_eq!(
        adiado.channel_count("s", None).unwrap(),
        4,
        "Ação oculta: 4 canais visíveis"
    );
    adiado.run_pending_upgrades().unwrap();
    assert!(!adiado.has_pending_upgrades());
    drop(adiado);
    let st = Store::open(&path).unwrap();
    assert_eq!(st.schema_version().unwrap(), migrations::LATEST_VERSION);
    assert_eq!(st.channel_count("s", None).unwrap(), 1);
    assert_eq!(
        st.vod_count("s", None).unwrap(),
        0,
        "categoria Ação estava oculta"
    );
    let vod = st
        .vod("s", &filme_id())
        .unwrap()
        .expect("o id do canal vira o id do filme");
    assert_eq!(vod.url, "http://h.invalid/movie/u/p/10.mp4");
    assert_eq!(vod.container.as_deref(), Some("mp4"));
    let series = st.series_page("s", None, 0, 10).unwrap();
    assert_eq!(series.len(), 2);
    let casa = series.iter().find(|s| s.title == "Casa de Papel").unwrap();
    let eps = st.episodes("s", &casa.id).unwrap();
    assert_eq!(eps.iter().map(|e| e.number).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(eps[1].title, "Plano");
    assert_eq!(eps[0].url, "http://h.invalid/series/u/p/21.mkv");
    // o estado da categoria (oculta) vai junto; a categoria ao vivo vazia some
    let live = st.categories("s", CategoryKind::Live, true).unwrap();
    assert_eq!(
        live.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Abertos"]
    );
    let vod_cats = st.categories("s", CategoryKind::Vod, true).unwrap();
    assert!(vod_cats.len() == 1 && vod_cats[0].hidden);
    // favorito do canal virou favorito do filme
    assert!(st
        .is_favorite(1, "s", CategoryKind::Vod, &filme_id())
        .unwrap());
    // busca já enxerga os novos tipos (a categoria dos filmes está oculta; a das séries não)
    assert_eq!(st.search_series("s", "dark", 5).unwrap().len(), 1);
    assert!(st.search_vod("s", "filme", 5).unwrap().is_empty());
    assert_eq!(st.search_channels("s", "canal", 5).unwrap().len(), 1);
    // abrir de novo não mexe em nada (idempotente)
    drop(st);
    let mut st = Store::open(&path).unwrap();
    assert_eq!(st.series_count("s", None).unwrap(), 2);
    let r = st.reclassify_m3u("s").unwrap();
    assert_eq!((r.movies, r.series, r.episodes), (0, 0, 0));
}

#[test]
fn fts5_esta_disponivel_no_sqlite_embutido() {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE VIRTUAL TABLE t USING fts5(n, tokenize='unicode61 remove_diacritics 2', prefix='2 3');
         INSERT INTO t VALUES ('Ação e Emoção');",
    )
    .unwrap();
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM t WHERE t MATCH 'acao'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1);
}
