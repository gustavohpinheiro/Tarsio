// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

fn main() {
    // the content security policy allows the configured server, the same one the page was built with
    println!("cargo:rerun-if-env-changed=VITE_RELAY_URL");
    tauri_build::build();
}
