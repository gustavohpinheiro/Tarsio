// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Séries em M3U, colisão de numeração e busca (defeitos 1-3 do teste manual com playlist real).

use iptv_wasm::engine::Engine;
use serde_json::Value;

fn page(e: &Engine, kind: &str, cat: &str, off: usize, lim: usize) -> Value {
    e.items_page(kind, cat, off, lim).unwrap()
}

fn m3u_tres_tipos() -> String {
    let mut s = String::from("#EXTM3U\n");
    s.push_str("#EXTINF:-1 tvg-id=\"c1\" group-title=\"Abertos\",Canal Um\nhttp://h/u/p/100.ts\n");
    s.push_str("#EXTINF:-1 tvg-logo=\"http://i/m.jpg\" group-title=\"Filmes | Ação\",Filme Um (2020)\nhttp://h/movie/u/p/1.mp4\n");
    s.push_str(
        "#EXTINF:-1 group-title=\"Filmes | Ação\",Filme Dois S01E01\nhttp://h/movie/u/p/2.mp4\n",
    );
    for (ep, t) in [(2, "Segundo"), (1, "Piloto")] {
        s.push_str(&format!(
            "#EXTINF:-1 tvg-logo=\"http://i/cover{ep}.jpg\" group-title=\"Séries | Drama\",Casa Grande S01E0{ep} - {t}\nhttp://h/series/u/p/{ep}.mkv\n"
        ));
    }
    s.push_str("#EXTINF:-1 group-title=\"Séries | Drama\",Casa Grande S02E01 - Volta\nhttp://h/series/u/p/21.mkv\n");
    s.push_str("#EXTINF:-1 group-title=\"Séries | Comédia\",Outra Série T01 E03\nhttp://h/series/u/p/31.mkv\n");
    // sem /series/ na URL, mas com marcador e extensão de vídeo
    s.push_str("#EXTINF:-1 group-title=\"Séries | Comédia\",Outra Série 1x04 - Final\nhttp://h/files/32.mp4\n");
    s
}

#[test]
fn m3u_agrupa_episodios_em_series_temporadas() {
    let mut e = Engine::new();
    let r = e.load_m3u("s1", m3u_tres_tipos().as_bytes(), None).unwrap();
    assert_eq!(r["live"], 1);
    assert_eq!(r["vod"], 2, "só /movie/ vira filme");
    assert_eq!(r["series"], 2);
    assert_eq!(r["episodes"], 5);
    let c = e.counts();
    assert_eq!(c["live"], 1);
    assert_eq!(c["vod"], 2);
    assert_eq!(c["series"], 2);

    let lista = page(&e, "series", "", 0, 10);
    assert_eq!(lista["total"], 2);
    let casa = lista["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Casa Grande")
        .unwrap()
        .clone();
    // capa herdada do primeiro episódio visto (S01E02 vem primeiro no arquivo)
    assert_eq!(casa["cover"], "http://i/cover2.jpg");
    let cat = casa["cat"].as_str().unwrap();
    assert_eq!(e.categories("series").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(page(&e, "series", cat, 0, 10)["total"], 1);

    let info = e.series_info(casa["id"].as_str().unwrap()).unwrap();
    assert_eq!(info["loaded"], true);
    let seasons = info["seasons"].as_array().unwrap();
    assert_eq!(seasons.len(), 2);
    assert_eq!(seasons[0]["season"], 1);
    let eps = seasons[0]["episodes"].as_array().unwrap();
    assert_eq!(eps[0]["number"], 1);
    assert_eq!(eps[0]["name"], "Piloto");
    assert_eq!(eps[1]["name"], "Segundo");
    assert_eq!(seasons[1]["episodes"][0]["name"], "Volta");

    // episódio reproduzível e resolvível pelo id
    let ep_id = eps[0]["id"].as_str().unwrap().to_string();
    assert_eq!(e.item(&ep_id).unwrap()["kind"], "episode");
    assert_eq!(
        e.playback_request(&ep_id).unwrap()["url"],
        "http://h/series/u/p/1.mkv"
    );

    // a série "Outra Série" juntou o episódio sem /series/ na URL
    let outra = lista["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Outra Série")
        .unwrap();
    let oi = e.series_info(outra["id"].as_str().unwrap()).unwrap();
    assert_eq!(oi["seasons"][0]["episodes"].as_array().unwrap().len(), 2);

    // busca encontra a série, não os episódios
    let hits = e.search("casa grande", 10);
    assert!(hits
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["kind"] == "series"));
    assert!(hits
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["kind"] != "episode"));

    // remover a fonte leva episódios junto
    e.remove_source_items("s1");
    assert!(e.item(&ep_id).is_none());
}

#[test]
fn m3u_series_em_blocos_equivale_a_inteiro() {
    let txt = m3u_tres_tipos();
    let (mut a, mut b) = (Engine::new(), Engine::new());
    a.load_m3u("s1", txt.as_bytes(), None).unwrap();
    b.load_m3u_chunked("s1", txt.as_bytes(), None, 120).unwrap();
    assert_eq!(page(&a, "series", "", 0, 10), page(&b, "series", "", 0, 10));
}

#[test]
fn numero_explicito_vence_automatico_entre_fontes() {
    let mut e = Engine::new();
    // fonte A: 1000 canais sem tvg-chno -> recebem 1..=1000
    let mut a = String::from("#EXTM3U\n");
    for i in 0..1000 {
        a.push_str(&format!("#EXTINF:-1,Auto {i}\nhttp://a/live/{i}.ts\n"));
    }
    e.load_m3u("A", a.as_bytes(), None).unwrap();
    assert_eq!(e.channel_by_number(900).unwrap()["name"], "Auto 899");
    // fonte B: explícito 900 e 5
    let b = "#EXTM3U\n#EXTINF:-1 tvg-chno=\"900\",Explicito 900\nhttp://b/live/900.ts\n#EXTINF:-1 tvg-chno=\"5\",Explicito 5\nhttp://b/live/5.ts\n";
    e.load_m3u("B", b.as_bytes(), None).unwrap();
    assert_eq!(e.channel_by_number(900).unwrap()["name"], "Explicito 900");
    assert_eq!(e.channel_by_number(5).unwrap()["name"], "Explicito 5");
    // todos os 1002 canais alcançáveis por número único
    let mut vistos = std::collections::HashSet::new();
    for n in 1..=1100u32 {
        if let Some(c) = e.channel_by_number(n) {
            assert_eq!(c["n"], n);
            vistos.insert(c["id"].as_str().unwrap().to_string());
        }
    }
    assert_eq!(vistos.len(), 1002);
    // estabilidade: automáticos sem colisão não mudam
    assert_eq!(e.channel_by_number(10).unwrap()["name"], "Auto 9");
    // recarregar a fonte B não bagunça nada
    e.load_m3u("B", b.as_bytes(), None).unwrap();
    assert_eq!(e.channel_by_number(900).unwrap()["name"], "Explicito 900");
    assert_eq!(e.channel_by_number(10).unwrap()["name"], "Auto 9");
}

#[test]
fn explicito_na_mesma_fonte_tambem_vence() {
    let mut e = Engine::new();
    let a = "#EXTM3U\n#EXTINF:-1,Sem\nhttp://a/live/1.ts\n#EXTINF:-1 tvg-chno=\"1\",Com\nhttp://a/live/2.ts\n";
    e.load_m3u("A", a.as_bytes(), None).unwrap();
    assert_eq!(e.channel_by_number(1).unwrap()["name"], "Com");
    assert_eq!(e.channel_by_number(2).unwrap()["name"], "Sem");
}

#[test]
fn busca_ranqueia_e_e_rapida_o_bastante() {
    let mut m = String::from("#EXTM3U\n");
    for i in 0..30_000 {
        m.push_str(&format!(
            "#EXTINF:-1 group-title=\"G{}\",Canal {i}\nhttp://h/live/{i}.ts\n",
            i % 50
        ));
    }
    let mut e = Engine::new();
    e.load_m3u("s", m.as_bytes(), None).unwrap();
    let t = std::time::Instant::now();
    let r = e.search("canal 29999", 80);
    let dt = t.elapsed();
    assert_eq!(r[0]["name"], "Canal 29999");
    assert!(
        dt < std::time::Duration::from_millis(500),
        "busca levou {dt:?}"
    );
}
