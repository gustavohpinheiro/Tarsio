// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

fn main() {
    // the content security policy allows the configured server, the same one the page was built with
    println!("cargo:rerun-if-env-changed=VITE_RELAY_URL");
    // the installer comes straight out of `tauri build`: say it here too, only for release builds
    let release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    if release && !std::env::var("VITE_RELAY_URL").is_ok_and(|url| url.starts_with("https://")) {
        println!("cargo:warning=VITE_RELAY_URL is not set: this package has no phone pairing and no account.");
    }
    tauri_build::build();
}
