// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_wasm::engine::Engine;

#[test]
fn fluxo_vod_xtream_tmdb_recomendacoes_e_cache_wasm() {
    let mut eng = Engine::new();
    let vods = serde_json::json!([
        { "stream_id": 10, "name": "Filme Alpha (2024)", "category_id": "1", "rating": "7.2", "stream_icon": "http://img.test/a.jpg" },
        { "stream_id": 20, "name": "Filme Beta (2024)", "category_id": "1", "rating": "7.5", "stream_icon": "http://img.test/b.jpg" },
        { "stream_id": 30, "name": "Comedia Leve (2024)", "category_id": "1", "rating": "7.5", "stream_icon": "http://img.test/c.jpg" }
    ])
    .to_string();
    let cats = serde_json::json!([
        { "category_id": "1", "category_name": "Geral" }
    ])
    .to_string();
    eng.load_xtream("s", "http://tv.test", "u", "p", "vod", &cats, &vods)
        .unwrap();

    // 1. Xtream get_vod_info alimenta sinopse, gêneros, direção, elenco e trailer sem chave TMDb
    let vod_info = serde_json::json!({
        "info": {
            "movie_image": "http://img.test/a_big.jpg",
            "plot": "Sinopse vinda do provedor",
            "genre": "Drama, Suspense",
            "director": "Ana Diretora",
            "cast": "Carlos Ator, Beatriz Atriz",
            "duration_secs": 6480,
            "releasedate": "2024-03-10",
            "rating": "7.4",
            "youtube_trailer": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        }
    })
    .to_string();
    let meta_json = eng.load_vod_info("s:10", &vod_info, 1_000).unwrap();
    assert_eq!(meta_json["genres"], serde_json::json!(["Drama", "Suspense"]));
    assert_eq!(meta_json["duration_secs"], 6480);
    let vod_summary = eng.vod_info("s:10").unwrap();
    assert_eq!(vod_summary["genres"], serde_json::json!(["Drama", "Suspense"]));
    assert_eq!(vod_summary["dur"], 6480);

    let meta = eng.metadata_get("s:10", 1_001).expect("cache preenchido");
    assert_eq!(meta["origin"], "provider");
    assert_eq!(meta["trailer_youtube_key"], "dQw4w9WgXcQ");
    assert_eq!(meta["directors"], serde_json::json!(["Ana Diretora"]));
    assert_eq!(meta["cast"].as_array().unwrap().len(), 2);

    // 2. Plano TMDb: sem tmdb_id confirmado gera caminho de busca por título+ano
    let plan = eng.metadata_tmdb_plan("s:10", "pt-BR", 1_002).unwrap();
    assert_eq!(plan["needed"], true);
    assert!(plan["details_path"].is_null());
    assert!(plan["search_path"]
        .as_str()
        .unwrap()
        .contains("/search/movie?"));

    let search_json = serde_json::json!({
        "results": [
            { "id": 555, "title": "Filme Alpha", "release_date": "2024-03-10", "poster_path": "/alpha.jpg" }
        ]
    })
    .to_string();
    let hit = Engine::metadata_pick_search_hit("vod", &search_json, "Filme Alpha", Some(2024), None, "pt-BR");
    assert_eq!(hit["tmdb_id"], 555);
    assert!(hit["details_path"]
        .as_str()
        .unwrap()
        .contains("/movie/555?"));

    // 3. Aplica detalhes ricos do TMDb ao filme Alpha e também ao filme Beta (compartilhando gênero)
    let tmdb_alpha = serde_json::json!({
        "id": 555,
        "title": "Filme Alpha",
        "overview": "Sinopse completa TMDb",
        "runtime": 108,
        "release_date": "2024-03-10",
        "vote_average": 8.6,
        "poster_path": "/alpha.jpg",
        "backdrop_path": "/alpha_bg.jpg",
        "genres": [{ "id": 18, "name": "Drama" }, { "id": 53, "name": "Suspense" }],
        "credits": {
            "cast": [{ "id": 123, "name": "Carlos Ator", "character": "Heroi", "profile_path": "/c1.jpg" }],
            "crew": [{ "job": "Director", "name": "Ana Diretora" }]
        },
        "videos": {
            "results": [{ "site": "YouTube", "type": "Trailer", "official": true, "key": "abcXYZ123" }]
        }
    })
    .to_string();
    let applied = eng.metadata_apply_tmdb("s:10", &tmdb_alpha, 1_005).unwrap();
    assert_eq!(applied["origin"], "merged");
    assert_eq!(
        applied["cast"][0]["photo"],
        "https://image.tmdb.org/t/p/w185/c1.jpg"
    );
    assert_eq!(applied["trailer_youtube_key"], "dQw4w9WgXcQ");

    // Cache hidratado evita nova requisição imediata
    let plan2 = eng.metadata_tmdb_plan("s:10", "pt-BR", 1_010).unwrap();
    assert_eq!(plan2["needed"], false);

    // Após 30 dias segue devolvendo os dados offline, mas o plano pede atualização
    let after_31d = 1_005 + 31 * 86_400;
    let stale_get = eng.metadata_get("s:10", after_31d).expect("stale segue visivel");
    assert_eq!(stale_get["tmdb_id"], 555);
    let plan_stale = eng.metadata_tmdb_plan("s:10", "pt-BR", after_31d).unwrap();
    assert_eq!(plan_stale["needed"], true);

    // Cache negativo de busca sem resultado: bloqueia por 7 dias e libera no 8o dia
    eng.metadata_mark_search_missed("s:20", 2_000);
    let miss_plan_2d = eng.metadata_tmdb_plan("s:20", "pt-BR", 2_000 + 2 * 86_400).unwrap();
    assert_eq!(miss_plan_2d["needed"], false);
    let miss_plan_8d = eng.metadata_tmdb_plan("s:20", "pt-BR", 2_000 + 8 * 86_400).unwrap();
    assert_eq!(miss_plan_8d["needed"], true);

    // Gêneros passam a alimentar o resumo e as recomendações mesmo com categorias distintas
    let tmdb_beta = serde_json::json!({
        "id": 556,
        "title": "Filme Beta",
        "overview": "Outro drama",
        "runtime": 95,
        "release_date": "2024-04-01",
        "vote_average": 8.0,
        "genres": [{ "id": 18, "name": "Drama" }],
        "credits": { "cast": [], "crew": [] },
        "videos": { "results": [] }
    })
    .to_string();
    eng.metadata_apply_tmdb("s:20", &tmdb_beta, 1_006).unwrap();
    let tmdb_com = serde_json::json!({
        "id": 557,
        "title": "Comedia Leve",
        "genres": [{ "id": 35, "name": "Comédia" }],
        "credits": { "cast": [], "crew": [] },
        "videos": { "results": [] }
    })
    .to_string();
    eng.metadata_apply_tmdb("s:30", &tmdb_com, 1_007).unwrap();

    eng.toggle_vote("s:10", 1, 1_700_000_000);
    assert!(eng.recommendations_begin(1_020, &[]));
    eng.recommendations_step(0, 10);
    let recs = eng.recommendations_finish();
    let ids: Vec<&str> = recs
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["id"].as_str())
        .collect();
    assert_eq!(ids.first().copied(), Some("s:20"));

    // Exportar e restaurar cache entre sessões
    let exported = eng.metadata_cache_json();
    let mut eng2 = Engine::new();
    eng2.load_xtream("s", "http://tv.test", "u", "p", "vod", &cats, &vods)
        .unwrap();
    assert_eq!(eng2.metadata_load_cache(&exported, 1_030).unwrap(), 3);
    let restored = eng2.metadata_get("s:10", 1_031).unwrap();
    assert_eq!(restored["tmdb_id"], 555);

    // Após 180 dias (6 meses), os dados do TMDb expiram no cache e na importação
    let after_181d = 1_005 + iptv_core::metadata::TMDB_MAX_CACHE_SECS + 1;
    let expired_get = eng2.metadata_get("s:10", after_181d).expect("base do provedor continua");
    assert_eq!(expired_get["origin"], "provider");
    assert!(expired_get["tmdb_id"].is_null());
    let plan_expired = eng2.metadata_tmdb_plan("s:10", "pt-BR", after_181d).unwrap();
    assert_eq!(plan_expired["needed"], true);
    let mut eng3 = Engine::new();
    eng3.load_xtream("s", "http://tv.test", "u", "p", "vod", &cats, &vods).unwrap();
    // das 3 entradas exportadas, só a que tem dados do TMDb vencidos (>180 dias) é descartada na importação
    assert_eq!(eng3.metadata_load_cache(&exported, after_181d).unwrap(), 2);
}

#[test]
fn series_temporada_episodios_e_sinopse_tmdb_wasm() {
    let mut eng = Engine::new();
    let series = serde_json::json!([
        { "series_id": 77, "name": "Serie Teste", "category_id": "1" }
    ])
    .to_string();
    let cats = serde_json::json!([{ "category_id": "1", "category_name": "Drama" }]).to_string();
    eng.load_xtream("s", "http://tv.test", "u", "p", "series", &cats, &series)
        .unwrap();
    let sid = eng.items_page("series", "", 0, 10).unwrap()["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let s_info = serde_json::json!({
        "info": {
            "name": "Serie Teste",
            "plot": "Sinopse base",
            "genre": "Drama",
            "cast": "Ator 1",
            "director": "Dir 1",
            "releaseDate": "2023-09-01",
            "rating": "8.1"
        },
        "episodes": {
            "1": [{ "id": "9001", "episode_num": 1, "title": "Ep 1", "container_extension": "mp4", "info": { "duration_secs": 2400 } }]
        }
    })
    .to_string();
    assert_eq!(eng.load_series_info(&sid, &s_info), Ok(1));

    let tmdb_series = serde_json::json!({
        "id": 999,
        "name": "Serie Teste",
        "genres": [{ "id": 18, "name": "Drama" }],
        "credits": { "cast": [], "crew": [{ "job": "Director", "name": "Dir TMDb" }] },
        "videos": { "results": [{ "site": "YouTube", "type": "Trailer", "key": "serTrail1" }] }
    })
    .to_string();
    eng.metadata_apply_tmdb(&sid, &tmdb_series, 500).unwrap();

    let sp = eng.metadata_season_plan(&sid, 1, "pt-BR", 501);
    assert!(sp.as_deref().unwrap().contains("/tv/999/season/1"));

    let season_json = serde_json::json!({
        "season_number": 1,
        "name": "Temporada 1",
        "overview": "Tudo começa aqui.",
        "episodes": [
            { "episode_number": 1, "name": "Piloto Rico", "overview": "Detalhes do ep 1", "vote_average": 8.9, "still_path": "/st1.jpg", "runtime": 42 }
        ]
    })
    .to_string();
    let updated = eng.metadata_apply_tmdb_season(&sid, &season_json, 502).unwrap();
    let s1 = updated["seasons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["season"] == 1)
        .unwrap();
    assert_eq!(s1["overview"], "Tudo começa aqui.");
    assert_eq!(s1["episodes"][0]["rating"].as_f64().unwrap(), 8.9);
    assert_eq!(
        s1["episodes"][0]["still"],
        "https://image.tmdb.org/t/p/w300/st1.jpg"
    );
    assert!(eng.metadata_season_plan(&sid, 1, "pt-BR", 503).is_none());
}

#[test]
fn metadados_respeitam_modo_infantil_do_perfil() {
    let mut eng = Engine::new();
    let vods = serde_json::json!([
        { "stream_id": 10, "name": "Desenho Livre", "category_id": "1" },
        { "stream_id": 20, "name": "Filme Adulto", "category_id": "2" }
    ])
    .to_string();
    let cats = serde_json::json!([
        { "category_id": "1", "category_name": "Desenhos" },
        { "category_id": "2", "category_name": "Terror" }
    ])
    .to_string();
    eng.load_xtream("s", "http://tv.test", "u", "p", "vod", &cats, &vods)
        .unwrap();

    let kid_cat = eng.categories("vod").unwrap().as_array().unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eng.set_pin("1234", "sal").unwrap();
    eng.add_profile("kids", "Kids").unwrap();
    eng.configure_child("kids", true, "1234").unwrap();
    eng.set_child_grant("kids", "s", "vod", &kid_cat, true, "1234")
        .unwrap();
    eng.select_profile("kids").unwrap();

    assert!(eng.metadata_get("s:10", 1_000).is_some());
    assert!(eng.metadata_tmdb_plan("s:10", "pt-BR", 1_001).is_ok());

    assert!(eng.metadata_get("s:20", 1_000).is_none());
    assert!(eng.metadata_tmdb_plan("s:20", "pt-BR", 1_001).is_err());
    assert!(eng.metadata_apply_tmdb("s:20", r#"{"id":99}"#, 1_002).is_err());
    assert!(eng.load_vod_info("s:20", r#"{"info":{"plot":"x"}}"#, 1_003).is_err());
}

#[test]
fn creditos_de_ator_casam_por_id_ou_titulo_ano_e_respeitam_perfil_infantil() {
    let mut eng = Engine::new();
    let cats = serde_json::json!([{ "category_id": "1", "category_name": "Permitidos" }, { "category_id": "2", "category_name": "Restritos" }]).to_string();
    let vods = serde_json::json!([
        { "stream_id": 10, "name": "Filme Alpha (2024)", "category_id": "1" },
        { "stream_id": 20, "name": "Filme Alpha (2022)", "category_id": "2" },
        { "stream_id": 30, "name": "Outro Nome (2019)", "category_id": "2" }
    ]).to_string();
    eng.load_xtream("s", "http://tv.test", "u", "p", "vod", &cats, &vods).unwrap();
    eng.metadata_apply_tmdb("s:30", &serde_json::json!({"id": 999, "title": "Outro Nome", "release_date": "2019-01-01"}).to_string(), 1).unwrap();
    let credits = serde_json::json!({"cast": [
        {"media_type":"movie", "id":111, "title":"Filme Alpha", "release_date":"2024-01-01"},
        {"media_type":"movie", "id":999, "title":"Nome diferente", "release_date":"2019-01-01"}
    ]}).to_string();
    let matched = eng.actor_credits_match(&credits, 2).unwrap();
    let ids: Vec<_> = matched.as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["s:10", "s:30"]);
    eng.set_pin("1234", "salt").unwrap();
    eng.add_profile("kids", "Kids").unwrap();
    eng.configure_child("kids", true, "1234").unwrap();
    let cat = eng.item("s:10").unwrap()["cat"].as_str().unwrap().to_string();
    eng.set_child_grant("kids", "s", "vod", &cat, true, "1234").unwrap();
    eng.select_profile("kids").unwrap();
    let matched = eng.actor_credits_match(&credits, 2).unwrap();
    assert_eq!(matched.as_array().unwrap().len(), 1);
    assert_eq!(matched[0]["id"], "s:10");
}
