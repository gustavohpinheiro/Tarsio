// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `iptv imdb-ratings` com a confirmação pela capa (TMDb falso, bases sintéticas, sem rede real).

use std::io::Write;
use std::process::{Command, Output};

fn gz(text: &str) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

fn iptv(args: &[&str], envs: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iptv"))
        .args(args)
        .envs(envs.iter().copied())
        .output()
        .expect("falha ao executar o binário iptv")
}

const M3U: &str = "#EXTM3U\n\
#EXTINF:-1 tvg-logo=\"https://image.tmdb.org/t/p/w500/chao.jpg\" group-title=\"FILMES | DRAMA\",Chao\nhttp://x.invalid/movie/u/p/1.mp4\n\
#EXTINF:-1 tvg-logo=\"https://exemplo.invalid/x.jpg\" group-title=\"FILMES | DRAMA\",Outro\nhttp://x.invalid/movie/u/p/2.mp4\n";

#[test]
fn capa_sobrepoe_o_casamento_por_popularidade_e_usa_o_cache() {
    // TMDb falso
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let h = hits.clone();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let url = req.url().to_string();
            let body = if url.starts_with("/3/search/movie?query=Chao") {
                r#"{"results":[{"id":77,"poster_path":"/chao.jpg"}]}"#
            } else if url.starts_with("/3/movie/77?") {
                r#"{"id":77,"title":"Chão","release_date":"2019-08-01","imdb_id":"tt0000002"}"#
            } else {
                "{}"
            };
            let _ = req.respond(tiny_http::Response::from_string(body));
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::write(
        p.join("title.akas.tsv.gz"),
        gz("titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n"),
    )
    .unwrap();
    std::fs::write(
        p.join("title.basics.tsv.gz"),
        gz("tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n\
tt0000001\tmovie\tChao\tChao\t0\t1990\t\\N\t90\tDrama\n\
tt0000002\tmovie\tChao\tChao\t0\t2019\t\\N\t90\tDrama\n"),
    )
    .unwrap();
    std::fs::write(
        p.join("title.ratings.tsv.gz"),
        gz("tconst\taverageRating\tnumVotes\ntt0000001\t5.0\t2000000\ntt0000002\t7.1\t900\n"),
    )
    .unwrap();
    let m3u = p.join("lista.m3u");
    std::fs::write(&m3u, M3U).unwrap();
    let cache = p.join("tmdb_cache.json");
    let base = format!("http://127.0.0.1:{port}/3");
    let args = [
        "imdb-ratings",
        m3u.to_str().unwrap(),
        "--imdb-dir",
        p.to_str().unwrap(),
        "--tmdb-key-env",
        "TMDB_TESTE_KEY",
        "--tmdb-cache",
        cache.to_str().unwrap(),
        "--tmdb-base",
        &base,
    ];
    let o = iptv(&args, &[("TMDB_TESTE_KEY", "chave-de-teste")]);
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out.contains("filmes antes : 1/2"), "{out}");
    assert!(out.contains("dica=1"), "{out}");
    assert!(out.contains("1 casamentos por título trocados"), "{out}");
    assert!(out.contains("capa=1"), "{out}");
    assert!(out.contains("Chão"), "exemplo com o título do TMDb: {out}");
    assert!(!out.contains("chave-de-teste"), "a chave nunca é impressa");
    assert!(!std::fs::read_to_string(&cache)
        .unwrap()
        .contains("chave-de-teste"));
    let first = hits.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(first, 2, "uma busca e um detalhe");

    // segunda execução: tudo vem do cache
    let o = iptv(&args, &[("TMDB_TESTE_KEY", "chave-de-teste")]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("1 do cache"));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), first);
}

#[test]
fn chave_ausente_na_variavel_e_erro() {
    let o = iptv(
        &[
            "imdb-ratings",
            "x.m3u",
            "--imdb-dir",
            ".",
            "--tmdb-key-env",
            "VAR_QUE_NAO_EXISTE_9",
        ],
        &[],
    );
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("VAR_QUE_NAO_EXISTE_9"));
}
