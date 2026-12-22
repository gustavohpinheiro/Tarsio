// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Mapa remapeável de códigos de tecla da plataforma para ações lógicas.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Tecla lógica, independente da plataforma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    ChUp,
    ChDown,
    /// Dígito 0–9 (entrada de número de canal).
    Digit(u8),
    /// Volta ao canal anterior.
    LastChannel,
}

/// Mapa código-da-plataforma → tecla lógica. Os códigos padrão seguem `KeyEvent` do Android.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMap {
    map: BTreeMap<u32, Key>,
}

impl Default for KeyMap {
    fn default() -> Self {
        let mut map = BTreeMap::new();
        map.insert(19, Key::Up);
        map.insert(20, Key::Down);
        map.insert(21, Key::Left);
        map.insert(22, Key::Right);
        map.insert(23, Key::Ok); // DPAD_CENTER
        map.insert(66, Key::Ok); // ENTER
        map.insert(4, Key::Back);
        map.insert(166, Key::ChUp); // CHANNEL_UP
        map.insert(167, Key::ChDown); // CHANNEL_DOWN
        map.insert(229, Key::LastChannel); // LAST_CHANNEL
        for d in 0..=9u8 {
            map.insert(7 + d as u32, Key::Digit(d)); // KEYCODE_0..9
            map.insert(144 + d as u32, Key::Digit(d)); // NUMPAD_0..9
        }
        Self { map }
    }
}

impl KeyMap {
    /// Tecla lógica associada ao código, se houver.
    pub fn resolve(&self, code: u32) -> Option<Key> {
        self.map.get(&code).copied()
    }

    /// Associa (ou reassocia) um código a uma tecla lógica.
    pub fn remap(&mut self, code: u32, key: Key) {
        self.map.insert(code, key);
    }

    /// Remove a associação de um código; devolve a tecla que ele tinha.
    pub fn unbind(&mut self, code: u32) -> Option<Key> {
        self.map.remove(&code)
    }

    /// Códigos associados a uma tecla lógica, em ordem crescente.
    pub fn codes_for(&self, key: Key) -> Vec<u32> {
        self.map
            .iter()
            .filter(|(_, k)| **k == key)
            .map(|(c, _)| *c)
            .collect()
    }

    /// Restaura os padrões.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_remapeamento() {
        let mut km = KeyMap::default();
        assert_eq!(km.resolve(19), Some(Key::Up));
        assert_eq!(km.resolve(7), Some(Key::Digit(0)));
        assert_eq!(km.resolve(16), Some(Key::Digit(9)));
        assert_eq!(km.resolve(9999), None);

        // um botão qualquer do controle passa a ser OK
        km.remap(183, Key::Ok);
        assert_eq!(km.resolve(183), Some(Key::Ok));
        assert!(km.codes_for(Key::Ok).contains(&183));

        // reatribuir um código existente substitui a ação anterior
        km.remap(19, Key::Down);
        assert_eq!(km.resolve(19), Some(Key::Down));
        assert!(!km.codes_for(Key::Up).contains(&19));

        assert_eq!(km.unbind(183), Some(Key::Ok));
        assert_eq!(km.resolve(183), None);

        // ida e volta em JSON preserva o mapa
        let json = serde_json::to_string(&km).unwrap();
        let back: KeyMap = serde_json::from_str(&json).unwrap();
        assert_eq!(back, km);

        km.reset();
        assert_eq!(km, KeyMap::default());
        assert_eq!(km.resolve(19), Some(Key::Up));
    }
}
