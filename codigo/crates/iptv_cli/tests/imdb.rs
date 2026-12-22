// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `iptv imdb-ratings` com bases sintéticas `.gz` (sem rede).

use std::io::Write;
use std::process::{Command, Output};

fn gz(text: &str) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

fn iptv(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iptv"))
        .args(args)
        .output()
        .expect("falha ao executar o binário iptv")
}

const M3U: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"FILMES | DRAMA\",O Grande Farol (1972)\nhttp://x.invalid/movie/u/p/1.mp4\n\
#EXTINF:-1 group-title=\"FILMES | DRAMA\",Sem Nada\nhttp://x.invalid/movie/u/p/2.mp4\n\
#EXTINF:-1 group-title=\"FILMES | ADULTOS\",Proibido\nhttp://x.invalid/movie/u/p/3.mp4\n\
#EXTINF:-1 group-title=\"SÉRIES | DRAMA\",Desert Road S01E01\nhttp://x.invalid/series/u/p/4.mkv\n\
#EXTINF:-1 group-title=\"SÉRIES | DRAMA\",Desert Road S01E02\nhttp://x.invalid/series/u/p/5.mkv\n";

#[test]
fn cobertura_json_indice_e_casamento_local() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::write(
        p.join("title.akas.tsv.gz"),
        gz("titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\ntt0000001\t1\tO Grande Farol\tBR\tpt\t\\N\t\\N\t0\n"),
    )
    .unwrap();
    std::fs::write(
        p.join("title.basics.tsv.gz"),
        gz("tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\ntt0000001\tmovie\tThe Lighthouse Keeper\tThe Lighthouse Keeper\t0\t1972\t\\N\t175\tCrime,Drama\ntt0000007\ttvSeries\tDesert Road\tDesert Road\t0\t2008\t2013\t45\tCrime,Drama\n"),
    )
    .unwrap();
    std::fs::write(
        p.join("title.ratings.tsv.gz"),
        gz("tconst\taverageRating\tnumVotes\ntt0000001\t9.2\t2000000\ntt0000007\t9.5\t2100000\n"),
    )
    .unwrap();
    let m3u = p.join("lista.m3u");
    std::fs::write(&m3u, M3U).unwrap();
    let out = p.join("ratings.json");
    let idx = p.join("idx.tsv.gz");
    let o = iptv(&[
        "imdb-ratings",
        m3u.to_str().unwrap(),
        "--imdb-dir",
        p.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--build-index",
        idx.to_str().unwrap(),
    ]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(
        stdout.contains("filmes : 1/2 com nota (50.0 %)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("séries : 1/1 com nota (100.0 %)"),
        "{stdout}"
    );
    assert!(stdout.contains("cortesia do IMDb"), "{stdout}");
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(json["records"].as_array().unwrap().len(), 2);
    assert!(idx.exists());

    // casamento só com o índice local (sem as bases grandes)
    let o = iptv(&[
        "imdb-ratings",
        m3u.to_str().unwrap(),
        "--index",
        idx.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stdout).contains("séries : 1/1"));
}

#[test]
fn exige_origem_dos_dados() {
    let o = iptv(&["imdb-ratings", "qualquer.m3u"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--imdb-dir"));
}
