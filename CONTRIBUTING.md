# Contributing to Tarsio

Thanks for your interest! Tarsio is a free, open-source IPTV player developed as a non-commercial project under
`GPL-3.0-or-later` (the GPL permits any use; optional IMDb datasets and TMDb API services have their own limits).
Bug reports, small fixes,
translations, tests and new features are all welcome. If you are not sure where to start, look for issues labeled
`good first issue` or the roadmap in the [README](README.md#roadmap-and-good-first-issues). For anything big,
please open an issue first so we can agree on the approach.

## Project layout

| Path | What it is |
| --- | --- |
| `codigo/` | Rust workspace (core, storage, network, WASM and UniFFI bindings) |
| `apps/tizen_web/` | Samsung Tizen web app (TypeScript, no framework) |
| `apps/android_tv/` | Android TV / phone / tablet app: a thin Kotlin shell that runs the same web UI in a WebView, with the native Rust core behind a bridge (the original Compose UI is frozen) |
| `apps/relay/` | Optional Cloudflare Worker: E2E-encrypted pairing relay (Durable Objects `ROOMS` and `ADMISSION`) and uncached TMDb proxy |

Business rules live in the Rust core; the shells (Tizen, Android) only draw and execute effects. If a rule must
behave the same on every platform, it belongs in `codigo/`.

## Setting up your environment

Install what you need for the part you will touch:

- **Rust** (stable) via [rustup](https://rustup.rs/), plus the WASM target:
  `rustup target add wasm32-unknown-unknown`.
- **wasm-pack**: `cargo install wasm-pack --locked` (or a prebuilt release).
- **Node.js 20+** and npm (Node 24+ only for the optional `tv:*` TV debugging scripts).
- **Android app only**: JDK 17 (`JAVA_HOME`), Android SDK with platform 35, build-tools 34/35 and NDK
  26.1.10909125 (`ANDROID_HOME`, or `sdk.dir` in `local.properties`), the Android Rust targets
  `aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android`, and
  `cargo install cargo-ndk --locked`.
- **Samsung TV testing (optional)**: Tizen Studio with the Samsung TV Extensions, a Samsung certificate profile and
  a TV in developer mode. You do not need a TV to contribute; the browser build and the unit tests cover most work.

You never need a real IPTV playlist. Use the [demo playlist](apps/tizen_web/demo/) (`npm run demo` in
`apps/tizen_web`) or a synthetic one.

## Required checks

Run the checks for every area you changed before opening a PR. CI-equivalent commands:

**Rust core** (`cd codigo`)

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

**Tizen web app** (`cd apps/tizen_web`)

```bash
npm install
npm run wasm          # WASM for the browser
npm run wasm:node     # WASM for Node, used by the integration tests and benchmarks
npm run build:legacy  # MVP-only WASM required by old TVs
npm test              # vitest (includes the Chromium 69 compatibility tests)
npm run typecheck     # tsc --noEmit
npm run build         # tsc + production bundle
npm run package:tizen # re-builds and runs the Chromium 69 guard over dist/
```

`package:tizen` fails if the production bundle uses anything Chromium 69 cannot run (see below). It does not sign
the package, so no certificate is needed.

**Android app** (`cd apps/android_tv`)

```bash
./gradlew testDebugUnitTest assembleDebug   # runs unit tests and builds APKs for both flavors (gms + foss)
```

Use `-PskipRust` to reuse previously built native libraries when you only touched Kotlin. If you changed
`iptv_ffi`, also run `cargo test -p iptv_store -p iptv_net -p iptv_runtime -p iptv_ffi` in `codigo/`.

**Relay** (`cd apps/relay`): `npm install && npm test`.

## Chromium 69 compatibility (Tizen web app)

The oldest supported Samsung TVs run Chromium 69. In `apps/tizen_web` the code and CSS must therefore:

- Target **ES2017**: no `Object.fromEntries`, `String.matchAll`, `replaceAll`, `Array.at`, `Promise.allSettled`,
  `globalThis`, `queueMicrotask`, `structuredClone`, or other newer APIs (the bundler transpiles syntax, not APIs), and no
  `Blob.arrayBuffer/text/stream`. Polyfilling is not the way; use a plain alternative.
- **Not use `gap` on flex layouts** (nor `row-gap` / `column-gap`), `inset`, `aspect-ratio`, `backdrop-filter`,
  `clamp()/min()/max()` in CSS, `:focus-visible`, `:is()` or `:where()`. Use margins and explicit sizes.
- Draw focus with a **3 px `border`** (reserve the space with a transparent border in the idle state). Do not use
  `outline`, `box-shadow` or `::before` / `::after` for focus: Chromium 69 renders `outline` as a rectangle even with
  rounded corners, and the other techniques are slow or broken on those TVs.
- Keep it light: virtualize long lists, avoid layout thrash, prefer cached data and loading in slices.

The guard lives in `apps/tizen_web/scripts/compat-chrome69.mjs` and is exercised by
`apps/tizen_web/tests/compat-chrome69.test.ts`. If a rule needs to change, change it there with a test.

## Project rules

These are not negotiable, because they protect users and providers:

1. **Never open parallel or extra connections to an IPTV provider.** Providers commonly limit simultaneous
   connections per account; opening more can get users blocked. Reuse data you already downloaded, serialize
   requests to the same host, and yield to the stream the user is watching. Anything that adds provider traffic
   needs a clear justification in the PR.
2. **Never log credentials.** No passwords, tokens, API keys, full stream URLs with credentials, or playlist
   contents in logs, errors, tests, screenshots or crash reports. Log host and error kind only. Secrets go to the
   platform secret store (Android Keystore on Android), never to plain preferences or the database.
3. **No protected content.** Do not add real playlists, channel or provider names, stream addresses, logos or
   artwork from commercial sources, or anything that helps people reach content they have no right to. Tests and
   examples use synthetic data or the bundled demo playlist (original artwork, open-licensed titles).
4. **Local first.** No accounts, no telemetry and no mandatory server. Optional online features must be off by
   default and clearly explained.
5. **Keep the core platform-neutral.** Shared behavior goes in Rust with tests; do not duplicate rules in the shells.
6. **Be honest with docs.** If you change behavior, update the relevant README or comment in the same PR.

## Code style

- Rust: `cargo fmt`, no `clippy` warnings (`-D warnings`), tests next to the code they cover.
- TypeScript: strict mode, no new dependencies without discussion; the bundle must stay small.
- Kotlin: keep the shell thin; UI and rules belong to the shared web UI and the Rust core. The Compose screens are frozen: do not add features to them.
- Comments explain *why*, not *what*. New user-facing strings need English, Portuguese and Spanish entries (a
  machine translation is fine as a starting point; mark it in the PR so a native speaker can review).

## Commits and pull requests

- Work on a topic branch from `main`; keep PRs focused (one change, one PR).
- Commit messages: short imperative summary line (about 70 characters), then a blank line and a paragraph
  explaining *why* when it is not obvious. Example: `Fix EPG parser dropping the last programme of a channel`.
  Commits and PR descriptions may be in English or Portuguese.
- Before opening the PR, run the [required checks](#required-checks) for the areas you touched.
- In the PR description say what changed and why, how you tested it (device, emulator or browser), and attach a
  screenshot or short recording for UI changes (use the demo playlist).
- Be ready for review feedback; small follow-up commits are fine, we squash when merging.
- By contributing you must certify the **Developer Certificate of Origin (DCO 1.1)** by signing off every commit
  (`git commit -s`, adding `Signed-off-by: Your Name <you@example.org>`).
- By submitting a contribution, you agree that your work enters the project under **`GPL-3.0-or-later`** together with
  the **GPLv3 section 7 additional permission** in [`LICENSE-EXCEPTION`](LICENSE-EXCEPTION) (allowing linking with
  Google Play Services / Google Cast SDK in the `gms` Android flavor for project code), and that you have the right
  to submit it under those terms. Do not copy code from projects with incompatible licenses.

## Reporting bugs and security issues

Open an issue with the platform and device model, app version, steps to reproduce and what you expected. Remove
credentials, playlist URLs and personal data from anything you paste. For a security problem, do not open a public
issue: contact the maintainers privately through the repository's security advisory feature.

## Code of conduct

Be kind and assume good faith. Welcome newcomers, give specific and respectful feedback, and keep discussions about
the work, not the person. Harassment, discrimination, personal attacks and sharing others' private information are
not tolerated; maintainers may edit, remove or lock content and block repeat offenders. This project does not
discuss or share pirated content or access to it, and such posts will be removed.
