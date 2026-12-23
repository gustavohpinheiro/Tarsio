// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Tests against the real libmpv, without window or sound card: `vendor/libmpv-2.dll` on Windows
//! (`npm run libmpv`), the system library elsewhere. A small HTTP server on the loopback plays the
//! provider and counts requests and connections.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;

const CLIP: &[u8] = include_bytes!("../../tests/fixtures/clip.ts");

#[derive(Default)]
struct Log {
    paths: Vec<String>,
    /// Most connections open at the moment a request arrived, itself included.
    concurrent: usize,
    sockets: Vec<TcpStream>,
}

struct Server {
    base: String,
    log: Arc<Mutex<Log>>,
}

fn still_open(socket: &TcpStream) -> bool {
    let _ = socket.set_nonblocking(true);
    let open = match socket.peek(&mut [0]) {
        Ok(read) => read > 0,
        Err(e) => e.kind() == std::io::ErrorKind::WouldBlock,
    };
    let _ = socket.set_nonblocking(false);
    open
}

/// `files` by path; `slow` sends the body in pieces, so that a transfer is still running later.
fn serve(files: Vec<(&'static str, Vec<u8>)>, slow: bool) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let log = Arc::new(Mutex::new(Log::default()));
    let shared = Arc::clone(&log);
    let files = Arc::new(files);
    std::thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let (files, log) = (Arc::clone(&files), Arc::clone(&shared));
            std::thread::spawn(move || {
                let mut reader = BufReader::new(socket.try_clone().expect("clone"));
                let (mut path, mut offset) = (String::new(), None);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 2 {
                    if let Some(rest) = line.strip_prefix("GET ") {
                        path = rest.split(' ').next().unwrap_or("").to_string();
                    }
                    if let Some(rest) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        offset = rest.split('-').next().and_then(|n| n.parse::<usize>().ok());
                    }
                    line.clear();
                }
                {
                    let mut log = lock(&log);
                    log.sockets.retain(still_open);
                    let open = log.sockets.len() + 1;
                    log.concurrent = log.concurrent.max(open);
                    log.sockets.push(socket.try_clone().expect("clone"));
                    log.paths.push(path.clone());
                }
                let mut socket = socket;
                let Some((_, body)) = files.iter().find(|(name, _)| *name == path) else {
                    let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                };
                let from = offset.unwrap_or(0).min(body.len());
                let status = if offset.is_some() { "206 Partial Content" } else { "200 OK" };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n\
                     Content-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n",
                    body.len() - from,
                    body.len().saturating_sub(1),
                    body.len()
                );
                if socket.write_all(head.as_bytes()).is_err() {
                    return;
                }
                for piece in body[from..].chunks(4096) {
                    if socket.write_all(piece).is_err() {
                        return;
                    }
                    if slow {
                        std::thread::sleep(Duration::from_millis(60));
                    }
                }
            });
        }
    });
    Server { base, log }
}

/// FFmpeg has one log callback per process: with two libmpv instances alive, the messages of one go
/// to the other. The application has a single instance; these tests take turns.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    lock(&TURN)
}

fn libmpv() -> PathBuf {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor");
    if cfg!(windows) {
        assert!(vendor.join("libmpv-2.dll").is_file(), "run `npm run libmpv` first");
    }
    vendor
}

const SILENT: [(&str, &str); 2] = [("vo", "null"), ("ao", "null")];

struct Recorder(Arc<Mutex<Vec<Value>>>);

impl Stage for Recorder {
    fn video_window(&self) -> Option<isize> {
        None
    }
    fn set_video_visible(&self, _visible: bool) {}
    fn set_video_rect(&self, _: f64, _: f64, _: f64, _: f64, _: f64) {}
    fn run_script(&self, script: String) {
        let start = script.rfind("onPlayer(").expect("event") + "onPlayer(".len();
        lock(&self.0).push(serde_json::from_str(&script[start..script.len() - 1]).expect("json"));
    }
    fn set_awake(&self, _awake: bool) {}
}

fn player(extra: &[(&'static str, &str)]) -> (Player, Arc<Mutex<Vec<Value>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut player = Player::new(Arc::new(Recorder(Arc::clone(&events))), libmpv());
    player.overrides = extra.iter().map(|(name, value)| (*name, value.to_string())).collect();
    (player, events)
}

fn open(player: &Player, generation: u64, url: &str, live: bool) {
    let options = json!({ "live": live, "bufferMs": 1000 }).to_string();
    player.call("playerOpen", &[json!(generation), json!(url), json!(options)]);
}

fn wait_for(events: &Arc<Mutex<Vec<Value>>>, what: impl Fn(&Value) -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(30) {
        if lock(events).iter().any(&what) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn state(value: &'static str) -> impl Fn(&Value) -> bool {
    move |event| event["t"] == "state" && event["v"] == value
}

#[test]
fn a_plain_playlist_stops_at_the_end_of_its_first_item() {
    let _turn = alone();
    let list = b"#EXTM3U\n#EXTINF:-1,a\none.ts\n#EXTINF:-1,b\ntwo.ts\n".to_vec();
    let server = serve(vec![("/list.m3u", list), ("/one.ts", CLIP.to_vec()), ("/two.ts", CLIP.to_vec())], false);
    let (player, events) = player(&[SILENT[0], SILENT[1], ("speed", "8")]);
    open(&player, 1, &format!("{}/list.m3u", server.base), false);
    assert!(wait_for(&events, state("ended")), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(lock(&server.log).paths.iter().filter(|p| *p == "/two.ts").count(), 0);
    assert!(lock(&events).iter().any(|e| e["t"] == "ready"));
    player.shutdown();
}

#[test]
fn a_refused_stream_reports_the_status() {
    let _turn = alone();
    let server = serve(Vec::new(), false);
    let (player, events) = player(&SILENT);
    open(&player, 7, &format!("{}/gone.ts", server.base), true);
    assert!(wait_for(&events, |e| e["t"] == "error"), "{:?}", lock(&events));
    let events = lock(&events);
    let error = events.iter().find(|e| e["t"] == "error").expect("error");
    assert!(error["msg"].as_str().is_some_and(|m| m.contains("HTTP 403")), "{error}");
    assert_eq!(error["g"], 7);
    assert_eq!(events.first().map(|e| e["v"].clone()), Some(json!("loading")));
    drop(events);
    // an instance left alive would keep FFmpeg's log for itself
    player.shutdown();
}

#[test]
fn a_window_of_its_own_has_keys_and_the_stage_window_has_none() {
    let own = options(None);
    let value = |settings: &[(&str, String)], name: &str| {
        settings.iter().filter(|(n, _)| *n == name).map(|(_, v)| v.clone()).collect::<Vec<_>>()
    };
    for name in ["osc", "input-default-bindings", "input-vo-keyboard"] {
        assert_eq!(value(&own, name), ["yes"], "{name}");
        assert_eq!(value(&options(Some(1)), name), ["no"], "{name}");
    }
}
