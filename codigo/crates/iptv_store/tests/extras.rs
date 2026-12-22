// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes das consultas auxiliares para as cascas (busca, número, episódios, progresso).

use iptv_core::model::{
    Category, CategoryKind, Channel, Episode, Series, Source, SourceKind, StreamOptions, Vod,
};
use iptv_store::{Catalog, Store};

fn source() -> Source {
    Source {
        id: "s1".into(),
        name: "Fonte".into(),
        kind: SourceKind::M3uUrl,
        url: "http://exemplo.invalid/y.m3u".into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

fn ch(id: &str, name: &str, number: u32, cat: &str) -> Channel {
    Channel {
        id: id.into(),
        source_id: "s1".into(),
        name: name.into(),
        number: Some(number),
        logo: None,
        group: Some(cat.into()),
        category_id: Some(cat.into()),
        tvg_id: None,
        tvg_name: None,
        tvg_shift: None,
        url: format!("http://exemplo.invalid/{id}"),
        catchup: None,
        options: StreamOptions::default(),
    }
}

fn setup() -> Store {
    let mut st = Store::open_in_memory().unwrap();
    st.add_source(&source()).unwrap();
    let mut cat = Catalog::from_m3u_channels(vec![
        ch("a", "Ação TV HD", 10, "Filmes"),
        ch("b", "Notícias 24h", 11, "News"),
        ch("c", "Canal Acao Max", 12, "Filmes"),
    ]);
    cat.categories.push(Category {
        id: "V".into(),
        name: "Drama".into(),
        kind: CategoryKind::Vod,
        order: 0,
        hidden: false,
        locked: false,
    });
    cat.vod.push(Vod {
        id: "v1".into(),
        source_id: "s1".into(),
        title: "O Último Filme".into(),
        cover: None,
        plot: None,
        year: Some(2020),
        rating: None,
        duration_secs: Some(1000),
        container: None,
        category_id: Some("V".into()),
        url: "http://exemplo.invalid/v1".into(),
    });
    cat.series.push(Series {
        id: "sr1".into(),
        source_id: "s1".into(),
        title: "Série Boa".into(),
        cover: None,
        plot: None,
        rating: None,
        category_id: None,
    });
    st.refresh_source("s1", &cat).unwrap();
    st
}

#[test]
fn busca_ignora_acento_e_caixa_e_prioriza_prefixo() {
    let st = setup();
    let r = st.search_channels("s1", "acao", 10).unwrap();
    let ids: Vec<_> = r.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["a", "c"]);
    assert_eq!(st.search_channels("s1", "max", 10).unwrap().len(), 1);
    // curingas do LIKE são tratados como texto literal
    assert!(st.search_channels("s1", "%", 10).unwrap().is_empty());
    assert_eq!(st.search_vod("s1", "ultimo", 5).unwrap().len(), 1);
    assert_eq!(st.search_series("s1", "serie", 5).unwrap().len(), 1);
}

#[test]
fn busca_respeita_categoria_oculta() {
    let mut st = setup();
    st.hide_category("s1", CategoryKind::Live, "News", true)
        .unwrap();
    assert!(st.search_channels("s1", "noticias", 10).unwrap().is_empty());
    assert!(st.channel_by_number("s1", 11).unwrap().is_none());
}

#[test]
fn canal_por_numero_e_itens_por_id() {
    let st = setup();
    assert_eq!(st.channel_by_number("s1", 11).unwrap().unwrap().id, "b");
    assert!(st.channel_by_number("s1", 99).unwrap().is_none());
    assert!(st.vod("s1", "v1").unwrap().is_some());
    assert!(st.series("s1", "sr1").unwrap().is_some());
    assert!(st.vod("s1", "nao").unwrap().is_none());
}

#[test]
fn episodios_sob_demanda_e_continuar_assistindo() {
    let mut st = setup();
    let eps = vec![Episode {
        id: "e1".into(),
        series_id: "sr1".into(),
        season: 1,
        number: 1,
        title: "Piloto".into(),
        duration_secs: Some(100),
        container: None,
        url: "http://exemplo.invalid/e1".into(),
    }];
    assert_eq!(st.replace_episodes("s1", "sr1", &eps).unwrap(), 1);
    // idempotente
    assert_eq!(st.replace_episodes("s1", "sr1", &eps).unwrap(), 1);
    assert_eq!(st.episodes("s1", "sr1").unwrap().len(), 1);
    assert_eq!(st.episode("s1", "e1").unwrap().unwrap().title, "Piloto");
    assert!(st.episode("s1", "zz").unwrap().is_none());
    st.update_series_details("s1", "sr1", None, Some("sinopse"))
        .unwrap();
    assert_eq!(
        st.series("s1", "sr1").unwrap().unwrap().plot.as_deref(),
        Some("sinopse")
    );

    st.set_progress(1, "s1", CategoryKind::Vod, "v1", 50, Some(1000))
        .unwrap();
    st.set_progress(1, "s1", CategoryKind::Vod, "v2", 990, Some(1000))
        .unwrap();
    st.set_progress(1, "s1", CategoryKind::Live, "a", 5, None)
        .unwrap();
    let r = st.recent_progress(1, 10).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].item_key, "v1");
}

#[test]
fn busca_restrita_a_categoria() {
    let st = setup();
    // "acao" aparece em dois canais da categoria Filmes; em News não há nenhum
    let r = st
        .search_channels_in("s1", Some("Filmes"), "acao", 10)
        .unwrap();
    assert_eq!(r.len(), 2);
    assert!(st
        .search_channels_in("s1", Some("News"), "acao", 10)
        .unwrap()
        .is_empty());
    let r = st
        .search_channels_in("s1", Some("News"), "noticias", 10)
        .unwrap();
    assert_eq!(r.len(), 1);
    // sem categoria = todas (mesmo resultado da busca global)
    assert_eq!(
        st.search_channels_in("s1", None, "acao", 10).unwrap().len(),
        st.search_channels("s1", "acao", 10).unwrap().len()
    );
    // filmes e séries
    assert_eq!(
        st.search_vod_in("s1", Some("V"), "ultimo", 5)
            .unwrap()
            .len(),
        1
    );
    assert!(st
        .search_vod_in("s1", Some("X"), "ultimo", 5)
        .unwrap()
        .is_empty());
    assert!(st
        .search_series_in("s1", Some("inexistente"), "serie", 5)
        .unwrap()
        .is_empty());
}

#[test]
fn busca_em_categoria_oculta_continua_vazia() {
    let mut st = setup();
    st.hide_category("s1", CategoryKind::Live, "News", true)
        .unwrap();
    assert!(st
        .search_channels_in("s1", Some("News"), "noticias", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn candidatos_de_titulo_sao_palavras_inteiras_e_paginam() {
    let mut st = Store::open_in_memory().unwrap();
    st.add_source(&source()).unwrap();
    let mut cat = Catalog::from_m3u_channels(Vec::new());
    let vod = |id: String, title: String| Vod {
        id, source_id: "s1".into(), title, cover: None, plot: None, year: Some(2001), rating: None,
        duration_secs: None, container: None, category_id: None, url: "http://exemplo.invalid/v".into(),
    };
    for n in 0..700 {
        cat.vod.push(vod(format!("v{n}"), format!("Casa Azul {n}")));
    }
    cat.vod.push(vod("alvo".into(), "Casa Azul".into()));
    cat.vod.push(vod("outro".into(), "Azul Casa".into()));
    st.refresh_source("s1", &cat).unwrap();
    assert!(st.title_index_ready().unwrap());
    // "casa azul" casa as 702 linhas com as duas palavras inteiras (em qualquer ordem), em páginas por posição
    let first = st.vod_matching_title("s1", "casa azul", 500, 0).unwrap();
    assert_eq!(first.len(), 500);
    let second = st.vod_matching_title("s1", "casa azul", 500, 500).unwrap();
    assert_eq!(second.len(), 202);
    assert_eq!(second.last().unwrap().id, "outro");
    // palavra incompleta (prefixo) e texto sem palavras não casam
    assert!(st.vod_matching_title("s1", "cas", 500, 0).unwrap().is_empty());
    assert!(st.vod_matching_title("s1", "   ", 500, 0).unwrap().is_empty());
}
