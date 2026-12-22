// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Casamento puro entre um item do catálogo e os candidatos do IMDb (sem I/O).

use crate::genres::Hints;
use serde::{Deserialize, Serialize};

/// Tipo de mídia casada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Movie,
    Series,
}

impl Kind {
    pub fn as_char(self) -> char {
        match self {
            Kind::Movie => 'm',
            Kind::Series => 's',
        }
    }

    pub fn from_char(c: char) -> Option<Kind> {
        match c {
            'm' => Some(Kind::Movie),
            's' => Some(Kind::Series),
            _ => None,
        }
    }
}

/// Como o casamento foi decidido (do mais ao menos seguro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Confidence {
    /// Ano do nome bate (±1) com o do IMDb.
    Year = 1,
    /// Único candidato com esse título.
    Unique = 2,
    /// Desempate por gênero/nacional/lançamento.
    Hint = 3,
    /// Desempate só por popularidade (votos).
    Popular = 4,
    /// Confirmado pela capa (TMDb): sobrepõe o casamento por título.
    Poster = 5,
}

impl Confidence {
    pub fn from_u8(v: u8) -> Option<Confidence> {
        match v {
            1 => Some(Confidence::Year),
            2 => Some(Confidence::Unique),
            3 => Some(Confidence::Hint),
            4 => Some(Confidence::Popular),
            5 => Some(Confidence::Poster),
            _ => None,
        }
    }
}

/// Título do IMDb candidato a um item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub year: Option<i32>,
    pub votes: u32,
    /// Nota x10 (7.8 -> 78).
    pub rating10: u16,
    pub genres: u32,
    /// O título original normalizado é igual à chave do item.
    pub orig_is_key: bool,
}

fn score(c: &Candidate, h: &Hints, current_year: i32) -> f64 {
    let mut sc = ((c.votes as f64) + 1.0).log10();
    if h.genres != 0 {
        let overlap = (h.genres & c.genres).count_ones() as f64;
        sc += 2.0 * overlap;
        if overlap == 0.0 {
            sc -= 1.5;
        }
    }
    if h.nacional {
        sc += if c.orig_is_key { 3.0 } else { -2.0 };
    }
    if h.recente {
        if let Some(y) = c.year {
            sc += if y >= current_year - 3 { 2.0 } else { -2.0 };
        }
    }
    sc
}

/// Escolhe o candidato certo (índice em `cands`) ou nenhum.
///
/// * Com ano: o mais votado com `|ano - y| <= 1`; sem nenhum assim, recusa (nunca chuta).
/// * Sem ano: único candidato é aceito; senão pontua (log10 de votos + dicas) e aceita o
///   primeiro só se a vantagem sobre o segundo for >= 1,5.
pub fn pick(
    cands: &[Candidate],
    year: Option<i32>,
    hints: &Hints,
    current_year: i32,
) -> Option<(usize, Confidence)> {
    if cands.is_empty() {
        return None;
    }
    if let Some(y) = year {
        return cands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.year.is_some_and(|cy| (cy - y).abs() <= 1))
            .max_by(|(_, a), (_, b)| a.votes.cmp(&b.votes).then_with(|| b.id.cmp(&a.id)))
            .map(|(i, _)| (i, Confidence::Year));
    }
    if cands.len() == 1 {
        return Some((0, Confidence::Unique));
    }
    let mut ranked: Vec<(usize, f64)> = cands
        .iter()
        .enumerate()
        .map(|(i, c)| (i, score(c, hints, current_year)))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| cands[b.0].votes.cmp(&cands[a.0].votes))
            .then_with(|| cands[a.0].id.cmp(&cands[b.0].id))
    });
    if ranked[0].1 - ranked[1].1 >= 1.5 {
        let used_hints = h_used(hints);
        let conf = if used_hints {
            Confidence::Hint
        } else {
            Confidence::Popular
        };
        return Some((ranked[0].0, conf));
    }
    None
}

fn h_used(h: &Hints) -> bool {
    h.genres != 0 || h.nacional || h.recente
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genres::genre_bit;

    fn c(id: &str, year: i32, votes: u32, genres: &[&str]) -> Candidate {
        Candidate {
            id: id.into(),
            year: Some(year),
            votes,
            rating10: 70,
            genres: genres.iter().fold(0, |m, g| m | genre_bit(g)),
            orig_is_key: false,
        }
    }

    #[test]
    fn ano_aceita_o_mais_votado_dentro_de_um_ano() {
        let v = [
            c("a", 1984, 5000, &[]),
            c("b", 2021, 900_000, &[]),
            c("c", 2022, 100, &[]),
        ];
        let h = Hints::default();
        assert_eq!(pick(&v, Some(2021), &h, 2026), Some((1, Confidence::Year)));
        // 2022 também serve (±1), mas o 2021 tem mais votos
        assert_eq!(pick(&v, Some(2022), &h, 2026), Some((1, Confidence::Year)));
    }

    #[test]
    fn ano_sem_candidato_proximo_recusa() {
        let v = [c("a", 1984, 5000, &[]), c("b", 2021, 900_000, &[])];
        assert_eq!(pick(&v, Some(2005), &Hints::default(), 2026), None);
    }

    #[test]
    fn unico_sem_ano_e_aceito() {
        let v = [c("a", 1999, 10, &[])];
        assert_eq!(
            pick(&v, None, &Hints::default(), 2026),
            Some((0, Confidence::Unique))
        );
    }

    #[test]
    fn genero_desempata() {
        // mesmo título: o drama (menos votado) vence quando a categoria é Drama
        let v = [
            c("a", 2010, 20_000, &["Horror"]),
            c("b", 2011, 15_000, &["Drama"]),
        ];
        let h = Hints {
            genres: genre_bit("Drama"),
            ..Hints::default()
        };
        assert_eq!(pick(&v, None, &h, 2026), Some((1, Confidence::Hint)));
    }

    #[test]
    fn ambiguo_vira_nada() {
        let v = [
            c("a", 2010, 20_000, &["Drama"]),
            c("b", 2011, 18_000, &["Drama"]),
        ];
        assert_eq!(pick(&v, None, &Hints::default(), 2026), None);
    }

    #[test]
    fn popularidade_decide_quando_muito_maior() {
        let v = [c("a", 2010, 2_000_000, &[]), c("b", 1990, 300, &[])];
        assert_eq!(
            pick(&v, None, &Hints::default(), 2026),
            Some((0, Confidence::Popular))
        );
    }

    #[test]
    fn nacional_prefere_titulo_original_igual() {
        let mut a = c("a", 2012, 50_000, &[]);
        a.orig_is_key = false; // homônimo estrangeiro
        let mut b = c("b", 2013, 40_000, &[]);
        b.orig_is_key = true; // título original em português
        let h = Hints {
            nacional: true,
            ..Hints::default()
        };
        assert_eq!(pick(&[a, b], None, &h, 2026), Some((1, Confidence::Hint)));
    }

    #[test]
    fn lancamentos_preferem_ano_recente() {
        let v = [c("velho", 1995, 80_000, &[]), c("novo", 2025, 60_000, &[])];
        let h = Hints {
            recente: true,
            ..Hints::default()
        };
        assert_eq!(pick(&v, None, &h, 2026), Some((1, Confidence::Hint)));
        // fora de "lançamentos", os votos manteriam o antigo? gap < 1,5 -> nada
        assert_eq!(pick(&v, None, &Hints::default(), 2026), None);
    }
}
