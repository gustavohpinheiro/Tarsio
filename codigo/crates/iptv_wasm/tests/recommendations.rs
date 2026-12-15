use iptv_wasm::engine::Engine;

#[test]
fn votos_historico_e_explicacao_persistem_e_limpeza_ignora_historico_antigo() {
    let lista = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",Filme A\nhttp://example.test/movie/a.mp4\n#EXTINF:-1 group-title=\"Ação\",Filme B\nhttp://example.test/movie/b.mp4\n#EXTINF:-1 group-title=\"Ação\",Filme C\nhttp://example.test/movie/c.mp4\n";
    let mut e = Engine::new();
    e.load_m3u("s", lista.as_bytes(), None).unwrap();
    let page = e.items_page("vod", "", 0, 10).unwrap();
    let items = page["items"].as_array().unwrap();
    let a = items[0]["id"].as_str().unwrap().to_owned();
    let b = items[1]["id"].as_str().unwrap().to_owned();
    let c = items[2]["id"].as_str().unwrap().to_owned();
    e.set_progress(&a, 100, 100, 1000);
    e.toggle_vote(&a, 1);
    assert_eq!(e.toggle_vote(&c, -1), -1);
    let saved = e.user_json();
    e.set_anonymous(true);
    e.toggle_vote(&a, -1);
    e.set_recommendation_watched(&b, true, 1001);
    e.cache_record_use(&b, 1001);
    e.clear_recommendation_history(1001);
    assert_eq!(e.user_json(), saved);
    e.set_anonymous(false);
    e.load_user_json(&saved).unwrap();
    assert_eq!(e.vote(&c), -1);
    e.recommendations_begin(1001, &[]);
    assert_eq!(e.recommendations_step(0, 2), 2);
    assert_eq!(e.recommendations_step(2, 2), 3);
    let recommendations = e.recommendations_finish();
    assert_eq!(recommendations[0]["id"], b);
    assert_eq!(recommendations[0]["because"], "Filme A");
    assert_eq!(recommendations.as_array().unwrap().len(), 1);
    e.clear_recommendation_history(1002);
    e.recommendations_begin(1003, &[]);
    e.recommendations_step(0, 10);
    assert!(e.recommendations_finish().as_array().unwrap().is_empty());
    e.toggle_vote(&b, 1);
    assert!(e.recommendations_begin(1004, &[]));
    e.recommendations_step(0, 10);
    let after = e.recommendations_finish();
    assert!(!after.as_array().unwrap().iter().any(|x| x["id"] == a));
    e.set_recommendation_watched(&a, false, 1004);
    e.set_recommendation_watched(&a, true, 1004);
    assert!(e.recommendations_begin(1005, std::slice::from_ref(&a)));
    e.recommendations_step(0, 10);
    assert!(e
        .recommendations_finish()
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["because"] == "Filme A"));
}

#[test]
fn fixture_e_limite_do_historico() {
    let fixture = include_str!("../../../../apps/tizen_web/tests/recommendations-fixture.m3u");
    let mut e = Engine::new();
    e.load_m3u("s", fixture.as_bytes(), None).unwrap();
    assert_eq!(e.items_page("vod", "", 0, 10).unwrap()["total"], 4);
    let mut old = serde_json::json!({ "recommendation_history": {} });
    for i in 0..700 {
        old["recommendation_history"][format!("{i}")] = serde_json::json!([100, 100, i]);
    }
    e.load_user_json(&old.to_string()).unwrap();
    old["recommendation_ignored_watched"] = serde_json::json!(["antigo"]);
    e.load_user_json(&old.to_string()).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&e.user_json()).unwrap();
    assert!(saved.get("recommendation_ignored_watched").is_none());
    assert_eq!(
        saved["recommendation_history"].as_object().unwrap().len(),
        500
    );
}
#[test]
fn candidatos_por_indice_ignoram_cinco_mil_comedias() {
    let mut text = String::from("#EXTM3U\n");
    for i in 0..4 {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Ação\",Ação {i}\nhttp://example.test/movie/a{i}.mp4\n"
        ));
    }
    for i in 0..5000 {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Comédia\",Comédia {i}\nhttp://example.test/movie/c{i}.mp4\n"
        ));
    }
    let mut e = Engine::new();
    e.load_m3u("s", text.as_bytes(), None).unwrap();
    let first = e.items_page("vod", "", 0, 1).unwrap()["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    e.set_progress(&first, 100, 100, 1000);
    assert!(e.recommendations_begin(1001, &[]));
    assert_eq!(e.recommendations_total(), 4);
    e.recommendations_step(0, 100);
    let result = e.recommendations_finish();
    assert_eq!(result.as_array().unwrap().len(), 3);
    assert!(result
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v["name"].as_str().unwrap().starts_with("Ação ")));
}
#[test]
fn indice_normalizado_e_reconstruido_apos_recarga() {
    let mut e = Engine::new();
    let first = "#EXTM3U\n#EXTINF:-1 group-title=\"FILMES | Ação\",A\nhttp://example.test/movie/a.mp4\n#EXTINF:-1 group-title=\"FILMES | Ação\",B\nhttp://example.test/movie/b.mp4\n";
    e.load_m3u("s", first.as_bytes(), None).unwrap();
    let id = e.items_page("vod", "", 0, 2).unwrap()["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    e.toggle_vote(&id, 1);
    assert!(e.recommendations_begin(100, &[]));
    assert_eq!(e.recommendations_total(), 2);
    let second = first.replace("FILMES | Ação", "FILMES | Drama");
    e.load_m3u("s", second.as_bytes(), None).unwrap();
    assert!(e.recommendations_begin(101, &[]));
    assert_eq!(e.recommendations_total(), 2);
    e.recommendations_step(0, 2);
    assert_eq!(e.recommendations_finish().as_array().unwrap().len(), 1);
}
