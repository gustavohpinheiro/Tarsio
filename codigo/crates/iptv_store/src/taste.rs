// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Resumo compacto do gosto por título: gêneros, elenco e direção que o TMDb (ou o provedor) já
//! entregou nos detalhes. É gravado junto com os metadados, sem nenhuma consulta extra, e dura
//! mais que o cache de metadados (que é pequeno); as recomendações leem só esta tabela.
//!
//! Não pertence a nenhum perfil: descreve o título, não o que alguém assistiu. O que cada perfil
//! assistiu, curtiu ou favoritou continua nos sinais do perfil; no modo anônimo esses sinais não são
//! gravados e, portanto, nada é aprendido.

use iptv_core::metadata::{MediaMetadata, MetadataKind};
use iptv_core::recommendations::Credits;
use rusqlite::{params, Connection};

use crate::error::Result;
use crate::Store;

/// Limite de títulos com gosto guardado; os menos recentes saem primeiro.
pub(crate) const TASTE_MAX_ENTRIES: i64 = 2_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemTaste {
    pub genres: Vec<u32>,
    pub credits: Credits,
}

impl ItemTaste {
    pub fn from_metadata(meta: &MediaMetadata) -> Self {
        Self {
            genres: meta.genre_ids.clone(),
            credits: Credits::from_metadata(meta),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.genres.is_empty() && self.credits.is_empty()
    }
}

pub(crate) fn kind_str(kind: MetadataKind) -> &'static str {
    match kind {
        MetadataKind::Vod => "vod",
        MetadataKind::Series => "series",
    }
}

fn encode(ids: &[u32]) -> String {
    ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

fn decode(text: &str) -> Vec<u32> {
    text.split(',').filter_map(|s| s.parse().ok()).collect()
}

/// Grava (ou substitui) o gosto do título. Títulos sem nada útil não gastam linha. Devolve `true`
/// quando o título é novo na tabela; só então vale a pena podar o excedente (`prune`).
pub(crate) fn upsert(
    conn: &Connection,
    kind: MetadataKind,
    source_id: &str,
    item_id: &str,
    taste: &ItemTaste,
    now: i64,
) -> Result<bool> {
    if taste.is_empty() {
        return Ok(false);
    }
    let existed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM item_taste WHERE kind = ?1 AND source_id = ?2 AND item_id = ?3)",
        params![kind_str(kind), source_id, item_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO item_taste (kind, source_id, item_id, genres, cast_ids, directors, seen_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            kind_str(kind),
            source_id,
            item_id,
            encode(&taste.genres),
            encode(&taste.credits.cast),
            encode(&taste.credits.directors),
            now
        ],
    )?;
    Ok(!existed)
}

/// Remove os títulos menos recentes acima do limite.
pub(crate) fn prune(conn: &Connection) -> Result<()> {
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM item_taste", [], |r| r.get(0))?;
    if total > TASTE_MAX_ENTRIES {
        conn.execute(
            "DELETE FROM item_taste WHERE (kind, source_id, item_id) IN (
                SELECT kind, source_id, item_id FROM item_taste ORDER BY seen_at ASC LIMIT ?1)",
            params![total - TASTE_MAX_ENTRIES],
        )?;
    }
    Ok(())
}

/// Preenche a tabela a partir do cache de metadados que já existia antes da migração.
pub(crate) fn backfill(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    let rows: Vec<(String, String, String, i64, String)> = {
        let mut st = tx.prepare(
            "SELECT kind, source_id, item_id, accessed_at, payload_json FROM media_metadata",
        )?;
        let rows = st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (kind, source, item, accessed, payload) in rows {
        let Ok(meta) = serde_json::from_str::<MediaMetadata>(&payload) else {
            continue;
        };
        let kind = if kind == "series" {
            MetadataKind::Series
        } else {
            MetadataKind::Vod
        };
        upsert(tx, kind, &source, &item, &ItemTaste::from_metadata(&meta), accessed)?;
    }
    // Uma poda só, ao fim: contar a tabela a cada linha tornaria o preenchimento quadrático.
    prune(tx)?;
    Ok(())
}

impl Store {
    pub fn item_taste(
        &self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
    ) -> Result<Option<ItemTaste>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .conn
            .query_row(
                "SELECT genres, cast_ids, directors FROM item_taste
                 WHERE kind = ?1 AND source_id = ?2 AND item_id = ?3",
                params![kind_str(kind), source_id, item_id],
                |r| {
                    Ok(ItemTaste {
                        genres: decode(&r.get::<_, String>(0)?),
                        credits: Credits {
                            cast: decode(&r.get::<_, String>(1)?),
                            directors: decode(&r.get::<_, String>(2)?),
                        },
                    })
                },
            )
            .optional()?)
    }

    /// Todos os títulos com gosto guardado, do mais recente ao mais antigo:
    /// `(tipo, fonte, item, gosto)`. No máximo [`TASTE_MAX_ENTRIES`] linhas pequenas.
    pub(crate) fn all_item_taste(&self) -> Result<Vec<(String, String, String, ItemTaste)>> {
        let mut st = self.conn.prepare(
            "SELECT kind, source_id, item_id, genres, cast_ids, directors FROM item_taste
             ORDER BY seen_at DESC, kind, source_id, item_id",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                ItemTaste {
                    genres: decode(&r.get::<_, String>(3)?),
                    credits: Credits {
                        cast: decode(&r.get::<_, String>(4)?),
                        directors: decode(&r.get::<_, String>(5)?),
                    },
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listas_de_ids_fazem_ida_e_volta() {
        assert_eq!(decode(&encode(&[28, 12, 99])), vec![28, 12, 99]);
        assert!(decode("").is_empty());
        assert_eq!(decode("1,x,3"), vec![1, 3]);
    }

    fn gosto(genre: u32) -> ItemTaste {
        ItemTaste {
            genres: vec![genre],
            credits: Credits::default(),
        }
    }

    #[test]
    fn poda_so_em_titulo_novo_e_ao_fim_do_preenchimento() {
        let store = Store::open_in_memory().unwrap();
        let conn = &store.conn;
        for i in 0..TASTE_MAX_ENTRIES + 5 {
            let novo = upsert(conn, MetadataKind::Vod, "s", &format!("i{i}"), &gosto(1), i).unwrap();
            assert!(novo, "título inédito");
        }
        // Sem poda por gravação: a tabela passou do limite até alguém podar.
        let total = |c: &Connection| c.query_row("SELECT COUNT(*) FROM item_taste", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(total(conn), TASTE_MAX_ENTRIES + 5);
        prune(conn).unwrap();
        assert_eq!(total(conn), TASTE_MAX_ENTRIES);
        let antigo = store.item_taste(MetadataKind::Vod, "s", "i0").unwrap();
        assert!(antigo.is_none(), "o menos recente saiu");
        // Regravar um título existente não é inserção nova.
        let novo = upsert(conn, MetadataKind::Vod, "s", "i100", &gosto(2), 9_999_999).unwrap();
        assert!(!novo);
        assert_eq!(store.item_taste(MetadataKind::Vod, "s", "i100").unwrap().unwrap().genres, vec![2]);
    }

    #[test]
    fn salvar_metadados_mantem_o_limite_sem_contar_a_cada_regravacao() {
        let mut store = Store::open_in_memory().unwrap();
        let mut meta = MediaMetadata::empty(MetadataKind::Vod, 1);
        meta.genre_ids = vec![28];
        for i in 0..TASTE_MAX_ENTRIES + 3 {
            store
                .save_media_metadata(MetadataKind::Vod, "s", &format!("i{i}"), &meta, Some(i + 1))
                .unwrap();
        }
        assert_eq!(store.all_item_taste().unwrap().len() as i64, TASTE_MAX_ENTRIES);
    }
}
