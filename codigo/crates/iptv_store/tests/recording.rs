// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_core::access::ChildPolicy;
use iptv_core::recording::{RecordingEntry, RecordingPrefs, RecordingStatus, RecordingUpdate};
use iptv_store::{migrations::LATEST_VERSION, Store, DEFAULT_PROFILE_ID};

fn entry(id: &str, status: RecordingStatus) -> RecordingEntry {
    RecordingEntry {
        id: id.into(),
        source_id: "s1".into(),
        channel_id: "s1:1".into(),
        channel_name: "Canal Um".into(),
        program_title: Some("Jornal".into()),
        started_at: 1_700_000_000,
        scheduled_end_at: Some(1_700_003_600),
        duration_secs: 60,
        file_path: format!("/tmp/{id}.ts"),
        size_bytes: 1024,
        status,
        format: "ts".into(),
        error: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_060,
    }
}

#[test]
fn migracao_v18_cria_tabela_e_isolamento_por_perfil() {
    let mut st = Store::open_in_memory().unwrap();
    assert!(st.schema_version().unwrap() >= 18);
    assert_eq!(st.schema_version().unwrap(), LATEST_VERSION);

    let p2 = st.add_profile("Segundo").unwrap();
    let prefs = st.recording_prefs(DEFAULT_PROFILE_ID).unwrap();
    assert!(!prefs.enabled);
    assert!(!prefs.notice_accepted);

    // Não permite ligar gravação antes do aceite explícito.
    assert!(st
        .set_recording_prefs(
            DEFAULT_PROFILE_ID,
            &RecordingPrefs {
                enabled: true,
                notice_accepted: false,
                limit_mb: 2048,
                storage_id: None,
            }
        )
        .is_err());

    st.accept_recording_notice(DEFAULT_PROFILE_ID).unwrap();
    st.set_recording_prefs(
        DEFAULT_PROFILE_ID,
        &RecordingPrefs {
            enabled: true,
            notice_accepted: true,
            limit_mb: 4096,
            storage_id: Some("usb_1".into()),
        },
    )
    .unwrap();

    st.create_recording(DEFAULT_PROFILE_ID, &entry("r1", RecordingStatus::Recording))
        .unwrap();
    assert_eq!(st.active_recording_count().unwrap(), 1);
    // Não permite segunda gravação ativa simultânea.
    assert!(st
        .create_recording(DEFAULT_PROFILE_ID, &entry("r2", RecordingStatus::Recording))
        .is_err());

    // Perfil 2 não vê gravações do perfil 1.
    assert!(st.recordings(p2).unwrap().is_empty());

    let updated = st
        .update_recording(
            DEFAULT_PROFILE_ID,
            "r1",
            &RecordingUpdate {
                duration_secs: Some(120),
                size_bytes: Some(2048),
                status: Some(RecordingStatus::Completed),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.status, RecordingStatus::Completed);
    assert_eq!(updated.size_bytes, 2048);
    assert_eq!(st.total_recording_bytes().unwrap(), 2048);

    // Remoção de perfil apaga preferências e gravações em cascata.
    st.accept_recording_notice(p2).unwrap();
    st.set_recording_prefs(
        p2,
        &RecordingPrefs {
            enabled: true,
            notice_accepted: true,
            limit_mb: 1024,
            storage_id: None,
        },
    )
    .unwrap();
    st.create_recording(p2, &entry("rp2", RecordingStatus::Completed))
        .unwrap();
    assert_eq!(st.recordings(p2).unwrap().len(), 1);
    st.remove_profile(p2).unwrap();
    assert!(st
        .get_setting(&format!("profile.recording.{p2}"))
        .unwrap()
        .is_none());
}

#[test]
fn perfil_infantil_nao_acessa_nem_cria_gravacao_e_reconcilia_interrompidas() {
    let mut st = Store::open_in_memory().unwrap();
    let kid = st.add_profile("Infantil").unwrap();
    st.set_child_policy(
        kid,
        &ChildPolicy {
            child: true,
            allowed: vec![],
        },
        "",
    )
    .unwrap();
    assert!(st.accept_recording_notice(kid).is_err());
    assert!(st.create_recording(kid, &entry("rk", RecordingStatus::Completed)).is_err());
    assert!(st.recordings(kid).unwrap().is_empty());

    // Reconcilia gravações presas em 'recording' após queda do app.
    st.accept_recording_notice(DEFAULT_PROFILE_ID).unwrap();
    st.set_recording_prefs(
        DEFAULT_PROFILE_ID,
        &RecordingPrefs {
            enabled: true,
            notice_accepted: true,
            limit_mb: 2048,
            storage_id: None,
        },
    )
    .unwrap();
    st.create_recording(DEFAULT_PROFILE_ID, &entry("rec_ok", RecordingStatus::Recording))
        .unwrap();
    assert_eq!(st.reconcile_interrupted_recordings(1_700_000_999).unwrap(), 1);
    let list = st.recordings(DEFAULT_PROFILE_ID).unwrap();
    assert_eq!(list[0].status, RecordingStatus::Stopped);

    // Atualiza gravação pelo profile_id dono mesmo se outro perfil estiver selecionado na sessão.
    let updated_cross = st
        .update_recording(
            kid,
            "rec_ok",
            &RecordingUpdate {
                size_bytes: Some(4096),
                duration_secs: Some(90),
                status: Some(RecordingStatus::Completed),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated_cross.size_bytes, 4096);
    assert_eq!(
        st.recording_paths_for_profile(DEFAULT_PROFILE_ID).unwrap(),
        vec!["/tmp/rec_ok.ts".to_string()]
    );
}
