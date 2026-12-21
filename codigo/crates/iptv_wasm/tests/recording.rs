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
    let check_before = e.recording_can_start("s1", true, "", false, 10_000_000_000, 1000);
    assert_eq!(check_before["ok"], false);
    assert_eq!(check_before["reason"], "notice_required");

    // Aceita aviso e liga gravação.
    let accepted = e.accept_recording_notice("default").unwrap();
    assert_eq!(accepted["notice_accepted"], true);
    e.set_recording_prefs("default", r#"{"enabled":true,"limit_mb":1024}"#)
        .unwrap();

    // Respeita limite max_connections e bloqueia conexão paralela.
    let full = e.recording_can_start(
        "s1",
        false,
        r#"{"max":1,"active":1,"checkedAt":950}"#,
        false,
        10_000_000_000,
        1000,
    );
    assert_eq!(full["ok"], false);
    assert_eq!(full["reason"], "connection_limit_reached");

    let parallel = e.recording_can_start("s1", false, "", true, 10_000_000_000, 1000);
    assert_eq!(parallel["ok"], false);
    assert_eq!(parallel["reason"], "parallel_connection_forbidden");

    let ok = e.recording_can_start("s1", true, "", false, 10_000_000_000, 1000);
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
        pending.recording_can_start("s1", true, "", false, 10_000_000_000, 1000)["reason"],
        "pending_profile"
    );
    pending.select_profile_with_pin("default", "4321").unwrap();
    assert!(pending.recording_delete("r1").unwrap());
}
