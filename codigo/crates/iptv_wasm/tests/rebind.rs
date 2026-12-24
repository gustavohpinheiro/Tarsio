// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Ids de uma M3U trocados com o endereço: o que foi assistido e favoritado só segue quando não há dúvida.

use iptv_wasm::engine::Engine;
use serde_json::{json, Value};

/// `lines`: `(grupo, nome, caminho)`; o endereço de cada um leva a senha.
fn m3u(pass: &str, lines: &[(&str, &str, &str)]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for (group, name, path) in lines {
        out += &format!("#EXTINF:-1 group-title=\"{group}\",{name}\nhttp://exemplo.invalid/{path}?password={pass}\n");
    }
    out
}

const BASE: &[(&str, &str, &str)] = &[
    ("Filmes", "Filme Um", "movie/1.mp4"),
    ("Filmes", "Filme Dois", "movie/2.mp4"),
    ("Séries", "Série S01E01", "series/1.mp4"),
    ("Séries", "Série S01E02", "series/2.mp4"),
];

fn load(e: &mut Engine, pass: &str, lines: &[(&str, &str, &str)]) {
    e.load_m3u("l", m3u(pass, lines).as_bytes(), None).unwrap();
}

fn items(e: &Engine, kind: &str) -> Vec<(String, String)> {
    let page = e.items_page(kind, "", 0, 20).unwrap();
    page["items"].as_array().unwrap().iter().map(|i| (i["name"].as_str().unwrap().into(), i["id"].as_str().unwrap().into())).collect()
}

fn movie(e: &Engine, name: &str) -> String {
    items(e, "vod").into_iter().find(|(n, _)| n == name).unwrap().1
}

fn episodes(e: &Engine) -> Vec<String> {
    let series = items(e, "series")[0].1.clone();
    e.series_info(&series).unwrap()["seasons"][0]["episodes"].as_array().unwrap().iter().map(|ep| ep["id"].as_str().unwrap().into()).collect()
}

fn progressed(e: &Engine) -> Vec<String> {
    let user: Value = serde_json::from_str(&e.user_json()).unwrap();
    let mut ids: Vec<String> = user["progress"].as_object().unwrap().keys().cloned().collect();
    ids.sort();
    ids
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[test]
fn volta_ao_endereco_anterior_nao_produz_troca_consigo_mesmo() {
    let mut e = Engine::new();
    load(&mut e, "a", BASE);
    let old = movie(&e, "Filme Um");
    e.set_progress(&old, 100, 1000, 1);
    load(&mut e, "b", BASE);
    let new = movie(&e, "Filme Um");
    load(&mut e, "a", BASE);
    let map: Value = serde_json::from_str(&e.take_rebound_ids()).unwrap();
    assert!(map.as_object().unwrap().iter().all(|(old, new)| old.as_str() != new.as_str().unwrap()), "{map}");
    assert_eq!(map[&new], json!(old));
    assert_eq!(progressed(&e), vec![old]);
}

#[test]
fn homonimo_que_sai_da_lista_nao_passa_o_historico_ao_outro() {
    let twins: &[(&str, &str, &str)] = &[("Filmes", "Filme Dois", "movie/2.mp4"), ("Filmes", "Filme Dois", "movie/3.mp4")];
    // com a senha trocada e um só na lista nova, e também numa lista parcial (mesma senha, um a menos)
    for pass in ["b", "a"] {
        let mut e = Engine::new();
        load(&mut e, "a", twins);
        let first = items(&e, "vod")[0].1.clone();
        e.set_progress(&first, 100, 1000, 1);
        e.toggle_favorite(&first);
        load(&mut e, pass, &twins[1..]);
        assert_eq!(progressed(&e), vec![first.clone()], "senha {pass}");
        let user: Value = serde_json::from_str(&e.user_json()).unwrap();
        assert_eq!(user["favorites"], json!([first]), "senha {pass}");
        // e continua assim nas atualizações seguintes
        load(&mut e, pass, &twins[1..]);
        assert_eq!(progressed(&e), vec![first.clone()], "senha {pass}");
    }
}

#[test]
fn episodio_repetido_de_series_homonimas_nao_e_religado() {
    let mut twice = BASE.to_vec();
    twice.push(("Séries", "Série S01E02", "series/9.mp4"));
    let mut e = Engine::new();
    load(&mut e, "a", &twice);
    let old = episodes(&e);
    for id in &old {
        e.set_progress(id, 100, 1000, 1);
    }
    load(&mut e, "b", BASE);
    let new = episodes(&e);
    // o episódio 1 era único e segue; os dois "episódio 2" ficam guardados como estavam
    let mut expected = old.clone();
    expected[0] = new[0].clone();
    assert_eq!(progressed(&e), sorted(expected));
}

#[test]
fn favorito_que_a_conta_traz_com_o_id_antigo_e_traduzido() {
    let mut e = Engine::new();
    e.dispatch(&json!({"type": "add_source", "source": {"id": "l", "name": "Lista", "kind": "m3u_url", "url": "http://exemplo.invalid/get.php", "username": null, "secret_ref": null, "user_agent": null, "refresh_hours": 24}}).to_string()).unwrap();
    load(&mut e, "a", BASE);
    let old = movie(&e, "Filme Um");
    e.toggle_favorite(&old);
    e.favorite_folder_create("f", "Casa").unwrap();
    e.favorite_folder_transfer(None, "f", std::slice::from_ref(&old), false).unwrap();
    let created: Value = serde_json::from_str(&e.account_tv_create("Maria.Silva", "cafe nuvem estrela rio", "Sala", 1_780_000_000, "").unwrap()).unwrap();
    let (dek, device) = (created["dek_b64"].as_str().unwrap(), created["device_id"].as_str().unwrap());
    let sealed: Value = serde_json::from_str(&e.account_tv_seal_drawer(dek, device, "Sala", 1, 1_780_000_050, "{}", "{}", "").unwrap()).unwrap();
    load(&mut e, "b", BASE);
    let new = movie(&e, "Filme Um");
    e.account_tv_apply_drawer(dek, device, sealed["blob_b64"].as_str().unwrap(), "", "").unwrap();
    let user: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(user["favorites"], json!([new]));
    assert_eq!(e.favorite_folder_items("f").unwrap()[0]["id"], json!(new));
}

#[test]
fn episodio_so_fica_anotado_quando_os_enderecos_mudam_e_sai_com_a_lista() {
    let mut e = Engine::new();
    load(&mut e, "a", BASE);
    let old = episodes(&e);
    e.set_progress(&old[1], 100, 1000, 1);
    load(&mut e, "a", BASE);
    let waiting = |e: &Engine| serde_json::from_str::<Value>(&e.user_json()).unwrap().get("pending_episodes").cloned();
    assert_eq!(waiting(&e), None);
    // senha nova e o episódio 2 fora do ar: fica esperando voltar
    load(&mut e, "b", &BASE[..3]);
    assert_eq!(waiting(&e).unwrap()[0][0], json!(old[1]));
    e.remove_source_items("l");
    let user: Value = serde_json::from_str(&e.user_json()).unwrap();
    assert_eq!(user.get("pending_episodes"), None);
    assert_eq!(user.get("history_keys"), None);
}

fn pending(e: &Engine) -> Vec<String> {
    let user: Value = serde_json::from_str(&e.user_json()).unwrap();
    user.get("pending_episodes").map_or_else(Vec::new, |list| list.as_array().unwrap().iter().map(|p| p[0].as_str().unwrap().to_string()).collect())
}

#[test]
fn quem_ja_teve_um_igual_nao_volta_a_ser_unico_numa_lista_parcial() {
    let twins: &[(&str, &str, &str)] = &[("Filmes", "Filme Dois", "movie/2.mp4"), ("Filmes", "Filme Dois", "movie/3.mp4")];
    let mut e = Engine::new();
    load(&mut e, "a", twins);
    let first = items(&e, "vod")[0].1.clone();
    e.set_progress(&first, 100, 1000, 1);
    e.remember_identities();
    load(&mut e, "a", &twins[..1]);
    e.remember_identities();
    load(&mut e, "b", &twins[1..]);
    assert_eq!(progressed(&e), vec![first]);
}

#[test]
fn acima_do_teto_sai_o_episodio_anotado_ha_mais_tempo() {
    let series = |name: &str, from: u32, count: u32| -> String {
        let mut out = String::from("#EXTM3U\n");
        for number in from..from + count {
            out += &format!("#EXTINF:-1 group-title=\"Séries\",{name} S01E{number:03}\nhttp://exemplo.invalid/{name}/{number}.mp4\n");
        }
        out
    };
    let mut e = Engine::new();
    for source in ["l", "m"] {
        e.load_m3u(source, series(source, 1, 300).as_bytes(), None).unwrap();
    }
    for (_, id) in items(&e, "series") {
        for episode in e.series_info(&id).unwrap()["seasons"][0]["episodes"].as_array().unwrap() {
            e.set_progress(episode["id"].as_str().unwrap(), 100, 1000, 1);
        }
    }
    // nenhum dos episódios assistidos está mais lá
    for source in ["l", "m"] {
        e.load_m3u(source, series(source, 900, 1).as_bytes(), None).unwrap();
    }
    let waiting = pending(&e);
    assert_eq!(waiting.len(), 500);
    assert_eq!(waiting.iter().filter(|id| id.starts_with("ep:m:")).count(), 300);
}

#[test]
fn identidades_anotadas_tem_teto_e_o_favorito_fica() {
    let mut list = String::from("#EXTM3U\n");
    for number in 0..1100 {
        list += &format!("#EXTINF:-1 group-title=\"Filmes\",F{number}\nhttp://exemplo.invalid/{number}.mp4\n");
    }
    let mut e = Engine::new();
    e.load_m3u("l", list.as_bytes(), None).unwrap();
    let ids: Vec<String> = (0..3).flat_map(|page| e.items_page("vod", "", page * 500, 500).unwrap()["items"].as_array().unwrap().clone()).map(|i| i["id"].as_str().unwrap().into()).collect();
    // o que a casca guarda (assistidos, recentes) não tem o limite do progresso
    let tracked: Vec<Value> = ids.iter().map(|id| json!([id, "", 0, 0])).collect();
    e.set_tracked_ids(&Value::Array(tracked).to_string());
    e.set_progress(&ids[1099], 100, 1000, 9);
    e.toggle_favorite(&ids[0]);
    e.remember_identities();
    let user: Value = serde_json::from_str(&e.user_json()).unwrap();
    let kept = user["history_keys"].as_object().unwrap();
    assert_eq!(kept.len(), 1000);
    assert!(kept.contains_key(&ids[0]) && kept.contains_key(&ids[1099]));
}
