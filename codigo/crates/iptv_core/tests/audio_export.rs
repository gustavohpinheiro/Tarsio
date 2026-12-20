//! Áudio por perfil no arquivo de exportação de configuração.

use iptv_core::audio::{AudioPrefs, EqPreset, Normalization};
use iptv_core::config_export::{export_json, import_json, ConfigExport, Preferences};

fn night() -> AudioPrefs {
    AudioPrefs::new(Normalization::Night, EqPreset::Voice, 4)
}

#[test]
fn audio_vai_no_arquivo_e_volta_igual() {
    let cfg = ConfigExport::new(&[], Preferences::default())
        .with_audio([("Ana".to_string(), night()), ("Beto".to_string(), AudioPrefs::default())]);
    let text = export_json(&cfg);
    assert!(text.contains("\"audio_profiles\""));
    assert!(text.contains("\"gainDb\": 4"));
    let back = import_json(&text).unwrap();
    assert_eq!(back, cfg);
    assert_eq!(back.version, 1);
}

#[test]
fn arquivo_antigo_sem_audio_continua_valendo_e_sem_audio_nao_escreve_o_campo() {
    let old = r#"{"version":1,"sources":[],"preferences":{}}"#;
    let cfg = import_json(old).unwrap();
    assert!(cfg.audio_profiles.is_empty());
    assert!(!export_json(&cfg).contains("audio_profiles"));
}

#[test]
fn valores_invalidos_do_arquivo_viram_padrao_sem_recusar_o_resto() {
    let text = r#"{"version":1,"sources":[],"preferences":{},"audio_profiles":[
        {"profile":"Ana","audio":{"normalization":"turbo","equalizer":"voice","gainDb":99}},
        {"profile":"Beto","audio":"lixo"}]}"#;
    let cfg = import_json(text).unwrap();
    assert_eq!(cfg.audio_profiles[0].audio, AudioPrefs::new(Normalization::Off, EqPreset::Voice, 12));
    assert_eq!(cfg.audio_profiles[1].audio, AudioPrefs::default());
}

#[test]
fn casamento_por_nome_ignora_caixa_e_espacos_e_perfil_desconhecido() {
    let cfg = ConfigExport::new(&[], Preferences::default()).with_audio([
        ("  ana ".to_string(), night()),
        ("Ana".to_string(), AudioPrefs::default()), // repetido: vale o primeiro
        ("Fantasma".to_string(), night()),
        (String::new(), night()),
    ]);
    let found = cfg.audio_for_profiles([("ANA", 7_i64), ("Beto", 8), ("", 9)]);
    assert_eq!(found, vec![(7, night())]);
    let by_text = cfg.audio_for_profiles([("ana", "p1".to_string())]);
    assert_eq!(by_text, vec![("p1".to_string(), night())]);
}

#[test]
fn versao_futura_continua_recusada() {
    let text = r#"{"version":2,"sources":[],"preferences":{},"audio_profiles":[]}"#;
    assert!(import_json(text).is_err());
}
