//! Consultas auxiliares para as cascas (busca, canal por número, itens por id, episódios
//! sob demanda, "continuar assistindo").

use iptv_core::epg::fold;
use iptv_core::model::{CategoryKind, Channel, Episode, Series, Vod};
use rusqlite::functions::FunctionFlags;
use rusqlite::{params, Connection, OptionalExtension};

use crate::catalog::{
    channel_from_row, series_from_row, table_of, vod_from_row, CHANNEL_COLS, SERIES_COLS, VOD_COLS,
};
use crate::error::{Result, StoreError};
use crate::{cat_kind_str, Store};

/// Registra a função SQL `fold(texto)` (minúsculas, sem acentos nem pontuação), usada na busca.
pub(crate) fn register_functions(conn: &Connection) -> Result<()> {
    conn.create_scalar_function(
        "fold",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let s: String = ctx.get(0)?;
            Ok(fold(&s))
        },
    )?;
    Ok(())
}

/// Item recentemente assistido (para "Continuar assistindo").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentItem {
    pub source_id: String,
    pub kind: CategoryKind,
    pub item_key: String,
    pub position_secs: i64,
    pub duration_secs: Option<i64>,
    pub updated_at: i64,
}

/// Escapa `%`, `_` e `\` para uso em `LIKE ... ESCAPE '\'`; `prefix` omite o `%` inicial.
fn like_pattern(folded: &str, prefix: bool) -> String {
    let mut out = String::with_capacity(folded.len() + 2);
    if !prefix {
        out.push('%');
    }
    for c in folded.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

fn parse_kind(s: &str) -> Option<CategoryKind> {
    match s {
        "live" => Some(CategoryKind::Live),
        "vod" => Some(CategoryKind::Vod),
        "series" => Some(CategoryKind::Series),
        _ => None,
    }
}

type RowMap<T> = fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>;

impl Store {
    fn search_items<T>(
        &self,
        kind: CategoryKind,
        (cols, name_col): (&str, &str),
        (source_id, query, limit): (&str, &str, usize),
        map: RowMap<T>,
    ) -> Result<Vec<T>> {
        let q = fold(query);
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let table = table_of(kind);
        // Mesmas regras de visibilidade das páginas: categorias ocultas/bloqueadas ficam de fora.
        let sql = format!(
            "SELECT {cols} FROM {table} ch
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               AND fold(ch.{name_col}) LIKE ?2 ESCAPE '\\'
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND (c.hidden = 1 OR c.locked = 1)))
             ORDER BY (fold(ch.{name_col}) LIKE ?3 ESCAPE '\\') DESC, ch.position
             LIMIT ?4",
            kind_s = cat_kind_str(kind)
        );
        let mut st = self.conn.prepare_cached(&sql)?;
        let rows = st.query_map(
            params![
                source_id,
                like_pattern(&q, false),
                like_pattern(&q, true),
                limit as i64
            ],
            map,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Busca canais por nome (sem acentos/caixa); prefixos primeiro, depois pela ordem da lista.
    pub fn search_channels(
        &self,
        source_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Channel>> {
        self.search_items(
            CategoryKind::Live,
            (CHANNEL_COLS, "name"),
            (source_id, query, limit),
            channel_from_row,
        )
    }

    pub fn search_vod(&self, source_id: &str, query: &str, limit: usize) -> Result<Vec<Vod>> {
        self.search_items(
            CategoryKind::Vod,
            (VOD_COLS, "title"),
            (source_id, query, limit),
            vod_from_row,
        )
    }

    pub fn search_series(&self, source_id: &str, query: &str, limit: usize) -> Result<Vec<Series>> {
        self.search_items(
            CategoryKind::Series,
            (SERIES_COLS, "title"),
            (source_id, query, limit),
            series_from_row,
        )
    }

    /// Canal de número `number` (o primeiro, pela ordem da lista). Respeita categorias ocultas.
    pub fn channel_by_number(&self, source_id: &str, number: u32) -> Result<Option<Channel>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {CHANNEL_COLS} FROM channels ch
                     WHERE ch.source_id = ?1 AND ch.number = ?2
                       AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
                       AND (ch.category_id IS NULL OR NOT EXISTS (
                         SELECT 1 FROM categories c
                         WHERE c.source_id = ch.source_id AND c.kind = 'live'
                           AND c.id = ch.category_id AND (c.hidden = 1 OR c.locked = 1)))
                     ORDER BY ch.position LIMIT 1"
                ),
                params![source_id, number],
                channel_from_row,
            )
            .optional()?)
    }

    /// Filme da geração atual pela chave natural.
    pub fn vod(&self, source_id: &str, id: &str) -> Result<Option<Vod>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {VOD_COLS} FROM vod ch
                     WHERE ch.source_id = ?1 AND ch.id = ?2
                       AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)"
                ),
                params![source_id, id],
                vod_from_row,
            )
            .optional()?)
    }

    /// Série da geração atual pela chave natural.
    pub fn series(&self, source_id: &str, id: &str) -> Result<Option<Series>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {SERIES_COLS} FROM series ch
                     WHERE ch.source_id = ?1 AND ch.id = ?2
                       AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)"
                ),
                params![source_id, id],
                series_from_row,
            )
            .optional()?)
    }

    /// Episódio da geração atual pela chave natural (`Episode::id`).
    pub fn episode(&self, source_id: &str, id: &str) -> Result<Option<Episode>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, series_id, season, number, title, duration_secs, container, url
                 FROM episodes
                 WHERE source_id = ?1 AND id = ?2
                   AND generation = (SELECT generation FROM sources WHERE id = ?1)",
                params![source_id, id],
                |r| {
                    Ok(Episode {
                        id: r.get(0)?,
                        series_id: r.get(1)?,
                        season: r.get(2)?,
                        number: r.get(3)?,
                        title: r.get(4)?,
                        duration_secs: r.get(5)?,
                        container: r.get(6)?,
                        url: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    /// Atualiza os detalhes (sinopse/capa) de uma série após a consulta sob demanda.
    pub fn update_series_details(
        &mut self,
        source_id: &str,
        id: &str,
        cover: Option<&str>,
        plot: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE series SET cover = COALESCE(?3, cover), plot = COALESCE(?4, plot)
             WHERE source_id = ?1 AND id = ?2
               AND generation = (SELECT generation FROM sources WHERE id = ?1)",
            params![source_id, id, cover, plot],
        )?;
        Ok(())
    }

    /// Atualiza os detalhes de um filme após a consulta sob demanda (só preenche o que veio).
    pub fn update_vod_details(
        &mut self,
        source_id: &str,
        id: &str,
        details: (Option<&str>, Option<&str>, Option<i32>, Option<i64>),
    ) -> Result<()> {
        let (cover, plot, year, duration_secs) = details;
        self.conn.execute(
            "UPDATE vod SET cover = COALESCE(?3, cover), plot = COALESCE(?4, plot),
                            year = COALESCE(?5, year), duration_secs = COALESCE(?6, duration_secs)
             WHERE source_id = ?1 AND id = ?2
               AND generation = (SELECT generation FROM sources WHERE id = ?1)",
            params![source_id, id, cover, plot, year, duration_secs],
        )?;
        Ok(())
    }

    /// Substitui os episódios de uma série na geração atual (carregados sob demanda).
    pub fn replace_episodes(
        &mut self,
        source_id: &str,
        series_id: &str,
        episodes: &[Episode],
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let gen: i64 = tx
            .query_row(
                "SELECT generation FROM sources WHERE id = ?1",
                [source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("fonte {source_id}")))?;
        tx.execute(
            "DELETE FROM episodes WHERE source_id = ?1 AND generation = ?2 AND series_id = ?3",
            params![source_id, gen, series_id],
        )?;
        let mut n = 0;
        {
            let mut st = tx.prepare(
                "INSERT OR REPLACE INTO episodes
                 (source_id, generation, id, series_id, season, number, title, duration_secs, container, url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for e in episodes {
                st.execute(params![
                    source_id,
                    gen,
                    e.id,
                    series_id,
                    e.season,
                    e.number,
                    e.title,
                    e.duration_secs,
                    e.container,
                    e.url
                ])?;
                n += 1;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Itens com progresso salvo, do mais recente ao mais antigo (exclui canais ao vivo e os
    /// já concluídos: posição acima de 95% quando a duração é conhecida).
    pub fn recent_progress(&self, profile_id: i64, limit: usize) -> Result<Vec<RecentItem>> {
        let mut st = self.conn.prepare(
            "SELECT source_id, kind, item_key, position_secs, duration_secs, updated_at
             FROM progress
             WHERE profile_id = ?1 AND kind != 'live' AND position_secs > 0
               AND (duration_secs IS NULL OR duration_secs <= 0
                    OR position_secs * 100 < duration_secs * 95)
             ORDER BY updated_at DESC, item_key LIMIT ?2",
        )?;
        type Raw = (String, String, String, i64, Option<i64>, i64);
        let rows = st.query_map(params![profile_id, limit as i64], |r| {
            Ok::<Raw, rusqlite::Error>((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (source_id, kind, item_key, position_secs, duration_secs, updated_at) = row?;
            if let Some(kind) = parse_kind(&kind) {
                out.push(RecentItem {
                    source_id,
                    kind,
                    item_key,
                    position_secs,
                    duration_secs,
                    updated_at,
                });
            }
        }
        Ok(out)
    }
}
