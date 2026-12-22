// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Seleção persistente das fontes, sem excluir seu catálogo.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SourceSelection { pub disabled: Vec<String> }

impl SourceSelection {
    pub fn enabled(&self, source: &str) -> bool { !self.disabled.iter().any(|id| id == source) }
    pub fn set(&mut self, source: &str, enabled: bool) {
        self.disabled.retain(|id| id != source);
        if !enabled { self.disabled.push(source.into()); }
    }
    pub fn only(&mut self, sources: &[String], selected: &str) -> bool {
        if !sources.iter().any(|id| id == selected) { return false; }
        self.disabled = sources.iter().filter(|id| id.as_str() != selected).cloned().collect();
        true
    }
    pub fn all(&mut self) { self.disabled.clear(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comuta_sem_apagar_e_rejeita_fonte_desconhecida() {
        let mut p = SourceSelection::default();
        let sources = vec!["a".into(), "b".into()];
        assert!(!p.only(&sources, "c"));
        assert!(p.only(&sources, "b"));
        assert!(!p.enabled("a") && p.enabled("b"));
        p.all();
        assert!(p.enabled("a") && p.enabled("b"));
    }
}
