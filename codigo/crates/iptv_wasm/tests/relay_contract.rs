// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Contrato entre geradores reais de caminhos e a lista fechada do relay.
use iptv_core::metadata::{tmdb_details_path, tmdb_search_path, tmdb_season_path, MetadataKind};
use iptv_ratings::{tmdb, Kind};
use std::process::Command;

#[test]
fn caminhos_gerados_pelos_clientes_sao_aceitos_pelo_relay() {
    let relay = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/relay/src/tmdb.js");
    let script = r#"const {pathToFileURL} = require('node:url'); import(pathToFileURL(process.argv[1])).then(({canonical}) => { for (const p of process.argv.slice(2)) if (!canonical(new URL('https://relay.invalid/tmdb' + p))) { console.error(p); process.exitCode = 1; } }).catch(() => process.exit(1));"#;
    let mut cmd = Command::new("node");
    cmd.arg("-e").arg(script).arg(relay);
    for lang in ["pt", "en", "es"] {
        cmd.arg(tmdb_details_path(MetadataKind::Vod, 42, lang));
        cmd.arg(tmdb_search_path(MetadataKind::Series, "Chão", Some(2020), lang));
        cmd.arg(tmdb_season_path(42, 1, lang));
    }
    cmd.arg(tmdb::search_path(Kind::Movie, "Chão", Some(2020), Some("pt-BR")));
    cmd.arg(tmdb::search_path(Kind::Series, "Chão", None, None));
    cmd.arg(tmdb::details_path(Kind::Movie, 42, false));
    cmd.arg(tmdb::details_path(Kind::Series, 42, true));
    assert!(cmd.status().expect("Node necessário ao teste de contrato").success());
}
