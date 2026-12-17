//! Cache local de metadados ricos (Xtream + TMDb) no SQLite com validade (30 dias) e limite LRU.

use iptv_core::metadata::{MediaMetadata, MetadataKind, METADATA_MAX_ENTRIES};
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
    /// Lê metadados em cache (entradas vencidas seguem disponíveis para uso offline até haver atualização).
    pub fn get_media_metadata(
        &self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
        _now: Option<i64>,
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
        Ok(payload.and_then(|p| serde_json::from_str::<MediaMetadata>(&p).ok()))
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

    /// `tmdb_id` já confirmado pela capa em `tmdb_matches`, se houver.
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
        let tid: Option<i64> = self
            .conn
            .query_row(
                "SELECT tmdb_id FROM tmdb_matches WHERE kind = ?1 AND k = ?2 AND tmdb_id > 0",
                params![k_char, key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(tid.and_then(|n| u64::try_from(n).ok()).filter(|&n| n > 0))
    }

    pub fn clear_media_metadata(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM media_metadata", [])?;
        self.conn.execute("DELETE FROM item_taste", [])?;
        Ok(())
    }
}
