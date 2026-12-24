// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Ids que uma lista trocou (M3U: o id é o hash do endereço). A conta e os backups ainda podem trazer os
//! antigos; guardado por lista, com teto, para traduzi-los.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Trocas guardadas ao todo (uns 70 KB); passando disso saem as mais antigas que não são de favoritos.
pub const MAX_ALIASES: usize = 1000;

/// Uma troca: lista, id antigo, id atual e se é de um favorito.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Alias(String, String, String, bool);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdAliases(Vec<Alias>);

impl IdAliases {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Acrescenta as trocas de `source`, encurtando cadeias e tirando o que voltou a ser o que era. Episódio
    /// não entra: só serve para traduzir o que chega de fora, e favorito não é episódio.
    pub fn record<'a>(
        &mut self,
        source: &str,
        moves: impl IntoIterator<Item = (&'a String, &'a String)>,
        favorite: impl Fn(&str) -> bool,
    ) {
        let moves: BTreeMap<&String, &String> =
            moves.into_iter().filter(|(old, new)| old != new && !old.starts_with("ep:")).collect();
        if moves.is_empty() {
            return;
        }
        for alias in self.0.iter_mut().filter(|alias| alias.0 == source) {
            if let Some(next) = moves.get(&alias.2) {
                alias.2.clone_from(next);
                alias.3 |= favorite(next);
            }
        }
        self.0.retain(|alias| alias.0 != source || (alias.1 != alias.2 && !moves.contains_key(&alias.1)));
        self.0.extend(moves.into_iter().map(|(old, new)| Alias(source.to_string(), old.clone(), new.clone(), favorite(new))));
        let mut excess = self.0.len().saturating_sub(MAX_ALIASES);
        self.0.retain(|alias| {
            let drop = excess > 0 && !alias.3;
            excess -= usize::from(drop);
            !drop
        });
        self.0.drain(..excess);
    }

    pub fn translate(&self, source: &str, id: &str) -> Option<&str> {
        self.0.iter().find(|alias| alias.0 == source && alias.1 == id).map(|alias| alias.2.as_str())
    }

    pub fn remove_source(&mut self, source: &str) {
        self.0.retain(|alias| alias.0 != source);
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
        aliases.record("l", pairs.iter().map(|(a, b)| (a, b)), |_| false);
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
        // o favorito mais antigo fica; episódio não entra; o teto é de todas as listas
        aliases.record("m", many.iter().map(|(a, b)| (a, b)), |new| new == "n0");
        record(&mut aliases, &[("ep:l:s:1", "ep:l:s:2")]);
        assert_eq!(aliases.translate("l", "ep:l:s:1"), None);
        assert_eq!(aliases.translate("m", "o0"), Some("n0"));
        assert_eq!(aliases.translate("m", "o1"), None);
        assert!(aliases.translate("m", &format!("o{}", MAX_ALIASES + 4)).is_some());
        aliases.remove_source("l");
        assert_eq!(aliases.translate("l", "c"), None);
    }
}
