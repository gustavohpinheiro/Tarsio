// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Paridade da classificação M3U: o motor wasm (web/Tizen) e o catálogo nativo (SQLite do
//! Android) usam o mesmo classificador de `iptv_core::episode`; este teste garante que uma
//! lista sintética vira os mesmos filmes, séries e episódios nos dois caminhos.

use std::collections::BTreeMap;

use iptv_core::m3u::parse_catalog;
use iptv_wasm::engine::Engine;

const LISTA: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Abertos\",Canal Cinco\nhttp://h.invalid/live/u/p/5.ts\n\
#EXTINF:-1 group-title=\"Abertos\",Canal S01E01 Falso\nhttp://h.invalid/live/u/p/6.ts\n\
#EXTINF:-1 group-title=\"Abertos\",Canal HLS 1x02\nhttp://h.invalid/u/p/7.m3u8\n\
#EXTINF:-1 tvg-logo=\"http://i.invalid/f1.jpg\" group-title=\"Ação\",Filme Um (2019)\nhttp://h.invalid/movie/u/p/10.mp4\n\
#EXTINF:-1 group-title=\"Ação\",Filme Dois\nhttp://h.invalid/movie/u/p/11.mkv\n\
#EXTINF:-1 group-title=\"Ação\",Filme Solto Sem Pasta\nhttp://h.invalid/u/p/12.mp4\n\
#EXTINF:-1 group-title=\"Séries\",La Casa de Papel S02E01 - Retorno\nhttp://h.invalid/series/u/p/20.mkv\n\
#EXTINF:-1 group-title=\"Séries\",La Casa de Papel S01E02 - O Plano\nhttp://h.invalid/series/u/p/21.mkv\n\
#EXTINF:-1 group-title=\"Séries\",la casa de papel S01E01\nhttp://h.invalid/series/u/p/22.mkv\n\
#EXTINF:-1 group-title=\"Séries\",Dark T01 E03\nhttp://h.invalid/series/u/p/23.mkv\n\
#EXTINF:-1 group-title=\"Séries\",The Office - 3x07 Casino Night\nhttp://h.invalid/series/u/p/24.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Documentário Sem Marcador\nhttp://h.invalid/series/u/p/25.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Documentário Sem Marcador\nhttp://h.invalid/series/u/p/26.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Outra Série S01E01\nhttp://h.invalid/u/p/27.avi\n";

/// (título da série, [(temporada, número, título do episódio)]), ordenado por série.
type Serie = BTreeMap<String, Vec<(u32, u32, String)>>;

fn nativo() -> (usize, usize, Serie, Vec<String>) {
    let c = parse_catalog(LISTA.as_bytes(), None, "s").catalog;
    let mut series = Serie::new();
    for s in &c.series {
        let mut eps: Vec<_> = c
            .episodes
            .iter()
            .filter(|e| e.series_id == s.id)
            .map(|e| (e.season, e.number, e.title.clone()))
            .collect();
        eps.sort();
        series.insert(s.title.clone(), eps);
    }
    let mut filmes: Vec<String> = c.vod.iter().map(|v| v.title.clone()).collect();
    filmes.sort();
    (c.channels.len(), c.episodes.len(), series, filmes)
}

fn wasm() -> (usize, usize, Serie, Vec<String>) {
    let mut e = Engine::new();
    let r = e.load_m3u("s", LISTA.as_bytes(), None).unwrap();
    let live = r["live"].as_u64().unwrap() as usize;
    let eps = r["episodes"].as_u64().unwrap() as usize;
    let mut series = Serie::new();
    let page = e.items_page("series", "", 0, 100).unwrap();
    for it in page["items"].as_array().unwrap() {
        let info = e.series_info(it["id"].as_str().unwrap()).unwrap();
        let mut lista = Vec::new();
        for t in info["seasons"].as_array().unwrap() {
            for ep in t["episodes"].as_array().unwrap() {
                lista.push((
                    ep["season"].as_u64().unwrap() as u32,
                    ep["number"].as_u64().unwrap() as u32,
                    ep["name"].as_str().unwrap().to_string(),
                ));
            }
        }
        lista.sort();
        series.insert(it["name"].as_str().unwrap().to_string(), lista);
    }
    let mut filmes: Vec<String> = e.items_page("vod", "", 0, 100).unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap().to_string())
        .collect();
    filmes.sort();
    (live, eps, series, filmes)
}

#[test]
fn wasm_e_nativo_classificam_igual() {
    let (n_live, n_eps, n_series, n_filmes) = nativo();
    let (w_live, w_eps, w_series, w_filmes) = wasm();
    assert_eq!(
        n_live, 3,
        "ao vivo: /live/ mesmo com SxxEyy, e .m3u8 sem pasta"
    );
    assert_eq!(n_filmes.len(), 3);
    assert_eq!(n_series.len(), 5);
    assert_eq!(n_eps, 8);
    assert_eq!((n_live, n_eps), (w_live, w_eps));
    assert_eq!(n_filmes, w_filmes);
    assert_eq!(
        n_series, w_series,
        "séries, temporadas, números e títulos iguais"
    );
    // numeração dos sem marcador: 1, 2 na ordem da lista
    let doc = &n_series["Documentário Sem Marcador"];
    assert_eq!(doc.iter().map(|e| e.1).collect::<Vec<_>>(), vec![1, 2]);
}
