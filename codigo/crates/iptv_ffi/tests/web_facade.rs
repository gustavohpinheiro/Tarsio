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
    assert_eq!(call(&e, "source_enabled", &format!(r#"["{b}"]"#)), "b0");
    let only_a = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(only_a["total"], 3);
    assert_eq!(names(&only_a), ["Filme Bom (2020) HD", "So em A (2019)", "Filme Raro (2018)"]);
    assert_eq!(call(&e, "set_source_enabled", &format!(r#"["{b}",true]"#)), "u");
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
    assert_eq!(scans(&e), 0, "nada varrido antes da primeira grade");
    assert_eq!(json(&e, "items_page", r#"["vod","",0,10]"#)["total"], 4);
    assert_eq!(scans(&e), 2, "uma varredura por lista");
    // outras páginas, busca e versões reaproveitam
    json(&e, "items_page", r#"["vod","",1,2]"#);
    json(&e, "search", r#"["filme",20]"#);
    assert_eq!(scans(&e), 2);
    // atualizar só a lista B (arquivo novo + geração nova): só B é varrida de novo, e o resultado muda
    let file = dir.path().join("lists").join(format!("{b}.m3u"));
    std::fs::write(&file, list_of("b.invalid", &["Filme Bom (2020) DUB", "So em B (2021)", "Filme Raro (2018) LEG"])).unwrap();
    e.refresh_source(b.clone());
    assert!(e.wait_idle(20_000));
    let page = json(&e, "items_page", r#"["vod","",0,10]"#);
    assert_eq!(scans(&e), 3, "A reaproveitada pela geração; só B refeita");
    assert_eq!(page["total"], 4, "Filme Raro de B agora agrupa com o de A");
    let _ = a;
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