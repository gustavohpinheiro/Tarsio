// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Prefixos de URL compartilhados. Quase todas as URLs de uma fonte começam igual
//! (`http://host/live/usuario/senha/`) e as capas/logos dividem poucas pastas de imagens; guardar
//! o prefixo uma só vez (tabela `url_prefixes`) e só o sufixo em cada linha corta dezenas de MB
//! num catálogo de 300 mil itens. A URL completa é remontada na leitura.
//!
//! As credenciais embutidas em URLs M3U ficam, portanto, só nesta tabela.

use std::collections::HashMap;

use rusqlite::{params, Transaction};

use crate::error::Result;

/// Prefixos menores que isto não compensam (o id também ocupa espaço).
const MIN_PREFIX: usize = 8;
/// Teto de prefixos distintos por geração: listas com uma pasta diferente por item (URLs
/// pessoais, p.ex.) voltam a guardar a URL inteira em vez de inflar a tabela.
const MAX_PREFIXES: usize = 20_000;

/// Divide em (prefixo até a última `/`, sufixo). Sem prefixo útil devolve ("", texto).
pub(crate) fn split(text: &str) -> (&str, &str) {
    match text.rfind('/') {
        Some(i) if i + 1 >= MIN_PREFIX => text.split_at(i + 1),
        _ => ("", text),
    }
}

/// Tabela de prefixos de uma (fonte, geração) em construção. O id 0 significa "sem prefixo".
#[derive(Default)]
pub(crate) struct Prefixes {
    ids: HashMap<String, i64>,
    /// Novos desde a criação (ainda não gravados).
    fresh: Vec<(i64, String)>,
    next: i64,
}

impl Prefixes {
    pub(crate) fn new() -> Self {
        Self {
            next: 1,
            ..Self::default()
        }
    }

    /// Carrega os prefixos já gravados da (fonte, geração).
    pub(crate) fn load(tx: &Transaction<'_>, source_id: &str, gen: i64) -> Result<Self> {
        let mut p = Self::new();
        let mut st = tx.prepare(
            "SELECT id, prefix FROM url_prefixes WHERE source_id = ?1 AND generation = ?2",
        )?;
        let rows = st.query_map(params![source_id, gen], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for r in rows {
            let (id, prefix) = r?;
            p.next = p.next.max(id + 1);
            p.ids.insert(prefix, id);
        }
        Ok(p)
    }

    /// (id do prefixo, sufixo) de um texto. Sem prefixo útil: (0, texto inteiro).
    pub(crate) fn intern<'a>(&mut self, text: &'a str) -> (i64, &'a str) {
        let (prefix, suffix) = split(text);
        if prefix.is_empty() {
            return (0, text);
        }
        if let Some(id) = self.ids.get(prefix) {
            return (*id, suffix);
        }
        if self.ids.len() >= MAX_PREFIXES {
            return (0, text);
        }
        let id = self.next;
        self.next += 1;
        self.ids.insert(prefix.to_string(), id);
        self.fresh.push((id, prefix.to_string()));
        (id, suffix)
    }

    /// Grava os prefixos novos.
    pub(crate) fn save(&mut self, tx: &Transaction<'_>, source_id: &str, gen: i64) -> Result<()> {
        if self.fresh.is_empty() {
            return Ok(());
        }
        let mut ins = tx.prepare(
            "INSERT OR REPLACE INTO url_prefixes (source_id, generation, id, prefix)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (id, prefix) in self.fresh.drain(..) {
            ins.execute(params![source_id, gen, id, prefix])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_divide_na_ultima_barra() {
        assert_eq!(
            split("http://h.invalid/live/u/p/12.ts"),
            ("http://h.invalid/live/u/p/", "12.ts")
        );
        assert_eq!(split("12.ts"), ("", "12.ts"));
        assert_eq!(split("a/b"), ("", "a/b"));
        assert_eq!(split(""), ("", ""));
    }

    #[test]
    fn t_intern_reaproveita_ids() {
        let mut p = Prefixes::new();
        let (a, sa) = p.intern("http://h.invalid/live/u/p/1.ts");
        let (b, sb) = p.intern("http://h.invalid/live/u/p/2.ts");
        let (c, _) = p.intern("http://h.invalid/movie/u/p/2.mp4");
        assert_eq!((a, sa, b, sb), (1, "1.ts", 1, "2.ts"));
        assert_eq!(c, 2);
        assert_eq!(p.intern("sem-barra"), (0, "sem-barra"));
    }
}
