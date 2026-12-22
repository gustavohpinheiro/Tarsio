// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Consultas auxiliares para as cascas (busca, canal por número, itens por id, episódios
//! sob demanda, "continuar assistindo").

use iptv_core::epg::fold;
use iptv_core::model::{CategoryKind, Channel, Episode, Series, Vod};
use rusqlite::functions::FunctionFlags;
use rusqlite::{params, Connection, OptionalExtension};

use crate::catalog::{
    channel_from_row, expanded, series_from_row, table_of, vod_from_row, CHANNEL_COLS,
    EPISODE_COLS, SERIES_COLS, VOD_COLS,
};
use crate::error::{Result, StoreError};
use crate::prefix::Prefixes;
use crate::{cat_kind_str, Store};

/// Fonte, série, episódios vistos, total e carimbo da última conclusão.
pub type WatchedSeriesRow = (String, String, u32, u32, i64);

/// Registra as funções SQL auxiliares (`fold` para busca e `tkey_same` para desempate de versões).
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
    conn.create_scalar_function(
        "tkey_same",
        5,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let ks = ctx.get_raw(0).as_str().unwrap_or("");
            let kind = match ks {
                "vod" => CategoryKind::Vod,
                "series" => CategoryKind::Series,
                _ => CategoryKind::Live,
            };
            let t1 = ctx.get_raw(1).as_str().unwrap_or("");
            let y1: Option<i64> = ctx.get(2)?;
            let t2 = ctx.get_raw(3).as_str().unwrap_or("");
            let y2: Option<i64> = ctx.get(4)?;
            let same = match (
                iptv_core::versions::title_key(kind, t1, y1.map(|y| y as i32)),
                iptv_core::versions::title_key(kind, t2, y2.map(|y| y as i32)),
            ) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            Ok(i64::from(same))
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

/// Consulta FTS5 a partir do texto digitado: cada palavra (dobrada: sem acento, caixa nem
/// pontuação) vira um prefixo (`"palavra"*`) e todas precisam casar (E). Vazia = sem busca.
pub(crate) fn fts_match(query: &str) -> Option<String> {
    let folded = fold(query);
    let terms: Vec<String> = folded
        .split_whitespace()
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Tabela FTS5 de cada tipo.
pub(crate) fn fts_table(kind: CategoryKind) -> &'static str {
    match kind {
        CategoryKind::Live => "fts_live",
        CategoryKind::Vod => "fts_vod",
        CategoryKind::Series => "fts_series",
    }
}

/// Reconstrói o índice de busca de uma fonte a partir da geração atual do catálogo.
pub(crate) fn rebuild_search(conn: &Connection, source_id: &str) -> Result<()> {
    let Some(sx) = conn
        .query_row(
            "SELECT rowid FROM sources WHERE id = ?1",
            [source_id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    for kind in [CategoryKind::Live, CategoryKind::Vod, CategoryKind::Series] {
        let (fts, table, col) = (
            fts_table(kind),
            table_of(kind),
            if kind == CategoryKind::Live {
                "name"
            } else {
                "title"
            },
        );
        conn.execute(&format!("DELETE FROM {fts} WHERE sx = ?1"), [sx])?;
        conn.execute(
            &format!(
                "INSERT INTO {fts} (name, sx, pos)
                 SELECT fold(t.{col}), ?1, t.position FROM {table} t
                 WHERE t.source_id = ?2
                   AND t.generation = (SELECT generation FROM sources WHERE id = ?2)"
            ),
            params![sx, source_id],
        )?;
    }
    Ok(())
}

fn parse_kind(s: &str) -> Option<CategoryKind> {
    match s {
        "live" => Some(CategoryKind::Live),
        "vod" => Some(CategoryKind::Vod),
        "series" => Some(CategoryKind::Series),
        _ => None,
    }
}

/// Registro de progresso de filme com título/ano/categoria para unificar por objeto.
#[derive(Debug, Clone)]
pub struct VodProgressRow {
    pub source_id: String,
    pub item_id: String,
    pub position_secs: i64,
    pub duration_secs: Option<i64>,
    pub updated_at: i64,
    pub title: String,
    pub year: Option<i32>,
    pub category_id: Option<String>,
}

type RowMap<T> = fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>;

impl Store {
    fn search_items<T>(
        &self,
        kind: CategoryKind,
        cols: &str,
        (source_id, category, query, limit): (&str, Option<&str>, &str, usize),
        allowed_categories: Option<&[String]>,
        allow_locked: bool,
        map: RowMap<T>,
    ) -> Result<Vec<T>> {
        let Some(m) = fts_match(query) else {
            return Ok(Vec::new());
        };
        let q = fold(query);
        let table = table_of(kind);
        let fts = fts_table(kind);
        // Mesmas regras de visibilidade das páginas: categorias ocultas ficam de fora; bloqueadas dependem de `allow_locked`.
        // O FTS5 acha as posições (prefixos de palavra, sem acento); a ordem põe primeiro os
        // nomes que começam pela busca e depois segue a lista do provedor.
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let allowed_filter = if allowed_categories.is_some() { "AND ch.category_id IN (SELECT value FROM json_each(?6))" } else { "" };
        let inner = format!(
            "SELECT ch.* FROM {fts}
             JOIN {table} ch ON ch.source_id = ?1 AND ch.position = {fts}.pos
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
             WHERE {fts} MATCH ?2
               AND {fts}.sx = (SELECT rowid FROM sources WHERE id = ?1)
               AND (?5 IS NULL OR ch.category_id = ?5)
               {allowed_filter}
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND {blocked}))
             ORDER BY ({fts}.name LIKE ?3) DESC, ch.position
             LIMIT ?4",
            kind_s = cat_kind_str(kind)
        );
        let sql = expanded(cols, &inner);
        let mut st = self.conn.prepare_cached(&sql)?;
        let mut args: Vec<rusqlite::types::Value> = vec![source_id.to_owned().into(), m.into(), format!("{q}%").into(), (limit as i64).into(), category.map(str::to_owned).into()];
        if let Some(categories) = allowed_categories { args.push(serde_json::to_string(categories)?.into()); }
        let rows = st.query_map(rusqlite::params_from_iter(args), map)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// O índice de busca está pronto e serve para achar títulos? (`needs_fts` pendente = ainda não.)
    pub fn title_index_ready(&self) -> Result<bool> {
        Ok(self.get_setting("needs_fts")?.as_deref() != Some("1"))
    }

    /// Candidatos a "outra versão" de um título: itens da geração atual cujo nome (dobrado) contém
    /// todas as palavras de `folded_title` inteiras (sem prefixos, em qualquer ordem), pela
    /// ordem do provedor, em páginas (`limit`/`offset`). Usa o índice FTS5 (nenhuma varredura do
    /// catálogo); quem chama confere a chave exata do título (`versions::title_key`) e continua
    /// paginando enquanto a página vier cheia. Categorias ocultas ou bloqueadas ficam de fora.
    fn title_candidates<T>(&self, kind: CategoryKind, cols: &str, (source_id, folded_title, limit, offset): (&str, &str, usize, usize), allow_locked: bool, map: RowMap<T>) -> Result<Vec<T>> {
        let words: Vec<String> = fold(folded_title).split_whitespace().map(str::to_owned).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        // cada palavra inteira, em qualquer ordem: a chave pode ter tirado algo do meio do título
        let m = words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" ");
        let table = table_of(kind);
        let fts = fts_table(kind);
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let inner = format!(
            "SELECT ch.* FROM {fts}
             JOIN {table} ch ON ch.source_id = ?1 AND ch.position = {fts}.pos
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
             WHERE {fts} MATCH ?2
               AND {fts}.sx = (SELECT rowid FROM sources WHERE id = ?1)
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND {blocked}))
             ORDER BY ch.position
             LIMIT ?3 OFFSET ?4",
            kind_s = cat_kind_str(kind)
        );
        let sql = expanded(cols, &inner);
        let mut st = self.conn.prepare_cached(&sql)?;
        let rows = st.query_map(params![source_id, m, limit as i64, offset as i64], map)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Canais cujo nome tem todas as palavras de `folded_title` (ver `title_candidates`).
    pub fn channels_matching_title(&self, source_id: &str, folded_title: &str, limit: usize, offset: usize) -> Result<Vec<Channel>> {
        self.channels_matching_title_ex(source_id, folded_title, limit, offset, false)
    }

    pub fn channels_matching_title_ex(&self, source_id: &str, folded_title: &str, limit: usize, offset: usize, allow_locked: bool) -> Result<Vec<Channel>> {
        self.title_candidates(CategoryKind::Live, CHANNEL_COLS, (source_id, folded_title, limit, offset), allow_locked, channel_from_row)
    }

    /// Filmes cujo título tem todas as palavras de `folded_title` (ver `title_candidates`).
    pub fn vod_matching_title(&self, source_id: &str, folded_title: &str, limit: usize, offset: usize) -> Result<Vec<Vod>> {
        self.vod_matching_title_ex(source_id, folded_title, limit, offset, false)
    }

    pub fn vod_matching_title_ex(&self, source_id: &str, folded_title: &str, limit: usize, offset: usize, allow_locked: bool) -> Result<Vec<Vod>> {
        self.title_candidates(CategoryKind::Vod, VOD_COLS, (source_id, folded_title, limit, offset), allow_locked, vod_from_row)
    }

    /// Séries cujo título tem todas as palavras de `folded_title` (ver `title_candidates`).
    pub fn series_matching_title(&self, source_id: &str, folded_title: &str, limit: usize, offset: usize) -> Result<Vec<Series>> {
        self.series_matching_title_ex(source_id, folded_title, limit, offset, false)
    }

    pub fn series_matching_title_ex(&self, source_id: &str, folded_title: &str, limit: usize, offset: usize, allow_locked: bool) -> Result<Vec<Series>> {
        self.title_candidates(CategoryKind::Series, SERIES_COLS, (source_id, folded_title, limit, offset), allow_locked, series_from_row)
    }

    /// Busca canais por nome (sem acentos/caixa); prefixos primeiro, depois pela ordem da lista.
    pub fn search_channels(
        &self,
        source_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Channel>> {
        self.search_channels_in(source_id, None, query, limit)
    }

    /// Como [`Store::search_channels`], restrita a uma categoria (`None` = todas).
    pub fn search_channels_in(
        &self,
        source_id: &str,
        category: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Channel>> {
        self.search_items(
            CategoryKind::Live,
            CHANNEL_COLS,
            (source_id, category, query, limit),
            None,
            false,
            channel_from_row,
        )
    }

    pub fn search_vod(&self, source_id: &str, query: &str, limit: usize) -> Result<Vec<Vod>> {
        self.search_vod_in(source_id, None, query, limit)
    }

    /// Filmes cujo título casa com `query`, restritos a uma categoria (`None` = todas).
    pub fn search_vod_in(
        &self,
        source_id: &str,
        category: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Vod>> {
        self.search_items(
            CategoryKind::Vod,
            VOD_COLS,
            (source_id, category, query, limit),
            None,
            false,
            vod_from_row,
        )
    }

    pub fn search_series(&self, source_id: &str, query: &str, limit: usize) -> Result<Vec<Series>> {
        self.search_series_in(source_id, None, query, limit)
    }

    /// Séries cujo título casa com `query`, restritas a uma categoria (`None` = todas).
    pub fn search_series_in(
        &self,
        source_id: &str,
        category: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Series>> {
        self.search_items(
            CategoryKind::Series,
            SERIES_COLS,
            (source_id, category, query, limit),
            None,
            false,
            series_from_row,
        )
    }

    pub fn search_channels_for_profile(&self, profile_id: i64, source: &str, category: Option<&str>, query: &str, limit: usize) -> Result<Vec<Channel>> {
        self.search_channels_for_profile_ex(profile_id, source, category, query, limit, false)
    }

    pub fn search_channels_for_profile_ex(&self, profile_id: i64, source: &str, category: Option<&str>, query: &str, limit: usize, allow_locked: bool) -> Result<Vec<Channel>> {
        let allowed = self.profile_categories(profile_id, source, CategoryKind::Live)?;
        self.search_items(CategoryKind::Live, CHANNEL_COLS, (source, category, query, limit), allowed.as_deref(), allow_locked, channel_from_row)
    }

    pub fn search_vod_for_profile(&self, profile_id: i64, source: &str, category: Option<&str>, query: &str, limit: usize) -> Result<Vec<Vod>> {
        self.search_vod_for_profile_ex(profile_id, source, category, query, limit, false)
    }

    pub fn search_vod_for_profile_ex(&self, profile_id: i64, source: &str, category: Option<&str>, query: &str, limit: usize, allow_locked: bool) -> Result<Vec<Vod>> {
        let allowed = self.profile_categories(profile_id, source, CategoryKind::Vod)?;
        self.search_items(CategoryKind::Vod, VOD_COLS, (source, category, query, limit), allowed.as_deref(), allow_locked, vod_from_row)
    }

    pub fn search_series_for_profile(&self, profile_id: i64, source: &str, category: Option<&str>, query: &str, limit: usize) -> Result<Vec<Series>> {
        self.search_series_for_profile_ex(profile_id, source, category, query, limit, false)
    }

    pub fn search_series_for_profile_ex(&self, profile_id: i64, source: &str, category: Option<&str>, query: &str, limit: usize, allow_locked: bool) -> Result<Vec<Series>> {
        let allowed = self.profile_categories(profile_id, source, CategoryKind::Series)?;
        self.search_items(CategoryKind::Series, SERIES_COLS, (source, category, query, limit), allowed.as_deref(), allow_locked, series_from_row)
    }

    /// Canal de número `number` (o primeiro, pela ordem da lista). Respeita categorias ocultas.
    pub fn channel_by_number(&self, source_id: &str, number: u32) -> Result<Option<Channel>> {
        self.channel_by_number_ex(source_id, number, false)
    }

    pub fn channel_by_number_ex(&self, source_id: &str, number: u32, allow_locked: bool) -> Result<Option<Channel>> {
        let cat_filter = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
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
                           AND c.id = ch.category_id AND {cat_filter}))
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
                &format!(
                    "SELECT {EPISODE_COLS} FROM episodes ch
                     WHERE ch.source_id = ?1 AND ch.id = ?2
                       AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)"
                ),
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

    /// Revisão incremental de `tkey` da fonte (sobe quando `update_vod_details` muda o ano/`tkey` com colisão).
    pub fn tkey_revision(&self, source_id: &str) -> i64 {
        self.get_setting(&format!("tkey_rev:{source_id}"))
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    /// Revisão local de `tkey` da fonte (sobe sempre que `update_vod_details` muda `tkey`, mesmo sem colisão).
    pub fn tkey_local_revision(&self, source_id: &str) -> i64 {
        self.get_setting(&format!("tkey_local_rev:{source_id}"))
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    /// Atualiza os detalhes de um filme após a consulta sob demanda (só preenche o que veio).
    pub fn update_vod_details(
        &mut self,
        source_id: &str,
        id: &str,
        details: (Option<&str>, Option<&str>, Option<i32>, Option<i64>),
    ) -> Result<()> {
        let (cover, plot, year, duration_secs) = details;
        let old_tkey: Option<i64> = if year.is_some() {
            self.conn
                .query_row(
                    "SELECT tkey FROM vod WHERE source_id = ?1 AND id = ?2
                       AND generation = (SELECT generation FROM sources WHERE id = ?1)",
                    params![source_id, id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten()
        } else {
            None
        };
        self.conn.execute(
            "UPDATE vod SET cover = COALESCE(?3, cover), plot = COALESCE(?4, plot),
                            year = COALESCE(?5, year), duration_secs = COALESCE(?6, duration_secs)
             WHERE source_id = ?1 AND id = ?2
               AND generation = (SELECT generation FROM sources WHERE id = ?1)",
            params![source_id, id, cover, plot, year, duration_secs],
        )?;
        if year.is_some() {
            // o ano novo muda a chave de nota e a chave exata de versão (`tkey`) do filme
            if let Some(v) = self.vod(source_id, id)? {
                let rkey = iptv_ratings::item_key(&v.title, v.year).unwrap_or_default();
                let tkey = iptv_core::versions::stable_tkey(CategoryKind::Vod, &v.title, v.year);
                self.conn.execute(
                    "UPDATE vod SET rkey = ?3, tkey = ?4 WHERE source_id = ?1 AND id = ?2
                     AND generation = (SELECT generation FROM sources WHERE id = ?1)",
                    params![source_id, id, rkey, tkey],
                )?;
                if old_tkey != Some(tkey) {
                    let lkey = format!("tkey_local_rev:{source_id}");
                    let lprev: i64 = self.get_setting(&lkey)?.and_then(|s| s.parse().ok()).unwrap_or(0);
                    self.set_setting(&lkey, &(lprev + 1).to_string())?;
                    let old_hits = old_tkey.is_some_and(|ot| {
                        ot != 0 && self.has_other_vod_tkey(ot, source_id, id).unwrap_or(true)
                    });
                    let new_hits = tkey != 0
                        && self.has_other_vod_tkey(tkey, source_id, id).unwrap_or(true);
                    if old_hits || new_hits {
                        let key = format!("tkey_rev:{source_id}");
                        let prev: i64 = self.get_setting(&key)?.and_then(|s| s.parse().ok()).unwrap_or(0);
                        self.set_setting(&key, &(prev + 1).to_string())?;
                    }
                }
            }
        }
        Ok(())
    }

    fn has_other_vod_tkey(&self, tkey: i64, source_id: &str, vod_id: &str) -> Result<bool> {
        if tkey == 0 {
            return Ok(false);
        }
        Ok(self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sources s CROSS JOIN vod ch
                WHERE ch.source_id = s.id AND ch.generation = s.generation
                  AND ch.tkey = ?1 AND ch.tkey IS NOT NULL AND ch.tkey != 0
                  AND NOT (ch.source_id = ?2 AND ch.id = ?3)
            )",
            params![tkey, source_id, vod_id],
            |r| r.get::<_, i64>(0),
        )? != 0)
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
        let mut pfx = Prefixes::load(&tx, source_id, gen)?;
        let mut n = 0;
        {
            let mut st = tx.prepare(
                "INSERT OR REPLACE INTO episodes
                 (source_id, generation, id, series_id, season, number, title, duration_secs, container, url, url_pfx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for e in episodes {
                let (url_pfx, url) = pfx.intern(&e.url);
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
                    url,
                    url_pfx
                ])?;
                n += 1;
            }
        }
        pfx.save(&tx, source_id, gen)?;
        tx.commit()?;
        Ok(n)
    }

    /// Itens com progresso salvo, do mais recente ao mais antigo (exclui canais ao vivo e os
    /// já concluídos: posição acima de 95% quando a duração é conhecida). Também pula o item (ou a série
    /// do episódio) marcado como visto em `recommendation_history` depois do último progresso; voltar a assistir ou
    /// desmarcar o traz de volta.
    pub fn recent_progress(&self, profile_id: i64, limit: usize) -> Result<Vec<RecentItem>> {
        self.recent_progress_page(profile_id, 0, limit)
    }

    /// Página de `recent_progress` por deslocamento (`offset`/`limit`), para percorrer até preencher o limite.
    pub fn recent_progress_page(&self, profile_id: i64, offset: usize, limit: usize) -> Result<Vec<RecentItem>> {
        let mut st = self.conn.prepare_cached(
            "SELECT source_id, kind, item_key, position_secs, duration_secs, updated_at
             FROM progress
             WHERE profile_id = ?1 AND kind != 'live' AND position_secs > 0
               AND (duration_secs IS NULL OR duration_secs <= 0
                    OR position_secs * 100 < duration_secs * 95)
               AND NOT EXISTS (
                    SELECT 1 FROM recommendation_history rh
                    WHERE rh.profile_id = progress.profile_id AND rh.source_id = progress.source_id
                      AND rh.kind = CASE progress.kind WHEN 'series' THEN 'episode' ELSE progress.kind END
                      AND rh.item_key = progress.item_key AND rh.updated_at >= progress.updated_at)
               AND NOT EXISTS (
                    SELECT 1 FROM episodes e
                    JOIN recommendation_history rh ON rh.profile_id = progress.profile_id
                      AND rh.source_id = e.source_id AND rh.kind = 'series' AND rh.item_key = e.series_id
                    WHERE progress.kind = 'series' AND e.source_id = progress.source_id AND e.id = progress.item_key
                      AND e.generation = (SELECT generation FROM sources WHERE id = e.source_id)
                      AND rh.updated_at >= progress.updated_at)
             ORDER BY updated_at DESC, item_key LIMIT ?2 OFFSET ?3",
        )?;
        type Raw = (String, String, String, i64, Option<i64>, i64);
        let rows = st.query_map(params![profile_id, limit as i64, offset as i64], |r| {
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

    /// Todos os registros de progresso de filmes (`vod`) do perfil, já com título/ano/categoria da geração atual.
    pub fn vod_progress_all(&self, profile_id: i64) -> Result<Vec<VodProgressRow>> {
        let mut st = self.conn.prepare_cached(
            "SELECT p.source_id, p.item_key, p.position_secs, p.duration_secs, p.updated_at,
                    v.title, v.year, v.category_id
             FROM progress p
             JOIN vod v ON v.source_id = p.source_id AND v.id = p.item_key
                       AND v.generation = (SELECT generation FROM sources WHERE id = p.source_id)
             WHERE p.profile_id = ?1 AND p.kind = 'vod'",
        )?;
        let rows = st.query_map(params![profile_id], |r| {
            Ok(VodProgressRow {
                source_id: r.get(0)?,
                item_id: r.get(1)?,
                position_secs: r.get(2)?,
                duration_secs: r.get(3)?,
                updated_at: r.get(4)?,
                title: r.get(5)?,
                year: r.get(6)?,
                category_id: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Marca/desmarca um item como assistido. Marcar grava posição = duração (ou 1/1 sem
    /// duração conhecida), o que passa do limite de 95% e some de "continuar assistindo".
    pub fn set_watched(
        &mut self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
        watched: bool,
        duration_secs: Option<i64>,
    ) -> Result<()> {
        if watched {
            let d = duration_secs.filter(|d| *d > 0).unwrap_or(1);
            self.set_progress(profile_id, source_id, kind, item_key, d, Some(d))
        } else {
            self.clear_progress(profile_id, source_id, kind, item_key)
        }
    }

    /// Chaves dos itens assistidos (posição a partir de 95% da duração).
    pub fn watched_keys(
        &self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
    ) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached(
            "SELECT item_key FROM progress
             WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3
               AND duration_secs > 0 AND position_secs * 100 >= duration_secs * 95",
        )?;
        let rows = st.query_map(params![profile_id, source_id, cat_kind_str(kind)], |r| {
            r.get::<_, String>(0)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Por série (com episódios já carregados): `(id, assistidos, total)`; só as com algum assistido.
    pub fn series_watch_counts(
        &self,
        profile_id: i64,
        source_id: &str,
    ) -> Result<Vec<(String, u32, u32)>> {
        let mut st = self.conn.prepare(
            "SELECT e.series_id, COUNT(*),
                    SUM(CASE WHEN p.duration_secs > 0
                              AND p.position_secs * 100 >= p.duration_secs * 95 THEN 1 ELSE 0 END)
             FROM episodes e
             LEFT JOIN progress p ON p.profile_id = ?1 AND p.source_id = e.source_id
                                 AND p.kind = 'series' AND p.item_key = e.id
             WHERE e.source_id = ?2
               AND e.generation = (SELECT generation FROM sources WHERE id = ?2)
             GROUP BY e.series_id
             HAVING SUM(CASE WHEN p.duration_secs > 0
                              AND p.position_secs * 100 >= p.duration_secs * 95 THEN 1 ELSE 0 END) > 0",
        )?;
        let rows = st.query_map(params![profile_id, source_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u32>(2)?,
                r.get::<_, u32>(1)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Filmes concluídos (>= 95%) de todas as fontes para o perfil, do mais recente ao mais antigo.
    pub fn watched_vods_ordered(&self, profile_id: i64) -> Result<Vec<(String, String, i64)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT source_id, item_key, updated_at FROM progress
             WHERE profile_id = ?1 AND kind = 'vod'
               AND duration_secs > 0 AND position_secs * 100 >= duration_secs * 95
             ORDER BY updated_at DESC, item_key",
        )?;
        let rows = st.query_map(params![profile_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Chaves `(source_id, episode_id)` de episódios concluídos (>= 95%) do perfil.
    pub fn watched_episode_keys_all(&self, profile_id: i64) -> Result<Vec<(String, String)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT source_id, item_key FROM progress
             WHERE profile_id = ?1 AND kind = 'series'
               AND duration_secs > 0 AND position_secs * 100 >= duration_secs * 95",
        )?;
        let rows = st.query_map(params![profile_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Séries com ao menos um episódio concluído (>= 95%), ordenadas pelo carimbo mais recente.
    pub fn watched_series_ordered(
        &self,
        profile_id: i64,
    ) -> Result<Vec<WatchedSeriesRow>> {
        let mut st = self.conn.prepare_cached(
            "SELECT e.source_id, e.series_id, COUNT(*),
                    SUM(CASE WHEN p.duration_secs > 0
                              AND p.position_secs * 100 >= p.duration_secs * 95 THEN 1 ELSE 0 END),
                    MAX(CASE WHEN p.duration_secs > 0
                              AND p.position_secs * 100 >= p.duration_secs * 95 THEN p.updated_at ELSE 0 END)
             FROM episodes e
             JOIN sources s ON s.id = e.source_id AND e.generation = s.generation
             LEFT JOIN progress p ON p.profile_id = ?1 AND p.source_id = e.source_id
                                 AND p.kind = 'series' AND p.item_key = e.id
             GROUP BY e.source_id, e.series_id
             HAVING SUM(CASE WHEN p.duration_secs > 0
                              AND p.position_secs * 100 >= p.duration_secs * 95 THEN 1 ELSE 0 END) > 0
             ORDER BY MAX(CASE WHEN p.duration_secs > 0
                                AND p.position_secs * 100 >= p.duration_secs * 95 THEN p.updated_at ELSE 0 END) DESC,
                      e.series_id",
        )?;
        let rows = st.query_map(params![profile_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u32>(3)?,
                r.get::<_, u32>(2)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Quantidade de episódios já carregados para uma série (da geração atual).
    pub fn series_episode_count(&self, source_id: &str, series_id: &str) -> Result<u32> {
        let mut st = self.conn.prepare_cached(
            "SELECT COUNT(*) FROM episodes
             WHERE source_id = ?1
               AND generation = (SELECT generation FROM sources WHERE id = ?1)
               AND series_id = ?2",
        )?;
        let n: u32 = st.query_row(params![source_id, series_id], |r| r.get(0))?;
        Ok(n)
    }

    /// Episódios concluídos (>= 95%) do perfil em todas as fontes:
    /// `(source_id, series_id, season, number, episode_id, updated_at)`.
    #[allow(clippy::type_complexity)]
    pub fn watched_episode_coords_all(
        &self,
        profile_id: i64,
    ) -> Result<Vec<(String, String, u32, u32, String, i64)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT p.source_id, e.series_id, e.season, e.number, p.item_key, p.updated_at
             FROM progress p
             JOIN sources s ON s.id = p.source_id
             JOIN episodes e ON e.source_id = p.source_id AND e.generation = s.generation AND e.id = p.item_key
             WHERE p.profile_id = ?1 AND p.kind = 'series'
               AND p.duration_secs > 0 AND p.position_secs * 100 >= p.duration_secs * 95
             ORDER BY p.updated_at DESC, p.item_key",
        )?;
        let rows = st.query_map(params![profile_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u32>(2)?,
                r.get::<_, u32>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
