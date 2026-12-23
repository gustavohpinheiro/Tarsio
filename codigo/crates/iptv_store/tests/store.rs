// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes do armazenamento SQLite (arquivos temporários; sem rede).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iptv_core::model::{
    CatchupConfig, CatchupMode, Category, CategoryKind, Channel, Episode, Programme, Series,
    Source, SourceKind, StreamOptions, Vod,
};
use iptv_core::xmltv::XmltvChannel;
use iptv_store::migrations::{self, LATEST_VERSION};
use iptv_store::{Catalog, Store, StoreError, DEFAULT_PROFILE_ID};
use iptv_core::access::{CategoryGrant, ChildPolicy};
use rusqlite::Connection;

fn source(id: &str) -> Source {
    Source {
        id: id.into(),
        name: format!("Fonte {id}"),
        kind: SourceKind::Xtream,
        url: "http://exemplo.invalid:8080".into(),
        username: Some("usuario".into()),
        secret_ref: Some(format!("iptv/{id}")),
        user_agent: None,
        refresh_hours: Some(12),
    }
}

fn channel(src: &str, id: &str, name: &str, cat: Option<&str>) -> Channel {
    Channel {
        id: id.into(),
        source_id: src.into(),
        name: name.into(),
        number: None,
        logo: None,
        group: None,
        category_id: cat.map(String::from),
        tvg_id: None,
        tvg_name: None,
        tvg_shift: None,
        url: format!("http://exemplo.invalid/{id}.ts"),
        catchup: None,
        options: StreamOptions::default(),
    }
}

fn category(id: &str, name: &str, order: u32) -> Category {
    Category {
        id: id.into(),
        name: name.into(),
        kind: CategoryKind::Live,
        order,
        hidden: false,
        locked: false,
    }
}

/// `n` canais `c0..cN` distribuídos em 3 categorias (`k0`, `k1`, `k2`).
fn big_catalog(src: &str, n: usize, prefix: &str) -> Catalog {
    Catalog {
        categories: (0..3)
            .map(|i| category(&format!("k{i}"), &format!("Cat {i}"), i))
            .collect(),
        channels: (0..n)
            .map(|i| {
                channel(
                    src,
                    &format!("c{i}"),
                    &format!("{prefix}-{i}"),
                    Some(&format!("k{}", i % 3)),
                )
            })
            .collect(),
        ..Catalog::default()
    }
}

fn store_with(src: &str, cat: &Catalog) -> Store {
    let mut st = Store::open_in_memory().unwrap();
    st.add_source(&source(src)).unwrap();
    st.refresh_source(src, cat).unwrap();
    st
}

#[test]
fn guia_reaproveita_vinculos_e_so_compara_canais_novos() {
    let initial = Catalog { channels: vec![channel("s", "a", "Aurora", None), channel("s", "b", "Sem guia", None)], ..Catalog::default() };
    let mut st = store_with("s", &initial);
    let guide = st.add_manual_epg_source("guia", "https://example.invalid/guide").unwrap();
    let xml_channels = vec![XmltvChannel { id: "g".into(), display_names: vec!["Aurora".into()], icon: None }];
    st.replace_epg_source_data(&guide.id, xml_channels, vec![], 100).unwrap();
    assert_eq!(st.cached_epg_bindings("s").unwrap().len(), 1);
    let changed = Catalog { channels: vec![channel("s", "a", "Outro", None), channel("s", "b", "Aurora", None), channel("s", "c", "Aurora FHD", None)], ..Catalog::default() };
    st.refresh_source("s", &changed).unwrap();
    st.update_epg_bindings("s", 100).unwrap();
    let bindings = st.cached_epg_bindings("s").unwrap();
    assert_eq!(bindings.len(), 2);
    assert_eq!(bindings["a"].epg_channel_id, "g");
    assert_eq!(bindings["c"].epg_channel_id, "g");
    assert!(!bindings.contains_key("b"));
}

#[test]
fn limpar_guia_remove_validadores_e_recuo() {
    let mut st = Store::open_in_memory().unwrap();
    let guide = st.add_manual_epg_source("guia", "https://example.invalid/guide").unwrap();
    for key in ["epg_http", "epg_checked", "epg_backoff"] {
        st.set_setting(&format!("{key}:{}", guide.id), "123").unwrap();
    }
    st.clear_epg_source_cache(&guide.id).unwrap();
    assert_eq!(st.get_setting(&format!("epg_http:{}", guide.id)).unwrap().as_deref(), Some(""));
    for key in ["epg_checked", "epg_backoff"] {
        assert_eq!(st.get_setting(&format!("{key}:{}", guide.id)).unwrap().as_deref(), Some("0"));
    }
}

#[test]
fn pin_tem_espera_crescente_persistida() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("pin.db");
    let mut st = Store::open(&db).unwrap();
    st.set_pin("1234").unwrap();
    for _ in 0..5 { assert!(!st.verify_pin_at("0000", 100).unwrap()); }
    drop(st);
    let st = Store::open(&db).unwrap();
    assert!(!st.verify_pin_at("1234", 129).unwrap());
    assert!(!st.verify_pin_at("0000", 130).unwrap());
    assert!(!st.verify_pin_at("1234", 189).unwrap());
    assert!(!st.verify_pin_at("0000", 190).unwrap());
    assert!(!st.verify_pin_at("1234", 489).unwrap());
    assert!(st.verify_pin_at("1234", 490).unwrap());
    assert!(st.verify_pin_at("1234", 490).unwrap());
}

#[test]
fn categorias_lote_e_ordem_sobrevivem_refresh_e_isolam_fonte() {
    let cat = big_catalog("s1", 6, "Canal");
    let mut st = store_with("s1", &cat);
    st.add_source(&source("s2")).unwrap();
    st.refresh_source("s2", &big_catalog("s2", 6, "Outro")).unwrap();
    let ids = vec!["k1".into(), "k2".into()];
    st.hide_categories("s1", CategoryKind::Live, &ids, true).unwrap();
    st.reorder_categories("s1", CategoryKind::Live, &ids, iptv_core::categories::CategoryMove::Top).unwrap();
    st.refresh_source("s1", &cat).unwrap();
    let all = st.categories("s1", CategoryKind::Live, true).unwrap();
    assert_eq!(all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["k1", "k2", "k0"]);
    assert_eq!(st.categories("s1", CategoryKind::Live, false).unwrap().len(), 1);
    assert_eq!(st.categories("s2", CategoryKind::Live, false).unwrap().len(), 3);
    assert!(st.hide_categories("s1", CategoryKind::Live, &["k0".into(), "errada".into()], true).is_err());
    assert_eq!(st.categories("s1", CategoryKind::Live, false).unwrap().len(), 1);
}

#[test]
fn ordem_do_provedor_muda_ate_usuario_reordenar() {
    let original = big_catalog("s", 3, "Canal");
    let mut st = store_with("s", &original);
    let mut changed = original.clone();
    changed.categories[0].order = 2;
    changed.categories[2].order = 0;
    st.refresh_source("s", &changed).unwrap();
    assert_eq!(st.categories("s", CategoryKind::Live, true).unwrap()[0].id, "k2");
    st.reorder_categories("s", CategoryKind::Live, &["k0".into()], iptv_core::categories::CategoryMove::Top).unwrap();
    st.refresh_source("s", &original).unwrap();
    assert_eq!(st.categories("s", CategoryKind::Live, true).unwrap()[0].id, "k0");
}

#[test]
fn t_paginacao() {
    let st = store_with("s1", &big_catalog("s1", 1050, "Canal"));
    assert_eq!(st.channel_count("s1", None).unwrap(), 1050);

    // Percorre tudo em páginas de 100: sem repetição nem lacuna, na ordem do provedor.
    let mut seen = Vec::new();
    let mut offset = 0;
    loop {
        let page = st.channels_page("s1", None, offset, 100).unwrap();
        if page.is_empty() {
            break;
        }
        assert!(page.len() <= 100);
        offset += page.len();
        seen.extend(page.into_iter().map(|c| c.id));
    }
    assert_eq!(seen.len(), 1050);
    let expected: Vec<String> = (0..1050).map(|i| format!("c{i}")).collect();
    assert_eq!(seen, expected);

    // Última página parcial e offset além do fim.
    assert_eq!(st.channels_page("s1", None, 1000, 100).unwrap().len(), 50);
    assert!(st.channels_page("s1", None, 5000, 100).unwrap().is_empty());
    assert!(st.channels_page("s1", None, 0, 0).unwrap().is_empty());

    // Filtro por categoria: k1 recebe os índices 1, 4, 7, ...
    assert_eq!(st.channel_count("s1", Some("k1")).unwrap(), 350);
    let p = st.channels_page("s1", Some("k1"), 0, 3).unwrap();
    assert_eq!(
        p.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["c1", "c4", "c7"]
    );
    assert_eq!(
        st.channels_page("s1", Some("k1"), 349, 10).unwrap().len(),
        1
    );
}

#[test]
fn t_migracao_v0_para_atual() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogo.db");

    // Banco novo (user_version = 0) sobe até a versão mais recente.
    {
        let c = Connection::open(&path).unwrap();
        assert_eq!(migrations::current_version(&c).unwrap(), 0);
    }
    let st = Store::open(&path).unwrap();
    assert_eq!(st.schema_version().unwrap(), LATEST_VERSION);
    assert_eq!(
        st.profiles().unwrap().len(),
        1,
        "perfil padrão criado pela migração 2"
    );
    drop(st);

    // Banco criado na versão 1, com dados, é atualizado sem perdê-los.
    let path2 = dir.path().join("antigo.db");
    {
        let mut c = Connection::open(&path2).unwrap();
        assert_eq!(migrations::migrate_to(&mut c, 1).unwrap(), 1);
        c.execute(
            "INSERT INTO sources (id, name, kind, url) VALUES ('velha', 'Antiga', 'm3u_url', 'https://exemplo.invalid/l.m3u')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO channels (source_id, generation, id, position, name, url)
             VALUES ('velha', 0, 'x', 0, 'Canal X', 'https://exemplo.invalid/x')",
            [],
        )
        .unwrap();
    }
    let mut st = Store::open(&path2).unwrap();
    assert_eq!(st.schema_version().unwrap(), LATEST_VERSION);
    assert_eq!(st.sources().unwrap().len(), 1);
    assert_eq!(st.channels_page("velha", None, 0, 10).unwrap().len(), 1);
    assert!(st.set_setting("k", "v").is_ok(), "tabelas da v2 existem");
    drop(st);

    // Reabrir é idempotente; esquema mais novo que o suportado é recusado.
    assert_eq!(
        Store::open(&path2).unwrap().schema_version().unwrap(),
        LATEST_VERSION
    );
    {
        let c = Connection::open(&path2).unwrap();
        c.execute_batch(&format!("PRAGMA user_version = {}", LATEST_VERSION + 5))
            .unwrap();
    }
    assert!(matches!(
        Store::open(&path2).err().unwrap(),
        StoreError::SchemaTooNew { .. }
    ));
}

#[test]
fn t_cona01_funciona_offline_com_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.db");
    {
        let mut st = Store::open(&path).unwrap();
        st.add_source(&source("s1")).unwrap();
        let mut cat = big_catalog("s1", 30, "Cache");
        cat.channels[0].catchup = Some(CatchupConfig {
            mode: CatchupMode::Xc,
            days: 3,
            source: None,
            server_offset_secs: 0,
        });
        st.refresh_source("s1", &cat).unwrap();
    } // fecha a conexão: nada de rede, apenas o arquivo.

    let st = Store::open(&path).unwrap();
    let srcs = st.sources().unwrap();
    assert_eq!(srcs.len(), 1);
    assert_eq!(srcs[0].secret_ref.as_deref(), Some("iptv/s1"));
    let page = st.channels_page("s1", None, 0, 100).unwrap();
    assert_eq!(page.len(), 30);
    assert_eq!(page[0].name, "Cache-0");
    assert_eq!(page[0].catchup.as_ref().unwrap().days, 3);
    assert_eq!(
        st.categories("s1", CategoryKind::Live, false)
            .unwrap()
            .len(),
        3
    );
    assert!(st.last_refresh("s1").unwrap().is_some());
}

#[test]
fn t_troca_atomica() {
    const N: usize = 400;
    const GENERATIONS: usize = 25;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("atomico.db");

    let mut writer = Store::open(&path).unwrap();
    writer.add_source(&source("s1")).unwrap();
    writer
        .refresh_source("s1", &big_catalog("s1", N, "g0"))
        .unwrap();

    let reader = Store::open(&path).unwrap(); // segunda conexão (WAL)
    let done = Arc::new(AtomicBool::new(false));
    let done_w = done.clone();
    let handle = std::thread::spawn(move || {
        for g in 1..=GENERATIONS {
            writer
                .refresh_source("s1", &big_catalog("s1", N, &format!("g{g}")))
                .unwrap();
        }
        done_w.store(true, Ordering::SeqCst);
    });

    let mut reads = 0u32;
    let mut distinct = std::collections::BTreeSet::new();
    loop {
        let finished = done.load(Ordering::SeqCst);
        let page = reader.channels_page("s1", None, 0, 10_000).unwrap();
        // Nunca parcial (menos itens) nem misto (prefixos de gerações diferentes).
        assert_eq!(page.len(), N, "catálogo parcial observado");
        let prefix = page[0].name.split('-').next().unwrap().to_string();
        assert!(
            page.iter()
                .all(|c| c.name.split('-').next().unwrap() == prefix),
            "gerações misturadas"
        );
        distinct.insert(prefix);
        reads += 1;
        if finished {
            break;
        }
    }
    handle.join().unwrap();
    assert!(reads >= 1);
    // Ao final só resta a última geração.
    let last = reader.channels_page("s1", None, 0, 10_000).unwrap();
    assert!(last[0].name.starts_with(&format!("g{GENERATIONS}-")));
    assert_eq!(reader.generation("s1").unwrap(), GENERATIONS as i64 + 1);
}

#[test]
fn t_imp001b_geracao_antiga_e_apagada() {
    let mut st = store_with("s1", &big_catalog("s1", 10, "a"));
    st.refresh_source("s1", &big_catalog("s1", 4, "b")).unwrap();
    let rows = st.channel_count("s1", None).unwrap();
    assert_eq!(rows, 4); // só a geração corrente permanece
    assert_eq!(st.generation("s1").unwrap(), 2);
}

#[test]
fn refresh_de_fonte_inexistente_falha_sem_efeito() {
    let mut st = Store::open_in_memory().unwrap();
    let err = st
        .refresh_source("nao-existe", &big_catalog("nao-existe", 3, "x"))
        .err()
        .unwrap();
    assert!(matches!(err, StoreError::NotFound(_)));
    assert!(st.sources().unwrap().is_empty());
}

#[test]
fn t_ocultar_categoria() {
    let mut st = store_with("s1", &big_catalog("s1", 30, "Canal"));
    assert_eq!(st.channel_count("s1", None).unwrap(), 30);

    st.hide_category("s1", CategoryKind::Live, "k1", true)
        .unwrap();
    // Itens da categoria oculta somem das listagens e das contagens.
    assert_eq!(st.channel_count("s1", None).unwrap(), 20);
    let all = st.channels_page("s1", None, 0, 100).unwrap();
    assert_eq!(all.len(), 20);
    assert!(all.iter().all(|c| c.category_id.as_deref() != Some("k1")));
    assert!(st
        .channels_page("s1", Some("k1"), 0, 100)
        .unwrap()
        .is_empty());
    // A lista de categorias só mostra a oculta se pedido.
    let vis = st.categories("s1", CategoryKind::Live, false).unwrap();
    assert_eq!(vis.len(), 2);
    let todas = st.categories("s1", CategoryKind::Live, true).unwrap();
    assert_eq!(todas.len(), 3);
    assert!(todas.iter().find(|c| c.id == "k1").unwrap().hidden);

    // A escolha do usuário sobrevive a uma atualização da fonte (inclusive renomear).
    st.rename_category("s1", CategoryKind::Live, "k0", Some("Meus Filmes"))
        .unwrap();
    st.refresh_source("s1", &big_catalog("s1", 30, "Novo"))
        .unwrap();
    assert_eq!(st.channel_count("s1", None).unwrap(), 20);
    let todas = st.categories("s1", CategoryKind::Live, true).unwrap();
    assert!(todas.iter().find(|c| c.id == "k1").unwrap().hidden);
    assert_eq!(
        todas.iter().find(|c| c.id == "k0").unwrap().name,
        "Meus Filmes"
    );

    // Reexibir.
    st.hide_category("s1", CategoryKind::Live, "k1", false)
        .unwrap();
    assert_eq!(st.channel_count("s1", None).unwrap(), 30);
    assert!(matches!(
        st.hide_category("s1", CategoryKind::Live, "inexistente", true),
        Err(StoreError::NotFound(_))
    ));
}

fn prog(ch: &str, start: i64, stop: i64, title: &str) -> Programme {
    Programme {
        channel_id: ch.into(),
        start,
        stop,
        title: title.into(),
        desc: None,
        category: None,
    }
}

#[test]
fn t_janela_epg() {
    let mut st = Store::open_in_memory().unwrap();
    let h = 3600;
    let t0 = 1_700_000_000;
    let n = st
        .import_programmes(vec![
            prog("a", t0, t0 + h, "A1"),
            prog("a", t0 + h, t0 + 2 * h, "A2"),
            prog("a", t0 + 2 * h, t0 + 3 * h, "A3"),
            prog("b", t0 + h / 2, t0 + 3 * h / 2, "B1"),
            prog("b", t0 + 10 * h, t0 + 11 * h, "B-longe"),
        ])
        .unwrap();
    assert_eq!(n, 5);

    // Janela [t0+30min, t0+2h): pega A1 (termina após o início), A2 e B1; A3 começa no limite
    // superior (exclusivo) e fica de fora.
    let ids = ["a".to_string(), "b".to_string()];
    let w = st.epg_window(&ids, t0 + h / 2, t0 + 2 * h).unwrap();
    let titles: Vec<_> = w.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["A1", "A2", "B1"]);

    // Programa que termina exatamente no início da janela não entra.
    let w = st.epg_window(&["a"], t0 + h, t0 + h + 1).unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].title, "A2");

    // Canal sem programação e janela vazia.
    assert!(st
        .epg_window(&["zzz"], t0, t0 + 100 * h)
        .unwrap()
        .is_empty());
    assert!(st.epg_window::<&str>(&[], t0, t0 + h).unwrap().is_empty());

    // now/next.
    let (now, next) = st.now_next("a", t0 + h + 5).unwrap();
    assert_eq!(now.unwrap().title, "A2");
    assert_eq!(next.unwrap().title, "A3");
    let (now, next) = st.now_next("a", t0 + 2 * h + 5).unwrap();
    assert_eq!(now.unwrap().title, "A3");
    assert!(next.is_none());
    // Lacuna entre programas: sem "agora", mas com próximo.
    let (now, next) = st.now_next("b", t0 + 5 * h).unwrap();
    assert!(now.is_none());
    assert_eq!(next.unwrap().title, "B-longe");

    // Limpeza de programas antigos.
    assert_eq!(st.purge_programmes_before(t0 + 2 * h).unwrap(), 2); // A1 e B1 já terminaram
}

#[test]
fn import_programmes_em_lote_e_idempotente() {
    let mut st = Store::open_in_memory().unwrap();
    let make = |title: &str| {
        (0..12_000)
            .map(|i| prog("c", i * 60, i * 60 + 60, &format!("{title}{i}")))
            .collect::<Vec<_>>()
    };
    assert_eq!(st.import_programmes(make("v1-")).unwrap(), 12_000);
    // Reimportar substitui em vez de duplicar.
    assert_eq!(st.import_programmes(make("v2-")).unwrap(), 12_000);
    let w = st.epg_window(&["c"], 0, 100_000_000).unwrap();
    assert_eq!(w.len(), 12_000);
    assert_eq!(w[0].title, "v2-0");
}

#[test]
fn epg_channels_para_casamento() {
    let mut st = Store::open_in_memory().unwrap();
    st.import_epg_channels(vec![XmltvChannel {
        id: "aurora.br".into(),
        display_names: vec!["Aurora".into(), "Rede Aurora".into()],
        icon: None,
    }])
    .unwrap();
    st.import_programmes(vec![
        prog("aurora.br", 100, 200, "X"),
        prog("aurora.br", 300, 400, "Y"),
    ])
    .unwrap();
    let ch = st.epg_channels(250).unwrap();
    assert_eq!(ch.len(), 1);
    assert_eq!(ch[0].display_names, ["Aurora", "Rede Aurora"]);
    assert_eq!(ch[0].future_programs, 1);
}

#[test]
fn t_pin_bloqueia_categoria() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pin.db");
    let mut st = Store::open(&path).unwrap();
    st.add_source(&source("s1")).unwrap();
    st.refresh_source("s1", &big_catalog("s1", 30, "Canal"))
        .unwrap();

    // Sem PIN não há como bloquear.
    assert!(!st.has_pin().unwrap());
    assert!(!st.verify_pin("1234").unwrap());
    assert!(matches!(
        st.lock_category("s1", CategoryKind::Live, "k2"),
        Err(StoreError::NoPin)
    ));
    // PIN inválido.
    for ruim in ["", "123", "abcd", "123456789", "12 34"] {
        assert!(
            matches!(st.set_pin(ruim), Err(StoreError::InvalidPin)),
            "{ruim}"
        );
    }

    st.set_pin("4321").unwrap();
    assert!(st.has_pin().unwrap());
    assert!(st.verify_pin("4321").unwrap());
    assert!(!st.verify_pin("1234").unwrap());
    // Definir de novo exige change_pin com o PIN atual.
    assert!(st.set_pin("9999").is_err());
    assert!(matches!(
        st.change_pin("0000", "9999"),
        Err(StoreError::WrongPin)
    ));

    st.lock_category("s1", CategoryKind::Live, "k2").unwrap();
    assert!(st.is_locked("s1", CategoryKind::Live, "k2").unwrap());
    assert!(!st.is_locked("s1", CategoryKind::Live, "k0").unwrap());

    // Bloqueada: acesso direto negado, listagem geral omite.
    assert!(matches!(
        st.channels_page("s1", Some("k2"), 0, 100),
        Err(StoreError::Locked)
    ));
    assert_eq!(st.channels_page("s1", None, 0, 100).unwrap().len(), 20);
    // Com o PIN correto, acessa.
    assert!(matches!(
        st.channels_page_unlocked("s1", Some("k2"), 0, 100, "0000"),
        Err(StoreError::WrongPin)
    ));
    assert_eq!(
        st.channels_page_unlocked("s1", Some("k2"), 0, 100, "4321")
            .unwrap()
            .len(),
        10
    );
    // O bloqueio persiste após reabrir e após atualizar a fonte.
    drop(st);
    let mut st = Store::open(&path).unwrap();
    assert!(st.is_locked("s1", CategoryKind::Live, "k2").unwrap());
    st.refresh_source("s1", &big_catalog("s1", 30, "Novo"))
        .unwrap();
    assert!(st.is_locked("s1", CategoryKind::Live, "k2").unwrap());

    // Desbloquear exige o PIN.
    assert!(matches!(
        st.unlock_category("s1", CategoryKind::Live, "k2", "0000"),
        Err(StoreError::WrongPin)
    ));
    st.unlock_category("s1", CategoryKind::Live, "k2", "4321")
        .unwrap();
    assert_eq!(
        st.channels_page("s1", Some("k2"), 0, 100).unwrap().len(),
        10
    );

    // Trocar o PIN.
    st.change_pin("4321", "5555").unwrap();
    assert!(!st.verify_pin("4321").unwrap());
    assert!(st.verify_pin("5555").unwrap());
}

#[test]
fn pin_guardado_com_pbkdf2_e_sal_aleatorio() {
    let dir = tempfile::tempdir().unwrap();
    let mut rows = Vec::new();
    for n in 0..2 {
        let path = dir.path().join(format!("p{n}.db"));
        let mut st = Store::open(&path).unwrap();
        st.set_pin("2468").unwrap();
        drop(st);
        let c = Connection::open(&path).unwrap();
        let row: (Vec<u8>, Vec<u8>, u32) = c
            .query_row("SELECT salt, hash, iterations FROM parental", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        rows.push(row);
    }
    for (salt, hash, iters) in &rows {
        assert!(*iters >= 100_000);
        assert_eq!(salt.len(), 16);
        assert_eq!(hash.len(), 32);
        assert_ne!(hash.as_slice(), b"2468");
    }
    assert_ne!(rows[0].0, rows[1].0, "o sal deve ser aleatório");
    assert_ne!(rows[0].1, rows[1].1);
}

#[test]
fn senha_da_fonte_nunca_e_gravada() {
    // A tabela `sources` só tem `secret_ref`: confere pelo esquema real em disco.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.db");
    drop(Store::open(&path).unwrap());
    let c = Connection::open(&path).unwrap();
    let mut st = c.prepare("PRAGMA table_info(sources)").unwrap();
    let names: Vec<String> = st
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(names.contains(&"secret_ref".to_string()));
    assert!(!names
        .iter()
        .any(|n| n.contains("pass") || n.contains("senha")));
}

#[test]
fn t_favorito_sobrevive_refresh() {
    let mut st = store_with("s1", &big_catalog("s1", 20, "v1"));
    st.add_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c7")
        .unwrap();
    assert!(st
        .is_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c7")
        .unwrap());

    // Nova geração com ordem invertida e conteúdo diferente: o favorito segue o canal.
    let mut novo = big_catalog("s1", 20, "v2");
    novo.channels.reverse();
    let stats = st.refresh_source("s1", &novo).unwrap();
    assert_eq!(stats.generation, 2);
    assert!(st
        .is_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c7")
        .unwrap());
    let fav = st.favorite_channels(DEFAULT_PROFILE_ID, "s1").unwrap();
    assert_eq!(fav.len(), 1);
    assert_eq!(fav[0].name, "v2-7");

    // Canal some e volta: o favorito é mantido e reaparece.
    let sem = Catalog {
        channels: novo
            .channels
            .iter()
            .filter(|c| c.id != "c7")
            .cloned()
            .collect(),
        categories: novo.categories.clone(),
        ..Catalog::default()
    };
    st.refresh_source("s1", &sem).unwrap();
    assert!(st
        .favorite_channels(DEFAULT_PROFILE_ID, "s1")
        .unwrap()
        .is_empty());
    st.refresh_source("s1", &novo).unwrap();
    assert_eq!(
        st.favorite_channels(DEFAULT_PROFILE_ID, "s1")
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn favorito_e_revinculado_por_tvg_id_quando_o_id_muda() {
    let mut cat = big_catalog("s1", 5, "v1");
    for (i, c) in cat.channels.iter_mut().enumerate() {
        c.tvg_id = Some(format!("tvg{i}"));
    }
    let mut st = Store::open_in_memory().unwrap();
    let mut src = source("s1");
    src.kind = SourceKind::M3uUrl;
    st.add_source(&src).unwrap();
    st.refresh_source("s1", &cat).unwrap();
    st.add_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c2")
        .unwrap();

    // O provedor trocou os ids (ex.: URL mudou), mas manteve o tvg-id.
    let mut novo = cat.clone();
    for c in &mut novo.channels {
        c.id = format!("novo-{}", c.id);
    }
    let stats = st.refresh_source("s1", &novo).unwrap();
    assert_eq!(stats.favorites_rebound, 1);
    let fav = st.favorite_channels(DEFAULT_PROFILE_ID, "s1").unwrap();
    assert_eq!(fav.len(), 1);
    assert_eq!(fav[0].id, "novo-c2");
    assert_eq!(
        st.favorite_keys(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live)
            .unwrap(),
        ["novo-c2"]
    );
}

#[test]
fn favorito_nao_e_revinculado_quando_tvg_id_e_ambiguo() {
    let mut cat = big_catalog("s1", 1, "original");
    cat.channels[0].tvg_id = Some("compartilhado".into());
    let mut st = Store::open_in_memory().unwrap();
    let mut src = source("s1");
    src.kind = SourceKind::M3uUrl;
    st.add_source(&src).unwrap();
    st.refresh_source("s1", &cat).unwrap();
    st.add_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c0")
        .unwrap();

    let mut novo = cat.clone();
    novo.channels[0].id = "novo1".into();
    let mut outro = novo.channels[0].clone();
    outro.id = "novo2".into();
    novo.channels.push(outro);
    assert_eq!(st.refresh_source("s1", &novo).unwrap().favorites_rebound, 0);
    assert_eq!(
        st.favorite_keys(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live).unwrap(),
        ["c0"]
    );
}

#[test]
fn favorito_sem_id_do_provedor_e_pastas_sobrevivem_troca_de_url() {
    let cat = big_catalog("s1", 1, "Canal");
    let mut st = Store::open_in_memory().unwrap();
    let mut src = source("s1");
    src.kind = SourceKind::M3uUrl;
    st.add_source(&src).unwrap();
    st.refresh_source("s1", &cat).unwrap();
    st.set_favorites_batch(DEFAULT_PROFILE_ID, &[("s1".into(), CategoryKind::Live, "c0".into())], true).unwrap();
    let mut folders = st.favorite_folders(DEFAULT_PROFILE_ID).unwrap();
    folders.create("f", "Casa").unwrap();
    let old = Store::favorite_folder_item_key("s1", CategoryKind::Live, "c0").unwrap();
    folders.transfer(None, "f", &[old], false).unwrap();
    st.save_favorite_folders(DEFAULT_PROFILE_ID, &folders).unwrap();
    let mut next = cat.clone();
    next.channels[0].id = "novo".into();
    assert_eq!(st.refresh_source("s1", &next).unwrap().favorites_rebound, 1);
    assert!(st.is_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "novo").unwrap());
    let expected = Store::favorite_folder_item_key("s1", CategoryKind::Live, "novo").unwrap();
    assert_eq!(st.favorite_folders(DEFAULT_PROFILE_ID).unwrap().list()[0].items, [expected]);
}

#[test]
fn favorito_legado_sem_chave_alternativa_e_migrado_no_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    let cat = big_catalog("s1", 1, "Canal");
    let mut st = Store::open(&path).unwrap();
    let mut src = source("s1");
    src.kind = SourceKind::M3uUrl;
    st.add_source(&src).unwrap();
    st.refresh_source("s1", &cat).unwrap();
    st.add_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c0").unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE favorites SET alt_key = NULL WHERE item_key = 'c0'", []).unwrap();
    drop(db);
    let mut next = cat.clone();
    next.channels[0].id = "novo".into();
    assert_eq!(st.refresh_source("s1", &next).unwrap().favorites_rebound, 1);
    assert!(st.is_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "novo").unwrap());
}

#[test]
fn favorito_xtream_nao_troca_id_do_provedor_por_nome_igual() {
    let mut cat = big_catalog("s1", 1, "Canal");
    cat.channels[0].tvg_id = Some("x".into());
    let mut st = store_with("s1", &cat);
    st.add_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c0").unwrap();
    let mut next = cat.clone();
    next.channels[0].id = "novo".into();
    assert_eq!(st.refresh_source("s1", &next).unwrap().favorites_rebound, 0);
    assert!(st.is_favorite(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live, "c0").unwrap());
}

#[test]
fn t_favoritos_por_perfil() {
    let mut st = store_with("s1", &big_catalog("s1", 10, "Canal"));
    let ana = st.add_profile("Ana").unwrap();
    let beto = st.add_profile("Beto").unwrap();
    assert!(st.add_profile("Ana").is_err(), "nome único");
    assert!(st.add_profile("  ").is_err());

    st.add_favorite(ana, "s1", CategoryKind::Live, "c1")
        .unwrap();
    st.add_favorite(ana, "s1", CategoryKind::Live, "c2")
        .unwrap();
    st.add_favorite(beto, "s1", CategoryKind::Live, "c3")
        .unwrap();
    st.add_favorite(ana, "s1", CategoryKind::Live, "c1")
        .unwrap(); // idempotente

    let mut a = st.favorite_keys(ana, "s1", CategoryKind::Live).unwrap();
    a.sort();
    assert_eq!(a, ["c1", "c2"]);
    assert_eq!(
        st.favorite_keys(beto, "s1", CategoryKind::Live).unwrap(),
        ["c3"]
    );
    assert!(st
        .favorite_keys(DEFAULT_PROFILE_ID, "s1", CategoryKind::Live)
        .unwrap()
        .is_empty());
    assert!(!st
        .is_favorite(beto, "s1", CategoryKind::Live, "c1")
        .unwrap());

    assert!(st
        .remove_favorite(ana, "s1", CategoryKind::Live, "c1")
        .unwrap());
    assert!(!st
        .remove_favorite(ana, "s1", CategoryKind::Live, "c1")
        .unwrap());
    assert_eq!(
        st.favorite_keys(beto, "s1", CategoryKind::Live)
            .unwrap()
            .len(),
        1
    );

    // Remover o perfil leva junto os favoritos dele, mas não os dos outros.
    st.remove_profile(ana).unwrap();
    assert!(st
        .favorite_keys(ana, "s1", CategoryKind::Live)
        .unwrap()
        .is_empty());
    assert_eq!(
        st.favorite_keys(beto, "s1", CategoryKind::Live)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(st.profiles().unwrap().len(), 2);
}

#[test]
fn renomeia_perfil_sem_alterar_favoritos() {
    let mut st = store_with("s1", &big_catalog("s1", 1, "Canal"));
    let id = st.add_profile("Ana").unwrap();
    st.add_favorite(id, "s1", CategoryKind::Live, "c0").unwrap();
    st.rename_profile(id, "  Bia  ").unwrap();
    assert_eq!(st.profiles().unwrap().into_iter().find(|p| p.id == id).unwrap().name, "Bia");
    assert!(st.is_favorite(id, "s1", CategoryKind::Live, "c0").unwrap());
    assert!(st.rename_profile(id, " ").is_err());
    assert!(st.rename_profile(999, "Ninguém").is_err());
}

#[test]
fn politica_infantil_nativa_persiste_por_perfil_e_exige_pin() {
    let mut st = store_with("s1", &big_catalog("s1", 1, "Canal"));
    let ana = st.add_profile("Ana").unwrap();
    st.set_pin("1234").unwrap();
    let policy = ChildPolicy { child: true, allowed: vec![CategoryGrant {
        source_id: "s1".into(), kind: CategoryKind::Live, category_id: "k0".into(),
    }] };
    assert!(st.set_child_policy(ana, &policy, "0000").is_err());
    st.set_child_policy(ana, &policy, "1234").unwrap();
    assert_eq!(st.child_policy(ana).unwrap(), policy);
    let page = st.channels_page_after_for_profile(ana, "s1", None, None, 10).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(st.count_items_for_profile(Some(ana), CategoryKind::Live, "s1", None, Default::default()).unwrap(), 1);
    assert_eq!(st.count_items_for_profile(Some(ana), CategoryKind::Vod, "s1", None, Default::default()).unwrap(), 0);
    assert!(!st.child_policy(DEFAULT_PROFILE_ID).unwrap().child);
    st.change_pin("1234", "12345").unwrap();
    st.clear_pin("12345").unwrap();
    st.set_child_policy(ana, &policy, "").unwrap();
    assert_eq!(st.child_policy(ana).unwrap(), policy);
    st.remove_profile(ana).unwrap();
    assert!(st.child_policy(ana).is_err());
}

#[test]
fn politica_infantil_sobrevive_reabertura_e_dados_invalidos_nao_liberam() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.db");
    let id;
    let policy = ChildPolicy { child: true, allowed: vec![] };
    {
        let mut st = Store::open(&path).unwrap();
        id = st.add_profile("Criança").unwrap();
        st.set_pin("1234").unwrap();
        st.set_child_policy(id, &policy, "1234").unwrap();
    }
    let mut st = Store::open(&path).unwrap();
    assert_eq!(st.child_policy(id).unwrap(), policy);
    st.set_setting(&format!("profile.child.{id}"), "inválido").unwrap();
    assert!(st.child_policy(id).is_err());
    assert!(st.clear_pin("1234").is_err());
    st.set_child_policy(id, &policy, "1234").unwrap();
    assert_eq!(st.child_policy(id).unwrap(), policy);
}

#[test]
fn nao_remove_o_ultimo_perfil() {
    let mut st = Store::open_in_memory().unwrap();
    assert!(st.remove_profile(DEFAULT_PROFILE_ID).is_err());
}

#[test]
fn progresso_por_perfil() {
    let mut st = store_with("s1", &big_catalog("s1", 2, "x"));
    let ana = st.add_profile("Ana").unwrap();
    assert!(st
        .get_progress(ana, "s1", CategoryKind::Vod, "f1")
        .unwrap()
        .is_none());
    st.set_progress(ana, "s1", CategoryKind::Vod, "f1", 120, Some(7200))
        .unwrap();
    st.set_progress(ana, "s1", CategoryKind::Vod, "f1", 300, Some(7200))
        .unwrap();
    let p = st
        .get_progress(ana, "s1", CategoryKind::Vod, "f1")
        .unwrap()
        .unwrap();
    assert_eq!((p.position_secs, p.duration_secs), (300, Some(7200)));
    assert!(st
        .get_progress(DEFAULT_PROFILE_ID, "s1", CategoryKind::Vod, "f1")
        .unwrap()
        .is_none());
    st.clear_progress(ana, "s1", CategoryKind::Vod, "f1")
        .unwrap();
    assert!(st
        .get_progress(ana, "s1", CategoryKind::Vod, "f1")
        .unwrap()
        .is_none());
}

#[test]
fn configuracoes() {
    let mut st = Store::open_in_memory().unwrap();
    assert_eq!(st.get_setting("tema").unwrap(), None);
    st.set_setting("tema", "escuro").unwrap();
    st.set_setting("tema", "claro").unwrap();
    assert_eq!(st.get_setting("tema").unwrap().as_deref(), Some("claro"));
}

#[test]
fn vod_series_e_episodios() {
    let cat = Catalog {
        categories: vec![
            Category {
                kind: CategoryKind::Vod,
                ..category("v1", "Ação", 0)
            },
            Category {
                kind: CategoryKind::Series,
                ..category("v1", "Drama", 0)
            },
        ],
        vod: vec![Vod {
            id: "s1:10".into(),
            source_id: "s1".into(),
            title: "Filme".into(),
            cover: Some("http://exemplo.invalid/c.jpg".into()),
            plot: None,
            year: Some(1999),
            rating: Some(7.5),
            duration_secs: Some(5400),
            container: Some("mkv".into()),
            category_id: Some("v1".into()),
            url: "http://exemplo.invalid/m/10.mkv".into(),
        }],
        series: vec![Series {
            id: "7".into(),
            source_id: "s1".into(),
            title: "Série".into(),
            cover: None,
            plot: None,
            rating: None,
            category_id: Some("v1".into()),
        }],
        episodes: vec![
            Episode {
                id: "e2".into(),
                series_id: "7".into(),
                season: 1,
                number: 2,
                title: "Dois".into(),
                duration_secs: None,
                container: None,
                url: "http://exemplo.invalid/e2".into(),
            },
            Episode {
                id: "e1".into(),
                series_id: "7".into(),
                season: 1,
                number: 1,
                title: "Um".into(),
                duration_secs: Some(1500),
                container: Some("mp4".into()),
                url: "http://exemplo.invalid/e1".into(),
            },
        ],
        ..Catalog::default()
    };
    let st = store_with("s1", &cat);
    let v = st.vod_page("s1", Some("v1"), 0, 10).unwrap();
    assert_eq!(v, cat.vod);
    assert_eq!(st.vod_count("s1", None).unwrap(), 1);
    // Categorias VOD e séries com o mesmo id não se confundem.
    assert_eq!(
        st.categories("s1", CategoryKind::Vod, false).unwrap()[0].name,
        "Ação"
    );
    assert_eq!(
        st.categories("s1", CategoryKind::Series, false).unwrap()[0].name,
        "Drama"
    );
    assert_eq!(st.series_page("s1", None, 0, 10).unwrap(), cat.series);
    let eps = st.episodes("s1", "7").unwrap();
    assert_eq!(
        eps.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["e1", "e2"]
    );
    assert_eq!(eps[0].duration_secs, Some(1500));
}

#[test]
fn catalogo_a_partir_de_grupos_m3u() {
    let mut a = channel("s1", "a", "A", None);
    a.group = Some("Esportes".into());
    let mut b = channel("s1", "b", "B", None);
    b.group = Some("Notícias".into());
    let mut c = channel("s1", "c", "C", None);
    c.group = Some("Esportes".into());
    let d = channel("s1", "d", "D", None);
    let cat = Catalog::from_m3u_channels(vec![a, b, c, d]);
    assert_eq!(cat.categories.len(), 2);
    let st = store_with("s1", &cat);
    let cats = st.categories("s1", CategoryKind::Live, false).unwrap();
    assert_eq!(cats[0].name, "Esportes");
    assert_eq!(st.channel_count("s1", Some("Esportes")).unwrap(), 2);
    assert_eq!(st.channel_count("s1", None).unwrap(), 4);
}

#[test]
fn add_source_atualiza_metadados_sem_perder_catalogo() {
    let mut st = store_with("s1", &big_catalog("s1", 5, "x"));
    let mut s = source("s1");
    s.name = "Renomeada".into();
    st.add_source(&s).unwrap();
    assert_eq!(st.source("s1").unwrap().unwrap().name, "Renomeada");
    assert_eq!(st.channel_count("s1", None).unwrap(), 5);
    assert!(st.remove_source("s1").unwrap());
    assert!(st.source("s1").unwrap().is_none());
    assert!(st.channels_page("s1", None, 0, 10).unwrap().is_empty());
}

#[test]
fn pin_de_perfil_e_independente_e_parental_recupera() {
    let mut st = store_with("s1", &big_catalog("s1", 1, "Canal"));
    let id = st.add_profile("Ana").unwrap();
    assert!(!st.has_profile_pin(id).unwrap());
    st.set_pin("123456").unwrap();
    assert!(st.set_profile_pin(id, 1, "0000", "1234", true).is_err());
    st.set_profile_pin(id, 1, "123456", "1234", true).unwrap();
    assert!(st.profile_pin_on_open(id).unwrap());
    assert!(!st.verify_profile_pin_at(id, "0000", 100).unwrap());
    assert!(st.verify_profile_pin_at(id, "1234", 100).unwrap());
    for _ in 0..5 { assert!(!st.verify_profile_pin_at(id, "0000", 100).unwrap()); }
    assert!(!st.verify_profile_pin_at(id, "1234", 129).unwrap());
    assert!(st.verify_profile_pin_at(id, "1234", 130).unwrap());
    st.set_profile_pin(id, id, "1234", "5678", false).unwrap();
    assert!(!st.profile_pin_on_open(id).unwrap());
    assert!(st.verify_profile_pin(id, "5678").unwrap());
    st.set_profile_pin(id, id, "5678", "", true).unwrap();
    st.set_profile_pin(id, 1, "123456", "5678", true).unwrap();
    st.set_profile_pin(id, 1, "123456", "", true).unwrap();
    assert!(!st.has_profile_pin(id).unwrap());
}

#[test]
fn parental_antes_e_recuperacao_exige_todos_os_perfis_legados() {
    let mut st = Store::open_in_memory().unwrap();
    let other = st.add_profile("Ana").unwrap();
    assert!(st.set_profile_pin(1, 1, "", "1111", true).is_err());
    st.set_pin("123456").unwrap();
    st.set_profile_pin(1, 1, "123456", "1111", true).unwrap();
    st.set_profile_pin(other, 1, "123456", "2222", true).unwrap();
    st.clear_pin("123456").unwrap();
    assert!(st.set_pin("9999").is_err());
    assert!(st.set_pin_with_profiles("9999", &[(1, "1111".into())]).is_err());
    assert!(st.set_pin_with_profiles("9999", &[(1, "1111".into()), (other, "0000".into())]).is_err());
    st.set_pin_with_profiles("9999", &[(1, "1111".into()), (other, "2222".into())]).unwrap();
    for _ in 0..5 { assert!(!st.verify_parental_for_profile(other, "0000").unwrap()); }
    assert!(st.verify_pin("9999").unwrap(), "tentativas do perfil não bloqueiam o parental");
    st.set_profile_pin(other, other, "2222", "", true).unwrap();
    assert!(!st.has_profile_pin(other).unwrap());
}

#[test]
fn obrig_rodada4_banco_v15_antiga_migra_para_v16_e_funciona() {
    use iptv_ratings::{item_key, Kind as RKind, RatingRecord};
    use iptv_store::{MultiSourceScope, PageOpts, WebDupInsert};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v15_rodada3.db");
    {
        let mut c = Connection::open(&path).unwrap();
        assert_eq!(migrations::migrate_to(&mut c, 15).unwrap(), 15);
        // Confirma que a V15 restaurada tem a tabela antiga (com rkey e sem self_r10)
        c.execute(
            "INSERT INTO web_dups (scope, kind, source_id, position, same_cat, category_id, rkey)
             VALUES ('old_v15', 'vod', 'x', 0, 0, NULL, 'obsoleto')",
            [],
        )
        .unwrap();
    }

    let mut st = Store::open(&path).unwrap();
    assert_eq!(st.schema_version().unwrap(), LATEST_VERSION);
    const { assert!(LATEST_VERSION >= 16); }
    assert!(st.distinct_web_dups_scopes().unwrap().is_empty(), "web_dups da V15 antiga é recriada limpa na V16");

    st.add_source(&source("sa")).unwrap();
    let mut cat = Catalog::default();
    cat.vod.push(Vod {
        id: "va".into(),
        source_id: "sa".into(),
        title: "Alfa (2020)".into(),
        cover: None,
        plot: None,
        year: Some(2020),
        rating: None,
        duration_secs: None,
        container: None,
        category_id: None,
        url: "https://ex.invalid/a.mp4".into(),
    });
    cat.vod.push(Vod {
        id: "vb".into(),
        source_id: "sa".into(),
        title: "Beta (2020)".into(),
        cover: None,
        plot: None,
        year: Some(2020),
        rating: None,
        duration_secs: None,
        container: None,
        category_id: None,
        url: "https://ex.invalid/b.mp4".into(),
    });
    st.refresh_source("sa", &cat).unwrap();
    let k_a = item_key("Alfa (2020)", Some(2020)).unwrap();
    let k_b = item_key("Beta (2020)", Some(2020)).unwrap();
    st.merge_imdb_matches(
        &[
            RatingRecord { k: "m".into(), key: k_a.clone(), imdb_id: "tt10".into(), rating10: 60, votes: 100, confidence: 100, matched_at: 1000 },
            RatingRecord { k: "m".into(), key: k_b.clone(), imdb_id: "tt11".into(), rating10: 85, votes: 200, confidence: 100, matched_at: 1000 },
        ],
        &[(RKind::Movie, k_a), (RKind::Movie, k_b)],
        1000,
    )
    .unwrap();

    st.insert_web_dups_batch(
        "s_v16",
        &[WebDupInsert {
            kind: CategoryKind::Vod,
            source_id: "sa",
            position: 0,
            same_cat: false,
            category_id: None,
            self_r10: 60,
            prev_max_r10: 85,
            cat_prev_max_r10: -1,
        }],
    )
    .unwrap();
    assert_eq!(
        st.count_web_dups_min_rating("s_v16", CategoryKind::Vod, "sa", None, false, 50).unwrap(),
        1
    );
    let scope = MultiSourceScope {
        dup_scope: Some("s_v16"),
        ..Default::default()
    };
    let (rows, _) = st
        .vod_page_multi(DEFAULT_PROFILE_ID, "sa", None, None, 0, 10, PageOpts { by_rating: true, min_rating10: 0 }, false, &scope)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "vb");
    assert_eq!(
        st.count_items_multi(Some(DEFAULT_PROFILE_ID), CategoryKind::Vod, "sa", None, PageOpts { by_rating: true, min_rating10: 70 }, false, &scope).unwrap(),
        1
    );
}

#[test]
fn remove_source_limpa_tkey_rev_e_update_vod_details_so_sobe_quando_ha_colisao() {
    let mut st = Store::open_in_memory().unwrap();
    st.add_source(&source("sa")).unwrap();
    st.add_source(&source("sb")).unwrap();

    let mk = |src: &str, id: &str, title: &str, year: Option<i32>| Vod {
        id: id.into(),
        source_id: src.into(),
        title: title.into(),
        cover: None,
        plot: None,
        year,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: None,
        url: format!("https://{src}.invalid/{id}.mp4"),
    };
    let mut ca = Catalog::default();
    ca.vod.push(mk("sa", "va_solo", "Filme Unico Sem Ano", None));
    ca.vod.push(mk("sa", "va_shared", "Filme Compartilhado", None));
    st.refresh_source("sa", &ca).unwrap();

    let mut cb = Catalog::default();
    cb.vod.push(mk("sb", "vb_shared", "Filme Compartilhado", Some(2020)));
    st.refresh_source("sb", &cb).unwrap();

    // Ganho de ano em filme sem colisão NÃO aumenta tkey_rev:{source_id}
    st.update_vod_details("sa", "va_solo", (None, Some("sinopse"), Some(2021), None))
        .unwrap();
    assert_eq!(st.tkey_revision("sa"), 0);

    // Ganho de ano que passa a colidir com outra linha AUMENTA tkey_rev:{source_id}
    st.update_vod_details("sa", "va_shared", (None, Some("sinopse"), Some(2020), None))
        .unwrap();
    assert_eq!(st.tkey_revision("sa"), 1);

    // Mudança que sai de uma colisão (tkey velho ainda existe em sb) TAMBÉM aumenta tkey_rev
    st.update_vod_details("sa", "va_shared", (None, None, Some(2025), None))
        .unwrap();
    assert_eq!(st.tkey_revision("sa"), 2);

    // Remover a fonte apaga tkey_rev:{id} de settings
    assert_eq!(st.get_setting("tkey_rev:sa").unwrap().as_deref(), Some("2"));
    assert!(st.remove_source("sa").unwrap());
    assert_eq!(st.get_setting("tkey_rev:sa").unwrap(), None);
    assert_eq!(st.tkey_revision("sa"), 0);
}

#[test]
fn visit_dup_candidates_aborta_cedo_quando_callback_retorna_false() {
    let mut st = Store::open_in_memory().unwrap();
    st.add_source(&source("sa")).unwrap();
    let mut ca = Catalog::default();
    let mut target_tkey = 0i64;
    for i in 0..20 {
        let tk = iptv_core::versions::stable_tkey(CategoryKind::Vod, "Repetido", Some(2020));
        target_tkey = tk;
        ca.vod.push(Vod {
            id: format!("v{i}"),
            source_id: "sa".into(),
            title: "Repetido".into(),
            cover: None,
            plot: None,
            year: Some(2020),
            rating: None,
            duration_secs: None,
            container: None,
            category_id: None,
            url: format!("https://sa.invalid/{i}.mp4"),
        });
    }
    st.refresh_source("sa", &ca).unwrap();
    let gen = st.generation("sa").unwrap();
    let mut visited = 0usize;
    st.visit_dup_candidates("sa", gen, CategoryKind::Vod, &[target_tkey], |_, _, _, _, _, _| {
        visited += 1;
        visited < 3
    })
    .unwrap();
    assert_eq!(visited, 3);
}

#[test]
fn migracao_19_leva_series_marcadas_para_o_historico_de_recomendacoes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v18.db");
    {
        let mut c = Connection::open(&path).unwrap();
        assert_eq!(migrations::migrate_to(&mut c, 18).unwrap(), 18);
        c.execute(
            "INSERT INTO recommendation_watched_series (profile_id, source_id, item_key, updated_at) VALUES (?1, 's', 'ser1', 777)",
            [DEFAULT_PROFILE_ID],
        )
        .unwrap();
    }
    let mut st = Store::open(&path).unwrap();
    assert_eq!(st.schema_version().unwrap(), LATEST_VERSION);
    assert_eq!(st.recommendation_watched_at(DEFAULT_PROFILE_ID, "s", "series", "ser1").unwrap(), Some(777));
    // Desmarcar remove; filme e episódio usam a mesma tabela.
    st.set_recommendation_watched(DEFAULT_PROFILE_ID, "s", "vod", "m1", true, 10).unwrap();
    assert_eq!(st.recommendation_watched_at(DEFAULT_PROFILE_ID, "s", "vod", "m1").unwrap(), Some(10));
    st.set_recommendation_watched(DEFAULT_PROFILE_ID, "s", "vod", "m1", false, 11).unwrap();
    assert_eq!(st.recommendation_watched_at(DEFAULT_PROFILE_ID, "s", "vod", "m1").unwrap(), None);
    // Depois de limpar o histórico, a data nunca fica antes da limpeza.
    st.clear_preferences_at(DEFAULT_PROFILE_ID, 500).unwrap();
    assert_eq!(st.recommendation_watched_at(DEFAULT_PROFILE_ID, "s", "series", "ser1").unwrap(), None);
    st.set_recommendation_watched(DEFAULT_PROFILE_ID, "s", "vod", "m2", true, 100).unwrap();
    assert_eq!(st.recommendation_watched_at(DEFAULT_PROFILE_ID, "s", "vod", "m2").unwrap(), Some(501));
}

#[test]
fn comparacao_sem_nenhum_vinculo_nao_e_refeita() {
    let initial = Catalog { channels: vec![channel("s", "a", "Sem guia", None)], ..Catalog::default() };
    let mut st = store_with("s", &initial);
    let guide = st.add_manual_epg_source("guia", "https://example.invalid/guide").unwrap();
    let xml_channels = vec![XmltvChannel { id: "g".into(), display_names: vec!["Aurora".into()], icon: None }];
    let programmes = vec![Programme { channel_id: "g".into(), start: 100, stop: 200, title: "Jornal".into(), desc: None, category: None }];
    st.replace_epg_source_data(&guide.id, xml_channels, programmes, 100).unwrap();
    assert!(st.cached_epg_bindings("s").unwrap().is_empty());
    assert!(!st.epg_match_pending("s").unwrap());
    // uma lista que chega depois do guia ainda precisa ser comparada
    st.add_source(&source("t")).unwrap();
    st.refresh_source("t", &Catalog { channels: vec![channel("t", "a", "Aurora", None)], ..Catalog::default() }).unwrap();
    assert!(st.epg_match_pending("t").unwrap());
    assert_eq!(st.resolve_epg_bindings("t", 100).unwrap().len(), 1);
    st.update_epg_bindings("t", 100).unwrap();
    assert!(!st.epg_match_pending("t").unwrap());
    assert_eq!(st.epg_binding_count("t").unwrap(), 1);
}
