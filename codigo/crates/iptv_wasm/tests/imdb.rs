// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Notas do IMDb na ponte: trabalho em pedaços (como a casca faz com `fetch`), notas nos
//! itens, ordem por nota e nota mínima.

use std::io::Write;

use iptv_wasm::engine::Engine;
use serde_json::Value;

const M3U: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"FILMES | DRAMA\",Filme Bom (2020)\nhttp://h/movie/u/p/1.mp4\n\
#EXTINF:-1 group-title=\"FILMES | DRAMA\",Filme Medio\nhttp://h/movie/u/p/2.mp4\n\
#EXTINF:-1 group-title=\"FILMES | DRAMA\",Sem Nota\nhttp://h/movie/u/p/3.mp4\n\
#EXTINF:-1 group-title=\"FILMES | ADULTOS\",Proibido\nhttp://h/movie/u/p/4.mp4\n\
#EXTINF:-1 group-title=\"SÉRIES | DRAMA\",Minha Série S01E01\nhttp://h/series/u/p/5.mkv\n\
#EXTINF:-1 group-title=\"SÉRIES | DRAMA\",Minha Série S01E02\nhttp://h/series/u/p/6.mkv\n";

const AKAS: &str =
    "titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n";
const BASICS: &str = "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n\
tt1\tmovie\tFilme Bom\tFilme Bom\t0\t2020\t\\N\t100\tDrama\n\
tt2\tmovie\tFilme Medio\tFilme Medio\t0\t1999\t\\N\t100\tDrama\n\
tt3\ttvSeries\tMinha Serie\tMinha Serie\t0\t2015\t\\N\t40\tDrama\n";
const RATINGS: &str =
    "tconst\taverageRating\tnumVotes\ntt1\t8.6\t151000\ntt2\t5.1\t3000\ntt3\t7.0\t900\n";

fn gz(t: &str) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(t.as_bytes()).unwrap();
    e.finish().unwrap()
}

fn engine_with_ratings() -> Engine {
    let mut e = Engine::new();
    e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    assert_eq!(e.imdb_queue_count(), 4, "3 filmes + 1 série; adultos fora");
    let mut job = e.imdb_job(2026);
    assert_eq!(job.needed_len(), 4);
    assert_eq!(job.matched_len(), 0);
    for (i, t) in [AKAS, BASICS, RATINGS].iter().enumerate() {
        job.begin(iptv_ratings::DataFile::from_index(i as u8).unwrap())
            .unwrap();
        // pedaços de 5 bytes: o decodificador não depende do tamanho do que chega
        for c in gz(t).chunks(5) {
            job.push(c).unwrap();
        }
        job.end().unwrap();
        if i == 0 {
            assert_eq!(job.matched_len(), 0);
        } else if i == 1 {
            assert_eq!(job.matched_len(), 3);
        }
    }
    let res = job.finish(1_000).unwrap();
    let json = serde_json::to_string(&res).unwrap();
    assert_eq!(e.imdb_merge(&json).unwrap(), 3);
    e
}

#[test]
fn notas_aparecem_nos_itens() {
    let e = engine_with_ratings();
    let p = e.items_page("vod", "", 0, 10).unwrap();
    let items = p["items"].as_array().unwrap();
    let bom = items
        .iter()
        .find(|i| i["name"] == "Filme Bom (2020)")
        .unwrap();
    assert_eq!(bom["imdb"]["r"], 8.6);
    assert_eq!(bom["imdb"]["v"], 151_000);
    assert!(items.iter().find(|i| i["name"] == "Sem Nota").unwrap()["imdb"].is_null());
    let s = e.items_page("series", "", 0, 10).unwrap();
    assert_eq!(s["items"][0]["imdb"]["r"], 7.0);
}

#[test]
fn ordena_por_nota_e_filtra_minimo() {
    let e = engine_with_ratings();
    let names = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    };
    let sorted = e.items_page_sorted("vod", "", 0, 10, "rating", 0).unwrap();
    assert_eq!(
        names(&sorted)[..3],
        ["Filme Bom (2020)", "Filme Medio", "Sem Nota"]
    );
    let min = e.items_page_sorted("vod", "", 0, 10, "rating", 60).unwrap();
    assert_eq!(min["total"], 1);
    assert_eq!(names(&min), ["Filme Bom (2020)"]);
    // paginação respeita a ordem
    let second = e.items_page_sorted("vod", "", 1, 1, "rating", 0).unwrap();
    assert_eq!(names(&second), ["Filme Medio"]);
    // sem ordem, nada muda
    let plain = e.items_page_sorted("vod", "", 0, 10, "", 0).unwrap();
    assert_eq!(names(&plain)[0], "Filme Bom (2020)");
}

#[test]
fn recarregar_o_catalogo_invalida_o_cache_de_ordem() {
    let mut e = engine_with_ratings();
    let _ = e.items_page_sorted("vod", "", 0, 10, "rating", 0).unwrap();
    e.remove_source_items("s1");
    e.load_m3u(
        "s1",
        "#EXTM3U\n#EXTINF:-1 group-title=\"FILMES | DRAMA\",Sem Nota\nhttp://h/movie/u/p/3.mp4\n#EXTINF:-1 group-title=\"FILMES | DRAMA\",Filme Medio\nhttp://h/movie/u/p/2.mp4\n"
            .as_bytes(),
        None,
    )
    .unwrap();
    let p = e.items_page_sorted("vod", "", 0, 10, "rating", 0).unwrap();
    assert_eq!(p["items"][0]["name"], "Filme Medio");
}

#[test]
fn gzip_cortado_falha() {
    let e = {
        let mut e = Engine::new();
        e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
        e
    };
    let mut job = e.imdb_job(2026);
    job.begin(iptv_ratings::DataFile::Akas).unwrap();
    let z = gz(AKAS);
    job.push(&z[..z.len() - 12]).unwrap();
    assert!(job.end().is_err());
}

const RATINGS_NOVO: &str = "tconst	averageRating	numVotes
tt1	8.7	160000
tt3	7.5	1200
tt99	1.0	1
";

#[test]
fn fila_cache_negativo_e_estado_persistido() {
    let mut e = engine_with_ratings();
    // "Sem Nota" foi processado (cache negativo): não volta à fila, mas continua "sem nota"
    assert_eq!(e.imdb_queue_count(), 0);
    let p = e.items_page("vod", "", 0, 10).unwrap();
    let sem = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Sem Nota")
        .unwrap();
    assert!(sem["imdb"].is_null() && sem["imdb_pending"].is_null());

    // chega um filme novo: fica na fila e o item mostra "sem nota ainda"
    e.load_m3u(
        "s2",
        "#EXTM3U
#EXTINF:-1 group-title=\"FILMES | DRAMA\",Filme Novo
http://h/movie/u/p/9.mp4
"
        .as_bytes(),
        None,
    )
    .unwrap();
    assert_eq!(e.imdb_queue_count(), 1);
    let p = e.items_page("vod", "", 0, 10).unwrap();
    let novo = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Filme Novo")
        .unwrap();
    assert_eq!(novo["imdb_pending"], true);
    // o trabalho da fila só leva a chave nova
    assert_eq!(e.imdb_job(2026).needed_len(), 1);

    // o estado persistido volta igual (notas + cache negativo) e a fila continua a mesma
    let json = e.imdb_state_json();
    let mut e2 = Engine::new();
    e2.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    assert_eq!(e2.imdb_queue_count(), 4);
    assert_eq!(e2.imdb_set_state(&json).unwrap(), 3);
    assert_eq!(e2.imdb_queue_count(), 0);

    // "Refazer casamento"
    e2.imdb_clear();
    assert_eq!(e2.imdb_rating_count(), 0);
    assert_eq!(e2.imdb_queue_count(), 4);
}

#[test]
fn atualizacao_diferencial_so_notas_e_votos() {
    let mut e = engine_with_ratings();
    let mut job = e.imdb_ratings_job();
    job.begin().unwrap();
    for c in gz(RATINGS_NOVO).chunks(7) {
        job.push(c).unwrap();
    }
    job.end().unwrap();
    let ups = job.finish().unwrap();
    assert_eq!(ups.len(), 2, "só ids conhecidos (tt99 não é)");
    let n = e
        .imdb_apply_updates(&serde_json::to_string(&ups).unwrap())
        .unwrap();
    assert_eq!(n, 2);
    let p = e.items_page("vod", "", 0, 10).unwrap();
    let bom = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Filme Bom (2020)")
        .unwrap();
    assert_eq!(bom["imdb"]["r"], 8.7);
    assert_eq!(bom["imdb"]["v"], 160_000);
    assert_eq!(bom["imdb"]["id"], "tt0000001");
    // a ordem por nota usa os valores novos
    let s = e
        .items_page_sorted("series", "", 0, 5, "rating", 0)
        .unwrap();
    assert_eq!(s["items"][0]["imdb"]["r"], 7.5);
    // o mesmo arquivo de novo não muda nada
    let again = e
        .imdb_apply_updates(&serde_json::to_string(&ups).unwrap())
        .unwrap();
    assert_eq!(again, 0);
}

#[test]
fn fila_incremental_preserva_filtro_e_detecta_alteracao() {
    let mut e = Engine::new();
    e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    e.imdb_queue_begin();
    while e.imdb_queue_step(1).unwrap() {}
    assert_eq!(e.imdb_queue_result().unwrap(), e.imdb_queue_count());
    e.imdb_queue_begin();
    e.imdb_clear();
    assert!(e.imdb_queue_step(1).is_err());
    let mut rated = engine_with_ratings();
    rated.imdb_queue_begin();
    while rated.imdb_queue_step(2).unwrap() {}
    assert_eq!(rated.imdb_queue_result().unwrap(), rated.imdb_queue_count());
}

#[test]
fn fila_tmdb_em_lotes_equivale_a_fila_integral() {
    let mut e = Engine::new();
    let playlist = "#EXTM3U\n#EXTINF:-1 tvg-logo=\"https://image.tmdb.org/t/p/w300/a.jpg\" group-title=\"Drama\",Alpha\nhttp://h/movie/u/p/1.mp4\n#EXTINF:-1 tvg-logo=\"https://image.tmdb.org/t/p/w300/a.jpg\" group-title=\"Drama\",Alpha\nhttp://h/movie/u/p/2.mp4\n#EXTINF:-1 tvg-logo=\"https://image.tmdb.org/t/p/w300/b.jpg\" group-title=\"ADULTOS\",Beta\nhttp://h/movie/u/p/3.mp4\n";
    e.load_m3u("s1", playlist.as_bytes(), None).unwrap();
    let expected: Value = serde_json::from_str(&e.tmdb_queue_json(true)).unwrap();
    e.tmdb_queue_begin(true);
    let mut items = Vec::new();
    loop {
        let part: Value = serde_json::from_str(&e.tmdb_queue_step(1).unwrap()).unwrap();
        items.extend(part["items"].as_array().unwrap().iter().cloned());
        if !part["more"].as_bool().unwrap() { break; }
    }
    assert_eq!(Value::Array(items), expected);
    e.tmdb_queue_begin(false);
    e.imdb_clear();
    assert!(e.tmdb_queue_step(1).is_err());
}

#[test]
fn prepara_casamento_incremental_equivale_ao_trabalho_integral() {
    let mut e = Engine::new();
    e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    let mut old = e.imdb_job(2026);
    e.imdb_queue_begin();
    while e.imdb_queue_step(1).unwrap() {}
    e.imdb_job_prepare_begin(2026).unwrap();
    while e.imdb_job_prepare_step(1).unwrap() {}
    let mut new = e.imdb_job_prepare_finish().unwrap();
    assert_eq!(old.needed_len(), new.needed_len());
    for (i, text) in [AKAS, BASICS, RATINGS].iter().enumerate() {
        let file = iptv_ratings::DataFile::from_index(i as u8).unwrap();
        old.begin(file).unwrap();
        new.begin(file).unwrap();
        old.push(&gz(text)).unwrap();
        new.push(&gz(text)).unwrap();
        old.end().unwrap();
        new.end().unwrap();
    }
    let old = serde_json::to_value(old.finish(1000).unwrap()).unwrap();
    let new = serde_json::to_value(new.finish(1000).unwrap()).unwrap();
    assert_eq!(old["records"].as_array().unwrap().len(), new["records"].as_array().unwrap().len());
    assert_eq!(old["processed"].as_array().unwrap().len(), new["processed"].as_array().unwrap().len());
}

#[test]
fn resolve_notas_em_lotes_equivale_ao_resultado_integral() {
    let mut e = Engine::new();
    e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    let mut old = e.imdb_job(2026);
    let mut new = e.imdb_job(2026);
    for (i, text) in [AKAS, BASICS, RATINGS].iter().enumerate() {
        let file = iptv_ratings::DataFile::from_index(i as u8).unwrap();
        old.begin(file).unwrap(); new.begin(file).unwrap();
        old.push(&gz(text)).unwrap(); new.push(&gz(text)).unwrap();
        old.end().unwrap(); new.end().unwrap();
    }
    let original = old.finish(1000).unwrap();
    let mut partial = iptv_ratings::RatingsFinishJob::new(new, 1000).unwrap();
    let mut records = Vec::new();
    let mut processed = Vec::new();
    loop {
        let (more, result) = partial.step(1);
        records.extend(result.records); processed.extend(result.processed);
        if !more { break; }
    }
    records.sort_by(|a, b| (&a.k, &a.key).cmp(&(&b.k, &b.key)));
    processed.sort();
    let mut old_records = original.records; old_records.sort_by(|a, b| (&a.k, &a.key).cmp(&(&b.k, &b.key)));
    let mut old_processed = original.processed; old_processed.sort();
    assert_eq!(records, old_records);
    assert_eq!(processed, old_processed);
}

#[test]
fn estado_de_notas_em_paginas_restaura_notas_e_cache_negativo() {
    let e = engine_with_ratings();
    let counts: Value = serde_json::from_str(&e.imdb_state_counts()).unwrap();
    let revision = counts["revision"].as_u64().unwrap();
    let mut target = Engine::new();
    target.imdb_import_begin(counts["seen"].as_u64().unwrap() as usize, counts["tmdb"].as_u64().unwrap() as usize);
    let mut offset = 0;
    loop {
        let page = e.imdb_state_page(offset, 1, revision).unwrap();
        let parsed: Value = serde_json::from_str(&page).unwrap();
        target.imdb_import_page(&page).unwrap();
        offset = parsed["next"].as_u64().unwrap() as usize;
        if !parsed["more"].as_bool().unwrap() { break; }
    }
    let expected: Value = serde_json::from_str(&e.imdb_state_json()).unwrap();
    let restored: Value = serde_json::from_str(&target.imdb_state_json()).unwrap();
    assert_eq!(restored, expected);
}

#[test]
fn limpeza_incremental_de_notas_permite_restaurar_sem_manter_estado_antigo() {
    let mut target = engine_with_ratings();
    let before: Value = serde_json::from_str(&target.imdb_state_counts()).unwrap();
    assert!(before["seen"].as_u64().unwrap() > 0);
    let mut steps = 0;
    while target.imdb_import_clear_step(1) { steps += 1; }
    assert!(steps > 0);
    let after: Value = serde_json::from_str(&target.imdb_state_counts()).unwrap();
    assert_eq!(after["seen"], 0);
    assert_eq!(after["tmdb"], 0);
    target.imdb_import_begin(0, 0);
    assert_eq!(target.imdb_rating_count(), 0);
}

#[test]
fn fila_negativa_respeita_data_do_conjunto_e_persiste() {
    let mut e = engine_with_ratings();
    let legacy: Value = serde_json::from_str(&e.imdb_state_json()).unwrap();
    let key = legacy["seen"][0][1].as_str().unwrap().to_string();
    e.imdb_queue_begin_unrated(1000);
    while e.imdb_queue_step(1).unwrap() {}
    assert_eq!(e.imdb_queue_result().unwrap(), 1);
    e.imdb_apply_records(&serde_json::json!({"records":[], "seen":[["m", key, 1000]]}).to_string()).unwrap();
    let saved = e.imdb_state_json();
    let mut restored = Engine::new();
    restored.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    restored.imdb_set_state(&saved).unwrap();
    restored.imdb_queue_begin_unrated(1000);
    while restored.imdb_queue_step(2).unwrap() {}
    assert_eq!(restored.imdb_queue_result().unwrap(), 0);
    restored.imdb_queue_begin_unrated(1001);
    while restored.imdb_queue_step(2).unwrap() {}
    assert_eq!(restored.imdb_queue_result().unwrap(), 1);
}
#[test]
fn casamento_atualiza_data_do_resultado_negativo() {
    let mut e = engine_with_ratings();
    e.imdb_queue_begin_unrated(1000);
    while e.imdb_queue_step(16).unwrap() {}
    assert_eq!(e.imdb_queue_result().unwrap(), 1);
    e.imdb_job_prepare_begin(2026).unwrap();
    while e.imdb_job_prepare_step(16).unwrap() {}
    let mut job = e.imdb_job_prepare_finish().unwrap();
    for (i, text) in [AKAS, BASICS, RATINGS].iter().enumerate() {
        job.begin(iptv_ratings::DataFile::from_index(i as u8).unwrap()).unwrap();
        job.push(&gz(text)).unwrap(); job.end().unwrap();
    }
    let result = job.finish(1000).unwrap();
    e.imdb_merge_at(&serde_json::to_string(&result).unwrap(), 1000).unwrap();
    e.imdb_queue_begin_unrated(1000);
    while e.imdb_queue_step(16).unwrap() {}
    assert_eq!(e.imdb_queue_result().unwrap(), 0);
    e.imdb_queue_begin_unrated(1001);
    while e.imdb_queue_step(16).unwrap() {}
    assert_eq!(e.imdb_queue_result().unwrap(), 1);
}