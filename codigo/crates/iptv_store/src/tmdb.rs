// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Confirmação pela capa (TMDb): a fila de itens a conferir, o cache por chave de item (positivo
//! e negativo) e a aplicação do `imdb_id` confirmado sobre as notas (`imdb_ratings`).
//!
//! O TMDb só resolve a **identidade**; a nota continua vindo das bases do IMDb: quando o
//! `imdb_id` confirmado é novo, a nota dele é pedida ao trabalho de notas e entra aqui por
//! [`Store::tmdb_apply`].

use std::collections::{HashMap, HashSet};

use iptv_ratings::tmdb::{make_lookup_item, needs_check, poster_hash, CONFIDENCE_POSTER};
use iptv_ratings::{is_skipped_category, Kind, RatingUpdate, TmdbItem, TmdbRecord};
use rusqlite::params;

use crate::error::Result;
use crate::Store;

fn kind_str(k: Kind) -> &'static str {
    match k {
        Kind::Movie => "m",
        Kind::Series => "s",
    }
}

/// Resultado de [`Store::tmdb_apply`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TmdbApplied {
    /// Notas que passaram a apontar para outro título (a capa contradisse o casamento por título).
    pub overridden: u32,
    /// Itens que não tinham nota e passaram a ter.
    pub added: u32,
    /// Notas removidas: a capa mostrou que o título era outro e o certo não tem nota.
    pub removed: u32,
    /// Casamentos por título que a capa só confirmou.
    pub confirmed: u32,
}

impl Store {
    /// Itens (filmes e séries da geração atual) com capa do TMDb que ainda precisam ser
    /// conferidos: sem nota ou com nota `dica`/`popular` (com `all`, também `ano`/`único`), e que
    /// não foram conferidos com esta mesma capa. Um item por chave `título|ano`.
    pub fn tmdb_queue(&self, all: bool) -> Result<Vec<TmdbItem>> {
        let conf: HashMap<(String, String), u8> = {
            let mut st = self
                .conn
                .prepare("SELECT kind, k, confidence FROM imdb_ratings")?;
            let rows = st.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let done: HashMap<(String, String), (i64, i64, i64, String)> = {
            let mut st = self.conn.prepare("SELECT kind, k, ph, at, tmdb_id, imdb_id FROM tmdb_matches")?;
            let rows = st.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
        let mut seen: HashSet<(Kind, String)> = HashSet::new();
        let mut out = Vec::new();
        for (table, kind, ck) in [
            ("vod", Kind::Movie, "vod"),
            ("series", Kind::Series, "series"),
        ] {
            let year_col = if kind == Kind::Movie {
                "ch.year"
            } else {
                "NULL"
            };
            let cover = "CASE WHEN ch.cover IS NULL THEN NULL ELSE COALESCE((SELECT p.prefix \
                FROM url_prefixes p WHERE p.source_id = ch.source_id \
                AND p.generation = ch.generation AND p.id = ch.cover_pfx), '') || ch.cover END";
            let mut st = self.conn.prepare(&format!(
                "SELECT ch.title, {year_col}, {cover}, COALESCE(c.renamed, c.name, '')
                 FROM {table} ch
                 LEFT JOIN categories c ON c.source_id = ch.source_id AND c.kind = '{ck}'
                                       AND c.id = ch.category_id
                 WHERE ch.generation = (SELECT generation FROM sources WHERE id = ch.source_id)
                 ORDER BY ch.source_id, ch.position"
            ))?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i32>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for r in rows {
                let (title, year, cover, group) = r?;
                if is_skipped_category(&group) {
                    continue;
                }
                let Some(item) = make_lookup_item(kind, &title, year, cover.as_deref()) else {
                    continue;
                };
                let id = (kind_str(kind).to_string(), item.key.clone());
                if done.get(&id).is_some_and(|(ph, at, tmdb, imdb)| *ph == poster_hash(&item.poster) && iptv_ratings::tmdb::cache_current(*at, (*tmdb).max(0) as u64, imdb, now)) {
                    continue;
                }
                // já conferido com outra capa (a lista trocou a imagem): confere de novo
                let changed = done.contains_key(&id);
                let c = conf.get(&id).copied();
                if item.poster.is_empty() && c.is_some() && !all && !changed { continue; }
                // nota `capa` sem registro: as conferências foram esquecidas ("conferir de novo")
                let orphan = c == Some(CONFIDENCE_POSTER);
                if !changed && !orphan && !needs_check(c, all) {
                    continue;
                }
                if seen.insert((kind, item.key.clone())) {
                    out.push(item);
                }
            }
        }
        Ok(out)
    }

    /// Grava conferências (cache positivo e negativo). Um resultado novo para a mesma chave
    /// substitui o antigo e volta a precisar de aplicação.
    pub fn tmdb_save(&mut self, recs: &[TmdbRecord]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut ins = tx.prepare(
                "INSERT OR REPLACE INTO tmdb_matches (kind, k, tmdb_id, imdb_id, ph, at, by, applied)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
            )?;
            for r in recs {
                ins.execute(params![
                    r.k,
                    r.key,
                    r.tmdb_id as i64,
                    r.imdb_id,
                    r.ph,
                    r.at,
                    r.by
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// `imdb_id` confirmados ainda não aplicados cuja nota o banco não tem (para pedir ao
    /// trabalho de notas).
    pub fn tmdb_ids_without_rating(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT t.imdb_id FROM tmdb_matches t
             WHERE t.applied = 0 AND t.imdb_id <> ''
               AND NOT EXISTS (SELECT 1 FROM imdb_ratings r WHERE r.imdb_id = t.imdb_id)",
        )?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Há confirmações pendentes de aplicação?
    pub fn tmdb_unapplied_count(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tmdb_matches WHERE applied = 0 AND imdb_id <> ''",
            [],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Aplica em lote apenas identidades com nota já conhecida, preservando as demais notas.
    pub fn tmdb_apply_known(&mut self, now: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let entries: Vec<(String, String, String, u8, u16, u32)> = {
            let mut st = tx.prepare("SELECT t.kind, t.k, t.imdb_id, t.by, r.rating10, r.votes FROM tmdb_matches t JOIN imdb_ratings r ON r.imdb_id = t.imdb_id WHERE t.applied = 0 AND t.imdb_id <> '' GROUP BY t.kind, t.k")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (kind, key, id, by, rating, votes) in &entries {
            let confidence = if *by == iptv_ratings::tmdb::BY_TITLE { 2 } else { CONFIDENCE_POSTER };
            tx.execute("INSERT OR REPLACE INTO imdb_ratings (kind, k, imdb_id, rating10, votes, confidence, matched_at) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![kind, key, id, rating, votes, confidence, now])?;
            tx.execute("DELETE FROM imdb_seen WHERE kind = ?1 AND k = ?2", params![kind, key])?;
            tx.execute("UPDATE tmdb_matches SET applied = 1 WHERE kind = ?1 AND k = ?2", params![kind, key])?;
        }
        if !entries.is_empty() {
            crate::ratings::bump_ratings_revision(&tx)?;
        }
        tx.commit()?;
        Ok(entries.len())
    }

    /// Aplica as confirmações pendentes sobre `imdb_ratings` (confiança `capa`). `ratings` traz a
    /// nota atual de ids novos (do `title.ratings`); ids que já têm nota no banco dispensam isso.
    /// A capa sempre vence o casamento por título; se o título confirmado não tem nota, a nota
    /// errada do casamento antigo é removida.
    pub fn tmdb_apply(&mut self, ratings: &[RatingUpdate], now: i64) -> Result<TmdbApplied> {
        let fresh: HashMap<&str, (u16, u32)> = ratings
            .iter()
            .map(|u| (u.imdb_id.as_str(), (u.rating10, u.votes)))
            .collect();
        let mut stats = TmdbApplied::default();
        let tx = self.conn.transaction()?;
        {
            let pending: Vec<(String, String, String, u8)> = {
                let mut st = tx.prepare(
                    "SELECT kind, k, imdb_id, by FROM tmdb_matches WHERE applied = 0 AND imdb_id <> ''",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut cur =
                tx.prepare("SELECT imdb_id FROM imdb_ratings WHERE kind = ?1 AND k = ?2")?;
            let mut known =
                tx.prepare("SELECT rating10, votes FROM imdb_ratings WHERE imdb_id = ?1 LIMIT 1")?;
            let mut put = tx.prepare(
                "INSERT OR REPLACE INTO imdb_ratings
                 (kind, k, imdb_id, rating10, votes, confidence, matched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let mut unseen = tx.prepare("DELETE FROM imdb_seen WHERE kind = ?1 AND k = ?2")?;
            let mut del = tx.prepare("DELETE FROM imdb_ratings WHERE kind = ?1 AND k = ?2")?;
            let mut mark =
                tx.prepare("UPDATE tmdb_matches SET applied = 1 WHERE kind = ?1 AND k = ?2")?;
            for (kind, key, imdb, by) in pending {
                let confidence = if by == iptv_ratings::tmdb::BY_TITLE { 2 } else { CONFIDENCE_POSTER };
                let current: Option<String> = cur.query_row(params![kind, key], |r| r.get(0)).ok();
                let rating: Option<(u16, u32)> = fresh.get(imdb.as_str()).copied().or_else(|| {
                    known
                        .query_row(params![imdb], |r| Ok((r.get(0)?, r.get(1)?)))
                        .ok()
                });
                match (rating, &current) {
                    (Some((r, v)), cur_id) => {
                        put.execute(params![kind, key, imdb, r, v, confidence, now])?;
                        unseen.execute(params![kind, key])?;
                        match cur_id {
                            Some(c) if *c == imdb => stats.confirmed += 1,
                            Some(_) => stats.overridden += 1,
                            None => stats.added += 1,
                        }
                    }
                    (None, Some(c)) if *c == imdb => {
                        // mesmo título e sem nota nova: só marca como confirmado pela capa
                        tx.execute(
                            "UPDATE imdb_ratings SET confidence = ?3 WHERE kind = ?1 AND k = ?2",
                            params![kind, key, confidence],
                        )?;
                        stats.confirmed += 1;
                    }
                    (None, Some(_)) => {
                        del.execute(params![kind, key])?;
                        stats.removed += 1;
                    }
                    (None, None) => {
                        tx.execute("INSERT OR REPLACE INTO imdb_seen (kind, k, at) VALUES (?1, ?2, ?3)", params![kind, key, now])?;
                    }
                }
                mark.execute(params![kind, key])?;
            }
        }
        if stats.overridden + stats.added + stats.removed > 0 {
            crate::ratings::bump_ratings_revision(&tx)?;
        }
        tx.commit()?;
        Ok(stats)
    }

    /// Itens confirmados pela capa (com `imdb_id`).
    pub fn tmdb_confirmed_count(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tmdb_matches WHERE tmdb_id <> 0 AND imdb_id <> ''",
            [],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Itens já conferidos (positivos e negativos).
    pub fn tmdb_checked_count(&self) -> Result<usize> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tmdb_matches", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Esquece as conferências ("Conferir de novo"): tudo volta à fila. As notas já aplicadas
    /// ficam como estão.
    pub fn tmdb_clear(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM tmdb_matches", [])?;
        Ok(())
    }
}
