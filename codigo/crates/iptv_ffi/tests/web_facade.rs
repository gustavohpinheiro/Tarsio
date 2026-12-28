// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Fachada JSON do casco web fino (`Engine::web_call`): formatos que a interface web espera.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use iptv_ffi::{Engine, SecretStore};
use serde_json::Value;

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);

impl SecretStore for Vault {
    fn set(&self, key: String, secret: String) -> bool {
        self.0.lock().unwrap().insert(key, secret);
        true
    }
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn delete(&self, key: String) -> bool {
        self.0.lock().unwrap().remove(&key).is_some()
    }
}

const LIST: &str = "#EXTM3U\n\
#EXTINF:-1 tvg-id=\"a.br\" tvg-chno=\"5\" group-title=\"Notícias\",Canal Um\nhttp://h.invalid/live/u/p/1.ts\n\
#EXTINF:-1 group-title=\"Notícias\",Canal Dois\nhttp://h.invalid/live/u/p/2.ts\n\
#EXTINF:-1 group-title=\"Ação\",Filme Bom (2020)\nhttp://h.invalid/movie/u/p/3.mp4\n\
#EXTINF:-1 group-title=\"Ação\",Filme Dois\nhttp://h.invalid/movie/u/p/4.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E02 - O Plano\nhttp://h.invalid/series/u/p/5.mkv\n";

fn call(e: &Engine, method: &str, args: &str) -> String {
    e.web_call(method.into(), args.into())
}

/// Resposta de texto (`s...`) como JSON.
fn json(e: &Engine, method: &str, args: &str) -> Value {
    let r = call(e, method, args);
    assert!(r.starts_with('s'), "{method}: {r}");
    serde_json::from_str(&r[1..]).unwrap()
}

#[test]
fn navegacao_no_formato_que_a_web_espera() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(id);

    let snap = json(&e, "snapshot_json", "[]");
    assert_eq!(snap["counts"]["live"], 2);
    assert_eq!(snap["counts"]["vod"], 2);
    assert_eq!(snap["counts"]["series"], 1);
    assert_eq!(snap["sources"].as_array().unwrap().len(), 1);

    let cats = json(&e, "categories", r#"["vod"]"#);
    assert_eq!(cats.as_array().unwrap().len(), 1);
    assert_eq!(cats[0]["count"], 2);

    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(page["total"], 2);
    let first = &page["items"][0];
    assert_eq!(first["kind"], "vod");
    assert!(first["name"].as_str().unwrap().starts_with("Filme"));
    let id = first["id"].as_str().unwrap().to_string();

    // segunda página por deslocamento
    let tail = json(&e, "items_page", r#"["vod","",1,10]"#);
    assert_eq!(tail["items"].as_array().unwrap().len(), 1);

    let live = json(&e, "items_page", r#"["live","",0,10]"#);
    assert_eq!(live["items"][0]["kind"], "live");
    assert_eq!(live["items"][0]["n"], 5);

    assert_eq!(json(&e, "item", &format!(r#"["{id}"]"#))["id"], id.as_str());
    assert_eq!(call(&e, "item", r#"["inexistente"]"#), "snull");

    let req = json(&e, "playback_request", &format!(r#"["{id}"]"#));
    assert!(req["url"].as_str().unwrap().contains("/movie/"));
    assert_eq!(req["live"], false);

    assert_eq!(json(&e, "search", r#"["canal",20]"#).as_array().unwrap().len(), 2);
    assert_eq!(json(&e, "series_info", &format!(r#"["{}"]"#, json(&e, "items_page", r#"["series","",0,5]"#)["items"][0]["id"].as_str().unwrap()))["seasons"][0]["episodes"].as_array().unwrap().len(), 1);
}

#[test]
fn contagem_por_lista_chega_para_a_tela_de_ajustes() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();

    let counts = json(&e, "source_counts", &format!(r#"["{id}"]"#));
    assert_eq!(counts, serde_json::json!({"live": 2, "vod": 2, "series": 1}));

    let other = e.add_source_m3u_bytes("Outra".into(), LIST.as_bytes().to_vec()).unwrap();
    call(&e, "use_only_source", &format!(r#"["{other}"]"#));
    assert_eq!(call(&e, "source_enabled", &format!(r#"["{id}"]"#)), "b0");
    assert_eq!(call(&e, "source_enabled", &format!(r#"["{other}"]"#)), "b1");
    call(&e, "enable_all_sources", "[]");
    assert_eq!(call(&e, "source_enabled", &format!(r#"["{id}"]"#)), "b1");
}

#[test]
fn metodo_desconhecido_e_neutro_e_tipos_voltam_marcados() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert_eq!(call(&e, "metodo_que_nao_existe", "[]"), "u");
    assert_eq!(call(&e, "has_pin", "[]"), "b0");
    assert_eq!(call(&e, "sensitive_allowed", "[]"), "b1");
    assert!(call(&e, "seek_step_ms", "[1]").starts_with('n'));
    assert!(json(&e, "profiles", "[]")["profiles"].is_array());
    // argumentos inválidos não derrubam a ponte
    assert!(call(&e, "categories", "isto não é json").starts_with('e'));
    // a navegação passa pelo reduzidor
    assert_eq!(json(&e, "dispatch", r#"["{\"type\":\"navigate\",\"screen\":\"movies\"}"]"#), Value::Array(vec![]));
    assert_eq!(json(&e, "snapshot_json", "[]")["screen"], "movies");
}

#[test]
fn url_da_fonte_sai_sem_credenciais_no_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(id);
    e.add_source_m3u("Com senha".into(), "http://u:segredo@h.invalid/l.m3u?password=xyz&a=1".into(), None, None).ok();
    let txt = call(&e, "snapshot_json", "[]");
    // a fonte com credenciais PRECISA estar no snapshot (senão o teste não prova nada) e sair mascarada
    assert!(txt.contains("Com senha") && txt.contains("h.invalid"), "{txt}");
    assert!(!txt.contains("segredo") && !txt.contains("xyz"), "{txt}");
}

#[test]
fn perfil_infantil_so_ve_as_categorias_liberadas_e_o_total_bate() {
    use iptv_ffi::{ChildCategoryGrant, ChildProfilePolicy, MediaKind};
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(id.clone());
    e.set_pin("1234".into()).unwrap();
    assert_eq!(call(&e, "has_pin", "[]"), "b1");
    assert_eq!(json(&e, "snapshot_json", "[]")["has_pin"], true);
    assert_eq!(json(&e, "snapshot_json", "[]")["unlocked"], false);
    assert_eq!(call(&e, "unlock", r#"["0000"]"#), "b0");
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(json(&e, "snapshot_json", "[]")["unlocked"], true);
    let adult = e.snapshot().profile_id;
    let kid = e.add_profile("Criança".into()).unwrap();
    let pol = ChildProfilePolicy { child: true, allowed: vec![] };
    e.set_child_policy(kid, pol, "1234".into()).unwrap();
    // sem nenhuma categoria liberada, nada aparece e o total acompanha
    e.select_profile(kid).unwrap();
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(page["total"], 0);
    assert!(page["items"].as_array().unwrap().is_empty());
    assert_eq!(json(&e, "snapshot_json", "[]")["counts"]["vod"], 0);
    // libera a categoria de filmes: aparecem os dois e o total é 2
    e.select_profile_with_pin(adult, "1234".into()).unwrap();
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    let grant = ChildCategoryGrant { source_id: id, kind: MediaKind::Movie, category_id: cat };
    e.set_child_policy(kid, ChildProfilePolicy { child: true, allowed: vec![grant] }, "1234".into()).unwrap();
    e.select_profile(kid).unwrap();
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(page["total"], 2);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(json(&e, "items_page", r#"["series","",0,10]"#)["total"], 0);
    assert_eq!(call(&e, "sensitive_allowed", "[]"), "b0");
    assert_eq!(call(&e, "can_access_resume", r#"["x",""]"#), "b0");
}

fn engine_with_list() -> (tempfile::TempDir, Arc<Engine>, String) {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(id.clone());
    (dir, e, id)
}

#[test]
fn troca_de_perfil_pela_ponte_e_volta_travado() {
    let (_d, e, _id) = engine_with_list();
    let adult = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "has_pin", "[]"), "b1");
    assert_eq!(call(&e, "add_profile", r#"["novo","Crianca"]"#), "u");
    let list = json(&e, "profiles", "[]");
    let kid = list["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Crianca").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "configure_child", &format!(r#"["{kid}",true,"1234"]"#)), "u");
    // adulto desbloqueia, vai para a criança: o perfil NATIVO muda e a sessão trava
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(json(&e, "snapshot_json", "[]")["unlocked"], true);
    assert_eq!(call(&e, "select_profile", &format!(r#"["{kid}"]"#)), "u");
    assert_eq!(json(&e, "profiles", "[]")["active"], kid.as_str());
    assert_eq!(call(&e, "sensitive_allowed", "[]"), "b0");
    // voltar ao adulto pede o PIN e erra alto (x...) se for errado
    assert!(call(&e, "select_profile_with_pin", &format!(r#"["{adult}","0000"]"#)).starts_with('x'));
    assert!(call(&e, "select_profile", &format!(r#"["{adult}"]"#)).starts_with('x'));
    assert_eq!(json(&e, "profiles", "[]")["active"], kid.as_str());
    assert_eq!(call(&e, "select_profile_with_pin", &format!(r#"["{adult}","1234"]"#)), "u");
    assert_eq!(json(&e, "profiles", "[]")["active"], adult.as_str());
    // adulto -> criança -> adulto volta TRAVADO
    assert_eq!(json(&e, "snapshot_json", "[]")["unlocked"], false);
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(json(&e, "snapshot_json", "[]")["unlocked"], false);
    // método de perfil/PIN desconhecido nunca vira sucesso silencioso
    assert!(call(&e, "set_profile_inventado", "[]").starts_with('x'));
    assert!(call(&e, "select_profile", r#"["999"]"#).starts_with('x'));
    assert!(call(&e, "profile_pin_wait_seconds", &format!(r#"["{adult}"]"#)).starts_with('n'));
}

#[test]
fn categoria_bloqueada_por_pin_devolve_locked_ate_desbloquear() {
    let (_d, e, _id) = engine_with_list();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    let locked = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#));
    assert_eq!(locked["locked"], true);
    assert_eq!(locked["total"], 0);
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let open = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#));
    assert_eq!(open["total"], 2);
    assert_eq!(open["items"].as_array().unwrap().len(), 2);
    // trancar de novo: volta o aviso, e o item some de `item`
    let id = open["items"][0]["id"].as_str().unwrap().to_string();
    assert_ne!(call(&e, "item", &format!(r#"["{id}"]"#)), "snull");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#))["locked"], true);
    assert_eq!(call(&e, "item", &format!(r#"["{id}"]"#)), "snull");
    assert_eq!(call(&e, "vod_info", &format!(r#"["{id}"]"#)), "snull");
}

#[test]
fn desbloqueio_de_categoria_pela_ponte_e_revisao_de_acesso() {
    let (_d, e, _id) = engine_with_list();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    // PIN errado devolve falso (não lança) e não libera nada
    assert_eq!(call(&e, "unlock", r#"["0000"]"#), "b0");
    // desbloquear sem a sessão liberada lança: a página mantém o estado real
    assert!(call(&e, "set_category_locked", &format!(r#"["{cat}",false]"#)).starts_with('x'));
    let rev = |e: &Engine| call(e, "access_revision", "[]")[1..].parse::<f64>().unwrap();
    let before = rev(&e);
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let after_unlock = rev(&e);
    assert!(after_unlock > before, "unlock deve invalidar tickets em voo");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert!(rev(&e) > after_unlock, "lock_now deve invalidar tickets em voo");
    // liberada a sessão, o desbloqueio fica gravado: depois de travar de novo a categoria continua aberta
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",false]"#)), "u");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    let page = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#));
    assert_eq!(page["locked"], Value::Null);
    assert_eq!(page["total"], 2);
}

#[test]
fn sem_pin_categoria_bloqueada_fica_aberta_como_no_wasm() {
    let (_d, e, _id) = engine_with_list();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    // PIN removido (novo vazio): a categoria segue marcada, mas sem PIN tudo abre
    assert_eq!(call(&e, "change_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "has_pin", "[]"), "b0");
    let page = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#));
    assert_eq!(page["total"], 2);
    let id = page["items"][0]["id"].as_str().unwrap().to_string();
    assert_ne!(call(&e, "item", &format!(r#"["{id}"]"#)), "snull");
    // e dá para tirar a marca sem PIN
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",false]"#)), "u");
}

#[test]
fn episodio_de_serie_em_categoria_bloqueada_segue_a_serie() {
    let (_d, e, _id) = engine_with_list();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["series"]"#)[0]["id"].as_str().unwrap().to_string();
    let series = json(&e, "items_page", &format!(r#"["series","{cat}",0,10]"#))["items"][0]["id"].as_str().unwrap().to_string();
    let info = json(&e, "series_info", &format!(r#"["{series}"]"#));
    let episode = info["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string();
    assert_ne!(call(&e, "item", &format!(r#"["{episode}"]"#)), "snull");
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    assert_eq!(call(&e, "item", &format!(r#"["{episode}"]"#)), "snull");
    assert_eq!(call(&e, "series_info", &format!(r#"["{series}"]"#)), "snull");
    assert!(!call(&e, "playback_request", &format!(r#"["{episode}"]"#)).starts_with('s'));
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_ne!(call(&e, "item", &format!(r#"["{episode}"]"#)), "snull");
}

#[test]
fn metodo_guardado_e_lista_explicita() {
    let (_d, e, _id) = engine_with_list();
    // `unlock` não é guardado: erro vira falso, nunca exceção
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b0");
    // método de perfil desconhecido continua lançando
    assert!(call(&e, "set_profile_inventado", "[]").starts_with('x'));
}

#[test]
fn ticket_e_favoritos_respeitam_a_sessao_travada() {
    let (_d, e, src) = engine_with_list();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    let id = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#))["items"][0]["id"].as_str().unwrap().to_string();
    e.set_favorite(iptv_ffi::MediaKind::Movie, src, id.clone(), true).unwrap();
    assert_eq!(json(&e, "favorites", "[50]").as_array().unwrap().len(), 1);
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    // sessão travada: o favorito some
    assert_eq!(json(&e, "favorites", "[50]").as_array().unwrap().len(), 0);
    // liberada: aparece, toca, e o ticket vale até travar de novo
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(json(&e, "favorites", "[50]").as_array().unwrap().len(), 1);
    let req = json(&e, "playback_request", &format!(r#"["{id}"]"#));
    let ticket = req["access_ticket"].as_u64().unwrap();
    assert_eq!(call(&e, "confirm_playback", &format!(r#"["{id}",{ticket}]"#)), "b1");
    assert_eq!(call(&e, "confirm_playback", &format!(r#"["{id}",1.5]"#)), "b0");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(call(&e, "confirm_playback", &format!(r#"["{id}",{ticket}]"#)), "b0");
    // PIN errado também invalida o ticket de uma sessão que estava liberada
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let ticket = json(&e, "playback_request", &format!(r#"["{id}"]"#))["access_ticket"].as_u64().unwrap();
    assert_eq!(call(&e, "unlock", r#"["0000"]"#), "b0");
    assert_eq!(call(&e, "confirm_playback", &format!(r#"["{id}",{ticket}]"#)), "b0");
}

#[test]
fn sessao_liberada_inclui_categoria_bloqueada_sem_categoria_e_em_continuar_assistindo() {
    let (_d, e, src) = engine_with_list();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    let id = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#))["items"][0]["id"].as_str().unwrap().to_string();
    e.save_progress(iptv_ffi::MediaKind::Movie, src, id.clone(), 40, Some(100)).unwrap();
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    // sessão travada: fora das duas listas
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 0);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 0);
    // liberada: entram, como no wasm
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(page["total"], 2);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
    // travada de novo: somem outra vez; o app Compose (função nativa) nunca os inclui
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 0);
    assert!(e.continue_watching(10).unwrap().is_empty());
}

// ------------------------------------------------------------------ versões

/// Lista com títulos que existem em mais de uma lista (e duas versões na mesma lista): "Filme Bom (2020)".
fn list_of(host: &str, movies: &[&str]) -> Vec<u8> {
    let mut out = String::from("#EXTM3U\n");
    for (n, title) in movies.iter().enumerate() {
        out.push_str(&format!("#EXTINF:-1 group-title=\"Filmes\",{title}\nhttp://{host}/movie/u/p/{n}.mp4\n"));
    }
    out.into_bytes()
}

/// Duas listas: A tem "Filme Bom" em HD e 4K; B o tem dublado. Cada uma tem um título só dela.
fn engine_with_two_lists() -> (tempfile::TempDir, Arc<Engine>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let a = e.add_source_m3u_bytes("A".into(), list_of("a.invalid", &["Filme Bom (2020) HD", "So em A (2019)", "Filme Raro (2018)", "Filme Bom (2020) 4K"])).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), list_of("b.invalid", &["Filme Bom (2020) DUB", "So em B (2021)"])).unwrap();
    e.set_active_source(a.clone());
    assert!(e.wait_idle(20_000));
    (dir, e, a, b)
}

fn names(v: &Value) -> Vec<String> {
    v["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap().to_string()).collect()
}

fn id_named(e: &Engine, query: &str) -> String {
    let all = json(e, "items_page", r#"["vod","",0,50]"#);
    all["items"].as_array().unwrap().iter().find(|i| i["name"].as_str().unwrap().contains(query)).unwrap_or_else(|| panic!("sem {query}"))["id"].as_str().unwrap().to_string()
}

#[test]
fn grade_agrupa_titulos_iguais_entre_listas_e_na_mesma_lista() {
    let (_d, e, a, b) = engine_with_two_lists();
    // 3 versões de "Filme Bom" (2 em A, 1 em B) viram 1; 6 linhas brutas, 4 objetos
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(page["total"], 4);
    assert_eq!(names(&page), ["Filme Bom (2020) HD", "So em A (2019)", "Filme Raro (2018)", "So em B (2021)"]);
    // páginas por deslocamento pulam as repetidas sem perder nem repetir ninguém
    assert_eq!(names(&json(&e, "items_page", r#"["vod","",1,2]"#)), ["So em A (2019)", "Filme Raro (2018)"]);
    assert_eq!(names(&json(&e, "items_page", r#"["vod","",3,5]"#)), ["So em B (2021)"]);
    assert_eq!(json(&e, "items_page", r#"["vod","",4,5]"#)["items"].as_array().unwrap().len(), 0);
    // a categoria única reúne as duas listas; a contagem é de linhas (como o wasm), a grade é de objetos
    let cats = json(&e, "categories", r#"["vod"]"#);
    assert_eq!(cats.as_array().unwrap().len(), 1);
    assert_eq!(cats[0]["count"], 6);
    let cat = cats[0]["id"].as_str().unwrap().to_string();
    let in_cat = json(&e, "items_page", &format!(r#"["vod","{cat}",0,10]"#));
    assert_eq!(in_cat["total"], 4);
    assert_eq!(names(&in_cat).len(), 4);
    assert_eq!(json(&e, "snapshot_json", "[]")["counts"]["vod"], 6);
    // desligar a lista B tira a versão dela e o título só dela
    assert_eq!(call(&e, "source_enabled", &format!(r#"["{b}"]"#)), "b1");
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",false]"#)), "u");
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "source_enabled", &format!(r#"["{b}"]"#)), "b0");
    let only_a = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(only_a["total"], 3);
    assert_eq!(names(&only_a), ["Filme Bom (2020) HD", "So em A (2019)", "Filme Raro (2018)"]);
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",true]"#)), "u");
    assert!(e.wait_idle(20_000));
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 4);
    let _ = a;
}

#[test]
fn busca_agrupa_versoes_e_usa_a_escolhida() {
    let (_d, e, _a, b) = engine_with_two_lists();
    let found = json(&e, "search", r#"["filme bom",20]"#);
    assert_eq!(found.as_array().unwrap().len(), 1, "as 3 versões são um resultado só: {found}");
    assert_eq!(json(&e, "search", r#"["so em",20]"#).as_array().unwrap().len(), 2);
    // escolhe a versão da lista B: grade e busca passam a mostrá-la, e o total não muda
    let dub = json(&e, "versions", &format!(r#"["{}"]"#, id_named(&e, "Filme Bom")));
    let dub_id = dub.as_array().unwrap().iter().find(|v| v["source"] == b.as_str()).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "choose_version", &format!(r#"["{dub_id}"]"#)), "u");
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(page["total"], 4);
    assert_eq!(names(&page)[0], "Filme Bom (2020) DUB");
    assert_eq!(json(&e, "search", r#"["filme bom",20]"#)[0]["id"], dub_id.as_str());
}

#[test]
fn versoes_oferecem_a_proxima_fonte_igual_ao_wasm() {
    let (_d, e, a, b) = engine_with_two_lists();
    let id = id_named(&e, "Filme Bom");
    let list = json(&e, "versions", &format!(r#"["{id}"]"#));
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|v| v["source"].is_string() && v["name"].as_str().unwrap().starts_with("Filme Bom")));
    assert!(list.iter().any(|v| v["source"] == a.as_str()) && list.iter().any(|v| v["source"] == b.as_str()));
    // a página (`nextVersion`) pega a primeira ainda não tentada: tentando uma a uma, nunca repete e acaba em 3
    let mut tried = vec![id.clone()];
    for _ in 0..2 {
        let next = list.iter().map(|v| v["id"].as_str().unwrap()).find(|v| !tried.contains(&v.to_string())).expect("ainda há fonte para tentar");
        tried.push(next.to_string());
    }
    assert!(list.iter().all(|v| tried.contains(&v["id"].as_str().unwrap().to_string())));
    // a lista é a mesma partindo de qualquer versão
    for v in list {
        let again = json(&e, "versions", &format!(r#"["{}"]"#, v["id"].as_str().unwrap()));
        let mut ids: Vec<_> = again.as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect();
        ids.sort();
        let mut want: Vec<_> = list.iter().map(|x| x["id"].as_str().unwrap().to_string()).collect();
        want.sort();
        assert_eq!(ids, want);
    }
    // irmãs: as outras versões, sem o próprio id; título sem versões não tem irmãs
    let siblings = json(&e, "version_siblings", &format!(r#"["{id}"]"#));
    assert_eq!(siblings.as_array().unwrap().len(), 2);
    assert!(!siblings.as_array().unwrap().iter().any(|s| *s == id.as_str()));
    let single = id_named(&e, "So em A");
    assert_eq!(json(&e, "version_siblings", &format!(r#"["{single}"]"#)), Value::Array(vec![]));
    assert_eq!(json(&e, "versions", &format!(r#"["{single}"]"#)).as_array().unwrap().len(), 1);
    // escolher uma versão grava a preferida e o `choose_version` de id desconhecido não vira sucesso silencioso
    assert!(!call(&e, "choose_version", r#"["nao-existe"]"#).starts_with('s'));
}

#[test]
fn dedup_incremental_so_refaz_o_hash_da_lista_atualizada() {
    let (dir, e, a, b) = engine_with_two_lists();
    let scans = |e: &Engine| call(e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    let initial = scans(&e);
    assert_eq!(initial, 4, "uma verificação por lista e tipo (vod/series)");
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 4);
    // outras páginas, busca e versões reaproveitam
    json(&e, "items_page", r#"["vod","",1,2]"#);
    json(&e, "search", r#"["filme",20]"#);
    assert_eq!(scans(&e), initial);
    // atualizar só a lista B (arquivo novo + geração nova): só B é verificada de novo, e o resultado muda
    let file = dir.path().join("lists").join(format!("{b}.m3u"));
    std::fs::write(&file, list_of("b.invalid", &["Filme Bom (2020) DUB", "So em B (2021)", "Filme Raro (2018) LEG"])).unwrap();
    e.refresh_source(b.clone());
    assert!(e.wait_idle(20_000));
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(scans(&e), initial + 2, "A reaproveitada pela geração; só B refeita");
    assert_eq!(page["total"], 4, "Filme Raro de B agora agrupa com o de A");
    let _ = a;
}

#[test]
fn superseded_version_build_before_publish_does_not_double_count_scans() {
    use std::sync::Condvar;
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();

    // Pausa a 1ª montagem (só A) dentro de `writer.post` antes de travar `web_versions`
    let pub_gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let pub_gate_h = Arc::clone(&pub_gate);
    let pub_fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pub_fired_h = Arc::clone(&pub_fired);
    e.set_web_before_publish_hook(Some(Arc::new(move || {
        if pub_fired_h.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let (mtx, cv) = &*pub_gate_h;
        let mut g = mtx.lock().unwrap();
        g.0 = true;
        cv.notify_all();
        while !g.1 {
            g = cv.wait(g).unwrap();
        }
    })));

    let a = e.add_source_m3u_bytes("A".into(), list_of("a.invalid", &["Filme Bom (2020) HD", "So em A (2019)", "Filme Raro (2018)", "Filme Bom (2020) 4K"])).unwrap();
    {
        let (mtx, cv) = &*pub_gate;
        let mut g = mtx.lock().unwrap();
        while !g.0 {
            g = cv.wait(g).unwrap();
        }
    }

    // Com A parada antes da publicação, B inicia a 2ª montagem e termina `distinct_tkeys` sem ver `source_tkeys` de A
    let scan_done = Arc::new((Mutex::new(false), Condvar::new()));
    let scan_done_h = Arc::clone(&scan_done);
    e.set_web_after_scan_hook(Some(Arc::new(move || {
        let (mtx, cv) = &*scan_done_h;
        *mtx.lock().unwrap() = true;
        cv.notify_all();
    })));
    let _b = e.add_source_m3u_bytes("B".into(), list_of("b.invalid", &["Filme Bom (2020) DUB", "So em B (2021)"])).unwrap();
    {
        let (mtx, cv) = &*scan_done;
        let mut g = mtx.lock().unwrap();
        while !*g {
            g = cv.wait(g).unwrap();
        }
    }

    e.set_web_before_publish_hook(None);
    e.set_web_after_scan_hook(None);
    {
        let (mtx, cv) = &*pub_gate;
        let mut g = mtx.lock().unwrap();
        g.1 = true;
        cv.notify_all();
    }
    e.set_active_source(a);
    assert!(e.wait_idle(20_000));
    let scans = call(&e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    assert_eq!(scans, 4, "montagem substituída não pode inflar version_scans");
}

fn save(e: &Engine, source: &str, id: &str, pos: i64) {
    e.save_progress(iptv_ffi::MediaKind::Movie, source.into(), id.into(), pos, Some(100)).unwrap();
}

#[test]
fn progresso_e_continuar_assistindo_valem_para_o_objeto() {
    let (_d, e, a, b) = engine_with_two_lists();
    let versions = json(&e, "versions", &format!(r#"["{}"]"#, id_named(&e, "Filme Bom")));
    let find = |source: &str, name: &str| versions.as_array().unwrap().iter().find(|v| v["source"] == source && v["name"].as_str().unwrap().contains(name)).unwrap()["id"].as_str().unwrap().to_string();
    let (hd, dub) = (find(&a, "HD"), find(&b, "DUB"));
    // 40 s no HD da lista A: o detalhe de qualquer versão (a dublada, da lista B) já retoma de 40 s
    save(&e, &a, &hd, 40);
    assert_eq!(json(&e, "item", &format!(r#"["{dub}"]"#))["pos"], 40);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
    // 60 s na versão dublada (depois): o título aparece uma vez, com o progresso mais recente
    std::thread::sleep(std::time::Duration::from_millis(1100));
    save(&e, &b, &dub, 60);
    let cont = json(&e, "continue_watching", "[10]");
    assert_eq!(cont.as_array().unwrap().len(), 1, "sem duplicar o título: {cont}");
    assert_eq!(cont[0]["id"], dub.as_str());
    assert_eq!(cont[0]["pos"], 60);
    assert_eq!(json(&e, "item", &format!(r#"["{hd}"]"#))["pos"], 60);
    // concluir uma versão depois tira o título da lista e zera a retomada de todas
    std::thread::sleep(std::time::Duration::from_millis(1100));
    save(&e, &b, &dub, 98);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 0);
    assert!(json(&e, "item", &format!(r#"["{hd}"]"#)).get("pos").is_none());
    // desligar a fonte de uma entrada em andamento tira ela de continuar assistindo (como o wasm)
    let only_b = id_named(&e, "So em B");
    save(&e, &b, &only_b, 50);
    assert!(json(&e, "continue_watching", "[10]").as_array().unwrap().iter().any(|i| i["id"] == only_b.as_str()));
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",false]"#)), "u");
    assert!(!json(&e, "continue_watching", "[10]").as_array().unwrap().iter().any(|i| i["id"] == only_b.as_str()));
}
#[test]
fn series_iguais_em_duas_listas_tambem_viram_um_objeto() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list = |host: &str, quality: &str| {
        format!("#EXTM3U\n#EXTINF:-1 group-title=\"Series\",Serie Boa (2019) {quality} S01E01 - Piloto\nhttp://{host}/series/u/p/1.mkv\n#EXTINF:-1 group-title=\"Series\",Serie Boa (2019) {quality} S01E02 - Segundo\nhttp://{host}/series/u/p/2.mkv\n#EXTINF:-1 group-title=\"Series\",Outra Serie S01E01 - Unico\nhttp://{host}/series/u/p/3.mkv\n").into_bytes()
    };
    let a = e.add_source_m3u_bytes("A".into(), list("a.invalid", "")).unwrap();
    e.add_source_m3u_bytes("B".into(), list("b.invalid", "")).unwrap();
    e.set_active_source(a);
    assert!(e.wait_idle(20_000));
    let page = json(&e, "items_page", r#"["series","",0,10]"#);
    // "Serie Boa" (2019) nas duas listas é um objeto só; "Outra Serie" (sem ano) nunca junta
    let titles = names(&page);
    assert_eq!(titles.iter().filter(|t| t.starts_with("Serie Boa")).count(), 1, "{titles:?}");
    assert_eq!(titles.iter().filter(|t| t.starts_with("Outra Serie")).count(), 2, "{titles:?}");
    assert_eq!(page["total"], 3);
    assert_eq!(json(&e, "search", r#"["serie boa",20]"#).as_array().unwrap().len(), 1);
    let id = page["items"].as_array().unwrap().iter().find(|i| i["name"].as_str().unwrap().starts_with("Serie Boa")).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(json(&e, "versions", &format!(r#"["{id}"]"#)).as_array().unwrap().len(), 2);
}

#[test]
fn b1_bloqueio_e_ocultacao_alcancam_todas_as_listas_e_categoria_exclusiva_da_lista_b() {
    use iptv_ffi::MediaKind;
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Acao\",Filme Comum (2020) HD\nhttp://a.invalid/movie/u/p/1.mp4\n\
#EXTINF:-1 group-title=\"Livres\",Filme Aberto (2020) HD\nhttp://a.invalid/movie/u/p/2.mp4\n\
#EXTINF:-1 group-title=\"Livres\",Outro Aberto (2021)\nhttp://a.invalid/movie/u/p/3.mp4\n";
    let list_b = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Acao\",Filme Comum (2020) DUB\nhttp://b.invalid/movie/u/p/1.mp4\n\
#EXTINF:-1 group-title=\"Acao\",Exclusivo Acao B (2021)\nhttp://b.invalid/movie/u/p/2.mp4\n\
#EXTINF:-1 group-title=\"Acao\",Filme Aberto (2020) DUB\nhttp://b.invalid/movie/u/p/3.mp4\n\
#EXTINF:-1 group-title=\"RestritaB\",So Restrita B (2022)\nhttp://b.invalid/movie/u/p/4.mp4\n\
#EXTINF:-1 group-title=\"Oculta\",Escondido B (2022)\nhttp://b.invalid/movie/u/p/5.mp4\n";
    let a = e.add_source_m3u_bytes("A".into(), list_a.as_bytes().to_vec()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), list_b.as_bytes().to_vec()).unwrap();
    e.set_active_source(a.clone());

    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");

    // 1. Categoria "Acao" existe nas duas listas: bloquear com A ativa deve bloquear em A e em B
    assert_eq!(call(&e, "set_category_locked", r#"["Acao",true]"#), "u");
    let page = json(&e, "items_page", r#"["vod","",0,20]"#);
    let titles = names(&page);
    assert!(!titles.iter().any(|t| t.contains("Filme Comum") || t.contains("Exclusivo Acao B")), "B1 falhou na grade sem categoria: {titles:?}");
    assert!(json(&e, "search", r#"["Filme Comum",10]"#).as_array().unwrap().is_empty());
    assert!(json(&e, "search", r#"["Exclusivo Acao B",10]"#).as_array().unwrap().is_empty());

    // versions e version_siblings de "Filme Aberto" (aberto em A, em "Acao" bloqueada em B) só enxergam A com sessão travada
    let aberto_a = page["items"].as_array().unwrap().iter().find(|i| i["name"].as_str().unwrap().contains("Filme Aberto")).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(json(&e, "versions", &format!(r#"["{aberto_a}"]"#)).as_array().unwrap().len(), 1);
    assert_eq!(json(&e, "version_siblings", &format!(r#"["{aberto_a}"]"#)), Value::Array(vec![]));

    // desbloqueia para pegar o id de B e salvar conclusão posterior em B (categoria bloqueada)
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let aberto_vers = json(&e, "versions", &format!(r#"["{aberto_a}"]"#));
    assert_eq!(aberto_vers.as_array().unwrap().len(), 2);
    let aberto_b = aberto_vers.as_array().unwrap().iter().find(|v| v["source"] == b.as_str()).unwrap()["id"].as_str().unwrap().to_string();
    save(&e, &a, &aberto_a, 40);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    save(&e, &b, &aberto_b, 98);
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    // Minor 3: com sessão travada, a conclusão da irmã bloqueada em B NÃO pode esconder A em continuar assistindo
    let cont_locked = json(&e, "continue_watching", "[10]");
    assert!(cont_locked.as_array().unwrap().iter().any(|i| i["id"] == aberto_a.as_str()), "vazou conclusão bloqueada: {cont_locked}");
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert!(!json(&e, "continue_watching", "[10]").as_array().unwrap().iter().any(|i| i["id"] == aberto_a.as_str()));
    assert_eq!(call(&e, "lock_now", "[]"), "u");

    // 2. Categoria que SÓ existe na lista B ("RestritaB"), com fonte A ativa: precisa ser bloqueável e ocultada
    assert_eq!(call(&e, "set_category_locked", r#"["RestritaB",true]"#), "u");
    assert_eq!(json(&e, "items_page", r#"["vod","RestritaB",0,10]"#)["locked"], true);
    let page_after = json(&e, "items_page", r#"["vod","",0,20]"#);
    assert!(!names(&page_after).iter().any(|t| t.contains("So Restrita B")), "{page_after}");
    assert!(json(&e, "search", r#"["Restrita",10]"#).as_array().unwrap().is_empty());

    // 3. Ocultar categoria também vale em todas as listas, inclusive categoria só da lista B
    e.hide_category(MediaKind::Movie, "Oculta".into(), true).unwrap();
    let cats = json(&e, "categories", r#"["vod"]"#);
    assert!(!cats.as_array().unwrap().iter().any(|c| c["id"] == "Oculta"), "Oculta devia sumir das categorias: {cats}");
    assert!(json(&e, "search", r#"["Escondido B",10]"#).as_array().unwrap().is_empty());
    let final_titles = names(&json(&e, "items_page", r#"["vod","",0,20]"#));
    assert!(!final_titles.iter().any(|t| t.contains("Escondido B")));
    // desligar A ou desbloquear "Acao" pela ponte libera as duas listas
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(call(&e, "set_category_locked", r#"["Acao",false]"#), "u");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    let unlocked_titles = names(&json(&e, "items_page", r#"["vod","",0,20]"#));
    assert!(unlocked_titles.iter().any(|t| t.contains("Exclusivo Acao B")), "{unlocked_titles:?}");
}

fn serve_http(handler: impl Fn(&str) -> Vec<u8> + Send + 'static) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            if req.method() == &tiny_http::Method::Head {
                let _ = req.respond(tiny_http::Response::empty(200));
            } else {
                let body = handler(req.url());
                let _ = req.respond(tiny_http::Response::from_data(body));
            }
        }
    });
    base
}

#[test]
fn m2_categorias_xtream_de_provedores_diferentes_nao_colidem() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let srv_a = serve_http(|url| {
        if url.contains("action=get_vod_categories") {
            r#"[{"category_id":"1","category_name":"Cinema A"}]"#.into()
        } else if url.contains("action=get_vod_streams") {
            r#"[{"name":"Filme Igual (2020) HD","stream_id":10,"category_id":"1","container_extension":"mp4"},{"name":"So No A (2020)","stream_id":11,"category_id":"1","container_extension":"mp4"}]"#.into()
        } else if url.contains("action=") {
            "[]".into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let srv_b = serve_http(|url| {
        if url.contains("action=get_vod_categories") {
            r#"[{"category_id":"1","category_name":"Adulto B"}]"#.into()
        } else if url.contains("action=get_vod_streams") {
            r#"[{"name":"Filme Igual (2020) DUB","stream_id":20,"category_id":"1","container_extension":"mp4"},{"name":"So No B (2020)","stream_id":21,"category_id":"1","container_extension":"mp4"}]"#.into()
        } else if url.contains("action=") {
            "[]".into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let a = e.add_source_xtream("ProvA".into(), srv_a, "u".into(), "p".into(), None, None).unwrap();
    let b = e.add_source_xtream("ProvB".into(), srv_b, "u".into(), "p".into(), None, None).unwrap();
    assert!(e.wait_idle(20_000));
    e.set_active_source(a.clone());

    let cats = json(&e, "categories", r#"["vod"]"#);
    let arr = cats.as_array().unwrap();
    assert_eq!(arr.len(), 2, "ids Xtream não podem fundir: {cats}");
    let cat_a = format!("{a}:1");
    let cat_b = format!("{b}:1");
    assert!(arr.iter().any(|c| c["id"] == cat_a.as_str() && c["name"] == "Cinema A"));
    assert!(arr.iter().any(|c| c["id"] == cat_b.as_str() && c["name"] == "Adulto B"));

    // escolher a versão da fonte B não pode invadir a categoria da fonte A (`web_chosen` com filtro de categoria)
    let page_all = json(&e, "items_page", r#"["vod","",0,10]"#);
    let igual_a = page_all["items"].as_array().unwrap().iter().find(|i| i["name"].as_str().unwrap().contains("Filme Igual")).unwrap()["id"].as_str().unwrap().to_string();
    let vers = json(&e, "versions", &format!(r#"["{igual_a}"]"#));
    let igual_b = vers.as_array().unwrap().iter().find(|v| v["source"] == b.as_str()).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "choose_version", &format!(r#"["{igual_b}"]"#)), "u");
    let in_cat_a = json(&e, "items_page", &format!(r#"["vod","{cat_a}",0,10]"#));
    assert!(in_cat_a["items"].as_array().unwrap().iter().all(|i| i["cat"] == cat_a.as_str()), "B não pode aparecer dentro da cat A: {in_cat_a}");

    // bloquear `{b}:1` NÃO bloqueia `{a}:1`
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat_b}",true]"#)), "u");
    assert_eq!(json(&e, "items_page", &format!(r#"["vod","{cat_b}",0,10]"#))["locked"], true);
    let open_a = json(&e, "items_page", &format!(r#"["vod","{cat_a}",0,10]"#));
    assert_eq!(open_a["total"], 2, "{open_a}");
    let open_all = names(&json(&e, "items_page", r#"["vod","",0,10]"#));
    assert!(!open_all.iter().any(|t| t.contains("So No B")), "{open_all:?}");
}

#[test]
fn m3_mudar_notas_imdb_e_invalidate_recomputam_dedup_por_nota() {
    let gz = |t: &str| {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(t.as_bytes()).unwrap();
        enc.finish().unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let a = e.add_source_m3u_bytes("A".into(), list_of("a.invalid", &["Filme Alfa (2020) HD", "Filme Bom (2020) HD"])).unwrap();
    e.add_source_m3u_bytes("B".into(), list_of("b.invalid", &["Filme Bom (2020) DUB"])).unwrap();
    e.set_active_source(a);
    assert!(e.wait_idle(20_000));

    // Antes de ter notas no banco: filtro por nota >= 7.0 devolve 0 (e isso entra no cache)
    let before = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",70]"#);
    assert_eq!(before["total"], 0);
    let before_all = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",0]"#);
    assert_eq!(before_all["total"], 2);

    let basics = gz("tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\ntt7\tmovie\tFilme Bom\tFilme Bom\t0\t2020\t\\N\t100\tDrama\n");
    let ratings = gz("tconst\taverageRating\tnumVotes\ntt7\t8.4\t150000\n");
    let akas = gz("titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n");
    let imdb_srv = serve_http(move |url| match url {
        "/title.basics.tsv.gz" => basics.clone(),
        "/title.ratings.tsv.gz" => ratings.clone(),
        "/title.akas.tsv.gz" => akas.clone(),
        _ => Vec::new(),
    });
    e.imdb_set_mirror(imdb_srv).unwrap();
    assert!(e.imdb_auto_check());
    assert!(e.wait_idle(30_000));

    // Depois da carga de notas, ratings_revision mudou: `hidden` e `TOTALS` precisam recomputar
    let after = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",70]"#);
    assert_eq!(after["total"], 1, "cache antigo devolveu 0 sem recomputar: {after}");
    assert!(after["items"][0]["name"].as_str().unwrap().starts_with("Filme Bom"));
    let sorted = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",0]"#);
    assert_eq!(sorted["total"], 2);
    assert!(sorted["items"][0]["name"].as_str().unwrap().starts_with("Filme Bom"));
    assert_eq!(sorted["items"][0]["imdb"]["r"], 8.4);
    assert_eq!(call(&e, "invalidate", "[]"), "u");
}

#[test]
fn menores_remocao_fonte_desconhecido_continue_paginado_e_ids_iguais() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();

    // Minor 1: remover fonte e readicionar na mesma geração 1 não reaproveita hashes antigos
    let body = Arc::new(Mutex::new(list_of("srv.invalid", &["Unico V1 (2020)", "Outro (2021)"])));
    let body_srv = body.clone();
    let url = format!("{}/lista.m3u", serve_http(move |_| body_srv.lock().unwrap().clone()));
    let s1 = e.add_source_m3u("Din".into(), url.clone(), None, None).unwrap();
    assert!(e.wait_idle(20_000));
    e.set_active_source(s1.clone());
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 2);
    e.remove_source(s1).unwrap();
    *body.lock().unwrap() = list_of("srv.invalid", &["Unico V1 (2020)", "Unico V1 (2020) HD", "Terceiro (2022)"]);
    let s1_re = e.add_source_m3u("Din".into(), url, None, None).unwrap();
    assert!(e.wait_idle(20_000));
    e.set_active_source(s1_re.clone());
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 2, "hashes da geração 1 antiga contaminaram a fonte readicionada");
    e.remove_source(s1_re).unwrap();

    // Minor 2 + Minor 4 + Minor 6 + Minor 7
    let same_m3u_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Filmes\",Filme Igual (2020)\nhttp://shared.invalid/movie/u/p/77.mp4\n\
#EXTINF:-1 group-title=\"Filmes\",Aberto Um (2020)\nhttp://a.invalid/movie/u/p/101.mp4\n\
#EXTINF:-1 group-title=\"Filmes\",Aberto Dois (2021)\nhttp://a.invalid/movie/u/p/102.mp4\n\
#EXTINF:-1 group-title=\"Series\",Serie Colisao (2022) S01E01 - EpA\nhttp://a.invalid/series/u/p/1.mkv\n";
    let mut same_m3u_b = String::from("#EXTM3U\n\
#EXTINF:-1 group-title=\"Filmes\",Filme Igual (2020)\nhttp://shared.invalid/movie/u/p/77.mp4\n\
#EXTINF:-1 group-title=\"Series\",Serie Colisao (2022) S01E01 - EpB\nhttp://b.invalid/series/u/p/2.mkv\n");
    for i in 0..12 {
        same_m3u_b.push_str(&format!("#EXTINF:-1 group-title=\"Filmes\",Desligado {i} (2020)\nhttp://b.invalid/movie/u/p/d{i}.mp4\n"));
    }
    let a = e.add_source_m3u_bytes("A".into(), same_m3u_a.as_bytes().to_vec()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), same_m3u_b.as_bytes().to_vec()).unwrap();
    e.set_active_source(a.clone());
    assert!(e.wait_idle(20_000));

    // Minor 2: version_siblings de desconhecido ou bloqueado devolve [] (igual ao wasm)
    assert_eq!(json(&e, "version_siblings", r#"["nao-existe"]"#), Value::Array(vec![]));
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "set_category_locked", r#"["Filmes",true]"#), "u");
    let aberto1_raw = {
        assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
        id_named(&e, "Aberto Um")
    };
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(json(&e, "version_siblings", &format!(r#"["{aberto1_raw}"]"#)), Value::Array(vec![]));
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(call(&e, "set_category_locked", r#"["Filmes",false]"#), "u");
    assert_eq!(call(&e, "lock_now", "[]"), "u");

    // Minor 7 e estabilidade de ids:
    // - Séries com servidores distintos usam `vsrc:` estável por ordem de `source_id` (não muda ao trocar a fonte ativa)
    // - Filmes M3U com a mesma URL têm o mesmo id sem `vsrc:` (progresso salvo não se perde ao desligar/trocar a ativa)
    let serie_id_a = json(&e, "items_page", r#"["series","",0,10]"#)["items"][0]["id"].as_str().unwrap().to_string();
    let serie_vers = json(&e, "versions", &format!(r#"["{serie_id_a}"]"#));
    assert_eq!(serie_vers.as_array().unwrap().len(), 2);
    let serie_id_b = serie_vers.as_array().unwrap().iter().find(|v| v["source"] == b.as_str()).unwrap()["id"].as_str().unwrap().to_string();
    assert_ne!(serie_id_a, serie_id_b, "segunda fonte de série precisa de id qualificado para abrir os episódios certos");
    e.set_active_source(b.clone());
    assert!(e.wait_idle(20_000));
    let serie_vers_reordered = json(&e, "versions", &format!(r#"["{serie_id_b}"]"#));
    let serie_id_a2 = serie_vers_reordered.as_array().unwrap().iter().find(|v| v["source"] == a.as_str()).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(serie_id_a2, serie_id_a, "vsrc: não pode depender da fonte ativa");
    e.set_active_source(a.clone());
    assert!(e.wait_idle(20_000));

    let ep_a = json(&e, "series_info", &format!(r#"["{serie_id_a}"]"#))["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string();
    let ep_b = json(&e, "series_info", &format!(r#"["{serie_id_b}"]"#))["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string();
    assert_ne!(ep_a, ep_b, "series_info na versão B precisa devolver o episódio da lista B");
    assert_eq!(call(&e, "choose_version", &format!(r#"["{serie_id_b}"]"#)), "u");
    assert_eq!(json(&e, "items_page", r#"["series","",0,10]"#)["items"][0]["id"], serie_id_b.as_str());

    let filme_igual_a = id_named(&e, "Filme Igual");
    let filme_vers = json(&e, "versions", &format!(r#"["{filme_igual_a}"]"#));
    assert_eq!(filme_vers.as_array().unwrap().len(), 2);
    let filme_igual_b = filme_vers.as_array().unwrap().iter().find(|v| v["source"] == b.as_str()).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(filme_igual_a, filme_igual_b, "cópia com mesmo id M3U (mesma URL) é o mesmo item, sem vsrc:");
    save(&e, &a, &filme_igual_a, 33);
    e.set_active_source(b.clone());
    assert_eq!(json(&e, "item", &format!(r#"["{filme_igual_a}"]"#))["pos"], 33);
    e.set_active_source(a.clone());
    assert!(e.wait_idle(20_000));
    assert!(json(&e, "playback_request", &format!(r#"["{filme_igual_b}"]"#))["url"].as_str().unwrap().contains("77.mp4"));

    // Minor 6: remove_progress e restore_progress via fachada web
    save(&e, &a, &aberto1_raw, 42);
    assert_eq!(json(&e, "item", &format!(r#"["{aberto1_raw}"]"#))["pos"], 42);
    assert_eq!(call(&e, "remove_progress", &format!(r#"["{aberto1_raw}"]"#)), "u");
    assert!(json(&e, "item", &format!(r#"["{aberto1_raw}"]"#)).get("pos").is_none());
    assert_eq!(call(&e, "restore_progress", &format!(r#"["{aberto1_raw}",42,100,1234]"#)), "u");
    assert_eq!(json(&e, "item", &format!(r#"["{aberto1_raw}"]"#))["pos"], 42);

    // Minor 4: web_continue passa de `limit * 4` (8) entradas de fonte desligada e ainda preenche `limit` (2)
    let aberto2_raw = id_named(&e, "Aberto Dois");
    save(&e, &a, &aberto2_raw, 55);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let b_items = json(&e, "items_page", r#"["vod","",0,30]"#);
    let mut saved_b = 0;
    for item in b_items["items"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        if name.starts_with("Desligado ") {
            save(&e, &b, item["id"].as_str().unwrap(), 30);
            saved_b += 1;
        }
    }
    assert_eq!(saved_b, 12);
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",false]"#)), "u");
    let cont = json(&e, "continue_watching", "[2]");
    assert_eq!(cont.as_array().unwrap().len(), 2, "precisa varrer além de limit*4 para preencher 2 itens: {cont}");
}

#[test]
fn b1_bloquear_com_b_desligada_e_categoria_nova_herdada() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list_a = "#EXTM3U\n#EXTINF:-1 group-title=\"Livres\",Filme Livre (2020)\nhttp://a.invalid/movie/1.mp4\n#EXTINF:-1 group-title=\"Adultos\",Proibido A (2020)\nhttp://a.invalid/movie/2.mp4\n";
    let list_b = "#EXTM3U\n#EXTINF:-1 group-title=\"Livres\",Livre B (2021)\nhttp://b.invalid/movie/1.mp4\n#EXTINF:-1 group-title=\"Adultos\",Proibido B (2021)\nhttp://b.invalid/movie/2.mp4\n";

    // Cenário 1: bloqueia "Adultos" com B desligada, depois liga B -> "Adultos" de B continua bloqueado na grade "todos"
    let a = e.add_source_m3u_bytes("A".into(), list_a.as_bytes().to_vec()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), list_b.as_bytes().to_vec()).unwrap();
    e.set_active_source(a.clone());
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",false]"#)), "u");
    assert_eq!(call(&e, "set_category_locked", r#"["Adultos",true]"#), "u");
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",true]"#)), "u");
    assert!(e.wait_idle(20_000));
    let titles = names(&json(&e, "items_page", r#"["vod","",0,20]"#));
    assert!(!titles.iter().any(|t| t.contains("Proibido")), "B1 vazou com B desligada ao bloquear: {titles:?}");
    assert_eq!(json(&e, "items_page", r#"["vod","Adultos",0,10]"#)["locked"], true);

    // Cenário 2: adiciona uma nova fonte C que contém "Adultos" (categoria nova herda `locked` na importação)
    let list_c = "#EXTM3U\n#EXTINF:-1 group-title=\"Adultos\",Proibido C (2022)\nhttp://c.invalid/movie/3.mp4\n";
    let _c = e.add_source_m3u_bytes("C".into(), list_c.as_bytes().to_vec()).unwrap();
    assert!(e.wait_idle(20_000));
    let titles_with_c = names(&json(&e, "items_page", r#"["vod","",0,20]"#));
    assert!(!titles_with_c.iter().any(|t| t.contains("Proibido C")), "categoria nova de C não herdou locked: {titles_with_c:?}");
}

#[test]
fn desempenho_nao_espera_versoes_cursor_e_unlock_sem_limpar() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let mut a_m3u = String::from("#EXTM3U\n");
    for i in 0..8 {
        a_m3u.push_str(&format!("#EXTINF:-1 group-title=\"G\",Filme {i} (2020) HD\nhttp://a.invalid/movie/{i}.mp4\n"));
    }
    a_m3u.push_str("#EXTINF:-1 group-title=\"Adulto\",Restrito (2020)\nhttp://a.invalid/movie/99.mp4\n");
    let b_m3u = "#EXTM3U\n#EXTINF:-1 group-title=\"G\",Filme 0 (2020) DUB\nhttp://b.invalid/movie/0.mp4\n";
    let a = e.add_source_m3u_bytes("A".into(), a_m3u.into_bytes()).unwrap();
    let _b = e.add_source_m3u_bytes("B".into(), b_m3u.as_bytes().to_vec()).unwrap();
    e.set_active_source(a);
    assert!(e.wait_idle(20_000));

    // Enquanto `versions_ready` for true, paginação por cursor percorre todos os 9 itens únicos em blocos de 3 sem repetir ninguém
    let mut collected = Vec::new();
    let mut cursor = String::new();
    let mut offset = 0usize;
    loop {
        let args = if cursor.is_empty() {
            format!(r#"["vod","", {offset}, 3]"#)
        } else {
            format!(r#"["vod","", {offset}, 3, "{cursor}"]"#)
        };
        let p = json(&e, "items_page", &args);
        assert_eq!(p["total"], 9);
        let chunk = names(&p);
        offset += chunk.len();
        collected.extend(chunk);
        match p.get("next").and_then(Value::as_str) {
            Some(c) => cursor = c.to_string(),
            None => break,
        }
    }
    assert_eq!(collected.len(), 9);
    assert_eq!(collected.iter().filter(|t| t.starts_with("Filme 0")).count(), 1);

    // Unlock, wrong PIN e lock_now NÃO limpam o índice de fontes nem o contador de varreduras
    let scans = |e: &Engine| call(e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    let before_scans = scans(&e);
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "set_category_locked", r#"["Adulto",true]"#), "u");
    assert_eq!(call(&e, "unlock", r#"["0000"]"#), "b0");
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(json(&e, "items_page", r#"["vod","",0,20]"#)["total"], 9);
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(json(&e, "items_page", r#"["vod","",0,20]"#)["total"], 8);
    assert_eq!(json(&e, "snapshot_json", "[]")["versions_ready"], true);
    assert_eq!(scans(&e), before_scans);
}

#[test]
#[ignore = "benchmark em release com 300 mil filmes"]
fn bench_dedup_300k_filmes() {
    let build = |host: &str, unique_start: usize, shared: usize, unique: usize| {
        let mut s = String::from("#EXTM3U\n");
        for i in 0..shared {
            s.push_str(&format!("#EXTINF:-1 group-title=\"Cat{}\",Compartilhado {i} ({}) HD\nhttp://{host}/movie/u/p/s{i}.mp4\n", i % 50, 1960 + i % 60));
        }
        for i in 0..unique {
            let n = unique_start + i;
            s.push_str(&format!("#EXTINF:-1 group-title=\"Cat{}\",Exclusivo {n} ({})\nhttp://{host}/movie/u/p/u{n}.mp4\n", n % 50, 1960 + n % 60));
        }
        s
    };
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "bench".into()).unwrap();
    // 150k + 150k = 300k filmes, sendo 20k compartilhados => 280k objetos após dedup
    let a = e.add_source_m3u_bytes("A".into(), build("a.invalid", 0, 20_000, 130_000).into_bytes()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), build("b.invalid", 200_000, 20_000, 130_000).into_bytes()).unwrap();
    e.set_active_source(a.clone());

    // 1. Primeira grade imediata (cold, não espera o agrupamento em segundo plano): meta <= 150 ms
    let t0 = std::time::Instant::now();
    let p_cold = json(&e, "items_page", r#"["vod","",0,30]"#);
    let cold_default = t0.elapsed();
    assert_eq!(p_cold["items"].as_array().unwrap().len(), 30);

    // 2. Espera o índice de versões terminar em segundo plano e redesenha com dedup (280 000 objetos)
    let t_bg = std::time::Instant::now();
    assert!(e.wait_idle(60_000));
    let bg_ready = t_bg.elapsed();
    let t_dedup = std::time::Instant::now();
    let p1 = json(&e, "items_page", r#"["vod","",0,30]"#);
    let dedup_default = t_dedup.elapsed();
    assert_eq!(p1["total"], 280_000);
    let cur1 = p1["next"].as_str().unwrap().to_string();

    // 3. Próxima página por cursor (sem OFFSET)
    let t1 = std::time::Instant::now();
    let p2 = json(&e, "items_page", &format!(r#"["vod","",30,30,"{cur1}"]"#));
    let cursor_default = t1.elapsed();
    assert_eq!(p2["items"].as_array().unwrap().len(), 30);

    // 3. Carrega notas IMDb reais para os 280 mil títulos (notas variadas para exercício real de ORDER BY rating/votes e filtro min_rating)
    {
        use iptv_ratings::{item_key, Kind as RKind, RatingRecord};
        let mut records = Vec::with_capacity(280_000);
        let mut processed = Vec::with_capacity(280_000);
        for i in 0..20_000usize {
            let title = format!("Compartilhado {i}");
            let year = 1960 + (i % 60) as i32;
            if let Some(k) = item_key(&title, Some(year)) {
                records.push(RatingRecord {
                    k: "m".into(),
                    key: k.clone(),
                    imdb_id: format!("tt{:07}", i + 1),
                    rating10: (25 + (i % 70)) as u16,
                    votes: (500 + (i * 37) % 200_000) as u32,
                    confidence: 100,
                    matched_at: 1_700_000_000,
                });
                processed.push((RKind::Movie, k));
            }
        }
        for i in 0..130_000usize {
            for base in [0usize, 200_000usize] {
                let n = base + i;
                let title = format!("Exclusivo {n}");
                let year = 1960 + (n % 60) as i32;
                if let Some(k) = item_key(&title, Some(year)) {
                    records.push(RatingRecord {
                        k: "m".into(),
                        key: k.clone(),
                        imdb_id: format!("tt{:07}", 1_000_000 + n),
                        rating10: (20 + (n % 75)) as u16,
                        votes: (300 + (n * 53) % 250_000) as u32,
                        confidence: 100,
                        matched_at: 1_700_000_000,
                    });
                    processed.push((RKind::Movie, k));
                }
            }
        }
        let mut st = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        st.merge_imdb_matches(&records, &processed, 1_700_000_000).unwrap();
    }
    // Reaquece `web_dups` em segundo plano já com as notas IMDb no banco
    assert_eq!(call(&e, "invalidate", "[]"), "u");
    assert!(e.wait_idle(60_000));

    // 4. Ordem por nota REAL (has_ratings_of = true) + página seguinte por cursor + nota mínima >= 7.0
    let t2 = std::time::Instant::now();
    let p_rat = json(&e, "items_page_sorted", r#"["vod","",0,30,"rating",0]"#);
    let cold_rating = t2.elapsed();
    assert_eq!(p_rat["total"], 280_000);
    assert!(p_rat["items"][0]["imdb"]["r"].as_f64().unwrap_or(0.0) >= 9.0, "ordem por nota real deve trazer >= 9.0 no topo: {}", p_rat["items"][0]);
    let rat_cur = p_rat["next"].as_str().unwrap().to_string();
    let t3 = std::time::Instant::now();
    let _p_rat2 = json(&e, "items_page_sorted", &format!(r#"["vod","",30,30,"rating",0,"{rat_cur}"]"#));
    let cursor_rating = t3.elapsed();
    let t_min = std::time::Instant::now();
    let p_min7 = json(&e, "items_page_sorted", r#"["vod","",0,30,"rating",70]"#);
    let min_rating_70 = t_min.elapsed();
    assert!(p_min7["total"].as_u64().unwrap() > 0 && p_min7["total"].as_u64().unwrap() < 280_000);

    let item_id = p1["items"][0]["id"].as_str().unwrap().to_string();
    save(&e, &a, &item_id, 45);
    let t4 = std::time::Instant::now();
    let got = json(&e, "item", &format!(r#"["{item_id}"]"#));
    let warm_item = t4.elapsed();
    assert_eq!(got["pos"], 45);

    let stats_20k = json(&e, "version_stats", "[]");

    // 5. Refresh de 1 fonte: grade imediata + pronto após wait_idle sem re-escanear A
    let scans = |e: &Engine| call(e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    let scans_before = scans(&e);
    let file_b = dir.path().join("lists").join(format!("{b}.m3u"));
    std::fs::write(&file_b, build("b.invalid", 200_000, 20_000, 130_000)).unwrap();
    e.refresh_source(b);
    assert!(e.wait_idle(120_000));
    let t5 = std::time::Instant::now();
    let p_after = json(&e, "items_page", r#"["vod","",0,30]"#);
    let refresh_one = t5.elapsed();
    assert_eq!(p_after["total"], 280_000);
    assert_eq!(scans(&e) - scans_before, 2, "fonte A reaproveitada, só B verificada");

    eprintln!(
        "BENCH 300k (20k overlap + IMDb): cold_default={cold_default:?} bg_ready={bg_ready:?} dedup_default={dedup_default:?} cursor_default={cursor_default:?} cold_rating={cold_rating:?} cursor_rating={cursor_rating:?} min_rating_70={min_rating_70:?} item_with_progress={warm_item:?} refresh_1_source={refresh_one:?} stats={stats_20k}"
    );

    assert!(cold_default.as_millis() <= 150, "cold_default={cold_default:?}");
    assert!(dedup_default.as_millis() <= 150, "dedup_default={dedup_default:?}");
    assert!(cold_rating.as_millis() <= 150, "cold_rating={cold_rating:?}");
    assert!(min_rating_70.as_millis() <= 150, "min_rating_70={min_rating_70:?}");
    assert!(refresh_one.as_millis() <= 150, "refresh_1_source={refresh_one:?}");
    assert!(stats_20k["max_write_lock_ms"].as_f64().unwrap() <= 50.0, "max_write_lock_ms 20k={stats_20k}");

    // 6. Caso de sobreposição total: duas listas ~iguais de 150 mil filmes (300 mil linhas -> 150 mil objetos)
    let dir_ov = tempfile::tempdir().unwrap();
    let e_ov = Engine::new(dir_ov.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "bench_ov".into()).unwrap();
    let make_same = |host: &str, tag: &str| {
        let mut s = String::from("#EXTM3U\n");
        for i in 0..150_000usize {
            s.push_str(&format!("#EXTINF:-1 group-title=\"Cat{}\",Sobreposicao {i} ({}) {tag}\nhttp://{host}/movie/u/p/{i}.mp4\n", i % 50, 1960 + i % 60));
        }
        s
    };
    let oa = e_ov.add_source_m3u_bytes("OA".into(), make_same("oa.invalid", "HD").into_bytes()).unwrap();
    let _ob = e_ov.add_source_m3u_bytes("OB".into(), make_same("ob.invalid", "DUB").into_bytes()).unwrap();
    e_ov.set_active_source(oa);
    {
        use iptv_ratings::{item_key, Kind as RKind, RatingRecord};
        let mut records = Vec::with_capacity(150_000);
        let mut processed = Vec::with_capacity(150_000);
        for i in 0..150_000usize {
            let title = format!("Sobreposicao {i}");
            let year = 1960 + (i % 60) as i32;
            if let Some(k) = item_key(&title, Some(year)) {
                records.push(RatingRecord {
                    k: "m".into(),
                    key: k.clone(),
                    imdb_id: format!("tt{:07}", 2_000_000 + i),
                    rating10: (25 + (i % 70)) as u16,
                    votes: (500 + (i * 41) % 200_000) as u32,
                    confidence: 100,
                    matched_at: 1_700_000_000,
                });
                processed.push((RKind::Movie, k));
            }
        }
        let mut st = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir_ov.path())).unwrap();
        st.merge_imdb_matches(&records, &processed, 1_700_000_000).unwrap();
    }
    let t_ov_cold = std::time::Instant::now();
    let _ = json(&e_ov, "items_page", r#"["vod","",0,30]"#);
    let ov_cold = t_ov_cold.elapsed();
    let t_ov_bg = std::time::Instant::now();
    assert!(e_ov.wait_idle(60_000));
    let ov_bg = t_ov_bg.elapsed();
    let stats_ov = json(&e_ov, "version_stats", "[]");
    let t_ov_dedup = std::time::Instant::now();
    let ov_p = json(&e_ov, "items_page", r#"["vod","",0,30]"#);
    let ov_dedup = t_ov_dedup.elapsed();
    assert_eq!(ov_p["total"], 150_000);
    let t_ov_rat = std::time::Instant::now();
    let ov_rat_p = json(&e_ov, "items_page_sorted", r#"["vod","",0,30,"rating",0]"#);
    let ov_rating = t_ov_rat.elapsed();
    assert_eq!(ov_rat_p["total"], 150_000);
    assert!(ov_rat_p["items"][0]["imdb"]["r"].as_f64().unwrap_or(0.0) >= 9.0);

    eprintln!(
        "BENCH 300k (150k total overlap + IMDb): cold_default={ov_cold:?} bg_ready={ov_bg:?} dedup_default={ov_dedup:?} cold_rating={ov_rating:?} stats={stats_ov}"
    );

    assert!(ov_cold.as_millis() <= 150, "ov_cold={ov_cold:?}");
    assert!(ov_dedup.as_millis() <= 150, "ov_dedup={ov_dedup:?}");
    assert!(ov_rating.as_millis() <= 150, "ov_rating={ov_rating:?}");
    assert!(stats_ov["max_write_lock_ms"].as_f64().unwrap() <= 50.0, "max_write_lock_ms ov={stats_ov}");

    // 7. Cenário ~10% com nota + página da parte SEM nota na ordem por nota (280k IMDb globais, só 10% casam no catálogo de 300k)
    let dir_10 = tempfile::tempdir().unwrap();
    let e_10 = Engine::new(dir_10.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "bench_10".into()).unwrap();
    let a_10 = e_10.add_source_m3u_bytes("A10".into(), build("a10.invalid", 0, 20_000, 130_000).into_bytes()).unwrap();
    let _b_10 = e_10.add_source_m3u_bytes("B10".into(), build("b10.invalid", 200_000, 20_000, 130_000).into_bytes()).unwrap();
    e_10.set_active_source(a_10);
    {
        use iptv_ratings::{item_key, Kind as RKind, RatingRecord};
        let mut records = Vec::with_capacity(280_000);
        let mut processed = Vec::with_capacity(280_000);
        // 10% reais casam com o catálogo (28k filmes em faixas médias/baixas 2.0..7.5); os outros ~252k têm notas altas no IMDb sem par nas listas
        for i in 0..20_000usize {
            let (title, year) = (format!("Comum {i}"), 1980 + (i % 40) as i32);
            if i % 10 == 0 {
                if let Some(k) = item_key(&title, Some(year)) {
                    records.push(RatingRecord {
                        k: "m".into(),
                        key: k.clone(),
                        imdb_id: format!("tt{:07}", 3_000_000 + i),
                        rating10: (25 + (i % 50)) as u16,
                        votes: (400 + i) as u32,
                        confidence: 100,
                        matched_at: 1_700_000_000,
                    });
                    processed.push((RKind::Movie, k));
                }
            }
        }
        for i in 0..130_000usize {
            for base in [0usize, 200_000usize] {
                let n = base + i;
                if n % 10 == 0 {
                    let (title, year) = (format!("Exclusivo {n}"), 1960 + (n % 60) as i32);
                    if let Some(k) = item_key(&title, Some(year)) {
                        records.push(RatingRecord {
                            k: "m".into(),
                            key: k.clone(),
                            imdb_id: format!("tt{:07}", 4_000_000 + n),
                            rating10: (20 + (n % 55)) as u16,
                            votes: (300 + n) as u32,
                            confidence: 100,
                            matched_at: 1_700_000_000,
                        });
                        processed.push((RKind::Movie, k));
                    }
                }
            }
        }
        for j in 0..252_000usize {
            if let Some(k) = item_key(&format!("InexistenteGlobal {j}"), Some(1970 + (j % 50) as i32)) {
                records.push(RatingRecord {
                    k: "m".into(),
                    key: k.clone(),
                    imdb_id: format!("tt{:07}", 5_000_000 + j),
                    rating10: (50 + (j % 49)) as u16,
                    votes: (1_000 + j) as u32,
                    confidence: 100,
                    matched_at: 1_700_000_000,
                });
                processed.push((RKind::Movie, k));
            }
        }
        let mut st = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir_10.path())).unwrap();
        st.merge_imdb_matches(&records, &processed, 1_700_000_000).unwrap();
    }
    let _ = json(&e_10, "items_page", r#"["vod","",0,30]"#);
    assert!(e_10.wait_idle(60_000));
    let t_10_top = std::time::Instant::now();
    let p10_top = json(&e_10, "items_page_sorted", r#"["vod","",0,30,"rating",0]"#);
    let rating_10pct_top = t_10_top.elapsed();
    assert_eq!(p10_top["total"], 280_000);
    // Salta direto para uma página da parte SEM nota (28k têm nota; offset 40k é 100% sem nota na fonte A)
    let t_10_unrated = std::time::Instant::now();
    let p10_unrated = json(&e_10, "items_page_sorted", r#"["vod","",40000,30,"rating",0]"#);
    let unrated_jump = t_10_unrated.elapsed();
    assert_eq!(p10_unrated["items"].as_array().unwrap().len(), 30);
    assert!(p10_unrated["items"][0]["imdb"].is_null(), "página em 40k deve estar na parte sem nota: {}", p10_unrated["items"][0]);
    let unrated_cur = p10_unrated["next"].as_str().unwrap().to_string();
    let t_10_cur = std::time::Instant::now();
    let p10_unrated2 = json(&e_10, "items_page_sorted", &format!(r#"["vod","",40030,30,"rating",0,"{unrated_cur}"]"#));
    let unrated_cursor = t_10_cur.elapsed();
    assert!(p10_unrated2["items"][0]["imdb"].is_null());
    // Testa também a página de fronteira (cursor nos últimos ~5 itens com nota, forçando Arm 1b -> Arm 2 SEM nota)
    let top_cur = p10_top["next"].as_str().unwrap();
    let tag_prefix = top_cur.split(':').next().unwrap();
    let boundary_cur = format!("{tag_prefix}:0:r0.-20.-700.0");
    let t_10_boundary = std::time::Instant::now();
    let p10_boundary = json(&e_10, "items_page_sorted", &format!(r#"["vod","",13990,30,"rating",0,"{boundary_cur}"]"#));
    let unrated_boundary = t_10_boundary.elapsed();
    assert_eq!(p10_boundary["items"].as_array().unwrap().len(), 30);
    assert!(p10_boundary["items"].as_array().unwrap().last().unwrap()["imdb"].is_null(), "fronteira 1b->2 deve completar com itens sem nota");

    eprintln!(
        "BENCH 300k (~10% rated / 280k global IMDb): rating_top={rating_10pct_top:?} unrated_jump_offset={unrated_jump:?} unrated_cursor={unrated_cursor:?} unrated_boundary_1b_2={unrated_boundary:?}"
    );
    // Verifica intercalação global por nota entre as 2 fontes no topo da página 0:
    // Exclusivo 200_xxx (B10, mais votos) e Exclusivo xxx (A10) empatados em nota 7.4 ordenam por votos globais
    let top_names = names(&p10_top);
    assert!(top_names.iter().any(|n| n.contains("200")), "topo global deve trazer itens com maior nota da fonte B10: {top_names:?}");
    let t_10_mid = std::time::Instant::now();
    let p10_mid = json(&e_10, "items_page_sorted", r#"["vod","",5000,30,"rating",0]"#);
    let global_mid_offset = t_10_mid.elapsed();
    assert_eq!(p10_mid["items"].as_array().unwrap().len(), 30);
    assert!(p10_mid["items"][0]["imdb"].is_object());
    assert!(rating_10pct_top.as_millis() <= 150, "rating_10pct_top={rating_10pct_top:?}");
    assert!(global_mid_offset.as_millis() <= 150, "global_mid_offset={global_mid_offset:?}");
    assert!(unrated_jump.as_millis() <= 150, "unrated_jump={unrated_jump:?}");
    assert!(unrated_cursor.as_millis() <= 150, "unrated_cursor={unrated_cursor:?}");
    assert!(unrated_boundary.as_millis() <= 150, "unrated_boundary={unrated_boundary:?}");
}
// ------------------------------------------------------------------ áudio por perfil

const NIGHT: &str = r#"{"normalization":"night","equalizer":"voice","gainDb":4}"#;

fn night_json() -> Value {
    serde_json::json!({"normalization": "night", "equalizer": "voice", "gainDb": 4})
}

fn audio_args(profile: &str, audio: &str) -> String {
    serde_json::to_string(&serde_json::json!([profile, audio])).unwrap()
}

#[test]
fn audio_pela_ponte_ida_e_volta_por_perfil_e_remocao() {
    let (_d, e, _id) = engine_with_list();
    let adult = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "add_profile", r#"["novo","Ana"]"#), "u");
    let ana = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").unwrap()["id"].as_str().unwrap().to_string();
    let off = serde_json::json!({"normalization": "off", "equalizer": "flat", "gainDb": 0});
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{adult}"]"#)), off);
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&ana, NIGHT)), "u");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{ana}"]"#)), night_json());
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{adult}"]"#)), off, "não vaza para outro perfil");
    // o casco nativo (UniFFI) lê o mesmo valor
    let info = e.audio_prefs(ana.parse().unwrap()).unwrap();
    assert_eq!((info.normalization.as_str(), info.equalizer.as_str(), info.gain_db), ("night", "voice", 4));
    // erro vira x<motivo>, como o wasm lança (nunca undefined, que a página leria como sucesso)
    assert!(call(&e, "audio_prefs", r#"["999"]"#).starts_with('x'));
    assert!(call(&e, "audio_prefs", r#"["não-numero"]"#).starts_with('x'));
    assert!(call(&e, "set_audio_prefs", &audio_args("999", NIGHT)).starts_with('x'));
    assert!(call(&e, "set_audio_prefs", &audio_args(&ana, "{isto não é json")).starts_with('x'));
    // valor fora do conhecido volta ao padrão; neutro apaga
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&ana, r#"{"normalization":"turbo","gainDb":99}"#)), "u");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{ana}"]"#))["gainDb"], 12);
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&ana, NIGHT)), "u");
    // remover o perfil apaga o áudio dele
    assert_eq!(call(&e, "remove_profile", &format!(r#"["{ana}"]"#)), "u");
    assert!(call(&e, "audio_prefs", &format!(r#"["{ana}"]"#)).starts_with('x'));
    assert_eq!(call(&e, "add_profile", r#"["novo2","Ana"]"#), "u");
    let ana2 = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{ana2}"]"#)), off);
}

#[test]
fn audio_persiste_ao_reabrir_o_nucleo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_string_lossy().into_owned();
    let adult;
    {
        let e = Engine::new(path.clone(), Arc::new(Vault::default()), "teste".into()).unwrap();
        adult = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
        assert_eq!(call(&e, "set_audio_prefs", &audio_args(&adult, NIGHT)), "u");
    }
    let e = Engine::new(path, Arc::new(Vault::default()), "teste".into()).unwrap();
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{adult}"]"#)), night_json());
}

#[test]
fn audio_migracao_unica_preenche_so_o_que_falta_e_ignora_o_que_nao_existe() {
    let (_d, e, _id) = engine_with_list();
    let adult = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "add_profile", r#"["novo","Ana"]"#), "u");
    let ana = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&ana, r#"{"normalization":"light"}"#)), "u");
    let legacy = serde_json::json!({adult.clone(): night_json(), ana.clone(): night_json(), "999": night_json(), "x": "lixo"});
    let args = serde_json::to_string(&serde_json::json!([legacy.to_string()])).unwrap();
    assert_eq!(call(&e, "audio_migrated", "[]"), "b0");
    assert_eq!(call(&e, "migrate_audio_prefs", &args), "n1");
    assert_eq!(call(&e, "audio_migrated", "[]"), "b1");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{adult}"]"#)), night_json());
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{ana}"]"#))["normalization"], "light");
    // mesmo voltando o perfil ao neutro, a marca impede ressuscitar o valor antigo
    let off = serde_json::json!({"normalization": "off", "equalizer": "flat", "gainDb": 0}).to_string();
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&adult, &off)), "u");
    assert_eq!(call(&e, "migrate_audio_prefs", &args), "n0");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{adult}"]"#))["normalization"], "off");
    assert!(call(&e, "migrate_audio_prefs", r#"["isto não é json"]"#).starts_with('x'));
}

#[test]
fn audio_entra_na_exportacao_e_na_importacao_por_nome_e_emite_efeito() {
    let (_d, e, _id) = engine_with_list();
    let adult = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "add_profile", r#"["novo","Ana"]"#), "u");
    let profiles = json(&e, "profiles", "[]");
    let adult_name = profiles["profiles"].as_array().unwrap().iter().find(|p| p["id"] == adult).unwrap()["name"].as_str().unwrap().to_string();
    let ana = profiles["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&ana, NIGHT)), "u");
    let r = call(&e, "export_config", "[]");
    assert!(r.starts_with('s'));
    let doc: Value = serde_json::from_str(&r[1..]).unwrap();
    let list = doc["audio_profiles"].as_array().unwrap();
    // apenas perfis não neutros são exportados (perfil padrão neutro fica de fora)
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["profile"], "Ana");
    assert_eq!(list[0]["audio"], night_json());
    assert!(!list.iter().any(|p| p["profile"] == adult_name));
    assert!(list.iter().all(|p| p.get("id").is_none() && p.as_object().is_some_and(|o| o.len() == 2)));

    // outro aparelho: mesmo nome de perfil, ids diferentes; importação emite `config_imported` com as fontes
    let (_d2, outro, _id2) = engine_with_list();
    assert_eq!(call(&outro, "add_profile", r#"["x","ana"]"#), "u");
    let ana2 = json(&outro, "profiles", "[]")["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "ana").unwrap()["id"].as_str().unwrap().to_string();
    let mut custom = doc.clone();
    custom["sources"].as_array_mut().unwrap().push(serde_json::json!({
        "id": "m1", "name": "M3U", "kind": "m3u_url", "url": "http://h.invalid/l.m3u",
        "username": null, "user_agent": null, "refresh_hours": null, "secret_required": false
    }));
    custom["sources"].as_array_mut().unwrap().push(serde_json::json!({
        "id": "xt1", "name": "Xtream", "kind": "xtream", "url": "http://h.invalid",
        "username": "u", "user_agent": null, "refresh_hours": null, "secret_required": true
    }));
    let action = serde_json::json!({"type": "import_config", "json": custom.to_string()}).to_string();
    let args = serde_json::to_string(&serde_json::json!([action])).unwrap();
    let fx = json(&outro, "dispatch", &args);
    let arr = fx.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["type"], "config_imported");
    let imported = arr[0]["sources"].as_array().unwrap();
    assert!(imported.iter().any(|s| s["id"] == "m1" && s["secret_required"] == false));
    assert!(imported.iter().any(|s| s["id"] == "xt1" && s["secret_required"] == true));
    assert_eq!(json(&outro, "audio_prefs", &format!(r#"["{ana2}"]"#)), night_json());
}

#[test]
fn audio_perfil_infantil_e_perfil_protegido_seguem_as_regras_das_outras_preferencias() {
    let (_d, e, _id) = engine_with_list();
    let adult = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "add_profile", r#"["novo","Crianca"]"#), "u");
    let kid = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Crianca").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "configure_child", &format!(r#"["{kid}",true,"1234"]"#)), "u");
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(call(&e, "select_profile", &format!(r#"["{kid}"]"#)), "u");
    // criança travada não edita nem importa (mesma mensagem de PIN do wasm)
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&kid, NIGHT)), "xPIN necessário");
    let doc = serde_json::json!({"version": 1, "sources": [], "preferences": {}, "audio_profiles": [{"profile": "Crianca", "audio": night_json()}]});
    let args = serde_json::to_string(&serde_json::json!([serde_json::json!({"type": "import_config", "json": doc.to_string()}).to_string()])).unwrap();
    assert_eq!(call(&e, "dispatch", &args), "edispatch: PIN necessário");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{kid}"]"#))["normalization"], "off");
    // com o PIN do responsável ela edita e importa (e a leitura nunca exigiu PIN)
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(json(&e, "dispatch", &args)[0]["type"], "config_imported");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{kid}"]"#)), night_json());
    let light_doc = serde_json::json!({"version": 1, "sources": [], "preferences": {}, "audio_profiles": [{"profile": "Crianca", "audio": {"normalization": "light"}}]});
    let light_args = serde_json::to_string(&serde_json::json!([serde_json::json!({"type": "import_config", "json": light_doc.to_string()}).to_string()])).unwrap();
    assert_eq!(json(&e, "dispatch", &light_args)[0]["type"], "config_imported");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{kid}"]"#))["normalization"], "light");
    assert_eq!(call(&e, "set_audio_prefs", &audio_args(&kid, NIGHT)), "u");
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    assert_eq!(json(&e, "audio_prefs", &format!(r#"["{kid}"]"#)), night_json());
    // a migração não depende do PIN
    let legacy = serde_json::to_string(&serde_json::json!([serde_json::json!({adult.clone(): night_json()}).to_string()])).unwrap();
    assert_eq!(call(&e, "migrate_audio_prefs", &legacy), "n1");
}

#[test]
fn playback_request_devolve_variantes_permitidas_e_formato_hls() {
    let (_d, e, src) = engine_with_list();
    let live_id = json(&e, "items_page", r#"["live","",0,10]"#)["items"][0]["id"].as_str().unwrap().to_string();

    // formato HLS para canal ao vivo Xtream
    assert_eq!(call(&e, "xtream_live_format", r#"["http://h.invalid/live/u/p/1.ts","hls"]"#), "shttp://h.invalid/live/u/p/1.m3u8");
    assert_eq!(call(&e, "xtream_live_format", r#"["http://h.invalid/movie/u/p/3.mp4","hls"]"#), "u");

    // com servidor alternativo na fonte: `urls` traz o alternativo, o principal e os HLS correspondentes
    assert_eq!(call(&e, "set_alt_server", &format!(r#"["{src}","espelho.invalid:8080"]"#)), "u");
    let req = json(&e, "playback_request", &format!(r#"["{live_id}"]"#));
    let urls: Vec<String> = req["urls"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(req["url"].as_str().unwrap(), "http://espelho.invalid:8080/live/u/p/1.ts");
    assert!(urls.contains(&"http://espelho.invalid:8080/live/u/p/1.ts".to_string()));
    assert!(urls.contains(&"http://h.invalid/live/u/p/1.ts".to_string()));
    assert!(urls.contains(&"http://espelho.invalid:8080/live/u/p/1.m3u8".to_string()));
    assert!(urls.contains(&"http://h.invalid/live/u/p/1.m3u8".to_string()));
}

#[test]
fn menores_rodada2_cursor_tag_extra_locked_xtream_canal_numero_e_tkey_detalhes() {
    use iptv_store::{Catalog, Store};

    // 1. Cursor antigo após troca de fonte ativa ou categoria é recusado com segurança (não lê outra fonte)
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let mut a_m3u = String::from("#EXTM3U\n");
    for i in 0..5 {
        a_m3u.push_str(&format!("#EXTINF:-1 group-title=\"G\",Alfa {i} (2020)\nhttp://a.invalid/movie/{i}.mp4\n"));
    }
    let b_m3u = "#EXTM3U\n#EXTINF:-1 group-title=\"G\",Beta 0 (2020)\nhttp://b.invalid/movie/0.mp4\n#EXTINF:-1 group-title=\"G\",Beta 1 (2020)\nhttp://b.invalid/movie/1.mp4\n#EXTINF:-1 group-title=\"G\",Beta 2 (2020)\nhttp://b.invalid/movie/2.mp4\n";
    let a = e.add_source_m3u_bytes("A".into(), a_m3u.into_bytes()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), b_m3u.as_bytes().to_vec()).unwrap();
    e.set_active_source(a.clone());
    assert!(e.wait_idle(20_000));
    let p1 = json(&e, "items_page", r#"["vod","",0,2]"#);
    let old_cur = p1["next"].as_str().unwrap().to_string();
    e.set_active_source(b);
    assert!(e.wait_idle(20_000));
    let after_switch = json(&e, "items_page", &format!(r#"["vod","",0,2,"{old_cur}"]"#));
    assert!(names(&after_switch)[0].starts_with("Beta"), "cursor antigo de A não pode vazar após trocar ativa: {after_switch}");

    // 2. extra_locked M3U ("1") não pode ocultar categoria Xtream cujo id bruto também seja "1"
    let srv = serve_http(|url| {
        if url.contains("action=get_vod_categories") {
            r#"[{"category_id":"1","category_name":"XtreamCat"}]"#.into()
        } else if url.contains("action=get_vod_streams") {
            r#"[{"name":"Filme Xtream (2020)","stream_id":10,"category_id":"1","container_extension":"mp4"}]"#.into()
        } else if url.contains("action=") {
            "[]".into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let dir2 = tempfile::tempdir().unwrap();
    let e2 = Engine::new(dir2.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let xt = e2.add_source_xtream("XT".into(), srv, "u".into(), "p".into(), None, None).unwrap();
    let m3u_1 = "#EXTM3U\n#EXTINF:-1 group-title=\"1\",Filme M3U (2020)\nhttp://m.invalid/movie/1.mp4\n#EXTINF:-1 tvg-chno=\"1\" group-title=\"Adultos\",Canal Bloqueado\nhttp://m.invalid/live/1.ts\n";
    let m3 = e2.add_source_m3u_bytes("M3U".into(), m3u_1.as_bytes().to_vec()).unwrap();
    assert!(e2.wait_idle(20_000));
    e2.set_active_source(m3);
    assert_eq!(call(&e2, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e2, "set_category_locked", r#"["1",true]"#), "u");
    assert_eq!(call(&e2, "set_category_locked", r#"["Adultos",true]"#), "u");
    let visible_vod = names(&json(&e2, "items_page", r#"["vod","",0,10]"#));
    assert_eq!(visible_vod, vec!["Filme Xtream (2020)"], "extra_locked M3U '1' vazou para Xtream '{xt}:1': {visible_vod:?}");

    // 3. channel_by_number respeita categoria bloqueada por PIN
    assert_eq!(call(&e2, "channel_by_number", "[1]"), "snull");
    assert_eq!(call(&e2, "unlock", r#"["1234"]"#), "b1");
    assert_eq!(json(&e2, "channel_by_number", "[1]")["name"], "Canal Bloqueado");

    // 4. update_vod_details recalcula tkey junto com year/rkey e backfill_tkey_step usa índice parcial WHERE tkey IS NULL
    let db = tempfile::NamedTempFile::new().unwrap();
    let mut st = Store::open(db.path()).unwrap();
    let src = iptv_core::model::Source {
        id: "s1".into(),
        name: "S1".into(),
        kind: iptv_core::model::SourceKind::Xtream,
        url: "http://x.invalid".into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    };
    st.add_source(&src).unwrap();
    let mut cat = Catalog::default();
    cat.vod.push(iptv_core::model::Vod {
        id: "v1".into(),
        source_id: "s1".into(),
        title: "Sem Ano".into(),
        cover: None,
        plot: None,
        year: None,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: None,
        url: "http://x.invalid/v1.mp4".into(),
    });
    st.refresh_source("s1", &cat).unwrap();
    st.update_vod_details("s1", "v1", (None, Some("ok"), Some(2023), None)).unwrap();
    let (u, _) = st.distinct_tkeys("s1", 1, iptv_core::model::CategoryKind::Vod).unwrap();
    assert_eq!(u, vec![iptv_core::versions::stable_tkey(iptv_core::model::CategoryKind::Vod, "Sem Ano", Some(2023))]);
}

#[test]
fn menores_rodada3_nota_minima_na_segunda_copia_e_lock_category_compose() {
    use iptv_core::model::{Category, CategoryKind, Source, SourceKind, Vod};
    use iptv_ffi::MediaKind;
    use iptv_ratings::{Kind as RKind, RatingRecord};
    use iptv_store::{Catalog, Store};

    let dir = tempfile::tempdir().unwrap();
    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        let make_src = |id: &str, name: &str| Source {
            id: id.into(),
            name: name.into(),
            kind: SourceKind::Xtream,
            url: format!("http://{id}.invalid"),
            username: Some("u".into()),
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        };
        st.add_source(&make_src("sa", "SA")).unwrap();
        st.add_source(&make_src("sb", "SB")).unwrap();
        // Duas cópias com o mesmo `tkey` ("O Rei (2020)") mas chaves IMDb diferentes:
        // cópia A tem nota 5.0; cópia B (com subtítulo limpo só pela chave) tem nota 8.6.
        // No filtro min_rating >= 7.0 a segunda cópia precisa aparecer em vez de sumir o título.
        let mut ca = Catalog::default();
        ca.categories.push(Category { id: "c1".into(), name: "Abertos".into(), kind: CategoryKind::Vod, order: 0, hidden: false, locked: false });
        ca.categories.push(Category { id: "c2".into(), name: "Restritos".into(), kind: CategoryKind::Vod, order: 1, hidden: false, locked: false });
        ca.vod.push(Vod {
            id: "v_low".into(),
            source_id: "sa".into(),
            title: "Tom & Jerry (2020)".into(),
            cover: None,
            plot: None,
            year: Some(2020),
            rating: None,
            duration_secs: None,
            container: None,
            category_id: Some("c1".into()),
            url: "http://sa.invalid/1.mp4".into(),
        });
        ca.vod.push(Vod {
            id: "v_lock".into(),
            source_id: "sa".into(),
            title: "Ocultavel (2021)".into(),
            cover: None,
            plot: None,
            year: Some(2021),
            rating: None,
            duration_secs: None,
            container: None,
            category_id: Some("c2".into()),
            url: "http://sa.invalid/2.mp4".into(),
        });
        st.refresh_source("sa", &ca).unwrap();

        let mut cb = Catalog::default();
        cb.categories.push(Category { id: "c1".into(), name: "Abertos".into(), kind: CategoryKind::Vod, order: 0, hidden: false, locked: false });
        cb.vod.push(Vod {
            id: "v_high".into(),
            source_id: "sb".into(),
            title: "Tom Jerry (2020)".into(),
            cover: None,
            plot: None,
            year: Some(2020),
            rating: None,
            duration_secs: None,
            container: None,
            category_id: Some("c1".into()),
            url: "http://sb.invalid/1.mp4".into(),
        });
        st.refresh_source("sb", &cb).unwrap();

        let k_low = iptv_ratings::item_key("Tom & Jerry (2020)", Some(2020)).unwrap();
        let k_high = iptv_ratings::item_key("Tom Jerry (2020)", Some(2020)).unwrap();
        assert_ne!(k_low, k_high);
        st.merge_imdb_matches(
            &[
                RatingRecord { k: "m".into(), key: k_low.clone(), imdb_id: "tt1".into(), rating10: 50, votes: 1000, confidence: 100, matched_at: 1000 },
                RatingRecord { k: "m".into(), key: k_high.clone(), imdb_id: "tt2".into(), rating10: 86, votes: 5000, confidence: 100, matched_at: 1000 },
            ],
            &[(RKind::Movie, k_low), (RKind::Movie, k_high)],
            1000,
        ).unwrap();
    }

    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert!(e.wait_idle(20_000));
    let _ = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert!(e.wait_idle(20_000));

    // Sem nota mínima: cópia A vem primeiro e unifica as duas (total = 2: O Rei + Ocultavel)
    let all = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",0]"#);
    assert_eq!(all["total"], 2);
    assert_eq!(all["items"][0]["id"], "v_low");
    // Com nota mínima >= 7.0: cópia A (5.0) não passa, mas cópia B (8.6) precisa aparecer!
    let high = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",70]"#);
    assert_eq!(high["total"], 1, "segunda cópia >= 7.0 sumiu por causa da primeira cópia < 7.0: {high}");
    assert_eq!(high["items"][0]["id"], "v_high");

    // Compose lock_category / unlock_category limpam cache web imediatamente
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    e.lock_category(MediaKind::Movie, "c2".into()).unwrap();
    let after_lock = json(&e, "items_page", r#"["vod","",0,10]"#);
    let ids_after: Vec<&str> = after_lock["items"].as_array().unwrap().iter().filter_map(|v| v["id"].as_str()).collect();
    assert!(!ids_after.contains(&"v_lock"), "lock_category Compose não invalidou cache web: {after_lock}");
    assert!(e.wait_idle(20_000));
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 1);
    e.unlock_category(MediaKind::Movie, "c2".into(), "1234".into()).unwrap();
    let _ = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert!(e.wait_idle(20_000));
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 2);
}

#[test]
fn obrig_rodada4_corrida_delete_stale_nao_apaga_montagem() {
    use std::sync::{Arc, Condvar, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let e = Arc::new(Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap());
    let mut a_m3u = String::from("#EXTM3U\n");
    let mut b_m3u = String::from("#EXTM3U\n");
    for i in 0..320usize {
        a_m3u.push_str(&format!("#EXTINF:-1 group-title=\"G\",Duplicado {i:03} (2020) HD\nhttp://a.invalid/m/{i}.mp4\n"));
        b_m3u.push_str(&format!("#EXTINF:-1 group-title=\"G\",Duplicado {i:03} (2020) DUB\nhttp://b.invalid/m/{i}.mp4\n"));
    }
    let a = e.add_source_m3u_bytes("A".into(), a_m3u.into_bytes()).unwrap();
    let _b = e.add_source_m3u_bytes("B".into(), b_m3u.into_bytes()).unwrap();
    e.set_active_source(a);
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "invalidate", "[]"), "u");

    // Planta hook entre `published` e `delete_stale`: pausa a Thread 1 logo após publicar o escopo S1
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let gate_h = Arc::clone(&gate);
    let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fired_h = Arc::clone(&fired);
    e.set_web_before_cleanup_hook(Some(Arc::new(move || {
        if fired_h.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let (mtx, cv) = &*gate_h;
        let mut g = mtx.lock().unwrap();
        g.0 = true;
        cv.notify_all();
        while !g.1 {
            g = cv.wait(g).unwrap();
        }
    })));

    // Inicia Thread 1 (`S1`) e espera até ela publicar S1 e parar exatamente antes do cleanup
    let _ = call(&e, "prepare_access_step", "[]");
    {
        let (mtx, cv) = &*gate;
        let mut g = mtx.lock().unwrap();
        while !g.0 {
            g = cv.wait(g).unwrap();
        }
    }
    // Enquanto Thread 1 está prestes a limpar escopos obsoletos: invalida (`ready` vira `None`) e dispara Thread 2 (`S2`)
    assert_eq!(call(&e, "invalidate", "[]"), "u");
    let _ = call(&e, "prepare_access_step", "[]");
    // Aguarda um pouco para Thread 2 estar gravando `S2` (ou recém-publicada) e libera Thread 1 para rodar a limpeza
    std::thread::sleep(std::time::Duration::from_millis(20));
    {
        let (mtx, cv) = &*gate;
        let mut g = mtx.lock().unwrap();
        g.1 = true;
        cv.notify_all();
    }
    e.set_web_before_cleanup_hook(None);
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");

    // Varre TODAS as páginas via cursor `next`: total = 320, zero duplicatas e cursor percorre todas as 320 entradas até o fim
    let mut seen = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    let mut offset = 0usize;
    loop {
        let args = match &cursor {
            Some(c) => format!(r#"["vod","",{offset},50,"{c}"]"#),
            None => format!(r#"["vod","",{offset},50]"#),
        };
        let p = json(&e, "items_page", &args);
        assert_eq!(p["total"], 320);
        let arr = p["items"].as_array().unwrap();
        for it in arr {
            let title = it["name"].as_str().unwrap().to_string();
            assert!(seen.insert(title.clone()), "título duplicado após corrida de cleanup: {title}");
        }
        offset += arr.len();
        match p["next"].as_str() {
            Some(nc) => cursor = Some(nc.to_string()),
            None => break,
        }
    }
    assert_eq!(seen.len(), 320, "cursor parou antes do fim (web_dups foi apagado por corrida!)");
}

#[test]
fn menores_rodada4_candidatas_reaproveitadas_e_update_vod_details_muda_tkey() {
    use iptv_store::{Catalog, Store};

    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let a_m3u = b"#EXTM3U
#EXTINF:-1 group-title=\"Acao\",Repetido (2020) HD
http://a.invalid/1.mp4
#EXTINF:-1 group-title=\"Outro\",Unico A (2020)
http://a.invalid/2.mp4
";
    let b_m3u = b"#EXTM3U
#EXTINF:-1 group-title=\"Acao\",Repetido (2020) DUB
http://b.invalid/1.mp4
";
    let _a = e.add_source_m3u_bytes("A".into(), a_m3u.to_vec()).unwrap();
    let _b = e.add_source_m3u_bytes("B".into(), b_m3u.to_vec()).unwrap();
    assert!(e.wait_idle(20_000));
    let _ = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert!(e.wait_idle(20_000));

    let scans_before = call(&e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    assert_eq!(call(&e, "invalidate", "[]"), "u");
    let _ = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert!(e.wait_idle(20_000));
    let scans_after = call(&e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    assert_eq!(scans_after, scans_before, "forget_web_caches não pode descartar candidates quando assinatura não mudou");
    assert_eq!(json(&e, "version_stats", "[]")["candidates_ms"].as_f64().unwrap(), 0.0);

    // update_vod_details mudando ano/tkey invalida a assinatura/escopo velho imediatamente (sem desaparecer o item)
    let dir2 = tempfile::tempdir().unwrap();
    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir2.path())).unwrap();
        let make_src = |id: &str| iptv_core::model::Source {
            id: id.into(),
            name: id.into(),
            kind: iptv_core::model::SourceKind::Xtream,
            url: format!("http://{id}.invalid"),
            username: Some("u".into()),
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        };
        st.add_source(&make_src("sa")).unwrap();
        st.add_source(&make_src("sb")).unwrap();
        let mut ca = Catalog::default();
        ca.vod.push(iptv_core::model::Vod {
            id: "va".into(),
            source_id: "sa".into(),
            title: "Estrela".into(),
            cover: None,
            plot: None,
            year: Some(2020),
            rating: None,
            duration_secs: None,
            container: None,
            category_id: None,
            url: "http://sa.invalid/1.mp4".into(),
        });
        st.refresh_source("sa", &ca).unwrap();
        let mut cb = Catalog::default();
        cb.vod.push(iptv_core::model::Vod {
            id: "vb".into(),
            source_id: "sb".into(),
            title: "Estrela".into(),
            cover: None,
            plot: None,
            year: Some(2020),
            rating: None,
            duration_secs: None,
            container: None,
            category_id: None,
            url: "http://sb.invalid/1.mp4".into(),
        });
        st.refresh_source("sb", &cb).unwrap();
    }
    let e2 = Engine::new(dir2.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert!(e2.wait_idle(20_000));
    let _ = json(&e2, "items_page", r#"["vod","",0,10]"#);
    assert!(e2.wait_idle(20_000));
    assert_eq!(json(&e2, "items_page", r#"["vod","",0,10]"#)["total"], 1);

    // Muda ano/tkey da cópia de SB (que estava marcada como repetida em web_dups!) para 2024:
    // o escopo velho deixa de valer na hora, então passam a aparecer os 2 filmes em vez de `vb` sumir!
    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir2.path())).unwrap();
        st.update_vod_details("sb", "vb", (None, Some("ok"), Some(2024), None)).unwrap();
    }
    let p_after = json(&e2, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(p_after["total"], 2, "marca velha em web_dups escondeu vb após mudança de tkey: {p_after}");
    assert!(e2.wait_idle(20_000));
    assert_eq!(json(&e2, "items_page", r#"["vod","",0,10]"#)["total"], 2);
}

#[test]
fn detalhe_xtream_sem_colisao_nao_invalida_pronto_e_com_colisao_reagrupa() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering as AtOrd};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let srv = std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        while !stop_srv.load(AtOrd::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body: String = if req.contains("action=get_vod_categories") {
                r#"[{"category_id":"2","category_name":"Cinema"}]"#.into()
            } else if req.contains("action=get_vod_streams") {
                r#"[{"name":"Solo Sem Ano","stream_id":10,"category_id":"2","container_extension":"mp4"},{"name":"Duplo Sem Ano","stream_id":11,"category_id":"2","container_extension":"mp4"}]"#.into()
            } else if req.contains("action=get_vod_info") && req.contains("vod_id=10") {
                r#"{"info":{"plot":"Sinopse solo","releasedate":"2022-05-01"}}"#.into()
            } else if req.contains("action=get_vod_info") && req.contains("vod_id=11") {
                r#"{"info":{"plot":"Sinopse dupla","releasedate":"2020-05-01"}}"#.into()
            } else if req.contains("action=get_") {
                r#"[]"#.into()
            } else {
                r#"{"user_info":{"auth":1}}"#.into()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let xt = e
        .add_source_xtream("XT".into(), format!("http://127.0.0.1:{port}"), "u".into(), "p".into(), None, None)
        .unwrap();
    let b_m3u = b"#EXTM3U\n#EXTINF:-1 group-title=\"Cinema\",Duplo Sem Ano (2020)\nhttp://b.invalid/duplo.mp4\n";
    let _b = e.add_source_m3u_bytes("M3U".into(), b_m3u.to_vec()).unwrap();
    assert!(e.wait_idle(20_000));

    // Garante índice de versões pronto
    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");
    let p0 = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(p0["total"], 3);
    let items0 = p0["items"].as_array().unwrap();
    let solo_id = items0
        .iter()
        .find(|i| i["name"] == "Solo Sem Ano")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let duplo_id = items0
        .iter()
        .find(|i| i["name"] == "Duplo Sem Ano")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let scans0 = call(&e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;

    // 1. Abrir detalhe do filme sem colisão (`Solo Sem Ano` -> ganha ano 2022 e sinopse):
    // NÃO invalida versions_ready nem refaz version_scans!
    let solo = e.vod_info(xt.clone(), solo_id).unwrap().unwrap();
    assert_eq!(solo.year, Some(2022));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1", "detalhe sem colisão não pode derrubar versions_ready");
    let p1 = json(&e, "items_page", r#"["vod","",0,10]"#);
    let scans1 = call(&e, "version_scans", "[]")[1..].parse::<f64>().unwrap() as u64;
    assert_eq!(scans1, scans0, "detalhe sem colisão não pode revarrer títulos");
    assert_eq!(p1["total"], 3);

    // 2. Abrir detalhe que passa a colidir (`Duplo Sem Ano` -> ganha 2020, igual ao da M3U):
    // tkey_rev sobe e a grade reagrupa para total = 2 com 2 versões ligadas.
    let duplo = e.vod_info(xt.clone(), duplo_id).unwrap().unwrap();
    assert_eq!(duplo.year, Some(2020));
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 3);
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");
    let p2 = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(p2["total"], 2, "após colisão descoberta pelo detalhe, grade deve agrupar para 2 títulos: {p2}");

    stop.store(true, AtOrd::Relaxed);
    let _ = srv.join();
}

#[test]
fn cancelamento_cedo_de_montagem_obsoleta_converge_sem_vazar_web_dups() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let mut a = String::from("#EXTM3U\n");
    let mut b = String::from("#EXTM3U\n");
    for i in 0..400 {
        a.push_str(&format!("#EXTINF:-1 group-title=\"G\",Comum {i} (2020)\nhttp://a.invalid/{i}.mp4\n"));
        b.push_str(&format!("#EXTINF:-1 group-title=\"G\",Comum {i} (2020)\nhttp://b.invalid/{i}.mp4\n"));
    }
    let _sa = e.add_source_m3u_bytes("A".into(), a.into_bytes()).unwrap();
    let sb = e.add_source_m3u_bytes("B".into(), b.into_bytes()).unwrap();
    assert!(e.wait_idle(20_000));

    for _ in 0..4 {
        let _ = call(&e, "prepare_access_step", "[]");
        assert_eq!(call(&e, "invalidate", "[]"), "u");
    }
    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");
    let p = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(p["total"], 400);

    // Remover fonte apaga web_dups antigos na próxima limpeza e deixa tkey_rev ausente
    e.remove_source(sb).unwrap();
    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 400);
}

#[test]
fn xtream_account_info_volta_pela_fachada_sem_nova_consulta_ao_provedor() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtOrd};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let srv = std::thread::spawn(move || {
        while !stop_srv.load(AtOrd::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            hits_srv.fetch_add(1, AtOrd::Relaxed);
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body: String = if req.contains("action=get_live_categories") {
                r#"[{"category_id":"1","category_name":"Canais"}]"#.into()
            } else if req.contains("action=get_live_streams") {
                r#"[{"num":1,"name":"Canal Um","stream_id":1,"category_id":"1"}]"#.into()
            } else if req.contains("action=get_") {
                r#"[]"#.into()
            } else {
                r#"{"user_info":{"auth":1,"active_cons":"2","max_connections":"2"}}"#.into()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let xt = e
        .add_source_xtream("XT".into(), format!("http://127.0.0.1:{port}"), "u".into(), "p".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    let after_sync_hits = hits.load(AtOrd::Relaxed);
    stop.store(true, AtOrd::Relaxed);
    let _ = srv.join();

    let info = json(&e, "xtream_account_info", "[]");
    assert_eq!(info[&xt]["max"], 2);
    assert_eq!(info[&xt]["active"], 2);
    assert!(info[&xt]["checkedAt"].as_i64().unwrap_or(0) > 0);
    assert_eq!(hits.load(AtOrd::Relaxed), after_sync_hits);

    let now = info[&xt]["checkedAt"].as_i64().unwrap_or(0) + 10;
    assert_eq!(
        call(&e, "connection_limit_explains", &format!(r#"["auth",2,2,{},{now},false]"#, info[&xt]["checkedAt"])),
        "b1"
    );
    assert_eq!(
        call(&e, "connection_limit_explains", &format!(r#"["auth",2,2,{},{now},true]"#, info[&xt]["checkedAt"])),
        "b0"
    );
    assert_eq!(
        call(&e, "connection_limit_explains", &format!(r#"["unknown",2,2,{},{now},false]"#, info[&xt]["checkedAt"])),
        "b0"
    );
}

#[test]
fn tkey_alterado_sem_colisao_invalida_so_a_fonte_e_detecta_par_futuro() {
    use iptv_core::model::{Source, SourceKind, Vod};
    use iptv_store::{Catalog, Store};

    let dir = tempfile::tempdir().unwrap();
    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        let src = |id: &str| Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Xtream,
            url: format!("http://{id}.invalid"),
            username: Some("u".into()),
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        };
        st.add_source(&src("sa")).unwrap();
        let mut ca = Catalog::default();
        ca.vod.push(Vod {
            id: "va".into(),
            source_id: "sa".into(),
            title: "Planeta".into(),
            cover: None,
            plot: None,
            year: None,
            rating: None,
            duration_secs: None,
            container: None,
            category_id: None,
            url: "http://sa.invalid/1.mp4".into(),
        });
        st.refresh_source("sa", &ca).unwrap();
    }

    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    // Índice inicial montado enquanto Planeta não tem ano (tkey=0)
    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");

    // Enriquecimento descobre ano 2022 SEM colisão no catálogo atual (ainda há só `sa`).
    // `tkey_local_rev:sa` deve subir para descartar `source_tkeys` cacheado de `sa`.
    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        st.update_vod_details("sa", "va", (None, Some("ok"), Some(2022), None)).unwrap();
    }

    // Depois entra segunda fonte `sb` com "Planeta (2022)": precisa detectar o par e agrupar para total=1!
    let sb_m3u = b"#EXTM3U\n#EXTINF:-1 group-title=\"Cinema\",Planeta (2022)\nhttp://sb.invalid/1.mp4\n";
    let _sb = e.add_source_m3u_bytes("SB".into(), sb_m3u.to_vec()).unwrap();
    assert!(e.wait_idle(20_000));
    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    let p = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(p["total"], 1, "par com a fonte nova precisa ser detectado após mudança prévia de tkey sem colisão: {p}");
}

#[test]
fn ordem_global_por_nota_entre_multiplas_fontes_no_casco_fino() {
    use iptv_ratings::{item_key, Kind as RKind, RatingRecord};
    use iptv_store::Store;

    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Cinema\",Comum (2020) HD\nhttp://a.invalid/comum.mp4\n\
#EXTINF:-1 group-title=\"Cinema\",Alfa Baixo (2020)\nhttp://a.invalid/alfa_b.mp4\n\
#EXTINF:-1 group-title=\"Cinema\",Alfa Medio (2020)\nhttp://a.invalid/alfa_m.mp4\n\
#EXTINF:-1 group-title=\"Cinema\",Alfa SemNota (2020)\nhttp://a.invalid/alfa_s.mp4\n";
    let list_b = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Cinema\",Comum (2020) 4K\nhttp://b.invalid/comum.mp4\n\
#EXTINF:-1 group-title=\"Cinema\",Beta Topo (2021)\nhttp://b.invalid/beta_t.mp4\n\
#EXTINF:-1 group-title=\"Cinema\",Beta Meio (2021)\nhttp://b.invalid/beta_m.mp4\n\
#EXTINF:-1 group-title=\"Cinema\",Beta SemNota (2021)\nhttp://b.invalid/beta_s.mp4\n";
    let a = e.add_source_m3u_bytes("A".into(), list_a.as_bytes().to_vec()).unwrap();
    let _b = e.add_source_m3u_bytes("B".into(), list_b.as_bytes().to_vec()).unwrap();
    e.set_active_source(a);
    assert!(e.wait_idle(20_000));

    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        let entries = [
            ("Beta Topo", 2021, "tt0000001", 92u16, 1000u32),
            ("Alfa Medio", 2020, "tt0000002", 80, 900),
            ("Beta Meio", 2021, "tt0000003", 75, 800),
            ("Comum", 2020, "tt0000004", 70, 700),
            ("Alfa Baixo", 2020, "tt0000005", 50, 500),
        ];
        let mut records = Vec::new();
        let mut processed = Vec::new();
        for (title, y, imdb, r10, votes) in entries {
            let k = item_key(title, Some(y)).unwrap();
            records.push(RatingRecord {
                k: "m".into(),
                key: k.clone(),
                imdb_id: imdb.into(),
                rating10: r10,
                votes,
                confidence: 100,
                matched_at: 1_700_000_000,
            });
            processed.push((RKind::Movie, k));
        }
        st.merge_imdb_matches(&records, &processed, 1_700_000_000).unwrap();
    }

    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");

    // Ordem global: Beta Topo (9.2, B), Alfa Medio (8.0, A), Beta Meio (7.5, B), Comum (7.0, dedup), Alfa Baixo (5.0), depois sem nota
    let p0 = json(&e, "items_page_sorted", r#"["vod","",0,3,"rating",0]"#);
    assert_eq!(p0["total"], 7);
    assert_eq!(names(&p0), vec!["Beta Topo (2021)", "Alfa Medio (2020)", "Beta Meio (2021)"]);

    let cur1 = p0["next"].as_str().unwrap().to_string();
    let p1 = json(&e, "items_page_sorted", &format!(r#"["vod","",3,2,"rating",0,"{cur1}"]"#));
    assert_eq!(names(&p1), vec!["Comum (2020) HD", "Alfa Baixo (2020)"]);

    let cur2 = p1["next"].as_str().unwrap().to_string();
    let p2 = json(&e, "items_page_sorted", &format!(r#"["vod","",5,5,"rating",0,"{cur2}"]"#));
    assert_eq!(names(&p2), vec!["Alfa SemNota (2020)", "Beta SemNota (2021)"]);

    // Salto por offset direto na fronteira com nota -> sem nota e com nota mínima (75 -> só 3 itens >= 7.5)
    let jump = json(&e, "items_page_sorted", r#"["vod","",4,2,"rating",0]"#);
    assert_eq!(names(&jump), vec!["Alfa Baixo (2020)", "Alfa SemNota (2020)"]);
    let filtered = json(&e, "items_page_sorted", r#"["vod","",0,10,"rating",75]"#);
    assert_eq!(filtered["total"], 3);
    assert_eq!(names(&filtered), vec!["Beta Topo (2021)", "Alfa Medio (2020)", "Beta Meio (2021)"]);
}

#[test]
fn ordem_global_por_nota_cursor_vs_deslocamento_com_e_sem_nota_minima_e_repetidos() {
    use iptv_core::model::{Category, CategoryKind, Source, SourceKind, Vod};
    use iptv_ratings::{item_key, Kind as RKind, RatingRecord};
    use iptv_store::{Catalog, Store};

    let dir = tempfile::tempdir().unwrap();
    {
        let mut st = Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        let make_src = |id: &str| Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Xtream,
            url: format!("http://{id}.invalid"),
            username: Some("u".into()),
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        };
        st.add_source(&make_src("sa")).unwrap();
        st.add_source(&make_src("sb")).unwrap();

        let mut ca = Catalog::default();
        ca.categories.push(Category { id: "c1".into(), name: "Cinema".into(), kind: CategoryKind::Vod, order: 0, hidden: false, locked: false });
        let mut cb = Catalog::default();
        cb.categories.push(Category { id: "c1".into(), name: "Cinema".into(), kind: CategoryKind::Vod, order: 0, hidden: false, locked: false });

        let push_vod = |cat: &mut Catalog, src: &str, id: &str, title: &str, year: Option<i32>| {
            cat.vod.push(Vod {
                id: id.into(),
                source_id: src.into(),
                title: title.into(),
                cover: None,
                plot: None,
                year,
                rating: None,
                duration_secs: None,
                container: None,
                category_id: Some("c1".into()),
                url: format!("http://{src}.invalid/{id}.mp4"),
            });
        };

        // Repetidos onde a 1ª cópia (SA) fica abaixo da nota mínima (5.0) ou sem nota,
        // e a 2ª cópia (SB) tem nota alta (8.5 / 8.0): promove no filtro >= 7.0!
        push_vod(&mut ca, "sa", "a_dup_low", "Tom & Jerry (2020)", Some(2020));
        push_vod(&mut cb, "sb", "b_dup_high", "Tom Jerry (2020)", Some(2020));

        push_vod(&mut ca, "sa", "a_dup_unrated", "Sol & Mar (2021)", Some(2021));
        push_vod(&mut cb, "sb", "b_dup_rated", "Sol Mar (2021)", Some(2021));

        // Repetido onde a 1ª cópia (SA) já passa na nota mínima (7.5) e a 2ª (SB) também (9.0):
        // deve ocultar a 2ª cópia em `min10 = 70` e subtrair corretamente em `dup_rated_hist_for`!
        push_vod(&mut ca, "sa", "a_dup_both_ok", "Lua & Azul (2022)", Some(2022));
        push_vod(&mut cb, "sb", "b_dup_both_hi", "Lua Azul (2022)", Some(2022));

        // Repetido com mesma nota em SA e SB
        push_vod(&mut ca, "sa", "a_same", "Mesmo Filme (2019)", Some(2019));
        push_vod(&mut cb, "sb", "b_same", "Mesmo Filme (2019) 4K", Some(2019));

        // Itens únicos em várias faixas de nota (com empates) + sem nota
        let a_ratings = [
            ("a_dup_low", "Tom & Jerry (2020)", Some(2020), 50u16, 500u32),
            ("a_dup_both_ok", "Lua & Azul (2022)", Some(2022), 75, 400),
            ("a_same", "Mesmo Filme (2019)", Some(2019), 82, 600),
        ];
        let b_ratings = [
            ("b_dup_high", "Tom Jerry (2020)", Some(2020), 88u16, 900u32),
            ("b_dup_rated", "Sol Mar (2021)", Some(2021), 81, 800),
            ("b_dup_both_hi", "Lua Azul (2022)", Some(2022), 90, 950),
        ];
        let mut records = Vec::new();
        let mut processed = Vec::new();
        let mut add_rating = |title: &str, year: Option<i32>, imdb: &str, r10: u16, votes: u32| {
            let k = item_key(title, year).unwrap();
            records.push(RatingRecord {
                k: "m".into(),
                key: k.clone(),
                imdb_id: imdb.into(),
                rating10: r10,
                votes,
                confidence: 100,
                matched_at: 1_700_000_000,
            });
            processed.push((RKind::Movie, k));
        };
        for (idx, (_, t, y, r10, v)) in a_ratings.iter().enumerate() {
            add_rating(t, *y, &format!("tta{idx:05}"), *r10, *v);
        }
        for (idx, (_, t, y, r10, v)) in b_ratings.iter().enumerate() {
            add_rating(t, *y, &format!("ttb{idx:05}"), *r10, *v);
        }
        for i in 0..18usize {
            let ta = format!("Unico Alfa {i:02} (2020)");
            let tb = format!("Unico Beta {i:02} (2021)");
            push_vod(&mut ca, "sa", &format!("ua_{i}"), &ta, Some(2020));
            push_vod(&mut cb, "sb", &format!("ub_{i}"), &tb, Some(2021));
            if i < 12 {
                let r10_a = 95 - ((i as u16 / 2) * 5);
                let r10_b = 93 - ((i as u16 / 2) * 5);
                add_rating(&ta, Some(2020), &format!("ttua{i:04}"), r10_a, 1000 - (i as u32 * 10));
                add_rating(&tb, Some(2021), &format!("ttub{i:04}"), r10_b, 950 - (i as u32 * 10));
            }
        }

        st.refresh_source("sa", &ca).unwrap();
        st.refresh_source("sb", &cb).unwrap();
        st.merge_imdb_matches(&records, &processed, 1_700_000_000).unwrap();
    }

    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert!(e.wait_idle(20_000));
    let _ = call(&e, "prepare_access_step", "[]");
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "prepare_access_step", "[]"), "b1");

    for min10 in [0u16, 70u16] {
        for page_size in [3usize, 4usize, 7usize] {
            // 1. Percorre tudo por cursor `next`
            let mut by_cursor: Vec<String> = Vec::new();
            let mut cursor: Option<String> = None;
            let mut expected_total: Option<usize> = None;
            let mut offset = 0usize;
            loop {
                let args = match &cursor {
                    Some(c) => format!(r#"["vod","",{offset},{page_size},"rating",{min10},"{c}"]"#),
                    None => format!(r#"["vod","",{offset},{page_size},"rating",{min10}]"#),
                };
                let p = json(&e, "items_page_sorted", &args);
                let tot = p["total"].as_u64().unwrap() as usize;
                if let Some(prev) = expected_total {
                    assert_eq!(tot, prev, "total mudou durante cursor (min10={min10})");
                } else {
                    expected_total = Some(tot);
                }
                let arr = p["items"].as_array().unwrap();
                for it in arr {
                    by_cursor.push(it["id"].as_str().unwrap().to_string());
                }
                offset += arr.len();
                match p["next"].as_str() {
                    Some(nc) => cursor = Some(nc.to_string()),
                    None => break,
                }
            }
            let total = expected_total.unwrap();
            let unique_cursor: std::collections::HashSet<&String> = by_cursor.iter().collect();
            assert_eq!(by_cursor.len(), total, "cursor teve buracos ou excesso (min10={min10}, page={page_size})");
            assert_eq!(unique_cursor.len(), total, "cursor teve repetidos (min10={min10}, page={page_size})");

            // 2. Percorre tudo por deslocamento (`offset`), sem cursor (força salto por faixa via dup_rated_hist!)
            let mut by_offset: Vec<String> = Vec::new();
            let mut off = 0usize;
            while off < total {
                let p = json(&e, "items_page_sorted", &format!(r#"["vod","",{off},{page_size},"rating",{min10}]"#));
                assert_eq!(p["total"].as_u64().unwrap() as usize, total);
                let arr = p["items"].as_array().unwrap();
                assert!(!arr.is_empty(), "página por deslocamento vazia em off={off} (min10={min10})");
                for it in arr {
                    by_offset.push(it["id"].as_str().unwrap().to_string());
                }
                off += arr.len();
            }
            assert_eq!(
                by_offset, by_cursor,
                "desalinhamento entre offset e cursor (min10={min10}, page={page_size})"
            );
        }

        // Confirma também saltos unitários (`limit = 1`) em todos os deslocamentos
        let total = json(&e, "items_page_sorted", &format!(r#"["vod","",0,1,"rating",{min10}]"#))["total"]
            .as_u64()
            .unwrap() as usize;
        let mut single_offset = Vec::new();
        for off in 0..total {
            let p = json(&e, "items_page_sorted", &format!(r#"["vod","",{off},1,"rating",{min10}]"#));
            single_offset.push(p["items"][0]["id"].as_str().unwrap().to_string());
        }
        let full = json(&e, "items_page_sorted", &format!(r#"["vod","",0,{total},"rating",{min10}]"#));
        let full_ids: Vec<String> = full["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|it| it["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(single_offset, full_ids, "salto unitário por offset divergiu (min10={min10})");
    }
}

#[test]
fn series_unificam_episodios_e_categorias_respeitam_ordem_ocultacao_e_pin_por_fonte() {
    use iptv_core::model::CategoryKind;
    use iptv_ffi::MediaKind;
    use iptv_store::Store;

    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Drama\",Minha Serie (2020) S01E01\nhttp://a.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Drama\",Minha Serie (2020) S01E02\nhttp://a.invalid/s/e2.mp4\n\
#EXTINF:-1 group-title=\"Acao\",Filme A1 (2020)\nhttp://a.invalid/m/1.mp4\n\
#EXTINF:-1 group-title=\"Restrito\",Filme Adulto (2020)\nhttp://a.invalid/m/2.mp4\n";
    let list_b = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Comedia\",Minha Serie (2020) S01E01\nhttp://b.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Comedia\",Minha Serie (2020) S01E02\nhttp://b.invalid/s/e2.mp4\n\
#EXTINF:-1 group-title=\"Comedia\",Minha Serie (2020) S01E03\nhttp://b.invalid/s/e3.mp4\n\
#EXTINF:-1 group-title=\"Drama\",Filme B1 (2020)\nhttp://b.invalid/m/1.mp4\n";
    let sa = e.add_source_m3u_bytes("SA".into(), list_a.as_bytes().to_vec()).unwrap();
    let sb = e.add_source_m3u_bytes("SB".into(), list_b.as_bytes().to_vec()).unwrap();
    e.set_active_source(sa.clone());
    assert!(e.wait_idle(20_000));

    // 1. Episódios assistidos unificados por temporada+número entre versões da série
    let ser_a = e.items_page(MediaKind::Series, None, None, 10).unwrap().items.into_iter().next().unwrap();
    e.set_active_source(sb.clone());
    let ser_b = e.items_page(MediaKind::Series, None, None, 10).unwrap().items.into_iter().next().unwrap();
    e.set_active_source(sa.clone());

    let det_a = e.series_info(sa.clone(), ser_a.id.clone()).unwrap().unwrap();
    let det_b = e.series_info(sb.clone(), ser_b.id.clone()).unwrap().unwrap();
    let ep_a1 = &det_a.seasons[0].episodes[0];
    let ep_b1 = &det_b.seasons[0].episodes[0];
    let ep_b2 = &det_b.seasons[0].episodes[1];
    let ep_b3 = &det_b.seasons[0].episodes[2];

    e.set_watched(MediaKind::Episode, sa.clone(), ep_a1.id.clone(), true, Some(100)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    e.set_watched(MediaKind::Episode, sb.clone(), ep_b1.id.clone(), true, Some(100)).unwrap();
    e.set_watched(MediaKind::Episode, sb.clone(), ep_b2.id.clone(), true, Some(100)).unwrap();
    e.save_progress(MediaKind::Episode, sb.clone(), ep_b3.id.clone(), 240, Some(1200)).unwrap();

    // S01E01 assistido nas duas listas conta 1 vez + S01E02 = 2 episódios unificados
    let counts = e.series_watch_counts().unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!((counts[0].watched, counts[0].total), (2, 2));
    let sum = e.watched_summary().unwrap();
    assert_eq!(sum.series_counts.len(), 1);
    assert_eq!((sum.series_counts[0].watched, sum.series_counts[0].total), (2, 3));

    // web_series_info em SA enxerga S01E01/E02 concluídos e progresso S01E03 vindo de SB
    let wsi = json(&e, "series_info", &format!(r#"["{}"]"#, ser_a.id));
    let eps = wsi["seasons"][0]["episodes"].as_array().unwrap();
    assert!(eps[0]["pos"].as_i64().unwrap() > 0);
    assert!(eps[1]["pos"].as_i64().unwrap() > 0);

    // 2. organize_categories, organize_categories_batch, ordem por fonte e categorias ocultas por fonte + PIN
    let cats_before = json(&e, "categories", r#"["vod"]"#);
    assert_eq!(cats_before.as_array().unwrap().len(), 3);
    // Coloca "Drama" no topo na fonte SB: reflete na lista combinada de categorias sem afetar PIN/ocultação
    assert_eq!(call(&e, "organize_categories_batch", &format!(r#"["{sb}","vod","[\"Drama\"]","top"]"#)), "u");
    let cats_reordered = json(&e, "categories", r#"["vod"]"#);
    assert_eq!(cats_reordered[0]["id"], "Drama");

    // Ocultar "Restrito" só na fonte SA some das categorias e dos itens
    assert_eq!(call(&e, "organize_categories_batch", &format!(r#"["{sa}","vod","[\"Restrito\"]","hide"]"#)), "u");
    let cats_after_hide = json(&e, "categories", r#"["vod"]"#);
    assert!(!cats_after_hide.as_array().unwrap().iter().any(|c| c["id"] == "Restrito"));
    assert!(!names(&json(&e, "items_page", r#"["vod","",0,10]"#)).iter().any(|n| n.contains("Adulto")));
    assert!(json(&e, "organize_categories", &format!(r#"["{sa}","vod",true]"#)).as_array().unwrap().iter().any(|c| c["id"] == "Restrito" && c["hidden"] == true));
    assert_eq!(call(&e, "organize_categories_batch", &format!(r#"["{sa}","vod","[\"Restrito\"]","show"]"#)), "u");

    // Com PIN + perfil infantil: organize_categories exige desbloqueio (retorna erro x...)
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "add_profile", r#"["novo","Kids"]"#), "u");
    let kid = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Kids").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "configure_child", &format!(r#"["{kid}",true,"1234"]"#)), "u");
    assert_eq!(call(&e, "select_profile", &format!(r#"["{kid}"]"#)), "u");
    assert!(call(&e, "organize_categories", &format!(r#"["{sa}","vod",false]"#)).starts_with('x'));
    assert!(call(&e, "organize_categories_batch", &format!(r#"["{sa}","vod","[\"Acao\"]","hide"]"#)).starts_with('x'));
    // Desbloqueando o PIN, organize_categories volta a permitir listar categorias permitidas ao perfil
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let st_check = Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
    let _ = st_check.categories(&sa, CategoryKind::Vod, false).unwrap();
    assert!(json(&e, "organize_categories", &format!(r#"["{sa}","vod",false]"#)).is_array());
}

#[test]
fn casco_fino_alimenta_progresso_votos_anonimo_e_home_item() {
    use iptv_ffi::MediaKind;
    let (_d, e, src_id) = engine_with_list();
    let vod_id = json(&e, "items_page", r#"["vod","",0,10]"#)["items"][0]["id"].as_str().unwrap().to_string();

    // Progresso gravado pela ponte alimenta Engine::continue_watching (usado pelo HomePublisher)
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod_id}",180,1800,1000]"#)), "u");
    let cw = e.continue_watching(10).unwrap();
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].id, vod_id);
    assert_eq!(cw[0].progress_secs, 180);

    // home_item devolve o JSON no formato da UI para o deep link
    let hi = json(&e, "home_item", &format!(r#"["MOVIE","{src_id}","{vod_id}"]"#));
    assert_eq!(hi["id"], vod_id.as_str());
    assert_eq!(hi["pos"], 180);

    // Voto e favorito pela ponte
    assert_eq!(call(&e, "toggle_vote", &format!(r#"["{vod_id}",1,1001]"#)), "n1");
    assert_eq!(call(&e, "vote", &format!(r#"["{vod_id}"]"#)), "n1");
    assert_eq!(call(&e, "toggle_favorite", &format!(r#"["{vod_id}"]"#)), "b1");
    assert_eq!(json(&e, "favorites", r#"[10]"#).as_array().unwrap().len(), 1);

    // Modo anônimo não grava novo progresso nem voto
    assert_eq!(call(&e, "set_anonymous", r#"[true]"#), "u");
    assert_eq!(call(&e, "anonymous", "[]"), "b1");
    let vod2_id = json(&e, "items_page", r#"["vod","",0,10]"#)["items"][1]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod2_id}",200,1800,1002]"#)), "u");
    assert_eq!(call(&e, "toggle_vote", &format!(r#"["{vod2_id}",1,1003]"#)), "n0");
    assert_eq!(e.continue_watching(10).unwrap().len(), 1);
    assert_eq!(call(&e, "set_anonymous", r#"[false]"#), "u");

    // set_recommendation_watched grava só em recommendation_history (sem progresso), mas a marca
    // igual ou mais nova que o progresso tira o item de "continuar assistindo" (inclusive no casco nativo)
    let now_secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{vod_id}",true,{now_secs}]"#)), "u");
    assert_eq!(e.continue_watching(10).unwrap().len(), 0, "o filme marcado sai de continuar assistindo");
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 0);
    let hc = json(&e, "home_candidates", &format!("[{now_secs},10]"));
    assert!(hc["continue"].as_array().unwrap().is_empty(), "o filme marcado não vai ao Watch Next: {hc}");
    assert!(e.watched_ids(MediaKind::Movie).unwrap().is_empty(), "nenhum progresso foi gravado");
    // Desmarcar traz de volta o progresso parcial
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{vod_id}",false,{now_secs}]"#)), "u");
    assert_eq!(e.continue_watching(10).unwrap().len(), 1);
    assert_eq!(json(&e, "home_candidates", &format!("[{now_secs},10]"))["continue"].as_array().unwrap().len(), 1);
    // Marcar e depois voltar a assistir (progresso mais novo que a marca) faz o item reaparecer
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{vod_id}",true,{now_secs}]"#)), "u");
    assert_eq!(e.continue_watching(10).unwrap().len(), 0);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod_id}",300,1800,{}]"#, now_secs + 2)), "u");
    assert_eq!(e.continue_watching(10).unwrap().len(), 1);
    assert_eq!(json(&e, "home_candidates", &format!("[{now_secs},10]"))["continue"].as_array().unwrap().len(), 1);
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{vod_id}",false,{now_secs}]"#)), "u");

    // "Marcar como visto" do detalhe (Engine::set_watched) continua gravando progresso normalmente
    e.set_watched(MediaKind::Movie, src_id.clone(), vod_id.clone(), true, Some(1800)).unwrap();
    assert!(e.continue_watching(10).unwrap().is_empty());
    assert_eq!(e.watched_ids(MediaKind::Movie).unwrap(), vec![vod_id.clone()]);
    e.set_watched(MediaKind::Movie, src_id.clone(), vod_id.clone(), false, None).unwrap();
    assert!(e.watched_ids(MediaKind::Movie).unwrap().is_empty());

    // Limpar histórico zera progresso do perfil
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod2_id}",250,1800,1005]"#)), "u");
    assert_eq!(e.continue_watching(10).unwrap().len(), 1);
    assert_eq!(call(&e, "clear_history", "[]"), "u");
    assert!(e.continue_watching(10).unwrap().is_empty());

    // home_item respeita categoria bloqueada por PIN / perfil infantil
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let cat = json(&e, "categories", r#"["vod"]"#)[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{cat}",true]"#)), "u");
    assert_eq!(call(&e, "home_item", &format!(r#"["MOVIE","{src_id}","{vod_id}"]"#)), "snull");
    let _ = MediaKind::Movie;
}

#[test]
fn home_candidates_bloqueia_m3u_entre_listas_e_paridade_wasm() {
    use iptv_ffi::MediaKind;
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list_a = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Livres\",Filme Aberto A (2020)\nhttps://a.invalid/m/open1.mp4\n\
#EXTINF:-1 group-title=\"Adultos\",Filme Restrito A (2020)\nhttps://a.invalid/m/priv1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Minha Serie (2021) S01E01\nhttps://a.invalid/s/e1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Minha Serie (2021) S01E02\nhttps://a.invalid/s/e2.mp4\n\
#EXTINF:-1 group-title=\"Series\",Outra Serie (2022) S01E01\nhttps://a.invalid/s/other1.mp4\n\
#EXTINF:-1 group-title=\"Series\",Outra Serie (2022) S01E02\nhttps://a.invalid/s/other2.mp4\n";
    let list_b = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Livres\",Filme Aberto B (2021)\nhttps://b.invalid/m/open2.mp4\n\
#EXTINF:-1 group-title=\"Adultos\",Filme Restrito B (2021)\nhttps://b.invalid/m/priv2.mp4\n";
    let sa = e.add_source_m3u_bytes("A".into(), list_a.as_bytes().to_vec()).unwrap();
    e.set_active_source(sa.clone());
    assert!(e.wait_idle(20_000));

    // Paridade wasm: set_progress com pos <= 0 não grava; toggle_vote com 0 não apaga voto; set_recommendation_watched em série não marca episódios
    let vod_open = json(&e, "items_page", r#"["vod","Livres",0,10]"#)["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod_open}",0,1800,1000]"#)), "u");
    assert!(e.continue_watching(10).unwrap().is_empty());
    assert_eq!(call(&e, "toggle_vote", &format!(r#"["{vod_open}",1,1001]"#)), "n1");
    assert_eq!(call(&e, "toggle_vote", &format!(r#"["{vod_open}",0,1002]"#)), "n0");
    assert_eq!(call(&e, "vote", &format!(r#"["{vod_open}"]"#)), "n1");

    let series = json(&e, "items_page", r#"["series","",0,10]"#);
    let series_id = |title: &str| series["items"].as_array().unwrap().iter()
        .find(|it| it["name"].as_str().unwrap().starts_with(title)).unwrap()["id"].as_str().unwrap();
    let ser_id = series_id("Minha Serie");
    let other = series_id("Outra Serie");
    assert_eq!(call(&e, "toggle_vote", &format!(r#"["{other}",1,1003]"#)), "n1");
    let recommends_series = || json(&e, "home_candidates", "[2000,20]")["recommendations"].as_array().unwrap()
        .iter().any(|it| it["id"] == ser_id);
    assert!(recommends_series());
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ser_id}",true,1003]"#)), "u");
    assert!(!recommends_series());
    assert!(e.watched_ids(MediaKind::Episode).unwrap().is_empty(), "não deve marcar episódios ao marcar série nas recomendações");
    assert!(e.series_watch_counts().unwrap().is_empty());
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ser_id}",false,1004]"#)), "u");
    assert!(recommends_series());

    // Data da marca "vista" em série usa `now` com `max(now, cleared_at + 1)`
    assert_eq!(call(&e, "clear_recommendation_history", "[2000]"), "u");
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ser_id}",true,1500]"#)), "u");
    {
        let st_check = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        assert_eq!(st_check.recommendation_watched_at(1, &sa, "series", ser_id).unwrap(), Some(2001));
    }
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ser_id}",true,2500]"#)), "u");
    {
        let st_check = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        assert_eq!(st_check.recommendation_watched_at(1, &sa, "series", ser_id).unwrap(), Some(2500));
    }
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ser_id}",false,2600]"#)), "u");
    {
        let st_check = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        assert_eq!(st_check.recommendation_watched_at(1, &sa, "series", ser_id).unwrap(), None);
    }

    // Filme e episódio em set_recommendation_watched gravam só em recommendation_history (sem progresso)
    let ep1_id = json(&e, "series_info", &format!(r#"["{ser_id}"]"#))["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ep1_id}",true,2600]"#)), "u");
    assert!(e.watched_ids(MediaKind::Episode).unwrap().is_empty());
    assert!(e.series_watch_counts().unwrap().is_empty());
    {
        let st_check = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        assert_eq!(st_check.recommendation_watched_at(1, &sa, "episode", &ep1_id).unwrap(), Some(2600));
    }
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ep1_id}",false,2700]"#)), "u");
    {
        let st_check = iptv_store::Store::open(iptv_runtime::Runtime::db_path_in(dir.path())).unwrap();
        assert_eq!(st_check.recommendation_watched_at(1, &sa, "episode", &ep1_id).unwrap(), None);
    }

    // Progresso em item restrito e em aberto; bloqueia "Adultos" na lista A e adiciona lista B com mesmo grupo
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    let vod_priv_a = json(&e, "items_page", r#"["vod","Adultos",0,10]"#)["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod_open}",120,1800,1010]"#)), "u");
    assert_eq!(call(&e, "set_progress", &format!(r#"["{vod_priv_a}",150,1800,1011]"#)), "u");
    assert_eq!(call(&e, "set_category_locked", r#"["Adultos",true]"#), "u");

    let sb = e.add_source_m3u_bytes("B".into(), list_b.as_bytes().to_vec()).unwrap();
    assert!(e.wait_idle(20_000));
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let priv_b_id = json(&e, "items_page", r#"["vod","Adultos",0,10]"#)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["name"].as_str().unwrap().contains("Restrito B"))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(call(&e, "set_progress", &format!(r#"["{priv_b_id}",220,1800,1012]"#)), "u");
    // Mesmo com sessão web desbloqueada, home_candidates e home_item mantêm sessão travada e barram itens bloqueados entre listas M3U
    let hc = json(&e, "home_candidates", r#"[2000,20]"#);
    let cw = hc["continue"].as_array().unwrap();
    let recs = hc["recommendations"].as_array().unwrap();
    assert_eq!(cw.len(), 1, "só o item livre deve sair para o launcher: {cw:?}");
    assert_eq!(cw[0]["id"], vod_open.as_str());
    assert!(!cw.iter().any(|x| x["title"].as_str().unwrap().contains("Restrito")));
    assert!(!recs.iter().any(|x| x["title"].as_str().unwrap().contains("Restrito")));
    assert_eq!(call(&e, "home_item", &format!(r#"["MOVIE","{sb}","{priv_b_id}"]"#)), "snull");

    // Com auth_pending (reabertura com ask_pin_on_open), set_anonymous/set_favorites_batch lançam `x...` e vote/toggle_favorite/home_candidates recusam
    assert_eq!(call(&e, "lock_now", "[]"), "u");
    let args = serde_json::json!([serde_json::json!([vod_open, priv_b_id]).to_string(), true]);
    assert_eq!(call(&e, "set_favorites_batch", &args.to_string()), "xitem indisponível");
    assert_eq!(json(&e, "favorites", "[10]"), serde_json::json!([]));
    let active = json(&e, "profiles", "[]")["active"].as_str().unwrap().parse::<i64>().unwrap();
    assert_eq!(call(&e, "set_profile_pin", &format!(r#"["{active}","1234","4321",true]"#)), "u");
    drop(e);
    let e2 = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert_eq!(json(&e2, "profiles", "[]")["auth_pending"], true);
    assert_eq!(call(&e2, "verify_current_profile_access", &format!(r#"["{active}","4321"]"#)), "b0");
    assert_eq!(call(&e2, "verify_current_profile_access", r#"["desconhecido","4321"]"#), "b0");
    assert!(call(&e2, "set_anonymous", "[true]").starts_with('x'));
    assert!(call(&e2, "set_favorites_batch", &format!(r#"["[\"{vod_open}\"]",true]"#)).starts_with('x'));
    assert_eq!(call(&e2, "vote", &format!(r#"["{vod_open}"]"#)), "n0");
    assert_eq!(call(&e2, "toggle_favorite", &format!(r#"["{vod_open}"]"#)), "b0");
    let hc_pending = json(&e2, "home_candidates", r#"[2000,20]"#);
    assert!(hc_pending["continue"].as_array().unwrap().is_empty());
    assert!(hc_pending["recommendations"].as_array().unwrap().is_empty());
    assert_eq!(call(&e2, "select_profile_with_pin", &format!(r#"["{active}","4321"]"#)), "u");
    assert_eq!(call(&e2, "verify_current_profile_access", &format!(r#"["{active}","4321"]"#)), "b1");
}

#[test]
fn cloud_backup_fachada_web_preserva_cofre_nativo_e_respeita_pin_principal() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Vault::default());
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), vault.clone(), "teste".into()).unwrap();
    let srv = serve_http(|url| {
        if url.contains("action=") {
            "[]".into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let xt = e
        .add_source_xtream("Painel".into(), srv.clone(), "joao".into(), "segredo-cofre".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));

    let gen = call(&e, "cloud_backup_generate", "[]");
    assert!(gen.starts_with('s'));
    let code = gen[1..].to_string();

    let seal_args = serde_json::to_string(&serde_json::json!([code, r#"{"theme":"light"}"#, "{}", ""])).unwrap();
    let sealed_reply = call(&e, "cloud_backup_seal", &seal_args);
    assert!(sealed_reply.starts_with('s'), "{sealed_reply}");
    let sealed: Value = serde_json::from_str(&sealed_reply[1..]).unwrap();
    let backup_id = sealed["id"].as_str().unwrap().to_string();
    let blob_b64 = sealed["blob"].as_str().unwrap().to_string();
    // No Android, o código fica salvo no Keystore (SecretStore)
    assert_eq!(call(&e, "cloud_backup_has_code", "[]"), "b1");
    assert_eq!(
        iptv_ffi::SecretStore::get(&*vault, "cloud_backup:code".to_string()).as_deref(),
        Some(code.as_str())
    );
    // Atualizar usando código vazio ("") lê direto do cofre sem devolver o código à página
    let update_args = serde_json::to_string(&serde_json::json!(["", r#"{"theme":"dark"}"#, "{}", ""])).unwrap();
    let updated: Value = serde_json::from_str(&call(&e, "cloud_backup_seal", &update_args)[1..]).unwrap();
    assert_eq!(updated["id"], backup_id);
    assert_eq!(updated["code"], "");

    // Outro aparelho com cofre limpo
    let dir2 = tempfile::tempdir().unwrap();
    let vault2 = Arc::new(Vault::default());
    let e2 = Engine::new(dir2.path().to_string_lossy().into_owned(), vault2.clone(), "teste".into()).unwrap();

    // Código errado falha
    let other_code = call(&e2, "cloud_backup_generate", "[]")[1..].to_string();
    let bad_args = serde_json::to_string(&serde_json::json!([other_code, blob_b64, ""])).unwrap();
    assert!(call(&e2, "cloud_backup_open", &bad_args).starts_with('x'));

    // Restauração salva a senha direto no cofre nativo, não expõe à página e NÃO adota o código do aparelho A
    let open_args = serde_json::to_string(&serde_json::json!([code, blob_b64, ""])).unwrap();
    let open_reply = call(&e2, "cloud_backup_open", &open_args);
    assert!(open_reply.starts_with('s'), "{open_reply}");
    assert!(!open_reply.contains("segredo-cofre"));
    assert_eq!(call(&e2, "cloud_backup_has_code", "[]"), "b0");
    assert_eq!(iptv_ffi::SecretStore::get(&*vault2, "cloud_backup:code".to_string()), None);
    let opened: Value = serde_json::from_str(&open_reply[1..]).unwrap();
    assert_eq!(opened["player_prefs"]["theme"], "light");
    assert_eq!(opened["effects"][0]["type"], "config_imported");
    assert_eq!(opened["effects"][0]["sources"][0]["id"], xt);
    assert_eq!(opened["effects"][0]["sources"][0]["secret_required"], false);
    assert_eq!(
        iptv_ffi::SecretStore::get(&*vault2, iptv_core::secrets::secret_key_for_source(&xt))
            .as_deref(),
        Some("segredo-cofre")
    );

    // PIN do perfil principal é cobrado pelo próprio núcleo em seal/open/token/saved_code/forget_code
    let main_id = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "set_profile_pin", &format!(r#"["{main_id}","1234","4321",true]"#)), "u");
    assert_eq!(call(&e, "add_profile", r#"["x","Ana"]"#), "u");
    let ana_id = json(&e, "profiles", "[]")["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Ana")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(call(&e, "select_profile", &format!(r#"["{ana_id}"]"#)), "u");
    assert_eq!(call(&e, "verify_main_profile_pin", r#"["0000"]"#), "b0");
    assert_eq!(call(&e, "verify_main_profile_pin", r#"["4321"]"#), "b1");
    assert!(call(&e, "cloud_backup_token", &serde_json::json!([code, "0000"]).to_string()).starts_with('x'));
    assert!(call(&e, "cloud_backup_seal", &serde_json::json!(["", "{}", "{}", "0000"]).to_string()).starts_with('x'));
    assert!(call(&e, "cloud_backup_open", &serde_json::json!([code, blob_b64, "0000"]).to_string()).starts_with('x'));
    assert!(call(&e, "cloud_backup_saved_code", r#"["0000"]"#).starts_with('x'));
    assert_eq!(call(&e, "cloud_backup_saved_code", r#"["4321"]"#), format!("s{code}"));
    let tok_from_vault: Value = serde_json::from_str(&call(&e, "cloud_backup_token", r#"["","4321"]"#)[1..]).unwrap();
    assert_eq!(tok_from_vault["id"], backup_id);
    assert_eq!(tok_from_vault["code"], "");
    assert_eq!(call(&e, "cloud_backup_forget_code", &serde_json::json!([backup_id, "4321"]).to_string()), "b1");
    assert_eq!(call(&e, "cloud_backup_has_code", "[]"), "b0");
}

#[test]
fn gravacao_na_fachada_web_espelha_wasm_guarded_pin_infantil_e_conexoes() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering as AtOrd};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let srv = std::thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while !stop_srv.load(AtOrd::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body: String = if req.contains("action=get_live_categories") {
                r#"[{"category_id":"1","category_name":"Canais"}]"#.into()
            } else if req.contains("action=get_live_streams") {
                r#"[{"num":1,"name":"Canal Um","stream_id":1,"category_id":"1"}]"#.into()
            } else if req.contains("action=get_") {
                r#"[]"#.into()
            } else {
                r#"{"user_info":{"auth":1,"active_cons":"1","max_connections":"1"}}"#.into()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let xt = e
        .add_source_xtream("XT".into(), format!("http://127.0.0.1:{port}"), "u".into(), "p".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    stop.store(true, AtOrd::Relaxed);
    let _ = srv.join();

    let active = json(&e, "profiles", "[]")["active"].as_str().unwrap().to_string();
    // Método desconhecido contendo "recording" cai em looks_guarded (`x...`), nunca `u`.
    assert!(call(&e, "recording_desconhecido", "[]").starts_with('x'));

    // Desligada e sem aceite por padrão.
    assert_eq!(json(&e, "recording_prefs", &format!(r#"["{active}"]"#))["enabled"], false);
    assert!(call(&e, "set_recording_prefs", &format!(r#"["{active}","{{\"enabled\":true}}"]"#)).starts_with('x'));
    assert_eq!(
        json(&e, "recording_can_start", &format!(r#"["{xt}",true,"",false,5000000000,0]"#))["reason"],
        "notice_required"
    );

    // Aceita aviso e ativa.
    assert_eq!(json(&e, "accept_recording_notice", &format!(r#"["{active}"]"#))["notice_accepted"], true);
    assert_eq!(call(&e, "set_recording_prefs", &format!(r#"["{active}","{{\"enabled\":true,\"limit_mb\":2048}}"]"#)), "u");

    // `xtream_conn:{xt}` no SQLite tem max=1, active=1: barra nova gravação sem precisar de dica do cliente!
    let info = json(&e, "xtream_account_info", "[]");
    let now = info[&xt]["checkedAt"].as_i64().unwrap() + 5;
    assert_eq!(
        json(&e, "recording_can_start", &format!(r#"["{xt}",false,"",false,5000000000,{now}]"#))["reason"],
        "connection_limit_reached"
    );

    // Cria, lista, reconcilia e apaga gravação.
    let entry = serde_json::json!({
        "id": "rec_web_1",
        "source_id": xt,
        "channel_id": format!("{xt}:1"),
        "channel_name": "Canal Um",
        "program_title": "Programa EPG",
        "started_at": now,
        "scheduled_end_at": now + 3600,
        "duration_secs": 0,
        "file_path": "/rec/web1.ts",
        "size_bytes": 512,
        "status": "recording",
        "format": "ts",
        "created_at": now,
        "updated_at": now
    });
    assert_eq!(json(&e, "recording_create", &serde_json::json!([entry.to_string()]).to_string())["id"], "rec_web_1");
    assert_eq!(json(&e, "recordings", "[]").as_array().unwrap().len(), 1);
    assert_eq!(call(&e, "recording_reconcile_interrupted", &format!("[{}]", now + 10)), "n1");
    assert_eq!(json(&e, "recordings", "[]")[0]["status"], "stopped");

    // Perfil infantil não acessa nem cria gravação.
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "add_profile", r#"["","Criança"]"#), "u");
    let kid = json(&e, "profiles", "[]")["profiles"].as_array().unwrap()[1]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "configure_child", &format!(r#"["{kid}",true,"1234"]"#)), "u");
    assert_eq!(call(&e, "select_profile", &format!(r#"["{kid}"]"#)), "u");
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    assert!(call(&e, "accept_recording_notice", &format!(r#"["{kid}"]"#)).starts_with('x'));
    // Nunca aceita aviso ou altera preferências de outro perfil pelo id (mesmo desbloqueado).
    assert!(call(&e, "accept_recording_notice", &format!(r#"["{active}"]"#)).starts_with('x'));
    assert!(call(&e, "set_recording_prefs", &format!(r#"["{active}","{{\"enabled\":false}}"]"#)).starts_with('x'));
    assert_eq!(json(&e, "recordings", "[]"), serde_json::json!([]));

    // Ao reaproveitar a conexão do player (`reusing=true`) ou logo após pará-lo (`freed=true`), max=1/active=1 não bloqueia.
    assert_eq!(call(&e, "select_profile_with_pin", &format!(r#"["{active}","1234"]"#)), "u");
    assert_eq!(
        json(&e, "recording_can_start", &format!(r#"["{xt}",true,"",false,5000000000,{now}]"#))["ok"],
        true
    );
    assert_eq!(
        json(&e, "recording_can_start", &format!(r#"["{xt}",false,"",false,5000000000,{now},true]"#))["ok"],
        true
    );
    assert_eq!(call(&e, "recording_has_drm", r##"["#EXTM3U\n#EXT-X-KEY:METHOD=AES-128\n"]"##), "b1");
    assert_eq!(call(&e, "recording_has_drm", r##"["#EXTM3U\n#EXTINF:4,\nseg.ts\n"]"##), "b0");

    // Com auth_pending, todos os métodos protegidos recusam (`x...`) e can_start devolve pending_profile.
    assert_eq!(call(&e, "set_profile_pin", &format!(r#"["{active}","1234","4321",true]"#)), "u");
    drop(e);
    let e2 = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert!(call(&e2, "recording_prefs", &format!(r#"["{active}"]"#)).starts_with('x'));
    assert!(call(&e2, "recordings", "[]").starts_with('x'));
    assert!(call(&e2, "recording_delete", r#"["rec_web_1"]"#).starts_with('x'));
    assert_eq!(
        json(&e2, "recording_can_start", &format!(r#"["{xt}",true,"",false,5000000000,{now}]"#))["reason"],
        "pending_profile"
    );
    assert_eq!(call(&e2, "select_profile_with_pin", &format!(r#"["{active}","4321"]"#)), "u");
    assert_eq!(call(&e2, "recording_delete", r#"["rec_web_1"]"#), "b1");
}

#[test]
fn fachada_web_conta_tarsio_guarda_chaves_no_cofre_e_exige_pin() {
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();
    let vault1 = Arc::new(Vault::default());
    let vault2 = Arc::new(Vault::default());
    let src_engine = Engine::new(dir1.path().to_string_lossy().into_owned(), vault1.clone(), "teste".into()).unwrap();
    let dst_engine = Engine::new(dir2.path().to_string_lossy().into_owned(), vault2.clone(), "teste".into()).unwrap();
    let srv = serve_http(|url| {
        if url.contains("action=") {
            "[]".into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let xt = src_engine
        .add_source_xtream("Painel".into(), srv, "u1".into(), "segredo-conta".into(), None, None)
        .unwrap();
    assert!(src_engine.wait_idle(20_000));
    let created_reply = call(&src_engine, "account_tv_create", r#"["Joao.Ferreira","aurora vento montanha livro","Sala",1780000000,""]"#);
    assert!(created_reply.starts_with('s'), "{created_reply}");
    let created: Value = serde_json::from_str(&created_reply[1..]).unwrap();
    // DEK nunca volta para o WebView em claro
    assert!(created.get("dek_b64").is_none());
    let rec_code = created["recovery_code"].as_str().unwrap().to_string();
    let device_id = created["device_id"].as_str().unwrap().to_string();
    let env_json = created["envelope"].to_string();
    // antes de o servidor confirmar, nada foi para o cofre
    assert_eq!(call(&src_engine, "account_has_session", "[]"), "b0");
    assert_eq!(call(&src_engine, "account_session_commit", r#"[""]"#), "u");
    assert_eq!(call(&src_engine, "account_has_session", "[]"), "b1");
    assert!(iptv_ffi::SecretStore::get(&*vault1, "account:session".to_string()).is_some());

    let info: Value = serde_json::from_str(&call(&src_engine, "account_session_info", "[]")[1..]).unwrap();
    assert_eq!(info["connected"], true);
    assert!(info.get("dek_b64").is_none());
    assert!(info.get("write_token").is_none());

    let sealed_reply = call(&src_engine, "account_tv_seal_drawer", &serde_json::json!(["", device_id, "Sala", 2, 1780000050, r#"{"theme":"light"}"#, "{}", ""]).to_string());
    assert!(sealed_reply.starts_with('s'), "{sealed_reply}");
    let sealed: Value = serde_json::from_str(&sealed_reply[1..]).unwrap();
    assert!(sealed.get("payload").is_none(), "{sealed_reply}");
    let blob_b64 = sealed["blob_b64"].as_str().unwrap().to_string();

    // Segundo aparelho (Keystore próprio) entra pela senha, vincula aparelho, previsualiza e aplica
    let unlock_reply = call(&dst_engine, "account_tv_unlock", &serde_json::json!(["joao.ferreira", "aurora vento montanha livro", env_json, ""]).to_string());
    assert!(unlock_reply.starts_with('s'), "{unlock_reply}");
    let unlocked: Value = serde_json::from_str(&unlock_reply[1..]).unwrap();
    assert!(unlocked.get("dek_b64").is_none());

    let bind_reply = call(&dst_engine, "account_tv_bind_device", &serde_json::json!([env_json, "", "", "Quarto", 1780000100, ""]).to_string());
    assert!(bind_reply.starts_with('s'), "{bind_reply}");
    let bound: Value = serde_json::from_str(&bind_reply[1..]).unwrap();
    let env2_json = bound["envelope"].to_string();
    assert_eq!(call(&dst_engine, "account_session_commit", r#"[""]"#), "u");
    assert_eq!(bound["index"]["devices"].as_array().unwrap().len(), 2);

    let prev_reply = call(&dst_engine, "account_tv_preview_drawer", &serde_json::json!(["", device_id, blob_b64, ""]).to_string());
    assert!(prev_reply.starts_with('s'), "{prev_reply}");
    let prev: Value = serde_json::from_str(&prev_reply[1..]).unwrap();
    assert_eq!(prev["summary"]["sources_count"], 1);

    let apply_reply = call(&dst_engine, "account_tv_apply_drawer", &serde_json::json!(["", device_id, blob_b64, ""]).to_string());
    assert!(apply_reply.starts_with('s'), "{apply_reply}");
    let applied: Value = serde_json::from_str(&apply_reply[1..]).unwrap();
    assert_eq!(applied["player_prefs"]["theme"], "light");
    assert_eq!(
        iptv_ffi::SecretStore::get(&*vault2, iptv_core::secrets::secret_key_for_source(&xt)).as_deref(),
        Some("segredo-conta")
    );

    // já sincronizada: o que se apaga aqui passa a barrar gravações antigas
    assert_eq!(call(&dst_engine, "account_session_update", &serde_json::json!([r#"{"last_synced_version":1}"#, ""]).to_string()), "u");
    // Excluir na TV (casco fino) deixa a marca, que vai na gaveta; a gravação antiga não devolve a lista
    let effects = call(&dst_engine, "dispatch", &serde_json::json!([serde_json::json!({"type": "remove_source", "id": xt}).to_string()]).to_string());
    assert!(effects.starts_with('s'), "{effects}");
    assert!(dst_engine.wait_idle(20_000));
    let again = call(&dst_engine, "account_tv_apply_drawer", &serde_json::json!(["", device_id, blob_b64, "", "delete"]).to_string());
    assert!(again.starts_with('s'), "{again}");
    assert_eq!(serde_json::from_str::<Value>(&again[1..]).unwrap()["publish"], true);
    let mine = call(&dst_engine, "account_tv_seal_drawer", &serde_json::json!(["", device_id, "Quarto", 3, unix_secs(), "", "{}", ""]).to_string());
    assert!(!mine.contains("segredo-conta"), "a senha da lista não volta para a página: {mine}");
    let mine: Value = serde_json::from_str(&mine[1..]).unwrap();
    let session: Value = serde_json::from_str(&iptv_ffi::SecretStore::get(&*vault2, "account:session".to_string()).unwrap()).unwrap();
    let dek = iptv_core::account::decode_dek_b64(session["dek_b64"].as_str().unwrap()).unwrap();
    let opened = iptv_core::account::open_drawer_base64(&dek, session["device_id"].as_str().unwrap(), mine["blob_b64"].as_str().unwrap()).unwrap();
    let mine = serde_json::json!({ "payload": opened });
    assert!(mine["payload"]["config"]["sources"].as_array().unwrap().iter().all(|s| s["id"] != xt.as_str()), "{mine}");
    assert_eq!(mine["payload"]["deletions"][0]["id"], xt.as_str());
    assert_eq!(call(&dst_engine, "account_deletions_published", "[]"), "u");

    // Troca de senha e recuperação funcionam usando a DEK do Keystore
    let rewrap_reply = call(&dst_engine, "account_tv_rewrap_password", &serde_json::json!([env2_json, "", "joao.ferreira", "outra senha quatro palavras", ""]).to_string());
    assert!(rewrap_reply.starts_with('s'), "{rewrap_reply}");
    let rewrap_env = serde_json::from_str::<Value>(&rewrap_reply[1..]).unwrap()["envelope"].to_string();
    let rec_reply = call(&dst_engine, "account_tv_unlock_recovery", &serde_json::json!([rec_code, rewrap_env, ""]).to_string());
    assert!(rec_reply.starts_with('s'), "{rec_reply}");

    // PIN do perfil principal é exigido mesmo com perfil secundário ativo
    let main_id = json(&dst_engine, "profiles", "[]")["active"].as_str().unwrap().to_string();
    assert_eq!(call(&dst_engine, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&dst_engine, "set_profile_pin", &format!(r#"["{main_id}","1234","4321",true]"#)), "u");
    assert_eq!(call(&dst_engine, "add_profile", r#"["x","Ana"]"#), "u");
    let ana_id = json(&dst_engine, "profiles", "[]")["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Ana")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(call(&dst_engine, "select_profile", &format!(r#"["{ana_id}"]"#)), "u");
    assert!(call(&dst_engine, "account_session_auth", r#"["0000"]"#).starts_with('x'));
    assert!(call(&dst_engine, "account_session_auth", r#"["4321"]"#).starts_with('s'));
    assert!(call(&dst_engine, "account_session_clear", r#"["0000"]"#).starts_with('x'));
    assert_eq!(call(&dst_engine, "account_session_clear", r#"["4321"]"#), "b1");
    assert_eq!(call(&dst_engine, "account_has_session", "[]"), "b0");
}

#[test]
fn fachada_web_conta_tarsio_e_monotonica_para_infantil_e_rotaciona_recuperacao() {
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();
    let vault1 = Arc::new(Vault::default());
    let vault2 = Arc::new(Vault::default());
    let src_engine = Engine::new(dir1.path().to_string_lossy().into_owned(), vault1, "teste".into()).unwrap();
    let dst_engine = Engine::new(dir2.path().to_string_lossy().into_owned(), vault2, "teste".into()).unwrap();

    // Cria perfil infantil Kids e perfil novo infantil NovoKids no aparelho origem
    assert_eq!(call(&src_engine, "add_profile", r#"["k","Kids"]"#), "u");
    assert_eq!(call(&src_engine, "add_profile", r#"["nk","NovoKids"]"#), "u");
    let src_profs = json(&src_engine, "profiles", "[]");
    let kids_id = src_profs["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Kids").unwrap()["id"].as_str().unwrap().to_string();
    let nk_id = src_profs["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "NovoKids").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&src_engine, "configure_child", &format!(r#"["{kids_id}",true,""]"#)), "u");
    assert_eq!(call(&src_engine, "configure_child", &format!(r#"["{nk_id}",true,""]"#)), "u");

    let created_reply = call(&src_engine, "account_tv_create", r#"["Clara.Ffi","livro vento oceano pedra","Sala",1780000000,""]"#);
    assert!(created_reply.starts_with('s'), "{created_reply}");
    let created: Value = serde_json::from_str(&created_reply[1..]).unwrap();
    let device_id = created["device_id"].as_str().unwrap().to_string();
    let old_code = created["recovery_code"].as_str().unwrap().to_string();
    let env_json = created["envelope"].to_string();
    assert_eq!(call(&src_engine, "account_session_commit", r#"[""]"#), "u");

    // Rotação de código de recuperação na TV
    let rot_reply = call(&src_engine, "account_tv_rotate_recovery", &serde_json::json!([env_json, "", ""]).to_string());
    assert!(rot_reply.starts_with('s'), "{rot_reply}");
    let rotated: Value = serde_json::from_str(&rot_reply[1..]).unwrap();
    let new_code = rotated["recovery_code"].as_str().unwrap().to_string();
    let next_env = rotated["envelope"].to_string();
    assert_ne!(old_code, new_code);
    assert!(call(&src_engine, "account_tv_unlock_recovery", &serde_json::json!([old_code, next_env, ""]).to_string()).starts_with('x'));
    assert!(call(&src_engine, "account_tv_unlock_recovery", &serde_json::json!([new_code, next_env, ""]).to_string()).starts_with('s'));

    let sealed_reply = call(&src_engine, "account_tv_seal_drawer", &serde_json::json!(["", device_id, "Sala", 2, 1780000050, "{}", "{}", ""]).to_string());
    let blob_kids = serde_json::from_str::<Value>(&sealed_reply[1..]).unwrap()["blob_b64"].as_str().unwrap().to_string();

    // Destino tem Kids adulto; ao aplicar gaveta infantil, Kids vira infantil e NovoKids nasce infantil
    assert!(call(&dst_engine, "account_tv_unlock", &serde_json::json!(["clara.ffi", "livro vento oceano pedra", next_env, ""]).to_string()).starts_with('s'));
    assert_eq!(call(&dst_engine, "add_profile", r#"["k2","Kids"]"#), "u");
    let prev1 = serde_json::from_str::<Value>(&call(&dst_engine, "account_tv_preview_drawer", &serde_json::json!(["", device_id, blob_kids, ""]).to_string())[1..]).unwrap();
    assert!(prev1["summary"]["child_restrictions_added"].as_array().unwrap().iter().any(|x| x == "Kids"));
    assert!(prev1["summary"]["child_restrictions_added"].as_array().unwrap().iter().any(|x| x == "NovoKids"));
    assert!(call(&dst_engine, "account_tv_apply_drawer", &serde_json::json!(["", device_id, blob_kids, ""]).to_string()).starts_with('s'));

    let dst_profs1 = json(&dst_engine, "profiles", "[]");
    assert_eq!(dst_profs1["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Kids").unwrap()["child"], true);
    assert_eq!(dst_profs1["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "NovoKids").unwrap()["child"], true);

    // Origem tenta liberar Kids (child=false); destino mantém Kids infantil e avisa na confirmação
    assert_eq!(call(&src_engine, "configure_child", &format!(r#"["{kids_id}",false,""]"#)), "u");
    let sealed_unlock = call(&src_engine, "account_tv_seal_drawer", &serde_json::json!(["", device_id, "Sala", 3, 1780000080, "{}", "{}", ""]).to_string());
    let blob_unlock = serde_json::from_str::<Value>(&sealed_unlock[1..]).unwrap()["blob_b64"].as_str().unwrap().to_string();

    let prev2 = serde_json::from_str::<Value>(&call(&dst_engine, "account_tv_preview_drawer", &serde_json::json!(["", device_id, blob_unlock, ""]).to_string())[1..]).unwrap();
    assert!(prev2["summary"]["child_unlock_ignored"].as_array().unwrap().iter().any(|x| x == "Kids"));
    assert!(call(&dst_engine, "account_tv_apply_drawer", &serde_json::json!(["", device_id, blob_unlock, ""]).to_string()).starts_with('s'));
    let dst_profs2 = json(&dst_engine, "profiles", "[]");
    assert_eq!(dst_profs2["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "Kids").unwrap()["child"], true);
}

fn unix_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

#[test]
fn marcar_filme_como_visto_vale_para_todas_as_versoes_no_continuar_assistindo() {
    let (_d, e, a, b) = engine_with_two_lists();
    let versions = json(&e, "versions", &format!(r#"["{}"]"#, id_named(&e, "Filme Bom")));
    let find = |source: &str, name: &str| versions.as_array().unwrap().iter().find(|v| v["source"] == source && v["name"].as_str().unwrap().contains(name)).unwrap()["id"].as_str().unwrap().to_string();
    let (hd, dub) = (find(&a, "HD"), find(&b, "DUB"));
    save(&e, &a, &hd, 40);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    save(&e, &b, &dub, 60);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
    // marcar a versão A esconde também a B (a marca vale para o título)
    let now = unix_secs();
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{hd}",true,{now}]"#)), "u");
    assert!(json(&e, "continue_watching", "[10]").as_array().unwrap().is_empty());
    assert!(json(&e, "home_candidates", &format!("[{now},10]"))["continue"].as_array().unwrap().is_empty());
    // desmarcar partindo da B devolve o título
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{dub}",false,{now}]"#)), "u");
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
}

#[test]
fn marcar_serie_ou_episodio_como_visto_esconde_episodios_em_todas_as_versoes() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list = |host: &str| {
        format!("#EXTM3U\n#EXTINF:-1 group-title=\"Series\",Serie Boa (2019) S01E01 - Piloto\nhttp://{host}/series/u/p/1.mkv\n#EXTINF:-1 group-title=\"Series\",Serie Boa (2019) S01E02 - Segundo\nhttp://{host}/series/u/p/2.mkv\n").into_bytes()
    };
    let a = e.add_source_m3u_bytes("A".into(), list("a.invalid")).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), list("b.invalid")).unwrap();
    e.set_active_source(a.clone());
    assert!(e.wait_idle(20_000));
    let page = json(&e, "items_page", r#"["series","",0,10]"#);
    let series = page["items"][0]["id"].as_str().unwrap().to_string();
    let versions = json(&e, "versions", &format!(r#"["{series}"]"#));
    let first_episode = |source: &str| {
        let sid = versions.as_array().unwrap().iter().find(|v| v["source"] == source).unwrap()["id"].as_str().unwrap().to_string();
        json(&e, "series_info", &format!(r#"["{sid}"]"#))["seasons"][0]["episodes"][0]["id"].as_str().unwrap().to_string()
    };
    let (ep_a, ep_b) = (first_episode(&a), first_episode(&b));
    let play = |source: &str, id: &str| e.save_progress(iptv_ffi::MediaKind::Episode, source.into(), id.into(), 30, Some(100)).unwrap();
    play(&a, &ep_a);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
    // série marcada: o episódio pela metade sai de continuar assistindo e do Watch Next
    let now = unix_secs();
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{series}",true,{now}]"#)), "u");
    assert!(json(&e, "continue_watching", "[10]").as_array().unwrap().is_empty());
    assert!(json(&e, "home_candidates", &format!("[{now},10]"))["continue"].as_array().unwrap().is_empty());
    // voltar a assistir (progresso mais novo que a marca) traz de volta
    std::thread::sleep(std::time::Duration::from_millis(1100));
    play(&a, &ep_a);
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
    // desmarcar a série também traz de volta
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{series}",true,{}]"#, unix_secs() + 1)), "u");
    assert!(json(&e, "continue_watching", "[10]").as_array().unwrap().is_empty());
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{series}",false,{now}]"#)), "u");
    assert_eq!(json(&e, "continue_watching", "[10]").as_array().unwrap().len(), 1);
    // episódio marcado na versão A: some o progresso do mesmo episódio nas duas versões
    play(&b, &ep_b);
    assert_eq!(call(&e, "set_recommendation_watched", &format!(r#"["{ep_a}",true,{}]"#, unix_secs())), "u");
    assert!(json(&e, "continue_watching", "[10]").as_array().unwrap().is_empty());
    let (a_has, b_has) = e.progress_updated_at(iptv_ffi::MediaKind::Episode, a.clone(), ep_a.clone()).map(|p| (p.is_some(), e.progress_updated_at(iptv_ffi::MediaKind::Episode, b.clone(), ep_b.clone()).unwrap().is_some())).unwrap();
    assert!(!a_has && !b_has, "o progresso do episódio some nas duas versões");
}

const ZAP: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Um\",A\nhttp://h.invalid/live/u/p/1.ts\n\
#EXTINF:-1 group-title=\"Um\",B\nhttp://h.invalid/live/u/p/2.ts\n\
#EXTINF:-1 group-title=\"Oculta\",C\nhttp://h.invalid/live/u/p/3.ts\n\
#EXTINF:-1 group-title=\"Trancada\",D\nhttp://h.invalid/live/u/p/4.ts\n\
#EXTINF:-1 group-title=\"Um\",E\nhttp://h.invalid/live/u/p/5.ts\n\
#EXTINF:-1 group-title=\"Dois\",F\nhttp://h.invalid/live/u/p/6.ts\n";

fn action(e: &Engine, value: Value) -> String {
    call(e, "dispatch", &serde_json::json!([value.to_string()]).to_string())
}

#[test]
fn ch_mais_e_menos_seguem_a_categoria_aberta_e_pulam_ocultos_e_bloqueados() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let source = e.add_source_m3u_bytes("Lista".into(), ZAP.as_bytes().to_vec()).unwrap();
    assert!(e.wait_idle(20_000));
    let cats = json(&e, "categories", r#"["live"]"#);
    let cat = |name: &str| cats.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let (um, oculta, trancada) = (cat("Um"), cat("Oculta"), cat("Trancada"));
    let hidden = call(&e, "organize_categories_batch", &serde_json::json!([source, "live", serde_json::json!([oculta]).to_string(), "hide"]).to_string());
    assert!(!hidden.starts_with('x') && !hidden.starts_with('e'), "{hidden}");
    assert_eq!(call(&e, "set_pin", r#"["1234","s"]"#), "u");
    assert_eq!(call(&e, "set_category_locked", &format!(r#"["{trancada}",true]"#)), "u");
    call(&e, "lock_now", "[]");

    let id_of = |name: &str| {
        let page = json(&e, "items_page", r#"["live","",0,50]"#);
        page["items"].as_array().unwrap().iter().find(|i| i["name"] == name).unwrap()["id"].as_str().unwrap().to_string()
    };
    let play = |name: &str| assert!(action(&e, serde_json::json!({"type": "play_item", "id": id_of(name)})).starts_with('s'));
    let step = |key: &str| -> String {
        let reply = action(&e, serde_json::json!({"type": "key", "key": key}));
        let effects: Value = serde_json::from_str(reply.strip_prefix('s').unwrap()).unwrap();
        let next = effects.as_array().unwrap().iter().find(|f| f["type"] == "play").unwrap_or_else(|| panic!("sem troca: {reply}"));
        let page = json(&e, "items_page", r#"["live","",0,50]"#);
        page["items"].as_array().unwrap().iter().find(|i| i["id"] == next["item_id"]).unwrap()["name"].as_str().unwrap().to_string()
    };

    // sem categoria aberta (e nos favoritos, como no Tizen): todos, sem os ocultos nem os bloqueados
    play("A");
    assert_eq!([step("ch_up"), step("ch_up"), step("ch_up"), step("ch_up")], ["B", "E", "F", "A"]);
    assert_eq!(step("ch_down"), "F");
    // com a categoria aberta, só os dela, com volta
    assert_eq!(call(&e, "set_live_context", &format!(r#"["{um}"]"#)), "u");
    play("B");
    assert_eq!([step("ch_up"), step("ch_up"), step("ch_down")], ["E", "A", "E"]);

    // a ordem guardada acompanha o que muda: ocultar tira, mostrar devolve
    assert_eq!(call(&e, "set_live_context", r#"[""]"#), "u");
    assert_eq!(step("ch_up"), "F");
    let organize = |action: &str| {
        let reply = call(&e, "organize_categories_batch", &serde_json::json!([source, "live", serde_json::json!([oculta]).to_string(), action]).to_string());
        assert!(!reply.starts_with('x') && !reply.starts_with('e'), "{reply}");
    };
    organize("show");
    play("B");
    assert_eq!(step("ch_up"), "C");
    organize("hide");
    play("B");
    assert_eq!(step("ch_up"), "E");
}

#[test]
fn cadastrar_fonte_e_mudar_ajuste_pela_pagina_valem_depois_de_reabrir() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Vault::default());
    let srv = serve_http(|url| if url.contains("action=") { "[]".into() } else { r#"{"user_info":{"auth":1}}"#.into() });
    let open = || Engine::new(dir.path().to_string_lossy().into_owned(), vault.clone(), "teste".into()).unwrap();
    let e = open();
    let record = |id: &str, kind: &str, url: &str, user: Option<&str>| {
        serde_json::json!({"id": id, "name": id, "kind": kind, "url": url, "username": user,
            "secret_ref": user.map(|_| format!("src:{id}")), "user_agent": null, "refresh_hours": 24})
    };
    let ok = |value: Value| {
        let reply = action(&e, value);
        assert!(reply.starts_with('s'), "{reply}");
    };
    ok(serde_json::json!({"type": "add_source", "source": record("sx", "xtream", &srv, Some("u1")), "password": "segredo"}));
    ok(serde_json::json!({"type": "add_source", "source": record("sm", "m3u_url", "http://u:p@h.invalid/l.m3u", None)}));
    ok(serde_json::json!({"type": "add_source", "source": record("sf", "m3u_file", "lista.m3u", None), "content": ZAP}));
    ok(serde_json::json!({"type": "set_settings", "patch": {"epg_shift_hours": 2.0, "playback": {"buffer_ms": 10000}}}));
    assert!(e.wait_idle(20_000));
    let key = iptv_core::secrets::secret_key_for_source("sx");
    assert_eq!(iptv_ffi::SecretStore::get(&*vault, key.clone()).as_deref(), Some("segredo"));
    // editar com o endereço que a tela mostra (sem a senha) não perde o guardado
    let shown = json(&e, "snapshot_json", "[]");
    let shown_url = shown["sources"].as_array().unwrap().iter().find(|s| s["id"] == "sm").unwrap()["url"].as_str().unwrap().to_string();
    assert!(!shown_url.contains(":p@"));
    let hidden = |id: &str| shown["sources"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["url_redacted"].clone();
    assert_eq!((hidden("sm"), hidden("sx")), (Value::Bool(true), Value::Bool(false)), "a página sabe que há algo escondido");
    ok(serde_json::json!({"type": "add_source", "source": record("sm", "m3u_url", &shown_url, None)}));
    let mut list = shown["sources"].clone();
    list.as_array_mut().unwrap().iter_mut().for_each(|s| s["refresh_hours"] = serde_json::json!(6));
    ok(serde_json::json!({"type": "sources_loaded", "sources": list}));
    assert!(e.wait_idle(20_000));
    drop(e);

    let e = open();
    assert!(e.wait_idle(20_000));
    let snap = json(&e, "snapshot_json", "[]");
    let sources = snap["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 3, "{snap}");
    assert!(sources.iter().all(|s| s["refresh_hours"] == 6), "{snap}");
    assert_eq!(snap["settings"]["epg_shift_hours"], 2.0);
    assert_eq!(snap["settings"]["buffer_ms"], 10000);
    let exported = e.export_config().unwrap();
    // a exportação tira a senha e marca que ela existe: o endereço guardado não foi trocado pelo mostrado
    let exported: Value = serde_json::from_str(&exported).unwrap();
    let kept = exported["sources"].as_array().unwrap().iter().find(|s| s["id"] == "sm").unwrap();
    assert_eq!(kept["secret_required"], true, "{exported}");
    assert_eq!(snap["counts"]["live"], 6, "a lista de arquivo foi importada: {snap}");
}

/// Toda ação que a página envia tem resposta no nativo; o que não existe devolve erro em vez de sumir.
#[test]
fn toda_acao_da_pagina_e_conhecida_pelo_nativo() {
    let mut files = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/tizen_web/src")];
    let mut types = std::collections::BTreeSet::new();
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|f| f.unwrap().path()));
            continue;
        }
        if path.extension().is_none_or(|x| x != "ts") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for call in text.split("ispatch({").skip(1) {
            let Some(field) = call.split_once("type:").map(|(_, rest)| rest) else { continue };
            // o valor de `type` pode ser uma escolha entre dois nomes
            let value = field.split([',', '}']).next().unwrap_or_default();
            let quoted: Vec<&str> = value.split('\'').collect();
            let chosen = value.contains('?');
            for (i, name) in quoted.iter().enumerate() {
                if i % 2 == 1 && (!chosen || value.split('?').nth(1).is_some_and(|after| after.contains(&format!("'{name}'")))) {
                    types.insert(name.to_string());
                }
            }
        }
    }
    assert!(types.len() > 12, "{types:?}");
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    for ty in &types {
        let reply = action(&e, serde_json::json!({"type": ty}));
        assert!(!reply.contains("ação desconhecida"), "{ty}: {reply}");
    }
    assert!(action(&e, serde_json::json!({"type": "nao_existe"})).contains("ação desconhecida"));
}

#[test]
fn perfil_infantil_muda_ajuste_comum_mas_nao_libera_servidor_sem_https() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let set = |patch: Value| action(&e, serde_json::json!({"type": "set_settings", "patch": patch}));
    assert!(set(serde_json::json!({"allowed_cleartext_hosts": ["a.invalid"]})).starts_with('s'));
    let kid = e.add_profile("Kids".into()).unwrap();
    assert_eq!(call(&e, "set_pin", r#"["1234","s"]"#), "u");
    let configured = call(&e, "configure_child", &format!(r#"["{kid}",true,"1234"]"#));
    assert!(!configured.starts_with('x') && !configured.starts_with('e'), "{configured}");
    e.select_profile(kid).unwrap();
    assert!(set(serde_json::json!({"epg_shift_hours": 1.0})).starts_with('s'));
    assert!(set(serde_json::json!({"allowed_cleartext_hosts": ["a.invalid", "b.invalid"]})).contains("PIN"));
}

/// Medida do CH+/CH− com 30 mil canais (`cargo test --release -- --ignored --nocapture medida_do_zapping`).
#[test]
#[ignore = "medida de desempenho"]
fn medida_do_zapping_com_30_mil_canais() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let mut list = String::from("#EXTM3U\n");
    for i in 0..30_000 {
        list.push_str(&format!("#EXTINF:-1 group-title=\"G{}\",Canal {i}\nhttp://h.invalid/live/u/p/{i}.ts\n", i % 20));
    }
    e.add_source_m3u_bytes("Grande".into(), list.into_bytes()).unwrap();
    assert!(e.wait_idle(120_000));
    let page = json(&e, "items_page", r#"["live","",0,1]"#);
    assert_eq!(page["total"], 30_000);
    assert!(action(&e, serde_json::json!({"type": "play_item", "id": page["items"][0]["id"]})).starts_with('s'));
    for key in ["ch_up", "ch_up", "ch_up", "ch_down", "ch_down"] {
        let started = std::time::Instant::now();
        let reply = action(&e, serde_json::json!({"type": "key", "key": key}));
        assert!(reply.contains("\"play\""), "{reply}");
        let elapsed = started.elapsed();
        eprintln!("zapping {key}: {elapsed:?}");
    }
}

#[test]
fn ch_mais_e_menos_releem_a_ordem_depois_de_reordenar_atualizar_e_trocar_de_perfil() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let list = |names: &[(&str, &str)]| {
        let mut text = String::from("#EXTM3U\n");
        for (i, (name, group)) in names.iter().enumerate() {
            text.push_str(&format!("#EXTINF:-1 group-title=\"{group}\",{name}\nhttp://h.invalid/live/u/p/{name}{i}.ts\n"));
        }
        text
    };
    let source = serde_json::json!({"id": "sf", "name": "sf", "kind": "m3u_file", "url": "l.m3u", "username": null,
        "secret_ref": null, "user_agent": null, "refresh_hours": 24});
    let import = |content: String| {
        assert!(action(&e, serde_json::json!({"type": "add_source", "source": source, "content": content})).starts_with('s'));
        assert!(e.wait_idle(20_000));
    };
    let listed = || -> Vec<(String, String)> {
        let page = json(&e, "items_page", r#"["live","",0,50]"#);
        page["items"].as_array().unwrap().iter().map(|i| (i["id"].as_str().unwrap().to_string(), i["name"].as_str().unwrap().to_string())).collect()
    };
    // uma volta completa pelo CH+ tem de repetir a ordem da lista da página
    let assert_follows_list = |what: &str| {
        let list = listed();
        assert!(action(&e, serde_json::json!({"type": "play_item", "id": list[0].0})).starts_with('s'), "{what}");
        for expected in list.iter().cycle().skip(1).take(list.len()) {
            let reply = action(&e, serde_json::json!({"type": "key", "key": "ch_up"}));
            let effects: Value = serde_json::from_str(&reply[1..]).unwrap();
            let next = effects.as_array().unwrap().iter().find(|f| f["type"] == "play").unwrap_or_else(|| panic!("{what}: {reply}"));
            assert_eq!(next["item_id"], expected.0.as_str(), "{what}: {list:?}");
        }
    };
    import(list(&[("A", "Um"), ("B", "Um"), ("C", "Dois")]));
    assert_follows_list("primeira lista");

    let cats = json(&e, "categories", r#"["live"]"#);
    let dois = cats.as_array().unwrap().iter().find(|c| c["name"] == "Dois").unwrap()["id"].as_str().unwrap().to_string();
    let moved = call(&e, "organize_categories_batch", &serde_json::json!(["sf", "live", serde_json::json!([dois]).to_string(), "top"]).to_string());
    assert!(!moved.starts_with('x') && !moved.starts_with('e'), "{moved}");
    assert_follows_list("categorias reordenadas");

    import(list(&[("Novo", "Um"), ("A", "Um"), ("B", "Um"), ("C", "Dois")]));
    assert_eq!(listed().len(), 4);
    assert_follows_list("lista atualizada");

    // perfil infantil só com a categoria "Um": a ordem guardada do adulto não vale para ele
    let kid = e.add_profile("Kids".into()).unwrap();
    assert_eq!(call(&e, "set_pin", r#"["1234","s"]"#), "u");
    let um = cats.as_array().unwrap().iter().find(|c| c["name"] == "Um").unwrap()["id"].as_str().unwrap().to_string();
    let kid_id = kid.to_string();
    for reply in [
        call(&e, "configure_child", &serde_json::json!([kid_id, true, "1234"]).to_string()),
        call(&e, "set_child_grant", &serde_json::json!([kid_id, "sf", "live", um, true, "1234"]).to_string()),
    ] {
        assert!(!reply.starts_with('x') && !reply.starts_with('e'), "{reply}");
    }
    e.select_profile(kid).unwrap();
    assert!(e.wait_idle(20_000));
    let names: Vec<String> = listed().into_iter().map(|(_, name)| name).collect();
    assert!(!names.contains(&"C".to_string()) && names.len() == 3, "{names:?}");
    assert_follows_list("perfil infantil");
}

#[test]
fn voltar_do_player_manda_a_pagina_parar_a_sessao_que_tocava() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(id);
    let page = json(&e, "items_page", r#"["vod","",0,50]"#);
    let effects = |request: Value| -> Value {
        let reply = action(&e, request);
        serde_json::from_str(reply.strip_prefix('s').unwrap()).unwrap()
    };
    let play = effects(serde_json::json!({"type": "play_item", "id": page["items"][0]["id"]}));
    let session = play[0]["session"].clone();
    assert_eq!(effects(serde_json::json!({"type": "key", "key": "back"})), serde_json::json!([{"type": "stop", "session": session}]));
}

#[test]
fn sem_nenhuma_lista_as_telas_recebem_listas_vazias() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    assert_eq!(json(&e, "favorites", "[200]"), serde_json::json!([]));
    assert_eq!(json(&e, "continue_watching", "[50]"), serde_json::json!([]));
    for kind in ["live", "vod", "series"] {
        assert_eq!(json(&e, "categories", &format!(r#"["{kind}"]"#)), serde_json::json!([]), "{kind}");
        assert_eq!(json(&e, "items_page", &format!(r#"["{kind}","",0,30]"#)), serde_json::json!({"total": 0, "items": []}), "{kind}");
        assert_eq!(json(&e, "items_page_sorted", &format!(r#"["{kind}","",0,30,"rating",0]"#))["total"], 0, "{kind}");
    }
}


/// Data do XMLTV (`AAAAMMDDhhmmss +0000`) a partir de um instante Unix.
fn xmltv_time(unix: i64) -> String {
    let (days, secs) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}{:02}{:02}{:02} +0000", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Servidor local de um guia com um programa no ar e o seguinte, para o canal `a.br`.
fn guide_server() -> String {
    use std::io::{Read, Write};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let programme = |from: i64, to: i64, title: &str| {
        format!("<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>{title}</title></programme>", xmltv_time(from), xmltv_time(to))
    };
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><tv><channel id=\"a.br\"><display-name>Canal Um</display-name></channel>{}{}</tv>",
        programme(now - 600, now + 600, "No ar"),
        programme(now + 600, now + 1800, "Depois"),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/guia.xml", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    url
}

#[test]
fn a_fonte_xmltv_entra_e_o_guia_aparece_na_pagina_fina() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(id);
    assert_eq!(json(&e, "epg_sources_json", "[]"), serde_json::json!([]));
    // endereço recusado chega à página como erro, com o motivo
    assert!(call(&e, "epg_add_source", r#"["Guia","ftp://x/guia.xml"]"#).starts_with('x'));

    let url = guide_server();
    let added = json(&e, "epg_add_source", &serde_json::json!(["Guia", url]).to_string());
    assert_eq!(added[0]["name"], "Guia");
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while json(&e, "epg_sources_json", "[]")[0]["channel_count"] == 0 {
        assert!(std::time::Instant::now() < limit, "guia não importado: {}", json(&e, "epg_sources_json", "[]"));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let counts = json(&e, "snapshot_json", "[]")["counts"].clone();
    assert_eq!((counts["epg_channels"].as_u64(), counts["epg_matched"].as_u64()), (Some(1), Some(1)), "{counts}");
    let channels = json(&e, "items_page", r#"["live","",0,10]"#);
    let channel = channels["items"].as_array().unwrap().iter().find(|c| c["name"] == "Canal Um").unwrap()["id"].as_str().unwrap().to_string();
    let now_next = json(&e, "now_next", &serde_json::json!([serde_json::json!([channel]).to_string(), 0]).to_string());
    assert_eq!(now_next[&channel]["now"]["t"], "No ar", "{now_next}");
    assert_eq!(now_next[&channel]["next"]["t"], "Depois");

    let one = serde_json::json!([channel]).to_string();
    let binding = json(&e, "epg_channel_binding", &one);
    assert_eq!((binding["epg_id"].as_str(), binding["source_name"].as_str()), (Some("a.br"), Some("Guia")), "{binding}");
    let candidates = json(&e, "epg_channel_candidates", &serde_json::json!([channel, "", 10]).to_string());
    assert_eq!(candidates[0]["epg_id"], "a.br");
    assert_eq!(call(&e, "epg_is_topic_index_ready", "[]"), "b1");
    assert_eq!(json(&e, "epg_topic_now", r#"["news",null,0,0,10]"#)["index_ready"], true);
    assert_eq!(json(&e, "epg_add_wishlist", r#"["final"]"#), serde_json::json!(["final"]));
    assert_eq!(json(&e, "epg_wishlist_matches", "[0]"), serde_json::json!([]));

    let source = added[0]["id"].as_str().unwrap();
    assert_eq!(json(&e, "epg_set_source_enabled", &serde_json::json!([source, false]).to_string())[0]["enabled"], false);
    assert_eq!(json(&e, "snapshot_json", "[]")["counts"]["epg_matched"], 0);
    assert_eq!(json(&e, "epg_remove_source", &serde_json::json!([source]).to_string()), serde_json::json!([]));
}

#[test]
fn arquivo_invalido_nao_deixa_lista_fantasma_nem_estraga_a_boa() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let lists = || std::fs::read_dir(dir.path().join("lists")).map(|d| d.map(|f| f.unwrap().file_name()).collect::<Vec<_>>()).unwrap_or_default();

    assert!(e.add_source_m3u_bytes("Ruim".into(), b"#EXTM3U\n".to_vec()).is_err());
    assert_eq!(json(&e, "snapshot_json", "[]")["sources"], serde_json::json!([]));
    assert!(lists().is_empty(), "{:?}", lists());

    let send = |content: &str| {
        let add = serde_json::json!({"type": "add_source", "content": content,
            "source": {"id": "boa", "name": "Boa", "kind": "m3u_file", "url": ""}});
        call(&e, "dispatch", &serde_json::json!([add.to_string()]).to_string())
    };
    let first = send(LIST);
    assert!(first.starts_with('s'), "{first}");
    let file = dir.path().join("lists").join("boa.m3u");
    assert!(send("#EXTM3U\n").starts_with('e'));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), LIST, "the good copy is kept");
    assert_eq!(lists().len(), 1);
    assert_eq!(json(&e, "snapshot_json", "[]")["sources"].as_array().unwrap().len(), 1);
}

#[test]
fn erro_ao_mexer_num_guia_aparece_na_pagina() {
    let (_dir, e, _source) = engine_with_list();
    for (method, args) in [("epg_move_source", r#"["epg:nao-existe",1]"#), ("epg_set_source_enabled", r#"["epg:nao-existe",false]"#)] {
        let reply = e.web_call(method.into(), args.into());
        assert!(reply.starts_with('x'), "{method}: {reply}");
    }
}

#[test]
fn pastas_de_favoritos_funcionam_pela_ponte() {
    let (_dir, e, _source) = engine_with_list();
    let id = json(&e, "items_page", r#"["live","",0,10]"#)["items"][0]["id"].as_str().unwrap().to_string();
    let ids = serde_json::json!([id]).to_string();
    call(&e, "set_favorites_batch", &serde_json::json!([ids, true]).to_string());

    assert_eq!(call(&e, "favorite_folder_create", r#"["f1","Jogos"]"#), "u");
    assert_eq!(call(&e, "favorite_folder_create", r#"["f2","Filmes"]"#), "u");
    assert_eq!(call(&e, "favorite_folder_transfer", &serde_json::json!(["", "f1", ids, false]).to_string()), "u");
    assert_eq!(json(&e, "favorite_folders", "[]")[0], serde_json::json!({"id": "f1", "name": "Jogos", "count": 1}));
    assert_eq!(json(&e, "favorite_folder_items", r#"["f1"]"#)[0]["id"], id.as_str());

    assert_eq!(call(&e, "favorite_folder_transfer", &serde_json::json!(["f1", "f2", ids, true]).to_string()), "u");
    assert_eq!(json(&e, "favorite_folder_items", r#"["f1"]"#), serde_json::json!([]));
    assert_eq!(call(&e, "favorite_folder_remove", &serde_json::json!(["f2", ids]).to_string()), "u");
    assert_eq!(json(&e, "favorite_folder_items", r#"["f2"]"#), serde_json::json!([]));

    assert_eq!(call(&e, "favorite_folder_rename", r#"["f1","Esportes"]"#), "u");
    assert_eq!(call(&e, "favorite_folder_delete", r#"["f2"]"#), "u");
    assert_eq!(json(&e, "favorite_folders", "[]"), serde_json::json!([{"id": "f1", "name": "Esportes", "count": 0}]));
    // falha lança na página em vez de parecer que deu certo
    assert!(call(&e, "favorite_folder_delete", r#"["nada"]"#).starts_with('x'));
    assert!(call(&e, "catchup_url", r#"["nada",0,1,2]"#).starts_with('x'));
}

#[test]
fn sugestoes_diagnostico_e_desfazer_respondem_pela_ponte() {
    let (_dir, e, _source) = engine_with_list();
    assert_eq!(call(&e, "recommendations_begin", r#"[0,"[]"]"#), "b1");
    assert_eq!(call(&e, "recommendations_total", "[]"), "n0");
    assert!(json(&e, "recommendations_finish", "[]").is_array());

    let clean = call(&e, "sanitize_source_error", r#"["falha em http://h.invalid/get.php?username=ana&password=segredo"]"#);
    assert!(clean.starts_with('s') && !clean.contains("segredo"), "{clean}");
    assert!(call(&e, "source_health", r#"[false,null,false,24,100]"#).starts_with('s'));

    assert_eq!(call(&e, "take_last_channel", r#"["nada"]"#), "s");
    assert_eq!(call(&e, "restore_last_channel", r#"["lixo"]"#), "u");
    assert_eq!(call(&e, "clear_epg", "[]"), "u");
}

#[test]
fn recommendation_revision_muda_com_bloqueio_voto_fonte_e_perfil() {
    let (_dir, e, source) = engine_with_list();
    let rev = || {
        let r = call(&e, "recommendation_revision", "[]");
        assert!(r.starts_with('s') && r.len() > 1, "esperava texto em recommendation_revision: {r}");
        r
    };
    let r0 = rev();
    let movie_id = json(&e, "items_page", r#"["vod","",0,5]"#)["items"][0]["id"].as_str().unwrap().to_string();

    // bloqueio por categoria + PIN
    let cats = json(&e, "categories", r#"["vod"]"#);
    let cat_id = cats[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_pin", r#"["1234"]"#), "u");
    assert_eq!(call(&e, "set_category_locked", &serde_json::json!([cat_id, true]).to_string()), "u");
    let r_locked = rev();
    assert_ne!(r_locked, r0);
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let r_unlocked = rev();
    assert_ne!(r_unlocked, r_locked);
    assert_eq!(call(&e, "lock", "[]"), "u");
    let r_relocked = rev();
    assert_ne!(r_relocked, r_unlocked);

    // voto ("não me interessa") e desfaz
    assert_eq!(call(&e, "unlock", r#"["1234"]"#), "b1");
    let r_reopen = rev();
    assert_eq!(call(&e, "toggle_vote", &serde_json::json!([movie_id, -1]).to_string()), "n-1");
    let r_voted = rev();
    assert_ne!(r_voted, r_reopen);
    assert_eq!(call(&e, "toggle_vote", &serde_json::json!([movie_id, -1]).to_string()), "n0");
    let r_unvoted = rev();
    assert_ne!(r_unvoted, r_voted);

    // fonte desabilitada / reabilitada
    assert_eq!(call(&e, "set_source_enabled", &serde_json::json!([source, false]).to_string()), "u");
    let r_disabled = rev();
    assert_ne!(r_disabled, r_unvoted);
    assert_eq!(call(&e, "set_source_enabled", &serde_json::json!([source, true]).to_string()), "u");
    let r_enabled = rev();
    assert_ne!(r_enabled, r_disabled);

    // troca de perfil (adulto -> segundo perfil / infantil)
    let profs = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().len();
    assert_eq!(call(&e, "add_profile", r#"["1234","Infantil"]"#), "u");
    let list = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().clone();
    assert_eq!(list.len(), profs + 1);
    let child_id = list.iter().find(|p| p["name"] == "Infantil").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "configure_child", &serde_json::json!([child_id, true, "1234"]).to_string()), "u");
    assert_eq!(call(&e, "select_profile", &serde_json::json!([child_id]).to_string()), "u");
    let r_profile = rev();
    assert_ne!(r_profile, r_enabled);
}

#[test]
fn novos_metodos_da_ponte_respeitam_perfil_infantil_e_pin_pendente() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Vault::default());
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), vault.clone(), "teste".into()).unwrap();
    let source = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    e.set_active_source(source.clone());

    let url = guide_server();
    let _added = json(&e, "epg_add_source", &serde_json::json!(["Guia", url]).to_string());
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while json(&e, "epg_sources_json", "[]")[0]["channel_count"] == 0 {
        assert!(std::time::Instant::now() < limit);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let live_id = json(&e, "items_page", r#"["live","",0,5]"#)["items"][0]["id"].as_str().unwrap().to_string();
    let vod_id = json(&e, "items_page", r#"["vod","",0,5]"#)["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "set_pin", r#"["1234",""]"#), "u");
    assert_eq!(call(&e, "set_favorites_batch", &serde_json::json!([serde_json::json!([&live_id, &vod_id]).to_string(), true]).to_string()), "u");
    assert_eq!(call(&e, "favorite_folder_create", r#"["fa","Adulto"]"#), "u");
    assert_eq!(call(&e, "favorite_folder_transfer", &serde_json::json!(["", "fa", serde_json::json!([&vod_id]).to_string(), false]).to_string()), "u");
    // histórico de sugestões no adulto (voto positivo no filme restrito)
    assert_eq!(call(&e, "toggle_vote", &serde_json::json!([&vod_id, 1]).to_string()), "n1");

    // 1) Perfil infantil: vê só categorias liberadas ("Notícias"), nunca o filme adulto nem as pastas do adulto
    let live_cats = json(&e, "categories", r#"["live"]"#);
    let news_cat = live_cats.as_array().unwrap().iter().find(|c| c["name"] == "Notícias").unwrap()["id"].as_str().unwrap().to_string();
    let raw_news = news_cat.rsplit(':').next().unwrap().to_string();
    assert_eq!(call(&e, "add_profile", r#"["1234","Kids"]"#), "u");
    let kid_id = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter()
        .find(|p| p["name"] == "Kids").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "configure_child", &serde_json::json!([kid_id, true, "1234"]).to_string()), "u");
    assert_eq!(call(&e, "set_child_grant", &serde_json::json!([kid_id, source, "live", raw_news, true, "1234"]).to_string()), "u");
    assert_eq!(call(&e, "select_profile", &serde_json::json!([kid_id]).to_string()), "u");

    assert_eq!(json(&e, "favorite_folders", "[]"), serde_json::json!([]));
    assert_eq!(call(&e, "favorite_folder_create", r#"["fk","Desenhos"]"#), "u");
    assert!(call(&e, "favorite_folder_transfer", &serde_json::json!(["", "fk", serde_json::json!([&vod_id]).to_string(), false]).to_string()).starts_with('x'));
    assert_eq!(call(&e, "set_favorites_batch", &serde_json::json!([serde_json::json!([&live_id]).to_string(), true]).to_string()), "u");
    assert_eq!(call(&e, "favorite_folder_transfer", &serde_json::json!(["", "fk", serde_json::json!([&live_id]).to_string(), false]).to_string()), "u");
    assert_eq!(json(&e, "favorite_folder_items", r#"["fk"]"#).as_array().unwrap().len(), 1);
    assert!(call(&e, "catchup_url", &serde_json::json!([&vod_id, 0, 60]).to_string()).starts_with('x'));
    // perfil infantil não limpa o cache de guia compartilhado
    assert_eq!(call(&e, "clear_epg", "[]"), "u");
    assert_eq!(json(&e, "snapshot_json", "[]")["counts"]["epg_matched"], 1);
    // sugestões nunca devolvem o título restrito para o perfil infantil
    assert_eq!(call(&e, "recommendations_begin", r#"[0,"[]"]"#), "b1");
    let kid_recs = json(&e, "recommendations_finish", "[]");
    assert!(!kid_recs.as_array().unwrap().iter().any(|x| x["id"] == vod_id.as_str()), "{kid_recs}");
    assert_eq!(call(&e, "take_last_channel", &serde_json::json!([&live_id]).to_string()), "s");

    // volta ao adulto com PIN e ativa ask_pin_on_open
    let adult_id = json(&e, "profiles", "[]")["profiles"].as_array().unwrap().iter()
        .find(|p| p["name"] != "Kids").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(call(&e, "select_profile_with_pin", &serde_json::json!([adult_id, "1234"]).to_string()), "u");
    assert_eq!(call(&e, "set_profile_pin", &serde_json::json!([adult_id, "1234", "4321", true]).to_string()), "u");
    drop(e);

    // 2) PIN pendente (ask_pin_on_open na reabertura)
    let e2 = Engine::new(dir.path().to_string_lossy().into_owned(), vault, "teste".into()).unwrap();
    assert_eq!(json(&e2, "profiles", "[]")["auth_pending"], true);
    assert_eq!(json(&e2, "favorite_folders", "[]"), serde_json::json!([]));
    assert!(call(&e2, "favorite_folder_items", r#"["fa"]"#).starts_with('x'));
    assert!(call(&e2, "favorite_folder_create", r#"["novo","Bloqueada"]"#).starts_with('x'));
    assert!(call(&e2, "favorite_folder_rename", r#"["fa","Alterada"]"#).starts_with('x'));
    assert!(call(&e2, "favorite_folder_delete", r#"["fa"]"#).starts_with('x'));
    assert!(call(&e2, "favorite_folder_transfer", &serde_json::json!(["", "fa", serde_json::json!([&live_id]).to_string(), false]).to_string()).starts_with('x'));
    assert!(call(&e2, "favorite_folder_remove", &serde_json::json!(["fa", serde_json::json!([&vod_id]).to_string()]).to_string()).starts_with('x'));
    assert!(call(&e2, "catchup_url", &serde_json::json!([&live_id, 0, 60]).to_string()).starts_with('x'));
    assert_eq!(call(&e2, "clear_epg", "[]"), "u");
    assert_eq!(call(&e2, "recommendations_begin", r#"[0,"[]"]"#), "b0");
    assert_eq!(json(&e2, "recommendations_finish", "[]"), serde_json::json!([]));
    assert_eq!(call(&e2, "take_last_channel", &serde_json::json!([&live_id]).to_string()), "s");

    // Desbloqueia e confirma que a pasta e o guia originais continuam intactos
    assert_eq!(call(&e2, "select_profile_with_pin", &serde_json::json!([adult_id, "4321"]).to_string()), "u");
    assert_eq!(json(&e2, "profiles", "[]")["auth_pending"], false);
    assert_eq!(json(&e2, "favorite_folders", "[]"), serde_json::json!([{"id": "fa", "name": "Adulto", "count": 1}]));
}

#[test]
fn source_catalog_count_distingue_ausente_de_conteudo_oculto_ou_bloqueado() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let loaded = e.add_source_m3u_bytes("Lista".into(), LIST.as_bytes().to_vec()).unwrap();
    let _ = call(&e, "dispatch", &serde_json::json!([
        serde_json::json!({
            "type": "sources_loaded",
            "sources": [{
                "id": "vazia", "name": "Vazia", "kind": "m3u_url",
                "url": "http://127.0.0.1:9/vazia.m3u", "username": null, "secret_ref": null, "user_agent": null, "refresh_hours": 0
            }]
        }).to_string()
    ]).to_string());
    e.set_active_source(loaded.clone());
    assert!(e.wait_idle(20_000));

    // Oculta todas as categorias da lista carregada: `source_counts` visível zera, mas o catálogo ainda tem conteúdo
    for kind in ["live", "vod", "series"] {
        let cats = json(&e, "categories", &serde_json::json!([kind]).to_string());
        let raw_ids: Vec<String> = cats
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().rsplit(':').next().unwrap().to_string())
            .collect();
        if !raw_ids.is_empty() {
            let batch = serde_json::to_string(&raw_ids).unwrap();
            assert_eq!(call(&e, "organize_categories_batch", &serde_json::json!([loaded, kind, batch, "hide"]).to_string()), "u");
        }
    }
    assert_eq!(json(&e, "source_counts", &serde_json::json!([loaded]).to_string()), serde_json::json!({"live": 0, "vod": 0, "series": 0}));
    let hidden_total = call(&e, "source_catalog_count", &serde_json::json!([loaded]).to_string());
    assert!(hidden_total.starts_with('n'), "esperava número de catálogo guardado, veio {hidden_total}");
    assert!(hidden_total[1..].parse::<f64>().unwrap() > 0.0);

    let absent_total = call(&e, "source_catalog_count", r#"["vazia"]"#);
    assert_eq!(absent_total, "n0");
}
