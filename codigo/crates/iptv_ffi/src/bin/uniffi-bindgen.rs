// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Gerador de bindings Kotlin: `cargo run -p iptv_ffi --features bindgen --bin uniffi-bindgen -- generate ...`

fn main() {
    uniffi::uniffi_bindgen_main()
}
