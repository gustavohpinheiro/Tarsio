// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Cache local de metadados ricos (Xtream + TMDb) no SQLite com validade (30 dias) e limite máximo de 180 dias para dados do TMDb.

use iptv_core::metadata::{MediaMetadata, MetadataKind, CLOCK_FLOOR_SECS, METADATA_MAX_ENTRIES, TMDB_MAX_CACHE_SECS};
use iptv_ratings::tmdb::cache_current;
use iptv_ratings::{item_key, Kind as RatingKind};
use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::taste::{self, ItemTaste};
use crate::{now_unix, Store};

fn kind_key(kind: MetadataKind) -> &'static str {
    match kind {
        MetadataKind::Vod => "vod",
        MetadataKind::Series => "series",
    }
}

impl Store {
    /// Lê metadados em cache (entradas vencidas seguem disponíveis offline por até 180 dias para dados do TMDb).
    pub fn get_media_metadata(
        &self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
        now: Option<i64>,
    ) -> Result<Option<MediaMetadata>> {
        let payload: Option<String> = self
            .conn
            .query_row(
                "SELECT payload_json FROM media_metadata
                 WHERE kind = ?1 AND source_id = ?2 AND item_id = ?3",
                params![kind_key(kind), source_id, item_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(payload
            .and_then(|p| serde_json::from_str::<MediaMetadata>(&p).ok())
            .filter(|m| !now.is_some_and(|t| m.is_tmdb_cache_expired(t))))
    }

    /// Salva metadados no cache e poda entradas excedentes (LRU).
    pub fn save_media_metadata(
        &mut self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
        meta: &MediaMetadata,
        now: Option<i64>,
    ) -> Result<()> {
        let record_taste = self.record_taste;
        self.save_media_metadata_opts(kind, source_id, item_id, meta, now, record_taste)
    }

    /// Como [`Store::save_media_metadata`], mas quem chama decide se o gosto por título é gravado
    /// (uma busca iniciada no modo anônimo não aprende, mesmo que termine depois de sair dele).
    pub fn save_media_metadata_opts(
        &mut self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
        meta: &MediaMetadata,
        now: Option<i64>,
        record_taste: bool,
    ) -> Result<()> {
        let now = now.unwrap_or_else(now_unix);
        let fetched_at = if meta.fetched_at > 0 {
            meta.fetched_at
        } else {
            now
        };
        let payload = serde_json::to_string(meta)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO media_metadata
             (kind, source_id, item_id, tmdb_id, fetched_at, accessed_at, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                kind_key(kind),
                source_id,
                item_id,
                meta.tmdb_id.map(|id| id as i64),
                fetched_at,
                now,
                payload
            ],
        )?;
        let total: i64 = tx.query_row("SELECT COUNT(*) FROM media_metadata", [], |r| r.get(0))?;
        if total as usize > METADATA_MAX_ENTRIES {
            let excess = total - METADATA_MAX_ENTRIES as i64;
            tx.execute(
                "DELETE FROM media_metadata WHERE (kind, source_id, item_id) IN (
                    SELECT kind, source_id, item_id FROM media_metadata ORDER BY accessed_at ASC LIMIT ?1
                )",
                params![excess],
            )?;
        }
        Self::purge_expired_tmdb_tx(&tx, now)?;
        // Sessão anônima não aprende: o título aberto não vira candidato de ninguém.
        // O pedido de quem chama só restringe: com o escritor em modo anônimo nunca grava.
        if record_taste
            && self.record_taste
            && taste::upsert(&tx, kind, source_id, item_id, &ItemTaste::from_metadata(meta), now)?
        {
            taste::prune(&tx)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn metadata_items_by_tmdb(&self, kind: MetadataKind, tmdb_id: u64) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare_cached("SELECT source_id, item_id FROM media_metadata WHERE kind = ?1 AND tmdb_id = ?2")?;
        let rows = stmt.query_map(params![kind_key(kind), tmdb_id as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `tmdb_id` já confirmado pela capa em `tmdb_matches`, se dentro do prazo de 180 dias.
    pub fn tmdb_id_for_item(
        &self,
        kind: MetadataKind,
        title: &str,
        year: Option<i32>,
    ) -> Result<Option<u64>> {
        let (rk, k_char) = match kind {
            MetadataKind::Vod => (RatingKind::Movie, "m"),
            MetadataKind::Series => (RatingKind::Series, "s"),
        };
        let _ = rk;
        let Some(key) = item_key(title, if kind == MetadataKind::Vod { year } else { None }) else {
            return Ok(None);
        };
        let row: Option<(i64, String, i64)> = self
            .conn
            .query_row(
                "SELECT tmdb_id, imdb_id, at FROM tmdb_matches WHERE kind = ?1 AND k = ?2 AND tmdb_id > 0",
                params![k_char, key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let now = now_unix();
        Ok(row
            .and_then(|(n, imdb, at)| {
                let tid = u64::try_from(n).ok().filter(|&v| v > 0)?;
                cache_current(at, tid, &imdb, now).then_some(tid)
            }))
    }

    fn purge_expired_tmdb_tx(tx: &rusqlite::Transaction<'_>, now: i64) -> Result<usize> {
        let cutoff = now.saturating_sub(TMDB_MAX_CACHE_SECS);
        if cutoff <= 0 {
            return Ok(0);
        }
        // Relógio atrasado (data de fábrica) não pode tratar o cache inteiro como "do futuro".
        let future = if now >= CLOCK_FLOOR_SECS { now.saturating_add(86_400) } else { i64::MAX };
        let old_rows: Vec<(String, String, String, String)> = {
            let mut st = tx.prepare(
                "SELECT kind, source_id, item_id, payload_json FROM media_metadata WHERE fetched_at < ?1 OR fetched_at > ?2",
            )?;
            let rows = st.query_map(params![cutoff, future], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut removed = 0usize;
        for (k, s, i, p) in old_rows {
            if serde_json::from_str::<MediaMetadata>(&p).is_ok_and(|m| m.is_tmdb_cache_expired(now)) {
                removed += tx.execute(
                    "DELETE FROM media_metadata WHERE kind = ?1 AND source_id = ?2 AND item_id = ?3",
                    params![k, s, i],
                )?;
            }
        }
        tx.execute("DELETE FROM tmdb_matches WHERE at > 0 AND (at <= ?1 OR at > ?2)", params![cutoff, future])?;
        // Elenco, direção e gêneros do gosto vêm do TMDb: o mesmo prazo de 180 dias vale para eles.
        tx.execute("DELETE FROM item_taste WHERE seen_at > 0 AND (seen_at <= ?1 OR seen_at > ?2)", params![cutoff, future])?;
        Ok(removed)
    }

    pub fn purge_expired_tmdb_metadata(&mut self, now: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let removed = Self::purge_expired_tmdb_tx(&tx, now)?;
        tx.commit()?;
        Ok(removed)
    }

    pub fn clear_media_metadata(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM media_metadata", [])?;
        self.conn.execute("DELETE FROM item_taste", [])?;
        Ok(())
    }
}
