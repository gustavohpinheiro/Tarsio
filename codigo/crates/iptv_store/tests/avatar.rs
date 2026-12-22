// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_core::avatar::Avatar;
use iptv_store::Store;

#[test]
fn perfis_antigos_e_avatares_persistidos() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("avatar.sqlite");
    let id;
    {
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.profiles().unwrap()[0].avatar, Some(Avatar::default_profile()));
        id = store.add_profile("Ana").unwrap();
        let other = store.add_profile("Beto").unwrap();
        let profiles = store.profiles().unwrap();
        assert_ne!(profiles[1].avatar, profiles[2].avatar);
        let avatar = Avatar { gallery: 4, tmdb_path: Some("/foto.jpg".into()) };
        store.set_profile_avatar(id, &avatar).unwrap();
        assert!(store.set_profile_avatar(other, &Avatar { gallery: 24, tmdb_path: None }).is_err());
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.profiles().unwrap()[1].avatar, Some(Avatar { gallery: 4, tmdb_path: Some("/foto.jpg".into()) }));
    store.remove_profile(id).unwrap();
    assert!(store.get_setting(&format!("profile.avatar.{id}")).unwrap().is_none());
}
