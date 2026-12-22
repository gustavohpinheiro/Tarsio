// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Mede o banco SQLite do catálogo: importa uma playlist M3U local para um arquivo de banco e
//! imprime tempos e tamanhos (arquivo, tabelas, bytes de texto por coluna).
//!
//! uso: `cargo run --release -p iptv_runtime --example db_size -- lista.m3u banco.db`
//! Só lê o arquivo informado (nenhum acesso à rede); o banco é recriado.

use std::time::Instant;

use iptv_core::model::{Source, SourceKind};
use iptv_runtime::sync;
use iptv_store::Store;

fn size(path: &str) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Pico do conjunto de trabalho do processo (Windows; em outros sistemas não mede).
fn peak_mb() -> Option<f64> {
    if !cfg!(windows) {
        return None;
    }
    let cmd = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &cmd])
        .output()
        .ok()?;
    let bytes: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(bytes / 1048576.0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // um só argumento: abre um banco existente (de uma versão anterior) e mede a migração
    if let [db] = args.as_slice() {
        let antes = size(db);
        let t = Instant::now();
        let store = Store::open(db).expect("abrir o banco");
        println!(
            "migração + reclassificação: {:?} | db {:.1} -> {:.1} MB, wal {:.1} MB",
            t.elapsed(),
            antes as f64 / 1048576.0,
            size(db) as f64 / 1048576.0,
            size(&format!("{db}-wal")) as f64 / 1048576.0
        );
        let src = store.sources().expect("fontes")[0].id.clone();
        bench(&store, &src);
        println!("{}", store.debug_sizes().unwrap_or_default());
        return;
    }
    let [m3u, db] = args.as_slice() else {
        eprintln!("uso: db_size <lista.m3u> <banco.db>");
        std::process::exit(2);
    };
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{db}{ext}"));
    }
    // DB_PAGE_SIZE=8192: cria o arquivo vazio com outro tamanho de página (só vale em banco novo)
    if let Some(ps) = std::env::var("DB_PAGE_SIZE")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    {
        let c = rusqlite::Connection::open(db).expect("criar");
        c.pragma_update(None, "page_size", ps).expect("page_size");
        c.execute_batch("CREATE TABLE _t(x); DROP TABLE _t;")
            .expect("gravar");
    }
    let bytes = std::fs::read(m3u).expect("ler a playlist");
    let source = Source {
        id: "src-medida".into(),
        name: "Medida".into(),
        kind: SourceKind::M3uFile,
        url: "arquivo.m3u".into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    };
    let t0 = Instant::now();
    // OLD_PATH=1 reproduz a conversão anterior (lista inteira + canais ao mesmo tempo)
    let fetched = if std::env::var("OLD_PATH").is_ok() {
        let pl = iptv_core::m3u::parse(&bytes, None);
        let catalog = iptv_store::Catalog::from_m3u_channels(pl.channels(&source.id));
        sync::Fetched {
            provider_epg_url: None,
            catalog,
            epg_urls: pl.epg_urls(),
            warnings: pl.warnings.len(),
            incomplete: pl
                .warnings
                .iter()
                .any(|w| matches!(w, iptv_core::m3u::Warning::OrphanExtinf(_))),
            xtream_connections: None,
        }
    } else {
        sync::from_m3u_bytes(&source, &bytes)
    };
    let t_parse = t0.elapsed();
    drop(bytes);
    let mut store = Store::open(db).expect("abrir o banco");
    store.add_source(&source).expect("fonte");
    let t1 = Instant::now();
    let st = store
        .refresh_source(&source.id, &fetched.catalog)
        .expect("importar");
    let t_import = t1.elapsed();
    drop(fetched);
    println!(
        "parse {:?} | importação {:?} | canais {} filmes {} séries {} episódios {}",
        t_parse, t_import, st.channels, st.vod, st.series, st.episodes
    );
    println!(
        "arquivo após importar: db {:.1} MB, wal {:.1} MB",
        size(db) as f64 / 1048576.0,
        size(&format!("{db}-wal")) as f64 / 1048576.0
    );
    let t2 = Instant::now();
    store.optimize_after_import().expect("otimizar");
    println!(
        "após otimizar ({:?}): db {:.1} MB, wal {:.1} MB",
        t2.elapsed(),
        size(db) as f64 / 1048576.0,
        size(&format!("{db}-wal")) as f64 / 1048576.0
    );
    bench(&store, &source.id);
    println!("{}", store.debug_sizes().unwrap_or_default());
    if let Some(mb) = peak_mb() {
        println!("pico de memória do processo: {mb:.0} MB");
    }
}

/// Mediana de 5 execuções, em milissegundos.
fn med<R>(mut f: impl FnMut() -> R) -> (f64, R) {
    let mut ts = Vec::new();
    let mut last = None;
    for _ in 0..5 {
        let t = Instant::now();
        last = Some(f());
        ts.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (ts[2], last.unwrap())
}

/// Latência de páginas (primeira, do meio e última) por cursor e por deslocamento, ordem por
/// nota e buscas, por tipo.
fn bench(store: &Store, src: &str) {
    use iptv_core::model::CategoryKind::{Live, Series, Vod};
    use iptv_store::{Cursor, PageOpts};
    let counts = (
        store.channel_count(src, None).unwrap_or(0),
        store.vod_count(src, None).unwrap_or(0),
        store.series_count(src, None).unwrap_or(0),
    );
    println!(
        "visíveis: ao vivo {} | filmes {} | séries {}",
        counts.0, counts.1, counts.2
    );
    let opts = PageOpts::default();
    for (name, kind, total) in [
        ("ao vivo", Live, counts.0),
        ("filmes", Vod, counts.1),
        ("séries", Series, counts.2),
    ] {
        if total == 0 {
            continue;
        }
        for (label, off) in [
            ("primeira", 0),
            ("meio", total / 2),
            ("última", total.saturating_sub(100)),
        ] {
            let cur = (off > 0).then(|| Cursor::Pos(off as i64 - 1).encode());
            let after = cur.as_deref();
            let (ms, n) = med(|| match kind {
                Live => store
                    .channels_page_after(src, None, after, 100)
                    .unwrap()
                    .items
                    .len(),
                Vod => store
                    .vod_page_after(src, None, after, 100, opts)
                    .unwrap()
                    .items
                    .len(),
                Series => store
                    .series_page_after(src, None, after, 100, opts)
                    .unwrap()
                    .items
                    .len(),
            });
            let (ms_off, _) = med(|| match kind {
                Live => store.channels_page(src, None, off, 100).unwrap().len(),
                Vod => store.vod_page(src, None, off, 100).unwrap().len(),
                Series => store.series_page(src, None, off, 100).unwrap().len(),
            });
            println!(
                "página {label:9} de {name:8}: cursor {ms:7.2} ms ({n} itens) | OFFSET {ms_off:7.2} ms"
            );
        }
        // primeira página da maior categoria (índice por categoria)
        let cats = store.categories(src, kind, false).unwrap();
        if let Some(c) = cats.get(cats.len() / 2) {
            let (ms, n) = med(|| match kind {
                Live => store
                    .channels_page_after(src, Some(&c.id), None, 100)
                    .unwrap()
                    .items
                    .len(),
                Vod => store
                    .vod_page_after(src, Some(&c.id), None, 100, opts)
                    .unwrap()
                    .items
                    .len(),
                Series => store
                    .series_page_after(src, Some(&c.id), None, 100, opts)
                    .unwrap()
                    .items
                    .len(),
            });
            println!("página de uma categoria de {name:8}: {ms:7.2} ms ({n} itens)");
        }
    }
    // ordem por nota (sem notas gravadas: tudo "sem nota", mas a consulta e a junção rodam)
    let by = PageOpts {
        by_rating: true,
        min_rating10: 0,
    };
    for (label, kind) in [("filmes", Vod), ("séries", Series)] {
        let (ms, _) = med(|| match kind {
            Vod => store
                .vod_page_after(src, None, None, 100, by)
                .unwrap()
                .items
                .len(),
            _ => store
                .series_page_after(src, None, None, 100, by)
                .unwrap()
                .items
                .len(),
        });
        println!("página por nota de {label:8}: {ms:7.2} ms");
    }
    for q in [
        "aurora",
        "ação",
        "acao",
        "amor",
        "a",
        "the",
        "ninja",
        "dragão",
        "senhor das marés",
        "zzzzqx",
    ] {
        let (ms, n) = med(|| {
            store.search_channels(src, q, 50).unwrap().len()
                + store.search_vod(src, q, 50).unwrap().len()
                + store.search_series(src, q, 50).unwrap().len()
        });
        println!("busca {q:18?} (canais+filmes+séries, 50 cada): {ms:7.2} ms ({n} itens)");
    }
}
