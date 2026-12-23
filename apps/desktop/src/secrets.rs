// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Secrets go to the system vault: Credential Manager, Keychain or Secret Service. There is no
//! file fallback: without a vault nothing secret is stored and the user is told.

use iptv_ffi::SecretStore;
use keyring::{Entry, Error};

const SERVICE: &str = "io.github.gustavohpinheiro.tarsio";

pub struct Vault;

impl Vault {
    /// Whether the system vault answers.
    pub fn available() -> bool {
        match Entry::new(SERVICE, "availability-probe").and_then(|entry| entry.get_password()) {
            Ok(_) | Err(Error::NoEntry) => true,
            Err(_) => false,
        }
    }
}

impl SecretStore for Vault {
    fn set(&self, key: String, secret: String) -> bool {
        Entry::new(SERVICE, &key).and_then(|entry| entry.set_password(&secret)).is_ok()
    }

    fn get(&self, key: String) -> Option<String> {
        Entry::new(SERVICE, &key).and_then(|entry| entry.get_password()).ok()
    }

    fn delete(&self, key: String) -> bool {
        matches!(
            Entry::new(SERVICE, &key).and_then(|entry| entry.delete_credential()),
            Ok(()) | Err(Error::NoEntry)
        )
    }
}
