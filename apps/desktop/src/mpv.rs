// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! The few libmpv client API calls the player needs, loaded at run time so that building needs no
//! import library. See `mpv/client.h`; the client API is thread safe.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

use libloading::Library;

type Handle = *mut c_void;

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
struct RawStartFile {
    playlist_entry_id: i64,
}

#[repr(C)]
struct RawLog {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct RawHook {
    name: *const c_char,
    id: u64,
}

/// Events the player reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    None,
    Shutdown,
    Log(String),
    /// Playlist entry `entry` started to open.
    Started { entry: i64 },
    FileLoaded,
    /// The entry stopped by itself: end of stream (`error` = `None`) or failure.
    Ended { entry: i64, error: Option<String> },
    /// The entry was a playlist: it was replaced by `count` entries starting at `first`.
    Redirected { entry: i64, first: i64, count: i32 },
    /// Stopped or replaced by a command of ours.
    Stopped,
    Other,
}

struct Api {
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait_event: unsafe extern "C" fn(Handle, f64) -> *const RawEvent,
    request_log_messages: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    hook_add: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    hook_continue: unsafe extern "C" fn(Handle, u64) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

pub struct Mpv {
    api: Api,
    handle: Handle,
    // must outlive the function pointers above
    _library: Library,
}

// SAFETY: every libmpv client function used here may be called from any thread.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

/// Where the library may be, in order: shipped with the app, then (Linux) the distribution package.
pub fn library_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        // full path only: never resolved through the DLL search path
        vec![exe_dir.join("libmpv-2.dll")]
    }
    #[cfg(target_os = "macos")]
    {
        vec![
            exe_dir.join("../Frameworks/libmpv.2.dylib"),
            exe_dir.join("libmpv.2.dylib"),
        ]
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = exe_dir;
        vec![PathBuf::from("libmpv.so.2"), PathBuf::from("libmpv.so.1")]
    }
}

macro_rules! symbol {
    ($library:expr, $name:literal) => {
        *$library.get(concat!($name, "\0").as_bytes()).map_err(|e| format!("{}: {e}", $name))?
    };
}

impl Mpv {
    /// Loads libmpv, applies `options` and initializes a player instance.
    pub fn open(candidates: &[PathBuf], options: &[(&str, String)]) -> Result<Self, String> {
        let mut failure = String::from("libmpv not found");
        let mut library = None;
        for path in candidates {
            // SAFETY: libmpv has no initialization side effects beyond the usual ones.
            match unsafe { Library::new(path) } {
                Ok(found) => {
                    library = Some(found);
                    break;
                }
                Err(e) => failure = format!("libmpv: {e}"),
            }
        }
        let library = library.ok_or(failure)?;
        // libmpv requires the C numeric locale; toolkits change it on Linux
        #[cfg(unix)]
        // SAFETY: called before the player instance exists.
        unsafe {
            libc_setlocale_numeric_c();
        }
        // SAFETY: the signatures mirror mpv/client.h.
        let api = unsafe {
            Api {
                create: symbol!(library, "mpv_create"),
                initialize: symbol!(library, "mpv_initialize"),
                terminate_destroy: symbol!(library, "mpv_terminate_destroy"),
                set_option_string: symbol!(library, "mpv_set_option_string"),
                command: symbol!(library, "mpv_command"),
                set_property_string: symbol!(library, "mpv_set_property_string"),
                get_property_string: symbol!(library, "mpv_get_property_string"),
                free: symbol!(library, "mpv_free"),
                wait_event: symbol!(library, "mpv_wait_event"),
                request_log_messages: symbol!(library, "mpv_request_log_messages"),
                hook_add: symbol!(library, "mpv_hook_add"),
                hook_continue: symbol!(library, "mpv_hook_continue"),
                error_string: symbol!(library, "mpv_error_string"),
            }
        };
        // SAFETY: plain constructor.
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create failed".into());
        }
        let mpv = Self { api, handle, _library: library };
        for (name, value) in options {
            let (name, value) = (cstring(name), cstring(value));
            // SAFETY: valid handle and NUL-terminated strings. Unknown options are not fatal.
            unsafe { (mpv.api.set_option_string)(mpv.handle, name.as_ptr(), value.as_ptr()) };
        }
        // SAFETY: valid handle, not yet initialized.
        let code = unsafe { (mpv.api.initialize)(mpv.handle) };
        if code < 0 {
            return Err(mpv.describe(code));
        }
        let level = cstring("warn");
        // SAFETY: valid handle and string.
        unsafe { (mpv.api.request_log_messages)(mpv.handle, level.as_ptr()) };
        let hook = cstring("on_load");
        // SAFETY: valid handle and NUL-terminated hook name.
        let code = unsafe { (mpv.api.hook_add)(mpv.handle, 0, hook.as_ptr(), 0) };
        if code < 0 {
            return Err(mpv.describe(code));
        }
        Ok(mpv)
    }

    fn describe(&self, code: c_int) -> String {
        // SAFETY: returns a static string for any code.
        unsafe { CStr::from_ptr((self.api.error_string)(code)).to_string_lossy().into_owned() }
    }

    /// Runs a command given as separate arguments (no string parsing, so URLs cannot inject anything).
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstring(a)).collect();
        let mut pointers: Vec<*const c_char> = owned.iter().map(|a| a.as_ptr()).collect();
        pointers.push(std::ptr::null());
        // SAFETY: NULL-terminated array of strings that outlive the call.
        let code = unsafe { (self.api.command)(self.handle, pointers.as_ptr()) };
        if code < 0 {
            Err(self.describe(code))
        } else {
            Ok(())
        }
    }

    pub fn set(&self, name: &str, value: &str) {
        let _ = self.try_set(name, value);
    }

    /// Sets `name` to `value`, returning `false` if libmpv rejected or does not know the property.
    pub fn try_set(&self, name: &str, value: &str) -> bool {
        let (name, value) = (cstring(name), cstring(value));
        // SAFETY: valid handle and strings.
        unsafe { (self.api.set_property_string)(self.handle, name.as_ptr(), value.as_ptr()) >= 0 }
    }

    pub fn get(&self, name: &str) -> Option<String> {
        let name = cstring(name);
        // SAFETY: valid handle and string; the result is owned by us and freed below.
        unsafe {
            let raw = (self.api.get_property_string)(self.handle, name.as_ptr());
            if raw.is_null() {
                return None;
            }
            let value = CStr::from_ptr(raw).to_string_lossy().into_owned();
            (self.api.free)(raw.cast());
            Some(value)
        }
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.get(name).and_then(|v| v.parse().ok())
    }

    pub fn flag(&self, name: &str) -> bool {
        self.get(name).as_deref() == Some("yes")
    }

    /// Waits for the next event. Only one thread may call this.
    pub fn wait(&self, seconds: f64) -> Event {
        // SAFETY: the event and its data stay valid until the next call from this thread.
        unsafe {
            let raw = (self.api.wait_event)(self.handle, seconds);
            if raw.is_null() {
                return Event::None;
            }
            let event = &*raw;
            match event.event_id {
                0 => Event::None,
                1 => Event::Shutdown,
                2 => {
                    let log = &*(event.data as *const RawLog);
                    Event::Log(CStr::from_ptr(log.text).to_string_lossy().trim().to_string())
                }
                6 => Event::Started { entry: (*(event.data as *const RawStartFile)).playlist_entry_id },
                7 => {
                    let end = &*(event.data as *const RawEndFile);
                    let entry = end.playlist_entry_id;
                    match end.reason {
                        0 => Event::Ended { entry, error: None },
                        4 => Event::Ended { entry, error: Some(self.describe(end.error)) },
                        5 => Event::Redirected {
                            entry,
                            first: end.playlist_insert_id,
                            count: end.playlist_insert_num_entries,
                        },
                        _ => Event::Stopped,
                    }
                }
                8 => Event::FileLoaded,
                25 => {
                    let hook = &*(event.data as *const RawHook);
                    let id = hook.id;
                    let on_load = !hook.name.is_null() && CStr::from_ptr(hook.name).to_bytes() == b"on_load";
                    if on_load {
                        // drop trailing playlist items before opening this one so failure never connects to another
                        let _ = self.command(&["playlist-clear"]);
                    }
                    // always answer the hook, even if the command failed or playback is stopping, so mpv never stalls
                    let _ = (self.api.hook_continue)(self.handle, id);
                    Event::Other
                }
                _ => Event::Other,
            }
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: last use of the handle.
        unsafe { (self.api.terminate_destroy)(self.handle) };
    }
}

#[cfg(unix)]
unsafe fn libc_setlocale_numeric_c() {
    extern "C" {
        fn setlocale(category: c_int, locale: *const c_char) -> *const c_char;
    }
    #[cfg(target_os = "macos")]
    const LC_NUMERIC: c_int = 4;
    #[cfg(not(target_os = "macos"))]
    const LC_NUMERIC: c_int = 1;
    setlocale(LC_NUMERIC, b"C\0".as_ptr().cast());
}

fn cstring(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}
