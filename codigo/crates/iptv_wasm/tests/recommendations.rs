// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
    e.toggle_vote(&a, 1, 1_700_000_000);
    assert_eq!(e.toggle_vote(&c, -1, 1_700_000_000), -1);
    let saved = e.user_json();
    e.set_anonymous(true);
    e.cache_record_use(&b, 1001);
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
    e.toggle_vote(&b, 1, 1_700_000_000);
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
fn episodios_nao_expulsam_filmes_de_recommendation_history_e_tem_teto_proprio() {
    let mut text = String::from("#EXTM3U\n");
    for i in 0..5 {
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Filmes\",Filme {i}\nhttp://example.test/movie/m{i}.mp4\n"
        ));
    }
    for i in 1..=2050 {
        let s = ((i - 1) / 100) + 1;
        let ep = ((i - 1) % 100) + 1;
        text.push_str(&format!(
            "#EXTINF:-1 group-title=\"Séries\",Serie S{s:02}E{ep:02}\nhttp://example.test/series/s{s}e{ep}.mp4\n"
        ));
    }
    let mut e = Engine::new();
    e.load_m3u("s", text.as_bytes(), None).unwrap();

    let vods: Vec<String> = e.items_page("vod", "", 0, 10).unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(vods.len(), 5);
    for (idx, v) in vods.iter().enumerate() {
        e.set_progress(v, 100, 100, 10 + idx as i64);
    }

    let series_id = e.items_page("series", "", 0, 10).unwrap()["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let info = e.series_info(&series_id).unwrap();
    let mut ep_ids = Vec::new();
    for season in info["seasons"].as_array().unwrap() {
        for ep in season["episodes"].as_array().unwrap() {
            ep_ids.push(ep["id"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(ep_ids.len(), 2050);
    for (idx, ep_id) in ep_ids.iter().enumerate() {
        e.set_progress(ep_id, 100, 100, 1000 + idx as i64);
    }

    let saved: serde_json::Value = serde_json::from_str(&e.user_json()).unwrap();
    let rec_hist = saved["recommendation_history"].as_object().unwrap();
    let ep_hist = saved["episode_history"].as_object().unwrap();
    for v in &vods {
        assert!(rec_hist.contains_key(v), "filme {v} não deveria ser expulso por episódios");
    }
    assert_eq!(rec_hist.len(), 5);
    assert_eq!(ep_hist.len(), 2000);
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
    e.toggle_vote(&id, 1, 1_700_000_000);
    assert!(e.recommendations_begin(100, &[]));
    assert_eq!(e.recommendations_total(), 2);
    let second = first.replace("FILMES | Ação", "FILMES | Drama");
    e.load_m3u("s", second.as_bytes(), None).unwrap();
    assert!(e.recommendations_begin(101, &[]));
    assert_eq!(e.recommendations_total(), 2);
    e.recommendations_step(0, 2);
    assert_eq!(e.recommendations_finish().as_array().unwrap().len(), 1);
}

// ---------------------------------------------------------------- ponte web 17/12

use serde_json::{json, Value};

const DIA: i64 = 86_400;

fn xtream_filmes(e: &mut Engine, categorias: &[(&str, &str)], filmes: &[(u32, &str, &str)]) {
    let cats: Vec<Value> = categorias
        .iter()
        .map(|(id, nome)| json!({"category_id": id, "category_name": nome}))
        .collect();
    let itens: Vec<Value> = filmes
        .iter()
        .map(|(id, nome, cat)| json!({"stream_id": id, "name": nome, "category_id": cat}))
        .collect();
    e.load_xtream("s", "http://tv.test", "u", "p", "vod", &json!(cats).to_string(), &json!(itens).to_string())
        .unwrap();
}

fn detalhe(diretor: &str, elenco: &str) -> String {
    json!({"info": {"director": diretor, "cast": elenco}}).to_string()
}

fn recomendar(e: &mut Engine, now: i64, assistidos: &[String]) -> Vec<Value> {
    if !e.recommendations_begin(now, assistidos) {
        return Vec::new();
    }
    let total = e.recommendations_total();
    e.recommendations_step(0, total.max(1));
    e.recommendations_finish().as_array().unwrap().clone()
}

fn ids(lista: &[Value]) -> Vec<&str> {
    lista.iter().map(|v| v["id"].as_str().unwrap()).collect()
}

#[test]
fn votos_do_formato_antigo_migram_com_data_e_o_novo_formato_persiste() {
    let mut e = Engine::new();
    e.load_user_json(r#"{"votes":{"x":1,"y":-1}}"#).unwrap();
    assert_eq!(e.stamp_undated_votes(5_000), 2);
    assert_eq!(e.stamp_undated_votes(6_000), 0, "só datou uma vez");
    let salvo: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(salvo["votes"], json!({"x": [1, 5000], "y": [-1, 5000]}));
    let mut outro = Engine::new();
    outro.load_user_json(&e.user_json()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&outro.user_json()).unwrap()["votes"], salvo["votes"]);
}

#[test]
fn voto_novo_grava_a_data_e_o_modo_anonimo_nao_aprende() {
    let mut e = Engine::new();
    xtream_filmes(&mut e, &[("1", "Ação")], &[(1, "A", "1"), (2, "B", "1")]);
    assert_eq!(e.toggle_vote("s:1", 1, 1_000), 1);
    assert_eq!(serde_json::from_str::<Value>(&e.user_json()).unwrap()["votes"]["s:1"], json!([1, 1000]));
    assert_eq!(e.toggle_vote("s:1", -1, 2_000), -1);
    assert_eq!(serde_json::from_str::<Value>(&e.user_json()).unwrap()["votes"]["s:1"], json!([-1, 2000]));
    e.set_anonymous(true);
    let antes = e.user_json();
    let revisao = e.recommendation_revision();
    assert_eq!(e.toggle_vote("s:2", 1, 3_000), 0);
    e.set_recommendation_watched("s:2", true, 3_000);
    assert_eq!(e.user_json(), antes);
    assert_eq!(e.recommendation_revision(), revisao, "nada mudou, nada a recalcular");
    e.set_anonymous(false);
    assert_eq!(e.toggle_vote("s:1", -1, 4_000), 0);
    assert_ne!(e.recommendation_revision(), revisao);
}

#[test]
fn curtida_antiga_pesa_menos_que_o_progresso_recente() {
    let lista = "#EXTM3U\n#EXTINF:-1 group-title=\"Ação\",A1\nhttp://x.test/a1.mp4\n#EXTINF:-1 group-title=\"Ação\",A2\nhttp://x.test/a2.mp4\n#EXTINF:-1 group-title=\"Drama\",D1\nhttp://x.test/d1.mp4\n#EXTINF:-1 group-title=\"Drama\",D2\nhttp://x.test/d2.mp4\n";
    let preparar = |voto_em: i64, progresso_em: i64| {
        let mut e = Engine::new();
        e.load_m3u("s", lista.as_bytes(), None).unwrap();
        let page = e.items_page("vod", "", 0, 10).unwrap();
        let id = |nome: &str| {
            page["items"].as_array().unwrap().iter().find(|i| i["name"] == nome).unwrap()["id"].as_str().unwrap().to_owned()
        };
        e.toggle_vote(&id("A1"), 1, voto_em);
        e.set_progress(&id("D1"), 100, 100, progresso_em);
        e
    };
    let agora = 1_700_000_000;
    let mut e = preparar(agora - 400 * DIA, agora);
    let r = recomendar(&mut e, agora, &[]);
    assert_eq!(r[0]["name"], "D2", "a curtida de mais de um ano quase não conta");
    assert_eq!(r[0]["because"], "D1");
    let mut e = preparar(agora, agora - 400 * DIA);
    let r = recomendar(&mut e, agora, &[]);
    assert_eq!(r[0]["name"], "A2", "o contrário vale: o recente manda");
}

#[test]
fn elenco_e_direcao_dos_detalhes_trazem_candidatos_de_outra_categoria() {
    let mut e = Engine::new();
    xtream_filmes(
        &mut e,
        &[("1", "Ação"), ("2", "Drama"), ("3", "Terror")],
        &[(1, "Visto", "1"), (2, "Outro de Ação", "1"), (3, "Mesmo diretor", "2"), (4, "Sem relação", "2"), (5, "Mesmo ator", "3")],
    );
    e.set_progress("s:1", 100, 100, 1_000);
    // sem detalhes só a categoria do que foi visto entra
    assert_eq!(ids(&recomendar(&mut e, 1_001, &[])), vec!["s:2"]);
    e.load_vod_info("s:1", &detalhe("Maria Diretora", "Ana Atriz, Beto Ator"), 1_000).unwrap();
    e.load_vod_info("s:3", &detalhe("maria diretora", "Fulano"), 1_000).unwrap();
    e.load_vod_info("s:5", &detalhe("Outro", "BETO ATOR"), 1_000).unwrap();
    e.load_vod_info("s:4", &detalhe("Desconhecido", "Ninguém"), 1_000).unwrap();
    let r = recomendar(&mut e, 1_001, &[]);
    let achados = ids(&r);
    assert!(achados.contains(&"s:3"), "diretora em comum: {achados:?}");
    assert!(achados.contains(&"s:5"), "ator em comum, sem acento/caixa: {achados:?}");
    assert!(!achados.contains(&"s:4"));
    assert!(!achados.contains(&"s:1"), "assistido nunca volta");
    assert_eq!(r[0]["because"], "Visto");
}

#[test]
fn detalhes_abertos_no_anonimo_nao_viram_gosto() {
    let mut e = Engine::new();
    xtream_filmes(
        &mut e,
        &[("1", "Ação"), ("2", "Drama")],
        &[(1, "Visto", "1"), (2, "Outro de Ação", "1"), (3, "Mesmo diretor", "2")],
    );
    e.set_progress("s:1", 100, 100, 1_000);
    e.load_vod_info("s:1", &detalhe("Maria Diretora", "Ana"), 1_000).unwrap();
    e.set_anonymous(true);
    e.load_vod_info("s:3", &detalhe("Maria Diretora", "Ana"), 1_000).unwrap();
    assert_eq!(ids(&recomendar(&mut e, 1_001, &[])), vec!["s:2"], "o que se abriu no anônimo não aparece");
    e.set_anonymous(false);
    e.load_vod_info("s:3", &detalhe("Maria Diretora", "Ana"), 1_002).unwrap();
    assert!(ids(&recomendar(&mut e, 1_003, &[])).contains(&"s:3"), "aberto fora do anônimo vale");
}

#[test]
fn categorias_comparam_pelo_nome_exibido_sem_o_prefixo_comum() {
    let mut e = Engine::new();
    // "FILMES" é prefixo comum (3 de 6); "Esportes" aparece uma vez e fica inteiro.
    xtream_filmes(
        &mut e,
        &[("1", "FILMES | Ação"), ("2", "FILMES | Drama"), ("3", "FILMES | Terror"), ("4", "Ação"), ("5", "Esportes: Futebol"), ("6", "Futebol")],
        &[(1, "Visto", "1"), (2, "Mesmo nome sem prefixo", "4"), (3, "Drama", "2"), (4, "Jogo", "6"), (5, "Terror", "3"), (6, "Bola", "5")],
    );
    e.set_progress("s:1", 100, 100, 1_000);
    let r = recomendar(&mut e, 1_001, &[]);
    assert_eq!(ids(&r), vec!["s:2"], "Ação e FILMES | Ação são a mesma categoria");
    // prefixo não comum: "Esportes: Futebol" não é "Futebol"
    let mut e = Engine::new();
    xtream_filmes(
        &mut e,
        &[("1", "FILMES | Ação"), ("2", "FILMES | Drama"), ("3", "FILMES | Terror"), ("5", "Esportes: Futebol"), ("6", "Futebol")],
        &[(1, "Visto", "5"), (2, "Mesmo", "5"), (3, "Outro nome", "6"), (4, "A", "1"), (5, "B", "2"), (6, "C", "3")],
    );
    e.set_progress("s:1", 100, 100, 1_000);
    assert_eq!(ids(&recomendar(&mut e, 1_001, &[])), vec!["s:2"]);
}

fn serie_xtream(e: &mut Engine, com_episodios: bool) -> Vec<String> {
    let cats = json!([{"category_id": "1", "category_name": "Drama"}]).to_string();
    let series = json!([
        {"series_id": 10, "name": "Vista", "category_id": "1"},
        {"series_id": 11, "name": "Parecida", "category_id": "1"},
        {"series_id": 12, "name": "Outra", "category_id": "1"}
    ])
    .to_string();
    e.load_xtream("s", "http://tv.test", "u", "p", "series", &cats, &series).unwrap();
    if com_episodios {
        let info = json!({
            "info": {"name": "Vista"},
            "episodes": {"1": [
                {"id": "1", "episode_num": 1, "title": "E1", "container_extension": "mp4"},
                {"id": "2", "episode_num": 2, "title": "E2", "container_extension": "mp4"},
                {"id": "3", "episode_num": 3, "title": "E3", "container_extension": "mp4"},
                {"id": "4", "episode_num": 4, "title": "E4", "container_extension": "mp4"}
            ]}
        })
        .to_string();
        assert_eq!(e.load_series_info("s:10", &info), Ok(4));
    }
    (1..=4).map(|n| format!("ep:s:10:{n}")).collect()
}

#[test]
fn episodios_somam_no_progresso_da_serie_e_a_serie_vista_sai() {
    let mut e = Engine::new();
    let eps = serie_xtream(&mut e, true);
    // dois de quatro episódios concluídos (marcados) alimentam o perfil da série
    let r = recomendar(&mut e, 2_000, &[eps[0].clone(), eps[1].clone()]);
    let achados = ids(&r);
    assert!(achados.contains(&"s:11") && achados.contains(&"s:12"), "{achados:?}");
    assert_eq!(r[0]["because"], "Vista");
    assert!(!achados.contains(&"s:10"), "a própria série é o sinal");
    // um filme/série vizinho assistido faz a série de episódios virar candidata, até concluí-la
    e.set_progress("s:11", 100, 100, 1_000);
    e.set_progress(&eps[2], 100, 100, 1_000);
    e.set_progress(&eps[3], 30, 100, 1_000);
    let parcial = recomendar(&mut e, 2_000, &[eps[0].clone(), eps[1].clone()]);
    assert!(ids(&parcial).contains(&"s:12"), "{:?}", ids(&parcial));
    e.set_progress(&eps[3], 100, 100, 1_000);
    let r = recomendar(&mut e, 2_000, &eps);
    assert!(!ids(&r).contains(&"s:10"), "série concluída por episódios sai: {:?}", ids(&r));
}

#[test]
fn sem_a_lista_de_episodios_um_episodio_nao_conclui_a_serie() {
    let mut e = Engine::new();
    let eps = serie_xtream(&mut e, false);
    let r = recomendar(&mut e, 2_000, std::slice::from_ref(&eps[0]));
    // a série vista só em parte continua perfilando e as outras são sugeridas
    assert_eq!(ids(&r), vec!["s:11", "s:12"]);
}

#[test]
fn assistidos_e_votos_negativos_nunca_voltam_alem_do_limite_de_sinais() {
    let mut e = Engine::new();
    let mut lista = String::from("#EXTM3U\n");
    for i in 0..300 {
        lista.push_str(&format!("#EXTINF:-1 group-title=\"Ação\",F{i:03}\nhttp://x.test/f{i}.mp4\n"));
    }
    e.load_m3u("s", lista.as_bytes(), None).unwrap();
    let page = e.items_page("vod", "", 0, 300).unwrap();
    let todos: Vec<String> = page["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect();
    for id in &todos[..280] {
        e.set_progress(id, 100, 100, 1_000);
    }
    e.toggle_vote(&todos[280], -1, 1_000);
    e.toggle_vote(&todos[281], 1, 1_000);
    let r = recomendar(&mut e, 1_001, &[]);
    let achados = ids(&r);
    assert!(!achados.is_empty());
    assert!(achados.iter().all(|id| todos[282..].iter().any(|t| t == id)), "só os não vistos: {achados:?}");
}

#[test]
fn recomendacao_do_perfil_infantil_respeita_o_acesso() {
    let mut e = Engine::new();
    xtream_filmes(
        &mut e,
        &[("1", "Desenhos"), ("2", "Terror")],
        &[(1, "Visto", "1"), (2, "Outro desenho", "1"), (3, "Filme adulto", "2")],
    );
    e.set_pin("1234", "sal").unwrap();
    e.add_profile("kids", "Kids").unwrap();
    e.configure_child("kids", true, "1234").unwrap();
    let cat = e.categories("vod").unwrap().as_array().unwrap().iter().find(|c| c["name"] == "Desenhos").unwrap()["id"].as_str().unwrap().to_owned();
    e.set_child_grant("kids", "s", "vod", &cat, true, "1234").unwrap();
    e.select_profile("kids").unwrap();
    e.set_progress("s:1", 100, 100, 1_000);
    e.load_vod_info("s:1", &detalhe("D", "A"), 1_000).unwrap();
    e.load_vod_info("s:2", &detalhe("D", "A"), 1_000).unwrap();
    assert_eq!(ids(&recomendar(&mut e, 1_001, &[])), vec!["s:2"]);
}

#[test]
fn votos_antigos_de_outros_perfis_migram_com_data_em_profile_data() {
    let mut e = Engine::new();
    e.load_user_json(
        r#"{"votes":{"x":1},"profile_data":{"ana":{"votes":{"a":1,"b":-1}},"bia":{"votes":{"c":[1,777]}}}}"#,
    )
    .unwrap();
    // x (perfil ativo) + a, b (ana, formato antigo); c já tem data
    assert_eq!(e.stamp_undated_votes(5_000), 3);
    assert_eq!(e.stamp_undated_votes(6_000), 0, "só datou uma vez");
    let salvo: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(salvo["votes"], json!({"x": [1, 5000]}));
    assert_eq!(salvo["profile_data"]["ana"]["votes"], json!({"a": [1, 5000], "b": [-1, 5000]}));
    assert_eq!(salvo["profile_data"]["bia"]["votes"], json!({"c": [1, 777]}), "voto com data não muda");
    let mut outro = Engine::new();
    outro.load_user_json(&e.user_json()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&outro.user_json()).unwrap()["profile_data"], salvo["profile_data"]);
}

#[test]
fn deslike_numa_versao_exclui_as_outras_versoes_do_titulo() {
    let lista = |host: &str, extra: &str| {
        format!("#EXTM3U\n#EXTINF:-1 group-title=\"F\",Arvore (2020) HD\nhttp://{host}/movie/arvore.mp4\n#EXTINF:-1 group-title=\"F\",Floresta (2019)\nhttp://{host}/movie/floresta.mp4\n{extra}")
    };
    let gosto = "#EXTINF:-1 group-title=\"F\",Alfa (2018)
http://x.test/movie/alfa.mp4
#EXTINF:-1 group-title=\"F\",Beta (2017)
http://x.test/movie/beta.mp4
#EXTINF:-1 group-title=\"F\",Gama (2016)
http://x.test/movie/gama.mp4
";
    let preparar = || {
        let mut e = Engine::new();
        e.load_m3u("a", lista("x.test", gosto).as_bytes(), None).unwrap();
        e.load_m3u("b", lista("y.test", "").as_bytes(), None).unwrap();
        while !e.prepare_access_step(256) {}
        e
    };
    let id_de = |e: &Engine, nome: &str| {
        e.items_page("vod", "", 0, 10).unwrap()["items"].as_array().unwrap().iter().find(|i| i["name"].as_str().unwrap().starts_with(nome)).unwrap()["id"].as_str().unwrap().to_owned()
    };
    let recomendar = |e: &mut Engine| {
        e.recommendations_begin(2_000, &[]);
        let total = e.recommendations_total();
        e.recommendations_step(0, total.max(1));
        e.recommendations_finish().as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    // controle: sem o 👎 a árvore aparece entre as recomendações
    let mut e = preparar();
    for nome in ["Alfa", "Beta", "Gama"] {
        let gosto_id = id_de(&e, nome);
        e.toggle_vote(&gosto_id, 1, 1_000);
    }
    assert!(recomendar(&mut e).iter().any(|n| n.starts_with("Arvore")));
    // 👎 numa versão (lista a): nenhuma versão da árvore volta, nem a da lista b
    let arvore = id_de(&e, "Arvore");
    let versoes = e.versions(&arvore).unwrap();
    assert_eq!(versoes.as_array().unwrap().len(), 2);
    let da_lista_a = versoes.as_array().unwrap().iter().find(|v| v["source"] == "a").unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(e.toggle_vote(&da_lista_a, -1, 1_500), -1);
    let nomes = recomendar(&mut e);
    assert!(!nomes.iter().any(|n| n.starts_with("Arvore")), "{nomes:?}");
    assert!(nomes.iter().any(|n| n.starts_with("Floresta")), "o resto continua: {nomes:?}");
}
