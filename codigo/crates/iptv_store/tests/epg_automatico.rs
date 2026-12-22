// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Guia automático no armazenamento do Android: dispensa, painel de origem e credenciais.

use iptv_store::Store;

#[test]
fn fonte_automatica_removida_nao_volta_a_ser_registrada() {
    let mut st = Store::open_in_memory().unwrap();
    let url = "epg-secret://epg-provider:abc".to_string();
    st.register_provider_epg_source(&url, Some("https://painel.invalid/xmltv.php?username=u&password=p")).unwrap();
    let fonte = st.epg_sources().unwrap().into_iter().find(|s| s.url == url).unwrap();
    assert_eq!(fonte.name, "Automático do provedor");
    let painel = fonte.panel.clone().unwrap();
    assert!(painel.starts_with("painel.invalid|"));
    assert!(!painel.contains("password") && !painel.contains("=p"));
    st.remove_epg_source(&fonte.id).unwrap();
    assert!(st.epg_source_dismissed(&url).unwrap());
    st.register_provider_epg_source(&url, Some("https://painel.invalid/xmltv.php?username=u&password=p")).unwrap();
    assert!(st.epg_sources().unwrap().is_empty());
    // Adicionar a mesma URL de propósito desfaz a dispensa.
    st.add_manual_epg_source("Guia", &url).unwrap();
    assert!(!st.epg_source_dismissed(&url).unwrap());
}

#[test]
fn credenciais_antigas_em_texto_claro_vao_para_o_cofre() {
    let mut st = Store::open_in_memory().unwrap();
    let antiga = "https://painel.invalid/xmltv.php?username=usuario&password=senha";
    st.add_manual_epg_source("Antigo", antiga).unwrap();
    st.set_setting("epg_urls:s1", &serde_json::to_string(&[antiga, "https://publico.invalid/guia.xml"]).unwrap()).unwrap();
    let mudou = st.migrate_plain_epg_urls(&|url| Some(format!("epg-secret://k{}", url.len()))).unwrap();
    assert_eq!(mudou, 2);
    let fontes = st.epg_sources().unwrap();
    assert!(fontes.iter().all(|s| s.url.starts_with("epg-secret://")));
    let lista = st.get_setting("epg_urls:s1").unwrap().unwrap();
    assert!(!lista.contains("senha") && lista.contains("publico.invalid"));
    // Idempotente.
    assert_eq!(st.migrate_plain_epg_urls(&|_| None).unwrap(), 0);
}

#[test]
fn guia_migrado_e_removido_continua_dispensado_pela_url_do_cofre() {
    let mut st = Store::open_in_memory().unwrap();
    let antiga = "https://painel.invalid/xmltv.php?username=usuario&password=senha";
    st.register_auto_epg_sources(&[antiga.to_string()]).unwrap();
    st.migrate_plain_epg_urls(&|_| Some("epg-secret://epg-provider:k1".to_string())).unwrap();
    let fonte = st.epg_sources().unwrap().remove(0);
    assert!(fonte.url.starts_with("epg-secret://"));
    st.remove_epg_source(&fonte.id).unwrap();
    assert!(st.epg_source_dismissed("epg-secret://epg-provider:k1").unwrap(), "o guia removido voltaria a ser sondado");
    assert!(st.epg_source_dismissed(antiga).unwrap());
}
