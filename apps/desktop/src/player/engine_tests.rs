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
    /// Total TCP connections accepted by the test server.
    accepted: usize,
    /// Number of requests that carried a `Range:` header, and `(path, offset)` details.
    ranges: usize,
    range_requests: Vec<(String, usize)>,
    user_agents: Vec<String>,
    cookies: Vec<String>,
    custom_headers: Vec<String>,
    /// Most connections open at the moment a request arrived, itself included.
    concurrent: usize,
    /// Most bodies being sent at the same time.
    transfers: usize,
    sending: usize,
    sockets: Vec<(u64, TcpStream)>,
}

struct Request {
    path: String,
    offset: Option<usize>,
    close: bool,
    user_agent: Option<String>,
    cookie: Option<String>,
    custom_header: Option<String>,
}

struct Server {
    base: String,
    log: Arc<Mutex<Log>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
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

/// One request of a connection: its path, the start of its `Range` and whether it asks to close
/// afterwards; `None` = the client left, `stop` fired, or the socket stayed idle too long.
fn read_request(reader: &mut BufReader<TcpStream>, stop: &AtomicBool) -> Option<Request> {
    let (mut path, mut offset, mut close) = (String::new(), None, false);
    let (mut user_agent, mut cookie, mut custom_header) = (None, None, None);
    let mut line = String::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if stop.load(std::sync::atomic::Ordering::SeqCst) || Instant::now() >= deadline {
            return None;
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                continue;
            }
            Err(_) => return None,
        }
        if line.len() <= 2 {
            return Some(Request { path, offset, close, user_agent, cookie, custom_header });
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if let Some(rest) = trimmed.strip_prefix("GET ") {
            path = rest.split(' ').next().unwrap_or("").to_string();
        }
        let lower = trimmed.to_ascii_lowercase();
        close |= lower.starts_with("connection: close");
        if let Some(rest) = lower.strip_prefix("range: bytes=") {
            offset = rest.split('-').next().and_then(|n| n.parse::<usize>().ok());
        } else if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("user-agent") {
                user_agent = Some(v.trim().to_string());
            } else if k.eq_ignore_ascii_case("cookie") {
                cookie = Some(v.trim().to_string());
            } else if k.eq_ignore_ascii_case("x-tarsio-test") {
                custom_header = Some(v.trim().to_string());
            }
        }
    }
}

/// Answers one request; `false` when the connection is gone. `done` runs before the last bytes go out:
/// from then on the client may rightfully ask for something else.
fn answer(socket: &mut TcpStream, body: Option<&[u8]>, offset: Option<usize>, slow: bool, stop: &AtomicBool, done: impl FnOnce()) -> bool {
    let Some(body) = body else {
        done();
        return socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").is_ok();
    };
    if let Some(code_str) = body.strip_prefix(b"STATUS ") {
        let code: u16 = std::str::from_utf8(code_str).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(500);
        let reason = match code {
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            410 => "Gone",
            503 => "Service Unavailable",
            _ => "Error",
        };
        done();
        let head = format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\n\r\n");
        return socket.write_all(head.as_bytes()).is_ok();
    }
    if let Some(location) = body.strip_prefix(b"PERM_REDIRECT ") {
        let location = String::from_utf8_lossy(location);
        done();
        let head = format!("HTTP/1.1 301 Moved Permanently\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n");
        return socket.write_all(head.as_bytes()).is_ok();
    }
    if let Some(location) = body.strip_prefix(b"REDIRECT ") {
        let location = String::from_utf8_lossy(location);
        done();
        let head = format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n");
        return socket.write_all(head.as_bytes()).is_ok();
    }
    if body == b"STALL" {
        done();
        let until = Instant::now() + Duration::from_secs(6);
        while Instant::now() < until && !stop.load(std::sync::atomic::Ordering::SeqCst) && still_open(socket) {
            std::thread::sleep(Duration::from_millis(50));
        }
        return false;
    }
    if let Some(partial) = body.strip_prefix(b"DROP ") {
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", partial.len() + 8192);
        let _ = socket.write_all(head.as_bytes());
        let _ = socket.write_all(partial);
        let _ = socket.flush();
        let _ = socket.shutdown(std::net::Shutdown::Both);
        done();
        return false;
    }
    let (extra_header, body) = match body.strip_prefix(b"SET_COOKIE ") {
        Some(rest) => {
            let split = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
            let cookie = String::from_utf8_lossy(&rest[..split]);
            let rest = if split < rest.len() { &rest[split + 1..] } else { b"" };
            (format!("Set-Cookie: {cookie}\r\n"), rest)
        }
        None => (String::new(), body),
    };
    let from = offset.unwrap_or(0).min(body.len());
    let status = if offset.is_some() { "206 Partial Content" } else { "200 OK" };
    let head = format!(
        "HTTP/1.1 {status}\r\n{extra_header}Content-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {from}-{}/{}\r\n\r\n",
        body.len() - from,
        body.len().saturating_sub(1),
        body.len()
    );
    if socket.write_all(head.as_bytes()).is_err() {
        return false;
    }
    let mut done = Some(done);
    let mut pieces = body[from..].chunks(4096).peekable();
    while let Some(piece) = pieces.next() {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            if let Some(done) = done.take() {
                done();
            }
            return false;
        }
        if slow {
            std::thread::sleep(Duration::from_millis(60));
        }
        if pieces.peek().is_none() {
            if let Some(done) = done.take() {
                done();
            }
        }
        if socket.write_all(piece).is_err() {
            if let Some(done) = done.take() {
                done();
            }
            return false;
        }
    }
    if let Some(done) = done.take() {
        done();
    }
    true
}

fn serve(files: Vec<(&'static str, Vec<u8>)>, slow: bool) -> Server {
    serve_with(move |path, _| files.iter().find(|(name, _)| *name == path).map(|(_, b)| b.clone()), slow, false)
}

/// Starts a loopback HTTP server backed by `handler(path, count_for_path)`. When `ignore_close` is
/// `true`, the server ignores `Connection: close` and keeps sockets open until the client disconnects.
fn serve_with<F>(handler: F, slow: bool, ignore_close: bool) -> Server
where
    F: Fn(&str, usize) -> Option<Vec<u8>> + Send + Sync + 'static,
{
    serve_shared(Arc::new(Mutex::new(Log::default())), handler, slow, ignore_close)
}

/// Like `serve_with`, sharing one `Log` across multiple servers so `concurrent` measures the
/// total sockets open across all servers simultaneously.
fn serve_shared<F>(log: Arc<Mutex<Log>>, handler: F, slow: bool, ignore_close: bool) -> Server
where
    F: Fn(&str, usize) -> Option<Vec<u8>> + Send + Sync + 'static,
{
    static NEXT_CONN_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let _ = listener.set_nonblocking(true);
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let stop = Arc::new(AtomicBool::new(false));
    let (shared, stop_accept) = (Arc::clone(&log), Arc::clone(&stop));
    let handler = Arc::new(handler);
    std::thread::spawn(move || {
        while !stop_accept.load(std::sync::atomic::Ordering::SeqCst) {
            let socket = match listener.accept() {
                Ok((socket, _)) => socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                Err(_) => break,
            };
            // on Windows the accepted socket inherits the non-blocking mode of the listener
            let _ = socket.set_nonblocking(false);
            let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
            let _ = socket.set_write_timeout(Some(Duration::from_secs(5)));
            let conn_id = NEXT_CONN_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            lock(&shared).accepted += 1;
            let (handler, log, stop_conn) = (Arc::clone(&handler), Arc::clone(&shared), Arc::clone(&stop_accept));
            std::thread::spawn(move || {
                let mut reader = BufReader::new(socket.try_clone().expect("clone"));
                let mut socket = socket;
                let mut first = true;
                while let Some(req) = read_request(&mut reader, &stop_conn) {
                    let hit = {
                        let mut log = lock(&log);
                        log.sockets.retain(|(_, s)| still_open(s));
                        if first {
                            log.sockets.push((conn_id, socket.try_clone().expect("clone")));
                            first = false;
                        }
                        log.concurrent = log.concurrent.max(log.sockets.len());
                        log.sending += 1;
                        log.transfers = log.transfers.max(log.sending);
                        if let Some(off) = req.offset {
                            log.ranges += 1;
                            log.range_requests.push((req.path.clone(), off));
                        }
                        if let Some(ua) = req.user_agent {
                            log.user_agents.push(ua);
                        }
                        if let Some(cookie) = req.cookie {
                            log.cookies.push(cookie);
                        }
                        if let Some(custom) = req.custom_header {
                            log.custom_headers.push(custom);
                        }
                        let count = log.paths.iter().filter(|p| *p == &req.path).count();
                        log.paths.push(req.path.clone());
                        count
                    };
                    let close = !ignore_close && req.close;
                    let body = handler(&req.path, hit);
                    let alive = answer(&mut socket, body.as_deref(), req.offset, slow, &stop_conn, || {
                        let mut log = lock(&log);
                        log.sending -= 1;
                        if close {
                            log.sockets.retain(|(cid, _)| *cid != conn_id);
                        }
                    });
                    if close {
                        let _ = socket.shutdown(std::net::Shutdown::Both);
                    }
                    if !alive || close {
                        break;
                    }
                }
                lock(&log).sockets.retain(|(cid, _)| *cid != conn_id);
            });
        }
    });
    Server { base, log, stop }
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

struct Outcome {
    video: bool,
    audio_tracks: usize,
    messages: String,
}

/// Opens `url` with the application options plus `extra`; returns whether video was decoded and the
/// messages libmpv logged.
fn try_open(url: &str, extra: &[(&'static str, String)]) -> (bool, String) {
    let outcome = inspect(url, false, extra);
    (outcome.video, outcome.messages)
}

/// Opens `url` as the player would (`live` picks FFmpeg's HTTP, otherwise libcurl) plus `extra`.
fn inspect(url: &str, live: bool, extra: &[(&'static str, String)]) -> Outcome {
    let mut settings = options(None);
    settings.extend(SILENT.map(|(name, value)| (name, value.to_string())));
    let mpv = Mpv::open(&mpv::library_candidates(&libmpv()), &settings).expect("libmpv");
    for (name, value) in stream_settings(url, live) {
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
    let audio_tracks = page_tracks(&mpv.get("track-list").unwrap_or_default())
        .iter()
        .filter(|track| track["kind"] == "audio")
        .count();
    Outcome { video, audio_tracks, messages }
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

struct NoVault;

impl iptv_ffi::SecretStore for NoVault {
    fn set(&self, _key: String, _secret: String) -> bool {
        false
    }
    fn get(&self, _key: String) -> Option<String> {
        None
    }
    fn delete(&self, _key: String) -> bool {
        true
    }
}

/// The real core, on a throwaway folder, to resolve master playlists as the application does.
fn core() -> Arc<iptv_ffi::Engine> {
    static CORE: std::sync::OnceLock<Arc<iptv_ffi::Engine>> = std::sync::OnceLock::new();
    Arc::clone(CORE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tarsio-test-core-{}", std::process::id()));
        iptv_ffi::Engine::new(dir.to_string_lossy().into_owned(), Arc::new(NoVault), "Tarsio/0.1".into()).expect("core")
    }))
}

/// Height of the pretend screen of the tests.
const SCREEN: u32 = 720;

struct Recorder(Arc<Mutex<Vec<Value>>>, Arc<Probe>);

/// What libmpv still had open each time a master playlist was about to be downloaded.
#[derive(Default)]
struct Probe {
    player: std::sync::OnceLock<std::sync::Weak<Player>>,
    max_height: Option<u32>,
    open_paths: Mutex<Vec<Option<String>>>,
    /// Every keep-awake change, in order.
    awake: Mutex<Vec<bool>>,
    /// Every `set_video_rect` / `set_video_rect_clipped` call: `(clipped, args)`.
    rects: Mutex<Vec<(bool, [f64; 9])>>,
    /// How many times the background downloads were told to stop.
    holds: std::sync::atomic::AtomicUsize,
}

impl Stage for Recorder {
    fn video_window(&self) -> Option<isize> {
        None
    }
    fn set_video_visible(&self, _visible: bool) {}
    fn hold_background(&self) {
        self.1.holds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    fn set_video_rect(&self, x: f64, y: f64, width: f64, height: f64, css_width: f64) {
        lock(&self.1.rects).push((false, [x, y, width, height, x, y, width, height, css_width]));
    }
    fn set_video_rect_clipped(&self, surface: layout::Rect, clip: layout::Rect, css_width: f64) {
        lock(&self.1.rects).push((
            true,
            [surface.x, surface.y, surface.width, surface.height, clip.x, clip.y, clip.width, clip.height, css_width],
        ));
    }
    fn run_script(&self, script: String) {
        let start = script.rfind("onPlayer(").expect("event") + "onPlayer(".len();
        lock(&self.0).push(serde_json::from_str(&script[start..script.len() - 1]).expect("json"));
    }
    fn set_awake(&self, awake: bool) {
        lock(&self.1.awake).push(awake);
    }
    fn hls_variant(&self, url: &str, user_agent: &str, live: bool, cancel: &AtomicBool) -> iptv_core::hls::HlsProbe {
        if let Some(mpv) = self.1.player.get().and_then(std::sync::Weak::upgrade).and_then(|p| p.current()) {
            lock(&self.1.open_paths).push(mpv.get("path"));
        }
        core().hls_target(
            url,
            user_agent,
            self.1.max_height.unwrap_or(SCREEN),
            live,
            cancel,
        )
    }
    fn retry_live_hls_variant(
        &self,
        url: &str,
        user_agent: &str,
        failed_variant: &str,
        cancel: &AtomicBool,
    ) -> HlsProbe {
        core().retry_live_hls_target(
            url,
            user_agent,
            self.1.max_height.unwrap_or(SCREEN),
            failed_variant,
            cancel,
        )
    }

    fn filter_folder(&self) -> PathBuf {
        std::env::temp_dir().join(format!("tarsio-test-filters-{}", std::process::id()))
    }
}

fn player(extra: &[(&'static str, &str)]) -> (Arc<Player>, Arc<Mutex<Vec<Value>>>) {
    let (player, events, _) = probed_player(extra);
    (player, events)
}

fn probed_player(extra: &[(&'static str, &str)]) -> (Arc<Player>, Arc<Mutex<Vec<Value>>>, Arc<Probe>) {
    probed_player_at_height(extra, SCREEN)
}

fn probed_player_at_height(
    extra: &[(&'static str, &str)],
    max_height: u32,
) -> (Arc<Player>, Arc<Mutex<Vec<Value>>>, Arc<Probe>) {
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let probe = Arc::new(Probe {
        max_height: Some(max_height),
        ..Probe::default()
    });
    let mut player = Player::new(
        Arc::new(Recorder(Arc::clone(&events), Arc::clone(&probe))),
        libmpv(),
    );
    player.overrides = extra
        .iter()
        .map(|(name, value)| (*name, value.to_string()))
        .collect();
    let player = Arc::new(player);
    let _ = probe.player.set(Arc::downgrade(&player));
    (player, events, probe)
}

fn open(player: &Arc<Player>, generation: u64, url: &str, live: bool) {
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
    let (player, events, probe) = probed_player(&[SILENT[0], SILENT[1], ("speed", "8")]);
    open(&player, 1, &format!("{}/list.m3u", server.base), false);
    assert!(wait_for(&events, state("ended")), "{:?}", lock(&events));
    assert_eq!(probe.holds.load(std::sync::atomic::Ordering::SeqCst), 1, "downloads are held before connecting");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(lock(&server.log).paths.iter().filter(|p| *p == "/two.ts").count(), 0);
    assert!(lock(&events).iter().any(|e| e["t"] == "ready"));
    player.shutdown();
}

#[test]
fn a_failed_item_of_a_plain_playlist_does_not_start_the_next_one() {
    let _turn = alone();
    let list = b"#EXTM3U\n#EXTINF:-1,a\ngone.ts\n#EXTINF:-1,b\ntwo.ts\n".to_vec();
    let server = serve(vec![("/list.m3u", list), ("/two.ts", CLIP.to_vec())], false);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/list.m3u", server.base), false);
    assert!(wait_for(&events, |e| e["t"] == "error"), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_millis(500));
    let log = lock(&server.log);
    assert_eq!(log.paths, vec!["/list.m3u", "/gone.ts"]);
    assert!((1..=2).contains(&log.accepted), "expected 1 (keep-alive) or 2 sockets, got {}", log.accepted);
    drop(log);
    player.shutdown();
}

#[test]
fn a_failed_item_in_a_plain_playlist_never_opens_a_socket_to_the_next_host() {
    let _turn = alone();
    let next_server = serve(vec![("/two.ts", CLIP.to_vec())], false);
    let list = format!("#EXTM3U\n#EXTINF:-1,a\ngone.ts\n#EXTINF:-1,b\n{}/two.ts\n", next_server.base).into_bytes();
    let server = serve(vec![("/list.m3u", list)], false);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/list.m3u", server.base), false);
    assert!(wait_for(&events, |e| e["t"] == "error"), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(lock(&server.log).paths, vec!["/list.m3u", "/gone.ts"]);
    let next_log = lock(&next_server.log);
    assert_eq!(next_log.accepted, 0, "opened a socket to the second provider: {:?}", next_log.paths);
    assert!(next_log.paths.is_empty());
    drop(next_log);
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

const SEGMENTS: [&str; 4] = ["/s0.ts", "/s1.ts", "/s2.ts", "/s3.ts"];

fn media_playlist(names: &[&str], live: bool) -> Vec<u8> {
    let mut list = "#EXTM3U\n#EXT-X-TARGETDURATION:8\n#EXT-X-MEDIA-SEQUENCE:0\n".to_string();
    for name in names {
        list.push_str(&format!("#EXT-X-DISCONTINUITY\n#EXTINF:8,\n{name}\n"));
    }
    if !live {
        list.push_str("#EXT-X-ENDLIST\n");
    }
    list.into_bytes()
}

fn segments(extra: Vec<(&'static str, Vec<u8>)>) -> Vec<(&'static str, Vec<u8>)> {
    let mut files: Vec<(&'static str, Vec<u8>)> = SEGMENTS.iter().map(|name| (*name, CLIP.to_vec())).collect();
    files.extend(extra);
    files
}

macro_rules! dash_file {
    ($name:literal) => {
        (concat!("/", $name), include_bytes!(concat!("../../tests/fixtures/dash/", $name)).to_vec())
    };
}

/// A small DASH presentation as `ffmpeg -f dash` writes it; `audio` keeps the separate audio.
fn dash(audio: bool) -> Vec<(&'static str, Vec<u8>)> {
    let mut manifest = include_str!("../../tests/fixtures/dash/manifest.mpd").to_string();
    if !audio {
        let start = manifest.find("<AdaptationSet id=\"1\"").expect("audio set");
        let end = start + manifest[start..].find("</AdaptationSet>").expect("end") + "</AdaptationSet>".len();
        manifest.replace_range(start..end, "");
    }
    vec![
        ("/manifest.mpd", manifest.into_bytes()),
        dash_file!("init-stream0.m4s"),
        dash_file!("chunk-stream0-00001.m4s"),
        dash_file!("chunk-stream0-00002.m4s"),
        dash_file!("chunk-stream0-00003.m4s"),
        dash_file!("chunk-stream0-00004.m4s"),
        dash_file!("init-stream1.m4s"),
        dash_file!("chunk-stream1-00001.m4s"),
        dash_file!("chunk-stream1-00002.m4s"),
        dash_file!("chunk-stream1-00003.m4s"),
        dash_file!("chunk-stream1-00004.m4s"),
        dash_file!("chunk-stream1-00005.m4s"),
    ]
}

/// Plays `path` of a slow server with the application player until `requests` requests arrived;
/// returns the most connections open and the most transfers running at once.
fn connections(path: &str, files: Vec<(&'static str, Vec<u8>)>, live: bool, requests: usize) -> (usize, usize) {
    let server = serve(files, true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/{path}", server.base), live);
    let started = Instant::now();
    while lock(&server.log).paths.len() < requests && started.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(100));
    }
    // the last transfer, and whatever might run beside it
    std::thread::sleep(Duration::from_secs(3));
    player.shutdown();
    let log = lock(&server.log);
    eprintln!("{path} live={live}: {} open, {} sending, {:?}", log.concurrent, log.transfers, log.paths);
    assert!(log.paths.len() >= requests, "{:?} {:?}", log.paths, lock(&events));
    (log.concurrent, log.transfers)
}

#[test]
fn an_hls_stream_is_fetched_one_segment_at_a_time() {
    let _turn = alone();
    for live in [false, true] {
        let files = segments(vec![("/a.m3u8", media_playlist(&SEGMENTS, live))]);
        // playlist and at least three segments
        assert_eq!(connections("a.m3u8", files.clone(), live, 4), (1, 1), "live={live}");

        // the control: with the whitelist alone, mpv's defaults overlap requests
        let server = serve(files, true);
        let url = format!("{}/a.m3u8", server.base);
        let mut settings = options(None);
        settings.extend(SILENT.map(|(name, value)| (name, value.to_string())));
        let mpv = Mpv::open(&mpv::library_candidates(&libmpv()), &settings).expect("libmpv");
        for (name, value) in stream_settings(&url, live) {
            mpv.set(name, &value);
        }
        mpv.set("demuxer-lavf-o", &whitelist_option(&url));
        mpv.command(&["loadfile", &url, "replace"]).expect("loadfile");
        let started = Instant::now();
        while lock(&server.log).concurrent < 2 && started.elapsed() < Duration::from_secs(20) {
            mpv.wait(0.05);
        }
        assert!(lock(&server.log).concurrent >= 2, "live={live}: the control shows no overlap");
    }
}

#[test]
fn a_dash_stream_with_one_representation_is_fetched_one_segment_at_a_time() {
    let _turn = alone();
    // manifest, initialization and four segments
    assert_eq!(connections("manifest.mpd", dash(false), false, 6), (1, 1));
}

#[test]
fn dash_with_separate_audio_is_fetched_one_segment_at_a_time() {
    let _turn = alone();
    assert_eq!(connections("manifest.mpd", dash(true), false, 8), (1, 1));
}

/// Two qualities: the low one fits the 720 lines of the test screen, the high one does not.
const TWO_QUALITIES: &str = "#EXTM3U\n\
    #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n\
    #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1920x1080\nb.m3u8\n";

fn master_files(master: &str, live: bool) -> Vec<(&'static str, Vec<u8>)> {
    segments(vec![
        ("/a.m3u8", media_playlist(&SEGMENTS, live)),
        ("/b.m3u8", media_playlist(&SEGMENTS, live)),
        ("/master.m3u8", master.as_bytes().to_vec()),
    ])
}

#[test]
fn a_master_playlist_is_resolved_first_and_only_one_quality_is_opened() {
    let _turn = alone();
    for live in [false, true] {
        let server = serve(master_files(TWO_QUALITIES, live), true);
        let (player, events) = player(&SILENT);
        open(&player, 1, &format!("{}/master.m3u8", server.base), live);
        assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
        std::thread::sleep(Duration::from_secs(6));
        player.shutdown();
        let log = lock(&server.log);
        eprintln!("master live={live}: {} open, {} sending, {:?}", log.concurrent, log.transfers, log.paths);
        assert_eq!((log.concurrent, log.transfers), (1, 1), "live={live}");
        assert_eq!(&log.paths[..2], ["/master.m3u8", "/a.m3u8"]);
        assert!(log.paths.iter().all(|p| p != "/b.m3u8"), "only one quality: {:?}", log.paths);
    }
}

#[test]
fn a_moved_master_with_relative_addresses_is_followed() {
    let _turn = alone();
    let server = serve(
        vec![
            ("/old.m3u8", b"REDIRECT /sub/master.m3u8".to_vec()),
            ("/sub/master.m3u8", b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv/list.m3u8\n".to_vec()),
            ("/sub/v/list.m3u8", media_playlist(&["/s0.ts"], false)),
            ("/s0.ts", CLIP.to_vec()),
        ],
        false,
    );
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/old.m3u8", server.base), false);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    player.shutdown();
    assert_eq!(lock(&server.log).paths[..3], ["/old.m3u8", "/sub/master.m3u8", "/sub/v/list.m3u8"]);
}

#[test]
fn a_refused_variant_goes_back_to_the_master_once() {
    let _turn = alone();
    let master = b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nused.m3u8\n".to_vec();
    let server = serve(vec![("/master.m3u8", master)], false);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["t"] == "error"), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_millis(800));
    player.shutdown();
    let log = lock(&server.log);
    // resolved, variant refused, master again (mpv), its variant refused: then give up
    assert_eq!(log.paths.iter().filter(|p| *p == "/master.m3u8").count(), 2, "{:?}", log.paths);
    assert_eq!(lock(&events).iter().filter(|e| e["t"] == "error").count(), 1);
}

#[test]
fn zapping_while_a_master_is_still_downloading_keeps_one_connection() {
    let _turn = alone();
    let master = format!("{TWO_QUALITIES}# {}\n", "x".repeat(120_000));
    let mut files = master_files(&master, false);
    files.push(("/other.ts", CLIP.to_vec()));
    let server = serve(files, true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master.m3u8", server.base), false);
    let requested = Instant::now();
    while !lock(&server.log).paths.iter().any(|p| p == "/master.m3u8") {
        assert!(requested.elapsed() < Duration::from_secs(10), "{:?}", lock(&server.log).paths);
        std::thread::sleep(Duration::from_millis(20));
    }
    open(&player, 2, &format!("{}/other.ts", server.base), false);
    assert!(wait_for(&events, |e| e["g"] == 2 && e["t"] == "state" && e["v"] == "playing"), "{:?}", lock(&events));
    player.shutdown();
    let log = lock(&server.log);
    let mut asked = log.paths.clone();
    asked.dedup();
    // the variant of the abandoned master is never asked for
    assert_eq!((log.concurrent, asked), (1, vec!["/master.m3u8".to_string(), "/other.ts".to_string()]));
}

/// A known limit of HLS, measured so that it does not grow unnoticed: with the audio only in a
/// separate rendition, video and audio are read side by side, as every player does.
#[test]
fn hls_with_separate_audio_uses_at_most_two_transfers() {
    let _turn = alone();
    let separate_audio = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",DEFAULT=YES,URI=\"b.m3u8\"\n\
                          #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"a\"\na.m3u8\n";
    assert!(connections("master.m3u8", master_files(separate_audio, false), false, 7).1 <= 2);
}

/// A folder with a secret for a hostile stream to reach for, removed at the end.
struct Secret(PathBuf);

impl Secret {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tarsio-secret-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir)
    }

    fn file(&self, name: &str, content: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, content).expect("write");
        file_url(&path)
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SHARE: &str = "file://tarsio-test.invalid/share/secret";

/// What the control allows on top of the application list: the local file.
fn with_file(url: &str) -> [(&'static str, String); 1] {
    let allowed = whitelist_option(url).replace("%30%http", "%35%file,http");
    [("demuxer-lavf-o", allowed)]
}

#[test]
fn a_redirect_cannot_lead_to_a_local_file_or_share() {
    let _turn = alone();
    let secret = Secret::new("redirect");
    let local = secret.file("secret.ts", CLIP);
    for target in [local.as_str(), SHARE] {
        let redirect = format!("REDIRECT {target}").into_bytes();
        // the stream itself, and a segment of a playlist
        for (path, files) in [
            ("/moved.ts", vec![("/moved.ts", redirect.clone())]),
            ("/list.m3u8", vec![("/list.m3u8", hls("moved.ts")), ("/moved.ts", redirect.clone())]),
        ] {
            for live in [false, true] {
                let server = serve(files.clone(), false);
                let outcome = inspect(&format!("{}{path}", server.base), live, &[]);
                assert!(!outcome.video && outcome.audio_tracks == 0, "{path} -> {target}, live={live}");
                assert!(lock(&server.log).paths.iter().any(|p| p == "/moved.ts"), "the redirect was never asked for");
            }
        }
    }
}

#[test]
fn a_playlist_key_cannot_be_read_from_a_local_file_or_share() {
    let _turn = alone();
    // the clip, encrypted with AES-128 under the key 00..0f and a zero vector
    let encrypted = include_bytes!("../../tests/fixtures/clip-aes128.m2t").to_vec();
    let key: Vec<u8> = (0..16).collect();
    let secret = Secret::new("key");
    // named like media: the HLS demuxer refuses other extensions before it looks at the protocol
    let local = secret.file("key.ts", &key);
    let list = |uri: &str| {
        format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:8\n#EXT-X-KEY:METHOD=AES-128,URI=\"{uri}\",IV=0x{:032x}\n\
             #EXTINF:8,\nenc.ts\n#EXT-X-ENDLIST\n",
            0
        )
        .into_bytes()
    };
    let serve_list = |uri: &str| serve(vec![("/k.m3u8", list(uri)), ("/enc.ts", encrypted.clone())], false);

    let server = serve_list(&local);
    let url = format!("{}/k.m3u8", server.base);
    let control = inspect(&url, false, &with_file(&url));
    assert!(control.video, "the control must decrypt with the local key: {}", control.messages);
    for uri in [local.as_str(), &format!("{SHARE}.ts")] {
        for live in [false, true] {
            let server = serve_list(uri);
            let outcome = inspect(&format!("{}/k.m3u8", server.base), live, &[]);
            assert!(!outcome.video, "{uri} live={live}");
            assert!(outcome.messages.contains("not on whitelist"), "{uri} live={live}: {}", outcome.messages);
        }
    }
}

#[test]
fn an_audio_rendition_cannot_be_a_local_file_or_share() {
    let _turn = alone();
    let secret = Secret::new("media");
    let clip = secret.file("secret.ts", CLIP);
    let local = secret.file("audio.m3u8", &hls(&clip));
    let master = |uri: &str| {
        format!(
            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",DEFAULT=YES,URI=\"{uri}\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"a\"\nv.m3u8\n"
        )
        .into_bytes()
    };
    let serve_master = |uri: &str| {
        serve(vec![("/m.m3u8", master(uri)), ("/v.m3u8", hls("v.ts")), ("/v.ts", CLIP.to_vec())], false)
    };

    let server = serve_master(&local);
    let url = format!("{}/m.m3u8", server.base);
    let control = inspect(&url, false, &with_file(&url));
    assert_eq!(control.audio_tracks, 2, "the control must load the local rendition: {}", control.messages);
    // with an extension the HLS demuxer accepts, so that it gets as far as the protocol check
    for uri in [local.as_str(), &format!("{SHARE}.m3u8")] {
        for live in [false, true] {
            let server = serve_master(uri);
            let outcome = inspect(&format!("{}/m.m3u8", server.base), live, &[]);
            assert!(outcome.audio_tracks < 2, "{uri} live={live}: {}", outcome.messages);
            assert!(outcome.messages.contains("not on whitelist"), "{uri} live={live}: {}", outcome.messages);
        }
    }
}

/// A window that is never shown, on a thread that answers its messages, for libmpv to draw into.
fn hidden_window() -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, TranslateMessage, MSG, WS_POPUP,
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a system class name, NUL terminated; the loop only handles this thread's messages.
        unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                320,
                180,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            let _ = sender.send(window as isize);
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    });
    receiver.recv().expect("window")
}

/// The middle pixel of an 8 bit RGB(A) PNG as mpv writes screenshots.
fn middle_pixel(png: &[u8]) -> [u8; 3] {
    let (mut at, mut data, mut size, mut channels) = (8, Vec::new(), (0usize, 0usize), 3);
    while at + 8 <= png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().expect("length")) as usize;
        let body = &png[at + 8..at + 8 + length];
        match &png[at + 4..at + 8] {
            b"IHDR" => {
                let number = |i: usize| u32::from_be_bytes(body[i..i + 4].try_into().expect("size")) as usize;
                size = (number(0), number(4));
                assert_eq!(body[8], 8, "8 bit screenshot");
                channels = if body[9] == 6 { 4 } else { 3 };
            }
            b"IDAT" => data.extend_from_slice(body),
            _ => {}
        }
        at += length + 12;
    }
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&data[..]), &mut raw).expect("inflate");
    let stride = size.0 * channels;
    let mut previous = vec![0u8; stride];
    for (row, line) in raw.chunks(stride + 1).enumerate() {
        let (kind, mut current) = (line[0], line[1..].to_vec());
        for i in 0..stride {
            let left = if i >= channels { i32::from(current[i - channels]) } else { 0 };
            let up = i32::from(previous[i]);
            let corner = if i >= channels { i32::from(previous[i - channels]) } else { 0 };
            let predicted = match kind {
                0 => 0,
                1 => left,
                2 => up,
                3 => (left + up) / 2,
                _ => {
                    let guess = left + up - corner;
                    let (a, b, c) = ((guess - left).abs(), (guess - up).abs(), (guess - corner).abs());
                    if a <= b && a <= c { left } else if b <= c { up } else { corner }
                }
            };
            current[i] = current[i].wrapping_add(predicted as u8);
        }
        if row == size.1 / 2 {
            let i = size.0 / 2 * channels;
            return [current[i], current[i + 1], current[i + 2]];
        }
        previous = current;
    }
    panic!("no middle row");
}

#[test]
fn each_picture_filter_changes_the_pixels_as_its_matrix_says() {
    let _turn = alone();
    let mut settings = options(Some(hidden_window()));
    settings.extend(
        [("ao", "null"), ("pause", "yes"), ("osd-level", "0"), ("screenshot-high-bit-depth", "no")]
            .map(|(name, value)| (name, value.to_string())),
    );
    let mpv = Mpv::open(&mpv::library_candidates(&libmpv()), &settings).expect("libmpv");
    mpv.command(&["loadfile", "av://lavfi:color=c=0x80a040:size=320x180:rate=5,format=rgb24", "replace"]).expect("load");
    let folder = std::env::temp_dir().join(format!("tarsio-filter-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("folder");
    let shot = |name: &str| {
        let _ = mpv.command(&["change-list", "glsl-shaders", "clr", ""]);
        if let Some(shader) = crate::filters::shader_file(&folder, name) {
            mpv.command(&["change-list", "glsl-shaders", "append", &shader.to_string_lossy()]).expect("shader");
        }
        let file = folder.join(format!("{name}.png"));
        let until = Instant::now() + Duration::from_secs(20);
        // the first frames may not be there yet; a change of shaders needs a redraw
        loop {
            let settle = Instant::now() + Duration::from_millis(700);
            while Instant::now() < settle {
                mpv.wait(0.05);
            }
            if mpv.command(&["screenshot-to-file", &file.to_string_lossy(), "window"]).is_ok() {
                break;
            }
            assert!(Instant::now() < until, "no screenshot");
        }
        middle_pixel(&std::fs::read(&file).expect("png"))
    };
    let plain = shot("normal");
    let light = plain.map(|v| (f64::from(v) / 255.0).powf(2.2));
    for (name, matrix) in crate::filters::FILTERS {
        let got = shot(name);
        for channel in 0..3 {
            let mixed: f64 = (0..3).map(|i| matrix[channel * 3 + i] * light[i]).sum();
            let expected = mixed.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0;
            assert!(
                (f64::from(got[channel]) - expected).abs() <= 6.0,
                "{name}: {plain:?} became {got:?}, expected {expected:.0} in channel {channel}"
            );
        }
    }
    assert_eq!(shot("normal"), plain, "normal restores the picture");
    drop(mpv);
    let _ = std::fs::remove_dir_all(folder);
}

/// Plays `first` of a slow server, then asks for `second` the way the page does (`stop` as told),
/// and returns the most connections open at once and what was asked for.
fn switch(first: (&str, bool), second: (&str, bool), stop_between: bool) -> (usize, Vec<String>) {
    // long transfers: whatever is playing is still being downloaded when the switch happens
    let mut files = segments(vec![
        ("/a.m3u8", media_playlist(&SEGMENTS, true)),
        ("/b.m3u8", media_playlist(&SEGMENTS, true)),
        ("/c.m3u8", media_playlist(&SEGMENTS, false)),
        ("/master.m3u8", TWO_QUALITIES.as_bytes().to_vec()),
        ("/long.ts", CLIP.repeat(12)),
    ]);
    for (name, body) in &mut files {
        if name.starts_with("/s") {
            *body = CLIP.repeat(3);
        }
    }
    let server = serve(files, true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/{}", server.base, first.0), first.1);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    if stop_between {
        player.call("playerStop", &[]);
    }
    open(&player, 2, &format!("{}/{}", server.base, second.0), second.1);
    let playing = |e: &Value| e["g"].as_u64() >= Some(2) && e["t"] == "state" && e["v"] == "playing";
    assert!(wait_for(&events, playing), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_secs(2));
    player.shutdown();
    let log = lock(&server.log);
    eprintln!("{} -> {}: {} open, {:?}", first.0, second.0, log.concurrent, log.paths);
    (log.concurrent, log.paths.clone())
}

#[test]
fn switching_from_a_transport_stream_to_a_master_keeps_one_connection() {
    let _turn = alone();
    for stop_between in [false, true] {
        assert_eq!(switch(("long.ts", false), ("master.m3u8", false), stop_between).0, 1, "stop={stop_between}");
    }
}

#[test]
fn switching_from_hls_to_hls_keeps_one_connection() {
    let _turn = alone();
    for stop_between in [false, true] {
        assert_eq!(switch(("a.m3u8", true), ("b.m3u8", true), stop_between).0, 1, "live, stop={stop_between}");
        assert_eq!(switch(("c.m3u8", false), ("master.m3u8", false), stop_between).0, 1, "vod, stop={stop_between}");
    }
}

#[test]
fn going_from_a_preview_to_full_screen_keeps_one_connection() {
    let _turn = alone();
    // the page closes the preview and opens the same channel again
    for (address, live) in [("master.m3u8", true), ("a.m3u8", true), ("long.ts", true)] {
        assert_eq!(switch((address, live), (address, live), true).0, 1, "{address}");
    }
}

/// A master large enough to take seconds on the slow server.
fn slow_master(kib: usize) -> Vec<u8> {
    format!("{TWO_QUALITIES}# {}\n", "x".repeat(kib * 1024)).into_bytes()
}

#[test]
fn switching_or_stopping_cancels_the_master_download() {
    let _turn = alone();
    // about 6 seconds at the pace of the server
    let mut files = master_files("", false);
    files.retain(|(name, _)| *name != "/master.m3u8");
    files.push(("/master.m3u8", slow_master(400)));
    files.push(("/other.ts", CLIP.to_vec()));
    let server = serve(files, true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master.m3u8", server.base), false);
    std::thread::sleep(Duration::from_millis(700));
    let switched = Instant::now();
    open(&player, 2, &format!("{}/other.ts", server.base), false);
    while !lock(&server.log).paths.iter().any(|p| p == "/other.ts") {
        assert!(switched.elapsed() < Duration::from_secs(10), "{:?}", lock(&server.log).paths);
        std::thread::sleep(Duration::from_millis(20));
    }
    let waited = switched.elapsed();
    assert!(waited < Duration::from_secs(2), "the old download was not given up: {waited:?}");
    assert!(wait_for(&events, |e| e["g"] == 2 && e["v"] == "playing"));
    player.shutdown();
    assert_eq!(lock(&server.log).concurrent, 1);
}

#[test]
fn what_the_page_chooses_while_the_master_downloads_is_kept() {
    let _turn = alone();
    let mut files = master_files("", false);
    files.retain(|(name, _)| *name != "/master.m3u8");
    files.push(("/master.m3u8", slow_master(100)));
    let server = serve(files, true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master.m3u8", server.base), false);
    std::thread::sleep(Duration::from_millis(400));
    player.call("playerPause", &[]);
    player.call("playerFilter", &[json!("bw")]);
    player.call("changeSpeed", &[json!(0.5)]);
    player.call("playerSelectTrack", &[json!("audio"), json!(-1)]);
    assert!(wait_for(&events, state("paused")), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_millis(500));
    let mpv = player.current().expect("engine");
    assert!(mpv.flag("pause"), "the pause was undone");
    assert!(mpv.get("glsl-shaders").is_some_and(|s| s.contains("bw.glsl")), "{:?}", mpv.get("glsl-shaders"));
    assert_eq!(mpv.get("aid").as_deref(), Some("no"));
    assert_eq!(mpv.number("speed"), Some(1.5));
    assert!(!lock(&events).iter().any(|e| e["v"] == "playing"));
    drop(mpv);
    player.shutdown();
}

#[test]
fn a_page_that_opens_paused_stays_paused() {
    let _turn = alone();
    let server = serve(vec![("/a.ts", CLIP.to_vec())], false);
    let (player, events) = player(&SILENT);
    let options = json!({ "live": false, "startPaused": true }).to_string();
    player.call("playerOpen", &[json!(1), json!(format!("{}/a.ts", server.base)), json!(options)]);
    assert!(wait_for(&events, state("paused")), "{:?}", lock(&events));
    player.shutdown();
}

#[test]
fn nothing_is_open_in_mpv_when_the_master_is_downloaded() {
    let _turn = alone();
    let mut files = master_files(TWO_QUALITIES, true);
    files.push(("/long.ts", CLIP.repeat(12)));
    let server = serve(files, true);
    let (player, events, probe) = probed_player(&SILENT);
    open(&player, 1, &format!("{}/long.ts", server.base), true);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    for generation in 2..8 {
        open(&player, generation, &format!("{}/master.m3u8", server.base), true);
        let playing = move |e: &Value| e["g"].as_u64() == Some(generation) && e["v"] == "playing";
        assert!(wait_for(&events, playing), "{:?}", lock(&events));
    }
    player.shutdown();
    let seen = lock(&probe.open_paths);
    assert!(seen.len() >= 6, "{seen:?}");
    assert!(seen.iter().all(Option::is_none), "mpv still had a file open: {seen:?}");
}

#[test]
fn a_seek_asked_for_while_the_master_downloads_is_applied() {
    let _turn = alone();
    let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n# {}\n", "x".repeat(100 * 1024));
    let mut files = segments(vec![("/v.m3u8", media_playlist(&["/s0.ts"], false))]);
    files.push(("/master.m3u8", master.into_bytes()));
    let server = serve(files, true);
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master.m3u8", server.base), false);
    std::thread::sleep(Duration::from_millis(400));
    player.call("playerSeek", &[json!(5000)]);
    player.call("playerPause", &[]);
    assert!(wait_for(&events, state("paused")), "{:?}", lock(&events));
    std::thread::sleep(Duration::from_millis(500));
    let position = player.current().expect("engine").number("time-pos").unwrap_or(0.0);
    assert!(position >= 4.5, "the seek was lost: at {position} s");
    player.shutdown();
}

#[test]
fn the_page_can_keep_the_computer_awake_while_it_waits_to_reconnect() {
    let probe = Arc::new(Probe::default());
    let player = Player::new(Arc::new(Recorder(Arc::default(), Arc::clone(&probe))), libmpv());
    let player = Arc::new(player);
    player.call("playerStop", &[]);
    player.call("playerKeepAwake", &[json!(true)]);
    player.call("playerKeepAwake", &[json!(false)]);
    assert_eq!(*lock(&probe.awake), [false, true, false]);
}

#[test]
fn clipped_and_plain_video_rectangles_apply_without_reopening_the_stream() {
    let _turn = alone();
    let server = serve(vec![("/clip.ts", CLIP.repeat(12))], true);
    let (player, events, probe) = probed_player(&SILENT);
    open(&player, 1, &format!("{}/clip.ts", server.base), true);
    assert!(wait_for(&events, |e| e["t"] == "quality"), "{:?}", lock(&events));
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    assert_eq!(player.current().expect("engine").get("keepaspect").as_deref(), Some("no"));
    let requests_before = lock(&server.log).paths.len();

    player.call(
        "playerRectClipped",
        &[json!(0), json!(-150), json!(1600), json!(1200), json!(0), json!(0), json!(1600), json!(900), json!(1600)],
    );
    player.call(
        "playerRectClipped",
        &[json!(33), json!(50), json!(533), json!(300), json!(100), json!(50), json!(400), json!(300), json!(1280)],
    );
    player.call("playerRect", &[json!(0), json!(0), json!(1280), json!(720), json!(1280)]);
    std::thread::sleep(Duration::from_millis(200));

    let rects = lock(&probe.rects).clone();
    assert_eq!(
        rects,
        vec![
            (true, [0.0, -150.0, 1600.0, 1200.0, 0.0, 0.0, 1600.0, 900.0, 1600.0]),
            (true, [33.0, 50.0, 533.0, 300.0, 100.0, 50.0, 400.0, 300.0, 1280.0]),
            (false, [0.0, 0.0, 1280.0, 720.0, 0.0, 0.0, 1280.0, 720.0, 1280.0]),
        ]
    );
    let recorded_events = lock(&events).clone();
    assert_eq!(recorded_events.iter().filter(|e| e["t"] == "state" && e["v"] == "loading").count(), 1);
    assert!(!recorded_events.iter().any(|e| e["t"] == "error"), "{recorded_events:?}");
    drop(recorded_events);
    let log = lock(&server.log);
    assert_eq!(log.paths.len(), requests_before);
    assert_eq!(log.paths, vec!["/clip.ts"]);
    assert_eq!(log.concurrent, 1);
    drop(log);
    player.shutdown();
}

#[test]
fn quick_channel_change_during_on_load_hook_plays_latest_without_stalling() {
    let _turn = alone();
    let list = b"#EXTM3U\n#EXTINF:-1,a\none.ts\n#EXTINF:-1,b\ntwo.ts\n".to_vec();
    let server = serve(
        vec![("/list.m3u", list), ("/one.ts", CLIP.repeat(4)), ("/two.ts", CLIP.repeat(4))],
        true,
    );
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/list.m3u", server.base), true);
    let requested = Instant::now();
    while !lock(&server.log).paths.iter().any(|p| p == "/list.m3u") {
        assert!(requested.elapsed() < Duration::from_secs(10), "{:?}", lock(&server.log).paths);
        std::thread::sleep(Duration::from_millis(10));
    }
    open(&player, 2, &format!("{}/two.ts", server.base), true);
    assert!(
        wait_for(&events, |e| e["g"] == 2 && e["t"] == "state" && e["v"] == "playing"),
        "{:?}",
        lock(&events)
    );
    assert!(lock(&server.log).concurrent <= 1);
    player.shutdown();
}

#[test]
fn closing_while_an_item_is_opening_returns_promptly_without_hanging() {
    let _turn = alone();
    let server = serve(vec![("/clip.ts", CLIP.repeat(8))], true);
    let (player, _events) = player(&SILENT);
    open(&player, 1, &format!("{}/clip.ts", server.base), false);
    let requested = Instant::now();
    while !lock(&server.log).paths.iter().any(|p| p == "/clip.ts") {
        assert!(requested.elapsed() < Duration::from_secs(10), "{:?}", lock(&server.log).paths);
        std::thread::sleep(Duration::from_millis(10));
    }

    let done = Arc::new(AtomicBool::new(false));
    let marker = Arc::clone(&done);
    let closing = Arc::clone(&player);
    let handle = std::thread::spawn(move || {
        closing.shutdown();
        marker.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done.load(std::sync::atomic::Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "shutdown hung while item was opening");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = handle.join();
}

#[test]
fn live_hls_uses_one_connection_when_server_ignores_connection_close() {
    let _turn = alone();
    let server = serve_with(
        |path, hit| match path {
            "/a.m3u8" => {
                let list = format!(
                    "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{hit}\n\
                     #EXTINF:1,\n/s{hit}.ts\n#EXTINF:1,\n/s{}.ts\n",
                    hit + 1
                );
                Some(list.into_bytes())
            }
            p if p.starts_with("/s") && p.ends_with(".ts") => Some(CLIP.repeat(2)),
            _ => None,
        },
        false,
        true,
    );
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/a.m3u8", server.base), true);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    let started = Instant::now();
    while lock(&server.log).paths.iter().filter(|p| *p == "/a.m3u8").count() < 3 {
        assert!(started.elapsed() < Duration::from_secs(20), "timed out waiting for playlist reloads: {:?}", lock(&server.log).paths);
        std::thread::sleep(Duration::from_millis(50));
    }
    let stop_started = Instant::now();
    player.shutdown();
    assert!(
        stop_started.elapsed() < Duration::from_secs(2),
        "shutdown took {:?} on never-closing server",
        stop_started.elapsed()
    );
    let log = lock(&server.log);
    assert!(log.paths.iter().filter(|p| *p == "/a.m3u8").count() >= 3, "{:?}", log.paths);
    assert_eq!(log.concurrent, 1, "opened {} connections: {:?}", log.concurrent, log.paths);
    assert!(log.range_requests.iter().all(|(_, off)| *off == 0), "live HLS seeked: {:?}", log.range_requests);
}

/// Protects bounded `< 2 s` teardown in `playerStop` / `shutdown` and `concurrent == 1` across
/// preview-to-fullscreen switches when the server ignores `Connection: close`: covers mid-transfer
/// HLS (`a.m3u8`, `master.m3u8`), live TS (`long.ts`), and immediate socket release after `stop`
/// (unlike completed/errored curl responses, whose idle `CURLM` retirement is covered by
/// `ended_or_errored_curl_stream_closes_socket_within_two_seconds`).
#[test]
fn never_closing_server_keeps_one_connection_on_stop_and_preview_switches() {
    let _turn = alone();
    let server = serve_with(
        |path, _| match path {
            "/master.m3u8" => Some(TWO_QUALITIES.as_bytes().to_vec()),
            "/a.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            "/long.ts" => Some(CLIP.repeat(12)),
            p if p.starts_with("/s") && p.ends_with(".ts") => Some(CLIP.repeat(3)),
            _ => None,
        },
        true,
        true,
    );
    let (player, events) = player(&SILENT);
    for (gen, path) in [
        (1u64, "/a.m3u8"),
        (2, "/a.m3u8"),
        (3, "/master.m3u8"),
        (4, "/master.m3u8"),
        (5, "/long.ts"),
        (6, "/long.ts"),
    ] {
        open(&player, gen, &format!("{}{path}", server.base), true);
        let playing = move |e: &Value| e["g"].as_u64() == Some(gen) && e["v"] == "playing";
        assert!(wait_for(&events, playing), "gen={gen} path={path}: {:?}", lock(&events));
        let stop_t0 = Instant::now();
        player.call("playerStop", &[]);
        assert!(stop_t0.elapsed() < Duration::from_secs(2), "playerStop took {:?}", stop_t0.elapsed());
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let mut log = lock(&server.log);
            log.sockets.retain(|(_, s)| still_open(s));
            if log.sockets.is_empty() {
                break;
            }
            let left = log.sockets.len();
            drop(log);
            assert!(Instant::now() < deadline, "gen={gen} path={path}: {left} socket(s) still open 2s after playerStop");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let shutdown_t0 = Instant::now();
    player.shutdown();
    assert!(shutdown_t0.elapsed() < Duration::from_secs(2), "shutdown took {:?}", shutdown_t0.elapsed());
    let log = lock(&server.log);
    assert_eq!(log.concurrent, 1, "opened {} connections: {:?}", log.concurrent, log.paths);
    assert!(log.range_requests.iter().all(|(_, off)| *off == 0), "live seeked: {:?}", log.range_requests);
}

#[test]
fn never_closing_server_keeps_one_connection_on_channel_changes_and_retry() {
    let _turn = alone();
    let server = serve_with(
        |path, hit| match path {
            "/master.m3u8" => Some(TWO_QUALITIES.as_bytes().to_vec()),
            "/a.m3u8" | "/b.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            "/retry.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvar.m3u8\n".to_vec()),
            // hit 0: pre-read by hls_target; hit 1: mpv open refused (triggers retry); hit 2: retry plays
            "/var.m3u8" => if hit == 1 { None } else { Some(hls("/s0.ts")) },
            "/long.ts" => Some(CLIP.repeat(12)),
            p if p.starts_with("/s") && p.ends_with(".ts") => Some(CLIP.repeat(3)),
            _ => None,
        },
        true,
        true,
    );
    let (player, events) = player(&SILENT);
    for (gen, path) in [
        (1u64, "/a.m3u8"),
        (2, "/b.m3u8"),
        (3, "/long.ts"),
        (4, "/master.m3u8"),
        (5, "/retry.m3u8"),
    ] {
        open(&player, gen, &format!("{}{path}", server.base), true);
        let playing = move |e: &Value| e["g"].as_u64() == Some(gen) && e["v"] == "playing";
        assert!(wait_for(&events, playing), "gen={gen} path={path}: {:?}", lock(&events));
        if gen == 1 {
            assert_eq!(player.call("changeVolume", &[json!(-35)]), json!({ "muted": false, "volume": 65.0 }));
            assert_eq!(player.call("toggleMute", &[]), json!({ "muted": true, "volume": 65.0 }));
        }
    }
    // open failing stream -> error -> reopen another stream cleanly
    open(&player, 6, &format!("{}/missing.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 6 && e["t"] == "error"), "{:?}", lock(&events));
    open(&player, 7, &format!("{}/a.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 7 && e["v"] == "playing"), "{:?}", lock(&events));
    assert_eq!(player.call("volumeState", &[]), json!({ "volume": 65.0 }));
    assert!(player.current().expect("engine").flag("mute"), "mute state lost after mpv recreate");

    let shutdown_t0 = Instant::now();
    player.shutdown();
    assert!(shutdown_t0.elapsed() < Duration::from_secs(2), "shutdown took {:?}", shutdown_t0.elapsed());
    let log = lock(&server.log);
    assert_eq!(log.concurrent, 1, "opened {} connections: {:?}", log.concurrent, log.paths);
    assert!(log.range_requests.iter().all(|(_, off)| *off == 0), "live seeked: {:?}", log.range_requests);
}

#[test]
fn live_hls_with_curl_follows_redirects_and_sends_headers() {
    let _turn = alone();
    let abs_base = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let abs_base_cb = Arc::clone(&abs_base);
    let server2 = serve_with(
        move |path, _| {
            let base = lock(&abs_base_cb).clone();
            match path {
                "/dest.m3u8" => Some(
                    format!(
                        "SET_COOKIE sid=abc123; Path=/\n\
                         #EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
                         #EXTINF:1,\nrel.ts\n#EXTINF:1,\n{base}/abs.ts\n"
                    )
                    .into_bytes(),
                ),
                "/rel.ts" => Some(b"REDIRECT /real_rel.ts".to_vec()),
                "/real_rel.ts" | "/abs.ts" => Some(CLIP.repeat(2)),
                _ => None,
            }
        },
        false,
        true,
    );
    *lock(&abs_base) = server2.base.clone();
    let server1_target = format!("{}/dest.m3u8", server2.base);
    let server1 = serve_with(
        move |path, _| match path {
            "/entry301.m3u8" => Some(format!("PERM_REDIRECT {server1_target}").into_bytes()),
            "/entry302.m3u8" => Some(format!("REDIRECT {server1_target}").into_bytes()),
            _ => None,
        },
        false,
        true,
    );

    let (player, events) = player(&[
        ("vo", "null"),
        ("ao", "null"),
        ("http-header-fields", "X-Tarsio-Test: ok-42,Cookie: sid=today"),
    ]);
    for (gen, path) in [(1u64, "/entry301.m3u8"), (2, "/entry302.m3u8")] {
        let opts = json!({ "live": true, "userAgent": "CustomTarsio/9.9" }).to_string();
        player.call("playerOpen", &[json!(gen), json!(format!("{}{path}", server1.base)), json!(opts)]);
        let playing = move |e: &Value| e["g"].as_u64() == Some(gen) && e["v"] == "playing";
        assert!(wait_for(&events, playing), "gen={gen}: {:?}", lock(&events));
    }
    let until = Instant::now() + Duration::from_secs(10);
    while !lock(&server2.log).paths.iter().any(|p| p == "/abs.ts") {
        assert!(Instant::now() < until, "never reached /abs.ts: {:?}", lock(&server2.log).paths);
        std::thread::sleep(Duration::from_millis(20));
    }
    player.shutdown();

    let log1 = lock(&server1.log);
    let log2 = lock(&server2.log);
    assert!(log1.user_agents.iter().all(|ua| ua == "CustomTarsio/9.9"), "{:?}", log1.user_agents);
    assert!(log2.user_agents.iter().all(|ua| ua == "CustomTarsio/9.9"), "{:?}", log2.user_agents);
    assert!(!log2.custom_headers.is_empty(), "custom headers not sent");
    assert!(log2.custom_headers.iter().all(|h| h == "ok-42"), "{:?}", log2.custom_headers);
    assert!(log2.paths.iter().any(|p| p == "/real_rel.ts"), "{:?}", log2.paths);
    assert!(log2.paths.iter().any(|p| p == "/abs.ts"), "{:?}", log2.paths);
    assert!(log2.range_requests.iter().all(|(_, off)| *off == 0), "live seeked: {:?}", log2.range_requests);
    assert!(log2.cookies.iter().any(|c| c == "sid=today"), "Cookie header not forwarded by curl: {:?}", log2.cookies);
}

#[test]
fn live_hls_with_curl_fetches_aes128_key_and_handles_drop_and_timeout() {
    let _turn = alone();
    let encrypted = include_bytes!("../../tests/fixtures/clip-aes128.m2t").to_vec();
    let key: Vec<u8> = (0..16).collect();
    let playlist = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"/key.ts\",IV=0x{:032x}\n\
         #EXTINF:1,\n/enc.ts\n#EXTINF:1,\n/enc.ts\n",
        0
    )
    .into_bytes();
    let drop_seg: Vec<u8> = [b"DROP ".as_slice(), &CLIP[..2048]].concat();
    let server = serve_with(
        move |path, hit| match path {
            "/aes.m3u8" => Some(playlist.clone()),
            "/key.ts" => Some(key.clone()),
            "/enc.ts" => Some(encrypted.clone()),
            "/drop.m3u8" => Some(media_playlist(&["drop_seg.ts", "s1.ts", "s2.ts"], true)),
            "/drop_seg.ts" => Some(drop_seg.clone()),
            "/retry_master.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvar_retry.m3u8\n".to_vec()),
            "/var_retry.m3u8" => {
                if hit == 1 {
                    Some(b"STATUS 403".to_vec())
                } else {
                    Some(media_playlist(&SEGMENTS, true))
                }
            }
            "/s0.ts" | "/s1.ts" | "/s2.ts" => Some(CLIP.repeat(2)),
            "/stall_master.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvar_stall.m3u8\n".to_vec()),
            "/var_stall.m3u8" => Some(b"STALL".to_vec()),
            _ => None,
        },
        false,
        true,
    );

    let (player, events) = player(&[("vo", "null"), ("ao", "null"), ("network-timeout", "1")]);
    // 1. AES-128 key fetch on live HLS
    open(&player, 1, &format!("{}/aes.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 1 && e["v"] == "playing"), "{:?}", lock(&events));
    assert!(lock(&server.log).paths.iter().any(|p| p == "/key.ts"), "{:?}", lock(&server.log).paths);

    // 2. Drop in the middle of a live HLS segment with curl -> recovers/finishes cleanly without hanging
    open(&player, 2, &format!("{}/drop.m3u8", server.base), true);
    assert!(
        wait_for(&events, |e| e["g"] == 2 && (e["v"] == "playing" || e["t"] == "error")),
        "{:?}",
        lock(&events)
    );

    // 3. App retry from variant refusal (403 -> master -> variant -> playing) with curl on
    open(&player, 3, &format!("{}/retry_master.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 3 && e["v"] == "playing"), "{:?}", lock(&events));

    // 4. Stalled server (accepts TCP, withholds HTTP reply for 6s -> reports error cleanly; also stops promptly if interrupted)
    let stall_t0 = Instant::now();
    open(&player, 4, &format!("{}/stall_master.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 4 && e["t"] == "error"), "{:?}", lock(&events));
    assert!(stall_t0.elapsed() < Duration::from_secs(8), "stalled stream took {:?}", stall_t0.elapsed());

    open(&player, 5, &format!("{}/stall_master.m3u8", server.base), true);
    let until = Instant::now() + Duration::from_secs(10);
    while lock(&server.log).paths.iter().filter(|p| *p == "/var_stall.m3u8").count() < 2 {
        assert!(Instant::now() < until, "second stall never arrived: {:?}", lock(&server.log).paths);
        std::thread::sleep(Duration::from_millis(20));
    }
    let stop_t0 = Instant::now();
    player.shutdown();
    assert!(stop_t0.elapsed() < Duration::from_secs(2), "shutdown while stalled took {:?}", stop_t0.elapsed());
}

#[test]
fn live_hls_with_curl_preserves_http_error_classes() {
    let _turn = alone();
    let server = serve_with(
        |path, hit| match path {
            "/e401.m3u8" | "/v401.m3u8" => Some(b"STATUS 401".to_vec()),
            "/e403.m3u8" | "/v403.m3u8" => Some(b"STATUS 403".to_vec()),
            "/e404.m3u8" | "/v404.m3u8" => Some(b"STATUS 404".to_vec()),
            "/e503.m3u8" | "/v503.m3u8" => Some(b"STATUS 503".to_vec()),
            "/m401.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv401.m3u8\n".to_vec()),
            "/m403.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv403.m3u8\n".to_vec()),
            "/m404.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv404.m3u8\n".to_vec()),
            "/m503.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv503.m3u8\n".to_vec()),
            "/mc401.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvc401.m3u8\n".to_vec()),
            "/mc403.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvc403.m3u8\n".to_vec()),
            "/mc404.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvc404.m3u8\n".to_vec()),
            "/mc503.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvc503.m3u8\n".to_vec()),
            "/vc401.m3u8" => Some(if hit == 0 { media_playlist(&SEGMENTS, true) } else { b"STATUS 401".to_vec() }),
            "/vc403.m3u8" => Some(if hit == 0 { media_playlist(&SEGMENTS, true) } else { b"STATUS 403".to_vec() }),
            "/vc404.m3u8" => Some(if hit == 0 { media_playlist(&SEGMENTS, true) } else { b"STATUS 404".to_vec() }),
            "/vc503.m3u8" => Some(if hit == 0 { media_playlist(&SEGMENTS, true) } else { b"STATUS 503".to_vec() }),
            _ => None,
        },
        false,
        true,
    );
    let (player, events) = player(&SILENT);
    let mut gen = 1u64;
    for prefix in ["e", "m", "mc"] {
        for code in [401, 403, 404, 503] {
            let g = gen;
            gen += 1;
            open(&player, g, &format!("{}/{prefix}{code}.m3u8", server.base), true);
            assert!(
                wait_for(&events, |e| e["g"] == g && e["t"] == "error"),
                "{prefix}{code}: {:?}",
                lock(&events)
            );
            let msg = lock(&events)
                .iter()
                .find(|e| e["g"] == g && e["t"] == "error")
                .and_then(|e| e["msg"].as_str())
                .unwrap_or("")
                .to_string();
            assert!(msg.contains(&format!("HTTP {code}")), "{prefix}{code}, msg={msg:?}");
        }
    }
    player.shutdown();
}

#[test]
fn changing_volume_during_curl_channel_changes_does_not_deadlock() {
    let _turn = alone();
    let server = serve_with(
        |path, _| match path {
            "/a.m3u8" | "/b.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            p if p.starts_with("/s") && p.ends_with(".ts") => Some(CLIP.repeat(2)),
            _ => None,
        },
        false,
        true,
    );
    let (player, events) = player(&SILENT);
    let stop_vol = Arc::new(AtomicBool::new(false));
    let completed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));

    let p_vol = Arc::clone(&player);
    let stop_v = Arc::clone(&stop_vol);
    let vol_thread = std::thread::spawn(move || {
        let mut step = 0usize;
        while !stop_v.load(std::sync::atomic::Ordering::SeqCst) {
            let delta = if step.is_multiple_of(2) { -5 } else { 5 };
            p_vol.call("changeVolume", &[json!(delta)]);
            if step.is_multiple_of(3) {
                p_vol.call("toggleMute", &[]);
            }
            p_vol.call("volumeState", &[]);
            step += 1;
            std::thread::sleep(Duration::from_millis(33));
        }
    });

    let p_open = Arc::clone(&player);
    let ev_open = Arc::clone(&events);
    let base = server.base.clone();
    let comp_w = Arc::clone(&completed);
    let done_w = Arc::clone(&done);
    let open_thread = std::thread::spawn(move || {
        for gen in 1u64..=15 {
            let path = if gen % 2 == 1 { "/a.m3u8" } else { "/b.m3u8" };
            open(&p_open, gen, &format!("{base}{path}"), true);
            assert!(
                wait_for(&ev_open, |e| e["g"] == gen && e["v"] == "playing"),
                "gen={gen}: {:?}",
                lock(&ev_open)
            );
            comp_w.store(gen as usize, std::sync::atomic::Ordering::SeqCst);
        }
        done_w.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    let deadline = Instant::now() + Duration::from_secs(25);
    while !done.load(std::sync::atomic::Ordering::SeqCst) {
        if Instant::now() >= deadline {
            stop_vol.store(true, std::sync::atomic::Ordering::SeqCst);
            panic!(
                "deadlock between volume calls and engine() during 15 curl channel changes (stuck at {}/15)",
                completed.load(std::sync::atomic::Ordering::SeqCst)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    stop_vol.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = open_thread.join();
    let _ = vol_thread.join();
    player.shutdown();
}

#[test]
fn live_hls_redirect_across_hosts_keeps_one_connection_across_all_servers() {
    let _turn = alone();
    let shared = Arc::new(Mutex::new(Log::default()));

    // Third server: hosts segments/keys separately from the playlist server.
    let cdn = serve_shared(
        Arc::clone(&shared),
        |path, _| match path {
            "/seg0.ts" | "/seg1.ts" => Some(CLIP.repeat(3)),
            _ => None,
        },
        true,
        false,
    );
    let cdn_base = cdn.base.clone();

    // Second server: stream server (target of panel 302s, single-use tokens).
    let stream = serve_shared(
        Arc::clone(&shared),
        move |path, hit| match path {
            "/live.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            "/master.m3u8" => Some(TWO_QUALITIES.as_bytes().to_vec()),
            "/a.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            "/once_0.m3u8" => {
                if hit == 0 {
                    Some(media_playlist(&SEGMENTS, true))
                } else {
                    Some(b"STATUS 403".to_vec())
                }
            }
            "/once_1.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            p if p.starts_with("/s") && p.ends_with(".ts") => Some(CLIP.repeat(3)),
            _ => None,
        },
        true,
        false,
    );
    let stream_base = stream.base.clone();

    // First server: panel (issues 302 redirects and split-origin media playlists).
    let panel_stream = stream_base.clone();
    let panel_cdn = cdn_base.clone();
    let panel = serve_shared(
        Arc::clone(&shared),
        move |path, hit| match path {
            "/redir_media.m3u8" => Some(format!("REDIRECT {panel_stream}/live.m3u8").into_bytes()),
            "/redir_master.m3u8" => Some(format!("REDIRECT {panel_stream}/master.m3u8").into_bytes()),
            "/split.m3u8" => Some(
                format!(
                    "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
                     #EXTINF:1,\n{panel_cdn}/seg0.ts\n#EXTINF:1,\n{panel_cdn}/seg1.ts\n"
                )
                .into_bytes(),
            ),
            "/token.m3u8" => {
                let n = if hit == 0 { 0 } else { 1 };
                Some(format!("REDIRECT {panel_stream}/once_{n}.m3u8").into_bytes())
            }
            _ => None,
        },
        true,
        false,
    );

    let (player, events) = player(&SILENT);
    for (gen, path) in [
        (1u64, "/redir_media.m3u8"),
        (2, "/redir_master.m3u8"),
        (3, "/split.m3u8"),
        (4, "/token.m3u8"),
    ] {
        open(&player, gen, &format!("{}{path}", panel.base), true);
        let playing = move |e: &Value| e["g"].as_u64() == Some(gen) && e["v"] == "playing";
        assert!(wait_for(&events, playing), "gen={gen} path={path}: {:?}", lock(&events));
    }
    player.shutdown();

    let log = lock(&shared);
    assert!(log.paths.iter().any(|p| p == "/seg0.ts"), "{:?}", log.paths);
    assert!(log.paths.iter().any(|p| p == "/once_1.m3u8"), "{:?}", log.paths);
    assert_eq!(log.concurrent, 1, "opened {} sockets across panel+stream+cdn: {:?}", log.concurrent, log.paths);

    // Item 2d: when hls_variant cannot read the playlist (e.g. 403 behind 302), player keeps
    // curl-enabled=no so FFmpeg closes the panel 302 socket before reaching the stream host.
    let shared_unreadable = Arc::new(Mutex::new(Log::default()));
    let stream_unreadable = serve_shared(
        Arc::clone(&shared_unreadable),
        |path, _| match path {
            "/gone.m3u8" => Some(b"STATUS 403".to_vec()),
            _ => None,
        },
        false,
        false,
    );
    let stream_u_base = stream_unreadable.base.clone();
    let panel_unreadable = serve_shared(
        Arc::clone(&shared_unreadable),
        move |path, _| match path {
            "/bad.m3u8" => Some(format!("REDIRECT {stream_u_base}/gone.m3u8").into_bytes()),
            _ => None,
        },
        false,
        false,
    );
    let (player2, events2) = super::engine_tests::player(&SILENT);
    open(&player2, 1, &format!("{}/bad.m3u8", panel_unreadable.base), true);
    assert!(wait_for(&events2, |e| e["g"] == 1 && e["t"] == "error"), "{:?}", lock(&events2));
    assert_eq!(player2.current().expect("engine").get("curl-enabled").as_deref(), Some("no"));
    player2.shutdown();
    assert_eq!(lock(&shared_unreadable).concurrent, 1);
}

#[test]
fn ended_or_errored_curl_stream_closes_socket_within_two_seconds() {
    let _turn = alone();
    let server = serve_with(
        |path, _| match path {
            "/m404.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv404.m3u8\n".to_vec()),
            "/v404.m3u8" => Some(b"STATUS 404".to_vec()),
            "/m403.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv403.m3u8\n".to_vec()),
            "/v403.m3u8" => Some(b"STATUS 403".to_vec()),
            "/vod.m3u8" => Some(hls("/seg_vod.ts")),
            "/seg_vod.ts" | "/live_ok.ts" => Some(CLIP.repeat(2)),
            "/live_ok.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            p if p.starts_with("/s") && p.ends_with(".ts") => Some(CLIP.repeat(2)),
            _ => None,
        },
        false,
        true,
    );

    let (player, events) = player(&SILENT);
    let wait_closed = |label: &str| {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let mut log = lock(&server.log);
            log.sockets.retain(|(_, s)| still_open(s));
            if log.sockets.is_empty() {
                break;
            }
            let left = log.sockets.len();
            drop(log);
            assert!(Instant::now() < deadline, "{label}: {left} socket(s) stayed open past 2s");
            std::thread::sleep(Duration::from_millis(25));
        }
    };

    // 1. Direct error on curl stream (HTTP 404) -> error message preserved and socket closed within 2s
    open(&player, 1, &format!("{}/m404.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 1 && e["t"] == "error"), "{:?}", lock(&events));
    let err1 = lock(&events)
        .iter()
        .find(|e| e["g"] == 1 && e["t"] == "error")
        .and_then(|e| e["msg"].as_str())
        .unwrap_or("")
        .to_string();
    assert!(err1.contains("HTTP 404"), "{err1:?}");
    wait_closed("after 404 error");

    // 2. Refused variant (HTTP 403 -> one-time fallback -> HTTP 403) -> retries once, reports 403, closes socket
    open(&player, 2, &format!("{}/m403.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 2 && e["t"] == "error"), "{:?}", lock(&events));
    let m403_hits = lock(&server.log).paths.iter().filter(|p| *p == "/m403.m3u8").count();
    assert!(m403_hits >= 2, "expected one-time fallback to /m403.m3u8: {:?}", lock(&server.log).paths);
    let err2 = lock(&events)
        .iter()
        .find(|e| e["g"] == 2 && e["t"] == "error")
        .and_then(|e| e["msg"].as_str())
        .unwrap_or("")
        .to_string();
    assert!(err2.contains("HTTP 403"), "{err2:?}");
    wait_closed("after 403 retry error");

    // 3. Normal end on curl stream (VOD HLS) -> emits ended cleanly and closes socket within 2s
    open(&player, 3, &format!("{}/vod.m3u8", server.base), false);
    assert!(wait_for(&events, |e| e["g"] == 3 && e["v"] == "ended"), "{:?}", lock(&events));
    assert!(lock(&events).iter().any(|e| e["g"] == 3 && e["t"] == "time"), "{:?}", lock(&events));
    wait_closed("after normal end");

    // 4. Reconnection afterwards works normally
    open(&player, 4, &format!("{}/live_ok.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 4 && e["v"] == "playing"), "{:?}", lock(&events));
    player.shutdown();
}

#[test]
fn without_libcurl_property_player_does_not_recreate_mpv_instance() {
    let _turn = alone();
    let server = serve(
        vec![
            ("/a.m3u8", media_playlist(&SEGMENTS, true)),
            ("/b.m3u8", media_playlist(&SEGMENTS, true)),
            ("/s0.ts", CLIP.repeat(2)),
            ("/s1.ts", CLIP.repeat(2)),
            ("/s2.ts", CLIP.repeat(2)),
        ],
        false,
    );
    let events = Arc::new(Mutex::new(Vec::new()));
    let probe = Arc::new(Probe::default());
    let mut inner = Player::new(Arc::new(Recorder(Arc::clone(&events), Arc::clone(&probe))), libmpv());
    inner.overrides = SILENT.map(|(k, v)| (k, v.to_string())).to_vec();
    inner.curl_option = "no-such-curl-enabled";
    let player = Arc::new(inner);

    open(&player, 1, &format!("{}/a.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 1 && e["v"] == "playing"), "{:?}", lock(&events));
    let first = player.current().expect("first mpv instance");
    assert!(!first.try_set("no-such-curl-enabled", "yes"));
    assert!(first.try_set("curl-enabled", "yes"));

    open(&player, 2, &format!("{}/b.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 2 && e["v"] == "playing"), "{:?}", lock(&events));
    let second = player.current().expect("second mpv instance");
    assert!(Arc::ptr_eq(&first, &second), "mpv instance was recreated even though libcurl was absent");
    assert!(!player.curl_used.load(Ordering::SeqCst), "curl_used must stay false without libcurl");
    player.shutdown();
}

#[test]
fn live_hls_master_variant_redirect_or_split_segments_keeps_one_connection() {
    let _turn = alone();
    let shared = Arc::new(Mutex::new(Log::default()));

    let cdn = serve_shared(
        Arc::clone(&shared),
        |path, _| match path {
            "/c0.ts" | "/c1.ts" => Some(CLIP.repeat(3)),
            _ => None,
        },
        true,
        false,
    );
    let edge = serve_shared(
        Arc::clone(&shared),
        |path, _| match path {
            "/edge_var.m3u8" => Some(media_playlist(&["/e0.ts", "/e1.ts"], true)),
            "/e0.ts" | "/e1.ts" => Some(CLIP.repeat(3)),
            _ => None,
        },
        true,
        false,
    );
    let cdn_base = cdn.base.clone();
    let edge_base = edge.base.clone();
    let panel = serve_shared(
        Arc::clone(&shared),
        move |path, _| match path {
            "/m_split.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvar_split.m3u8\n".to_vec()),
            "/var_split.m3u8" => Some(
                format!(
                    "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
                     #EXTINF:1,\n{cdn_base}/c0.ts\n#EXTINF:1,\n{cdn_base}/c1.ts\n"
                )
                .into_bytes(),
            ),
            "/m_redir_var.m3u8" => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvar_redir.m3u8\n".to_vec()),
            "/var_redir.m3u8" => Some(format!("REDIRECT {edge_base}/edge_var.m3u8").into_bytes()),
            _ => None,
        },
        true,
        false,
    );

    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/m_split.m3u8", panel.base), true);
    assert!(wait_for(&events, |e| e["g"] == 1 && e["v"] == "playing"), "{:?}", lock(&events));

    open(&player, 2, &format!("{}/m_redir_var.m3u8", panel.base), true);
    assert!(wait_for(&events, |e| e["g"] == 2 && e["v"] == "playing"), "{:?}", lock(&events));
    player.shutdown();

    let log = lock(&shared);
    assert!(log.paths.iter().any(|p| p == "/c0.ts"), "{:?}", log.paths);
    assert!(log.paths.iter().any(|p| p == "/edge_var.m3u8"), "{:?}", log.paths);
    assert_eq!(log.concurrent, 1, "opened {} connections across panel+edge+cdn: {:?}", log.concurrent, log.paths);
}

#[test]
fn live_hls_master_with_subtitles_and_split_segments_keeps_one_connection() {
    let _turn = alone();
    let shared = Arc::new(Mutex::new(Log::default()));

    let cdn = serve_shared(
        Arc::clone(&shared),
        |path, _| match path {
            "/v0.ts" | "/v1.ts" => Some(CLIP.repeat(2)),
            "/sub0.vtt" => Some(b"WEBVTT\n\n00:00:00.000 --> 00:00:05.000\noi\n".to_vec()),
            _ => None,
        },
        true,
        false,
    );
    let cdn_base = cdn.base.clone();
    let panel = serve_shared(
        Arc::clone(&shared),
        move |path, _| match path {
            "/master_sub.m3u8" => Some(
                b"#EXTM3U\n\
                  #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"pt\",LANGUAGE=\"pt\",DEFAULT=YES,URI=\"sub.m3u8\"\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=1000000,SUBTITLES=\"subs\"\nvideo.m3u8\n"
                    .to_vec(),
            ),
            "/video.m3u8" => Some(
                format!(
                    "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
                     #EXTINF:1,\n{cdn_base}/v0.ts\n#EXTINF:1,\n{cdn_base}/v1.ts\n"
                )
                .into_bytes(),
            ),
            "/sub.m3u8" => Some(
                format!(
                    "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
                     #EXTINF:1,\n{cdn_base}/sub0.vtt\n"
                )
                .into_bytes(),
            ),
            _ => None,
        },
        false,
        false,
    );

    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master_sub.m3u8", panel.base), true);
    assert!(wait_for(&events, |e| e["g"] == 1 && e["v"] == "playing"), "{:?}", lock(&events));
    player.shutdown();

    let log = lock(&shared);
    assert!(log.paths.iter().any(|p| p == "/v0.ts"), "{:?}", log.paths);
    assert_eq!(log.concurrent, 1, "opened {} connections across panel+cdn: {:?}", log.concurrent, log.paths);
    assert!(
        log.paths
            .iter()
            .all(|path| path != "/sub.m3u8" && path != "/sub0.vtt"),
        "separate subtitle rendition was requested: {:?}",
        log.paths
    );
}

fn subtitle_master(variant: &str, separate_audio: bool) -> Vec<u8> {
    let audio = if separate_audio {
        "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"Audio\",DEFAULT=YES,URI=\"audio.m3u8\"\n"
    } else {
        ""
    };
    let group = if separate_audio {
        ",AUDIO=\"audio\""
    } else {
        ""
    };
    format!(
        "#EXTM3U\n{audio}\
         #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"Text\",DEFAULT=YES,URI=\"sub.m3u8\"\n\
         #EXT-X-STREAM-INF:BANDWIDTH=1000000,SUBTITLES=\"subs\"{group}\n{variant}\n"
    )
    .into_bytes()
}

#[test]
fn live_hls_separate_audio_and_subtitles_keeps_playing() {
    let _turn = alone();
    let server = serve_with(
        |path, _| match path {
            "/master.m3u8" => Some(subtitle_master("video.m3u8", true)),
            "/audio.m3u8" | "/video.m3u8" => Some(media_playlist(&SEGMENTS, true)),
            "/sub.m3u8" => Some(media_playlist(&["/sub.vtt"], true)),
            "/sub.vtt" => Some(b"WEBVTT\n\n00:00:00.000 --> 00:00:05.000\nText\n".to_vec()),
            "/s0.ts" | "/s1.ts" | "/s2.ts" => Some(CLIP.repeat(2)),
            _ => None,
        },
        false,
        false,
    );
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/master.m3u8", server.base), true);
    assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
    player.shutdown();
    let log = lock(&server.log);
    assert!(
        log.paths.iter().any(|path| path == "/audio.m3u8"),
        "{:?}",
        log.paths
    );
}

#[test]
fn live_hls_subtitles_with_single_use_redirect_master_or_variant() {
    let _turn = alone();
    let server = serve_with(
        |path, hit| match (path, hit) {
            ("/redirect.m3u8", _) => Some(b"REDIRECT /master_once.m3u8".to_vec()),
            ("/master_once.m3u8", 0) => Some(subtitle_master("video.m3u8", false)),
            ("/retry.m3u8", 0) => Some(subtitle_master("token.m3u8?token=old", false)),
            ("/retry.m3u8", 1) => Some(subtitle_master("token.m3u8?token=new", false)),
            ("/video.m3u8", _) | ("/token.m3u8?token=old" | "/token.m3u8?token=new", 0) => {
                Some(media_playlist(&SEGMENTS, true))
            }
            ("/s0.ts" | "/s1.ts" | "/s2.ts", _) => Some(CLIP.repeat(2)),
            _ => Some(b"STATUS 403".to_vec()),
        },
        false,
        false,
    );
    let (player, events) = player(&SILENT);
    for (generation, path) in [(1, "redirect.m3u8"), (2, "retry.m3u8")] {
        open(
            &player,
            generation,
            &format!("{}/{path}", server.base),
            true,
        );
        assert!(
            wait_for(&events, |event| event["g"] == generation
                && event["v"] == "playing"),
            "{:?}",
            lock(&events)
        );
    }
    player.shutdown();
    let log = lock(&server.log);
    let hits = |path: &str| log.paths.iter().filter(|p| p.as_str() == path).count();
    assert_eq!(hits("/master_once.m3u8"), 1, "{:?}", log.paths);
    assert_eq!(hits("/retry.m3u8"), 2, "{:?}", log.paths);
    assert_eq!(hits("/token.m3u8?token=old"), 2, "{:?}", log.paths);
    assert_eq!(hits("/token.m3u8?token=new"), 1, "{:?}", log.paths);
    assert_eq!(hits("/sub.m3u8"), 0, "{:?}", log.paths);
    assert_eq!(log.concurrent, 1, "{:?}", log.paths);
}

#[test]
fn live_hls_subtitles_preserves_master_403_and_cancels_recovery() {
    let _turn = alone();
    let server = serve_with(
        |path, hit| match (path, hit) {
            ("/retry_status.m3u8", 0) => Some(subtitle_master("missing.m3u8", false)),
            ("/missing.m3u8", _) => Some(b"STATUS 404".to_vec()),
            ("/recover.m3u8", 0) => Some(subtitle_master("spent.m3u8", false)),
            ("/recover.m3u8", _) => Some(b"STALL".to_vec()),
            ("/spent.m3u8", 0) | ("/next.m3u8", _) => Some(media_playlist(&SEGMENTS, true)),
            ("/s0.ts" | "/s1.ts" | "/s2.ts", _) => Some(CLIP.repeat(2)),
            _ => Some(b"STATUS 403".to_vec()),
        },
        false,
        false,
    );
    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/denied.m3u8", server.base), true);
    assert!(
        wait_for(&events, |event| {
            event["g"] == 1
                && event["t"] == "error"
                && event["msg"]
                    .as_str()
                    .is_some_and(|msg| msg.contains("HTTP 403"))
        }),
        "{:?}",
        lock(&events)
    );
    open(
        &player,
        2,
        &format!("{}/retry_status.m3u8", server.base),
        true,
    );
    assert!(
        wait_for(&events, |event| {
            event["g"] == 2
                && event["t"] == "error"
                && event["msg"]
                    .as_str()
                    .is_some_and(|msg| msg.contains("HTTP 403"))
        }),
        "{:?}",
        lock(&events)
    );
    open(&player, 3, &format!("{}/recover.m3u8", server.base), true);
    let deadline = Instant::now() + Duration::from_secs(15);
    while lock(&server.log)
        .paths
        .iter()
        .filter(|p| *p == "/recover.m3u8")
        .count()
        < 2
    {
        assert!(
            Instant::now() < deadline,
            "recovery never read the original master again"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    open(&player, 4, &format!("{}/next.m3u8", server.base), true);
    assert!(
        wait_for(&events, |event| event["g"] == 4 && event["v"] == "playing"),
        "{:?}",
        lock(&events)
    );
    player.shutdown();
    assert!(!lock(&events)
        .iter()
        .any(|event| event["g"] == 3 && event["t"] == "error"));
    let log = lock(&server.log);
    assert_eq!(log.concurrent, 1, "{:?}", log.paths);
    assert_eq!(
        log.paths
            .iter()
            .filter(|p| *p == "/retry_status.m3u8")
            .count(),
        2
    );
}

#[test]
fn live_hls_subtitles_recovers_with_the_next_variant_once() {
    let _turn = alone();
    for lower_works in [true, false] {
        let server = serve_with(
            move |path, hit| {
                match (path, hit) {
                ("/master.m3u8", _) => Some(
                    format!(
                        "#EXTM3U\n\
                         #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"Text\",URI=\"sub.m3u8\"\n\
                         #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1920x1080,SUBTITLES=\"subs\"\n\
                         high.m3u8?token={hit}\n\
                         #EXT-X-STREAM-INF:BANDWIDTH=1000000,RESOLUTION=1280x720,SUBTITLES=\"subs\"\n\
                         low.m3u8?token={hit}\n"
                    )
                    .into_bytes(),
                ),
                ("/high.m3u8?token=0", _) => Some(b"REDIRECT /redirected.m3u8".to_vec()),
                ("/redirected.m3u8", 0) => Some(media_playlist(&SEGMENTS, true)),
                ("/low.m3u8?token=1", _) if lower_works => Some(media_playlist(&SEGMENTS, true)),
                ("/s0.ts" | "/s1.ts" | "/s2.ts", _) => Some(CLIP.repeat(2)),
                _ => Some(b"STATUS 404".to_vec()),
            }
            },
            false,
            false,
        );
        let (player, events, _) = probed_player_at_height(&SILENT, 1080);
        open(&player, 1, &format!("{}/master.m3u8", server.base), true);
        if lower_works {
            assert!(wait_for(&events, state("playing")), "{:?}", lock(&events));
        } else {
            assert!(
                wait_for(&events, |event| event["t"] == "error"
                    && event["msg"]
                        .as_str()
                        .is_some_and(|msg| msg.contains("HTTP 404"))),
                "{:?}",
                lock(&events)
            );
        }
        player.shutdown();
        assert_eq!(
            lock(&events)
                .iter()
                .filter(|event| event["t"] == "error")
                .count(),
            usize::from(!lower_works)
        );
        let log = lock(&server.log);
        let hits = |path: &str| log.paths.iter().filter(|p| p.as_str() == path).count();
        assert_eq!(hits("/master.m3u8"), 2, "{:?}", log.paths);
        assert_eq!(hits("/redirected.m3u8"), 2, "{:?}", log.paths);
        assert_eq!(hits("/low.m3u8?token=1"), 1, "{:?}", log.paths);
        assert_eq!(hits("/high.m3u8?token=1"), 0, "{:?}", log.paths);
        assert_eq!(hits("/sub.m3u8"), 0, "{:?}", log.paths);
        assert_eq!(log.concurrent, 1, "{:?}", log.paths);
    }
}

#[test]
fn single_use_redirect_and_variant_fall_back_on_any_failure_before_picture() {
    let _turn = alone();
    let shared = Arc::new(Mutex::new(Log::default()));
    let drop_bytes = b"DROP #EXTM3U\n#EXT-X-TARGETDURATION:1\n".to_vec();

    let stream = serve_shared(
        Arc::clone(&shared),
        move |path, hit| {
            // /once_<kind>_0.m3u8 succeeds for the core pre-read (hit 0), then refuses mpv (hit 1).
            // /mvar_<kind>_0.m3u8 refuses immediately or on mpv; *_1.m3u8 plays cleanly.
            if let Some(rest) = path.strip_prefix("/once_").and_then(|s| s.strip_suffix(".m3u8")) {
                let (kind, n) = rest.split_once('_')?;
                if n == "0" && hit == 0 {
                    return Some(media_playlist(&SEGMENTS, true));
                }
                if n == "0" {
                    return match kind {
                        "401" => Some(b"STATUS 401".to_vec()),
                        "403" => Some(b"STATUS 403".to_vec()),
                        "404" => Some(b"STATUS 404".to_vec()),
                        "410" => Some(b"STATUS 410".to_vec()),
                        "drop" => Some(drop_bytes.clone()),
                        _ => None,
                    };
                }
                return Some(media_playlist(&SEGMENTS, true));
            }
            if let Some(rest) = path.strip_prefix("/mvar_").and_then(|s| s.strip_suffix(".m3u8")) {
                let (kind, n) = rest.split_once('_')?;
                if n == "0" {
                    return match kind {
                        "401" => Some(b"STATUS 401".to_vec()),
                        "403" => Some(b"STATUS 403".to_vec()),
                        "404" => Some(b"STATUS 404".to_vec()),
                        "410" => Some(b"STATUS 410".to_vec()),
                        "drop" => Some(drop_bytes.clone()),
                        _ => None,
                    };
                }
                return Some(media_playlist(&SEGMENTS, true));
            }
            if path == "/dead.m3u8" {
                return Some(b"STATUS 410".to_vec());
            }
            if path.starts_with("/s") && path.ends_with(".ts") {
                return Some(CLIP.repeat(2));
            }
            None
        },
        false,
        false,
    );
    let stream_base = stream.base.clone();
    let panel = serve_shared(
        Arc::clone(&shared),
        move |path, hit| {
            if let Some(kind) = path.strip_prefix("/redir_").and_then(|s| s.strip_suffix(".m3u8")) {
                let n = if hit == 0 { 0 } else { 1 };
                return Some(format!("REDIRECT {stream_base}/once_{kind}_{n}.m3u8").into_bytes());
            }
            if let Some(kind) = path.strip_prefix("/master_").and_then(|s| s.strip_suffix(".m3u8")) {
                let n = if hit == 0 { 0 } else { 1 };
                return Some(
                    format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n{stream_base}/mvar_{kind}_{n}.m3u8\n")
                        .into_bytes(),
                );
            }
            if path == "/loop.m3u8" {
                return Some(format!("REDIRECT {stream_base}/dead.m3u8").into_bytes());
            }
            if path == "/other.m3u8" {
                return Some(media_playlist(&SEGMENTS, true));
            }
            if path.starts_with("/s") && path.ends_with(".ts") {
                return Some(CLIP.repeat(2));
            }
            None
        },
        false,
        false,
    );

    let (player, events) = player(&SILENT);
    let mut gen = 1u64;
    for kind in ["401", "403", "404", "410", "drop"] {
        for prefix in ["redir", "master"] {
            let g = gen;
            gen += 1;
            open(&player, g, &format!("{}/{prefix}_{kind}.m3u8", panel.base), true);
            assert!(
                wait_for(&events, |e| e["g"] == g && e["v"] == "playing"),
                "{prefix}_{kind} failed: {:?}",
                lock(&events)
            );
        }
    }

    // Persistent 410 behind a redirect falls back once (2 hits to /loop.m3u8) and stops with error.
    let g_loop = gen;
    gen += 1;
    open(&player, g_loop, &format!("{}/loop.m3u8", panel.base), true);
    assert!(wait_for(&events, |e| e["g"] == g_loop && e["t"] == "error"), "{:?}", lock(&events));
    assert_eq!(lock(&shared).paths.iter().filter(|p| *p == "/loop.m3u8").count(), 2);

    // Channel change while failing/returning cancels the return and plays the new channel.
    let g_cancel = gen;
    let g_next = gen + 1;
    open(&player, g_cancel, &format!("{}/loop.m3u8", panel.base), true);
    let until = Instant::now() + Duration::from_secs(10);
    while !lock(&shared).paths.iter().any(|p| p == "/dead.m3u8") {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    open(&player, g_next, &format!("{}/other.m3u8", panel.base), true);
    assert!(wait_for(&events, |e| e["g"] == g_next && e["v"] == "playing"), "{:?}", lock(&events));
    player.shutdown();

    let log = lock(&shared);
    assert_eq!(log.concurrent, 1, "opened {} connections across panel+stream: {:?}", log.concurrent, log.paths);
}

#[test]
fn fallback_drop_after_variant_probe_403_does_not_keep_old_http_status() {
    let _turn = alone();
    let drop_bytes = b"DROP #EXTM3U\n#EXT-X-TARGETDURATION:1\n".to_vec();
    let server = serve_with(
        move |path, hit| match path {
            "/chan.m3u8" if hit == 0 => Some(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvar.m3u8\n".to_vec()),
            "/chan.m3u8" => Some(drop_bytes.clone()),
            "/var.m3u8" => Some(b"STATUS 403".to_vec()),
            _ => None,
        },
        false,
        false,
    );

    let (player, events) = player(&SILENT);
    open(&player, 1, &format!("{}/chan.m3u8", server.base), true);
    assert!(wait_for(&events, |e| e["g"] == 1 && e["t"] == "error"), "{:?}", lock(&events));
    player.shutdown();

    let paths = lock(&server.log).paths.clone();
    assert!(paths.iter().filter(|p| *p == "/chan.m3u8").count() >= 2, "{paths:?}");
    let msg = lock(&events)
        .iter()
        .find(|e| e["g"] == 1 && e["t"] == "error")
        .and_then(|e| e["msg"].as_str())
        .unwrap_or("")
        .to_string();
    assert!(!msg.contains("403") && !msg.contains("HTTP"), "stale probe_error leaked into msg={msg:?}");
}
