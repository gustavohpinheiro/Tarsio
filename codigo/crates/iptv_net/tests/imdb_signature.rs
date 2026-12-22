// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A assinatura da passagem completa vem da resposta utilizada, sem consulta HEAD posterior.
use std::io::Write;
use std::sync::atomic::AtomicBool;
use iptv_net::{HttpClient, NetConfig};
use iptv_net::imdb::{run_job, Origin};
use iptv_ratings::{Kind, NeededSet, RatingsJob};

fn gz(body: &str) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(body.as_bytes()).unwrap(); encoder.finish().unwrap()
}

#[test]
fn assinatura_das_notas_vem_da_resposta_usada_no_casamento() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
    let handle = std::thread::spawn(move || {
        for req in server.incoming_requests().take(3) {
            assert_eq!(req.method(), &tiny_http::Method::Get);
            let body = if req.url().contains("akas") {
                "titleId\tordering\ttitle\tregion\tlanguage\n"
            } else if req.url().contains("basics") {
                "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\n"
            } else { "tconst\taverageRating\tnumVotes\n" };
            let tag = if req.url().contains("ratings") { "\"arquivo-notas\"" } else { "\"outro\"" };
            let header = tiny_http::Header::from_bytes("ETag", tag).unwrap();
            let _ = req.respond(tiny_http::Response::from_data(gz(body)).with_header(header));
        }
    });
    let mut client = HttpClient::new(&[], NetConfig::default()); client.allow_host("127.0.0.1");
    let mut needed = NeededSet::new(); needed.add(Kind::Movie, "Exemplo", None, "Drama");
    let mut job = RatingsJob::new(needed, 2026);
    let meta = run_job(&mut job, Origin::Network(&client, &base), &AtomicBool::new(false), &mut |_| {}).unwrap().unwrap();
    assert_eq!(meta.etag.as_deref(), Some("\"arquivo-notas\""));
    handle.join().unwrap();
}
