// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_core::model::CategoryKind;
use iptv_store::Store;

#[test]
fn votos_persistem_e_sao_isolados_por_perfil() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs.sqlite");
    {
        let mut st = Store::open(&path).unwrap();
        let other = st.add_profile("Outro").unwrap();
        st.set_preference(1, "s", CategoryKind::Vod, "a", 1)
            .unwrap();
        st.set_preference(other, "s", CategoryKind::Vod, "a", -1)
            .unwrap();
        assert!(st
            .set_preference(1, "s", CategoryKind::Live, "a", 1)
            .is_err());
        assert!(st
            .set_preference(1, "s", CategoryKind::Vod, "a", 2)
            .is_err());
    }
    let mut st = Store::open(&path).unwrap();
    assert_eq!(st.preference(1, "s", CategoryKind::Vod, "a").unwrap(), 1);
    let other = st.profiles().unwrap()[1].id;
    assert_eq!(
        st.preference(other, "s", CategoryKind::Vod, "a").unwrap(),
        -1
    );
    st.clear_preferences(1).unwrap();
    assert_eq!(st.preference(1, "s", CategoryKind::Vod, "a").unwrap(), 0);
    assert_eq!(
        st.preference(other, "s", CategoryKind::Vod, "a").unwrap(),
        -1
    );
}

#[test]
fn migra_v7_para_v8_preservando_dados() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("antigo.sqlite");
    {
        let mut c = rusqlite::Connection::open(&path).unwrap();
        iptv_store::migrations::migrate_to(&mut c, 7).unwrap();
        c.execute(
            "INSERT INTO settings (key, value) VALUES ('teste', 'preservado')",
            [],
        )
        .unwrap();
    }
    let mut st = Store::open(&path).unwrap();
    assert_eq!(
        st.schema_version().unwrap(),
        iptv_store::migrations::LATEST_VERSION
    );
    assert_eq!(
        st.get_setting("teste").unwrap().as_deref(),
        Some("preservado")
    );
    st.set_preference(1, "s", CategoryKind::Vod, "x", 1)
        .unwrap();
    assert_eq!(st.preference(1, "s", CategoryKind::Vod, "x").unwrap(), 1);
}
