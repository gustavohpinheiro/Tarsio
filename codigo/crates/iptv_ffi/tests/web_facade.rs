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
