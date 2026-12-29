// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Tarsio for computers: a thin shell, the same model as the Android one. The page is the web
//! interface of `apps/tizen_web`, the core is the native `iptv_ffi` engine and the player is libmpv.
//! Everything the page reaches is served on its own origin (`tarsio`), so the web view gets no
//! Tauri IPC permission at all.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod filters;
mod layout;
mod mpv;
mod player;
mod power;
mod proxy;
mod secrets;
mod strings;
mod surface;
mod window_state;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use iptv_ffi::{AccessListener, AppSnapshot, Engine, EngineEvent, StateListener};
use serde_json::{json, Value};
use tauri::http::{Method, Request, Response};
use tauri::{AppHandle, DragDropEvent, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::player::{lock, Player, Stage};
use crate::strings::{texts, Lang};

const WINDOW: &str = "main";
const START_URL: &str = "tarsio://localhost/index.html";
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);
const REVEAL_LIMIT: Duration = Duration::from_secs(4);
const MAX_PLAYLIST_BYTES: u64 = 512 * 1024 * 1024;

/// State of the running app.
struct Shell {
    engine: Arc<Engine>,
    player: Arc<Player>,
    stage: Arc<WindowStage>,
    proxy: proxy::Proxy,
    geometry_file: PathBuf,
    /// Size and position of the window while neither maximized nor full screen.
    restored_geometry: Mutex<Option<window_state::Geometry>>,
    closing: AtomicBool,
    revealed: AtomicBool,
}

struct WindowStage {
    app: AppHandle,
    /// The data folder of the app.
    data: PathBuf,
    plane: OnceLock<surface::Plane>,
    rect: Mutex<Option<layout::Clipped>>,
    /// Last real client size: a minimized window reports zero.
    size: Mutex<(u32, u32)>,
}

impl WindowStage {
    fn window(&self) -> Option<WebviewWindow> {
        self.app.get_webview_window(WINDOW)
    }

    fn on_window_thread(&self, action: impl FnOnce() + Send + 'static) {
        // only fails when the app is already going away
        let _ = self.app.run_on_main_thread(action);
    }

    fn client_size(&self) -> Option<(u32, u32)> {
        remember_size(&self.size, || {
            self.window().and_then(|w| w.inner_size().ok()).map(|s| (s.width, s.height))
        })
    }

    /// Follows the window size: the backdrop covers it and the video keeps its share of it.
    fn relayout(&self) {
        let (Some(plane), Some((client_width, client_height))) = (self.plane.get().copied(), self.client_size()) else {
            return;
        };
        let (width, height) = (f64::from(client_width), f64::from(client_height));
        surface::place(plane.backdrop, 0, 0, client_width as i32, client_height as i32);
        // copied out: no lock is held while windows move
        let rect = *self.rect.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(placed) = rect {
            let pixels = layout::place_clipped(placed, width, height);
            surface::place(plane.clip, pixels.clip.0, pixels.clip.1, pixels.clip.2, pixels.clip.3);
            surface::place(plane.video, pixels.video.0, pixels.video.1, pixels.video.2, pixels.video.3);
        }
    }
}

/// Ends the process after `limit`, without running anything else of it: a normal exit would still
/// unload libmpv, which is what may be stuck.
fn terminate_after(limit: Duration) {
    std::thread::sleep(limit);
    #[cfg(windows)]
    // SAFETY: the handle of this process needs no closing; nothing runs after this.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), 0);
    }
    #[cfg(unix)]
    // SAFETY: `_exit` takes no pointers and does not return.
    unsafe {
        extern "C" {
            fn _exit(status: std::ffi::c_int) -> !;
        }
        _exit(0);
    }
}

/// The size `read` reports, or the last real one (a minimized window reports zero).
///
/// `read` asks the window thread and waits for it, and that thread takes `last` when the window is
/// resized: the lock is only taken after the answer, or both would wait for each other forever.
fn remember_size(last: &Mutex<(u32, u32)>, read: impl FnOnce() -> Option<(u32, u32)>) -> Option<(u32, u32)> {
    let current = read().filter(|(width, height)| *width > 0 && *height > 0);
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(size) = current {
        *last = size;
    }
    (last.0 > 0).then_some(*last)
}

impl Stage for WindowStage {
    fn video_window(&self) -> Option<isize> {
        self.plane.get().map(|plane| plane.video)
    }

    fn set_video_visible(&self, visible: bool) {
        let Some(plane) = self.plane.get().copied() else { return };
        self.on_window_thread(move || surface::show(plane.video, visible));
    }

    fn set_video_rect(&self, x: f64, y: f64, width: f64, height: f64, css_width: f64) {
        let rect = layout::Rect::new(x, y, width, height);
        self.set_video_rect_clipped(rect, rect, css_width);
    }

    fn set_video_rect_clipped(&self, surface: layout::Rect, clip: layout::Rect, css_width: f64) {
        let Some((client_width, client_height)) = self.client_size() else { return };
        if css_width <= 0.0 {
            return;
        }
        let placed = layout::clipped_shares(surface, clip, css_width, f64::from(client_width), f64::from(client_height));
        *self.rect.lock().unwrap_or_else(|e| e.into_inner()) = Some(placed);
        let app = self.app.clone();
        self.on_window_thread(move || {
            if let Some(shell) = app.try_state::<Shell>() {
                shell.stage.relayout();
            }
        });
    }

    fn run_script(&self, script: String) {
        if let Some(window) = self.window() {
            let _ = window.eval(script);
        }
    }

    fn set_awake(&self, awake: bool) {
        self.on_window_thread(move || power::keep_awake(awake));
    }

    fn filter_folder(&self) -> PathBuf {
        self.data.join("filters")
    }

    fn hls_variant(&self, url: &str, user_agent: &str, live: bool, cancel: &AtomicBool) -> iptv_core::hls::HlsProbe {
        // no larger than the screen the window is on
        let height = self.window().and_then(|w| w.current_monitor().ok().flatten()).map_or(0, |m| m.size().height);
        let Some(shell) = self.app.try_state::<Shell>() else {
            return iptv_core::hls::HlsProbe::default();
        };
        shell.engine.hls_target(url, user_agent, height, live, cancel)
    }

    fn retry_live_hls_variant(
        &self,
        url: &str,
        user_agent: &str,
        failed_variant: &str,
        cancel: &AtomicBool,
    ) -> iptv_core::hls::HlsProbe {
        let height = self
            .window()
            .and_then(|w| w.current_monitor().ok().flatten())
            .map_or(0, |m| m.size().height);
        let Some(shell) = self.app.try_state::<Shell>() else {
            return iptv_core::hls::HlsProbe::default();
        };
        shell
            .engine
            .retry_live_hls_target(url, user_agent, height, failed_variant, cancel)
    }

    fn hold_background(&self) {
        if let Some(shell) = self.app.try_state::<Shell>() {
            shell.engine.web_call("epg_hold".to_string(), "[]".to_string());
        }
    }
}

/// Engine events the page has to know about, as in the Android shell.
struct Listener {
    app: AppHandle,
}

impl Listener {
    fn run_script(&self, script: &str) {
        if let Some(window) = self.app.get_webview_window(WINDOW) {
            let _ = window.eval(script);
        }
    }
}

/// What the page is told when the core finishes background work; `None` for events it does not show.
fn page_script(event: &EngineEvent) -> Option<String> {
    let changed = "window.__tnThinChanged&&window.__tnThinChanged()";
    let status = |phase: &str, id: &str, msg: &str, code: &str| {
        let q = |v: &str| if v.is_empty() { "''".into() } else { serde_json::json!(v).to_string() };
        format!(
            "window.__tnThinSourceStatus&&window.__tnThinSourceStatus('{phase}',{},{},{});{changed}",
            q(id),
            q(msg),
            q(code),
        )
    };
    match event {
        EngineEvent::SourceRefreshStarted { source_id } => Some(status("download", source_id, "", "")),
        EngineEvent::SourceRefreshed { source_id, .. } => Some(status("done", source_id, "", "")),
        EngineEvent::SourceRefreshFailed { source_id, message, code } => Some(status("error", source_id, message, code)),
        EngineEvent::SourceRefreshEnded { source_id } => Some(status("idle", source_id, "", "")),
        EngineEvent::EpgImported { .. } => Some(changed.into()),
        EngineEvent::EpgFailed { message } => {
            Some(format!("window.__tnThinEpgFailed&&window.__tnThinEpgFailed({})", serde_json::json!(message)))
        }
        _ => None,
    }
}

impl StateListener for Listener {
    fn on_state(&self, _state: AppSnapshot) {}

    fn on_event(&self, event: EngineEvent) {
        if let Some(script) = page_script(&event) {
            if let Some(shell) = self.app.try_state::<Shell>() {
                shell.engine.web_call("invalidate".into(), "[]".into());
                self.run_script(&script);
            }
        }
    }
}

impl AccessListener for Listener {
    fn before_access_change(&self) -> bool {
        true
    }

    fn after_access_change(&self, _revision: u64, changed: bool) {
        let Some(shell) = self.app.try_state::<Shell>() else { return };
        if changed {
            let profile = shell.engine.pending_profile_id().unwrap_or_else(|| shell.engine.snapshot().profile_id);
            self.run_script(&format!(
                "window.__tnThinAccessChanged&&window.__tnThinAccessChanged('{profile}')"
            ));
        }
    }
}

fn language(app: &AppHandle) -> Lang {
    app.try_state::<Shell>().map_or(Lang::En, |shell| Lang::from_tag(&shell.engine.snapshot().language))
}

/// macOS needs a menu for the system shortcuts (copy, paste, quit); elsewhere there is none.
#[cfg(target_os = "macos")]
fn mac_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, PredefinedMenuItem as Item, Submenu};
    let quit = Item::quit(app, Some(texts(language(app)).quit))?;
    let app_menu = Submenu::with_items(app, "Tarsio", true, &[&quit])?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[&Item::cut(app, None)?, &Item::copy(app, None)?, &Item::paste(app, None)?, &Item::select_all(app, None)?],
    )?;
    Menu::with_items(app, &[&app_menu, &edit])
}

fn set_fullscreen(app: &AppHandle, fullscreen: bool) {
    let Some(window) = app.get_webview_window(WINDOW) else { return };
    let _ = window.set_fullscreen(fullscreen);
}

fn toggle_maximize(window: &WebviewWindow) {
    let _ = if window.is_maximized().unwrap_or(false) { window.unmaximize() } else { window.maximize() };
}

/// Shows the window once the page has something to show (or the fallback gave up waiting).
fn reveal(app: &AppHandle) {
    let Some(shell) = app.try_state::<Shell>() else { return };
    if shell.revealed.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let (Some(window), Some(shell)) = (handle.get_webview_window(WINDOW), handle.try_state::<Shell>()) else {
            return;
        };
        // what a first run, which starts maximized, goes back to
        remember_geometry(&window.as_ref().window(), &shell);
        let maximize = restore_geometry(&window, &shell.geometry_file);
        let _ = window.show();
        // after showing: a window maximized while hidden forgets where it goes back to
        if maximize {
            let _ = window.maximize();
        }
        shell.stage.relayout();
        let _ = window.set_focus();
    });
}

fn is_fullscreen(app: &AppHandle) -> bool {
    app.get_webview_window(WINDOW).and_then(|w| w.is_fullscreen().ok()).unwrap_or(false)
}

fn is_playlist(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"))
}

/// The first playlist file among command line arguments given in `folder`.
fn playlist_argument(arguments: impl Iterator<Item = PathBuf>, folder: &Path) -> Option<PathBuf> {
    arguments.filter(|p| is_playlist(p)).map(|p| folder.join(p)).find(|p| p.is_file())
}

fn read_playlist(path: &Path, too_large: &str) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_PLAYLIST_BYTES {
        return Err(too_large.into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn warn(app: &AppHandle, message: String) {
    app.dialog().message(message).title("Tarsio").kind(MessageDialogKind::Warning).show(|_| {});
}

/// Adding a list is a sensitive action, as in the page: not while a profile waits for its PIN.
fn may_import(app: &AppHandle, shell: &Shell) -> bool {
    let allowed = shell.engine.web_call("sensitive_allowed".into(), "[]".into()) == "b1";
    if !allowed {
        warn(app, texts(language(app)).locked.into());
    }
    allowed
}

/// Imports a playlist file chosen or dropped by the user and makes it the active source.
fn import_playlist(app: AppHandle, path: PathBuf) {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(shell) = app.try_state::<Shell>() else { return };
        if !may_import(&app, &shell) {
            return;
        }
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("M3U").to_string();
        let imported = read_playlist(&path, texts(language(&app)).too_large)
            .and_then(|bytes| shell.engine.add_source_m3u_bytes(name, bytes).map_err(|e| e.to_string()));
        match imported {
            Ok(id) => {
                shell.engine.set_active_source(id);
                shell.engine.web_call("invalidate".into(), "[]".into());
                if let Some(window) = app.get_webview_window(WINDOW) {
                    let _ = window.eval("window.__tnThinChanged&&window.__tnThinChanged()");
                }
            }
            Err(error) => {
                let t = texts(language(&app));
                app.dialog()
                    .message(format!("{}\n\n{error}", t.open_failed))
                    .title("Tarsio")
                    .kind(MessageDialogKind::Error)
                    .show(|_| {});
            }
        }
    });
}

fn choose_playlist(app: &AppHandle) {
    if app.try_state::<Shell>().is_none_or(|shell| !may_import(app, &shell)) {
        return;
    }
    let t = texts(language(app));
    let handle = app.clone();
    let mut dialog = app.dialog().file().add_filter(t.playlist_files, &["m3u", "m3u8"]);
    if let Some(window) = app.get_webview_window(WINDOW) {
        dialog = dialog.set_parent(&window);
    }
    dialog.pick_file(move |file| {
        if let Some(path) = file.and_then(|f| f.into_path().ok()) {
            import_playlist(handle, path);
        }
    });
}

/// `window.TarsioCore.call(method, argsJson)`.
fn core_call(shell: &Shell, body: &[u8]) -> String {
    let (method, args): (String, String) = match serde_json::from_slice(body) {
        Ok(call) => call,
        Err(_) => return "u".into(),
    };
    match method.as_str() {
        "device_profile" => "snormal".into(),
        // timing marks and the Android home screen have no meaning here
        "mark" | "home_refresh" | "discard_home_link" | "take_home_link" | "resolve_home_link" => "u".into(),
        _ => {
            let reply = shell.engine.web_call(method.clone(), args);
            page_reply(&method, reply)
        }
    }
}

/// What the page gets for a core reply. An error (`e...`) is neutral for the page, except for
/// `dispatch`: the page shows why the action was refused instead of taking it as done.
fn page_reply(method: &str, reply: String) -> String {
    if !reply.starts_with('e') {
        return reply;
    }
    // the method only: the reason may quote an address with a user name and password
    eprintln!("core: {} failed", method.chars().take(60).collect::<String>());
    if method != "dispatch" {
        return "u".into();
    }
    // as the Android bridge does: short, and without line breaks or control characters
    let reason = reply[1..].chars().take(120).map(|c| if c.is_control() { ' ' } else { c });
    std::iter::once('e').chain(reason).collect()
}

/// `window.TarsioNative` and the shortcuts of the shell.
fn native_call(app: &AppHandle, shell: &Shell, body: &[u8]) -> Value {
    let call: Vec<Value> = serde_json::from_slice(body).unwrap_or_default();
    let Some((method, args)) = call.split_first() else { return Value::Null };
    match method.as_str().unwrap_or_default() {
        "isPlaying" => json!(shell.player.is_active()),
        "pageStarted" => {
            if shell.player.is_active() {
                shell.player.call("playerStop", &[]);
            }
            Value::Null
        }
        "toggleFullscreen" => {
            set_fullscreen(app, !is_fullscreen(app));
            Value::Null
        }
        "leaveFullscreen" => {
            let was = is_fullscreen(app);
            if was {
                set_fullscreen(app, false);
            }
            json!(was)
        }
        "minimizeWindow" | "toggleMaximize" | "dragWindow" => {
            if let Some(window) = app.get_webview_window(WINDOW) {
                match method.as_str().unwrap_or_default() {
                    "minimizeWindow" => drop(window.minimize()),
                    "dragWindow" => drop(window.start_dragging()),
                    _ => toggle_maximize(&window),
                }
            }
            Value::Null
        }
        "windowState" => {
            let maximized = app.get_webview_window(WINDOW).and_then(|w| w.is_maximized().ok()).unwrap_or(false);
            json!({ "maximized": maximized, "fullscreen": is_fullscreen(app) })
        }
        "pageReady" => {
            reveal(app);
            Value::Null
        }
        "openPlaylist" => {
            choose_playlist(app);
            Value::Null
        }
        "exitApp" => {
            if let Some(window) = app.get_webview_window(WINDOW) {
                let _ = window.close();
            }
            Value::Null
        }
        method => shell.player.call(method, args),
    }
}

fn content_security_policy() -> String {
    // the server configured for the build, so that pairing and the account can reach it
    let server = option_env!("VITE_RELAY_URL")
        .and_then(|raw| url::Url::parse(raw).ok())
        .and_then(|u| u.host_str().map(|host| match u.port() {
            Some(port) => format!(" https://{host}:{port} wss://{host}:{port}"),
            None => format!(" https://{host} wss://{host}"),
        }))
        .unwrap_or_default();
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
         font-src 'self'; media-src 'self' blob:; worker-src 'self' blob:; connect-src 'self'{server}; \
         frame-src 'none'; object-src 'none'; base-uri 'self'; form-action 'none'"
    )
}

/// The look of the computer interface. Only this shell serves it: the TV package never carries it.
const DESKTOP_CSS: &str = include_str!("../../tizen_web/src/ui/desktop.css");

fn respond(status: u16, content_type: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", content_security_policy())
        .body(Cow::Owned(body))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

fn serve(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path();
    let shell = app.try_state::<Shell>();
    match (request.method(), path, shell) {
        (&Method::POST, "/__core", Some(shell)) => {
            respond(200, "text/plain; charset=utf-8", core_call(&shell, request.body()).into_bytes())
        }
        (&Method::POST, "/__native", Some(shell)) => respond(
            200,
            "application/json",
            native_call(app, &shell, request.body()).to_string().into_bytes(),
        ),
        (&Method::GET, "/__proxy", Some(shell)) => {
            let answer = shell.proxy.fetch(request.uri().query().unwrap_or_default());
            respond(answer.status, &answer.content_type, answer.body)
        }
        (&Method::GET, "/desktop.css", _) => respond(200, "text/css; charset=utf-8", DESKTOP_CSS.into()),
        (&Method::GET, _, _) => match app.asset_resolver().get(path.to_string()) {
            Some(asset) if asset.mime_type == "text/html" => {
                respond(200, "text/html; charset=utf-8", classic_scripts(&asset.bytes))
            }
            Some(asset) => respond(200, &asset.mime_type, asset.bytes),
            None => respond(404, "text/plain", Vec::new()),
        },
        _ => respond(405, "text/plain", Vec::new()),
    }
}

/// The page as the computer needs it. The bundle is a classic script (IIFE) that resolves its images
/// from `document.currentScript`, which a module script does not have (the Tizen packaging makes the
/// same swap); the two lines that only a Samsung TV uses are dropped, as they only log errors here.
fn classic_scripts(html: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(html)
        .replace(r#"<script type="module" crossorigin src="#, "<script defer src=")
        .lines()
        .filter(|line| !line.contains("$WEBAPIS/") && !line.contains("application/avplayer"))
        .collect::<Vec<_>>()
        .join("\n")
        // last in the document: it wins over the styles the bundle adds to the head
        .replace("</body>", "<link rel=\"stylesheet\" href=\"./desktop.css\"></body>")
        .into_bytes()
}

/// The page may only be the app itself.
fn is_app_url(url: &url::Url) -> bool {
    match url.scheme() {
        "tarsio" => url.host_str() == Some("localhost"),
        "http" => url.host_str() == Some("tarsio.localhost"),
        _ => false,
    }
}

/// Puts the window where it was; the answer is whether it is to be maximized after that.
fn restore_geometry(window: &WebviewWindow, file: &Path) -> bool {
    let Some(saved) = window_state::load(file) else {
        // first run
        return true;
    };
    let on_screen = window.available_monitors().unwrap_or_default().iter().any(|m| {
        let (position, size) = (m.position(), m.size());
        window_state::visible_on(saved, (position.x, position.y, size.width, size.height))
    });
    if !on_screen {
        return false;
    }
    let _ = window.set_size(tauri::PhysicalSize::new(saved.width, saved.height));
    let _ = window.set_position(tauri::PhysicalPosition::new(saved.x, saved.y));
    saved.maximized
}

/// The window as it is now; nothing while full screen or minimized.
fn current_geometry(window: &tauri::Window) -> Option<window_state::Geometry> {
    if window.is_fullscreen().unwrap_or(true) || window.is_minimized().unwrap_or(true) {
        return None;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else { return None };
    Some(window_state::Geometry { x: position.x, y: position.y, width: size.width, height: size.height, maximized })
}

fn remember_geometry(window: &tauri::Window, shell: &Shell) {
    if let Some(now) = current_geometry(window).filter(|g| !g.maximized) {
        *lock(&shell.restored_geometry) = Some(now);
    }
}

fn save_geometry(window: &tauri::Window, shell: &Shell) {
    let restored = *lock(&shell.restored_geometry);
    if let Some(geometry) = current_geometry(window).and_then(|now| window_state::to_save(now, restored)) {
        window_state::save(&shell.geometry_file, geometry);
    }
}

/// Tells the user why there is no window, then quits. On a thread of its own: `setup` runs on the
/// window thread, which has to stay free to show the dialog it would be waiting for.
fn report_start_failure(app: AppHandle, error: String) {
    std::thread::spawn(move || {
        let t = texts(Lang::from_tag("en"));
        app.dialog()
            .message(format!("{}\n\n{error}", t.start_failed))
            .title("Tarsio")
            .kind(MessageDialogKind::Error)
            .blocking_show();
        app.exit(1);
    });
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    // an explicit data folder, for portable use and tests
    let custom_data = std::env::var_os("TARSIO_DATA_DIR").map(PathBuf::from);
    let data = match &custom_data {
        Some(dir) => dir.clone(),
        None => app.path().app_data_dir()?,
    };
    std::fs::create_dir_all(&data)?;
    let exe_dir = std::env::current_exe()?.parent().map(Path::to_path_buf).unwrap_or_default();
    let resources = app.path().resource_dir().unwrap_or_else(|_| exe_dir.clone());
    let library_dir = if resources.join("libmpv-2.dll").is_file() { resources } else { exe_dir };

    let vault_ready = secrets::Vault::available();
    let engine = match Engine::new(
        data.join("core").to_string_lossy().into_owned(),
        Arc::new(secrets::Vault),
        format!("Tarsio/{}", env!("CARGO_PKG_VERSION")),
    ) {
        Ok(engine) => engine,
        Err(error) => {
            report_start_failure(handle, error.to_string());
            return Ok(());
        }
    };

    let stage = Arc::new(WindowStage { app: handle.clone(), data: data.clone(), plane: OnceLock::new(), rect: Mutex::default(), size: Mutex::default() });
    let geometry_file = data.join("window.json");
    app.manage(Shell {
        engine: Arc::clone(&engine),
        player: Arc::new(Player::new(Arc::clone(&stage) as Arc<dyn Stage>, library_dir)),
        stage: Arc::clone(&stage),
        proxy: proxy::Proxy::new(),
        geometry_file: geometry_file.clone(),
        restored_geometry: Mutex::new(window_state::load(&geometry_file)),
        closing: AtomicBool::new(false),
        revealed: AtomicBool::new(false),
    });
    engine.set_listener(Some(Arc::new(Listener { app: handle.clone() })));
    engine.set_access_listener(Some(Arc::new(Listener { app: handle.clone() })));

    let start: url::Url = START_URL.parse()?;
    let mut builder = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::CustomProtocol(start))
        .title("Tarsio")
        .inner_size(1280.0, 800.0)
        .min_inner_size(800.0, 540.0)
        .visible(false)
        .initialization_script(include_str!("shell.js"))
        // no F5, Ctrl+R, zoom or print shortcuts of the browser underneath
        .browser_accelerator_keys(false)
        .on_navigation(is_app_url)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
    if let Some(dir) = &custom_data {
        builder = builder.data_directory(dir.join("webview"));
    }
    // Windows ignores the alpha for the window (opaque black) and honours it for the web view, which
    // is what lets the video plane show through; `transparent(true)` would leave the window without
    // a surface of its own. Elsewhere the video has its own window and the page stays opaque.
    let alpha = if cfg!(windows) { 0 } else { 255 };
    builder = builder.background_color(tauri::window::Color(13, 27, 48, alpha));
    // the page draws its own title bar; macOS keeps its buttons over the page
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.decorations(false).shadow(true);
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true).menu(mac_menu(&handle)?);
    }
    let window = builder.build()?;
    #[cfg(windows)]
    if let Some(plane) = surface::create(window.hwnd()?.0 as isize) {
        let _ = stage.plane.set(plane);
    }
    // shown by the page's first paint; never later than this
    let late = handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(REVEAL_LIMIT);
        reveal(&late);
    });

    if !vault_ready {
        let t = texts(language(&handle));
        app.dialog()
            .message(t.vault_missing)
            .title(t.vault_title)
            .kind(MessageDialogKind::Warning)
            .show(|_| {});
    }
    // "open with" or a path on the command line
    let arguments = std::env::args_os().skip(1).map(PathBuf::from);
    if let Some(path) = playlist_argument(arguments, Path::new("")) {
        import_playlist(handle, path);
    }
    Ok(())
}

fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    let app = window.app_handle();
    let Some(shell) = app.try_state::<Shell>() else { return };
    match event {
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            remember_geometry(window, &shell);
            shell.stage.relayout();
        }
        WindowEvent::Moved(_) => remember_geometry(window, &shell),
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            match paths.iter().find(|p| is_playlist(p)) {
                Some(path) => import_playlist(app.clone(), path.clone()),
                None if !paths.is_empty() => warn(app, texts(language(app)).not_a_playlist.into()),
                None => {}
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if !shell.closing.swap(true, Ordering::SeqCst) {
                save_geometry(window, &shell);
                let _ = window.hide();
                // away from the window thread, which libmpv needs while it closes its video window
                // whatever libmpv does while closing, no process stays behind the closed window
                std::thread::spawn(|| terminate_after(SHUTDOWN_LIMIT));
                let app = app.clone();
                std::thread::spawn(move || {
                    if let Some(shell) = app.try_state::<Shell>() {
                        shell.player.shutdown();
                    }
                    app.exit(0);
                });
            }
        }
        _ => {}
    }
}

fn main() {
    let result = tauri::Builder::default()
        // one instance: two would share the database and could open two streams
        .plugin(tauri_plugin_single_instance::init(|app, args, folder| {
            if let Some(window) = app.get_webview_window(WINDOW) {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            // relative to the folder the second instance was started in
            if let Some(path) = playlist_argument(args.iter().skip(1).map(PathBuf::from), Path::new(&folder)) {
                import_playlist(app.clone(), path);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("tarsio", |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(serve(&app, &request)));
        })
        .on_window_event(on_window_event)
        .setup(setup)
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("tarsio: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_page_hears_about_the_guide() {
        use iptv_ffi::EngineEvent;
        let imported = super::page_script(&EngineEvent::EpgImported { programmes: 2 }).unwrap();
        assert!(imported.contains("__tnThinChanged()"), "{imported}");
        let failed = super::page_script(&EngineEvent::EpgFailed { message: "sem \"resposta\"".into() }).unwrap();
        assert!(failed.contains("__tnThinEpgFailed(\"sem \\\"resposta\\\"\")"), "{failed}");
        assert!(super::page_script(&EngineEvent::ImdbChanged).is_none());
    }

    use super::*;

    #[test]
    fn the_window_is_asked_for_its_size_without_a_lock_held() {
        let last = Mutex::new((0, 0));
        let read = || {
            assert!(last.try_lock().is_ok(), "the window thread would deadlock on this lock");
            Some((800, 600))
        };
        assert_eq!(remember_size(&last, read), Some((800, 600)));
        assert_eq!(remember_size(&last, || Some((0, 0))), Some((800, 600)));
        assert_eq!(remember_size(&Mutex::new((0, 0)), || None), None);
    }

    #[test]
    fn a_relative_playlist_argument_is_found_in_the_folder_it_was_given_in() {
        let folder = std::env::temp_dir().join(format!("tarsio-args-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::write(folder.join("list.m3u"), "#EXTM3U").expect("file");
        let arguments = || ["--flag", "missing.m3u", "list.m3u"].map(PathBuf::from).into_iter();
        assert_eq!(playlist_argument(arguments(), &folder), Some(folder.join("list.m3u")));
        assert_eq!(playlist_argument(arguments(), Path::new("")), None);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Set for the child process of the test below.
    const HANG: &str = "TARSIO_TEST_HANG";

    #[test]
    fn a_stuck_process_is_ended_after_the_limit() {
        if std::env::var_os(HANG).is_some() {
            std::thread::spawn(|| terminate_after(Duration::from_millis(300)));
            loop {
                std::thread::park();
            }
        }
        let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", "tests::a_stuck_process_is_ended_after_the_limit"])
            .env(HANG, "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("child");
        let started = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("child") {
                break status;
            }
            if started.elapsed() > Duration::from_secs(20) {
                let _ = child.kill();
                panic!("the stuck process was not ended");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success(), "{status}");
    }

    #[test]
    fn a_refused_action_reaches_the_page_and_other_errors_do_not() {
        assert_eq!(page_reply("dispatch", "edispatch: PIN".into()), "edispatch: PIN");
        assert_eq!(page_reply("items_page", "eitems_page: detail".into()), "u");
        assert_eq!(page_reply("dispatch", "s[]".into()), "s[]");
        let long = page_reply("dispatch", format!("edispatch: a\n\tb {}", "\u{e9}".repeat(300)));
        assert!(long.starts_with("edispatch: a  b "), "{long}");
        assert_eq!(long.chars().count(), 121);
    }

    #[test]
    fn module_scripts_become_classic() {
        let html = br#"<head><script type="module" crossorigin src="./assets/a.js"></script></head>"#;
        assert_eq!(classic_scripts(html), br#"<head><script defer src="./assets/a.js"></script></head>"#);
    }

    #[test]
    fn the_samsung_only_lines_of_the_page_are_dropped() {
        let html = include_str!("../../tizen_web/index.html");
        let served = String::from_utf8(classic_scripts(html.as_bytes())).expect("utf-8");
        assert!(html.contains("$WEBAPIS/") && !served.contains("$WEBAPIS/") && !served.contains("avplayer"));
        assert!(served.contains(r#"<div id="app"></div>"#));
    }

    #[test]
    fn the_computer_stylesheet_is_the_last_thing_in_the_page() {
        let html = include_str!("../../tizen_web/index.html");
        let served = String::from_utf8(classic_scripts(html.as_bytes())).expect("utf-8");
        assert!(served.contains(r#"<link rel="stylesheet" href="./desktop.css"></body>"#));
        assert!(!html.contains("desktop.css"), "the TV page must not carry it");
    }

    #[test]
    fn only_the_app_origin_may_be_navigated_to() {
        for url in ["tarsio://localhost/index.html", "http://tarsio.localhost/index.html"] {
            assert!(is_app_url(&url.parse().expect("url")), "{url}");
        }
        for url in ["https://tarsio.localhost/", "http://localhost/", "http://tarsio.localhost.example/", "file:///a"] {
            assert!(!is_app_url(&url.parse().expect("url")), "{url}");
        }
    }

    #[test]
    fn source_and_epg_events_forward_status_scripts_to_the_page() {
        let started = page_script(&EngineEvent::SourceRefreshStarted { source_id: "s1".into() }).expect("started");
        assert!(started.contains(r#"__tnThinSourceStatus('download',"s1",'','')"#), "{started}");

        let done = page_script(&EngineEvent::SourceRefreshed { source_id: "s1".into(), channels: 3, movies: 2, series: 1 }).expect("done");
        assert!(done.contains(r#"__tnThinSourceStatus('done',"s1",'','')"#), "{done}");
        assert!(done.contains("__tnThinChanged"), "{done}");

        let failed = page_script(&EngineEvent::SourceRefreshFailed {
            source_id: "s1".into(),
            message: "wrong \"auth\"".into(),
            code: "auth".into(),
        }).expect("failed");
        assert!(failed.contains(r#"__tnThinSourceStatus('error',"s1","wrong \"auth\"","auth")"#), "{failed}");
        assert!(failed.contains("__tnThinChanged"), "{failed}");

        let ended = page_script(&EngineEvent::SourceRefreshEnded { source_id: "s1".into() }).expect("ended");
        assert!(ended.contains(r#"__tnThinSourceStatus('idle',"s1",'','')"#), "{ended}");
        assert!(ended.contains("__tnThinChanged"), "{ended}");

        let epg_ok = page_script(&EngineEvent::EpgImported { programmes: 2 }).expect("epg");
        assert!(epg_ok.contains("__tnThinChanged"), "{epg_ok}");

        let epg_err = page_script(&EngineEvent::EpgFailed { message: "bad xml".into() }).expect("epg err");
        assert!(epg_err.contains(r#"__tnThinEpgFailed("bad xml")"#), "{epg_err}");

        assert!(page_script(&EngineEvent::ImdbChanged).is_none());
        assert!(page_script(&EngineEvent::TmdbChanged).is_none());
    }
}
