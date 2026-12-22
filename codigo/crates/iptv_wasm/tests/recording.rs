// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_wasm::engine::Engine;
use serde_json::json;

#[test]
fn gravacao_por_perfil_aviso_infantil_conexoes_e_pin_no_wasm() {
    let mut e = Engine::new();
    e.profiles();
    assert_eq!(e.recording_prefs("default").unwrap()["enabled"], false);
    assert_eq!(e.recording_prefs("default").unwrap()["notice_accepted"], false);

    // Sem aceite, não liga e recording_can_start recusa.
    assert!(e
        .set_recording_prefs("default", r#"{"enabled":true,"limit_mb":2048}"#)
        .is_err());
    let check_before = e.recording_can_start("s1", true, "", false, 10_000_000_000, 1000, None);
    assert_eq!(check_before["ok"], false);
    assert_eq!(check_before["reason"], "notice_required");

    // Não permite aceitar aviso ou editar preferências de outro perfil pelo id.
    e.add_profile("p2", "Segundo").unwrap();
    assert!(e.accept_recording_notice("p2").is_err());
    assert!(e.set_recording_prefs("p2", r#"{"enabled":false,"limit_mb":1024}"#).is_err());

    // Aceita aviso e liga gravação no perfil ativo.
    let accepted = e.accept_recording_notice("default").unwrap();
    assert_eq!(accepted["notice_accepted"], true);
    e.set_recording_prefs("default", r#"{"enabled":true,"limit_mb":1024}"#)
        .unwrap();

    // Respeita limite max_connections em segundo plano, mas libera reaproveitamento da conexão do player e logo após parar.
    let full = e.recording_can_start(
        "s1",
        false,
        r#"{"max":1,"active":1,"checkedAt":950}"#,
        false,
        10_000_000_000,
        1000,
        None,
    );
    assert_eq!(full["ok"], false);
    assert_eq!(full["reason"], "connection_limit_reached");

    let reuse_at_limit = e.recording_can_start(
        "s1",
        true,
        r#"{"max":1,"active":1,"checkedAt":950}"#,
        false,
        10_000_000_000,
        1000,
        None,
    );
    assert_eq!(reuse_at_limit["ok"], true);

    let after_stop = e.recording_can_start(
        "s1",
        false,
        r#"{"max":1,"active":1,"checkedAt":950}"#,
        false,
        10_000_000_000,
        1000,
        Some(true),
    );
    assert_eq!(after_stop["ok"], true);

    let parallel = e.recording_can_start("s1", false, "", true, 10_000_000_000, 1000, None);
    assert_eq!(parallel["ok"], false);
    assert_eq!(parallel["reason"], "parallel_connection_forbidden");

    let ok = e.recording_can_start("s1", true, "", false, 10_000_000_000, 1000, None);
    assert_eq!(ok["ok"], true);

    // Cria, atualiza, persiste no user_json e restaura.
    e.recording_create(
        &json!({
            "id": "r1",
            "source_id": "s1",
            "channel_id": "s1:1",
            "channel_name": "Canal 1",
            "program_title": "Filme da Noite",
            "started_at": 1000,
            "scheduled_end_at": 4600,
            "duration_secs": 0,
            "file_path": "/rec/r1.ts",
            "size_bytes": 0,
            "status": "recording",
            "format": "ts",
            "created_at": 1000,
            "updated_at": 1000
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(e.recording_reconcile_interrupted(1100), 1);
    assert_eq!(e.recordings().unwrap()[0]["status"], "failed");
    e.recording_update("r1", r#"{"status":"completed","size_bytes":4096,"duration_secs":120}"#)
        .unwrap();

    let saved = e.user_json();
    let mut restored = Engine::new();
    restored.load_user_json(&saved).unwrap();
    assert_eq!(restored.recordings().unwrap().as_array().unwrap().len(), 1);
    assert_eq!(restored.recordings().unwrap()[0]["size_bytes"], 4096);

    // Perfil infantil: nunca vê nem grava mesmo com PIN desbloqueado.
    e.set_pin("1234", "").unwrap();
    e.add_profile("kid", "Criança").unwrap();
    e.configure_child("kid", true, "1234").unwrap();
    e.select_profile("kid").unwrap();
    assert!(e.unlock("1234"));
    assert!(e.accept_recording_notice("kid").is_err());
    assert!(e.recording_create("{}").is_err());
    assert_eq!(e.recordings().unwrap(), json!([]));

    // Perfil protegido por PIN com auth_pending bloqueia tudo até autenticar.
    e.select_profile_with_pin("default", "1234").unwrap();
    e.set_profile_pin("default", "1234", "4321", true).unwrap();
    let saved2 = e.user_json();
    let mut pending = Engine::new();
    pending.load_user_json(&saved2).unwrap();
    assert!(pending.recording_prefs("default").is_err());
    assert!(pending.recordings().is_err());
    assert!(pending.recording_delete("r1").is_err());
    assert_eq!(
        pending.recording_can_start("s1", true, "", false, 10_000_000_000, 1000, None)["reason"],
        "pending_profile"
    );
    // Com auth_pending, reconcile_interrupted deve devolver 0 sem alterar dados antes do PIN.
    assert_eq!(pending.recording_reconcile_interrupted(1500), 0);
    pending.select_profile_with_pin("default", "4321").unwrap();
    assert!(pending.recording_delete("r1").unwrap());

    // Trocar de perfil durante gravação não deixa estado 'recording' preso nem bloqueia nova gravação;
    // recording_update atualiza o perfil dono mesmo após troca para infantil, e reconcile cobre todos os perfis.
    let mut e2 = Engine::new();
    e2.profiles();
    e2.accept_recording_notice("default").unwrap();
    e2.set_recording_prefs("default", r#"{"enabled":true,"limit_mb":2048}"#).unwrap();
    e2.add_profile("other", "Outro").unwrap();
    e2.add_profile("kid2", "Criança 2").unwrap();
    e2.configure_child("kid2", true, "").unwrap();
    e2.recording_create(
        &json!({
            "id": "r_switch",
            "source_id": "s1",
            "channel_id": "s1:1",
            "channel_name": "Canal 1",
            "started_at": 2000,
            "file_path": "/rec/r_switch.ts",
            "size_bytes": 100,
            "status": "recording",
            "format": "ts",
            "created_at": 2000,
            "updated_at": 2000
        })
        .to_string(),
    )
    .unwrap();
    e2.select_profile("kid2").unwrap();
    let updated = e2
        .recording_update("r_switch", r#"{"status":"stopped","size_bytes":8192,"duration_secs":30}"#)
        .unwrap();
    assert_eq!(updated["size_bytes"], 8192);
    e2.select_profile("other").unwrap();
    e2.accept_recording_notice("other").unwrap();
    e2.set_recording_prefs("other", r#"{"enabled":true,"limit_mb":2048}"#).unwrap();
    assert_eq!(e2.recording_can_start("s1", true, "", false, 10_000_000_000, 2050, None)["ok"], true);
    assert_eq!(e2.recording_paths_for_profile("default").unwrap(), json!(["/rec/r_switch.ts"]));

    // Mais de 500 entradas com arquivo aparecem todas em recordings() e entram na conta de limit_mb.
    let mut e3 = Engine::new();
    e3.profiles();
    e3.accept_recording_notice("default").unwrap();
    e3.set_recording_prefs("default", r#"{"enabled":true,"limit_mb":512}"#).unwrap();
    for i in 0..505 {
        e3.recording_create(
            &json!({
                "id": format!("bulk_{i}"),
                "source_id": "s1",
                "channel_id": "s1:1",
                "channel_name": "Canal",
                "started_at": 1000 + i,
                "file_path": format!("/rec/b_{i}.ts"),
                "size_bytes": 1024 * 1024,
                "status": "completed",
                "format": "ts",
                "created_at": 1000 + i,
                "updated_at": 1000 + i
            })
            .to_string(),
        )
        .unwrap();
    }
    assert_eq!(e3.recordings().unwrap().as_array().unwrap().len(), 505);
    let summary = e3.recording_storage_summary(10_000_000_000).unwrap();
    assert_eq!(summary["used_bytes"], 505u64 * 1024 * 1024);
    assert!(e3.recording_has_drm("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128\n"));
}
