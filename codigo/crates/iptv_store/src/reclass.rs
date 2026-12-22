// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Reclassificação, no próprio banco, das fontes M3U importadas só como canais (versões
//! anteriores do app): filmes vão para `vod`, episódios para `episodes` (agrupados em `series`),
//! usando a mesma classificação do importador (`iptv_core::episode`). Sem rede e sem carregar o
//! catálogo inteiro na memória: as linhas são lidas e movidas em blocos. Os prefixos de URL já
//! gravados são reaproveitados (a URL de uma linha movida não muda).

use std::collections::HashMap;

use iptv_core::episode::{classify, extension_of, series_key, EntryClass};
use iptv_core::m3u::stable_id;
use iptv_core::m3u_catalog::{episode_id_for, series_id_for};
use iptv_core::model::CategoryKind;
use iptv_core::versions::stable_tkey;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use crate::error::{Result, StoreError};
use crate::Store;

/// Quantos itens a reclassificação moveu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReclassStats {
    pub movies: usize,
    pub series: usize,
    pub episodes: usize,
}

/// Linha de canal lida para classificar.
struct Row {
    id: String,
    position: i64,
    name: String,
    logo: Option<String>,
    logo_pfx: i64,
    category_id: Option<String>,
    url: String,
    url_pfx: i64,
}

const BATCH: i64 = 5000;

impl Store {
    /// Move os canais da geração atual que a classificação reconhece como filme ou episódio.
    /// Idempotente: sem o que mover, não muda nada. Atômica (uma transação).
    pub fn reclassify_m3u(&mut self, source_id: &str) -> Result<ReclassStats> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let gen: i64 = tx
            .query_row(
                "SELECT generation FROM sources WHERE id = ?1",
                [source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("fonte {source_id}")))?;
        let mut stats = ReclassStats::default();
        let prefixes: HashMap<i64, String> = {
            let mut st = tx.prepare(
                "SELECT id, prefix FROM url_prefixes WHERE source_id = ?1 AND generation = ?2",
            )?;
            let rows = st.query_map(params![source_id, gen], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let next_pos = |table: &str| -> rusqlite::Result<i64> {
            tx.query_row(
                &format!(
                    "SELECT COALESCE(MAX(position), -1) + 1 FROM {table}
                     WHERE source_id = ?1 AND generation = ?2"
                ),
                params![source_id, gen],
                |r| r.get(0),
            )
        };
        let (mut vod_pos, mut series_pos) = (next_pos("vod")?, next_pos("series")?);
        // chave dobrada da série -> (id da série, episódios já gravados dela)
        let mut series: HashMap<String, (String, u32)> = HashMap::new();
        let mut moved_cats: Vec<(&'static str, String)> = Vec::new();
        let mut last = -1i64;
        tx.execute_batch(
            "DROP TABLE IF EXISTS temp.reclass_keep;
             CREATE TEMP TABLE reclass_keep (id TEXT PRIMARY KEY) WITHOUT ROWID;",
        )?;
        let mut keep = tx.prepare("INSERT OR IGNORE INTO temp.reclass_keep (id) VALUES (?1)")?;
        loop {
            let batch: Vec<Row> = {
                let mut st = tx.prepare_cached(
                    "SELECT id, position, name, logo, logo_pfx, category_id, url, url_pfx
                     FROM channels
                     WHERE source_id = ?1 AND generation = ?2 AND position > ?3
                     ORDER BY position LIMIT ?4",
                )?;
                let rows = st.query_map(params![source_id, gen, last, BATCH], |r| {
                    Ok(Row {
                        id: r.get(0)?,
                        position: r.get(1)?,
                        name: r.get(2)?,
                        logo: r.get(3)?,
                        logo_pfx: r.get(4)?,
                        category_id: r.get(5)?,
                        url: r.get(6)?,
                        url_pfx: r.get(7)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let Some(end) = batch.last() else { break };
            last = end.position;
            for row in batch {
                let full = format!(
                    "{}{}",
                    prefixes.get(&row.url_pfx).map_or("", String::as_str),
                    row.url
                );
                let (class, parsed) = classify(&full, &row.name);
                if class == EntryClass::Live {
                    keep.execute([&row.id])?;
                    continue;
                }
                let rkey = |title: &str| iptv_ratings::item_key(title, None).unwrap_or_default();
                if class == EntryClass::Movie {
                    tx.prepare_cached(
                        "INSERT OR IGNORE INTO vod
                         (source_id, generation, id, position, title, cover, cover_pfx, container,
                          category_id, url, url_pfx, rkey, tkey)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    )?
                    .execute(params![
                        source_id,
                        gen,
                        stable_id(&full),
                        vod_pos,
                        row.name,
                        row.logo,
                        row.logo_pfx,
                        extension_of(&full),
                        row.category_id,
                        row.url,
                        row.url_pfx,
                        rkey(&row.name),
                        stable_tkey(CategoryKind::Vod, &row.name, None)
                    ])?;
                    vod_pos += 1;
                    stats.movies += 1;
                    if let Some(c) = &row.category_id {
                        moved_cats.push(("vod", c.clone()));
                    }
                } else {
                    let (name, season, number, ep_title) = match parsed {
                        Some(p) => (p.series, p.season, p.number, p.title),
                        None => (row.name.clone(), 1, 0, String::new()),
                    };
                    let key = series_key(&name);
                    if !series.contains_key(&key) {
                        let id = series_id_for(&key);
                        tx.prepare_cached(
                            "INSERT OR IGNORE INTO series
                             (source_id, generation, id, position, title, cover, cover_pfx,
                              category_id, rkey, tkey)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        )?
                        .execute(params![
                            source_id,
                            gen,
                            id,
                            series_pos,
                            name,
                            row.logo,
                            row.logo_pfx,
                            row.category_id,
                            rkey(&name),
                            stable_tkey(CategoryKind::Series, &name, None)
                        ])?;
                        series_pos += 1;
                        stats.series += 1;
                        if let Some(c) = &row.category_id {
                            moved_cats.push(("series", c.clone()));
                        }
                        series.insert(key.clone(), (id, 0));
                    }
                    let entry = series.get_mut(&key).expect("série recém-criada");
                    entry.1 += 1;
                    let number = if number == 0 { entry.1 } else { number };
                    let title = if ep_title.is_empty() {
                        row.name.as_str()
                    } else {
                        ep_title.as_str()
                    };
                    tx.prepare_cached(
                        "INSERT OR IGNORE INTO episodes
                         (source_id, generation, id, series_id, season, number, title, container,
                          url, url_pfx)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    )?
                    .execute(params![
                        source_id,
                        gen,
                        episode_id_for(&full),
                        entry.0,
                        season,
                        number,
                        title,
                        extension_of(&full),
                        row.url,
                        row.url_pfx
                    ])?;
                    stats.episodes += 1;
                }
            }
        }
        drop(keep);
        // apaga os canais movidos numa só passada (na ordem da chave: muito mais rápido do que
        // uma remoção por linha, que mexe nos índices em ordem aleatória)
        if stats != ReclassStats::default() {
            tx.execute(
                "DELETE FROM channels WHERE source_id = ?1 AND generation = ?2
                   AND id NOT IN (SELECT id FROM temp.reclass_keep)",
                params![source_id, gen],
            )?;
        }
        tx.execute_batch("DROP TABLE temp.reclass_keep")?;
        if stats == ReclassStats::default() {
            return Ok(stats);
        }
        // categorias dos novos tipos herdam nome, ordem e estado (oculta/bloqueada/renomeada) da
        // categoria ao vivo de mesmo id; as ao vivo que ficaram sem canais somem
        moved_cats.sort();
        moved_cats.dedup();
        for (kind, id) in &moved_cats {
            let n = tx.execute(
                "INSERT OR IGNORE INTO categories
                 (source_id, kind, id, name, renamed, sort_order, hidden, locked)
                 SELECT source_id, ?3, id, name, renamed, sort_order, hidden, locked
                 FROM categories WHERE source_id = ?1 AND kind = 'live' AND id = ?2",
                params![source_id, id, kind],
            )?;
            if n == 0 {
                tx.execute(
                    "INSERT OR IGNORE INTO categories (source_id, kind, id, name) VALUES (?1, ?2, ?3, ?3)",
                    params![source_id, kind, id],
                )?;
            }
        }
        tx.execute(
            "DELETE FROM categories WHERE source_id = ?1 AND kind = 'live' AND NOT EXISTS (
                 SELECT 1 FROM channels ch WHERE ch.source_id = ?1 AND ch.generation = ?2
                   AND ch.category_id = categories.id)",
            params![source_id, gen],
        )?;
        // favoritos de canais que viraram filmes (o id do filme é o mesmo do antigo canal)
        tx.execute(
            "UPDATE OR IGNORE favorites SET kind = 'vod'
             WHERE source_id = ?1 AND kind = 'live'
               AND item_key IN (SELECT id FROM vod WHERE source_id = ?1 AND generation = ?2)",
            params![source_id, gen],
        )?;
        crate::extras::rebuild_search(&tx, source_id)?;
        tx.commit()?;
        Ok(stats)
    }

    /// Preenche em lote incremental a coluna `tkey` em bancos migrados da versão <= 13 (`needs_tkey`).
    /// Lê e calcula os hashes antes de abrir a transação de escrita para manter a trava curta.
    /// Devolve `true` quando não restam linhas pendentes.
    pub fn backfill_tkey_step(&mut self, limit: usize) -> Result<bool> {
        if self.get_setting("needs_tkey")?.as_deref() != Some("1") {
            return Ok(true);
        }
        let lim = limit.max(1) as i64;
        let mut left = lim;
        let vod_batch: Vec<(String, i64, String, i64)> = {
            let mut st = self.conn.prepare(
                "SELECT source_id, generation, id, title, year FROM vod WHERE tkey IS NULL ORDER BY source_id, generation, position LIMIT ?1",
            )?;
            let rows = st.query_map([left], |r| {
                let src: String = r.get(0)?;
                let gen: i64 = r.get(1)?;
                let id: String = r.get(2)?;
                let title: String = r.get(3)?;
                let year: Option<i32> = r.get(4)?;
                Ok((src, gen, id, stable_tkey(CategoryKind::Vod, &title, year)))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        left -= vod_batch.len() as i64;
        let series_batch: Vec<(String, i64, String, i64)> = if left > 0 {
            let mut st = self.conn.prepare(
                "SELECT source_id, generation, id, title FROM series WHERE tkey IS NULL ORDER BY source_id, generation, position LIMIT ?1",
            )?;
            let rows = st.query_map([left], |r| {
                let src: String = r.get(0)?;
                let gen: i64 = r.get(1)?;
                let id: String = r.get(2)?;
                let title: String = r.get(3)?;
                Ok((src, gen, id, stable_tkey(CategoryKind::Series, &title, None)))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        } else {
            Vec::new()
        };
        let done = vod_batch.is_empty() && series_batch.is_empty();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !vod_batch.is_empty() {
            let mut up = tx.prepare_cached(
                "UPDATE vod SET tkey = ?1 WHERE source_id = ?2 AND generation = ?3 AND id = ?4",
            )?;
            for (src, gen, id, tk) in &vod_batch {
                up.execute(params![tk, src, gen, id])?;
            }
        }
        if !series_batch.is_empty() {
            let mut up = tx.prepare_cached(
                "UPDATE series SET tkey = ?1 WHERE source_id = ?2 AND generation = ?3 AND id = ?4",
            )?;
            for (src, gen, id, tk) in &series_batch {
                up.execute(params![tk, src, gen, id])?;
            }
        }
        if done {
            tx.execute("DELETE FROM settings WHERE key = 'needs_tkey'", [])?;
        }
        tx.commit()?;
        Ok(done)
    }

    /// Há passos longos pendentes depois de uma migração (reclassificação, índice, compactação)?
    pub fn has_pending_upgrades(&self) -> bool {
        ["needs_reclass", "needs_fts", "needs_optimize", "needs_tkey"]
            .iter()
            .any(|k| matches!(self.get_setting(k), Ok(Some(v)) if v == "1"))
    }

    /// Fontes M3U com reclassificação pendente (as que o executor sinaliza como ocupadas).
    pub fn pending_reclass_sources(&self) -> Result<Vec<String>> {
        if self.get_setting("needs_reclass")?.as_deref() != Some("1") {
            return Ok(Vec::new());
        }
        Ok(self
            .sources()?
            .into_iter()
            .filter(|s| {
                matches!(
                    s.kind,
                    iptv_core::model::SourceKind::M3uUrl | iptv_core::model::SourceKind::M3uFile
                )
            })
            .map(|s| s.id)
            .collect())
    }

    /// Roda os passos pendentes depois de uma migração (marcados em `settings`): reclassifica as
    /// fontes M3U antigas, preenche o índice de busca e compacta o arquivo. Idempotente; pode
    /// demorar (dezenas de segundos numa lista de 300 mil itens).
    pub fn run_pending_upgrades(&mut self) -> Result<()> {
        // Prazo máximo de 180 dias dos dados do TMDb também na abertura do banco.
        self.purge_expired_tmdb_metadata(crate::now_unix())?;
        for id in self.pending_reclass_sources()? {
            self.reclassify_m3u(&id)?;
        }
        if self.get_setting("needs_reclass")?.as_deref() == Some("1") {
            self.conn
                .execute("DELETE FROM settings WHERE key = 'needs_reclass'", [])?;
        }
        if self.get_setting("needs_fts")?.as_deref() == Some("1") {
            for s in self.sources()? {
                crate::extras::rebuild_search(&self.conn, &s.id)?;
            }
            self.conn
                .execute("DELETE FROM settings WHERE key = 'needs_fts'", [])?;
        }
        if self.get_setting("needs_tkey")?.as_deref() == Some("1") {
            while !self.backfill_tkey_step(500)? {}
        }
        if self.get_setting("needs_optimize")?.as_deref() == Some("1") {
            let _ = self.optimize_after_import();
            self.conn
                .execute("DELETE FROM settings WHERE key = 'needs_optimize'", [])?;
        }
        Ok(())
    }
}
