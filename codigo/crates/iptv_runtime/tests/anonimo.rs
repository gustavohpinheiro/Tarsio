// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! O modo anônimo chega até o escritor do SQLite: detalhes abertos nele não viram gosto guardado.
use std::sync::Arc;

use iptv_core::metadata::{MediaMetadata, MetadataKind};
use iptv_core::secrets::MemorySecretStore;
use iptv_net::NetConfig;
use iptv_runtime::Runtime;

#[test]
fn set_anonymous_desliga_e_religa_a_gravacao_do_gosto() {
    let dir = tempfile::tempdir().unwrap();
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    let mut meta = MediaMetadata::empty(MetadataKind::Vod, 10);
    meta.genre_ids = vec![28];
    let save = |id: &str| {
        rt.write(|st| st.save_media_metadata(MetadataKind::Vod, "s", id, &meta, Some(10)).unwrap());
    };
    let has = |id: &str| rt.read(|st| st.item_taste(MetadataKind::Vod, "s", id).unwrap().is_some());
    rt.set_anonymous(true);
    save("anonimo");
    assert!(!has("anonimo"));
    // O cache de metadados em si continua funcionando.
    assert!(rt.read(|st| st.get_media_metadata(MetadataKind::Vod, "s", "anonimo", None).unwrap().is_some()));
    rt.set_anonymous(false);
    save("normal");
    assert!(has("normal"));
}

#[test]
fn pedido_explicito_de_gravar_nao_passa_por_cima_do_modo_anonimo() {
    let dir = tempfile::tempdir().unwrap();
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    let mut meta = MediaMetadata::empty(MetadataKind::Vod, 10);
    meta.genre_ids = vec![28];
    rt.set_anonymous(true);
    rt.write(|st| st.save_media_metadata_opts(MetadataKind::Vod, "s", "x", &meta, Some(10), true).unwrap());
    assert!(rt.read(|st| st.item_taste(MetadataKind::Vod, "s", "x").unwrap().is_none()));
}
