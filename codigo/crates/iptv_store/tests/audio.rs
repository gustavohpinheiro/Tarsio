// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Áudio por perfil no armazenamento: ida e volta, isolamento, remoção e migração.

use iptv_core::audio::{AudioPrefs, EqPreset, Normalization};
use iptv_store::Store;

fn night() -> AudioPrefs {
    AudioPrefs::new(Normalization::Night, EqPreset::Voice, 4)
}

#[test]
fn ida_e_volta_por_perfil_persistido() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audio.sqlite");
    let (ana, beto);
    {
        let mut store = Store::open(&path).unwrap();
        // sem registro = padrão desligado
        assert_eq!(store.audio_prefs(iptv_store::DEFAULT_PROFILE_ID).unwrap(), AudioPrefs::default());
        ana = store.add_profile("Ana").unwrap();
        beto = store.add_profile("Beto").unwrap();
        store.set_audio_prefs(ana, &night()).unwrap();
        store.set_audio_prefs(beto, &AudioPrefs::new(Normalization::Light, EqPreset::Flat, 0)).unwrap();
        // um perfil não vaza para o outro
        assert_eq!(store.audio_prefs(ana).unwrap(), night());
        assert_eq!(store.audio_prefs(beto).unwrap().normalization, Normalization::Light);
        assert_eq!(store.audio_prefs(iptv_store::DEFAULT_PROFILE_ID).unwrap(), AudioPrefs::default());
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.audio_prefs(ana).unwrap(), night());
    assert_eq!(store.audio_prefs(beto).unwrap().normalization, Normalization::Light);
}

#[test]
fn valor_neutro_apaga_o_registro_e_perfil_inexistente_falha() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("a.sqlite")).unwrap();
    let id = store.add_profile("Ana").unwrap();
    let key = format!("profile.audio.{id}");
    store.set_audio_prefs(id, &night()).unwrap();
    assert!(store.get_setting(&key).unwrap().is_some());
    store.set_audio_prefs(id, &AudioPrefs::default()).unwrap();
    assert!(store.get_setting(&key).unwrap().is_none());
    assert!(store.audio_prefs(9999).is_err());
    assert!(store.set_audio_prefs(9999, &night()).is_err());
    assert!(store.get_setting("profile.audio.9999").unwrap().is_none());
}

#[test]
fn dado_guardado_ilegivel_volta_ao_padrao() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("a.sqlite")).unwrap();
    let id = store.add_profile("Ana").unwrap();
    store.set_setting(&format!("profile.audio.{id}"), "{não é json").unwrap();
    assert_eq!(store.audio_prefs(id).unwrap(), AudioPrefs::default());
    store.set_setting(&format!("profile.audio.{id}"), r#"{"normalization":"turbo","gainDb":99}"#).unwrap();
    assert_eq!(store.audio_prefs(id).unwrap().gain_db, 12);
}

#[test]
fn remover_o_perfil_apaga_o_audio_dele() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("a.sqlite")).unwrap();
    let ana = store.add_profile("Ana").unwrap();
    let beto = store.add_profile("Beto").unwrap();
    store.set_audio_prefs(ana, &night()).unwrap();
    store.set_audio_prefs(beto, &night()).unwrap();
    store.remove_profile(ana).unwrap();
    assert!(store.get_setting(&format!("profile.audio.{ana}")).unwrap().is_none());
    assert_eq!(store.audio_prefs(beto).unwrap(), night());
}

#[test]
fn exportacao_lista_apenas_perfis_nao_neutros() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("a.sqlite")).unwrap();
    let ana = store.add_profile("Ana").unwrap();
    store.set_audio_prefs(ana, &night()).unwrap();
    let list = store.audio_prefs_by_profile().unwrap();
    assert_eq!(list, vec![("Ana".to_string(), night())]);
}

#[test]
fn migracao_so_preenche_perfil_existente_sem_registro_e_marca_conclusao() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("a.sqlite")).unwrap();
    assert!(!store.audio_migrated().unwrap());
    let ana = store.add_profile("Ana").unwrap();
    let beto = store.add_profile("Beto").unwrap();
    store.set_audio_prefs(beto, &AudioPrefs::new(Normalization::Light, EqPreset::Bass, 2)).unwrap();
    let legacy = vec![
        (ana.to_string(), night()),
        (beto.to_string(), night()), // Beto já tem escolha no núcleo: não sobrescreve
        ("999".to_string(), night()), // perfil que não existe mais
        ("default".to_string(), night()), // id que não é número
    ];
    assert_eq!(store.migrate_audio_prefs(&legacy).unwrap(), 1);
    assert!(store.audio_migrated().unwrap());
    assert_eq!(store.audio_prefs(ana).unwrap(), night());
    assert_eq!(store.audio_prefs(beto).unwrap().equalizer, EqPreset::Bass);
    // mesmo voltando Ana ao neutro, a marca impede ressuscitar o valor antigo se o localStorage falhou ao apagar
    store.set_audio_prefs(ana, &AudioPrefs::default()).unwrap();
    assert_eq!(store.migrate_audio_prefs(&legacy).unwrap(), 0);
    assert_eq!(store.audio_prefs(ana).unwrap(), AudioPrefs::default());
}
