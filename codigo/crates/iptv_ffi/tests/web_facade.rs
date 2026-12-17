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
    assert_eq!(call(&e, "categories", "isto não é json"), "u");
    // a navegação passa pelo reduzidor
    assert_eq!(json(&e, "dispatch", r#"["{\"type\":\"navigate\",\"screen\":\"movies\"}"]"#), Value::Array(vec![]));
    assert_eq!(json(&e, "snapshot_json", "[]")["screen"], "movies");
}
