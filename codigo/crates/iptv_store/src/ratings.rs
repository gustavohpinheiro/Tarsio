// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Notas do IMDb: o resultado do trabalho em fluxo (`iptv_ratings`) fica numa tabela pequena,
//! ligada aos itens do catálogo pela chave `título|ano` (`rkey`). A base do IMDb nunca é guardada.

use std::collections::HashSet;

use iptv_core::model::CategoryKind;
use iptv_ratings::{item_key, Kind, NeededSet, RatingRecord, RatingUpdate};
use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::Store;

/// Nota de um item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImdbRating {
    pub imdb_id: String,
    /// Nota x10 (7.8 -> 78).
    pub rating10: u16,
    pub votes: u32,
    /// Ver `iptv_ratings::Confidence`.
    pub confidence: u8,
    /// Instante Unix do casamento.
    pub matched_at: i64,
}

impl ImdbRating {
    pub fn rating(&self) -> f64 {
        f64::from(self.rating10) / 10.0
    }
}

fn kind_str(k: Kind) -> &'static str {
    match k {
        Kind::Movie => "m",
        Kind::Series => "s",
    }
}

/// Chaves já processadas e totais (para decidir se há itens novos).
pub const SETTING_RATINGS_UPDATED: &str = "imdb.updated_at";
/// Revisão incrementada sempre que `imdb_ratings` muda (casamento, limpeza ou confirmação pela capa).
pub const SETTING_RATINGS_REVISION: &str = "imdb.revision";

pub(crate) fn bump_ratings_revision(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    let cur: u64 = tx
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [SETTING_RATINGS_REVISION],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SETTING_RATINGS_REVISION, (cur + 1).to_string()],
    )?;
    Ok(())
}

impl Store {
    /// Preenche `rkey` das linhas antigas (anteriores à migração 3). Linhas sem título útil
    /// recebem `''` (nunca casam).
    pub(crate) fn backfill_rating_keys(&mut self) -> Result<()> {
        for (table, with_year) in [("vod", true), ("series", false)] {
            let pending: i64 = self.conn.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE rkey IS NULL"),
                [],
                |r| r.get(0),
            )?;
            if pending == 0 {
                continue;
            }
            let year_col = if with_year { "year" } else { "NULL" };
            let rows: Vec<(String, i64, String, String, Option<i32>)> = {
                let mut st = self.conn.prepare(&format!(
                    "SELECT source_id, generation, id, title, {year_col} FROM {table}
                     WHERE rkey IS NULL"
                ))?;
                let it = st.query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?;
                it.collect::<rusqlite::Result<_>>()?
            };
            let tx = self.conn.transaction()?;
            {
                let mut up = tx.prepare(&format!(
                    "UPDATE {table} SET rkey = ?4 WHERE source_id = ?1 AND generation = ?2 AND id = ?3"
                ))?;
                for (s, g, id, title, year) in rows {
                    up.execute(params![
                        s,
                        g,
                        id,
                        item_key(&title, year).unwrap_or_default()
                    ])?;
                }
            }
            tx.commit()?;
        }
        Ok(())
    }

    /// Itens (filmes e séries da geração atual de todas as fontes) que precisam de nota, com a
    /// categoria de cada um como dica. Categorias ocultas ou bloqueadas também entram.
    pub fn ratings_needed(&self) -> Result<NeededSet> {
        let mut set = NeededSet::new();
        for (table, kind, ck) in [
            ("vod", Kind::Movie, "vod"),
            ("series", Kind::Series, "series"),
        ] {
            let year_col = if kind == Kind::Movie {
                "ch.year"
            } else {
                "NULL"
            };
            let mut st = self.conn.prepare(&format!(
                "SELECT ch.title, {year_col}, COALESCE(c.renamed, c.name, '')
                 FROM {table} ch
                 LEFT JOIN categories c ON c.source_id = ch.source_id AND c.kind = '{ck}'
                                       AND c.id = ch.category_id
                 WHERE ch.generation = (SELECT generation FROM sources WHERE id = ch.source_id)"
            ))?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i32>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for r in rows {
                let (title, year, group) = r?;
                set.add(kind, &title, year, &group);
            }
        }
        Ok(set)
    }

    /// Funde o resultado de um casamento no cache: notas novas entram (as já casadas só são
    /// sobrescritas se vierem de novo no resultado) e todas as chaves processadas viram "vistas"
    /// (as sem nota formam o cache negativo: não são tentadas de novo até `clear_imdb_matches`).
    pub fn merge_imdb_matches(
        &mut self,
        records: &[RatingRecord],
        processed: &[(Kind, String)],
        now: i64,
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        {
            let mut ins = tx.prepare(
                "INSERT OR REPLACE INTO imdb_ratings
                 (kind, k, imdb_id, rating10, votes, confidence, matched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            // a nota veio do casamento por título: a confirmação pela capa (se houver) precisa
            // ser aplicada de novo por cima
            let mut re =
                tx.prepare("UPDATE tmdb_matches SET applied = 0 WHERE kind = ?1 AND k = ?2")?;
            for r in records {
                ins.execute(params![
                    r.k,
                    r.key,
                    r.imdb_id,
                    r.rating10,
                    r.votes,
                    r.confidence,
                    if r.matched_at > 0 { r.matched_at } else { now }
                ])?;
                re.execute(params![r.k, r.key])?;
            }
            // `imdb_seen` é só o cache negativo: chaves com nota já estão em `imdb_ratings`, então
            // não gravam o texto de novo (uma cópia a menos por item casado)
            let rated: HashSet<(&str, &str)> = records
                .iter()
                .map(|r| (r.k.as_str(), r.key.as_str()))
                .collect();
            let mut sn =
                tx.prepare("INSERT OR REPLACE INTO imdb_seen (kind, k, at) VALUES (?1, ?2, ?3)")?;
            let mut rm = tx.prepare("DELETE FROM imdb_seen WHERE kind = ?1 AND k = ?2")?;
            for (k, key) in processed {
                let kind = kind_str(*k);
                if rated.contains(&(kind, key.as_str())) {
                    rm.execute(params![kind, key])?;
                } else {
                    sn.execute(params![kind, key, now])?;
                }
            }
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SETTING_RATINGS_UPDATED, now.to_string()],
        )?;
        bump_ratings_revision(&tx)?;
        tx.commit()?;
        Ok(records.len())
    }

    /// "Refazer casamento": apaga notas e cache negativo (tudo volta à fila).
    pub fn clear_imdb_matches(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM imdb_ratings", [])?;
        tx.execute("DELETE FROM imdb_seen", [])?;
        // a identidade confirmada pela capa continua valendo: só precisa ser aplicada de novo
        tx.execute("UPDATE tmdb_matches SET applied = 0", [])?;
        bump_ratings_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Remove de `needed` as chaves já processadas (com nota ou no cache negativo).
    pub fn imdb_retain_unseen(&self, needed: &mut NeededSet) {
        let seen: HashSet<(String, String)> = (|| -> rusqlite::Result<_> {
            let mut st = self.conn.prepare(
                "SELECT kind, k FROM imdb_seen UNION ALL SELECT kind, k FROM imdb_ratings",
            )?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })()
        .unwrap_or_default();
        needed.retain(|k, key| !seen.contains(&(kind_str(k).to_string(), key.to_string())));
    }

    /// Fila: itens do catálogo cuja chave ainda não foi processada (sem nota e sem tentativa).
    pub fn imdb_queue(&self) -> Result<NeededSet> {
        let mut needed = self.ratings_needed()?;
        self.imdb_retain_unseen(&mut needed);
        Ok(needed)
    }

    /// Após mudança da base, reconsidera itens ainda sem nota, inclusive cache negativo.
    pub fn imdb_queue_unrated(&self, dataset_at: i64) -> Result<NeededSet> {
        let mut needed = self.ratings_needed()?;
        let rated: HashSet<(String, String)> = {
            let mut st = self.conn.prepare("SELECT kind, k FROM imdb_ratings UNION ALL SELECT kind, k FROM imdb_seen WHERE at >= ?1")?;
            let rows = st.query_map([dataset_at], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        needed.retain(|k, key| !rated.contains(&(kind_str(k).to_string(), key.to_string())));
        Ok(needed)
    }

    /// Itens específicos (filmes `Vod` ou séries `Series`) de uma fonte, para casar já os que o
    /// usuário está vendo.
    pub fn ratings_needed_for(
        &self,
        source_id: &str,
        kind: CategoryKind,
        ids: &[String],
    ) -> Result<NeededSet> {
        let (table, rk, ck, year_col) = match kind {
            CategoryKind::Vod => ("vod", Kind::Movie, "vod", "ch.year"),
            CategoryKind::Series => ("series", Kind::Series, "series", "NULL"),
            CategoryKind::Live => return Ok(NeededSet::new()),
        };
        let mut set = NeededSet::new();
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT ch.title, {year_col}, COALESCE(c.renamed, c.name, '')
             FROM {table} ch
             LEFT JOIN categories c ON c.source_id = ch.source_id AND c.kind = '{ck}'
                                   AND c.id = ch.category_id
             WHERE ch.source_id = ?1 AND ch.id = ?2
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)"
        ))?;
        for id in ids {
            let row = st
                .query_row(params![source_id, id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<i32>>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .optional()?;
            if let Some((t, y, g)) = row {
                set.add(rk, &t, y, &g);
            }
        }
        Ok(set)
    }

    /// Itens à espera de casamento ("sem nota ainda").
    pub fn imdb_new_item_count(&self) -> Result<usize> {
        Ok(self.imdb_queue()?.len())
    }

    /// `imdb_id` de todos os itens já casados (para a atualização diferencial).
    pub fn imdb_known_ids(&self) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare("SELECT imdb_id FROM imdb_ratings UNION SELECT imdb_id FROM tmdb_matches WHERE imdb_id <> ''")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Aplica nota/votos novos aos itens já casados (sem tocar no casamento). Devolve quantas
    /// linhas mudaram de fato.
    pub fn apply_imdb_updates(&mut self, updates: &[RatingUpdate], now: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        {
            let mut up = tx.prepare(
                "UPDATE imdb_ratings SET rating10 = ?2, votes = ?3
                 WHERE imdb_id = ?1 AND (rating10 <> ?2 OR votes <> ?3)",
            )?;
            let mut add = tx.prepare(
                "INSERT OR IGNORE INTO imdb_ratings (kind, k, imdb_id, rating10, votes, confidence, matched_at)
                 SELECT kind, k, imdb_id, ?2, ?3, CASE WHEN by = 2 THEN 2 ELSE 5 END, ?4
                 FROM tmdb_matches WHERE imdb_id = ?1 AND imdb_id <> ''",
            )?;
            for u in updates {
                changed += up.execute(params![u.imdb_id, u.rating10, u.votes])?;
                changed += add.execute(params![u.imdb_id, u.rating10, u.votes, now])?;
            }
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SETTING_RATINGS_UPDATED, now.to_string()],
        )?;
        if changed > 0 {
            bump_ratings_revision(&tx)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Revisão atual das notas do IMDb (muda a cada gravação/limpeza de `imdb_ratings`).
    pub fn ratings_revision(&self) -> u64 {
        self.get_setting(SETTING_RATINGS_REVISION)
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    /// Quantas notas estão guardadas.
    pub fn imdb_rating_count(&self) -> Result<usize> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM imdb_ratings", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Instante Unix da última atualização das notas.
    pub fn imdb_updated_at(&self) -> Result<Option<i64>> {
        Ok(self
            .get_setting(SETTING_RATINGS_UPDATED)?
            .and_then(|s| s.parse().ok()))
    }

    /// O item ainda está na fila (nunca passou por um casamento)?
    pub fn imdb_is_queued(&self, kind: Kind, title: &str, year: Option<i32>) -> bool {
        let Some(key) = item_key(title, year) else {
            return false;
        };
        let seen: rusqlite::Result<bool> = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM imdb_seen WHERE kind = ?1 AND k = ?2)
                 OR EXISTS(SELECT 1 FROM imdb_ratings WHERE kind = ?1 AND k = ?2)",
            params![kind_str(kind), key],
            |r| r.get(0),
        );
        !seen.unwrap_or(true)
    }

    /// Nota de um filme/série pelo título (e ano do provedor, se houver).
    pub fn imdb_for(
        &self,
        kind: Kind,
        title: &str,
        year: Option<i32>,
    ) -> Result<Option<ImdbRating>> {
        let Some(key) = item_key(title, year) else {
            return Ok(None);
        };
        let mut st = self.conn.prepare_cached(
            "SELECT imdb_id, rating10, votes, confidence, matched_at FROM imdb_ratings WHERE kind = ?1 AND k = ?2",
        )?;
        Ok(st
            .query_row(params![kind_str(kind), key], |r| {
                Ok(ImdbRating {
                    imdb_id: r.get(0)?,
                    rating10: r.get(1)?,
                    votes: r.get(2)?,
                    confidence: r.get(3)?,
                    matched_at: r.get(4)?,
                })
            })
            .optional()?)
    }
}
