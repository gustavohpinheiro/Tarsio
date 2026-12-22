// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Áudio por perfil no `Engine` wasm: ida e volta, perfil, remoção, exportação e migração.

use iptv_wasm::engine::Engine;
use serde_json::{json, Value};

const NIGHT: &str = r#"{"normalization":"night","equalizer":"voice","gainDb":4}"#;
const LIGHT: &str = r#"{"normalization":"light","equalizer":"flat","gainDb":0}"#;

fn off() -> Value { json!({"normalization": "off", "equalizer": "flat", "gainDb": 0}) }

fn night() -> Value { serde_json::from_str(NIGHT).unwrap() }

#[test]
fn sem_registro_e_padrao_e_ida_e_volta_por_perfil() {
    let mut e = Engine::new();
    e.profiles();
    e.add_profile("ana", "Ana").unwrap();
    assert_eq!(e.audio_prefs("default").unwrap(), off());
    e.set_audio_prefs("ana", NIGHT).unwrap();
    assert_eq!(e.audio_prefs("ana").unwrap(), night());
    // não vaza para outro perfil
    assert_eq!(e.audio_prefs("default").unwrap(), off());
    assert!(e.audio_prefs("fantasma").is_err());
    assert!(e.set_audio_prefs("fantasma", NIGHT).is_err());
    // valores fora do conhecido voltam ao padrão / ganho limitado
    e.set_audio_prefs("ana", r#"{"normalization":"turbo","equalizer":"cinema","gainDb":99}"#).unwrap();
    assert_eq!(e.audio_prefs("ana").unwrap(), json!({"normalization": "off", "equalizer": "cinema", "gainDb": 12}));
    assert!(e.set_audio_prefs("ana", "{isto não é json").is_err());
    // o valor neutro apaga o registro (não fica no JSON do usuário)
    e.set_audio_prefs("ana", &off().to_string()).unwrap();
    assert!(!e.user_json().contains("normalization"));
}

#[test]
fn persiste_no_json_do_usuario_e_acompanha_a_troca_de_perfil() {
    let mut e = Engine::new();
    e.profiles();
    e.add_profile("ana", "Ana").unwrap();
    e.set_audio_prefs("default", LIGHT).unwrap();
    e.set_audio_prefs("ana", NIGHT).unwrap();
    let saved = e.user_json();
    let mut restored = Engine::new();
    restored.load_user_json(&saved).unwrap();
    assert_eq!(restored.audio_prefs("ana").unwrap(), night());
    assert_eq!(restored.audio_prefs("default").unwrap()["normalization"], "light");
    // trocar de perfil não altera nem mistura as escolhas
    restored.select_profile("ana").unwrap();
    assert_eq!(restored.audio_prefs("ana").unwrap(), night());
    assert_eq!(restored.audio_prefs("default").unwrap()["normalization"], "light");
}

#[test]
fn dado_antigo_sem_audio_carrega_com_padrao() {
    let mut e = Engine::new();
    e.load_user_json(r#"{"profiles":[{"id":"default","name":"Padrão"}]}"#).unwrap();
    assert_eq!(e.audio_prefs("default").unwrap(), off());
}

#[test]
fn remover_o_perfil_apaga_o_audio_dele() {
    let mut e = Engine::new();
    e.profiles();
    e.add_profile("ana", "Ana").unwrap();
    e.set_audio_prefs("ana", NIGHT).unwrap();
    e.remove_profile("ana").unwrap();
    assert!(e.audio_prefs("ana").is_err());
    assert!(!e.user_json().contains("normalization"));
    // recriar o perfil com o mesmo id não herda a escolha antiga
    e.add_profile("ana", "Ana").unwrap();
    assert_eq!(e.audio_prefs("ana").unwrap(), off());
}

#[test]
fn exportar_e_importar_leva_apenas_perfis_nao_neutros_pelo_nome() {
    let mut e = Engine::new();
    e.profiles();
    e.add_profile("ana", "Ana").unwrap();
    e.add_profile("neutro", "Criança").unwrap();
    e.set_audio_prefs("default", LIGHT).unwrap();
    e.set_audio_prefs("ana", NIGHT).unwrap();
    let exported = e.export_config();
    let doc: Value = serde_json::from_str(&exported).unwrap();
    let list = doc["audio_profiles"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|p| p["profile"] == "Ana" && p["audio"]["gainDb"] == 4));
    assert!(!list.iter().any(|p| p["profile"] == "Criança"), "perfil neutro não deve ser exportado");
    // a exportação não leva ids de perfil nem segredos
    assert!(list.iter().all(|p| p.get("id").is_none() && p.as_object().is_some_and(|o| o.len() == 2)));

    // aparelho novo: só o perfil padrão e outro perfil com o mesmo nome (caixa diferente)
    let mut novo = Engine::new();
    novo.profiles();
    novo.add_profile("x9", "ANA").unwrap();
    novo.add_profile("outro", "Beto").unwrap();
    novo.set_audio_prefs("outro", LIGHT).unwrap();
    novo.dispatch(&json!({"type": "import_config", "json": exported}).to_string()).unwrap();
    assert_eq!(novo.audio_prefs("x9").unwrap(), night());
    assert_eq!(novo.audio_prefs("default").unwrap()["normalization"], "light");
    // perfil que não está no arquivo não muda
    assert_eq!(novo.audio_prefs("outro").unwrap()["normalization"], "light");
}

#[test]
fn arquivo_antigo_sem_audio_importa_sem_mexer_no_audio() {
    let mut e = Engine::new();
    e.profiles();
    e.set_audio_prefs("default", NIGHT).unwrap();
    let cfg = json!({"version": 1, "sources": [], "preferences": {}});
    e.dispatch(&json!({"type": "import_config", "json": cfg.to_string()}).to_string()).unwrap();
    assert_eq!(e.audio_prefs("default").unwrap(), night());
}

#[test]
fn perfil_infantil_exige_pin_e_perfil_protegido_so_o_ativo_edita() {
    let mut e = Engine::new();
    e.profiles();
    e.set_pin("1234", "sal").unwrap();
    e.add_profile("kid", "Criança").unwrap();
    e.configure_child("kid", true, "1234").unwrap();
    e.select_profile("kid").unwrap();
    // criança sem desbloquear: não edita nem importa
    assert!(e.set_audio_prefs("kid", NIGHT).is_err());
    assert_eq!(e.audio_prefs("kid").unwrap(), off());
    let doc = json!({"version": 1, "sources": [], "preferences": {}, "audio_profiles": [{"profile": "Criança", "audio": night()}]});
    assert!(e.dispatch(&json!({"type": "import_config", "json": doc.to_string()}).to_string()).is_err());
    assert_eq!(e.audio_prefs("kid").unwrap(), off());
    // leitura continua liberada (a criança ouve o que o responsável configurou)
    assert!(e.unlock("1234"));
    e.set_audio_prefs("kid", NIGHT).unwrap();
    e.lock_now();
    assert_eq!(e.audio_prefs("kid").unwrap(), night());
    assert!(e.set_audio_prefs("kid", LIGHT).is_err());
    assert_eq!(e.audio_prefs("kid").unwrap(), night());

    // perfil com PIN próprio: outro perfil não o edita; ele mesmo (ativo) sim
    e.select_profile_with_pin("default", "1234").unwrap();
    e.set_profile_pin("kid", "1234", "4321", true).unwrap();
    assert!(e.set_audio_prefs("kid", LIGHT).is_err());
    assert_eq!(e.audio_prefs("kid").unwrap(), night());
    let doc = json!({"version": 1, "sources": [], "preferences": {}, "audio_profiles": [{"profile": "Criança", "audio": json!({"normalization": "light"})}]});
    e.dispatch(&json!({"type": "import_config", "json": doc.to_string()}).to_string()).unwrap();
    assert_eq!(e.audio_prefs("kid").unwrap(), night(), "a importação respeita o PIN do perfil protegido");
}

#[test]
fn modo_anonimo_segue_salvando_a_preferencia() {
    let mut e = Engine::new();
    e.profiles();
    e.set_anonymous(true);
    e.set_audio_prefs("default", NIGHT).unwrap();
    assert_eq!(e.audio_prefs("default").unwrap(), night());
    assert!(e.user_json().contains("night"));
}

#[test]
fn migracao_do_mapa_antigo_preenche_so_o_que_falta() {
    let mut e = Engine::new();
    e.profiles();
    e.add_profile("ana", "Ana").unwrap();
    e.add_profile("beto", "Beto").unwrap();
    e.set_audio_prefs("beto", LIGHT).unwrap();
    let legacy = json!({
        "default": {"normalization": "light", "equalizer": "bass", "gainDb": 2},
        "ana": night(),
        "beto": night(),                                  // já tem escolha no núcleo: fica
        "removido": night(),                              // perfil que não existe mais
        "ruim": "lixo",
    });
    assert!(!e.audio_migrated());
    assert_eq!(e.migrate_audio_prefs(&legacy.to_string()).unwrap(), 2);
    assert!(e.audio_migrated());
    assert_eq!(e.audio_prefs("ana").unwrap(), night());
    assert_eq!(e.audio_prefs("default").unwrap()["equalizer"], "bass");
    assert_eq!(e.audio_prefs("beto").unwrap()["normalization"], "light");
    // mesmo voltando Ana ao neutro, a marca impede ressuscitar o valor antigo
    e.set_audio_prefs("ana", &off().to_string()).unwrap();
    assert_eq!(e.migrate_audio_prefs(&legacy.to_string()).unwrap(), 0);
    assert_eq!(e.audio_prefs("ana").unwrap(), off());
    assert!(e.migrate_audio_prefs("não é json").is_err());
    assert_eq!(e.migrate_audio_prefs("[]").unwrap(), 0);
}

#[test]
fn migracao_nao_depende_do_pin_nem_do_perfil_infantil() {
    let mut e = Engine::new();
    e.profiles();
    e.set_pin("1234", "sal").unwrap();
    e.add_profile("kid", "Criança").unwrap();
    e.configure_child("kid", true, "1234").unwrap();
    e.select_profile("kid").unwrap();
    assert_eq!(e.migrate_audio_prefs(&json!({"kid": night()}).to_string()).unwrap(), 1);
    assert_eq!(e.audio_prefs("kid").unwrap(), night());
}
