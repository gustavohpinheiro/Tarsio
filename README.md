# Tarsio

[Português](README.pt.md) | English | [Español](README.es.md)

**A free, open-source, local-first IPTV player for Samsung TVs, Android TV, phones and tablets.**

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
![Core](https://img.shields.io/badge/core-Rust-orange.svg)
![Platforms](https://img.shields.io/badge/platforms-Tizen%20%7C%20Android%20TV%20%7C%20Android-lightgrey.svg)

Tarsio plays the M3U / Xtream playlists and XMLTV guides **you already have**. It keeps everything on your device
(no account required, no cloud catalog), stays fast on large lists (hundreds of thousands of entries) and on old TVs, and puts
all the business logic in one Rust core shared by every platform.

> **Disclaimer — Neutral Player:**
> - Tarsio is only a media player: it does **not** provide, host, sell, index, or recommend any channels, playlists, or content.
> - It has **no affiliation** or relationship with any IPTV provider.
> - Use only sources and playlists that you have the legal right to access.
> - It does **not** circumvent DRM or copy-protection mechanisms.
> - Optional recording is **disabled by default** and used strictly **at your own risk**; recording broadcasts may be prohibited by your country's laws and your provider's terms of service.
> - Provided with **NO WARRANTY** under sections 15 and 16 of the [GNU GPL v3.0 or later](LICENSE).
> - All trademarks cited (Samsung, Tizen, Android, Android TV, Google Cast/Chromecast, TMDB, IMDb) belong to their respective owners, with no endorsement or affiliation.

<p align="center">
  <img src="docs/images/home.webp" alt="Home screen with continue watching and recommendations" width="860">
</p>

| Movies | Movie details |
| --- | --- |
| ![Movies](docs/images/movies.webp) | ![Movie details](docs/images/movie-detail.webp) |
| **Live TV guide** | **Profiles** |
| ![Live TV guide](docs/images/guide.webp) | ![Profiles](docs/images/profiles.webp) |
| **Series** | **Anonymous mode** |
| ![Series](docs/images/series-detail.webp) | ![Anonymous mode](docs/images/anonymous.webp) |
| **Recordings** | **Tarsio Account (multi-TV)** |
| ![Recordings](docs/images/recordings.webp) | ![Tarsio Account (multi-TV)](docs/images/account.webp) |

All screenshots use the [free demo playlist](#demo-playlist); every poster and logo is original artwork.

## Features

- **Live TV, movies and series** from M3U playlists and Xtream-style sources, with categories, search, favorites,
  continue watching and next-episode handling.
- **Automatic EPG**: XMLTV guides (including `.gz`) are downloaded and indexed in the background, with a full guide
  grid, "now / next" and catch-up where the source supports it.
- **Profiles** with avatars and an optional PIN, each with its own history, likes and recommendations; a parental
  recovery flow; and a purple **anonymous mode** that leaves no history.
- **Ratings and metadata**: optional IMDb ratings (from the public datasets, matched locally) and optional TMDb
  metadata (posters, genres, cast) with your own API key. Both are off until you enable them.
- **Optional phone pairing** over a tiny relay you can host yourself (Cloudflare Worker); frames between phone and TV
  are end-to-end encrypted. See [`apps/relay`](apps/relay/README.en.md).
- **Built for weak hardware**: virtualized lists, sliced catalog loading, compact caches and a compatibility guard so
  2019-era Samsung TVs (Chromium 69) keep working.
- **Own DNS options** (system, DoH providers or custom) for privacy and name-resolution reliability, and an alternative server per source provided by your IPTV provider.
- **Android extras**: Media3 player (HLS, DASH, RTSP, progressive) with audio/subtitle menus, Picture-in-Picture,
  Android TV home-screen rows, phone and tablet layouts.
- **Languages**: English, Portuguese and Spanish.

## Architecture

```mermaid
flowchart LR
  subgraph Core["codigo/ (Rust workspace)"]
    A["iptv_core / iptv_app<br/>catalog, search, EPG, state reducer"]
    S["iptv_store<br/>SQLite"]
    N["iptv_net<br/>rustls + ring"]
    R["iptv_runtime<br/>effect executor"]
    A --> R
    R --> S
    R --> N
  end
  Core -- "iptv_wasm (WASM)" --> T["apps/tizen_web<br/>TypeScript UI + AVPlay"]
  Core -- "iptv_ffi (UniFFI)" --> D["apps/android_tv<br/>Kotlin shell, WebView + Media3"]
  P["Phone page"] <-. "E2E-encrypted frames" .-> W["apps/relay<br/>Cloudflare Worker (optional)<br/>Durable Objects + TMDb proxy"]
  W <-.-> T
```

The Rust core owns the rules (catalog, search, EPG, favorites, progress, PIN, reactive state through
`dispatch` / `snapshot`). Each shell only draws screens, executes effects (network, storage, playback) and plays
video. Adding a platform means writing a new shell, not new logic.

| Path | What it is |
| --- | --- |
| `codigo/` | Rust workspace: `iptv_core`, `iptv_app`, `iptv_store`, `iptv_net`, `iptv_runtime`, `iptv_ratings`, `iptv_wasm`, `iptv_ffi`, `iptv_cli` |
| `apps/tizen_web/` | Samsung Tizen web app (TypeScript, no framework) |
| `apps/android_tv/` | Android TV / phone / tablet app: thin Kotlin shell running the same web UI in a WebView, native Rust core behind a bridge (the original Compose UI is frozen) |
| `apps/desktop/` | Windows, Linux and macOS app: thin Tauri shell running the same web UI, native Rust core and libmpv |
| `apps/relay/` | Optional Cloudflare Worker: E2E-encrypted pairing relay (Durable Objects `ROOMS` and `ADMISSION`) and uncached TMDb proxy |
| `docs/images/` | Screenshots used in this README |

## Getting started

Requirements: stable Rust, Node 20+ (Node 24+ for the `tv:*` helper scripts), and for the Android app JDK 17 and the
Android SDK. Full setup is in [CONTRIBUTING.md](CONTRIBUTING.md#setting-up-your-environment).

> **Note on release builds and the relay URL:** Official release builds published by the author point to the author's
> pairing and TMDb relay, injected at build time via `VITE_RELAY_URL` (Tizen/Web) or `TARSIO_RELAY_URL` (Android).
> The real relay URL is **not** stored in this repository. If you compile from source without setting it, the player
> works normally offline/locally, but phone pairing and relay-proxied automatic TMDb are disabled (you can still use
> your own TMDb API key in Settings, or host your own relay following [`apps/relay`](apps/relay/README.en.md)).

### Web / Samsung Tizen app

```bash
cd apps/tizen_web
npm install
npm run wasm        # build the Rust core to WebAssembly (needs wasm-pack)
npm run dev         # http://127.0.0.1:5173 (desktop browser, keyboard acts as the remote)
npm test            # unit tests (vitest)
npm run build       # type-check + production bundle in dist/
```

To run on a real Samsung TV (developer mode and your own certificate required):

```bash
npm run build:legacy                      # WASM build without post-MVP instructions, required by older TVs
npm run build && npm run package:tizen    # stages build/wgt/, then sign and install with Tizen Studio
```

Packaging, certificate and `sdb` steps are described in [`apps/tizen_web/README.md`](apps/tizen_web/README.md)
(currently in Portuguese; the commands are self-explanatory).

### Windows, Linux and macOS

A first version; video behind the interface works on Windows only so far. See [`apps/desktop`](apps/desktop/README.md).

### Android TV / phone / tablet

```bash
cd apps/android_tv
./gradlew assembleDebug        # builds Rust for 4 ABIs (cargo-ndk), Kotlin bindings and both APKs (gms + foss)
./gradlew testDebugUnitTest    # JVM unit tests for both flavors
adb install -r app/build/outputs/apk/gms/debug/app-gms-debug.apk   # or foss/debug/app-foss-debug.apk (no Play Services)
```

Needs JDK 17, Android SDK 35, NDK 26.1.10909125, `cargo install cargo-ndk --locked` and the four Android Rust
targets. Details in [`apps/android_tv/README.md`](apps/android_tv/README.md).

### Rust core

```bash
cd codigo
cargo test
cargo clippy --all-targets -- -D warnings
```

### Relay (optional)

```bash
cd apps/relay
npm install && npm test
```

Self-hosting instructions: [`apps/relay/README.en.md`](apps/relay/README.en.md).

## Demo playlist

[`apps/tizen_web/demo/`](apps/tizen_web/demo/) contains a free, redistributable demo playlist (fictional live
channels, Blender open movies and public-domain classics, original posters and logos, and a generated XMLTV guide):

```bash
cd apps/tizen_web
npm run demo     # serves http://127.0.0.1:8765/lista-demo.m3u
```

Add that URL as a source in the app. Most video addresses are placeholders on the reserved `.invalid` domain, so
the demo shows the interface rather than playing video. Credits and licenses:
[`CREDITS.md`](apps/tizen_web/demo/CREDITS.md).

## Why the server never stores passwords or readable data

Optional multi-TV sync (`Settings -> Tarsio Account`) and the static GitHub Pages dashboard (`painel/`) reuse the same zero-knowledge encrypted format (`XChaCha20-Poly1305`, gzip) via the Rust/WebAssembly core:

- **Your username and password never leave the device.** The app normalizes the password to **NFC** and the username to lowercase (`NFKC`), derives a master secret locally with **Argon2id** (`m = 32 MiB`, `t = 3`, `p = 1`), and expands three separate keys via **HKDF-SHA256**: the 32-character non-identifying account address, the key-wrapping key (KEK), and the bearer write token.
- **Offline brute-force threat model:** because both the account address and the write token derive deterministically from `(username, password)` via Argon2id on the client, anyone with a copy of the D1 database could test `(username, password)` guesses offline. Your protection in a full DB leak comes from the mandatory **strong password policy** (12+ characters or 4+ words, rejecting common, repeated, or predictable patterns) plus Argon2id's memory/time cost.
- **Encrypted payloads and unencrypted technical metadata:** the Worker stores only device-encrypted blobs (`XChaCha20-Poly1305`) so not even the operator can read playlists, profiles, or favorites. However, D1 stores **technical metadata**: timestamps (`updated_at`, `expires_at`, `replaced_at` in history), byte sizes (`bytes`), version/logical-clock numbers (`version`, `logical_clock`), and registered drawers per account.
- **IP handling, platform logs, and retention:** the Cloudflare Worker receives your clear IP at the edge; the per-minute limiter uses it transiently in memory; daily D1 counters store only a daily **HMAC-SHA256** (`/48` for IPv6), which is deleted automatically **on the next UTC day**; Cloudflare itself may retain network/Worker platform logs under its own policies. Encrypted accounts expire after **180 days** of inactivity (**30 days** for undo history).
- **Immediate active deletion vs. D1 Time Travel:** deleting your account or a TV removes rows **immediately from the active database** (`db.batch` transaction), but Cloudflare may keep automatic recovery snapshots (**D1 Time Travel**) for a few days before permanent purge.
- **Keys & local TV storage:** losing both your password and your 128-bit recovery code is permanent. On Android, session secrets stay in Android Keystore; on Tizen (which lacks a hardware keystore), remembered sessions are stored in app `localStorage`, with an option to keep the session in RAM only.
- **"Keep me signed in" in the dashboard:** off by default. When you tick it, that browser keeps only what is needed to reopen the account (account address, write token, data key and username, never the password), encrypted with a non-exportable WebCrypto key held in IndexedDB. The record stops being valid after 30 days and is erased when the dashboard is opened after that, or while it is open. Anyone using that browser in the meantime gets into the account, so do not use it on a shared computer. Signing out or changing the password erases it.
- **Legal basis & controller contact (LGPD/GDPR).** Processing rests on performing a user-requested sync service and legitimate interest in preventing abuse. For privacy questions or security reports, open an issue in **GitHub Issues** or a private **GitHub Security Advisory** on this repository.

## Project notices

The app reads a static file, [`announcements.json`](https://gustavohpinheiro.github.io/Tarsio/announcements.json) (another address can be set at build time with `VITE_ANNOUNCEMENTS_URL`), at most once a day and never during playback. Nothing about you is sent: there is only the ordinary request for that address, as with any file on the web. The check can be turned off in Settings > News.

## Roadmap and good first issues

The project is young and there is plenty to do. Ideas that are self-contained and friendly to newcomers:

- [ ] **Multiple playlists at once**, with per-list on/off switches and a "working / failing" indicator.
- [ ] **EPG download resume** with `Range` / `If-Range` instead of restarting after playback interrupts it.
- [ ] **Audio normalization** ("night mode"), equalizer presets and loudness enhancement (Media3 `AudioProcessor`
      on Android, Web Audio in the browser).
- [ ] **Voice input** in text fields and basic voice commands (Android `SpeechRecognizer`, Samsung voice control).
- [ ] **Chromecast** (a `CastGateway` built on Media3 Cast) on phone and tablet.
- [ ] **Local recommendations**: finish genre/cast-based rows using TMDb data and likes.
- [ ] **Small-screen QA**: phone and tablet layouts, PiP, gestures, display cutouts and D-pad navigation.
- [ ] **New languages**: translations of the UI strings and of this documentation.
- [ ] **More tests and benchmarks** for catalog loading on 512 MB - 1 GB TVs.
- [ ] **Docs**: English versions of the Portuguese app READMEs.

Look for issues labeled `good first issue` and `help wanted`, or open one to discuss an idea first.

## Contributing

Pull requests are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) first: it lists the environment, the
required checks (including the Chromium 69 compatibility guard) and the project rules.

## License

Copyright (C) 2026 gustavohpinheiro.

Tarsio is free software, licensed under the [GNU General Public License v3.0 or later](LICENSE)
(`GPL-3.0-or-later`), with an additional permission under GPLv3 section 7 in [`LICENSE-EXCEPTION`](LICENSE-EXCEPTION)
for linking with Google Play Services / Google Cast SDK in the `gms` Android flavor (applying only to the project's
own code).

## Disclaimer

Tarsio is only a media player. It does not provide, host, sell, index or recommend channels, playlists, accounts or any content. Use only playlists and sources you have the right to access. The authors do not circumvent DRM, do not endorse piracy and have no relationship with IPTV providers. Optional recording is disabled by default and used at your own risk, and may be prohibited by your country's laws and your provider's terms. The software is provided with no warranty (GPL-3.0-or-later, sections 15 and 16). Samsung, Tizen, Android, Android TV, Google Play, Google Cast/Chromecast, TMDB and IMDb are trademarks of their respective owners; this project is not affiliated with or endorsed by them.

## Attributions

- This product uses the TMDB API but is not endorsed or certified by TMDB. Movie and series metadata and images
  shown when you enable the TMDb option are provided by [TMDB](https://www.themoviedb.org/) and subject to TMDb terms.
- Ratings come from the [IMDb non-commercial datasets](https://data.imdb.com/non-commercial-datasets/),
  which IMDb licenses separately for personal, non-commercial use. Information courtesy of IMDb
  (<https://www.imdb.com>). Used with permission. The datasets are downloaded by each user and are never
  redistributed by this project.
- Demo playlist: open movies by the [Blender Foundation](https://www.blender.org/about/projects/) (CC BY) and
  public-domain films are referenced by title only; all artwork is original. See
  [`CREDITS.md`](apps/tizen_web/demo/CREDITS.md).
- Interface font: Nunito, SIL Open Font License 1.1.
- Third-party libraries (hls.js, mpegts.js, qrcode, Media3, AndroidX, rustls and others) keep their own
  licenses.
