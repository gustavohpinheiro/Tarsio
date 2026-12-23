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

const CLIP: &[u8] = include_bytes!("../../tests/fixtures/clip.m2t");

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

/// Opens `url` with the application options plus `extra`; returns whether video was decoded and the
/// messages libmpv logged.
fn try_open(url: &str, extra: &[(&'static str, String)]) -> (bool, String) {
    let mut settings = options(None);
    settings.extend(SILENT.map(|(name, value)| (name, value.to_string())));
    let mpv = Mpv::open(&mpv::library_candidates(&libmpv()), &settings).expect("libmpv");
    for (name, value) in stream_settings(url, false) {
        mpv.set(name, &value);
    }
    for (name, value) in extra {
        mpv.set(name, value);
    }
    mpv.command(&["loadfile", url, "replace"]).expect("loadfile");
    let started = Instant::now();
    let mut messages = String::new();
    let mut video = false;
    while started.elapsed() < Duration::from_secs(8) && !video {
        match mpv.wait(0.05) {
            Event::Log(line) => messages.push_str(&(line + "\n")),
            Event::Ended { .. } => break,
            _ => {}
        }
        video = mpv.number("video-params/w").is_some();
    }
    // log messages arrive after the other events
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        if let Event::Log(line) = mpv.wait(0.05) {
            messages.push_str(&(line + "\n"));
        }
    }
    (video, messages)
}

/// `file:` plus the plain path, the form FFmpeg opens on every system (also `//server/share`).
fn file_url(path: &Path) -> String {
    format!("file:{}", path.to_string_lossy().replace('\\', "/"))
}

fn hls(segment: &str) -> Vec<u8> {
    format!("#EXTM3U\n#EXT-X-TARGETDURATION:8\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:8,\n{segment}\n#EXT-X-ENDLIST\n")
        .into_bytes()
}

#[test]
fn a_remote_playlist_cannot_reach_local_files_or_shares() {
    let _turn = alone();
    let dir = std::env::temp_dir().join(format!("tarsio-hostile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let target = dir.join("secret.ts");
    std::fs::write(&target, CLIP).expect("write");
    let local = file_url(&target);
    let share = "file://tarsio-test.invalid/share/secret.ts"; // `//server/share` for FFmpeg on Windows

    // the control: with `file` allowed this very playlist does read the local file
    let server = serve(vec![("/local.m3u8", hls(&local))], false);
    let allow = "protocol_whitelist=%20%file,http,tcp,crypto".to_string();
    let url = format!("{}/local.m3u8", server.base);
    let (video, _) = try_open(&url, &[("demuxer-lavf-o", allow)]);
    assert!(video, "the hostile playlist must work without the protection, or this test proves nothing");

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("/local.m3u8", hls(&local)),
        ("/share.m3u8", hls(share)),
        ("/variant.m3u8", format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n{local}\n").into_bytes()),
        ("/list.m3u", format!("#EXTM3U\n#EXTINF:-1,a\n{}\n#EXTINF:-1,b\n{share}\n", target.display()).into_bytes()),
        // other spellings a plain list could use
        ("/unc.m3u", b"#EXTM3U\n#EXTINF:-1,a\n\\\\tarsio-test.invalid\\share\\secret.ts\n".to_vec()),
        ("/lavf.m3u", format!("#EXTM3U\n#EXTINF:-1,a\nlavf://{local}\n").into_bytes()),
        ("/edl.m3u", format!("#EXTM3U\n#EXTINF:-1,a\nedl://{}\n", target.display()).into_bytes()),
        ("/appending.m3u", format!("#EXTM3U\n#EXTINF:-1,a\nappending://{}\n", target.display()).into_bytes()),
        ("/concat.ts", format!("ffconcat version 1.0\nfile '{local}'\n").into_bytes()),
        ("/edl.ts", format!("# mpv EDL v0\n{}\n", target.display()).into_bytes()),
        (
            "/manifest.mpd",
            format!(
                "<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" type=\"static\" \
                 mediaPresentationDuration=\"PT8S\" profiles=\"urn:mpeg:dash:profile:isoff-on-demand:2011\">\
                 <Period><AdaptationSet mimeType=\"video/mp2t\"><Representation id=\"v\" bandwidth=\"1\">\
                 <BaseURL>{local}</BaseURL></Representation></AdaptationSet></Period></MPD>"
            )
            .into_bytes(),
        ),
    ];
    for (path, body) in cases {
        let name: &'static str = path;
        let server = serve(vec![(name, body)], false);
        let (video, messages) = try_open(&format!("{}{path}", server.base), &[]);
        eprintln!("--- {path}\n{messages}");
        assert!(!video, "{path} reached the local file");
        assert!(!messages.contains("Permission denied") && !messages.contains("No such file"), "{path} touched the path");
    }
    // the refusal comes before the file or the server of the share is touched
    let server = serve(vec![("/share.m3u8", hls(share))], false);
    let (_, messages) = try_open(&format!("{}/share.m3u8", server.base), &[]);
    assert!(messages.contains("not on whitelist"), "{messages}");
    let _ = std::fs::remove_dir_all(dir);
}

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
fn a_live_stream_is_one_request_even_when_the_server_offers_ranges() {
    let _turn = alone();
    let server = serve(vec![("/live.ts", CLIP.repeat(4))], true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/live.ts", server.base), true);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_secs(2));
    let log = lock(&server.log);
    assert_eq!(log.paths, vec!["/live.ts"]);
    drop(log);
    player.shutdown();
}

#[test]
fn seeking_and_zapping_keep_a_single_connection() {
    let _turn = alone();
    let server = serve(vec![("/movie.ts", CLIP.repeat(6)), ("/other.ts", CLIP.repeat(6))], true);
    // a tiny cache, so that a seek has to ask the server again
    let (player, events) = player(&[SILENT[0], SILENT[1], ("cache", "no")]);
    open(&player, 1, &format!("{}/movie.ts", server.base), false);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_secs(1));
    player.call("playerSeek", &[json!(30_000)]);
    std::thread::sleep(Duration::from_secs(2));
    open(&player, 2, &format!("{}/other.ts", server.base), false);
    std::thread::sleep(Duration::from_secs(2));
    let log = lock(&server.log);
    eprintln!("requests {:?}, most at once {}", log.paths, log.concurrent);
    // Windows uses libcurl, which closes before asking again; FFmpeg's own HTTP may overlap briefly
    let limit = if cfg!(windows) { 1 } else { 2 };
    assert!(log.concurrent <= limit, "{} connections at once", log.concurrent);
    drop(log);
    player.shutdown();
}

/// Needs a sound device; the clip is silent. `cargo test -- --ignored audio`.
#[test]
#[ignore = "needs a sound device"]
fn audio_goes_to_the_system_output_with_the_chosen_volume() {
    let _turn = alone();
    let server = serve(vec![("/a.ts", CLIP.repeat(3))], true);
    let (player, events) = player(&[("vo", "null")]);
    open(&player, 1, &format!("{}/a.ts", server.base), true);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    player.call("changeVolume", &[json!(-60)]);
    let filter = r#"{"eq":[3],"bands":[["peaking",1000,1]],"gain":3,"limit":-1}"#;
    player.call("playerAudio", &[json!(filter)]);
    std::thread::sleep(Duration::from_secs(2));
    let mpv = player.current().expect("engine");
    let report = [
        "current-ao", "audio-out-params/samplerate", "audio-out-params/channel-count", "volume", "mute",
        "ao-volume", "af", "audio-pts",
    ]
    .map(|name| format!("{name}={:?}", mpv.get(name)));
    eprintln!("{}", report.join("\n"));
    assert!(mpv.get("current-ao").is_some_and(|ao| ao != "null"));
    assert!(mpv.number("audio-out-params/samplerate").is_some_and(|rate| rate > 0.0));
    assert_eq!(mpv.number("volume"), Some(40.0));
    assert!(mpv.number("audio-pts").is_some_and(|pts| pts > 0.5));
    drop(mpv);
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
