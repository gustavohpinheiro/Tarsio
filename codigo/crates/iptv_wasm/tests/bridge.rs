// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes nativos da lógica da ponte (o mesmo código roda em wasm32).

use iptv_wasm::engine::Engine;
use serde_json::{json, Value};

#[test]
fn perfil_padrao_usa_idioma_sem_renomear_existente() {
    let mut e = Engine::new();
    e.dispatch(r#"{"type":"set_language","lang":"en"}"#).unwrap();
    assert_eq!(e.profiles()["profiles"][0]["name"], "Default");
    e.rename_profile("default", "Minha conta").unwrap();
    e.dispatch(r#"{"type":"set_language","lang":"es"}"#).unwrap();
    assert_eq!(e.profiles()["profiles"][0]["name"], "Minha conta");
}

#[test]
fn pin_bloqueia_tentativas_e_persiste() {
    let mut e = loaded();
    e.set_pin("1234", "sal").unwrap();
    for _ in 0..5 { assert!(!e.unlock("0000")); }
    assert!(!e.unlock("1234"));
    let saved = e.user_json();
    let mut restored = loaded();
    restored.load_user_json(&saved).unwrap();
    assert!(!restored.unlock("1234"));
}

#[test]
fn tentativa_direta_na_lista_branca_tambem_obedece_bloqueio() {
    let mut e = loaded();
    e.set_pin("1234", "sal").unwrap();
    e.add_profile("kid", "Criança").unwrap();
    e.configure_child("kid", true, "1234").unwrap();
    for _ in 0..5 { assert!(e.set_child_grant("kid", "s1", "live", "cat", true, "0000").is_err()); }
    assert!(e.set_child_grant("kid", "s1", "live", "cat", true, "1234").is_err());
}

#[test]
fn perfil_infantil_exige_pin_para_acoes_sensiveis() {
    let mut e = loaded();
    e.set_pin("1234", "sal").unwrap();
    e.add_profile("kid", "Criança").unwrap();
    e.configure_child("kid", true, "1234").unwrap();
    e.select_profile("kid").unwrap();
    assert!(e.rename_profile("default", "Alterado").is_err());
    assert!(e.remove_profile("default").is_err());
    assert!(e.dispatch(r#"{"type":"remove_source","id":"s1"}"#).is_err());
    assert!(e.dispatch(r#"{"type":"import_config","json":"{}"}"#).is_err());
    assert!(e.dispatch(r#"{"type":"navigate","screen":"settings"}"#).is_err());
    assert!(e.unlock("1234"));
    assert!(e.rename_profile("default", "Alterado").is_ok());
    e.dispatch(r#"{"type":"navigate","screen":"settings"}"#).unwrap();
    e.lock_now();
    assert_eq!(e.snapshot()["screen"], "home");
}

#[test]
fn versoes_exigem_ano_e_escolha_e_por_perfil() {
    let mut e = Engine::new();
    let playlist = b"#EXTM3U\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2020) HD\nhttp://x/movie/a.mp4\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2020) DUB\nhttp://x/movie/b.mp4\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2021) HD\nhttp://x/movie/c.mp4\n";
    e.load_m3u("s", playlist, None).unwrap();
    while !e.prepare_access_step(256) {}
    let first_page = page(&e, "vod", "", 0, 10);
    assert_eq!(first_page["total"], 2);
    let first = first_page["items"][0]["id"].as_str().unwrap();
    let versions = e.versions(first).unwrap();
    assert_eq!(versions.as_array().unwrap().len(), 2);
    let other = versions[1]["id"].as_str().unwrap();
    e.choose_version(other).unwrap();
    assert_eq!(page(&e, "vod", "", 0, 10)["items"][0]["id"], other);
    let saved = e.user_json();
    let mut restored = Engine::new();
    restored.load_user_json(&saved).unwrap();
    restored.load_m3u("s", playlist, None).unwrap();
    while !restored.prepare_access_step(256) {}
    assert_eq!(page(&restored, "vod", "", 0, 10)["items"][0]["id"], other);
    e.add_profile("p", "Pessoa").unwrap();
    e.select_profile("p").unwrap();
    assert_eq!(page(&e, "vod", "", 0, 10)["items"][0]["id"], first);
}

#[test]
fn titulo_igual_em_duas_listas_vira_um_objeto_com_favorito_e_voto_compartilhados() {
    let mut e = Engine::new();
    let list = |u: &str| format!("#EXTM3U
#EXTINF:-1 group-title=\"F\",Arvore (2020) HD
{u}
#EXTINF:-1 group-title=\"F\",Outro (2019)
{u}2
");
    e.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();
    while !e.prepare_access_step(256) {}
    // 4 itens, 2 objetos
    assert_eq!(page(&e, "vod", "", 0, 10)["total"], 2);
    let item = page(&e, "vod", "", 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    let versions = e.versions(&item).unwrap();
    let ids: Vec<String> = versions.as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 2);
    let sources: Vec<&str> = versions.as_array().unwrap().iter().map(|v| v["source"].as_str().unwrap()).collect();
    assert!(sources.contains(&"a") && sources.contains(&"b"));
    // favorito e voto gravados numa fonte valem para a outra; desfazer limpa as duas
    assert!(e.toggle_favorite(&ids[0]));
    assert_eq!(e.toggle_vote(&ids[0], 1, 1_700_000_000), 1);
    assert_eq!(e.vote(&ids[1]), 1);
    assert!(!e.toggle_favorite(&ids[1]));
    assert_eq!(e.favorites(10)["items"].as_array().map_or(0, |v| v.len()), 0);
    assert_eq!(e.toggle_vote(&ids[1], 1, 1_700_000_000), 0);
    assert_eq!(e.vote(&ids[0]), 0);
    // desligar uma lista tira a fonte do objeto sem apagar o catálogo
    e.set_source_enabled("b", false).unwrap();
    while !e.prepare_access_step(256) {}
    assert_eq!(page(&e, "vod", "", 0, 10)["total"], 2);
    assert_eq!(e.versions(&item).unwrap().as_array().unwrap().len(), 1);
    assert_eq!(e.source_counts("b")["vod"], 2);
}

#[test]
fn continuar_assistindo_e_irmas_valem_pelo_objeto_igual_ao_nativo() {
    let mut e = Engine::new();
    let list = |u: &str| format!("#EXTM3U\n#EXTINF:-1 group-title=\"F\",Arvore (2020) HD\n{u}\n#EXTINF:-1 group-title=\"F\",Outro (2019)\n{u}2\n");
    e.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();
    while !e.prepare_access_step(256) {}
    let first = page(&e, "vod", "", 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    let versions = e.versions(&first).unwrap();
    let pick = |s: &str| versions.as_array().unwrap().iter().find(|v| v["source"] == s).unwrap()["id"].as_str().unwrap().to_string();
    let (a, b) = (pick("a"), pick("b"));
    // irmãs: as outras versões, sem o próprio id; "Outro" tem versões também (mesma chave nas duas listas)
    assert_eq!(e.version_siblings_of(&a), vec![b.clone()]);
    assert_eq!(e.version_siblings_of(&b), vec![a.clone()]);
    assert!(e.version_siblings_of("nao-existe").is_empty());
    // 100 s na versão da lista A; depois 250 s na da B: o título aparece uma vez, com a mais recente
    e.set_progress(&a, 100, 600, 1000);
    assert_eq!(e.continue_watching(10).as_array().unwrap().len(), 1);
    e.set_progress(&b, 250, 600, 2000);
    let cont = e.continue_watching(10);
    assert_eq!(cont.as_array().unwrap().len(), 1, "sem duplicar o título: {cont}");
    assert_eq!(cont[0]["id"], b.as_str());
    // concluir uma versão depois tira o título da lista; assistir de novo (depois) o devolve
    e.set_progress(&a, 590, 600, 3000);
    assert!(e.continue_watching(10).as_array().unwrap().is_empty());
    e.set_progress(&b, 300, 600, 4000);
    let cont = e.continue_watching(10);
    assert_eq!(cont.as_array().unwrap().len(), 1);
    assert_eq!(cont[0]["id"], b.as_str());
    // desligar uma lista tira a versão dela das irmãs
    e.set_source_enabled("b", false).unwrap();
    assert!(e.version_siblings_of(&a).is_empty());
}

#[test]
fn favorito_e_voto_nao_montam_versoes_sincronamente_e_unificam_ao_concluir() {
    let mut e = Engine::new();
    let list = |u: &str| format!("#EXTM3U
#EXTINF:-1 group-title=\"F\",Arvore (2020) HD
{u}
");
    e.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();
    let raw = page(&e, "vod", "", 0, 10);
    let ids: Vec<String> = raw["items"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_string()).collect();
    assert!(!e.versions_ready());

    // Antes de `prepare_access_step`, favorito/voto/versions/items_page/recomendações valem só para o próprio id e não travam montando o índice
    assert_eq!(e.versions(&ids[0]).unwrap().as_array().unwrap().len(), 1);
    assert!(!e.versions_ready(), "versions() antes do índice pronto não pode montar versões sincronamente");
    assert_eq!(e.toggle_vote(&ids[0], 1, 1_700_000_000), 1);
    assert_eq!(e.vote(&ids[0]), 1);
    assert_eq!(e.vote(&ids[1]), 0);
    assert!(e.toggle_favorite(&ids[0]));
    let page_with_fav = page(&e, "vod", "", 0, 10);
    assert_eq!(page_with_fav["total"], 2);
    assert_eq!(page_with_fav["items"][0]["fav"], true);
    assert_eq!(page_with_fav["items"][1]["fav"], false);
    let _ = e.recommendations_begin(1_700_000_000, &[]);
    assert!(!e.versions_ready(), "favorito/voto/items_page/recomendacoes não podem montar o índice sincronamente");

    while !e.prepare_access_step(256) {}
    assert!(e.versions_ready());
    assert_eq!(e.versions(&ids[0]).unwrap().as_array().unwrap().len(), 2);
    assert_eq!(e.vote(&ids[1]), 1);
    assert_eq!(e.item(&ids[1]).unwrap()["fav"], true);
    assert_eq!(e.toggle_vote(&ids[1], 1, 1_700_000_000), 0);
    assert_eq!(e.vote(&ids[0]), 0);
    assert!(!e.toggle_favorite(&ids[1]), "desfavoritar pela outra fonte desfaz o objeto após versions_ready");

    // Se as duas cópias já estiverem favoritadas/votadas e uma for desfeita ANTES de `versions_ready`, a estrela/voto não voltam depois
    let mut e2 = Engine::new();
    e2.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e2.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();
    assert!(e2.toggle_favorite(&ids[0]));
    assert!(e2.toggle_favorite(&ids[1]));
    assert_eq!(e2.toggle_vote(&ids[0], 1, 1_700_000_000), 1);
    // Muda o voto pela outra cópia antes de `versions_ready`: o voto da primeira cópia sai junto (não conflita depois)
    assert_eq!(e2.toggle_vote(&ids[1], -1, 1_700_000_050), -1);
    // Recarrega sem índice pronto, desfaz favorito em ids[0] e voto em ids[1] e só então conclui prepare_access_step
    let saved = e2.user_json();
    let mut e3 = Engine::new();
    e3.load_user_json(&saved).unwrap();
    e3.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e3.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();
    assert!(!e3.versions_ready());
    assert!(!e3.toggle_favorite(&ids[0]));
    assert_eq!(e3.toggle_vote(&ids[1], -1, 1_700_000_100), 0);
    assert!(!e3.versions_ready());
    while !e3.prepare_access_step(256) {}
    assert_eq!(e3.item(&ids[0]).unwrap()["fav"], false, "estrela não pode voltar após versions_ready");
    assert_eq!(e3.item(&ids[1]).unwrap()["fav"], false, "estrela não pode ficar na irmã");
    assert_eq!(e3.vote(&ids[0]), 0);
    assert_eq!(e3.vote(&ids[1]), 0);
}

#[test]
fn favorito_e_voto_antes_do_indice_pronto_tambem_limpam_irma_em_categoria_bloqueada_por_pin() {
    let mut e = Engine::new();
    let list_a = b"#EXTM3U\n#EXTINF:-1 group-title=\"Restritos\",Arvore (2020) HD\nhttp://x/movie/a.mp4\n";
    let list_b = b"#EXTM3U\n#EXTINF:-1 group-title=\"Abertos\",Arvore (2020) DUB\nhttp://y/movie/b.mp4\n";
    e.load_m3u("a", list_a, None).unwrap();
    e.load_m3u("b", list_b, None).unwrap();
    e.set_pin("1234", "").unwrap();
    let cats = e.categories("vod").unwrap();
    let cat_rest = cats.as_array().unwrap().iter().find(|c| c["name"] == "Restritos").unwrap()["id"].as_str().unwrap().to_string();
    let cat_ab = cats.as_array().unwrap().iter().find(|c| c["name"] == "Abertos").unwrap()["id"].as_str().unwrap().to_string();
    let id_a = page(&e, "vod", &cat_rest, 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    let id_b = page(&e, "vod", &cat_ab, 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    e.set_category_locked(&cat_rest, true);
    assert!(e.unlock("1234"));
    assert!(e.toggle_favorite(&id_a));
    assert!(e.toggle_favorite(&id_b));
    assert_eq!(e.toggle_vote(&id_a, 1, 1_700_000_000), 1);

    // Reinicia com sessão travada (antes de versions_ready) e desfaz/muda pela cópia visível
    let saved = e.user_json();
    let mut e2 = Engine::new();
    e2.load_user_json(&saved).unwrap();
    e2.load_m3u("a", list_a, None).unwrap();
    e2.load_m3u("b", list_b, None).unwrap();
    assert!(!e2.versions_ready());
    assert!(!e2.toggle_favorite(&id_b));
    assert_eq!(e2.toggle_vote(&id_b, -1, 1_700_000_050), -1);
    while !e2.prepare_access_step(256) {}
    assert!(e2.unlock("1234"));
    assert_eq!(e2.item(&id_a).unwrap()["fav"], false, "irmã bloqueada não pode manter favorito antigo");
    assert_eq!(e2.item(&id_b).unwrap()["fav"], false);
    assert_eq!(e2.vote(&id_a), -1, "voto da irmã bloqueada precisa acompanhar antes do índice pronto");
}

#[test]
fn fontes_podem_ser_desligadas_sem_perder_catalogo() {
    let mut e = Engine::new();
    e.load_m3u("a", b"#EXTM3U\n#EXTINF:-1 group-title=\"G\",Canal A\nhttp://x/a.ts\n", None).unwrap();
    e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1 group-title=\"G\",Canal B\nhttp://x/b.ts\n", None).unwrap();
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 2);
    e.use_only_source("a").unwrap();
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 1);
    assert_eq!(e.source_counts("b")["live"], 1);
    let saved = e.user_json();
    e.load_user_json(&saved).unwrap();
    assert!(!e.source_enabled("b"));
    e.enable_all_sources().unwrap();
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 2);
}

#[test]
fn numero_duplicado_ignora_primeira_fonte_desligada() {
    let mut e = Engine::new();
    e.load_m3u("a", b"#EXTM3U\n#EXTINF:-1 tvg-chno=\"5\",Canal A\nhttp://x/a.ts\n", None).unwrap();
    e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1 tvg-chno=\"5\",Canal B\nhttp://x/b.ts\n", None).unwrap();
    e.use_only_source("b").unwrap();
    assert_eq!(e.channel_by_number(5).unwrap()["name"], "Canal B");
}

#[test]
fn categorias_em_lote_ocultam_so_a_fonte_e_persistem() {
    let mut e = loaded();
    let cats = e.organize_categories("s1", "live", true).unwrap();
    let id = cats[0]["id"].as_str().unwrap().to_string();
    let before = page(&e, "live", "", 0, 20)["total"].as_u64().unwrap();
    e.organize_categories_batch("s1", "live", std::slice::from_ref(&id), "hide").unwrap();
    assert!(page(&e, "live", "", 0, 20)["total"].as_u64().unwrap() < before);
    assert!(e.organize_categories("s1", "live", true).unwrap().as_array().unwrap().iter().any(|c| c["id"] == id && c["hidden"] == true));
    let saved = e.user_json();
    e.load_user_json(&saved).unwrap();
    assert!(page(&e, "live", "", 0, 20)["total"].as_u64().unwrap() < before);
    e.organize_categories_batch("s1", "live", &[id], "show").unwrap();
    assert_eq!(page(&e, "live", "", 0, 20)["total"], before);
}

#[test]
fn perfis_migram_dados_e_isolam_favoritos_e_progresso() {
    let mut e = Engine::new();
    e.load_user_json(r#"{"version":1,"favorites":["filme"],"progress":{"filme":[40,100,1]},"votes":{"filme":1}}"#).unwrap();
    e.add_profile("ana", "Ana").unwrap();
    e.select_profile("ana").unwrap();
    let ana: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(ana["favorites"], json!([]));
    assert_eq!(ana["progress"], json!({}));
    assert_eq!(ana["votes"], json!({}));
    e.toggle_favorite("outro");
    let saved = e.user_json();
    let mut restored = Engine::new();
    restored.load_user_json(&saved).unwrap();
    restored.select_profile("default").unwrap();
    let original: Value = serde_json::from_str(&restored.user_json()).unwrap();
    assert_eq!(original["favorites"], json!(["filme"]));
    assert_eq!(original["progress"]["filme"], json!([40, 100, 1]));
    assert_eq!(original["votes"]["filme"], json!([1, 0]), "formato antigo lido; sem data até a migração");
    restored.select_profile("ana").unwrap();
    assert_eq!(serde_json::from_str::<Value>(&restored.user_json()).unwrap()["favorites"], json!(["outro"]));
}

#[test]
fn pastas_e_lote_de_favoritos_sao_isolados_por_perfil() {
    let mut e = loaded();
    let ids: Vec<String> = page(&e, "live", "", 0, 2)["items"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_string()).collect();
    e.set_favorites_batch(&ids, true).unwrap();
    e.favorite_folder_create("a", "Casa").unwrap();
    e.favorite_folder_create("b", "Viagem").unwrap();
    e.favorite_folder_transfer(None, "a", &ids, false).unwrap();
    e.favorite_folder_transfer(Some("a"), "b", &ids[..1], true).unwrap();
    assert_eq!(e.favorite_folder_items("a").unwrap().as_array().unwrap().len(), 1);
    assert_eq!(e.favorite_folder_items("b").unwrap().as_array().unwrap().len(), 1);
    e.set_favorites_batch(&ids[..1], false).unwrap();
    assert!(e.favorite_folder_items("b").unwrap().as_array().unwrap().is_empty());
    e.add_profile("ana", "Ana").unwrap();
    e.select_profile("ana").unwrap();
    assert_eq!(e.favorite_folders(), json!([]));
    e.select_profile("default").unwrap();
    assert_eq!(e.favorite_folders().as_array().unwrap().len(), 2);
}

#[test]
fn favoritos_e_pastas_religam_por_identidade_apos_mudar_url() {
    let old = "#EXTM3U\n#EXTINF:-1 group-title=\"Filmes\",Filme Árvore\nhttp://a/movie/1.mp4\n#EXTINF:-1 tvg-id=\"canal.x\" group-title=\"Canais\",Canal\nhttp://a/live/1.ts\n";
    let mut e = Engine::new();
    e.load_m3u("s", old.as_bytes(), None).unwrap();
    let movie = page(&e, "vod", "", 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    let live = page(&e, "live", "", 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    let ids = vec![movie, live];
    e.set_favorites_batch(&ids, true).unwrap();
    e.favorite_folder_create("f", "Casa").unwrap();
    e.favorite_folder_transfer(None, "f", &ids, false).unwrap();
    e.load_m3u_begin("s", None, 64).unwrap();
    e.load_m3u_push(old.replace("http://a/", "http://b/").as_bytes()).unwrap();
    e.load_m3u_prepare().unwrap();
    assert!(e.parsed_cache_index_begin().unwrap());
    while !e.parsed_cache_index_step(1).unwrap() {}
    e.parsed_cache_commit_indexed().unwrap();
    while !e.retired_cleanup_step(1) {}
    assert_eq!(e.favorites(10).as_array().unwrap().len(), 2);
    assert_eq!(e.favorite_folder_items("f").unwrap().as_array().unwrap().len(), 2);
    assert!(e.favorite_folder_items("f").unwrap().as_array().unwrap().iter().all(|v| !ids.contains(&v["id"].as_str().unwrap().to_string())));
}

#[test]
fn favorito_ambiguo_nao_e_religado_ao_primeiro_candidato() {
    let old = "#EXTM3U\n#EXTINF:-1 tvg-id=\"x\" group-title=\"G\",Canal\nhttp://a/1.ts\n";
    let new = "#EXTM3U\n#EXTINF:-1 tvg-id=\"x\" group-title=\"G\",Canal A\nhttp://b/1.ts\n#EXTINF:-1 tvg-id=\"x\" group-title=\"G\",Canal B\nhttp://b/2.ts\n";
    let mut e = Engine::new();
    e.load_m3u("s", old.as_bytes(), None).unwrap();
    let id = page(&e, "live", "", 0, 1)["items"][0]["id"].as_str().unwrap().to_string();
    e.toggle_favorite(&id);
    e.load_m3u("s", new.as_bytes(), None).unwrap();
    assert_eq!(e.favorites(10), json!([]));
    let saved: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(saved["favorites"], json!([id]));
}

const M3U: &str = "#EXTM3U url-tvg=\"http://epg.example/guide.xml\"\n\
#EXTINF:-1 tvg-id=\"aurora.br\" tvg-chno=\"5\" group-title=\"Abertos\" catchup=\"append\" catchup-days=\"3\" catchup-source=\"?utc={utc}\",Canal Cinco\n\
http://srv.example/live/5.m3u8\n\
#EXTINF:-1 tvg-id=\"news.br\" group-title=\"Notícias\",Canal Notícias\n\
http://srv.example/live/6.m3u8\n\
#EXTINF:-1 group-title=\"Notícias\",Canal Sem Numero\n\
http://srv.example/live/7.m3u8\n\
#EXTINF:-1 tvg-logo=\"http://img/x.jpg\" group-title=\"Ação\",Filme Teste\n\
http://srv.example/movie/u/p/10.mp4\n";

const XMLTV: &str = r#"<?xml version="1.0"?><tv>
<channel id="aurora.br"><display-name>Canal Cinco</display-name></channel>
<channel id="news.br"><display-name>Canal Noticias</display-name></channel>
<programme start="20250101100000 +0000" stop="20250101110000 +0000" channel="aurora.br"><title>Jornal</title><desc>Resumo</desc></programme>
<programme start="20250101110000 +0000" stop="20250101120000 +0000" channel="aurora.br"><title>Novela</title></programme>
</tv>"#;

fn page(e: &Engine, kind: &str, cat: &str, off: usize, lim: usize) -> Value {
    e.items_page(kind, cat, off, lim).unwrap()
}

fn loaded() -> Engine {
    let mut e = Engine::new();
    e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    e
}

fn id_of_number(e: &Engine, n: u32) -> String {
    e.channel_by_number(n).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

#[test]
fn previa_de_filmes_permite_pagina_detalhe_busca_e_reproducao_antes_do_commit() {
    let original = loaded();
    let payload = original.parsed_cache_page("s1", "vod", 0, 64).unwrap().to_string();
    let mut restored = Engine::new();
    restored.parsed_cache_begin("s1").unwrap();
    restored.parsed_cache_reserve("vod", 1).unwrap();
    assert!(restored.parsed_cache_reserve("vod", 5_000_001).is_err());
    assert!(restored.parsed_cache_reserve("desconhecido", 1).is_err());
    for kind in ["meta_live", "meta_vod", "meta_series"] {
        let metadata = original.parsed_cache_page("s1", kind, 0, 64).unwrap().to_string();
        restored.parsed_cache_push(kind, &metadata).unwrap();
    }
    restored.parsed_cache_push("vod", &payload).unwrap();
    let preview = page(&restored, "vod", "", 0, 10);
    assert_eq!(preview["total"], 1);
    assert_eq!(preview["items"][0], page(&original, "vod", "", 0, 10)["items"][0]);
    assert_eq!(restored.categories("vod").unwrap(), original.categories("vod").unwrap());
    let id = preview["items"][0]["id"].as_str().unwrap();
    assert_eq!(restored.vod_info(id), original.vod_info(id));
    assert_eq!(restored.playback_request(id).unwrap(), original.playback_request(id).unwrap());
    assert_eq!(restored.search("filme", 10)[0]["id"], id);
    assert!(restored.toggle_favorite(id));
    assert_eq!(page(&restored, "vod", "__fav", 0, 10)["total"], 1);
    restored.abort_source_staging();
    assert_eq!(restored.counts()["vod"], 0);
    assert!(restored.item(id).is_none());
}

#[test]
fn previa_de_canais_e_series_antes_do_commit() {
    let playlist = format!("{M3U}#EXTINF:-1 group-title=\"Séries\",Casa Grande S01E01\nhttp://h/series/u/p/1.mkv\n");
    let mut original = Engine::new();
    original.load_m3u("s1", playlist.as_bytes(), None).unwrap();
    let mut restored = Engine::new();
    restored.parsed_cache_begin("s1").unwrap();
    for kind in ["meta_live", "meta_vod", "meta_series"] {
        let payload = original.parsed_cache_page("s1", kind, 0, 64).unwrap().to_string();
        restored.parsed_cache_push(kind, &payload).unwrap();
    }
    for kind in ["live", "series"] {
        let payload = original.parsed_cache_page("s1", kind, 0, 64).unwrap().to_string();
        restored.parsed_cache_push(kind, &payload).unwrap();
        let p = page(&restored, kind, "", 0, 10);
        assert!(p["total"].as_u64().unwrap() > 0);
        let id = p["items"][0]["id"].as_str().unwrap();
        assert_eq!(restored.item(id).unwrap()["id"], id);
        assert!(!restored.categories(kind).unwrap().as_array().unwrap().is_empty());
        if kind == "live" {
            assert_eq!(restored.playback_request(id).unwrap()["live"], true);
            assert!(restored.channel_by_number(5).is_some());
        } else {
            assert_eq!(restored.series_info(id).unwrap()["loaded"], false);
        }
        assert!(restored.toggle_favorite(id));
        assert_eq!(page(&restored, kind, "__fav", 0, 10)["total"], 1);
    }
    assert_eq!(restored.search("Casa", 10)[0]["kind"], "series");
    restored.abort_source_staging();
    assert_eq!(restored.counts()["live"], 0);
    assert_eq!(restored.counts()["series"], 0);
}

#[test]
fn inicio_por_ids_respeita_bloqueio_e_funciona_antes_do_catalogo() {
    let mut original = loaded();
    let item = page(&original, "vod", "", 0, 1)["items"][0].clone();
    let id = item["id"].as_str().unwrap();
    let category = item["cat"].as_str().unwrap();
    assert!(original.toggle_favorite(id));
    assert!(original.cache_recommendations_set(vec![id.into()]));
    let data = original.cache_home_page("s1", &[]).to_string();
    let mut restored = Engine::new();
    restored.load_user_json(&original.user_json()).unwrap();
    assert_eq!(restored.cache_home_load("s1", &data).unwrap(), 1);
    assert_eq!(restored.item(id).unwrap()["id"], id);
    assert_eq!(restored.favorites(12)[0]["id"], id);
    assert_eq!(restored.cache_recommendations()[0]["id"], id);
    assert_eq!(restored.playback_request(id).unwrap()["url"], original.playback_request(id).unwrap()["url"]);
    restored.set_category_locked(category, true);
    assert!(restored.item(id).is_none());
    assert!(restored.playback_request(id).is_err());
    assert!(restored.favorites(12).as_array().unwrap().is_empty());
    assert!(restored.cache_recommendations().as_array().unwrap().is_empty());
    restored.cache_home_clear();
    assert!(restored.item(id).is_none());
    let mut child = Engine::new();
    child.load_user_json(&original.user_json()).unwrap();
    child.set_pin("1234", "sal").unwrap();
    child.add_profile("kid", "Criança").unwrap();
    child.configure_child("kid", true, "1234").unwrap();
    child.select_profile("kid").unwrap();
    child.cache_home_load("s1", &data).unwrap();
    assert!(child.item(id).is_none());
    assert!(child.playback_request(id).is_err());
}

#[test]
fn inicio_por_ids_conserva_itens_pessoais_de_cada_perfil() {
    let mut original = loaded();
    let items = page(&original, "live", "", 0, 2);
    let a = items["items"][0]["id"].as_str().unwrap().to_string();
    let b = items["items"][1]["id"].as_str().unwrap().to_string();
    assert!(original.toggle_favorite(&a));
    original.add_profile("outro", "Outro").unwrap();
    original.select_profile("outro").unwrap();
    assert!(original.toggle_favorite(&b));
    let data = original.cache_home_page("s1", &[]).to_string();
    let mut restored = Engine::new();
    restored.load_user_json(&original.user_json()).unwrap();
    assert_eq!(restored.cache_home_load("s1", &data).unwrap(), 2);
    assert_eq!(restored.favorites(12)[0]["id"], b);
    restored.select_profile("default").unwrap();
    assert_eq!(restored.favorites(12)[0]["id"], a);
}

#[test]
fn previa_nao_expoe_catalogo_a_perfil_infantil() {
    let original = loaded();
    let payload = original.parsed_cache_page("s1", "vod", 0, 64).unwrap().to_string();
    let id = page(&original, "vod", "", 0, 1)["items"][0]["id"].as_str().unwrap().to_string();
    let mut restored = Engine::new();
    restored.set_pin("1234", "sal").unwrap();
    restored.add_profile("kid", "Criança").unwrap();
    restored.configure_child("kid", true, "1234").unwrap();
    restored.select_profile("kid").unwrap();
    restored.parsed_cache_begin("s1").unwrap();
    restored.parsed_cache_push("vod", &payload).unwrap();
    assert_eq!(restored.counts()["vod"], 0);
    assert_eq!(page(&restored, "vod", "", 0, 10)["total"], 0);
    assert!(restored.item(&id).is_none());
    assert!(restored.playback_request(&id).is_err());
}

#[test]
fn indice_parcial_infantil_mostra_apenas_categoria_autorizada() {
    let original = loaded();
    let film = page(&original, "vod", "", 0, 1)["items"][0].clone();
    let id = film["id"].as_str().unwrap();
    let category = film["cat"].as_str().unwrap();
    let mut restored = Engine::new();
    restored.set_pin("1234", "sal").unwrap();
    restored.add_profile("kid", "Criança").unwrap();
    restored.configure_child("kid", true, "1234").unwrap();
    restored.set_child_grant("kid", "s1", "vod", category, true, "1234").unwrap();
    restored.select_profile("kid").unwrap();
    restored.parsed_cache_begin("s1").unwrap();
    for kind in ["meta_live", "meta_vod", "live", "vod"] {
        let payload = original.parsed_cache_page("s1", kind, 0, 64).unwrap();
        restored.parsed_cache_push(kind, &payload.to_string()).unwrap();
    }
    assert_eq!(restored.counts()["vod"], 1);
    assert_eq!(restored.counts()["live"], 0);
    assert_eq!(restored.item(id).unwrap()["id"], id);
    assert!(restored.playback_request(id).is_ok());
    assert!(page(&restored, "live", "", 0, 10)["items"].as_array().unwrap().is_empty());
    restored.set_child_grant("kid", "s1", "vod", category, false, "1234").unwrap();
    assert_eq!(restored.counts()["vod"], 0);
    assert!(restored.item(id).is_none());
    assert!(restored.playback_request(id).is_err());
}

#[test]
fn favoritos_sobrevivem_restauracao_de_cache_indexado() {
    let mut original = loaded();
    let id = page(&original, "vod", "", 0, 1)["items"][0]["id"].as_str().unwrap().to_string();
    assert!(original.toggle_favorite(&id));
    let saved = original.user_json();
    let mut restored = Engine::new();
    restored.load_user_json(&saved).unwrap();
    restored.parsed_cache_begin("s1").unwrap();
    for kind in ["meta_live", "meta_vod", "meta_series", "live", "vod", "series", "episodes"] {
        let payload = original.parsed_cache_page("s1", kind, 0, 64).unwrap().to_string();
        restored.parsed_cache_push(kind, &payload).unwrap();
    }
    assert!(restored.parsed_cache_index_begin().unwrap());
    while !restored.parsed_cache_index_step(32).unwrap() {}
    restored.parsed_cache_commit_indexed().unwrap();
    assert_eq!(page(&restored, "vod", "__fav", 0, 10)["items"][0]["id"], id);
}

#[test]
fn versoes_incrementais_equivalem_ao_indice_sincrono() {
    let playlist = b"#EXTM3U\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2020) HD\nhttp://x/movie/a.mp4\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2020) DUB\nhttp://x/movie/b.mp4\n#EXTINF:-1 group-title=\"Filmes\",Outro (2021)\nhttp://x/movie/c.mp4\n";
    let mut original = Engine::new();
    original.load_m3u("s", playlist, None).unwrap();
    while !original.prepare_access_step(256) {}
    let first = page(&original, "vod", "", 0, 10);
    let id = first["items"][0]["id"].as_str().unwrap();
    let versions = original.versions(id).unwrap();
    let chosen = versions[1]["id"].as_str().unwrap();
    original.choose_version(chosen).unwrap();
    let mut restored = Engine::new();
    restored.load_user_json(&original.user_json()).unwrap();
    restored.parsed_cache_begin("s").unwrap();
    for kind in ["meta_live", "meta_vod", "meta_series", "live", "vod", "series", "episodes"] {
        let data = original.parsed_cache_page("s", kind, 0, 64).unwrap();
        restored.parsed_cache_push(kind, &data.to_string()).unwrap();
    }
    assert!(restored.parsed_cache_index_begin().unwrap());
    while !restored.parsed_cache_index_step(1).unwrap() {}
    restored.parsed_cache_commit_indexed().unwrap();
    while !restored.prepare_access_step(256) {}
    assert_eq!(page(&restored, "vod", "", 0, 10), page(&original, "vod", "", 0, 10));
    assert_eq!(restored.versions(id).unwrap(), original.versions(id).unwrap());
}

#[test]
fn atualizacao_e_segunda_fonte_incrementais_preservam_geracao_e_resultado() {
    let a = b"#EXTM3U\n#EXTINF:-1 group-title=\"Canais\",Canal\nhttp://x/live/a.ts\n#EXTINF:-1 group-title=\"Series\",Serie S01 E01\nhttp://x/series/a.mp4\n";
    let b = b"#EXTM3U\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2020) HD\nhttp://x/movie/a.mp4\n#EXTINF:-1 group-title=\"Filmes\",Arvore (2020) DUB\nhttp://x/movie/b.mp4\n";
    let b2 = b"#EXTM3U\n#EXTINF:-1 group-title=\"Filmes\",Outro (2021) HD\nhttp://x/movie/c.mp4\n#EXTINF:-1 group-title=\"Filmes\",Outro (2021) DUB\nhttp://x/movie/d.mp4\n";
    let mut sync = Engine::new();
    let mut incremental = Engine::new();
    sync.load_m3u("a", a, None).unwrap();
    incremental.load_m3u("a", a, None).unwrap();
    incremental.load_m3u_begin("b", None, 64).unwrap();
    incremental.load_m3u_push(b).unwrap();
    incremental.load_m3u_prepare().unwrap();
    assert!(incremental.parsed_cache_index_begin().unwrap());
    assert!(!incremental.parsed_cache_index_step(1).unwrap());
    incremental.abort_source_staging();
    assert_eq!(page(&incremental, "live", "", 0, 10), page(&sync, "live", "", 0, 10));
    assert_eq!(incremental.counts()["vod"], 0);
    for bytes in [b.as_slice(), b2.as_slice()] {
        let old = page(&incremental, "vod", "", 0, 10);
        incremental.load_m3u_begin("b", None, 64).unwrap();
        incremental.load_m3u_push(bytes).unwrap();
        incremental.load_m3u_prepare().unwrap();
        assert!(incremental.parsed_cache_index_begin().unwrap());
        while !incremental.parsed_cache_index_step(1).unwrap() {
            assert_eq!(page(&incremental, "vod", "", 0, 10), old);
        }
        incremental.parsed_cache_commit_indexed().unwrap();
        while !incremental.retired_cleanup_step(1) {}
        sync.load_m3u("b", bytes, None).unwrap();
        while !sync.prepare_access_step(256) {}
        while !incremental.prepare_access_step(256) {}
        for kind in ["live", "vod", "series"] {
            assert_eq!(page(&incremental, kind, "", 0, 10), page(&sync, kind, "", 0, 10));
            assert_eq!(incremental.categories(kind).unwrap(), sync.categories(kind).unwrap());
        }
        let series = page(&sync, "series", "", 0, 10);
        let id = series["items"][0]["id"].as_str().unwrap();
        assert_eq!(incremental.series_info(id).unwrap(), sync.series_info(id).unwrap());
    }
    incremental.load_m3u_begin("a", None, 64).unwrap();
    incremental.load_m3u_push(a).unwrap();
    incremental.load_m3u_prepare().unwrap();
    assert!(incremental.parsed_cache_index_begin().unwrap());
    while !incremental.parsed_cache_index_step(1).unwrap() {}
    incremental.parsed_cache_commit_indexed().unwrap();
    while !incremental.retired_cleanup_step(1) {}
    sync.load_m3u("a", a, None).unwrap();
    let series = page(&sync, "series", "", 0, 10);
    let id = series["items"][0]["id"].as_str().unwrap();
    assert_eq!(incremental.series_info(id).unwrap(), sync.series_info(id).unwrap());
}

#[test]
fn reserva_incremental_evitaria_realocacao_da_mesma_fonte() {
    let mut playlist = String::from("#EXTM3U\n");
    for i in 0..2500 {
        playlist.push_str(&format!("#EXTINF:-1 group-title=\"Filmes\",Filme {i}\nhttp://x/movie/{i}.mp4\n"));
    }
    let mut engine = Engine::new();
    engine.load_m3u("s", playlist.as_bytes(), None).unwrap();
    engine.load_m3u_begin("s", None, 4096).unwrap();
    engine.load_m3u_reserve_begin().unwrap();
    let mut steps = 0;
    while !engine.load_m3u_reserve_step(7).unwrap() { steps += 1; }
    assert!(steps > 2500 / 7);
    for chunk in playlist.as_bytes().chunks(4096) {
        engine.load_m3u_push(chunk).unwrap();
    }
    engine.load_m3u_prepare().unwrap();
    engine.parsed_cache_index_begin().unwrap();
    while !engine.parsed_cache_index_step(32).unwrap() {}
    engine.parsed_cache_commit_indexed().unwrap();
    assert_eq!(engine.counts()["vod"], 2500);
}

#[test]
fn reserva_rejeita_catalogo_que_muda_durante_a_carga() {
    let mut e = Engine::new();
    e.load_xtream("x", "http://p.example", "u", "p", "vod", "[]", r#"[{"name":"Filme","stream_id":7}]"#).unwrap();
    e.load_m3u_begin("s2", None, 4096).unwrap();
    e.load_m3u_reserve_begin().unwrap();
    while !e.load_m3u_reserve_step(1).unwrap() {}
    e.load_vod_info("x:7", r#"{"info":{"plot":"Detalhe novo"}}"#, 1).unwrap();
    e.load_m3u_push(b"#EXTM3U\n#EXTINF:-1,Outro\nhttp://x/other.ts\n").unwrap();
    assert!(e.load_m3u_prepare().is_err());
    e.abort_source_staging();
    assert_eq!(e.vod_info("x:7").unwrap()["plot"], "Detalhe novo");
}

#[test]
fn reserva_conta_apenas_a_fonte_atual_para_validar_reducao() {
    let mut e = Engine::new();
    let a = b"#EXTM3U\n#EXTINF:-1,A1\nhttp://x/movie/a1.mp4\n#EXTINF:-1,A2\nhttp://x/movie/a2.mp4\n";
    let b = b"#EXTM3U\n#EXTINF:-1,B1\nhttp://x/movie/b1.mp4\n#EXTINF:-1,B2\nhttp://x/movie/b2.mp4\n#EXTINF:-1,B3\nhttp://x/movie/b3.mp4\n";
    e.load_m3u("a", a, None).unwrap();
    e.load_m3u("b", b, None).unwrap();
    e.load_m3u_begin("a", None, 4096).unwrap();
    e.load_m3u_reserve_begin().unwrap();
    while !e.load_m3u_reserve_step(1).unwrap() {}
    e.load_m3u_push(b"#EXTM3U\n#EXTINF:-1,A1\nhttp://x/movie/a1.mp4\n").unwrap();
    e.load_m3u_prepare().unwrap();
}

#[test]
fn numeracao_incremental_preserva_prioridade_e_cede_em_faixas_densas() {
    let mut m3u = String::from("#EXTM3U\n");
    for i in 1..=2000 {
        m3u.push_str(&format!("#EXTINF:-1 tvg-chno=\"{i}\",Canal {i}\nhttp://x/live/{i}.ts\n"));
    }
    m3u.push_str("#EXTINF:-1,Automatico\nhttp://x/live/auto.ts\n#EXTINF:-1 tvg-chno=\"1\",Duplicado\nhttp://x/live/duplicado.ts\n");
    let mut sync = Engine::new();
    sync.load_m3u("s", m3u.as_bytes(), None).unwrap();
    let mut incremental = Engine::new();
    incremental.load_m3u_begin("s", None, 1024).unwrap();
    incremental.load_m3u_push(m3u.as_bytes()).unwrap();
    incremental.load_m3u_prepare().unwrap();
    incremental.parsed_cache_index_begin().unwrap();
    let mut steps = 0;
    while !incremental.parsed_cache_index_step(7).unwrap() { steps += 1; }
    assert!(steps > 2000 / 7);
    incremental.parsed_cache_commit_indexed().unwrap();
    assert_eq!(page(&incremental, "live", "", 0, 256), page(&sync, "live", "", 0, 256));
    for number in [1, 2000, 2001] {
        assert_eq!(incremental.channel_by_number(number), sync.channel_by_number(number));
    }
}

#[test]
fn permissoes_em_fatias_equivalem_e_invalidam_ao_mudar_perfil() {
    let mut engine = loaded();
    let cat = engine.categories("live").unwrap()[0]["id"].as_str().unwrap().to_string();
    engine.set_pin("1234", "sal").unwrap();
    engine.add_profile("kids", "Crianças").unwrap();
    engine.configure_child("kids", true, "1234").unwrap();
    engine.set_child_grant("kids", "s1", "live", &cat, true, "1234").unwrap();
    engine.select_profile("kids").unwrap();
    let before = page(&engine, "live", "", 0, 100);
    assert!(!engine.prepare_access_step(1));
    engine.select_profile_with_pin("default", "1234").unwrap();
    engine.select_profile("kids").unwrap();
    while !engine.prepare_access_step(1) {}
    assert_eq!(page(&engine, "live", "", 0, 100)["total"], before["total"]);
    let id = before["items"][0]["id"].as_str().unwrap();
    assert!(engine.toggle_favorite(id));
    engine.set_progress(id, 10, 100, 1);
    assert!(engine.prepare_access_step(1), "favorito e progresso devem preservar o cache pronto");
    engine.set_child_grant("kids", "s1", "live", &cat, false, "1234").unwrap();
    assert!(!engine.prepare_access_step(1), "alterar permissão deve invalidar o cache");
    while !engine.prepare_access_step(1) {}
    assert_eq!(page(&engine, "live", "", 0, 100)["total"], 0);
    engine.set_child_grant("kids", "s1", "live", &cat, true, "1234").unwrap();
    while !engine.prepare_access_step(1) {}
    engine.select_profile_with_pin("default", "1234").unwrap();
    assert!(page(&engine, "live", "", 0, 100)["total"].as_u64().unwrap() > before["total"].as_u64().unwrap());
    engine.select_profile("kids").unwrap();
    while !engine.prepare_access_step(1) {}
    assert_eq!(page(&engine, "live", "", 0, 100)["total"], before["total"]);
}

#[test]
fn cache_de_segunda_fonte_mantem_a_primeira_ate_publicacao() {
    let a = b"#EXTM3U\n#EXTINF:-1,Canal\nhttp://x/live/a.ts\n";
    let b = b"#EXTM3U\n#EXTINF:-1,Filme (2020)\nhttp://x/movie/b.mp4\n";
    let mut original = Engine::new();
    original.load_m3u("a", a, None).unwrap();
    original.load_m3u("b", b, None).unwrap();
    let mut restored = Engine::new();
    restored.load_m3u("a", a, None).unwrap();
    restored.parsed_cache_begin("b").unwrap();
    for kind in ["meta_live", "meta_vod", "meta_series", "live", "vod", "series", "episodes"] {
        let data = original.parsed_cache_page("b", kind, 0, 64).unwrap();
        restored.parsed_cache_push(kind, &data.to_string()).unwrap();
    }
    assert!(restored.parsed_cache_index_begin().unwrap());
    while !restored.parsed_cache_index_step(1).unwrap() {
        assert_eq!(restored.counts()["live"], 1);
        assert_eq!(restored.counts()["vod"], 0);
    }
    restored.parsed_cache_commit_indexed().unwrap();
    for kind in ["live", "vod", "series"] {
        assert_eq!(page(&restored, kind, "", 0, 10), page(&original, kind, "", 0, 10));
    }
}

#[test]
fn cache_de_acesso_respeita_fonte_desligada_e_categoria_oculta() {
    let mut e = Engine::new();
    e.load_m3u("a", b"#EXTM3U\n#EXTINF:-1 group-title=\"G\",Canal A\nhttp://x/a.ts\n", None).unwrap();
    e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1 group-title=\"G\",Canal B\nhttp://x/b.ts\n", None).unwrap();
    e.set_source_enabled("b", false).unwrap();
    while !e.prepare_access_step(1) {}
    assert!(e.prepare_access_step(1));
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 1);
    let category = e.organize_categories("a", "live", true).unwrap()[0]["id"].as_str().unwrap().to_owned();
    e.organize_categories_batch("a", "live", &[category], "hide").unwrap();
    assert!(!e.prepare_access_step(1));
    while !e.prepare_access_step(1) {}
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 0);
}

#[test]
fn bloqueio_de_categoria_durante_copia_invalida_a_geracao_temporaria() {
    let mut e = loaded();
    let cat = e.categories("live").unwrap()[0]["id"].as_str().unwrap().to_owned();
    e.load_m3u_begin("s2", None, 64).unwrap();
    e.load_m3u_push(b"#EXTM3U\n#EXTINF:-1,Outro\nhttp://x/other.ts\n").unwrap();
    e.load_m3u_prepare().unwrap();
    assert!(e.parsed_cache_index_begin().unwrap());
    assert!(!e.parsed_cache_index_step(1).unwrap());
    e.set_category_locked(&cat, true);
    assert!(e.parsed_cache_index_step(1).is_err());
    assert!(e.parsed_cache_commit_indexed().is_err());
    e.abort_source_staging();
    assert_eq!(e.counts()["live"], 3);
    assert!(e.categories("live").unwrap().as_array().unwrap().iter().any(|c| c["id"] == cat && c["locked"] == true));
}

#[test]
fn enriquecimento_durante_copia_invalida_a_geracao_sem_perder_detalhes() {
    let mut e = Engine::new();
    e.load_xtream("x", "http://p.example", "u", "p", "vod", "[]", r#"[{"name":"Filme","stream_id":7}]"#).unwrap();
    e.load_xtream("x", "http://p.example", "u", "p", "series", "[]", r#"[{"series_id":9,"name":"Serie"}]"#).unwrap();
    for kind in ["vod", "series"] {
        e.load_m3u_begin("s2", None, 64).unwrap();
        e.load_m3u_push(b"#EXTM3U\n#EXTINF:-1,Outro\nhttp://x/other.ts\n").unwrap();
        e.load_m3u_prepare().unwrap();
        assert!(e.parsed_cache_index_begin().unwrap());
        assert!(!e.parsed_cache_index_step(1).unwrap());
        if kind == "vod" {
            e.load_vod_info("x:7", r#"{"info":{"plot":"Detalhe novo"}}"#, 1).unwrap();
        } else {
            e.load_series_info("x:9", r#"{"info":{"plot":"Trama nova"},"episodes":{"1":[{"id":"55","episode_num":1,"title":"Piloto","container_extension":"mp4"}]}}"#).unwrap();
        }
        assert!(e.parsed_cache_index_step(1).is_err());
        e.abort_source_staging();
    }
    assert_eq!(e.vod_info("x:7").unwrap()["plot"], "Detalhe novo");
    assert_eq!(e.series_info("x:9").unwrap()["loaded"], true);
}


fn act(e: &mut Engine, v: Value) -> Vec<Value> {
    serde_json::from_str(&e.dispatch(&v.to_string()).unwrap()).unwrap()
}

#[test]
fn carrega_m3u_e_separa_tipos() {
    let mut e = Engine::new();
    let r = e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    assert_eq!(r["live"], 3);
    assert_eq!(r["vod"], 1);
    assert_eq!(r["epg_urls"][0], "http://epg.example/guide.xml");
    assert_eq!(e.categories("live").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(e.categories("vod").unwrap()[0]["name"], "Ação");
}

#[test]
fn paginacao_numeracao_e_busca() {
    let mut e = loaded();
    let p = page(&e, "live", "", 0, 2);
    assert_eq!(p["total"], 3);
    assert_eq!(p["items"].as_array().unwrap().len(), 2);
    // número explícito preservado; os demais recebem sequência sem colisão
    assert_eq!(e.channel_by_number(5).unwrap()["name"], "Canal Cinco");
    assert_eq!(e.channel_by_number(1).unwrap()["name"], "Canal Notícias");
    assert!(e.channel_by_number(999).is_none());
    assert_eq!(e.search("noticias", 10)[0]["name"], "Canal Notícias");
    assert_eq!(e.search("filme", 10)[0]["kind"], "vod");
}

#[test]
fn m3u_em_blocos_equivale_a_inteiro() {
    let mut big = String::from("#EXTM3U\n");
    for i in 0..500 {
        big.push_str(&format!(
            "#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"G{}\",Canal {i}\nhttp://x/live/{i}.ts\n",
            i % 7
        ));
    }
    let mut a = Engine::new();
    let mut b = Engine::new();
    a.load_m3u("s", big.as_bytes(), None).unwrap();
    b.load_m3u_chunked("s", big.as_bytes(), None, 1000).unwrap();
    assert_eq!(a.counts()["live"], 500);
    assert_eq!(b.counts()["live"], 500);
    assert_eq!(page(&a, "live", "", 250, 5), page(&b, "live", "", 250, 5));
    assert_eq!(a.categories("live").unwrap().as_array().unwrap().len(), 7);
}

#[test]
fn epg_agora_proximo_janela_e_gzip() {
    let mut e = loaded();
    let st = e.import_xmltv(XMLTV.as_bytes(), 0, 0).unwrap();
    assert_eq!(st["kept"], 2);
    assert!(st["matched"].as_u64().unwrap() >= 1);
    let id = id_of_number(&e, 5);
    let now = 1_735_727_400; // 2025-01-01 10:30 UTC
    let nn = e.now_next(std::slice::from_ref(&id), now);
    assert_eq!(nn[&id]["now"]["t"], "Jornal");
    assert_eq!(nn[&id]["next"]["t"], "Novela");
    let w = e.epg_window(std::slice::from_ref(&id), now, now + 7200);
    assert_eq!(w[&id].as_array().unwrap().len(), 2);

    let st = e.import_xmltv(&gzip(XMLTV.as_bytes()), 0, 0).unwrap();
    assert_eq!(st["kept"], 2);
}

#[test]
fn poda_do_epg_por_janela() {
    let mut e = loaded();
    let st = e.import_xmltv(XMLTV.as_bytes(), 1_735_729_300, 0).unwrap();
    assert_eq!(st["kept"], 1);
}

#[test]
fn reproducao_e_catchup() {
    let e = loaded();
    let id = id_of_number(&e, 5);
    let r = e.playback_request(&id).unwrap();
    assert_eq!(r["url"], "http://srv.example/live/5.m3u8");
    assert_eq!(r["live"], true);
    let now = 1_735_727_400;
    let url = e.catchup_url(&id, now - 3600, now - 1800, now).unwrap();
    assert!(
        url.starts_with("http://srv.example/live/5.m3u8?utc="),
        "{url}"
    );
    let id1 = id_of_number(&e, 1);
    assert!(e.catchup_url(&id1, now - 3600, now, now).is_err());
}

#[test]
fn favoritos_progresso_e_continuar() {
    let mut e = loaded();
    let vod = page(&e, "vod", "", 0, 1)["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(e.toggle_favorite(&vod));
    assert_eq!(page(&e, "vod", "__fav", 0, 10)["total"], 1);
    e.set_progress(&vod, 600, 7200, 1000);
    assert_eq!(e.continue_watching(5).as_array().unwrap().len(), 1);
    e.set_progress(&vod, 7100, 7200, 2000); // >95%: concluído
    assert!(e.continue_watching(5).as_array().unwrap().is_empty());
    let saved = e.user_json();
    let mut other = loaded();
    other.load_user_json(&saved).unwrap();
    assert_eq!(other.favorites(5).as_array().unwrap().len(), 1);
    assert!(!e.toggle_favorite(&vod));
}

#[test]
fn parental_oculta_e_libera() {
    let mut e = loaded();
    e.set_pin("1234", "salt").unwrap();
    assert!(e.set_pin("12", "s").is_err());
    let cat = e.categories("live").unwrap()[1]["id"]
        .as_str()
        .unwrap()
        .to_string();
    e.set_category_locked(&cat, true);
    e.lock_now();
    assert_eq!(page(&e, "live", &cat, 0, 10)["locked"], true);
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 1);
    assert!(e.search("noticias", 5).as_array().unwrap().is_empty());
    assert!(!e.unlock("0000"));
    assert!(e.unlock("1234"));
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 3);
}

#[test]
fn parental_bloqueia_acesso_direto_favoritos_numero_e_guia() {
    let mut e = loaded();
    let id = page(&e, "live", "", 0, 10)["items"][1]["id"].as_str().unwrap().to_string();
    let cat = e.item(&id).unwrap()["cat"].as_str().unwrap().to_string();
    let number = e.item(&id).unwrap()["n"].as_u64().unwrap() as u32;
    e.toggle_favorite(&id);
    e.set_pin("1234", "salt").unwrap();
    e.set_category_locked(&cat, true);
    e.lock_now();
    assert!(e.item(&id).is_none());
    assert_eq!(e.favorites(10), json!([]));
    assert_eq!(page(&e, "live", "__fav", 0, 10)["total"], 0);
    assert!(e.channel_by_number(number).is_none());
    assert!(e.playback_request(&id).is_err());
    assert!(e.dispatch(&json!({"type":"play_item", "id":id}).to_string()).is_err());
    assert_eq!(e.now_next(std::slice::from_ref(&id), 0), json!({}));
    assert_eq!(e.epg_window(std::slice::from_ref(&id), 0, 100), json!({}));
    assert!(e.unlock("1234"));
    assert!(e.item(&id).is_some());
    assert!(e.playback_request(&id).is_ok());
}

#[test]
fn infantil_nega_novas_categorias_e_exige_pin_para_sair_e_editar() {
    let mut e = loaded();
    let first = page(&e, "live", "", 0, 10)["items"][0].clone();
    let allowed_id = first["id"].as_str().unwrap().to_string();
    let cat = first["cat"].as_str().unwrap().to_string();
    let blocked_id = page(&e, "live", "", 0, 10)["items"][1]["id"].as_str().unwrap().to_string();
    e.set_pin("1234", "salt").unwrap();
    e.add_profile("kids", "Kids").unwrap();
    assert!(e.configure_child("kids", true, "0000").is_err());
    e.configure_child("kids", true, "1234").unwrap();
    e.set_child_grant("kids", "s1", "live", &cat, true, "1234").unwrap();
    e.select_profile("kids").unwrap();
    assert!(e.item(&allowed_id).is_some());
    assert!(e.item(&blocked_id).is_none());
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 1);
    assert_eq!(e.counts()["live"], 1);
    assert_eq!(e.categories("live").unwrap().as_array().unwrap().len(), 1);
    assert!(e.search("noticias", 10).as_array().unwrap().is_empty());
    assert!(e.playback_request(&blocked_id).is_err());
    assert!(!e.can_access_resume(&blocked_id, ""));
    assert!(!e.can_access_resume("desconhecido", ""));
    assert_eq!(e.now_next(std::slice::from_ref(&blocked_id), 0), json!({}));
    assert_eq!(e.epg_window(std::slice::from_ref(&blocked_id), 0, 100), json!({}));
    assert!(e.unlock("1234"));
    assert!(e.item(&blocked_id).is_none());
    assert!(e.set_child_grant("kids", "s1", "live", &cat, false, "0000").is_err());
    e.set_child_grant("kids", "s1", "live", &cat, false, "1234").unwrap();
    assert_eq!(e.counts()["live"], 0);
    e.set_child_grant("kids", "s1", "live", &cat, true, "1234").unwrap();
    assert_eq!(e.counts()["live"], 1);
    assert!(e.select_profile("default").is_err());
    assert!(e.set_pin("", "").is_err());
    assert!(e.remove_profile("kids").is_err());
    let saved = e.user_json();
    let mut restored = loaded();
    restored.load_user_json(&saved).unwrap();
    assert!(restored.item(&blocked_id).is_none());
    assert!(restored.select_profile_with_pin("default", "1234").is_ok());
}

#[test]
fn ticket_de_reproducao_expira_na_troca_de_perfil() {
    let mut e = loaded();
    let items = page(&e, "live", "", 0, 10);
    let a = items["items"][0]["id"].as_str().unwrap().to_string();
    let b = items["items"][1]["id"].as_str().unwrap().to_string();
    let cat = items["items"][0]["cat"].as_str().unwrap().to_string();
    e.set_pin("1234", "salt").unwrap();
    e.add_profile("kids", "Kids").unwrap();
    e.configure_child("kids", true, "1234").unwrap();
    e.set_child_grant("kids", "s1", "live", &cat, true, "1234").unwrap();
    let ta = e.playback_request(&a).unwrap()["access_ticket"].as_u64().unwrap();
    let tb = e.playback_request(&b).unwrap()["access_ticket"].as_u64().unwrap();
    assert!(e.confirm_playback(&a, ta));
    e.select_profile("kids").unwrap();
    assert!(!e.confirm_playback(&a, ta));
    assert!(!e.confirm_playback(&b, tb));
    let novo = e.playback_request(&a).unwrap()["access_ticket"].as_u64().unwrap();
    assert!(e.confirm_playback(&a, novo));
}

#[test]
fn xtream_a_partir_de_json_ja_baixado() {
    let mut e = Engine::new();
    let b = "http://p.example:8080";
    let cats = r#"[{"category_id":"1","category_name":"Esportes"}]"#;
    let live = r#"[{"num":1,"name":"Esporte 1","stream_id":101,"category_id":"1","epg_channel_id":"e1","tv_archive":1,"tv_archive_duration":"2"}]"#;
    e.load_xtream("x", b, "u", "p", "live", cats, live).unwrap();
    let id = page(&e, "live", "", 0, 1)["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(id, "x:101");
    assert_eq!(
        e.playback_request(&id).unwrap()["url"],
        "http://p.example:8080/live/u/p/101.ts"
    );
    let vod = r#"[{"name":"Filme","stream_id":7,"category_id":"1","container_extension":"mkv"}]"#;
    e.load_xtream("x", b, "u", "p", "vod", cats, vod).unwrap();
    assert_eq!(
        e.playback_request("x:7").unwrap()["url"],
        "http://p.example:8080/movie/u/p/7.mkv"
    );
    let series = r#"[{"series_id":9,"name":"Serie","category_id":"1"}]"#;
    e.load_xtream("x", b, "u", "p", "series", cats, series)
        .unwrap();
    assert_eq!(e.series_info("x:9").unwrap()["loaded"], false);
    let info = r#"{"info":{"name":"Serie","plot":"Trama"},"episodes":{"1":[{"id":"55","episode_num":1,"title":"Piloto","container_extension":"mp4"}],"2":[{"id":"56","episode_num":1,"title":"Volta","container_extension":"mp4"}]}}"#;
    assert_eq!(e.load_series_info("x:9", info).unwrap(), 2);
    let si = e.series_info("x:9").unwrap();
    assert_eq!(si["seasons"].as_array().unwrap().len(), 2);
    let ep = si["seasons"][0]["episodes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        e.playback_request(&ep).unwrap()["url"],
        "http://p.example:8080/series/u/p/55.mp4"
    );
    assert!(e
        .load_xtream("x", "b", "u", "p", "nada", "[]", "[]")
        .is_err());
}

#[test]
fn dispatch_onboarding_fonte_reproducao_e_ch() {
    let mut e = loaded();
    assert_eq!(e.snapshot()["screen"], "onboarding");
    act(&mut e, json!({"type":"onboarding_skip"}));
    assert_eq!(e.snapshot()["screen"], "home");
    let fx = act(
        &mut e,
        json!({"type":"add_source","source":{
        "id":"s1","name":"Minha","kind":"m3u_url","url":"http://srv.example/a.m3u?password=zzz",
        "username":null,"secret_ref":null,"user_agent":"UA/1","refresh_hours":null}}),
    );
    let tipos: Vec<&str> = fx.iter().map(|f| f["type"].as_str().unwrap()).collect();
    assert!(tipos.contains(&"persist_sources") && tipos.contains(&"fetch_source"));
    // o snapshot nunca expõe a senha embutida na URL
    assert!(!e.snapshot().to_string().contains("zzz"));
    let id = id_of_number(&e, 5);
    let fx = act(&mut e, json!({"type":"play_item","id":id}));
    let play = fx.iter().find(|f| f["type"] == "play").unwrap();
    assert_eq!(play["url"], "http://srv.example/live/5.m3u8");
    assert_eq!(e.snapshot()["screen"], "player");
    assert_eq!(
        e.playback_request(&id).unwrap()["headers"]["User-Agent"],
        "UA/1"
    );
    let fx = act(&mut e, json!({"type":"key","key":"ch_up"}));
    assert!(fx.iter().any(|f| f["type"] == "play"));
    act(&mut e, json!({"type":"key","key":"5"}));
    assert_eq!(e.snapshot()["entry"], "5");
    let fx = act(&mut e, json!({"type":"key","key":"ok"}));
    assert!(fx
        .iter()
        .any(|f| f["type"] == "play" && f["url"] == "http://srv.example/live/5.m3u8"));
    act(&mut e, json!({"type":"key","key":"back"}));
    assert_eq!(e.snapshot()["screen"], "home");
    assert!(e.dispatch(r#"{"type":"nada"}"#).is_err());
}

#[test]
fn configuracoes_exportar_e_importar() {
    let mut e = loaded();
    let fx = act(
        &mut e,
        json!({"type":"set_settings","patch":{"light_mode":true,"playback":{"buffer_ms":9000}}}),
    );
    assert!(fx.iter().any(|f| f["type"] == "persist_settings"));
    let s = e.snapshot();
    assert_eq!(s["settings"]["light_mode"], true);
    assert_eq!(s["settings"]["buffer_ms"], 9000);
    act(&mut e, json!({"type":"set_language","lang":"es"}));
    assert_eq!(e.snapshot()["settings"]["language"], "es");
    let cfg = json!({"version":1,"sources":[{"id":"z","name":"Z","kind":"xtream","url":"http://h",
        "username":"u","user_agent":null,"refresh_hours":null,"secret_required":true}],
        "preferences":{"ui_language":"en"}});
    let fx = act(
        &mut e,
        json!({"type":"import_config","json":cfg.to_string()}),
    );
    assert!(fx.iter().any(|f| f["type"] == "config_imported"));
    assert_eq!(e.snapshot()["sources"][0]["id"], "z");
    assert_eq!(e.snapshot()["settings"]["language"], "en");
    assert!(e.export_config().contains("\"version\""));
    let s = e.settings_json();
    act(
        &mut e,
        json!({"type":"settings_loaded","settings":serde_json::from_str::<Value>(&s).unwrap()}),
    );
}

#[test]
fn remover_fonte_limpa_catalogo() {
    let mut e = loaded();
    act(&mut e, json!({"type":"remove_source","id":"s1"}));
    assert_eq!(e.counts()["live"], 0);
    assert_eq!(e.counts()["vod"], 0);
}

#[test]
fn url_da_api_xtream() {
    let u = Engine::xtream_api_url(
        "http://h.example:8080/",
        "u",
        "p&q",
        Some("get_live_streams"),
        &[("category_id".into(), "3".into())],
    )
    .unwrap();
    assert_eq!(
        u,
        "http://h.example:8080/player_api.php?username=u&password=p%26q&action=get_live_streams&category_id=3"
    );
    assert!(Engine::xtream_api_url("nada", "u", "p", None, &[]).is_err());
}

#[test]
fn progresso_compacto_e_formato_antigo_legivel() {
    let mut e = loaded();
    e.load_user_json(r#"{"version":1,"progress":{"x":{"pos":10,"dur":100,"at":5}}}"#)
        .unwrap();
    let saved = e.user_json();
    assert!(saved.contains(r#""x":[10,100,5]"#), "{saved}");
    let mut other = loaded();
    other.load_user_json(&saved).unwrap();
    assert_eq!(other.user_json(), saved);
}

fn serie_m3u() -> String {
    let mut s = String::from("#EXTM3U\n");
    for t in 1..=2 {
        for ep in (1..=30).rev() {
            s.push_str(&format!(
                "#EXTINF:-1 tvg-logo=\"http://img/s.jpg\" group-title=\"Séries\",Minha Série S{t:02}E{ep:02} - Título {ep}\nhttp://srv.example/series/user/pass/{}.mkv\n",
                t * 100 + ep
            ));
        }
    }
    s.push_str(
        "#EXTINF:-1 group-title=\"Filmes\",Um Filme\nhttp://srv.example/movie/user/pass/9.mp4\n",
    );
    s
}

#[test]
fn m3u_em_fluxo_e_comprimido_equivalem_ao_inteiro() {
    let txt = serie_m3u();
    let mut a = Engine::new();
    a.load_m3u("s", txt.as_bytes(), None).unwrap();
    // fluxo: pedaços de 37 bytes, que cortam linhas ao meio
    let mut b = Engine::new();
    b.load_m3u_begin("s", None, 200).unwrap();
    for c in txt.as_bytes().chunks(37) {
        b.load_m3u_push(c).unwrap();
    }
    let rb = b.load_m3u_end().unwrap();
    assert_eq!(rb["episodes"], 60);
    // comprimido (cabeçalho TNZ + gzip)
    let mut c = Engine::new();
    let packed = iptv_wasm::blob::pack(txt.as_bytes(), 1);
    assert!(packed.len() < txt.len());
    c.load_m3u_packed("s", &packed, None).unwrap();
    // texto antigo no mesmo caminho
    let mut d = Engine::new();
    d.load_m3u_packed("s", txt.as_bytes(), None).unwrap();
    for e in [&b, &c, &d] {
        assert_eq!(page(&a, "series", "", 0, 5), page(e, "series", "", 0, 5));
    }
    let sid = page(&a, "series", "", 0, 1)["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ia = a.series_info(&sid).unwrap();
    assert_eq!(ia["loaded"], true);
    let eps = ia["seasons"][0]["episodes"].as_array().unwrap();
    assert_eq!(eps.len(), 30);
    assert_eq!(eps[0]["number"], 1, "episódios ordenados por número");
    for e in [&b, &c, &d] {
        assert_eq!(ia, e.series_info(&sid).unwrap());
    }
    // o episódio sai com a URL completa remontada (prefixo + sufixo)
    let ep_id = eps[0]["id"].as_str().unwrap();
    let req = a.playback_request(ep_id).unwrap();
    assert_eq!(req["url"], "http://srv.example/series/user/pass/101.mkv");
    assert_eq!(req["url"], c.playback_request(ep_id).unwrap()["url"]);
    assert_eq!(a.item(ep_id).unwrap()["series"], sid);
}

#[test]
fn carga_em_fluxo_sem_comecar_falha_e_recarregar_troca_os_episodios() {
    let mut e = Engine::new();
    assert!(e.load_m3u_push(b"x").is_err());
    assert!(e.load_m3u_end().is_err());
    let txt = serie_m3u();
    e.load_m3u("s", txt.as_bytes(), None).unwrap();
    e.load_m3u("s", txt.as_bytes(), None).unwrap();
    assert_eq!(e.counts()["series"], 1);
    e.remove_source_items("s");
    assert_eq!(e.counts()["series"], 0);
}

#[test]
fn epg_aceita_o_blob_comprimido() {
    let mut e = loaded();
    let packed = iptv_wasm::blob::pack(XMLTV.as_bytes(), 1);
    assert_eq!(e.import_xmltv(&packed, 0, 0).unwrap()["kept"], 2);
    // XMLTV que já era gzip fica como veio (codec 0) e continua importável
    let packed_gz = iptv_wasm::blob::pack(&gzip(XMLTV.as_bytes()), 1);
    assert_eq!(e.import_xmltv(&packed_gz, 0, 0).unwrap()["kept"], 2);
}

#[test]
fn m3u_staging_rejeita_vazio_truncado_e_reducao_sem_apagar_catalogo() {
    let mut e = loaded();
    let original = e.items_page("live", "", 0, 20).unwrap();
    let id = original["items"][0]["id"].as_str().unwrap().to_owned();
    e.toggle_favorite(&id);
    e.set_progress(&id, 100, 1000, 100);
    let user = e.user_json();
    let original = e.items_page("live", "", 0, 20).unwrap();
    for bytes in [
        b"<html>erro</html>".as_slice(),
        b"#EXTM3U\n".as_slice(),
        b"#EXTM3U\n#EXTINF:-1,quebrado\n".as_slice(),
        b"#EXTM3U\n#EXTINF:-1,um\nhttp://srv.example/um\n".as_slice(),
    ] {
        assert!(e.load_m3u("s1", bytes, None).is_err());
        assert_eq!(e.items_page("live", "", 0, 20).unwrap(), original);
        assert_eq!(e.user_json(), user);
    }
    e.load_m3u_begin("s1", None, 64).unwrap();
    e.load_m3u_push(b"#EXTM3U\n#EXTINF:-1,incompleto\n")
        .unwrap();
    assert_eq!(e.items_page("live", "", 0, 20).unwrap(), original);
    assert!(e.load_m3u_end().is_err());
    assert_eq!(e.user_json(), user);
}

#[test]
fn xtream_staging_erro_nao_toca_catalogo() {
    let mut e = loaded();
    let original = e.items_page("live", "", 0, 20).unwrap();
    e.xtream_stage_begin("s1");
    assert!(e
        .xtream_stage_part("http://srv.example", "u", "p", "live", "[]", "lixo")
        .is_err());
    assert!(e.xtream_stage_validate().is_err());
    assert!(e.xtream_stage_commit().is_err());
    assert_eq!(e.items_page("live", "", 0, 20).unwrap(), original);
}

#[test]
fn xtream_staging_so_troca_quando_todas_partes_sao_validas() {
    let mut e = Engine::new();
    let live1 = r#"[{"name":"A","stream_id":1}]"#;
    let live2 = r#"[{"name":"B","stream_id":2}]"#;
    e.load_xtream("x", "http://srv", "u", "p", "live", "[]", live1)
        .unwrap();
    e.toggle_favorite("x:1");
    e.set_progress("x:1", 30, 100, 1);
    let user = e.user_json();
    e.xtream_stage_begin("x");
    e.xtream_stage_part("http://srv", "u", "p", "live", "[]", live2)
        .unwrap();
    assert!(e.xtream_stage_validate().is_err());
    assert!(e.item("x:1").is_some());
    e.xtream_stage_part("http://srv", "u", "p", "vod", "[]", "[]")
        .unwrap();
    e.xtream_stage_part("http://srv", "u", "p", "series", "[]", "[]")
        .unwrap();
    e.xtream_stage_commit().unwrap();
    assert!(e.item("x:1").is_none());
    assert!(e.item("x:2").is_some());
    assert_eq!(e.user_json(), user);
}

#[test]
fn diff_em_fatias_compara_ids_da_fonte_antes_da_troca() {
    let mut e = Engine::new();
    let a = b"#EXTM3U\n#EXTINF:-1,Um\nhttp://host/1.ts\n#EXTINF:-1,Dois\nhttp://host/2.ts\n";
    let b = b"#EXTM3U\n#EXTINF:-1,Dois\nhttp://host/2.ts\n#EXTINF:-1,Tres\nhttp://host/3.ts\n";
    e.load_m3u("s", a, None).unwrap();
    e.load_m3u_begin("s", None, 64).unwrap();
    e.load_m3u_push(b).unwrap();
    e.load_m3u_prepare().unwrap();
    e.source_diff_begin().unwrap();
    while !e.source_diff_step(1).unwrap() {}
    let diff = e.source_diff_result().unwrap();
    assert_eq!(diff["added"][0].as_array().unwrap().len(), 1);
    assert_eq!(diff["removed"][0], 1);
    assert_eq!(e.items_page("live", "", 0, 10).unwrap()["total"], 2);
    e.load_m3u_commit().unwrap();
    assert!(e.search("Tres", 10).as_array().unwrap().len() == 1);
}

#[test]
#[ignore = "benchmark em release"]
fn diff_300_mil_mede_fatias() {
    use std::time::Instant;
    let mut text = String::from("#EXTM3U\n");
    for i in 0..300_000 {
        text.push_str(&format!("#EXTINF:-1,Canal {i}\nhttp://srv/{i}.ts\n"));
    }
    let mut e = Engine::new();
    e.load_m3u("s", text.as_bytes(), None).unwrap();
    e.load_m3u_begin("s", None, 512 * 1024).unwrap();
    e.load_m3u_push(text.as_bytes()).unwrap();
    e.load_m3u_prepare().unwrap();
    e.source_diff_begin().unwrap();
    let start = Instant::now();
    let mut max = std::time::Duration::ZERO;
    loop {
        let t = Instant::now();
        let done = e.source_diff_step(500).unwrap();
        max = max.max(t.elapsed());
        if done {
            break;
        }
    }
    eprintln!(
        "diff 300k: total {:?}, maior fatia {:?}",
        start.elapsed(),
        max
    );
    assert_eq!(e.source_diff_counts().unwrap()["added"], json!([0, 0, 0]));
    e.source_diff_clear();
    let commit_started = Instant::now();
    e.load_m3u_commit().unwrap();
    eprintln!(
        "commit e indexação ainda síncronos: {:?}",
        commit_started.elapsed()
    );
}

#[test]
fn orfao_intermediario_e_aviso_mas_orfao_final_e_truncado() {
    let mut input = String::from("#EXTM3U\n");
    for i in 0..1000 {
        input.push_str(&format!("#EXTINF:-1,Canal {i}\n"));
        if i != 500 {
            input.push_str(&format!("http://srv/{i}.ts\n"));
        }
    }
    let mut e = Engine::new();
    let result = e.load_m3u("s", input.as_bytes(), None).unwrap();
    assert_eq!(result["live"], 999);
    assert_eq!(result["warnings"], 1);
    input.push_str("#EXTINF:-1,final sem URL\n");
    assert!(e.load_m3u("s", input.as_bytes(), None).is_err());
    assert_eq!(e.items_page("live", "", 0, 1).unwrap()["total"], 999);
    let mut cached = Engine::new();
    cached.load_m3u_begin("s", None, 128).unwrap();
    cached.trust_current_m3u().unwrap();
    cached.load_m3u_push(input.as_bytes()).unwrap();
    assert_eq!(cached.load_m3u_end().unwrap()["live"], 999);
}

#[test]
fn excesso_de_orfaos_rejeitado_mas_cache_e_confiado() {
    let mut e = Engine::new();
    let valid = b"#EXTM3U\n#EXTINF:-1,Um\nhttp://srv/1.ts\n";
    e.load_m3u("s", valid, None).unwrap();
    let bad = b"#EXTM3U\n#EXTINF:-1,Sem URL\n#EXTINF:-1,Um\nhttp://srv/1.ts\n";
    assert!(e.load_m3u("s", bad, None).is_err());
    e.load_m3u_begin("s", None, 64).unwrap();
    e.trust_current_m3u().unwrap();
    e.load_m3u_push(bad).unwrap();
    assert_eq!(e.load_m3u_end().unwrap()["live"], 1);
}

#[test]
fn cache_analisado_restaura_catalogo_e_episodios_sem_parser() {
    let playlist = format!("{}#EXTINF:-1 group-title=\"Séries\",Exemplo S01 E01\nhttp://srv.example/series/u/p/50.mp4\n", M3U);
    let mut original = Engine::new();
    original.load_m3u("s1", playlist.as_bytes(), None).unwrap();
    let mut restored = Engine::new();
    restored.parsed_cache_begin("s1").unwrap();
    for kind in ["live", "vod", "series", "episodes"] {
        let mut offset = 0;
        loop {
            let part = original.parsed_cache_page("s1", kind, offset, 2).unwrap();
            restored.parsed_cache_push(kind, &part.to_string()).unwrap();
            offset = part["next"].as_u64().unwrap() as usize;
            if part["done"] == true {
                break;
            }
        }
    }
    let metadata = original.parsed_cache_page("s1", "metadata", 0, 1).unwrap();
    restored
        .parsed_cache_push("metadata", &metadata.to_string())
        .unwrap();
    restored.parsed_cache_commit().unwrap();
    for kind in ["live", "vod", "series"] {
        assert_eq!(
            page(&original, kind, "", 0, 100),
            page(&restored, kind, "", 0, 100)
        );
    }
    let series = page(&original, "series", "", 0, 10);
    let id = series["items"][0]["id"].as_str().unwrap();
    assert_eq!(
        original.series_info(id).unwrap(),
        restored.series_info(id).unwrap()
    );
    restored.parsed_cache_begin("s1").unwrap();
    assert!(restored
        .parsed_cache_push("metadata", r#"{"cats":"inválido"}"#)
        .is_err());
}

#[test]
fn cache_compacto_equivale_ao_formato_anterior() {
    let playlist = format!("{}#EXTINF:-1 group-title=\"Séries\",Exemplo S01 E01\nhttp://srv.example/series/u/p/50.mp4\n", M3U);
    let mut original = Engine::new();
    original.load_m3u("s1", playlist.as_bytes(), None).unwrap();
    let template = original.parsed_cache_template("s1");
    let mut restored = Engine::new();
    restored.parsed_cache_begin("s1").unwrap();
    for kind in ["meta_live", "meta_vod", "meta_series", "live", "vod", "series", "episodes"] {
        let mut offset = 0;
        loop {
            let page = original.parsed_cache_page_compact("s1", kind, offset, 2, &template).unwrap();
            restored.parsed_cache_push_compact(kind, &page.to_string(), &template).unwrap();
            offset = page["next"].as_u64().unwrap() as usize;
            if page["done"] == true { break; }
        }
    }
    restored.parsed_cache_commit().unwrap();
    for kind in ["live", "vod", "series"] {
        assert_eq!(page(&original, kind, "", 0, 100), page(&restored, kind, "", 0, 100));
    }
    for kind in ["live", "vod", "series", "episodes"] {
        assert_eq!(original.parsed_cache_page("s1", kind, 0, 256).unwrap(), restored.parsed_cache_page("s1", kind, 0, 256).unwrap());
    }
    let series = page(&original, "series", "", 0, 10);
    let id = series["items"][0]["id"].as_str().unwrap();
    assert_eq!(original.series_info(id).unwrap(), restored.series_info(id).unwrap());
}

#[test]
fn xtream_em_fatias_acumula_sem_publicar_antes_do_commit() {
    let mut engine = Engine::new();
    engine.xtream_stage_begin("x");
    engine
        .xtream_stage_chunk(
            "http://srv.example",
            "u",
            "p",
            "live",
            "[]",
            r#"[{"stream_id":1,"name":"Um"}]"#,
            false,
        )
        .unwrap();
    assert!(engine.xtream_stage_validate().is_err());
    engine
        .xtream_stage_chunk(
            "http://srv.example",
            "u",
            "p",
            "live",
            "[]",
            r#"[{"stream_id":2,"name":"Dois"}]"#,
            true,
        )
        .unwrap();
    for kind in ["vod", "series"] {
        engine
            .xtream_stage_chunk("http://srv.example", "u", "p", kind, "[]", "[]", true)
            .unwrap();
    }
    assert_eq!(page(&engine, "live", "", 0, 20)["total"], 0);
    engine.xtream_stage_commit().unwrap();
    assert_eq!(page(&engine, "live", "", 0, 20)["total"], 2);
}

#[test]
fn epg_incremental_preserva_resultado_e_geracao_antiga_ate_final() {
    let mut a = loaded();
    let mut b = loaded();
    a.import_xmltv(XMLTV.as_bytes(), 0, 0).unwrap();
    let data = gzip(XMLTV.as_bytes());
    b.epg_import_begin(&data, 0, 0).unwrap();
    assert!(b.epg_import_finish().is_err());
    b.epg_import_begin(&data, 0, 0).unwrap();
    let mut count = 0;
    while !b.epg_import_step(1).unwrap() {
        count += 1;
    }
    assert!(count >= 3);
    let stats = b.epg_import_finish().unwrap();
    assert_eq!(stats["kept"], 2);
    assert_eq!(a.counts(), b.counts());
    let ids = vec![id_of_number(&a, 5)];
    assert_eq!(
        a.now_next(&ids, 1_735_728_000),
        b.now_next(&ids, 1_735_728_000)
    );
}

#[test]
fn epg_interrompe_se_catalogo_mudar_durante_importacao() {
    let mut e = loaded();
    e.epg_import_begin(XMLTV.as_bytes(), 0, 0).unwrap();
    e.load_m3u("s2", M3U.as_bytes(), None).unwrap();
    assert!(e.epg_import_step(1).is_err());
}
#[test]
fn sessao_anonima_preserva_progresso_e_nao_persiste_flag() {
    let mut e = Engine::new();
    e.set_progress("filme", 40, 100, 1);
    e.set_anonymous(true);
    e.set_progress("filme", 80, 100, 2);
    e.set_progress("outro", 30, 100, 2);
    e.toggle_favorite("favorito");
    let saved = e.user_json();
    let data: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["progress"]["filme"], json!([40, 100, 1]));
    assert!(data["progress"].get("outro").is_none());
    assert_eq!(data["favorites"], json!(["favorito"]));
    let mut restored = Engine::new();
    restored.load_user_json(&saved).unwrap();
    assert!(!restored.anonymous());
    restored.set_progress("outro", 30, 100, 3);
    let data: Value = serde_json::from_str(&restored.user_json()).unwrap();
    assert_eq!(data["progress"]["outro"], json!([30, 100, 3]));
}

#[test]
fn remover_restaurar_e_limpar_historico_nao_altera_outro_perfil() {
    let mut e = Engine::new();
    e.set_progress("filme", 40, 100, 10);
    e.toggle_favorite("favorito");
    e.remove_progress("filme");
    assert!(serde_json::from_str::<Value>(&e.user_json()).unwrap()["progress"].get("filme").is_none());
    e.restore_progress("filme", 40, 100, 10);
    let saved: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(saved["progress"]["filme"], json!([40, 100, 10]));
    e.add_profile("ana", "Ana").unwrap();
    e.select_profile_with_pin("ana", "").unwrap();
    e.set_progress("outro", 50, 100, 20);
    e.clear_history();
    assert_eq!(serde_json::from_str::<Value>(&e.user_json()).unwrap()["progress"], json!({}));
    e.select_profile_with_pin("default", "").unwrap();
    let saved: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(saved["progress"]["filme"], json!([40, 100, 10]));
    assert_eq!(saved["favorites"], json!(["favorito"]));
}

#[test]
fn lista_hls_vira_um_canal_mesmo_em_blocos_pequenos() {
    let mut media = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n#EXT-X-MEDIA-SEQUENCE:0\n");
    for i in 0..200 {
        media.push_str(&format!("#EXTINF:10.0,\nseg{i}.ts\n"));
    }
    media.push_str("#EXT-X-ENDLIST\n");
    let mut e = Engine::new();
    let r = e
        .load_m3u_chunked("h", media.as_bytes(), Some("http://cdn.invalid/ao-vivo/Canal_Y.m3u8"), 64)
        .unwrap();
    assert_eq!(r["live"], 1);
    let p = page(&e, "live", "", 0, 10);
    assert_eq!(p["total"], 1);
    assert_eq!(p["items"][0]["name"], "Canal Y");
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2\nhigh/index.m3u8\n";
    let mut e = Engine::new();
    let r = e.load_m3u("m", master.as_bytes(), Some("http://cdn.invalid/tv/arena.m3u8")).unwrap();
    assert_eq!(r["live"], 1);
}

#[test]
fn etiqueta_hls_solta_em_lista_de_canais_nao_derruba_a_carga_em_blocos() {
    for at in [1usize, 5, 120] {
        let mut t = String::from("#EXTM3U\n");
        for i in 0..200 {
            if i == at {
                t.push_str("#EXT-X-TARGETDURATION:10\n");
            }
            t.push_str(&format!("#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"G\",Canal {i}\nhttp://s.invalid/live/{i}.ts\n"));
        }
        let mut e = Engine::new();
        let r = e.load_m3u_chunked("l", t.as_bytes(), Some("http://cdn.invalid/lista.m3u"), 256).unwrap();
        assert_eq!(r["live"], 200, "etiqueta em {at}");
    }
}

#[test]
fn item_e_vod_info_unificam_progresso_entre_irmas_e_zeram_ao_concluir() {
    let mut e = Engine::new();
    let list = |u: &str| format!("#EXTM3U\n#EXTINF:-1 group-title=\"F\",Arvore (2020) HD\n{u}\n");
    e.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();
    while !e.prepare_access_step(256) {}
    let versions = e.versions(page(&e, "vod", "", 0, 10)["items"][0]["id"].as_str().unwrap()).unwrap();
    let pick = |s: &str| versions.as_array().unwrap().iter().find(|v| v["source"] == s).unwrap()["id"].as_str().unwrap().to_string();
    let (a, b) = (pick("a"), pick("b"));
    e.set_progress(&a, 120, 600, 1000);
    assert_eq!(e.item(&b).unwrap()["pos"], 120);
    assert_eq!(e.vod_info(&b).unwrap()["pos"], 120);
    e.set_progress(&b, 260, 600, 2000);
    assert_eq!(e.item(&a).unwrap()["pos"], 260);
    assert_eq!(e.vod_info(&a).unwrap()["pos"], 260);
    e.set_progress(&b, 590, 600, 3000);
    assert!(e.item(&a).unwrap().get("pos").is_none());
    assert!(e.vod_info(&a).unwrap().get("pos").is_none());
    e.set_progress(&a, 45, 600, 4000);
    assert_eq!(e.item(&b).unwrap()["pos"], 45);
}

#[test]
fn continuar_assistindo_ignora_conclusao_de_irma_em_categoria_bloqueada() {
    let mut e = Engine::new();
    e.load_m3u("a", b"#EXTM3U\n#EXTINF:-1 group-title=\"Abertos\",Arvore (2020) HD\nhttp://x/movie/a.mp4\n", None).unwrap();
    e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1 group-title=\"Adultos\",Arvore (2020) DUB\nhttp://y/movie/b.mp4\n", None).unwrap();
    e.set_pin("1234", "salt").unwrap();
    let adult_cat = e.categories("vod").unwrap().as_array().unwrap().iter().find(|c| c["name"] == "Adultos").unwrap()["id"].as_str().unwrap().to_string();
    let open_id = page(&e, "vod", "", 0, 10)["items"].as_array().unwrap().iter().find(|i| i["name"].as_str().unwrap().contains("HD")).unwrap()["id"].as_str().unwrap().to_string();
    assert!(e.unlock("1234"));
    while !e.prepare_access_step(256) {}
    let locked_id = e.versions(&open_id).unwrap().as_array().unwrap().iter().find(|v| v["source"] == "b").unwrap()["id"].as_str().unwrap().to_string();
    e.set_category_locked(&adult_cat, true);
    e.set_progress(&open_id, 120, 600, 1000);
    e.set_progress(&locked_id, 590, 600, 2000);
    e.lock_now();
    // sessão travada: a irmã em categoria bloqueada não pode ocultar a versão aberta em continuar assistindo
    let cont_locked = e.continue_watching(10);
    assert_eq!(cont_locked.as_array().unwrap().len(), 1);
    assert_eq!(cont_locked[0]["id"], open_id.as_str());
    assert!(e.unlock("1234"));
    assert!(e.continue_watching(10).as_array().unwrap().is_empty());
}

#[test]
fn grade_e_item_nao_montam_versoes_sincronamente_antes_do_prepare_access_step() {
    let mut e = Engine::new();
    let list = |u: &str| format!("#EXTM3U\n#EXTINF:-1 group-title=\"F\",Arvore (2020) HD\n{u}\n");
    e.load_m3u("a", list("http://x/movie/a.mp4").as_bytes(), None).unwrap();
    e.load_m3u("b", list("http://y/movie/b.mp4").as_bytes(), None).unwrap();

    assert!(!e.versions_ready());
    assert_eq!(e.snapshot()["versions_ready"], false);
    // Grade retorna imediatamente sem agrupar e sem montar o índice completo
    let raw = page(&e, "vod", "", 0, 10);
    assert_eq!(raw["total"], 2);
    assert!(!e.versions_ready());

    let id_a = raw["items"][0]["id"].as_str().unwrap().to_string();
    let id_b = raw["items"][1]["id"].as_str().unwrap().to_string();
    e.set_progress(&id_a, 120, 600, 1000);
    // item() devolve só o progresso próprio enquanto VersionJob não terminou
    assert!(e.item(&id_b).unwrap().get("pos").is_none());
    assert!(e.version_siblings_of(&id_a).is_empty());
    assert!(!e.versions_ready());

    let epoch_before = e.catalog_epoch();
    while !e.prepare_access_step(256) {}
    assert!(e.versions_ready());
    assert_eq!(e.snapshot()["versions_ready"], true);
    assert_ne!(e.catalog_epoch(), epoch_before);

    assert_eq!(page(&e, "vod", "", 0, 10)["total"], 1);
    assert_eq!(e.item(&id_b).unwrap()["pos"], 120);
    assert_eq!(e.version_siblings_of(&id_a), vec![id_b]);
}

#[test]
fn series_info_unifica_progresso_de_episodios_por_temporada_e_numero() {
    let mut e = Engine::new();
    let list_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E01\nhttp://a.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E02\nhttp://a.invalid/s/e2.mp4\n";
    let list_b = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E01\nhttp://b.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E02\nhttp://b.invalid/s/e2.mp4\n";
    e.load_m3u("a", list_a.as_bytes(), None).unwrap();
    e.load_m3u("b", list_b.as_bytes(), None).unwrap();
    while !e.prepare_access_step(256) {}

    let ser_a = page(&e, "series", "", 0, 10)["items"][0]["id"].as_str().unwrap().to_string();
    let versions = e.versions(&ser_a).unwrap();
    let ser_b = versions.as_array().unwrap().iter().find(|v| v["id"] != ser_a).unwrap()["id"].as_str().unwrap().to_string();
    let eps_a = e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"].as_array().unwrap().clone();
    let ep_a1 = eps_a[0]["id"].as_str().unwrap().to_string();
    let ep_a2 = eps_a[1]["id"].as_str().unwrap().to_string();

    e.set_progress(&ep_a1, 210, 1200, 1000);
    let info_b = e.series_info(&ser_b).unwrap();
    let eps_b = info_b["seasons"][0]["episodes"].as_array().unwrap();
    assert_eq!(eps_b[0]["pos"], 210);
    assert!(eps_b[1]["pos"].is_null());

    // Episódio concluído em SA limpa progresso em andamento de SB e progresso mais recente em SB vence
    let ep_b2 = eps_b[1]["id"].as_str().unwrap().to_string();
    e.set_progress(&ep_b2, 300, 1200, 1200);
    assert_eq!(e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][1]["pos"], 300);
    e.set_progress(&ep_a2, 1180, 1200, 1500);
    let info_b2 = e.series_info(&ser_b).unwrap();
    assert!(info_b2["seasons"][0]["episodes"][1]["pos"].is_null());
    e.set_progress(&ep_b2, 90, 1200, 2000);
    assert_eq!(e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][1]["pos"], 90);
}

#[test]
fn coord_done_por_episodio_suprime_progresso_anterior_e_aceita_marcacao_manual() {
    let mut e = Engine::new();
    let list_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E01\nhttp://a.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E02\nhttp://a.invalid/s/e2.mp4\n";
    let list_b = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E01\nhttp://b.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Serie Boa (2020) S01E02\nhttp://b.invalid/s/e2.mp4\n";
    e.load_m3u("a", list_a.as_bytes(), None).unwrap();
    e.load_m3u("b", list_b.as_bytes(), None).unwrap();

    // Antes do índice de versões ficar pronto, progresso parcial em SB e conclusão em SA
    let ser_a = page(&e, "series", "", 0, 10)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"].as_str().unwrap().starts_with("a:"))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ser_b = page(&e, "series", "", 0, 10)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"].as_str().unwrap().starts_with("b:"))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ep_a1 = e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string();
    let ep_b1 = e.series_info(&ser_b).unwrap()["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string();
    let ep_a2 = e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][1]["id"].as_str().unwrap().to_string();
    let ep_b2 = e.series_info(&ser_b).unwrap()["seasons"][0]["episodes"][1]["id"].as_str().unwrap().to_string();

    e.set_progress(&ep_b1, 300, 1200, 1000);
    // SA conclui S01E01 depois (sem version_index_ready ainda, ep_b1 fica em `user.progress`)
    e.set_progress(&ep_a1, 1180, 1200, 1500);
    while !e.prepare_access_step(256) {}

    // Com o índice pronto, `coord_done` vê `ep_a1` em `recommendation_history` (at=1500 > 1000),
    // então SB S01E01 aparece concluído (pos null) e `ep_b1` sai de continuar assistindo!
    assert!(e.series_info(&ser_b).unwrap()["seasons"][0]["episodes"][0]["pos"].is_null());
    assert!(e.continue_watching(10).as_array().unwrap().is_empty());

    // Marcação manual por episódio (`set_recommendation_watched`) também funciona em `coord_done`
    e.set_progress(&ep_b2, 240, 1200, 1100);
    assert_eq!(e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][1]["pos"], 240);
    e.set_recommendation_watched(&ep_a2, true, 1600);
    assert!(e.series_info(&ser_b).unwrap()["seasons"][0]["episodes"][1]["pos"].is_null());
    assert!(e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][1]["pos"].is_null());
    // Desmarcar limpa o histórico de conclusão entre irmãs e permite retomar depois
    e.set_recommendation_watched(&ep_a2, false, 1700);
    e.set_progress(&ep_b2, 120, 1200, 1800);
    assert_eq!(e.series_info(&ser_a).unwrap()["seasons"][0]["episodes"][1]["pos"], 120);
}

#[test]
fn cloud_backup_wasm_ida_e_volta_com_credenciais_pin_e_adulteracao() {
    let mut e = Engine::new();
    e.dispatch(
        &json!({
            "type": "add_source",
            "source": {
                "id": "m1", "name": "M3U", "kind": "m3u_url",
                "url": "https://cdn.invalid/lista.m3u?password=segredo-url",
                "username": null, "secret_ref": null, "user_agent": null, "refresh_hours": 1
            }
        })
        .to_string(),
    )
    .unwrap();
    e.dispatch(
        &json!({
            "type": "add_source",
            "source": {
                "id": "x1", "name": "Painel", "kind": "xtream",
                "url": "http://painel.invalid:8080",
                "username": "usuario", "secret_ref": "src:x1", "user_agent": null, "refresh_hours": 24
            }
        })
        .to_string(),
    )
    .unwrap();
    e.set_audio_prefs("default", &json!({"normalization": "night", "equalizer": "voice", "gainDb": 3}).to_string())
        .unwrap();

    let code = e.cloud_backup_generate();
    let sealed_raw = e
        .cloud_backup_seal(
            &code,
            r#"{"theme":"light","manualSkipSeconds":90}"#,
            r#"{"src:x1":"senha-xtream"}"#,
            "",
        )
        .unwrap();
    let sealed: Value = serde_json::from_str(&sealed_raw).unwrap();
    let blob_b64 = sealed["blob"].as_str().unwrap().to_string();
    assert!(!blob_b64.contains("senha-xtream"));
    assert!(!blob_b64.contains("segredo-url"));

    // Código errado e blob adulterado falham
    let other_code = e.cloud_backup_generate();
    let mut dst = Engine::new();
    assert!(dst.cloud_backup_open(&other_code, &blob_b64, "").is_err());
    let mut bad_bytes = blob_b64.as_bytes().to_vec();
    let mid = bad_bytes.len() / 2;
    bad_bytes[mid] = if bad_bytes[mid] == b'A' { b'B' } else { b'A' };
    assert!(dst.cloud_backup_open(&code, std::str::from_utf8(&bad_bytes).unwrap(), "").is_err());

    // Restauração em outro aparelho devolve segredos, player_prefs e áudio
    let opened_raw = dst.cloud_backup_open(&code, &blob_b64, "").unwrap();
    let opened: Value = serde_json::from_str(&opened_raw).unwrap();
    assert_eq!(opened["secrets"]["src:x1"], "senha-xtream");
    assert_eq!(opened["player_prefs"]["theme"], "light");
    assert_eq!(opened["player_prefs"]["manualSkipSeconds"], 90);
    assert_eq!(dst.audio_prefs("default").unwrap()["normalization"], "night");
    let imported = opened["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|fx| fx["type"] == "config_imported")
        .unwrap();
    assert!(imported["sources"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["secret_required"] == false));

    // PIN do perfil principal é cobrado pelo próprio núcleo em seal/open/token, mesmo estando em outro perfil
    dst.set_pin("1234", "").unwrap();
    dst.set_profile_pin("default", "1234", "4321", true).unwrap();
    dst.add_profile("ana", "Ana").unwrap();
    dst.select_profile_with_pin("ana", "").unwrap();
    assert!(!dst.verify_main_profile_pin("0000"));
    assert!(dst.verify_main_profile_pin("4321"));
    assert!(dst.cloud_backup_token(&code, "").is_err());
    assert!(dst.cloud_backup_token(&code, "0000").is_err());
    assert!(dst.cloud_backup_token(&code, "4321").is_ok());
    assert!(dst.cloud_backup_seal(&code, "{}", "{}", "").is_err());
    assert!(dst.cloud_backup_seal(&code, "{}", "{}", "0000").is_err());
    assert!(dst.cloud_backup_seal(&code, "{}", "{}", "4321").is_ok());
    assert!(dst.cloud_backup_open(&code, &blob_b64, "").is_err());
    assert!(dst.cloud_backup_open(&code, &blob_b64, "0000").is_err());
    assert!(dst.cloud_backup_open(&code, &blob_b64, "4321").is_ok());
}

#[test]
fn conta_tarsio_e_gavetas_respeitam_pin_e_reembrulham_dek_em_wasm() {
    let mut tv1 = Engine::new();
    tv1.add_profile("filmes", "Filmes").unwrap();
    tv1.dispatch(
        &json!({
            "type": "add_source",
            "source": {
                "id": "s1", "name": "Xtream Sala", "kind": "xtream",
                "url": "http://xt.example.invalid:8080",
                "username": "u1", "secret_ref": "src:s1", "user_agent": null, "refresh_hours": 24
            }
        })
        .to_string(),
    )
    .unwrap();

    let created_raw = tv1.account_tv_create("Maria.Silva", "cafe nuvem estrela rio", "Sala", 1_780_000_000, "").unwrap();
    let created: Value = serde_json::from_str(&created_raw).unwrap();
    let dek_b64 = created["dek_b64"].as_str().unwrap().to_string();
    let device_id = created["device_id"].as_str().unwrap().to_string();
    let rec_code = created["recovery_code"].as_str().unwrap().to_string();
    let env_json = created["envelope"].to_string();

    // Senha fraca é recusada no núcleo
    assert!(tv1.account_tv_create("Maria.Silva", "12345678", "Sala", 1_780_000_000, "").is_err());

    let sealed_raw = tv1
        .account_tv_seal_drawer(
            &dek_b64,
            &device_id,
            "Sala",
            3,
            1_780_000_050,
            r#"{"theme":"dark"}"#,
            r#"{"src:s1":"segredo-xt"}"#,
            "",
        )
        .unwrap();
    let sealed: Value = serde_json::from_str(&sealed_raw).unwrap();
    let blob_b64 = sealed["blob_b64"].as_str().unwrap().to_string();

    // Nova TV entra com senha, vincula novo aparelho, visualiza e aplica a gaveta da Sala
    let mut tv2 = Engine::new();
    let unlocked_raw = tv2.account_tv_unlock("maria.silva", "cafe nuvem estrela rio", &env_json, "").unwrap();
    let unlocked: Value = serde_json::from_str(&unlocked_raw).unwrap();
    assert_eq!(unlocked["dek_b64"].as_str().unwrap(), dek_b64);

    let bound_raw = tv2.account_tv_bind_device(&env_json, &dek_b64, "", "Quarto", 1_780_000_100, "").unwrap();
    let bound: Value = serde_json::from_str(&bound_raw).unwrap();
    assert_eq!(bound["index"]["devices"].as_array().unwrap().len(), 2);

    let preview: Value = serde_json::from_str(&tv2.account_tv_preview_drawer(&dek_b64, &device_id, &blob_b64, "").unwrap()).unwrap();
    assert_eq!(preview["summary"]["sources_count"], 1);
    assert_eq!(preview["summary"]["sources_added"], 1);

    let applied: Value = serde_json::from_str(&tv2.account_tv_apply_drawer(&dek_b64, &device_id, &blob_b64, "", "").unwrap()).unwrap();
    assert_eq!(applied["player_prefs"]["theme"], "dark");
    assert_eq!(applied["secrets"]["src:s1"], "segredo-xt");

    // Troca de senha só reembrulha a DEK sem alterar o blob da gaveta
    let rewrapped_raw = tv1.account_tv_rewrap_password(&env_json, &dek_b64, "maria.silva", "nova frase quatro palavras fortes", "").unwrap();
    let rewrapped: Value = serde_json::from_str(&rewrapped_raw).unwrap();
    let next_env = rewrapped["envelope"].to_string();
    let unlocked_new: Value = serde_json::from_str(&tv2.account_tv_unlock("maria.silva", "nova frase quatro palavras fortes", &next_env, "").unwrap()).unwrap();
    assert_eq!(unlocked_new["dek_b64"].as_str().unwrap(), dek_b64);
    assert!(tv2.account_tv_unlock("maria.silva", "cafe nuvem estrela rio", &next_env, "").is_err());

    // Recuperação pelo código também recupera a mesma DEK
    let rec_opened: Value = serde_json::from_str(&tv2.account_tv_unlock_recovery(&rec_code, &next_env, "").unwrap()).unwrap();
    assert_eq!(rec_opened["dek_b64"].as_str().unwrap(), dek_b64);

    // PIN do perfil principal bloqueia operações da conta quando configurado
    tv2.set_pin("1234", "").unwrap();
    tv2.set_profile_pin("default", "1234", "4321", true).unwrap();
    tv2.add_profile("ana", "Ana").unwrap();
    tv2.select_profile_with_pin("ana", "").unwrap();
    assert!(tv2.account_tv_seal_drawer(&dek_b64, &device_id, "Quarto", 4, 1_780_000_200, "{}", "{}", "0000").is_err());
    assert!(tv2.account_tv_apply_drawer(&dek_b64, &device_id, &blob_b64, "", "").is_err());
    assert!(tv2.account_tv_apply_drawer(&dek_b64, &device_id, &blob_b64, "4321", "").is_ok());
}

#[test]
fn sincronizacao_wasm_e_monotonica_para_perfil_infantil_e_rotaciona_recuperacao() {
    let mut tv1 = Engine::new();
    tv1.add_profile("kids", "Kids").unwrap();
    tv1.configure_child("kids", true, "").unwrap();
    tv1.add_profile("extra", "ExtraKid").unwrap();
    tv1.configure_child("extra", true, "").unwrap();

    let created_raw = tv1.account_tv_create("Clara.Nova", "livro vento oceano pedra", "Sala", 1_780_000_000, "").unwrap();
    let created: Value = serde_json::from_str(&created_raw).unwrap();
    let dek_b64 = created["dek_b64"].as_str().unwrap().to_string();
    let device_id = created["device_id"].as_str().unwrap().to_string();
    let old_code = created["recovery_code"].as_str().unwrap().to_string();
    let env_json = created["envelope"].to_string();

    // Rotação de código de recuperação invalida o antigo e preserva a DEK
    let rotated_raw = tv1.account_tv_rotate_recovery(&env_json, &dek_b64, "").unwrap();
    let rotated: Value = serde_json::from_str(&rotated_raw).unwrap();
    let new_code = rotated["recovery_code"].as_str().unwrap().to_string();
    let next_env = rotated["envelope"].to_string();
    assert_ne!(old_code, new_code);
    assert!(tv1.account_tv_unlock_recovery(&old_code, &next_env, "").is_err());
    let unlocked_new: Value = serde_json::from_str(&tv1.account_tv_unlock_recovery(&new_code, &next_env, "").unwrap()).unwrap();
    assert_eq!(unlocked_new["dek_b64"].as_str().unwrap(), dek_b64);

    // Gaveta vinda de TV adulta (Kids=false) NÃO pode desbloquear perfil já infantil na TV local,
    // mas perfil novo infantil (ExtraKid=true) nasce infantil.
    let sealed_kids_raw = tv1
        .account_tv_seal_drawer(&dek_b64, &device_id, "Sala", 2, 1_780_000_050, "{}", "{}", "")
        .unwrap();
    let blob_kids = serde_json::from_str::<Value>(&sealed_kids_raw).unwrap()["blob_b64"].as_str().unwrap().to_string();

    let mut tv_adulto_para_infantil = Engine::new();
    tv_adulto_para_infantil.add_profile("kids", "Kids").unwrap();
    let prev1: Value = serde_json::from_str(&tv_adulto_para_infantil.account_tv_preview_drawer(&dek_b64, &device_id, &blob_kids, "").unwrap()).unwrap();
    assert!(prev1["summary"]["child_restrictions_added"].as_array().unwrap().iter().any(|x| x == "Kids"));
    assert!(prev1["summary"]["child_restrictions_added"].as_array().unwrap().iter().any(|x| x == "ExtraKid"));
    tv_adulto_para_infantil.account_tv_apply_drawer(&dek_b64, &device_id, &blob_kids, "", "").unwrap();
    let profs1 = tv_adulto_para_infantil.profiles();
    assert_eq!(profs1["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Kids").unwrap()["child"], true);
    assert_eq!(profs1["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "ExtraKid").unwrap()["child"], true);

    // Agora o inverso: TV origem coloca Kids=false e tenta aplicar numa TV destino onde Kids é infantil
    tv1.configure_child("kids", false, "").unwrap();
    let sealed_unlock_raw = tv1
        .account_tv_seal_drawer(&dek_b64, &device_id, "Sala", 3, 1_780_000_080, "{}", "{}", "")
        .unwrap();
    let blob_unlock = serde_json::from_str::<Value>(&sealed_unlock_raw).unwrap()["blob_b64"].as_str().unwrap().to_string();
    let prev2: Value = serde_json::from_str(&tv_adulto_para_infantil.account_tv_preview_drawer(&dek_b64, &device_id, &blob_unlock, "").unwrap()).unwrap();
    assert!(prev2["summary"]["child_unlock_ignored"].as_array().unwrap().iter().any(|x| x == "Kids"));
    tv_adulto_para_infantil.account_tv_apply_drawer(&dek_b64, &device_id, &blob_unlock, "", "").unwrap();
    let profs2 = tv_adulto_para_infantil.profiles();
    assert_eq!(profs2["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Kids").unwrap()["child"], true);

    // O id sozinho não casa: com outro nome entra um perfil a mais e o daqui fica como estava
    let mut tv_por_id = Engine::new();
    tv_por_id.add_profile("kids", "KidsLocal").unwrap();
    tv_por_id.configure_child("kids", true, "").unwrap();
    tv_por_id.account_tv_apply_drawer(&dek_b64, &device_id, &blob_unlock, "", "").unwrap();
    let profs_id = tv_por_id.profiles();
    let local = profs_id["profiles"].as_array().unwrap().iter().find(|p| p["id"] == "kids").unwrap();
    assert_eq!((local["name"].as_str(), local["child"].as_bool()), (Some("KidsLocal"), Some(true)));
    assert!(profs_id["profiles"].as_array().unwrap().iter().any(|p| p["name"] == "Kids" && p["id"] != "kids"));
}

#[test]
fn principal_de_outra_tv_nao_toma_o_lugar_do_daqui() {
    let mut a = Engine::new();
    let created: Value = serde_json::from_str(&a.account_create_bundle("joao.silva", "aurora vento montanha livro", "", "", 1).unwrap()).unwrap();
    let dek = created["dek_b64"].as_str().unwrap().to_string();
    let drawer = |tv: &mut Engine, name: &str| -> Value {
        tv.profiles();
        tv.rename_profile("default", name).unwrap();
        let sealed: Value = serde_json::from_str(&tv.account_tv_seal_drawer(&dek, "D", "TV", 2, 100, "{}", "{}", "").unwrap()).unwrap();
        sealed["payload"].clone()
    };
    let from = drawer(&mut a, "João");
    let mut b = Engine::new();
    let target = drawer(&mut b, "Maria");
    let copied = b.account_transfer_drawer(&target.to_string(), &from.to_string(), r#"{"mode":"full"}"#, 200).unwrap();
    let blob = b.account_seal_drawer(&dek, "D", &copied).unwrap();
    let preview: Value = serde_json::from_str(&b.account_tv_preview_drawer(&dek, "D", &blob, "").unwrap()).unwrap();
    assert_eq!(preview["summary"]["child_unlock_ignored"], serde_json::json!([]));
    b.account_tv_apply_drawer(&dek, "D", &blob, "", "").unwrap();
    let names: Vec<String> = b.profiles()["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["Maria", "João"]);
}

#[test]
fn perfil_casado_por_nome_converge_a_identidade_e_a_exclusao_o_alcanca() {
    let mut tv = Engine::new();
    let created: Value = serde_json::from_str(&tv.account_create_bundle("joao.silva", "aurora vento montanha livro", "", "", 1).unwrap()).unwrap();
    let dek = created["dek_b64"].as_str().unwrap().to_string();
    tv.add_profile("ana", "Ana").unwrap();
    let drawer = |tv: &mut Engine, profiles: Value, deletions: Value| {
        let payload = serde_json::json!({"v": 1, "device_id": "D", "device_name": "TV", "logical_clock": 2, "updated_at": 100,
            "config": {"version": 1, "sources": [], "preferences": {}}, "profiles": profiles, "deletions": deletions});
        tv.account_seal_drawer(&dek, "D", &payload.to_string()).unwrap()
    };
    let gid = |tv: &mut Engine| -> Option<String> {
        let sealed: Value = serde_json::from_str(&tv.account_tv_seal_drawer(&dek, "D", "TV", 2, 100, "{}", "{}", "").unwrap()).unwrap();
        sealed["payload"]["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").map(|p| p["gid"].as_str().unwrap().to_string())
    };
    for incoming in ["0000000000000000", "ZZZZZZZZZZZZZZZZ"] {
        let blob = drawer(&mut tv, serde_json::json!([{"id": "p_painel", "gid": incoming, "name": "Ana"}]), serde_json::json!([]));
        tv.account_tv_apply_drawer(&dek, "D", &blob, "", "").unwrap();
    }
    assert_eq!(gid(&mut tv).as_deref(), Some("0000000000000000"));
    let mark = serde_json::json!([{"kind": "profile", "id": "p_painel", "gid": "ZZZZZZZZZZZZZZZZ", "name": "Ana", "at": 90, "waiting": true}]);
    let blob = drawer(&mut tv, serde_json::json!([]), mark);
    tv.account_tv_apply_drawer(&dek, "D", &blob, "", r#"{"choice":"delete","items":["profile:ana"]}"#).unwrap();
    assert_eq!(gid(&mut tv), None);
}

#[test]
fn perfil_infantil_muda_ajuste_comum_mas_nao_libera_servidor_sem_https() {
    let mut tv = Engine::new();
    let set = |tv: &mut Engine, patch: Value| tv.dispatch(&serde_json::json!({"type": "set_settings", "patch": patch}).to_string()).is_ok();
    tv.profiles();
    assert!(set(&mut tv, serde_json::json!({"allowed_cleartext_hosts": ["a.invalid"]})));
    tv.configure_child("default", true, "").unwrap();
    assert!(set(&mut tv, serde_json::json!({"epg_shift_hours": 1.0})));
    assert!(!set(&mut tv, serde_json::json!({"allowed_cleartext_hosts": ["a.invalid", "b.invalid"]})));
}

#[test]
fn principal_so_casa_por_id_com_o_mesmo_nome_padrao_em_qualquer_idioma() {
    let mut tv = Engine::new();
    let created: Value = serde_json::from_str(&tv.account_create_bundle("joao.silva", "aurora vento montanha livro", "", "", 1).unwrap()).unwrap();
    let dek = created["dek_b64"].as_str().unwrap().to_string();
    tv.profiles();
    tv.rename_profile("default", "Padrão").unwrap();
    let mut apply = |profile: Value| -> Vec<String> {
        let payload = serde_json::json!({"v": 1, "device_id": "D", "device_name": "TV", "logical_clock": 2, "updated_at": 100,
            "config": {"version": 1, "sources": [], "preferences": {}}, "profiles": [profile]});
        let blob = tv.account_seal_drawer(&dek, "D", &payload.to_string()).unwrap();
        tv.account_tv_apply_drawer(&dek, "D", &blob, "", "").unwrap();
        tv.profiles()["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect()
    };
    // gaveta antiga e gaveta com identidade, principais de outro idioma e de outra plataforma
    assert_eq!(apply(serde_json::json!({"id": "default", "name": "Predeterminado"})), ["Padrão"]);
    assert_eq!(apply(serde_json::json!({"id": "1", "gid": "0000000000000000", "name": "Default"})), ["Padrão"]);
    // nome próprio: um perfil a mais, com ou sem identidade, e o daqui não muda
    assert_eq!(apply(serde_json::json!({"id": "default", "name": "João"})), ["Padrão", "João"]);
    assert_eq!(apply(serde_json::json!({"id": "default", "gid": "ZZZZZZZZZZZZZZZZ", "name": "Maria"})), ["Padrão", "João", "Maria"]);
}
