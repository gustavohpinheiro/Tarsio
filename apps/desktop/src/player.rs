// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `window.TarsioNative`: the same player contract the Android shell offers the page
//! (`apps/tizen_web/src/player/android.ts`), implemented with libmpv. Events go back to
//! `window.__tnNative.onPlayer`, tagged with the generation of the open request.
//!
//! One instance and one `loadfile ... replace` at a time: libmpv closes the previous stream before
//! opening the next one, so there is never a second connection to the provider.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use iptv_core::hls::HlsProbe;
use serde_json::{json, Value};

use crate::audio;
use crate::filters;
use crate::layout;
use crate::mpv::{self, Event, Mpv};

/// The window side of the player.
pub trait Stage: Send + Sync {
    /// Handle libmpv should draw into; `None` = a window of its own.
    fn video_window(&self) -> Option<isize>;
    fn set_video_visible(&self, visible: bool);
    /// Places the video, in CSS pixels of a viewport `css_width` wide.
    fn set_video_rect(&self, x: f64, y: f64, width: f64, height: f64, css_width: f64);
    /// Places the video stretched to `surface`, clipped to `clip`, in CSS pixels of a viewport `css_width` wide.
    fn set_video_rect_clipped(&self, surface: layout::Rect, clip: layout::Rect, css_width: f64);
    /// Runs JavaScript in the page.
    fn run_script(&self, script: String);
    /// Playback started or stopped (keeps the computer awake).
    fn set_awake(&self, awake: bool);
    /// A writable folder for the shader files of the picture filters.
    fn filter_folder(&self) -> PathBuf;
    /// The playlist/variant target and HTTP probe status for `url`. Blocks while it downloads
    /// (a few seconds at most, less once `cancel` is set) and leaves no connection open.
    fn hls_variant(&self, url: &str, user_agent: &str, live: bool, cancel: &AtomicBool) -> HlsProbe;
    /// Resolves a fresh live variant after a pre-picture failure.
    fn retry_live_hls_variant(
        &self,
        _url: &str,
        _user_agent: &str,
        _failed_variant: &str,
        _cancel: &AtomicBool,
    ) -> HlsProbe {
        HlsProbe::default()
    }
    /// Closes the background downloads from the provider (guide, lists) before the stream connects.
    fn hold_background(&self);
}

#[derive(Default)]
struct Session {
    generation: u64,
    active: bool,
    live: bool,
    loaded: bool,
    /// Playlist entry of mpv that belongs to this open request; events of others are not ours.
    entry: i64,
    state: &'static str,
    tracks: String,
    subtitle: String,
    size: (u32, u32),
    http_error: Option<u32>,
    /// HTTP status observed by the core playlist probe, used when libmpv reports none.
    probe_error: Option<u32>,
    /// Address currently open in mpv, and options/fallback for a one-time retry on refusal.
    current_url: String,
    options: Value,
    /// Original URL before redirect or variant pick, to go back to once if the resolved URL is refused.
    fallback: Option<String>,
    filtered_variant: Option<String>,
    resolved: bool,
    choices: Choices,
}

/// What the page chose for this open request. It may choose while the request is still waiting for
/// a master playlist, so the settings applied before `loadfile` come from here.
#[derive(Default)]
struct Choices {
    paused: Option<bool>,
    speed: Option<f64>,
    filter: Option<String>,
    /// Seconds.
    seek: Option<f64>,
    /// Track picks made before the file (and so its track list) was there: (kind, page index).
    tracks: Vec<(String, f64)>,
}

struct EngineInstance {
    mpv: Arc<Mpv>,
    thread: JoinHandle<()>,
    discard: Arc<AtomicBool>,
}

/// Lock order (outermost to innermost):
/// `opening` -> `audio_state` -> `retiring` -> `engine` -> `session` (`audio_filter` and `cancel`
/// are leaf locks). Never take `audio_state` while holding `engine`.
pub struct Player {
    stage: Arc<dyn Stage>,
    exe_dir: PathBuf,
    session: Arc<Mutex<Session>>,
    engine: Arc<Mutex<Option<EngineInstance>>>,
    retiring: Arc<Mutex<Option<JoinHandle<()>>>>,
    closing: Arc<AtomicBool>,
    /// libmpv quit by itself (its own window was closed): a new instance is needed.
    quit: Arc<AtomicBool>,
    /// Whether the current/last stream on `engine` used libcurl (which keeps an idle CURLM pool across `stop`).
    curl_used: Arc<AtomicBool>,
    #[cfg(test)]
    curl_option: &'static str,
    audio_filter: Mutex<String>,
    /// `(volume, muted)` kept on the Player so recreating an idle libmpv preserves audio state.
    audio_state: Mutex<(f64, bool)>,
    /// One open request at a time: resolving a master playlist is a connection of its own.
    opening: Mutex<()>,
    /// Set when the request being resolved is no longer wanted.
    cancel: Mutex<Arc<AtomicBool>>,
    /// Extra mpv options, used by the tests to run without a window or a sound card.
    overrides: Vec<(&'static str, String)>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Only network streams: a playlist must not be able to make the player read local files or devices.
pub fn playable_url(url: &str) -> bool {
    let scheme = url.split_once("://").map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "rtmp" | "rtmps" | "rtsp" | "rtp" | "udp"))
}

/// Protocols FFmpeg may use to play `url`, including what the stream refers to (HLS and DASH
/// segments, keys, subtitle renditions, concat scripts). Never `file`: a remote playlist could
/// otherwise read local files or, on Windows, send the user's password hash to a network share.
fn protocols(url: &str) -> &'static str {
    match url.split_once("://").map(|(scheme, _)| scheme.to_ascii_lowercase()).as_deref() {
        Some("rtsp") => "rtsp,rtp,srtp,udp,tcp",
        Some("rtmp" | "rtmps") => "rtmp,rtmps,tcp,tls",
        Some("rtp" | "udp") => "rtp,udp",
        _ => "http,https,tcp,tls,crypto,data",
    }
}

/// `protocol_whitelist` as an item of an mpv key/value list; `%n%` keeps the commas in the value.
pub fn whitelist_option(url: &str) -> String {
    let list = protocols(url);
    format!("protocol_whitelist=%{}%{list}", list.len())
}

/// What the stream of `url` needs on the mpv side. Applied before every `loadfile`.
#[cfg(test)]
pub fn stream_settings(url: &str, live: bool) -> [(&'static str, String); 3] {
    stream_settings_for(url, live, iptv_core::hls::looks_like_hls(url))
}

fn stream_settings_for(url: &str, live: bool, hls: bool) -> [(&'static str, String); 3] {
    let whitelist = whitelist_option(url);
    // live: read forward only, so that the player never seeks (a second request) on a stream. The
    // libcurl backend of the Windows build ignores `seekable` on continuous TS streams, so non-HLS
    // live streams keep FFmpeg's HTTP (`no`), while live HLS uses libcurl (`yes`) to reuse one
    // persistent connection across playlist reloads and segments even when the server ignores
    // `Connection: close`.
    let stream = if live { format!("{whitelist},seekable=0") } else { whitelist.clone() };
    [
        // one request at a time: the HLS demuxer would fetch the next segment alongside the current one
        // (mpv turns `http_multiple` on with libcurl) or keep a second connection for its playlist
        ("demuxer-lavf-o", format!("{whitelist},http_multiple=0,http_persistent=0")),
        ("stream-lavf-o", stream),
        ("curl-enabled", if !live || hls { "yes" } else { "no" }.to_string()),
    ]
}

/// Applies `stream_settings_for` to `mpv` and returns whether libcurl was actually enabled.
fn apply_stream_settings(mpv: &Mpv, curl_prop: &str, url: &str, live: bool, hls: bool) -> bool {
    let mut active = false;
    for (name, value) in stream_settings_for(url, live, hls) {
        if name == "curl-enabled" {
            active = mpv.try_set(curl_prop, &value) && value == "yes";
        } else {
            mpv.set(name, &value);
        }
    }
    active
}

/// How long to wait for the previous stream to be gone, and then for its sockets to close.
const IDLE_LIMIT: Duration = Duration::from_secs(3);
const SOCKET_GRACE: Duration = Duration::from_millis(150);

/// Waits until mpv has let go of the previous file. `idle-active` alone is not that: `stop` sets it
/// at once, while audio, decoders and the demuxer (which holds the connections) are still being
/// shut down. `path` only goes away after the demuxer has ended.
fn wait_idle(mpv: &Mpv, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while !(mpv.flag("idle-active") && mpv.get("path").is_none()) {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

fn seek_to(mpv: &Mpv, seconds: f64) {
    let _ = mpv.command(&["seek", &format!("{seconds:.3}"), "absolute"]);
}

fn apply_track(mpv: &Mpv, kind: &str, index: f64) {
    let property = if kind == "audio" { "aid" } else { "sid" };
    if index < 0.0 {
        mpv.set(property, "no");
    } else if let Some(id) = mpv.get("track-list").and_then(|list| mpv_track_id(&list, index as usize)) {
        mpv.set(property, &id.to_string());
    }
}

/// The original playlist/URL to open again after a resolved variant or redirect failed:
/// once, and before playback starts. Resolved addresses retry on any failure before first picture;
/// unresolved streams keep the 401/403 rule.
#[cfg(test)]
fn retry_address(played: bool, status: Option<u32>, fallback: &mut Option<String>) -> Option<String> {
    retry_address_for(played, false, status, fallback)
}

fn retry_address_for(played: bool, resolved: bool, status: Option<u32>, fallback: &mut Option<String>) -> Option<String> {
    if played || (!resolved && !matches!(status, Some(401 | 403))) {
        return None;
    }
    fallback.take()
}

fn user_agent(options: &Value) -> &str {
    options["userAgent"].as_str().filter(|a| !a.is_empty()).unwrap_or("Tarsio/0.1")
}

fn emit(stage: &dyn Stage, generation: u64, mut event: Value) {
    event["g"] = json!(generation);
    let literal = event.to_string().replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    stage.run_script(format!(
        "window.__tnNative&&window.__tnNative.onPlayer&&window.__tnNative.onPlayer({literal})"
    ));
}

/// `HTTP error 403 Forbidden` or FFmpeg's `Server returned 401 Unauthorized` in an mpv log line;
/// the line itself may hold a URL and is never kept.
pub fn http_status(log: &str) -> Option<u32> {
    for prefix in ["HTTP error ", "Server returned "] {
        let Some(pos) = log.find(prefix) else { continue };
        let rest = &log[pos + prefix.len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let next_is_letter = rest[digits.len()..].chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        if digits.len() == 3 && !next_is_letter {
            return digits.parse().ok();
        }
    }
    None
}

/// The `TrackInfo` list of the page from the mpv `track-list` property.
pub fn page_tracks(track_list: &str) -> Vec<Value> {
    let list: Vec<Value> = serde_json::from_str(track_list).unwrap_or_default();
    list.iter()
        .filter(|t| matches!(t["type"].as_str(), Some("audio" | "sub")))
        .enumerate()
        .map(|(index, t)| {
            let language = t["lang"].as_str().unwrap_or("");
            json!({
                "index": index,
                "kind": if t["type"] == "audio" { "audio" } else { "subtitle" },
                "lang": language,
                "label": t["title"].as_str().unwrap_or(language),
                "selected": t["selected"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// mpv id of the track the page calls `index`.
pub fn mpv_track_id(track_list: &str, index: usize) -> Option<i64> {
    let list: Vec<Value> = serde_json::from_str(track_list).unwrap_or_default();
    list.iter()
        .filter(|t| matches!(t["type"].as_str(), Some("audio" | "sub")))
        .nth(index)
        .and_then(|t| t["id"].as_i64())
}

fn options(window: Option<isize>) -> Vec<(&'static str, String)> {
    let mut options: Vec<(&'static str, String)> = [
        ("config", "no"),
        ("load-scripts", "no"),
        ("osc", "no"),
        ("ytdl", "no"),
        ("terminal", "no"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-cursor", "no"),
        ("audio-display", "no"),
        ("idle", "yes"),
        ("hwdec", "auto-safe"),
        ("stop-screensaver", "yes"),
        ("network-timeout", "30"),
        // holds only the normal end of an item so EventLoop sees eof-reached; on_load clears next entries
        ("keep-open", "always"),
        // nothing is loaded besides what was asked for
        ("load-unsafe-playlists", "no"),
        ("ordered-chapters", "no"),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("cover-art-auto", "no"),
        ("demuxer-max-bytes", "64MiB"),
        ("demuxer-max-back-bytes", "16MiB"),
    ]
    .iter()
    .map(|(name, value)| (*name, value.to_string()))
    .collect();
    match window {
        Some(window) => options.push(("wid", window.to_string())),
        None => {
            // a window of its own, with mpv's default keys so it can be driven and closed
            // libmpv leaves the keyboard off unless asked
            options.retain(|(name, _)| !matches!(*name, "osc" | "input-default-bindings" | "input-vo-keyboard" | "input-cursor"));
            for name in ["osc", "input-default-bindings", "input-vo-keyboard"] {
                options.push((name, "yes".to_string()));
            }
            options.push(("title", "Tarsio".to_string()));
        }
    }
    options
}

impl Player {
    pub fn new(stage: Arc<dyn Stage>, exe_dir: PathBuf) -> Self {
        Self {
            stage,
            exe_dir,
            session: Arc::default(),
            engine: Arc::default(),
            retiring: Arc::default(),
            closing: Arc::default(),
            quit: Arc::default(),
            curl_used: Arc::default(),
            #[cfg(test)]
            curl_option: "curl-enabled",
            audio_filter: Mutex::default(),
            audio_state: Mutex::new((100.0, false)),
            opening: Mutex::default(),
            cancel: Mutex::default(),
            overrides: Vec::new(),
        }
    }

    fn curl_prop(&self) -> &'static str {
        #[cfg(test)]
        {
            self.curl_option
        }
        #[cfg(not(test))]
        {
            "curl-enabled"
        }
    }

    pub fn is_active(&self) -> bool {
        lock(&self.session).active
    }

    fn current(&self) -> Option<Arc<Mpv>> {
        lock(&self.engine).as_ref().map(|inst| Arc::clone(&inst.mpv))
    }

    fn finish_retiring(&self) {
        let thread = lock(&self.retiring).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }

    fn retire_sync(&self) {
        loop {
            let mut retiring = lock(&self.retiring);
            if let Some(prev) = retiring.take() {
                drop(retiring);
                let _ = prev.join();
                continue;
            }
            let inst = lock(&self.engine).take();
            drop(retiring);
            if let Some(inst) = inst {
                inst.discard.store(true, Ordering::SeqCst);
                let _ = inst.mpv.command(&["quit"]);
                drop(inst.mpv);
                let _ = inst.thread.join();
                continue;
            }
            break;
        }
    }

    fn retire_async(&self) {
        retire_handover(&self.engine, &self.retiring, None);
    }

    fn engine(self: &Arc<Self>) -> Result<Arc<Mpv>, String> {
        loop {
            self.finish_retiring();
            let audio = lock(&self.audio_state);
            let mut engine = lock(&self.engine);
            if self.quit.swap(false, Ordering::SeqCst)
                || engine.as_ref().is_some_and(|inst| inst.discard.load(Ordering::SeqCst))
            {
                let stale = engine.take();
                drop(engine);
                drop(audio);
                if let Some(inst) = stale {
                    inst.discard.store(true, Ordering::SeqCst);
                    let _ = inst.mpv.command(&["quit"]);
                    drop(inst.mpv);
                    let _ = inst.thread.join();
                }
                continue;
            }
            if let Some(inst) = engine.as_ref() {
                return Ok(Arc::clone(&inst.mpv));
            }
            let candidates = mpv::library_candidates(&self.exe_dir);
            let mut settings = options(self.stage.video_window());
            settings.extend(self.overrides.iter().cloned());
            let mpv = Arc::new(Mpv::open(&candidates, &settings)?);
            mpv.set("volume", &audio.0.to_string());
            mpv.set("mute", if audio.1 { "yes" } else { "no" });
            let discard = Arc::new(AtomicBool::new(false));
            let events = EventLoop {
                mpv: Arc::clone(&mpv),
                player: Arc::downgrade(self),
                stage: Arc::clone(&self.stage),
                session: Arc::clone(&self.session),
                engine: Arc::clone(&self.engine),
                retiring: Arc::clone(&self.retiring),
                closing: Arc::clone(&self.closing),
                quit: Arc::clone(&self.quit),
                discard: Arc::clone(&discard),
                curl_used: Arc::clone(&self.curl_used),
            };
            let thread = std::thread::spawn(move || events.run());
            *engine = Some(EngineInstance { mpv: Arc::clone(&mpv), thread, discard });
            return Ok(mpv);
        }
    }

    /// One `playerX(args)` call of the page. Returns what the page gets back.
    pub fn call(self: &Arc<Self>, method: &str, args: &[Value]) -> Value {
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
        let number = |i: usize| args.get(i).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0);
        match method {
            "playerOpen" => self.open(number(0).max(0.0) as u64, text(1), text(2)),
            "playerPlay" => self.pause(false),
            "playerPause" => self.pause(true),
            "playerStop" | "playerSuspend" => self.stop(),
            "playerSeek" => self.seek(number(0).max(0.0) / 1000.0),
            "playerRect" => self.stage.set_video_rect(number(0), number(1), number(2), number(3), number(4)),
            "playerRectClipped" => self.stage.set_video_rect_clipped(
                layout::Rect::new(number(0), number(1), number(2), number(3)),
                layout::Rect::new(number(4), number(5), number(6), number(7)),
                number(8),
            ),
            "playerSelectTrack" => self.select_track(text(0), number(1)),
            "playerAudio" => {
                let filter = audio::filter(text(0));
                *lock(&self.audio_filter) = filter.clone();
                self.with(|mpv| mpv.set("af", &filter));
            }
            // the page asks for it while it waits to reconnect; `false` goes back to following playback
            "playerKeepAwake" => {
                let held = args.first().and_then(Value::as_bool).unwrap_or(false);
                let session = lock(&self.session);
                self.stage.set_awake(held || (session.active && session.state != "paused"));
            }
            "playerFilter" => {
                let name = text(0).to_string();
                let mpv = self.current();
                lock(&self.session).choices.filter = Some(name.clone());
                if let Some(mpv) = mpv {
                    self.apply_filter(&mpv, &name);
                }
            }
            "toggleMute" => {
                let mut audio = lock(&self.audio_state);
                if let Some(mpv) = self.current() {
                    let _ = mpv.command(&["cycle", "mute"]);
                    audio.1 = mpv.flag("mute");
                    if let Some(vol) = mpv.number("volume") {
                        audio.0 = vol;
                    }
                    return json!({ "muted": audio.1, "volume": mpv.number("volume").unwrap_or(audio.0) });
                }
                audio.1 = !audio.1;
                return json!({ "muted": audio.1, "volume": audio.0 });
            }
            "volumeState" => {
                let mut audio = lock(&self.audio_state);
                if let Some(mpv) = self.current() {
                    if let Some(vol) = mpv.number("volume") {
                        audio.0 = vol;
                        return json!({ "volume": vol });
                    }
                }
                return json!({ "volume": audio.0 });
            }
            "changeVolume" => {
                let mut audio = lock(&self.audio_state);
                if let Some(mpv) = self.current() {
                    let current = mpv.number("volume").unwrap_or(audio.0);
                    let volume = (current + number(0)).clamp(0.0, 130.0);
                    audio.0 = volume;
                    audio.1 = false;
                    mpv.set("volume", &volume.to_string());
                    mpv.set("mute", "no");
                    return json!({ "muted": false, "volume": volume });
                }
                audio.0 = (audio.0 + number(0)).clamp(0.0, 130.0);
                audio.1 = false;
                return json!({ "muted": false, "volume": audio.0 });
            }
            "changeSpeed" => {
                if let Some(mpv) = self.current() {
                    let mut session = lock(&self.session);
                    if !session.live {
                        let current = session.choices.speed.or_else(|| mpv.number("speed")).unwrap_or(1.0);
                        let speed = (current + number(0)).clamp(0.25, 3.0);
                        session.choices.speed = Some(speed);
                        mpv.set("speed", &speed.to_string());
                        return json!({ "speed": speed });
                    }
                }
            }
            _ => {}
        }
        Value::Null
    }

    fn with(&self, action: impl FnOnce(&Mpv)) {
        if let Some(mpv) = self.current() {
            action(&mpv);
        }
    }

    /// Starts an open request and returns at once: the page waits for this call, and resolving a
    /// master playlist takes a download. The outcome arrives as events.
    fn open(self: &Arc<Self>, generation: u64, url: &str, options_json: &str) {
        let options: Value = serde_json::from_str(options_json).unwrap_or_default();
        let live = options["live"].as_bool().unwrap_or(false);
        *lock(&self.session) = Session { generation, active: true, live, state: "loading", ..Session::default() };
        // before `loadfile`, so that nothing the stream reports can arrive ahead of it
        emit(&*self.stage, generation, json!({ "t": "state", "v": "loading" }));
        self.stage.set_awake(true);
        let cancel = self.cancel_requests();
        let (player, url) = (Arc::clone(self), url.to_string());
        std::thread::spawn(move || {
            if let Err(message) = player.load(generation, &url, &options, live, &cancel) {
                if !player.wanted(generation) {
                    return;
                }
                lock(&player.session).active = false;
                player.stage.set_awake(false);
                emit(&*player.stage, generation, json!({ "t": "state", "v": "error" }));
                emit(&*player.stage, generation, json!({ "t": "error", "msg": message }));
            }
        });
    }

    /// Gives up on whatever is being resolved and returns the flag of the next request.
    fn cancel_requests(&self) -> Arc<AtomicBool> {
        let mut cancel = lock(&self.cancel);
        cancel.store(true, Ordering::SeqCst);
        *cancel = Arc::default();
        Arc::clone(&cancel)
    }

    /// Whether the open request of `generation` is still the one the page wants.
    fn wanted(&self, generation: u64) -> bool {
        let session = lock(&self.session);
        session.active && session.generation == generation && !self.closing.load(Ordering::SeqCst)
    }

    fn load(self: &Arc<Self>, generation: u64, url: &str, options: &Value, live: bool, cancel: &AtomicBool) -> Result<(), String> {
        if !playable_url(url) {
            return Err("unsupported address".to_string());
        }
        let _turn = lock(&self.opening);
        if !self.wanted(generation) {
            return Ok(());
        }
        self.stage.hold_background();
        let (mpv, idle) = if self.curl_used.swap(false, Ordering::SeqCst) {
            // libcurl's CURLM pool inside libmpv survives `stop` and keeps keep-alive sockets open
            // after finished or failed requests when the server never closes first. Destroy and
            // recreate the instance so the old sockets are dropped before the next connection.
            self.retire_sync();
            (self.engine()?, true)
        } else {
            let mpv = self.engine()?;
            // the previous stream goes first, and is gone before anything else connects
            let _ = mpv.command(&["stop"]);
            let idle = wait_idle(&mpv, IDLE_LIMIT);
            if idle {
                // the connections of the demuxer are closed shortly after mpv reports it is idle
                std::thread::sleep(SOCKET_GRACE);
            }
            (mpv, idle)
        };
        let agent = user_agent(options);
        // in doubt, `None`: the address is played as it is. So is it while the old stream lingers:
        // `loadfile replace` waits for it, a download of ours would not.
        let probe = if idle { self.stage.hls_variant(url, agent, live, cancel) } else { HlsProbe::default() };
        let target = probe.target.filter(|t| playable_url(&t.url));
        if !self.wanted(generation) {
            return Ok(());
        }
        let address = target.as_ref().map(|t| t.url.as_str()).unwrap_or(url);
        // For live HLS, libcurl is used only when the playlist was read and every referenced
        // segment, key and init map shares scheme, host and port with `address`. Unreadable or
        // split-origin playlists keep FFmpeg HTTP (`curl-enabled=no`).
        let hls = target.as_ref().is_some_and(|t| t.same_origin);
        self.stage.set_video_visible(true);
        // held from the settings to the entry being known: the page cannot choose in between, and
        // the event loop cannot see the file before we do
        let mut session = lock(&self.session);
        if !session.active || session.generation != generation {
            return Ok(());
        }
        self.configure(&mpv, options, live, &session.choices);
        session.choices.seek = None;
        if apply_stream_settings(&mpv, self.curl_prop(), address, live, hls) {
            self.curl_used.store(true, Ordering::SeqCst);
        }
        mpv.command(&["loadfile", address, "replace"])?;
        session.entry = mpv.number("playlist/0/id").unwrap_or(0.0) as i64;
        session.probe_error = probe.status.map(u32::from);
        session.current_url = address.to_string();
        session.options = options.clone();
        let can_retry = target.as_ref().is_some_and(|t| t.url != url);
        session.resolved = can_retry;
        session.filtered_variant = target
            .filter(|t| t.subtitles_dropped)
            .and_then(|t| t.selected_variant);
        session.fallback = can_retry.then(|| url.to_string());
        Ok(())
    }

    fn open_fallback(
        self: &Arc<Self>,
        generation: u64,
        master: &str,
        options: &Value,
        live: bool,
        failed_variant: Option<&str>,
    ) {
        let _turn = lock(&self.opening);
        let cancel = Arc::clone(&lock(&self.cancel));
        if !self.wanted(generation) {
            return;
        }
        let mpv = match self.engine() {
            Ok(mpv) => mpv,
            Err(message) => {
                if !self.wanted(generation) {
                    return;
                }
                lock(&self.session).active = false;
                self.stage.set_awake(false);
                emit(&*self.stage, generation, json!({ "t": "state", "v": "error" }));
                emit(&*self.stage, generation, json!({ "t": "error", "msg": message }));
                return;
            }
        };
        let retry = failed_variant.map(|failed| {
            self.stage
                .retry_live_hls_variant(master, user_agent(options), failed, &cancel)
        });
        let mut session = lock(&self.session);
        if !session.active || session.generation != generation || self.closing.load(Ordering::SeqCst) {
            return;
        }
        let address = if let Some(probe) = &retry {
            let Some(target) = probe
                .target
                .as_ref()
                .filter(|target| playable_url(&target.url))
            else {
                let message = probe.status.map_or_else(
                    || "Could not resolve a fresh live HLS variant".to_string(),
                    |status| format!("HTTP {status}"),
                );
                session.active = false;
                self.stage.set_awake(false);
                emit(
                    &*self.stage,
                    generation,
                    json!({ "t": "state", "v": "error" }),
                );
                emit(
                    &*self.stage,
                    generation,
                    json!({ "t": "error", "msg": message }),
                );
                return;
            };
            &target.url
        } else {
            master
        };
        self.configure(&mpv, options, live, &session.choices);
        session.choices.seek = None;
        if apply_stream_settings(&mpv, self.curl_prop(), address, live, false) {
            self.curl_used.store(true, Ordering::SeqCst);
        }
        session.current_url = address.to_string();
        session.resolved = false;
        match mpv.command(&["loadfile", address, "replace"]) {
            Ok(()) => {
                session.entry = mpv.number("playlist/0/id").unwrap_or(0.0) as i64;
                session.http_error = None;
                session.probe_error = None;
            }
            Err(message) => {
                session.active = false;
                self.stage.set_awake(false);
                emit(&*self.stage, generation, json!({ "t": "state", "v": "error" }));
                emit(&*self.stage, generation, json!({ "t": "error", "msg": message }));
            }
        }
    }

    fn seek(&self, seconds: f64) {
        let mpv = self.current();
        let mut session = lock(&self.session);
        if session.loaded {
            drop(session);
            if let Some(mpv) = mpv {
                seek_to(&mpv, seconds);
            }
        } else {
            // the file is not there to be sought yet
            session.choices.seek = Some(seconds);
        }
    }

    fn pause(&self, paused: bool) {
        let mpv = self.current();
        lock(&self.session).choices.paused = Some(paused);
        if let Some(mpv) = mpv {
            mpv.set("pause", if paused { "yes" } else { "no" });
        }
    }

    fn configure(&self, mpv: &Mpv, options: &Value, live: bool, choices: &Choices) {
        mpv.set("user-agent", user_agent(options));
        let start = choices.seek.unwrap_or_else(|| options["startMs"].as_f64().unwrap_or(0.0) / 1000.0);
        mpv.set("start", &if start > 0.0 { format!("{start:.3}") } else { "none".into() });
        let paused = choices.paused.unwrap_or_else(|| options["startPaused"].as_bool().unwrap_or(false));
        mpv.set("pause", if paused { "yes" } else { "no" });
        mpv.set("speed", &choices.speed.unwrap_or(1.0).to_string());
        mpv.set("aid", "auto");
        mpv.set("sid", "auto");
        // stretch like the Android surface does, once the page knows the video size (see `quality`)
        mpv.set("keepaspect", "yes");
        let buffer = options["bufferMs"].as_f64().unwrap_or(0.0).clamp(0.0, 60_000.0) / 1000.0;
        let wait = if live && buffer > 0.0 { buffer.max(1.0) } else { 1.0 };
        mpv.set("cache-pause-initial", if live { "yes" } else { "no" });
        mpv.set("cache-pause-wait", &format!("{wait:.1}"));
        let passthrough = options["passthrough"].as_bool().unwrap_or(false);
        mpv.set("audio-spdif", if passthrough { "ac3,eac3,dts" } else { "" });
        mpv.set("af", &lock(&self.audio_filter));
        let filter = choices.filter.as_deref().or_else(|| options["filter"].as_str());
        self.apply_filter(mpv, filter.unwrap_or("normal"));
    }

    /// "normal" (or anything unknown) leaves the picture alone.
    fn apply_filter(&self, mpv: &Mpv, name: &str) {
        let _ = mpv.command(&["change-list", "glsl-shaders", "clr", ""]);
        if let Some(shader) = filters::shader_file(&self.stage.filter_folder(), name) {
            let _ = mpv.command(&["change-list", "glsl-shaders", "append", &shader.to_string_lossy()]);
        }
    }

    fn stop(&self) {
        self.cancel_requests();
        {
            let mut session = lock(&self.session);
            session.active = false;
            session.generation += 1;
        }
        if self.curl_used.swap(false, Ordering::SeqCst) {
            self.retire_async();
        } else {
            self.with(|mpv| {
                let _ = mpv.command(&["stop"]);
            });
        }
        self.stage.set_video_visible(false);
        self.stage.set_awake(false);
    }

    fn select_track(&self, kind: &str, index: f64) {
        let mpv = self.current();
        let mut session = lock(&self.session);
        if session.loaded {
            drop(session);
            if let Some(mpv) = mpv {
                apply_track(&mpv, kind, index);
            }
        } else {
            // no track list yet: picked when the file is there
            session.choices.tracks.retain(|(picked, _)| picked != kind);
            session.choices.tracks.push((kind.to_string(), index));
        }
    }

    /// Stops playback, closes the connection and releases libmpv. Call away from the window thread:
    /// libmpv needs that thread to answer while it destroys its video window.
    pub fn shutdown(&self) {
        self.stop();
        self.closing.store(true, Ordering::SeqCst);
        self.retire_sync();
    }
}

fn retire_handover(
    engine: &Arc<Mutex<Option<EngineInstance>>>,
    retiring: &Arc<Mutex<Option<JoinHandle<()>>>>,
    expected: Option<&Arc<Mpv>>,
) {
    let mut retiring_guard = lock(retiring);
    let inst = {
        let mut engine_guard = lock(engine);
        match expected {
            Some(mpv) if !engine_guard.as_ref().is_some_and(|i| Arc::ptr_eq(&i.mpv, mpv)) => None,
            _ => engine_guard.take(),
        }
    };
    if let Some(inst) = inst {
        inst.discard.store(true, Ordering::SeqCst);
        let _ = inst.mpv.command(&["quit"]);
        let prev = retiring_guard.take();
        *retiring_guard = Some(std::thread::spawn(move || {
            if let Some(prev) = prev {
                let _ = prev.join();
            }
            let _ = inst.thread.join();
            drop(inst.mpv);
        }));
    }
}

fn retire_instance_async(
    engine: &Arc<Mutex<Option<EngineInstance>>>,
    retiring: &Arc<Mutex<Option<JoinHandle<()>>>>,
    mpv: &Arc<Mpv>,
) {
    retire_handover(engine, retiring, Some(mpv));
}

enum FinishAction {
    Done,
    Retire,
    Continue,
    RetryWithFreshEngine {
        generation: u64,
        master: String,
        live: bool,
        options: Value,
        failed_variant: Option<String>,
    },
}

struct EventLoop {
    mpv: Arc<Mpv>,
    player: Weak<Player>,
    stage: Arc<dyn Stage>,
    session: Arc<Mutex<Session>>,
    engine: Arc<Mutex<Option<EngineInstance>>>,
    retiring: Arc<Mutex<Option<JoinHandle<()>>>>,
    closing: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    discard: Arc<AtomicBool>,
    curl_used: Arc<AtomicBool>,
}

impl EventLoop {
    /// Ends the session: reports the failure or the end and releases the connection.
    fn finish(&self, session: &mut Session, error: Option<String>) -> FinishAction {
        let played = session.loaded;
        session.loaded = false;
        let generation = session.generation;
        // stop playback first while reading queued error logs (on_load has already cleared any next entry)
        let _ = self.mpv.command(&["stop"]);
        // libmpv hands out log messages only after other events: the reason may still be queued.
        // A fixed window, because a wait may also return empty before anything arrives.
        if error.is_some() {
            let until = Instant::now() + Duration::from_millis(300);
            while Instant::now() < until && !self.discard.load(Ordering::SeqCst) {
                match self.mpv.wait(0.05) {
                    Event::Log(line) => session.http_error = http_status(&line).or(session.http_error),
                    Event::Shutdown => break,
                    _ => {}
                }
            }
        }
        if self.discard.load(Ordering::SeqCst) || self.closing.load(Ordering::SeqCst) {
            return FinishAction::Done;
        }
        // the address of a variant/redirected playlist may be good for one use only: ask for the original again, once
        let refused = if error.is_some() { session.http_error.or(session.probe_error) } else { None };
        let resolved = session.resolved;
        if let Some(master) = retry_address_for(played, resolved, refused, &mut session.fallback) {
            session.resolved = false;
            let had_curl = self.curl_used.load(Ordering::SeqCst);
            let same = iptv_core::hls::same_origin(&master, &session.current_url);
            if session.filtered_variant.is_some() || (had_curl && !same) {
                session.entry = -1;
                session.http_error = None;
                session.probe_error = None;
                session.current_url = master.clone();
                self.discard.store(true, Ordering::SeqCst);
                return FinishAction::RetryWithFreshEngine {
                    generation,
                    master,
                    live: session.live,
                    options: session.options.clone(),
                    failed_variant: session.filtered_variant.take(),
                };
            }
            let use_curl = had_curl && same;
            if apply_stream_settings(&self.mpv, "curl-enabled", &master, session.live, use_curl) {
                self.curl_used.store(true, Ordering::SeqCst);
            }
            session.current_url = master.clone();
            if self.mpv.command(&["loadfile", &master, "replace"]).is_ok() {
                session.entry = self.mpv.number("playlist/0/id").unwrap_or(0.0) as i64;
                session.http_error = None;
                session.probe_error = None;
                return FinishAction::Continue;
            }
        }
        session.active = false;
        match error {
            None => emit(&*self.stage, generation, json!({ "t": "state", "v": "ended" })),
            Some(error) => {
                let status = session.http_error.or(session.probe_error).map(|c| format!(" HTTP {c}")).unwrap_or_default();
                emit(&*self.stage, generation, json!({ "t": "state", "v": "error" }));
                emit(&*self.stage, generation, json!({ "t": "error", "msg": format!("{error}{status}") }));
            }
        }
        self.stage.set_awake(false);
        if self.curl_used.swap(false, Ordering::SeqCst) {
            self.discard.store(true, Ordering::SeqCst);
            FinishAction::Retire
        } else {
            FinishAction::Done
        }
    }

    fn run(self) {
        let mut last_time = Instant::now();
        let mut started = 0;
        while !self.closing.load(Ordering::SeqCst) && !self.discard.load(Ordering::SeqCst) {
            let event = self.mpv.wait(0.2);
            if event == Event::Shutdown {
                if !self.closing.load(Ordering::SeqCst) && !self.discard.load(Ordering::SeqCst) {
                    {
                        let mut session = lock(&self.session);
                        if session.active {
                            session.active = false;
                            emit(&*self.stage, session.generation, json!({ "t": "state", "v": "ended" }));
                            self.stage.set_awake(false);
                        }
                    }
                    // last, with the session released: whoever sees it joins this thread
                    self.quit.store(true, Ordering::SeqCst);
                }
                break;
            }
            let mut session = lock(&self.session);
            if let Event::Started { entry } = event {
                started = entry;
            }
            if !session.active {
                continue;
            }
            let generation = session.generation;
            let send = |value: Value| emit(&*self.stage, generation, value);
            let action = match event {
                Event::Log(line) => {
                    session.http_error = http_status(&line).or(session.http_error);
                    FinishAction::Continue
                }
                Event::FileLoaded if started == session.entry => {
                    session.loaded = true;
                    session.probe_error = None;
                    if let Some(seconds) = session.choices.seek.take() {
                        seek_to(&self.mpv, seconds);
                    }
                    for (kind, index) in std::mem::take(&mut session.choices.tracks) {
                        apply_track(&self.mpv, &kind, index);
                    }
                    send(json!({ "t": "ready" }));
                    FinishAction::Continue
                }
                // a plain playlist: its first item is what was asked for
                Event::Redirected { entry, first, count } if entry == session.entry => {
                    if count > 0 {
                        session.entry = first;
                        FinishAction::Continue
                    } else {
                        self.finish(&mut session, Some("empty playlist".into()))
                    }
                }
                Event::Ended { entry, error } if entry == session.entry => self.finish(&mut session, error),
                _ => {
                    // keep-open=always holds only a normal end of file; failed items end immediately with an empty next entry
                    if session.loaded && self.mpv.flag("eof-reached") {
                        self.finish(&mut session, None)
                    } else {
                        FinishAction::Continue
                    }
                }
            };
            match action {
                FinishAction::Retire => {
                    drop(session);
                    retire_instance_async(&self.engine, &self.retiring, &self.mpv);
                    break;
                }
                FinishAction::RetryWithFreshEngine {
                    generation,
                    master,
                    live,
                    options,
                    failed_variant,
                } => {
                    drop(session);
                    self.curl_used.store(false, Ordering::SeqCst);
                    retire_instance_async(&self.engine, &self.retiring, &self.mpv);
                    let weak = self.player.clone();
                    std::thread::spawn(move || {
                        if let Some(player) = weak.upgrade() {
                            player.open_fallback(
                                generation,
                                &master,
                                &options,
                                live,
                                failed_variant.as_deref(),
                            );
                        }
                    });
                    break;
                }
                FinishAction::Done | FinishAction::Continue => {}
            }
            if !session.loaded {
                continue;
            }
            let position = (self.mpv.number("time-pos").unwrap_or(0.0).max(0.0) * 1000.0) as u64;

            let state = if self.mpv.flag("paused-for-cache") || self.mpv.flag("seeking") {
                "buffering"
            } else if self.mpv.flag("pause") {
                "paused"
            } else {
                "playing"
            };
            if state != session.state {
                session.state = state;
                self.stage.set_awake(state != "paused");
                send(json!({ "t": "state", "v": state }));
            }

            let track_list = self.mpv.get("track-list").unwrap_or_default();
            let tracks = Value::Array(page_tracks(&track_list)).to_string();
            if tracks != session.tracks {
                session.tracks = tracks.clone();
                send(json!({ "t": "tracks", "list": page_tracks(&track_list) }));
            }

            // text subtitles are drawn by the page; image subtitles stay on the video
            let text_subtitles = !matches!(
                self.mpv.get("current-tracks/sub/codec").as_deref(),
                Some("hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle")
            );
            self.mpv.set("sub-visibility", if text_subtitles { "no" } else { "yes" });
            let subtitle = self.mpv.get("sub-text").filter(|_| text_subtitles).unwrap_or_default();
            if subtitle != session.subtitle {
                session.subtitle = subtitle.clone();
                let list: Vec<&str> = subtitle.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                let list = if list.is_empty() { vec![] } else { vec![list.join("\n")] };
                send(json!({ "t": "cues", "p": position, "list": list }));
            }

            let size = (
                self.mpv.number("video-params/w").unwrap_or(0.0) as u32,
                self.mpv.number("video-params/h").unwrap_or(0.0) as u32,
            );
            if size.0 > 0 && size != session.size {
                session.size = size;
                self.mpv.set("keepaspect", "no");
                send(json!({
                    "t": "quality", "w": size.0, "h": size.1,
                    "sar": self.mpv.number("video-params/par").unwrap_or(1.0),
                    "bitrate": self.mpv.number("video-bitrate").unwrap_or(0.0).round(),
                    "codec": self.mpv.get("current-tracks/video/codec").unwrap_or_default(),
                    "dropped": self.mpv.number("frame-drop-count").unwrap_or(0.0),
                }));
            }

            if last_time.elapsed() >= Duration::from_millis(500) {
                last_time = Instant::now();
                let duration = if session.live { 0.0 } else { self.mpv.number("duration").unwrap_or(0.0) };
                send(json!({
                    "t": "time", "p": position, "d": (duration * 1000.0) as u64,
                    "b": (self.mpv.number("demuxer-cache-duration").unwrap_or(0.0).max(0.0) * 1000.0) as u64,
                    "dr": self.mpv.number("frame-drop-count").unwrap_or(0.0),
                }));
            }
        }
    }
}

// against the real libmpv: exercised on Windows only so far
#[cfg(all(test, windows))]
mod engine_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_network_protocols_are_allowed_below_a_stream() {
        for url in ["http://a/b.m3u8", "HTTPS://a/b.ts", "rtsp://a/b", "rtmp://a/b", "udp://@239.0.0.1:1"] {
            assert!(!protocols(url).split(',').any(|p| p == "file"), "{url}");
        }
        assert_eq!(whitelist_option("http://a"), "protocol_whitelist=%30%http,https,tcp,tls,crypto,data");
    }

    #[test]
    fn a_refused_variant_goes_back_to_the_master_only_before_it_started() {
        let mut fallback = Some("http://a/master.m3u8".to_string());
        assert_eq!(retry_address(true, Some(403), &mut fallback), None);
        assert_eq!(retry_address(false, Some(404), &mut fallback), None);
        assert_eq!(retry_address(false, None, &mut fallback), None);
        assert_eq!(retry_address(false, Some(401), &mut fallback).as_deref(), Some("http://a/master.m3u8"));
        assert_eq!(retry_address(false, Some(401), &mut fallback), None, "once");

        // Resolved targets retry once on any refusal before first picture, never after.
        let mut resolved_fb = Some("http://panel/redir.m3u8".to_string());
        assert_eq!(retry_address_for(true, true, Some(404), &mut resolved_fb), None);
        assert_eq!(retry_address_for(false, true, Some(410), &mut resolved_fb).as_deref(), Some("http://panel/redir.m3u8"));
        assert_eq!(retry_address_for(false, true, None, &mut resolved_fb), None, "once");
        let mut drop_fb = Some("http://panel/drop.m3u8".to_string());
        assert_eq!(retry_address_for(false, true, None, &mut drop_fb).as_deref(), Some("http://panel/drop.m3u8"));
    }

    #[test]
    fn only_network_streams_are_opened() {
        for url in ["http://a/b.ts", "HTTPS://a/b.m3u8", "rtmp://a/b", "udp://239.0.0.1:1234"] {
            assert!(playable_url(url), "{url}");
        }
        for url in ["file:///etc/passwd", "C:\\video.ts", "av://lavfi:testsrc", "memory://x", "edl://a", ""] {
            assert!(!playable_url(url), "{url}");
        }
    }

    #[test]
    fn reads_the_http_status_of_a_log_line() {
        assert_eq!(http_status("http: HTTP error 403 Forbidden"), Some(403));
        assert_eq!(
            http_status("hls: parse_playlist error Server returned 401 Unauthorized (authorization failed)"),
            Some(401)
        );
        assert_eq!(http_status("Server returned 4XX Client Error"), None);
        assert_eq!(http_status("Failed to open."), None);
    }

    #[test]
    fn live_hls_uses_curl_while_live_ts_keeps_ffmpeg_http() {
        let curl = |url: &str, live: bool| {
            stream_settings(url, live).into_iter().find(|(k, _)| *k == "curl-enabled").expect("curl-enabled").1
        };
        assert_eq!(curl("http://a/live.m3u8", true), "yes");
        assert_eq!(curl("http://a/play?output=m3u8", true), "yes");
        assert_eq!(curl("http://a/live/u/p/1", true), "no");
        assert_eq!(curl("http://a/live/u/p/1.ts", true), "no");
        assert_eq!(curl("http://a/movie.mp4", false), "yes");
        assert_eq!(
            stream_settings_for("http://a/variant_without_ext", true, true)
                .into_iter()
                .find(|(k, _)| *k == "curl-enabled")
                .expect("curl-enabled")
                .1,
            "yes"
        );
    }

    #[test]
    fn tracks_are_listed_and_selected_by_the_page_index() {
        let list = r#"[{"id":1,"type":"video"},{"id":1,"type":"audio","lang":"por","selected":true},
            {"id":2,"type":"audio","lang":"eng","title":"English"},{"id":1,"type":"sub","lang":"spa"}]"#;
        let tracks = page_tracks(list);
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[1]["label"], "English");
        assert_eq!(tracks[2]["kind"], "subtitle");
        assert_eq!(mpv_track_id(list, 1), Some(2));
        assert_eq!(mpv_track_id(list, 2), Some(1));
        assert_eq!(mpv_track_id(list, 3), None);
    }

    #[cfg(windows)]
    #[test]
    fn joining_event_or_retiring_thread_does_not_hold_player_locks() {
        struct NoopStage;
        impl Stage for NoopStage {
            fn video_window(&self) -> Option<isize> { None }
            fn set_video_visible(&self, _v: bool) {}
            fn set_video_rect(&self, _x: f64, _y: f64, _w: f64, _h: f64, _c: f64) {}
            fn set_video_rect_clipped(&self, _s: layout::Rect, _c: layout::Rect, _cw: f64) {}
            fn run_script(&self, _s: String) {}
            fn set_awake(&self, _a: bool) {}
            fn filter_folder(&self) -> PathBuf { PathBuf::new() }
            fn hls_variant(&self, _u: &str, _a: &str, _l: bool, _c: &AtomicBool) -> HlsProbe { HlsProbe::default() }
            fn hold_background(&self) {}
        }

        let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor");
        let open_mpv = || {
            let mut opts = options(None);
            opts.extend([("vo", "null".into()), ("ao", "null".into())]);
            Arc::new(Mpv::open(&mpv::library_candidates(&vendor), &opts).expect("libmpv"))
        };
        let mut player = Player::new(Arc::new(NoopStage), vendor.clone());
        player.overrides = vec![("vo", "null".into()), ("ao", "null".into())];
        let player = Arc::new(player);

        // 1. finish_retiring must not hold `retiring` across join
        let p = Arc::clone(&player);
        let saw_retiring_unlocked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saw_retiring_unlocked);
        *lock(&player.retiring) = Some(std::thread::spawn(move || {
            flag.store(p.retiring.try_lock().is_ok(), Ordering::SeqCst);
        }));
        player.finish_retiring();
        assert!(saw_retiring_unlocked.load(Ordering::SeqCst), "finish_retiring held `retiring` lock during join");

        // 2. retire_sync must not hold `engine` across join
        let p = Arc::clone(&player);
        let saw_engine_unlocked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saw_engine_unlocked);
        *lock(&player.engine) = Some(EngineInstance {
            mpv: open_mpv(),
            discard: Arc::new(AtomicBool::new(true)),
            thread: std::thread::spawn(move || {
                flag.store(p.engine.try_lock().is_ok(), Ordering::SeqCst);
            }),
        });
        player.retire_sync();
        assert!(saw_engine_unlocked.load(Ordering::SeqCst), "retire_sync held `engine` lock during join");

        // 3. engine() on quit must not hold `audio_state` or `engine` across join
        let p = Arc::clone(&player);
        let saw_both_unlocked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saw_both_unlocked);
        *lock(&player.engine) = Some(EngineInstance {
            mpv: open_mpv(),
            discard: Arc::new(AtomicBool::new(true)),
            thread: std::thread::spawn(move || {
                let ok = p.engine.try_lock().is_ok() && p.audio_state.try_lock().is_ok();
                flag.store(ok, Ordering::SeqCst);
            }),
        });
        player.quit.store(true, Ordering::SeqCst);
        let _ = player.engine().expect("recreate after quit");
        assert!(saw_both_unlocked.load(Ordering::SeqCst), "engine() held lock during quit thread join");
        player.shutdown();
    }

    #[test]
    fn pause_seek_filter_and_track_do_not_hold_session_while_locking_engine() {
        struct NoopStage;
        impl Stage for NoopStage {
            fn video_window(&self) -> Option<isize> { None }
            fn set_video_visible(&self, _v: bool) {}
            fn set_video_rect(&self, _x: f64, _y: f64, _w: f64, _h: f64, _c: f64) {}
            fn set_video_rect_clipped(&self, _s: layout::Rect, _c: layout::Rect, _cw: f64) {}
            fn run_script(&self, _s: String) {}
            fn set_awake(&self, _a: bool) {}
            fn filter_folder(&self) -> PathBuf { PathBuf::new() }
            fn hls_variant(&self, _u: &str, _a: &str, _l: bool, _c: &AtomicBool) -> HlsProbe { HlsProbe::default() }
            fn hold_background(&self) {}
        }

        let player = Arc::new(Player::new(Arc::new(NoopStage), PathBuf::new()));
        lock(&player.session).loaded = true;
        let engine_guard = lock(&player.engine);
        let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut handles = Vec::new();
        for kind in 0..4 {
            let p = Arc::clone(&player);
            let s = Arc::clone(&started);
            handles.push(std::thread::spawn(move || {
                s.fetch_add(1, Ordering::SeqCst);
                match kind {
                    0 => p.pause(true),
                    1 => p.seek(1.0),
                    2 => { p.call("playerFilter", &[json!("bw")]); }
                    _ => p.select_track("audio", 0.0),
                }
            }));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while started.load(Ordering::SeqCst) < 4 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        let session_free = player.session.try_lock().is_ok();
        drop(engine_guard);
        for h in handles {
            let _ = h.join();
        }
        assert!(session_free, "a control call held `session` while waiting for `engine`");
    }

    #[cfg(windows)]
    #[test]
    fn retire_handover_holds_retiring_across_taking_engine() {
        struct NoopStage;
        impl Stage for NoopStage {
            fn video_window(&self) -> Option<isize> { None }
            fn set_video_visible(&self, _v: bool) {}
            fn set_video_rect(&self, _x: f64, _y: f64, _w: f64, _h: f64, _c: f64) {}
            fn set_video_rect_clipped(&self, _s: layout::Rect, _c: layout::Rect, _cw: f64) {}
            fn run_script(&self, _s: String) {}
            fn set_awake(&self, _a: bool) {}
            fn filter_folder(&self) -> PathBuf { PathBuf::new() }
            fn hls_variant(&self, _u: &str, _a: &str, _l: bool, _c: &AtomicBool) -> HlsProbe { HlsProbe::default() }
            fn hold_background(&self) {}
        }

        let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor");
        let open_mpv = || {
            let mut opts = options(None);
            opts.extend([("vo", "null".into()), ("ao", "null".into())]);
            Arc::new(Mpv::open(&mpv::library_candidates(&vendor), &opts).expect("libmpv"))
        };
        let player = Arc::new(Player::new(Arc::new(NoopStage), vendor.clone()));

        // Check both `retire_async` and `retire_instance_async`: neither may empty `engine`
        // before acquiring `retiring`.
        for use_instance_helper in [false, true] {
            let mpv = open_mpv();
            *lock(&player.engine) = Some(EngineInstance {
                mpv: Arc::clone(&mpv),
                discard: Arc::new(AtomicBool::new(true)),
                thread: std::thread::spawn(|| {}),
            });
            let retiring_guard = lock(&player.retiring);
            let p = Arc::clone(&player);
            let entered = Arc::new(AtomicBool::new(false));
            let e = Arc::clone(&entered);
            let h = std::thread::spawn(move || {
                e.store(true, Ordering::SeqCst);
                if use_instance_helper {
                    retire_instance_async(&p.engine, &p.retiring, &mpv);
                } else {
                    p.retire_async();
                }
            });
            let deadline = Instant::now() + Duration::from_secs(2);
            while !entered.load(Ordering::SeqCst) {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(100));
            let took_engine_early = player.engine.try_lock().is_ok_and(|g| g.is_none());
            drop(retiring_guard);
            let _ = h.join();
            player.retire_sync();
            assert!(!took_engine_early, "window existed where engine became None before retiring was held (helper={use_instance_helper})");
        }
        player.shutdown();
    }

    #[cfg(windows)]
    #[test]
    fn finish_clears_probe_error_on_cross_origin_fallback() {
        struct NoopStage;
        impl Stage for NoopStage {
            fn video_window(&self) -> Option<isize> { None }
            fn set_video_visible(&self, _v: bool) {}
            fn set_video_rect(&self, _x: f64, _y: f64, _w: f64, _h: f64, _c: f64) {}
            fn set_video_rect_clipped(&self, _s: layout::Rect, _c: layout::Rect, _cw: f64) {}
            fn run_script(&self, _s: String) {}
            fn set_awake(&self, _a: bool) {}
            fn filter_folder(&self) -> PathBuf { PathBuf::new() }
            fn hls_variant(&self, _u: &str, _a: &str, _l: bool, _c: &AtomicBool) -> HlsProbe { HlsProbe::default() }
            fn hold_background(&self) {}
        }

        let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor");
        let mut opts = options(None);
        opts.extend([("vo", "null".into()), ("ao", "null".into())]);
        let mpv = Arc::new(Mpv::open(&mpv::library_candidates(&vendor), &opts).expect("libmpv"));
        let player = Arc::new(Player::new(Arc::new(NoopStage), vendor));
        let curl_used = Arc::new(AtomicBool::new(true));
        let discard = Arc::new(AtomicBool::new(false));
        let events = EventLoop {
            mpv: Arc::clone(&mpv),
            player: Arc::downgrade(&player),
            stage: Arc::clone(&player.stage),
            session: Arc::clone(&player.session),
            engine: Arc::clone(&player.engine),
            retiring: Arc::clone(&player.retiring),
            closing: Arc::clone(&player.closing),
            quit: Arc::clone(&player.quit),
            discard,
            curl_used,
        };
        let mut session = Session {
            generation: 1,
            active: true,
            live: true,
            resolved: true,
            probe_error: Some(403),
            current_url: "http://edge.invalid/v.m3u8".into(),
            fallback: Some("http://panel.invalid/m.m3u8".into()),
            ..Session::default()
        };
        let action = events.finish(&mut session, Some("loading failed".into()));
        assert!(matches!(action, FinishAction::RetryWithFreshEngine { .. }));
        assert_eq!(session.probe_error, None);
    }

    #[cfg(windows)]
    #[test]
    fn finish_marks_discard_while_session_locked_and_engine_refuses_it() {
        struct NoopStage;
        impl Stage for NoopStage {
            fn video_window(&self) -> Option<isize> { None }
            fn set_video_visible(&self, _v: bool) {}
            fn set_video_rect(&self, _x: f64, _y: f64, _w: f64, _h: f64, _c: f64) {}
            fn set_video_rect_clipped(&self, _s: layout::Rect, _c: layout::Rect, _cw: f64) {}
            fn run_script(&self, _s: String) {}
            fn set_awake(&self, _a: bool) {}
            fn filter_folder(&self) -> PathBuf { PathBuf::new() }
            fn hls_variant(&self, _u: &str, _a: &str, _l: bool, _c: &AtomicBool) -> HlsProbe { HlsProbe::default() }
            fn hold_background(&self) {}
        }

        let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor");
        let open_mpv = || {
            let mut opts = options(None);
            opts.extend([("vo", "null".into()), ("ao", "null".into())]);
            Arc::new(Mpv::open(&mpv::library_candidates(&vendor), &opts).expect("libmpv"))
        };
        let mut player = Player::new(Arc::new(NoopStage), vendor.clone());
        player.overrides = vec![("vo", "null".into()), ("ao", "null".into())];
        let player = Arc::new(player);

        // 1. finish() returning Retire must mark `discard` before releasing `session`.
        let retire_discard = Arc::new(AtomicBool::new(false));
        let retire_events = EventLoop {
            mpv: open_mpv(),
            player: Arc::downgrade(&player),
            stage: Arc::clone(&player.stage),
            session: Arc::clone(&player.session),
            engine: Arc::clone(&player.engine),
            retiring: Arc::clone(&player.retiring),
            closing: Arc::clone(&player.closing),
            quit: Arc::clone(&player.quit),
            discard: Arc::clone(&retire_discard),
            curl_used: Arc::new(AtomicBool::new(true)),
        };
        let mut retire_session = Session { generation: 1, active: true, ..Session::default() };
        assert!(matches!(retire_events.finish(&mut retire_session, Some("failed".into())), FinishAction::Retire));
        assert!(retire_discard.load(Ordering::SeqCst), "finish returning Retire did not set discard before unlocking session");

        // 2. finish() returning RetryWithFreshEngine must also mark `discard` before releasing `session`.
        let retry_discard = Arc::new(AtomicBool::new(false));
        let retry_events = EventLoop {
            mpv: open_mpv(),
            player: Arc::downgrade(&player),
            stage: Arc::clone(&player.stage),
            session: Arc::clone(&player.session),
            engine: Arc::clone(&player.engine),
            retiring: Arc::clone(&player.retiring),
            closing: Arc::clone(&player.closing),
            quit: Arc::clone(&player.quit),
            discard: Arc::clone(&retry_discard),
            curl_used: Arc::new(AtomicBool::new(true)),
        };
        let mut retry_session = Session {
            generation: 2,
            active: true,
            live: true,
            resolved: true,
            http_error: Some(403),
            current_url: "http://edge.invalid/v.m3u8".into(),
            fallback: Some("http://panel.invalid/m.m3u8".into()),
            ..Session::default()
        };
        assert!(matches!(
            retry_events.finish(&mut retry_session, Some("failed".into())),
            FinishAction::RetryWithFreshEngine { .. }
        ));
        assert!(
            retry_discard.load(Ordering::SeqCst),
            "finish returning RetryWithFreshEngine did not set discard before unlocking session"
        );

        // 3. engine() must refuse a discarded instance sitting in `engine` and open a fresh one.
        let stale = open_mpv();
        *lock(&player.engine) = Some(EngineInstance {
            mpv: Arc::clone(&stale),
            discard: Arc::new(AtomicBool::new(true)),
            thread: std::thread::spawn(|| {}),
        });
        let fresh = player.engine().expect("fresh engine");
        assert!(!Arc::ptr_eq(&stale, &fresh), "engine() handed out a discarded instance");
        drop(stale);
        player.shutdown();
    }
}
