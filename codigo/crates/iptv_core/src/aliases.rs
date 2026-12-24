// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Ids que uma lista trocou (M3U: o id é o hash do endereço). A conta e os backups ainda podem trazer os
//! antigos; guardado por lista, com teto, para traduzi-los.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Trocas guardadas por lista; passando disso saem as mais antigas.
pub const MAX_ALIASES: usize = 2000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdAliases(BTreeMap<String, Vec<(String, String)>>);

impl IdAliases {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Acrescenta as trocas de `source`, encurtando cadeias e tirando o que voltou a ser o que era.
    pub fn record<'a>(&mut self, source: &str, moves: impl IntoIterator<Item = (&'a String, &'a String)>) {
        let moves: BTreeMap<&String, &String> = moves.into_iter().filter(|(old, new)| old != new).collect();
        if moves.is_empty() {
            return;
        }
        let list = self.0.entry(source.to_string()).or_default();
        for (_, new) in list.iter_mut() {
            if let Some(next) = moves.get(new) {
                new.clone_from(next);
            }
        }
        list.retain(|(old, new)| old != new && !moves.contains_key(old));
        list.extend(moves.into_iter().map(|(old, new)| (old.clone(), new.clone())));
        let excess = list.len().saturating_sub(MAX_ALIASES);
        list.drain(..excess);
    }

    pub fn translate(&self, source: &str, id: &str) -> Option<&str> {
        self.0.get(source)?.iter().find(|(old, _)| old == id).map(|(_, new)| new.as_str())
    }

    pub fn remove_source(&mut self, source: &str) {
        self.0.remove(source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moves(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn record(aliases: &mut IdAliases, pairs: &[(&str, &str)]) {
        let pairs = moves(pairs);
        aliases.record("l", pairs.iter().map(|(a, b)| (a, b)));
    }

    #[test]
    fn cadeia_volta_e_teto() {
        let mut aliases = IdAliases::default();
        record(&mut aliases, &[("a", "b")]);
        record(&mut aliases, &[("b", "c")]);
        assert_eq!((aliases.translate("l", "a"), aliases.translate("l", "b")), (Some("c"), Some("c")));
        record(&mut aliases, &[("c", "a")]);
        assert_eq!((aliases.translate("l", "a"), aliases.translate("l", "c")), (None, Some("a")));
        let many: Vec<(String, String)> = (0..MAX_ALIASES + 5).map(|i| (format!("o{i}"), format!("n{i}"))).collect();
        aliases.record("m", many.iter().map(|(a, b)| (a, b)));
        assert_eq!(aliases.translate("m", "o0"), None);
        assert!(aliases.translate("m", &format!("o{}", MAX_ALIASES + 4)).is_some());
        aliases.remove_source("l");
        assert_eq!(aliases.translate("l", "c"), None);
    }
}
