// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Medição determinística de pico de memória (antes vs depois) para M3U e JSON Xtream em fluxo.
//!
//! Usa um alocador global próprio apenas neste binário de integração para medir exatamente o pico
//! de heap alocado pelo consumidor, sem guardar a lista inteira no processo de teste.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use iptv_core::model::{Source, SourceKind};
use iptv_core::xtream::XtVod;
use iptv_net::{HttpClient, NetConfig, RequestOpts, XtreamClient};

struct PeakAlloc;

static CUR_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOC: PeakAlloc = PeakAlloc;

unsafe impl GlobalAlloc for PeakAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let prev = CUR_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
            PEAK_BYTES.fetch_max(prev + layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CUR_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            if new_size >= layout.size() {
                let diff = new_size - layout.size();
                let prev = CUR_BYTES.fetch_add(diff, Ordering::Relaxed);
                PEAK_BYTES.fetch_max(prev + diff, Ordering::Relaxed);
            } else {
                CUR_BYTES.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        out
    }
}

fn measure_peak<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = CUR_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(base, Ordering::SeqCst);
    let out = f();
    let peak = PEAK_BYTES.load(Ordering::SeqCst).saturating_sub(base);
    (out, peak)
}

fn spawn_chunked_server(
    make_chunk: impl Fn(usize, &mut Vec<u8>) -> bool + Send + Sync + 'static,
) -> (u16, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let gen = Arc::new(make_chunk);
    let handle = thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let mut req_buf = [0u8; 2048];
            let _ = stream.read(&mut req_buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            let mut chunk_buf = Vec::with_capacity(64 * 1024);
            let mut idx = 0usize;
            loop {
                chunk_buf.clear();
                let more = gen(idx, &mut chunk_buf);
                if !chunk_buf.is_empty() {
                    let hdr = format!("{:x}\r\n", chunk_buf.len());
                    if stream.write_all(hdr.as_bytes()).is_err()
                        || stream.write_all(&chunk_buf).is_err()
                        || stream.write_all(b"\r\n").is_err()
                    {
                        break;
                    }
                }
                if !more {
                    let _ = stream.write_all(b"0\r\n\r\n");
                    break;
                }
                idx += 1;
            }
        }
    });
    (port, stop, handle)
}

#[test]
fn pico_de_memoria_m3u_e_xtream_em_fluxo_e_menor_que_leitura_inteira() {
    // 1. Lista M3U sintética (~12 MiB em fluxo, 80.000 canais)
    const M3U_ITEMS: usize = 80_000;
    const BATCH: usize = 500;
    let (m3u_port, m3u_stop, m3u_srv) = spawn_chunked_server(|batch_idx, out| {
        if batch_idx == 0 {
            out.extend_from_slice(b"#EXTM3U\n");
        }
        let start = batch_idx * BATCH;
        if start >= M3U_ITEMS {
            return false;
        }
        let end = (start + BATCH).min(M3U_ITEMS);
        for i in start..end {
            let line = format!(
                "#EXTINF:-1 tvg-id=\"ch{i}\" group-title=\"Grupo {}\",Canal Sintetico Numero {i:06}\nhttp://cdn.invalid/live/usuario/senha/{i}.ts\n",
                i % 20
            );
            out.extend_from_slice(line.as_bytes());
        }
        end < M3U_ITEMS
    });

    let m3u_src = Source {
        id: "m3u".into(),
        name: "M3U".into(),
        kind: SourceKind::M3uUrl,
        url: format!("http://127.0.0.1:{m3u_port}/lista.m3u"),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    };
    let http_m3u = HttpClient::new(
        std::slice::from_ref(&m3u_src),
        NetConfig { timeout: Duration::from_secs(60), idle_timeout: Duration::from_secs(60), ..NetConfig::default() },
    );

    // Simula o caminho antigo: `read_to_end` para `Vec<u8>` + parse em cima do buffer inteiro.
    let (old_cnt, peak_m3u_old) = measure_peak(|| {
        let mut r = http_m3u.get_bulk(&m3u_src.url, &RequestOpts::default()).unwrap();
        let mut bytes = Vec::new();
        r.read_to_end(&mut bytes).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        let normalized = text.replace("\r\n", "\n");
        let pl = iptv_core::m3u::parse(normalized.as_bytes(), None);
        pl.entries.len()
    });
    assert_eq!(old_cnt, M3U_ITEMS);

    // Caminho novo: `fetch_m3u_catalog_cancel` em fluxo direto para `ParsedCatalog`.
    let cancel = Arc::new(AtomicBool::new(false));
    let (new_cat, peak_m3u_new) = measure_peak(|| {
        http_m3u.fetch_m3u_catalog_cancel(&m3u_src, &cancel).unwrap()
    });
    assert_eq!(new_cat.catalog.channels.len(), M3U_ITEMS);
    drop(new_cat);

    m3u_stop.store(true, Ordering::Relaxed);
    let _ = m3u_srv.join();

    // 2. Catálogo JSON Xtream sintético (~15 MiB em fluxo, 60.000 filmes)
    const XT_ITEMS: usize = 60_000;
    let (xt_port, xt_stop, xt_srv) = spawn_chunked_server(|batch_idx, out| {
        if batch_idx == 0 {
            out.push(b'[');
        }
        let start = batch_idx * BATCH;
        if start >= XT_ITEMS {
            return false;
        }
        let end = (start + BATCH).min(XT_ITEMS);
        for i in start..end {
            if i > 0 {
                out.push(b',');
            }
            let item = format!(
                "{{\"num\":{i},\"name\":\"Filme Sintetico {i:06} (2022)\",\"stream_type\":\"movie\",\"stream_id\":{i},\"stream_icon\":\"http://img.invalid/posters/{i}.jpg\",\"rating\":\"7.5\",\"added\":\"1700000000\",\"category_id\":\"{}\",\"container_extension\":\"mp4\",\"custom_sid\":\"\",\"direct_source\":\"\"}}",
                i % 30
            );
            out.extend_from_slice(item.as_bytes());
        }
        if end >= XT_ITEMS {
            out.push(b']');
            false
        } else {
            true
        }
    });

    let xt_src = Source {
        id: "xt".into(),
        name: "XT".into(),
        kind: SourceKind::Xtream,
        url: format!("http://127.0.0.1:{xt_port}"),
        username: Some("u".into()),
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    };
    let http_xt = HttpClient::new(
        std::slice::from_ref(&xt_src),
        NetConfig { timeout: Duration::from_secs(60), idle_timeout: Duration::from_secs(60), ..NetConfig::default() },
    );

    // Simula o caminho antigo: `get_bytes_bulk` + `serde_json::from_slice::<Value>` + `from_value`.
    let xt_url = format!("http://127.0.0.1:{xt_port}/player_api.php?username=u&password=p&action=get_vod_streams");
    let (old_xt_cnt, peak_xt_old) = measure_peak(|| {
        let bytes = http_xt.get_bytes_bulk(&xt_url, &RequestOpts::default(), None).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let list: Vec<XtVod> = serde_json::from_value(val).unwrap();
        list.len()
    });
    assert_eq!(old_xt_cnt, XT_ITEMS);

    // Caminho novo: `XtreamClient::vod_streams` em fluxo direto para `Vec<XtVod>`.
    let xt_client = XtreamClient::new(&http_xt, &xt_src, "p").unwrap();
    let (new_xt, peak_xt_new) = measure_peak(|| xt_client.vod_streams(None).unwrap());
    assert_eq!(new_xt.len(), XT_ITEMS);
    drop(new_xt);

    xt_stop.store(true, Ordering::Relaxed);
    let _ = xt_srv.join();

    eprintln!(
        "MEM_BENCH M3U ({M3U_ITEMS} itens): antes={:.2} MiB, depois={:.2} MiB | Xtream ({XT_ITEMS} itens): antes={:.2} MiB, depois={:.2} MiB",
        peak_m3u_old as f64 / (1024.0 * 1024.0),
        peak_m3u_new as f64 / (1024.0 * 1024.0),
        peak_xt_old as f64 / (1024.0 * 1024.0),
        peak_xt_new as f64 / (1024.0 * 1024.0),
    );
    assert!(
        peak_m3u_new < peak_m3u_old,
        "M3U em fluxo deveria usar menos pico que leitura inteira: novo={peak_m3u_new}, antigo={peak_m3u_old}"
    );
    assert!(
        peak_xt_new * 2 < peak_xt_old,
        "Xtream JSON em fluxo deveria usar menos da metade do pico antigo (Value DOM): novo={peak_xt_new}, antigo={peak_xt_old}"
    );
}
