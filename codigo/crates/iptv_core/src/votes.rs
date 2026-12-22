// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Curtidas 👍/👎 com a data em que foram dadas.
//!
//! O estado web guardava só `{"id": 1}`, então uma curtida nunca envelhecia no recomendador (a
//! data era sempre "agora"). O novo formato grava `{"id": [1, 1700000000]}` e continua lendo o
//! antigo: as curtidas sem data vêm com `at = 0` e `stamp_undated` as data na migração.
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vote {
    /// -1 ou 1.
    pub value: i8,
    /// Segundos Unix; zero quando a curtida veio do formato antigo e ainda não foi datada.
    pub at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum VoteWire {
    Dated([i64; 2]),
    Legacy(i64),
}

impl VoteWire {
    fn into_vote(self) -> Option<Vote> {
        let (value, at) = match self {
            Self::Dated([value, at]) => (value, at.max(0)),
            Self::Legacy(value) => (value, 0),
        };
        // Valor desconhecido ou neutro não ocupa lugar; qualquer sinal vira -1 ou 1.
        (value != 0).then_some(Vote { value: value.signum() as i8, at })
    }
}

impl From<Vote> for VoteWire {
    fn from(v: Vote) -> Self {
        Self::Dated([i64::from(v.value), v.at])
    }
}

/// Curtidas de um perfil, por id de item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "HashMap<String, serde_json::Value>", into = "BTreeMap<String, VoteWire>")]
pub struct VoteBook(HashMap<String, Vote>);

impl From<HashMap<String, serde_json::Value>> for VoteBook {
    /// Cada entrada é lida sozinha: uma malformada (texto, lista errada...) é descartada e as
    /// demais curtidas continuam valendo.
    fn from(wire: HashMap<String, serde_json::Value>) -> Self {
        Self(
            wire.into_iter()
                .filter_map(|(id, value)| {
                    serde_json::from_value::<VoteWire>(value)
                        .ok()
                        .and_then(VoteWire::into_vote)
                        .map(|v| (id, v))
                })
                .collect(),
        )
    }
}

/// Ordenado por id: o estado salvo não muda de um salvamento para o outro sem mudança de fato.
impl From<VoteBook> for BTreeMap<String, VoteWire> {
    fn from(book: VoteBook) -> Self {
        book.0.into_iter().map(|(id, v)| (id, v.into())).collect()
    }
}

impl VoteBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// -1, 0 (sem voto) ou 1.
    pub fn get(&self, id: &str) -> i8 {
        self.0.get(id).map_or(0, |v| v.value)
    }

    pub fn vote(&self, id: &str) -> Option<Vote> {
        self.0.get(id).copied()
    }

    /// Data da curtida, se conhecida; as do formato antigo só ganham data com `stamp_undated`.
    pub fn at(&self, id: &str) -> Option<i64> {
        self.0.get(id).map(|v| v.at).filter(|at| *at > 0)
    }

    /// Data para o recomendador: a da curtida ou, sem ela, `fallback`.
    pub fn signal_time(&self, id: &str, fallback: i64) -> i64 {
        self.at(id).unwrap_or(fallback)
    }

    /// Mesma regra do botão: repetir o voto o desfaz; um voto diferente o substitui.
    /// Devolve o voto resultante.
    pub fn toggle(&mut self, id: &str, value: i8, now: i64) -> i8 {
        if !matches!(value, -1 | 1) {
            return 0;
        }
        if self.get(id) == value {
            self.0.remove(id);
            0
        } else {
            self.0.insert(id.to_owned(), Vote { value, at: now.max(1) });
            value
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.0.remove(id);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Vote)> {
        self.0.iter()
    }

    /// Migração: curtidas do formato antigo passam a valer a partir de `now` e então envelhecem.
    /// Devolve quantas foram datadas.
    pub fn stamp_undated(&mut self, now: i64) -> usize {
        let mut changed = 0;
        for vote in self.0.values_mut().filter(|v| v.at <= 0) {
            vote.at = now.max(1);
            changed += 1;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_formato_antigo_e_grava_o_novo() {
        let mut book: VoteBook = serde_json::from_str(r#"{"a":1,"b":-1,"c":0}"#).unwrap();
        assert_eq!((book.get("a"), book.get("b"), book.get("c")), (1, -1, 0));
        assert_eq!(book.len(), 2, "voto neutro não ocupa lugar");
        assert_eq!(book.at("a"), None);
        assert_eq!(book.signal_time("a", 77), 77);
        assert_eq!(book.stamp_undated(1_000), 2);
        assert_eq!(book.at("a"), Some(1_000));
        let json = serde_json::to_value(&book).unwrap();
        assert_eq!(json, serde_json::json!({"a": [1, 1000], "b": [-1, 1000]}));
        let back: VoteBook = serde_json::from_value(json).unwrap();
        assert_eq!(back, book);
    }

    #[test]
    fn toggle_datado_segue_a_regra_do_botao() {
        let mut book = VoteBook::new();
        assert_eq!(book.toggle("x", 1, 100), 1);
        assert_eq!(book.at("x"), Some(100));
        assert_eq!(book.toggle("x", -1, 200), -1);
        assert_eq!(book.vote("x"), Some(Vote { value: -1, at: 200 }));
        assert_eq!(book.toggle("x", -1, 300), 0);
        assert!(book.is_empty());
        assert_eq!(book.toggle("x", 0, 400), 0);
        assert_eq!(book.toggle("x", 5, 400), 0);
    }

    #[test]
    fn valores_estranhos_do_disco_sao_saneados() {
        let book: VoteBook = serde_json::from_str(r#"{"a":7,"b":[-3,-5],"c":[0,10],"d":[1,50]}"#).unwrap();
        assert_eq!(book.get("a"), 1);
        assert_eq!(book.get("b"), -1);
        assert_eq!(book.at("b"), None, "data negativa não vale");
        assert_eq!(book.get("c"), 0);
        assert_eq!(book.at("d"), Some(50));
    }

    #[test]
    fn entrada_malformada_nao_derruba_as_outras_curtidas() {
        let book: VoteBook = serde_json::from_str(
            r#"{"a":1,"b":"gostei","c":[1],"d":[1,2,3],"e":null,"f":{"x":1},"g":[-1,9],"h":1.5}"#,
        )
        .unwrap();
        assert_eq!(book.get("a"), 1);
        assert_eq!(book.get("g"), -1);
        assert_eq!(book.at("g"), Some(9));
        for id in ["b", "c", "d", "e", "f", "h"] {
            assert_eq!(book.get(id), 0, "{id} deve ser descartada");
        }
        assert_eq!(book.len(), 2);
    }

    #[test]
    fn estado_completo_do_usuario_migra_sem_perder_nada() {
        #[derive(Serialize, Deserialize, Default)]
        #[serde(default)]
        struct State {
            votes: VoteBook,
            other: u32,
        }
        let old = r#"{"votes":{"a":1},"other":5}"#;
        let mut state: State = serde_json::from_str(old).unwrap();
        state.votes.stamp_undated(10);
        let saved = serde_json::to_string(&state).unwrap();
        let again: State = serde_json::from_str(&saved).unwrap();
        assert_eq!((again.votes.get("a"), again.votes.at("a"), again.other), (1, Some(10), 5));
        let empty: State = serde_json::from_str("{}").unwrap();
        assert!(empty.votes.is_empty());
    }
}
