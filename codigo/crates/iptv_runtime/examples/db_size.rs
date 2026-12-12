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
            catalog,
            epg_urls: pl.epg_urls(),
            warnings: pl.warnings.len(),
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
    // leitura de uma página: custo típico da UI
    let t3 = Instant::now();
    let page = store
        .channels_page(&source.id, None, 100_000, 100)
        .expect("página");
    println!(
        "página de 100 canais (offset 100k): {:?} ({} itens)",
        t3.elapsed(),
        page.len()
    );
    let cats = store
        .categories(&source.id, iptv_core::model::CategoryKind::Live, false)
        .expect("categorias");
    if let Some(cat) = cats.get(cats.len() / 2) {
        let t = Instant::now();
        let p = store
            .channels_page(&source.id, Some(&cat.id), 0, 100)
            .expect("página da categoria");
        println!(
            "página de 100 canais de uma categoria: {:?} ({} itens)",
            t.elapsed(),
            p.len()
        );
    }
    let t4 = Instant::now();
    let found = store
        .search_channels(&source.id, "Canal Exemplo", 50)
        .expect("busca");
    println!(
        "busca \"Canal Exemplo\" (50): {:?} ({} itens)",
        t4.elapsed(),
        found.len()
    );
    if let Some(c) = page.first() {
        println!("url remontada tem {} bytes", c.url.len());
    }
    println!("{}", store.debug_sizes().unwrap_or_default());
    if let Some(mb) = peak_mb() {
        println!("pico de memória do processo: {mb:.0} MB");
    }
}
