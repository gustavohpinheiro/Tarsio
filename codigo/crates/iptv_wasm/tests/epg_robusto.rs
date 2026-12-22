// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes nativos do `iptv_wasm::engine::Engine` para a v2 de EPG robusto.

use iptv_core::epg::epg_err;
use iptv_wasm::engine::Engine;

fn sample_m3u() -> &'static str {
    "#EXTM3U url-tvg=\"http://auto.invalid/epg.xml\"\n\
#EXTINF:-1 tvg-id=\"aurora.rj\",BR | Aurora RJ HD\nhttp://srv.invalid/1.ts\n\
#EXTINF:-1 tvg-id=\"\",ARENA\nhttp://srv.invalid/2.ts\n\
#EXTINF:-1,Aurora +1\nhttp://srv.invalid/3.ts\n\
#EXTINF:-1,Canal Mistura\nhttp://srv.invalid/4.ts\n"
}

fn ts_utc(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let sod = epoch.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    format!(
        "{y:04}{m:02}{d:02}{:02}{:02}{:02} +0000",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

#[test]
fn cancelar_importacao_libera_trabalho_e_permite_nova_tentativa() {
    let mut e = Engine::new();
    e.epg_add_source("Guia", "http://guia.invalid/").unwrap();
    let sources: Vec<serde_json::Value> = serde_json::from_str(&e.epg_sources_json()).unwrap();
    let id = sources[0]["id"].as_str().unwrap();
    e.epg_import_source_begin(id, b"<tv><channel id='a'/></tv>", 0, 0, 0)
        .unwrap();
    e.epg_import_source_abort();
    assert_eq!(
        e.epg_import_source_step(1).unwrap_err(),
        "epg_import_not_started"
    );
    e.epg_import_source_begin(id, b"<tv/>", 0, 0, 0).unwrap();
    while e.epg_import_source_step(1).unwrap() {}
    e.epg_import_source_finish(0).unwrap();
}

#[test]
fn importacao_em_fluxo_casa_janela_sem_reter_xmltv() {
    let mut e = Engine::new();
    e.load_m3u("src", sample_m3u().as_bytes(), None).unwrap();
    e.epg_add_source("Guia", "http://guia.invalid/").unwrap();
    let sources: Vec<serde_json::Value> = serde_json::from_str(&e.epg_sources_json()).unwrap();
    let id = sources[0]["id"].as_str().unwrap();
    let now = 1_750_000_000;
    let xml = format!("<tv><channel id='aurora.rj'><display-name>Aurora RJ</display-name></channel><programme channel='aurora.rj' start='{}' stop='{}'><title>Agora</title></programme></tv>", ts_utc(now - 60), ts_utc(now + 600));
    e.epg_stream_begin(id, now - 3600, now + 86400, now).unwrap();
    for part in xml.as_bytes().chunks(3) { e.epg_stream_push(part).unwrap(); }
    e.epg_stream_end().unwrap();
    while e.epg_import_source_step(2).unwrap() {}
    let stats = e.epg_import_source_finish(now).unwrap();
    assert_eq!(stats["kept"], 1);
    assert_eq!(e.epg_rematch(), 1);
    let page = e.epg_source_page(id, 0, 16).unwrap();
    let mut destination = Engine::new();
    destination.load_m3u("src", sample_m3u().as_bytes(), None).unwrap();
    destination.epg_add_source("Guia", "http://guia.invalid/").unwrap();
    destination.epg_stream_begin(id, now - 3600, now + 86400, now).unwrap();
    destination.epg_adopt_page(&page).unwrap();
    destination.epg_adopt_end().unwrap();
    while destination.epg_import_source_step(2).unwrap() {}
    assert_eq!(destination.epg_import_source_finish(now).unwrap()["kept"], 1);
    assert_eq!(destination.epg_rematch(), 1);
    let channels = destination.epg_channels_for_match(0, 128, false).unwrap();
    assert!(!channels.contains("/live/usuario/senha"));
    let page: serde_json::Value = serde_json::from_str(&channels).unwrap();
    let rows = e.epg_match_channel_batch(&page["channels"].to_string()).unwrap();
    destination.epg_clear_bindings();
    destination.epg_restore_binding_page(&rows).unwrap();
    let cached: serde_json::Value = serde_json::from_str(&destination.epg_binding_page(0, 128).unwrap()).unwrap();
    assert_eq!(cached["rows"].as_array().unwrap().len(), 4);
    let new_only: serde_json::Value = serde_json::from_str(&destination.epg_channels_for_match(0, 128, true).unwrap()).unwrap();
    assert!(new_only["channels"].as_array().unwrap().is_empty());
}

#[test]
fn fontes_multiplas_fuso_exato_podas_e_vinculo_fatiado() {
    let mut e = Engine::new();
    e.load_m3u("src1", sample_m3u().as_bytes(), None).unwrap();

    // Auto-EPG extraído do cabeçalho M3U
    let urls = vec!["http://auto.invalid/epg.xml".to_string()];
    e.epg_register_auto_sources(&urls);
    let sources: Vec<serde_json::Value> = serde_json::from_str(&e.epg_sources_json()).unwrap();
    assert_eq!(sources.len(), 1);
    let auto_id = sources[0]["id"].as_str().unwrap().to_string();

    // Fonte manual adicionada e promovida acima da automática
    e.epg_add_source("Backup XML", "http://manual.invalid/epg.xml")
        .unwrap();
    let sources: Vec<serde_json::Value> = serde_json::from_str(&e.epg_sources_json()).unwrap();
    assert_eq!(sources.len(), 2);
    let manual_id = sources[1]["id"].as_str().unwrap().to_string();
    e.epg_move_source(&manual_id, -1).unwrap();

    let base = 1_750_000_000i64;
    // Importação em fatias sem inchar janela de fuso (-180 min = -3h)
    e.epg_set_source_offset(&manual_id, -180).unwrap();
    let xml_manual = format!(
        "<tv>\
          <channel id=\"aurora.rj\"><display-name>Aurora RJ</display-name></channel>\
          <channel id=\"arena.br\"><display-name>ARENA</display-name></channel>\
          <channel id=\"aurora.base\"><display-name>Aurora</display-name></channel>\
          <programme channel=\"aurora.rj\" start=\"{}\" stop=\"{}\"><title>Jornal Hoje</title><category>Noticias</category></programme>\
          <programme channel=\"aurora.rj\" start=\"{}\" stop=\"{}\"><title>Fora da Janela</title></programme>\
          <programme channel=\"arena.br\" start=\"{}\" stop=\"{}\"><title>Time Azul x Time Verde</title><category>Sports</category></programme>\
          <programme channel=\"aurora.base\" start=\"{}\" stop=\"{}\"><title>Novela +1</title></programme>\
        </tv>",
        ts_utc(base + 10_800 - 300),
        ts_utc(base + 10_800 + 3_300),
        // Antes de eff_from (= keep_from - offset): deve ser descartado!
        ts_utc(base - 5_000),
        ts_utc(base - 4_000),
        ts_utc(base + 10_800 - 300),
        ts_utc(base + 10_800 + 3_300),
        ts_utc(base + 10_800 - 3_600 - 300),
        ts_utc(base + 10_800 - 3_600 + 3_300),
    );
    e.epg_import_source_begin(
        &manual_id,
        xml_manual.as_bytes(),
        base - 1800,
        base + 86_400,
        base,
    )
    .unwrap();
    while e.epg_import_source_step(2).unwrap() {}
    let st_m = e.epg_import_source_finish(base).unwrap();
    // 4 programas no XML, 1 descartado por estar antes da janela exata (sem +33%)
    assert_eq!(st_m["kept"].as_u64(), Some(3));

    // Segunda fonte (menor prioridade) tem Aurora RJ (já coberta) e Canal Extra
    let xml_auto = format!(
        "<tv>\
          <channel id=\"aurora.rj\"><display-name>Aurora RJ</display-name></channel>\
          <channel id=\"mistura\"><display-name>Canal Mistura</display-name></channel>\
          <programme channel=\"aurora.rj\" start=\"{}\" stop=\"{}\"><title>Duplicado Baixa Prio</title></programme>\
          <programme channel=\"mistura\" start=\"{}\" stop=\"{}\"><title>Filme Especial</title><category>Filmes</category></programme>\
        </tv>",
        ts_utc(base - 300),
        ts_utc(base + 3_300),
        ts_utc(base - 300),
        ts_utc(base + 3_300),
    );
    e.epg_import_source_begin(
        &auto_id,
        xml_auto.as_bytes(),
        base - 1800,
        base + 86_400,
        base,
    )
    .unwrap();
    while e.epg_import_source_step(2).unwrap() {}
    e.epg_import_source_finish(base).unwrap();

    // Casamento em fatias com poda das grades redundantes da fonte de menor prioridade
    e.epg_rematch_begin(true);
    while e.epg_rematch_step(1).unwrap() {}
    let rm = e.epg_rematch_finish().unwrap();
    assert!(rm["matched"].as_u64().unwrap() >= 4);
    let pruned: Vec<String> = serde_json::from_str(&e.epg_pruned_sources_json()).unwrap();
    assert!(pruned.contains(&auto_id));

    let items = e.items_page("live", "", 0, 10).unwrap();
    let ids: Vec<String> = items["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 4);

    // Aurora RJ usa fonte manual + offset -3h => Jornal Hoje passa em `base`
    let nn = e.now_next(&ids, base);
    assert_eq!(nn[&ids[0]]["now"]["t"].as_str(), Some("Jornal Hoje"));
    // Timeshift "Aurora +1" recebeu +3600s sobre o offset (-10800 + 3600 = -7200)
    assert_eq!(nn[&ids[2]]["now"]["t"].as_str(), Some("Novela +1"));
    // Canal Mistura caiu para a segunda fonte
    assert_eq!(nn[&ids[3]]["now"]["t"].as_str(), Some("Filme Especial"));

    // Vínculo manual incremental em 1 canal sem refazer todo o catálogo
    e.set_channel_epg_override(&ids[3], "arena.br", Some(&manual_id))
        .unwrap();
    assert_eq!(
        e.epg_channel_binding(&ids[3])["is_manual"].as_bool(),
        Some(true)
    );
    assert_eq!(
        e.now_next(&[ids[3].clone()], base)[&ids[3]]["now"]["t"].as_str(),
        Some("Time Azul x Time Verde")
    );
    e.clear_channel_epg_override(&ids[3]);
    assert_eq!(
        e.now_next(&[ids[3].clone()], base)[&ids[3]]["now"]["t"].as_str(),
        Some("Filme Especial")
    );
}

#[test]
fn temas_janela_6h_desejos_agrupados_visto_e_codigos_de_erro() {
    let mut e = Engine::new();
    let m3u = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Permitido\",Quadra 1\nhttp://srv.invalid/s1.ts\n\
#EXTINF:-1 group-title=\"Restrito\",Quadra 2\nhttp://srv.invalid/s2.ts\n\
#EXTINF:-1 group-title=\"Restrito\",ARENA\nhttp://srv.invalid/e1.ts\n";
    e.load_m3u("src1", m3u.as_bytes(), None).unwrap();
    e.epg_add_source("Guia", "http://g.invalid/epg.xml")
        .unwrap();
    let srcs: Vec<serde_json::Value> = serde_json::from_str(&e.epg_sources_json()).unwrap();
    let sid = srcs[0]["id"].as_str().unwrap().to_string();

    let now = 1_750_000_000i64;
    let xml = format!(
        "<tv>\
          <channel id=\"s1\"><display-name>Quadra 1</display-name></channel>\
          <channel id=\"s2\"><display-name>Quadra 2</display-name></channel>\
          <channel id=\"e1\"><display-name>ARENA</display-name></channel>\
          <programme channel=\"s1\" start=\"{}\" stop=\"{}\"><title>Time Azul x Time Verde</title><category>Futebol</category></programme>\
          <programme channel=\"s2\" start=\"{}\" stop=\"{}\"><title>Time Azul x Time Verde</title><category>Futebol</category></programme>\
          <programme channel=\"e1\" start=\"{}\" stop=\"{}\"><title>Time Azul x Time Verde</title><category>Futebol</category></programme>\
          <programme channel=\"e1\" start=\"{}\" stop=\"{}\"><title>Jogo Amanha</title><category>Futebol</category></programme>\
        </tv>",
        ts_utc(now - 300),
        ts_utc(now + 3300),
        ts_utc(now - 300),
        ts_utc(now + 3300),
        ts_utc(now - 300),
        ts_utc(now + 3300),
        // Começa em +8h: fora da janela de 6h dos temas
        ts_utc(now + 8 * 3600),
        ts_utc(now + 9 * 3600),
    );
    e.import_xmltv_source(&sid, xml.as_bytes(), now - 3600, now + 86_400, now)
        .unwrap();

    // Temas: começa não pronto, termina ao passo
    e.epg_topic_index_begin(now);
    assert!(!e.epg_is_topic_index_ready());
    let before = e.epg_topic_now("sports", None, now, 0, 20).unwrap();
    assert_eq!(before["ready"].as_bool(), Some(false));
    while e.epg_topic_index_step(1) {}
    assert!(e.epg_is_topic_index_ready());
    let after = e
        .epg_topic_now("sports", Some("football"), now, 0, 20)
        .unwrap();
    assert_eq!(after["ready"].as_bool(), Some(true));
    assert_eq!(after["total"].as_u64(), Some(3));
    // Programa em +8h não foi indexado para tema na consulta em +8h
    let future = e
        .epg_topic_now("sports", None, now + 8 * 3600 + 60, 0, 20)
        .unwrap();
    assert_eq!(future["total"].as_u64(), Some(0));

    // Lista de desejos agrupada (3 canais = 1 alerta) + persistência do "já avisado"
    e.epg_add_wishlist("Time Azul").unwrap();
    let wl = e.epg_wishlist_matches(now);
    let arr = wl.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["channels"].as_array().unwrap().len(), 3);
    let category = e.items_page("live", "", 0, 3).unwrap()["items"][0]["cat"]
        .as_str()
        .unwrap()
        .to_string();
    e.set_pin("1234", "salt").unwrap();
    e.add_profile("kid", "Criança").unwrap();
    e.configure_child("kid", true, "1234").unwrap();
    e.select_profile("kid").unwrap();
    assert_eq!(
        e.epg_topic_now("sports", None, now, 0, 20).unwrap()["total"],
        0
    );
    assert!(e.epg_wishlist_matches(now).as_array().unwrap().is_empty());
    e.set_child_grant("kid", "src1", "live", &category, true, "1234")
        .unwrap();
    assert_eq!(
        e.epg_topic_now("sports", None, now, 0, 20).unwrap()["total"],
        1
    );
    assert_eq!(
        e.epg_wishlist_matches(now)[0]["channels"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    e.select_profile_with_pin("default", "1234").unwrap();
    let alert_key = arr[0]["alert_key"].as_str().unwrap().to_string();
    e.epg_mark_wishlist_seen(&alert_key, now);
    assert!(e.epg_wishlist_matches(now).as_array().unwrap().is_empty());

    // Roundtrip em UserData mantém "já avisado"
    let saved = e.user_json();
    let mut e2 = Engine::new();
    e2.load_m3u("src1", m3u.as_bytes(), None).unwrap();
    e2.load_user_json(&saved).unwrap();
    e2.import_xmltv_source(&sid, xml.as_bytes(), now - 3600, now + 86_400, now)
        .unwrap();
    assert!(e2.epg_wishlist_matches(now).as_array().unwrap().is_empty());

    // Códigos de erro traduzíveis estáveis
    assert_eq!(
        e.epg_add_source("Bad", "ftp://x").unwrap_err(),
        epg_err::INVALID_URL
    );
    assert_eq!(
        e.epg_set_source_enabled("inexistente", true).unwrap_err(),
        epg_err::UNKNOWN_SOURCE
    );
    assert_eq!(
        e.epg_add_wishlist("   ").unwrap_err(),
        epg_err::EMPTY_KEYWORD
    );
    assert_eq!(
        e.epg_topic_now("invalido", None, now, 0, 10).unwrap_err(),
        epg_err::UNKNOWN_TOPIC
    );
}

#[test]
fn canal_renomeado_com_o_mesmo_id_nao_restaura_o_vinculo_antigo() {
    let now = 1_750_000_000;
    let xml = format!("<tv><channel id='aurora.rj'><display-name>Aurora RJ</display-name></channel><programme channel='aurora.rj' start='{}' stop='{}'><title>Agora</title></programme></tv>", ts_utc(now - 60), ts_utc(now + 600));
    let mut e = Engine::new();
    e.load_m3u("src", sample_m3u().as_bytes(), None).unwrap();
    e.epg_add_source("Guia", "http://guia.invalid/").unwrap();
    let sources: Vec<serde_json::Value> = serde_json::from_str(&e.epg_sources_json()).unwrap();
    let id = sources[0]["id"].as_str().unwrap().to_string();
    e.epg_stream_begin(&id, now - 3600, now + 86400, now).unwrap();
    e.epg_stream_push(xml.as_bytes()).unwrap();
    e.epg_stream_end().unwrap();
    while e.epg_import_source_step(2).unwrap() {}
    e.epg_import_source_finish(now).unwrap();
    e.epg_rematch();
    let all: serde_json::Value = serde_json::from_str(&e.epg_channels_for_match(0, 128, false).unwrap()).unwrap();
    let rows = e.epg_match_channel_batch(&all["channels"].to_string()).unwrap();

    // Mesma playlist, mas o primeiro canal foi renomeado mantendo tvg-id/URL.
    let renamed = sample_m3u().replace("BR | Aurora RJ HD", "BR | Outro Nome HD");
    let mut d = Engine::new();
    d.load_m3u("src", renamed.as_bytes(), None).unwrap();
    d.epg_add_source("Guia", "http://guia.invalid/").unwrap();
    d.epg_restore_binding_page(&rows).unwrap();
    let pending: serde_json::Value = serde_json::from_str(&d.epg_channels_for_match(0, 128, true).unwrap()).unwrap();
    let names: Vec<String> = pending["channels"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().any(|n| n.contains("Outro Nome")), "canal renomeado deveria ser recasado: {names:?}");
}

#[test]
fn xmltv_stream_bomba_sintetica_retorna_epg_too_large() {
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;
    let mut xml = b"<tv><channel id='a'><display-name>A</display-name></channel>".to_vec();
    xml.extend(std::iter::repeat_n(b' ', 3 * 1024 * 1024));
    xml.extend_from_slice(b"</tv>");
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&xml).unwrap();
    let gz = enc.finish().unwrap();
    assert!(gz.len() < 32 * 1024);
    let mut stream = iptv_core::xmltv_stream::XmltvStream::with_max_decoded(1024 * 1024);
    let mut err = None;
    for chunk in gz.chunks(4096) {
        if let Err(e) = stream.push(chunk) {
            err = Some(e);
            break;
        }
    }
    let err = err.unwrap_or_else(|| stream.finish().unwrap_err());
    assert!(matches!(&err, iptv_core::xmltv::XmltvError::Io(io_e) if iptv_core::limits::decoded_too_large(io_e).is_some()), "{err:?}");
}
