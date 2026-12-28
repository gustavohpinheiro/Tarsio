# Tarsio for Windows, Linux and macOS

[Português](README.pt.md) | English | [Español](README.es.md)

A thin [Tauri 2](https://tauri.app) shell, the same model as the Android app: the web interface of
[`apps/tizen_web`](../tizen_web), the native Rust core behind the `TarsioCore` bridge (path dependency on
`iptv_ffi`, no UniFFI bindings) and [libmpv](https://mpv.io) behind the `TarsioNative` bridge. No screen and no
business rule is written here.

## Status

| System | Video | State |
| --- | --- | --- |
| Windows 10/11 x64 | behind the transparent interface | built and tried by hand |
| Linux | in a window of its own (mpv keys) | only meant to build in the workflow; never run |
| macOS 15+, Apple Silicon only | in a window of its own | only meant to build in the workflow; never run, video is doubtful |

Why no video plane outside Windows: WebKitGTK paints into the toplevel window, so a child X11 window would cover the
page (and Wayland has none); on macOS libmpv cannot reliably draw into a foreign view. Both need the mpv
[render API](https://github.com/mpv-player/mpv/blob/master/include/mpv/render.h) with an OpenGL surface under the web
view, which is not written yet.

Intel Macs are not covered: there is no pinned libmpv for them (Homebrew publishes no Intel bottles of the current mpv).
Outside Windows (libmpv without libcurl), seeking in a movie can briefly keep an extra connection, while playing live
HLS on a server that ignores `Connection: close` keeps an extra connection for the whole playback (FFmpeg's HTTP);
ordinary channel switches reuse the existing mpv window without recreating it. On Windows (libcurl), movies, series
and same-origin live HLS reuse one persistent connection, and the mpv instance is retired after an error, normal end,
stop or channel switch so libcurl's idle pool does not linger. Live TS and unreadable or opaque live URLs keep FFmpeg
non-seekable HTTP (`curl-enabled=no`) so live streams are never sought. Before opening live HLS, the core reads the
playlist sequentially — and, when a master playlist selects a variant, reads the chosen variant as well — closing each
connection and following redirects; it hands mpv the final address (keeping the original as a one-time fallback on any
failure before the first picture, opened directly without re-reading it) and enables libcurl only when every segment, key
and init map shares the same scheme, host and port as that final address.
Split-origin or unreadable variants and media playlists — as well as masters opened without a chosen variant
(separate subtitles, cameras, variables, or audio only in a separate rendition) — stay on FFmpeg HTTP so ordinary
servers close each playlist socket before opening segments. For movies and series, only a master playlist is pre-read
(variants are not probed separately). Known limits: movies/series are never pre-read as direct media (so panels do not
count two views), so a movie that redirects to another host/port keeps both sockets; likewise, an individual HLS
segment that itself redirects to another host/port opens a second socket while libcurl is active. HLS and DASH are
fetched one segment at a time. An HLS master playlist selects the highest bandwidth that fits the screen, among
supported codecs, with its audio inside. The app opens the master itself when in doubt (subtitle or camera renditions,
variables): on ordinary servers that honor `Connection: close`, sequential playlists and subtitle segments close before
the next request (one connection); a server that ignores `Connection: close`, a slow server that is
still sending video when the subtitles are requested, or a stream whose audio only exists as a separate rendition
needs two, as in every player.

Not available yet: recording (hidden), Chromecast, voice search.

## Build

Requirements: stable Rust, Node 22+, `wasm-pack`. Windows also needs the WebView2 runtime (part of Windows 11).
Linux needs `libwebkit2gtk-4.1-dev librsvg2-dev libdbus-1-dev libxdo-dev patchelf` to build and `libmpv2` (or
`libmpv1`) to run.

```bash
cd apps/tizen_web && npm ci && npm run wasm && npm run build    # the interface (set VITE_RELAY_URL for your server)
cd ../desktop && npm ci
npm run libmpv                  # Windows: downloads the pinned libmpv into vendor/ (SHA-256 checked)
cargo test                      # on Windows, includes tests against the real libmpv
npm test                        # the injected script, the lock files, the workflow
# macOS: python3 scripts/macos_libmpv.py fetch "$PWD/vendor/macos", then add --config vendor/tauri.frameworks.json
npm run build                   # NSIS installer, .deb and AppImage, or .dmg
node scripts/package-zip.mjs    # Windows: portable .zip
```

The `Desktop packages` workflow (manual, `.github/workflows/desktop.yml`) builds all of them as artifacts and
publishes nothing.

## Using it

Open a playlist with `Ctrl+O`, by dragging an `.m3u`/`.m3u8` file onto the window, or from the app's own source
screen and first-run screen. The window draws its own title bar (no menu bar; macOS keeps the minimal system menu).

| Key | Action |
| --- | --- |
| arrows, Enter, Backspace | move, choose, go back (Alt+Left and the mouse back button also go back) |
| Space | play / pause |
| F, F11, double click | full screen |
| Esc | leave full screen, otherwise go back |
| Tab, Shift+Tab | move between controls |
| Ctrl+Q | quit |
| M, `+`, `-` | mute and volume, while playing |
| `[`, `]` | speed, for movies and series |

Letter keys are left to the page wherever it takes typing (search, catalog, dialogs and text fields).

Data lives in `%APPDATA%\io.github.gustavohpinheiro.tarsio`, `~/.local/share/io.github.gustavohpinheiro.tarsio` or
`~/Library/Application Support/io.github.gustavohpinheiro.tarsio`; `TARSIO_DATA_DIR` overrides it. Passwords go to
Credential Manager, Secret Service or Keychain; without a vault the app warns and does not save them.

## Unsigned packages

The packages are not signed with a paid certificate.

- **Windows:** SmartScreen shows "Windows protected your PC". Choose *More info* > *Run anyway*.
- **macOS:** Gatekeeper refuses to open the app. Move it to Applications, try to open it, then use *System
  Settings* > *Privacy & Security* > *Open Anyway*.

## Uninstalling (Windows)

The uninstaller keeps your data unless you tick the box that deletes it. Either way, passwords already saved stay in
Credential Manager (entries of `io.github.gustavohpinheiro.tarsio`): remove them there if you no longer want them. The
`.zip` version uses the same data folder as the installed one, so deleting the data also removes its sources and
settings. A folder set with `TARSIO_DATA_DIR` is never touched.

## Security

The page gets no Tauri IPC permission. Everything is served on the app's own origin (`tarsio`), navigation away from
it and new windows are refused, and the content security policy allows scripts from the app only. The player opens
network addresses only, with mpv configuration files, scripts and `ytdl` disabled. FFmpeg gets a list of allowed
protocols that leaves `file` out, so a remote HLS, DASH or M3U list cannot read local files or reach a network share.
The only local file the app reads is the playlist you choose yourself, and it is parsed by the core, not the player.

## Server (pairing and account)

Build with `VITE_RELAY_URL` set to your server (`https`). The server accepts the computer app's origin for the TV role.

## libmpv

The **`.dmg` must not be published** yet: the sources of the Homebrew libraries inside it have to be attached too, and no
script collects them. In the Windows bundle most commits are a best estimate, `amf-headers` and `angle-headers` carry
headers only, and `subrandr` comes with its Rust crates.

Before publishing the Windows packages, attach their sources: `python scripts/libmpv_sources.py bundle <folder>` (the
workflow also produces it). If the download ever disappears, set `TARSIO_LIBMPV_ARCHIVE` to the archived copy of the
`.7z` in that folder. The licence texts are installed next to the program and listed in *Settings* > *About*.

Windows packages ship `libmpv-2.dll` from the builds by shinchiro listed on <https://mpv.io/installation/>
(version and SHA-256 in [`scripts/fetch-libmpv.mjs`](scripts/fetch-libmpv.mjs)); it is GPL software, like Tarsio. See
[`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md).
