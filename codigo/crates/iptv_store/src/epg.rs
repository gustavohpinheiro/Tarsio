// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! EPG: canais XMLTV e programação (instantes Unix em UTC).

use iptv_core::epg::EpgChannel;
use iptv_core::model::Programme;
use iptv_core::xmltv::XmltvChannel;
use rusqlite::{params, OptionalExtension, Row};

use crate::error::Result;
use crate::Store;

/// Quantos programas por transação em [`Store::import_programmes`].
const BATCH: usize = 5_000;

fn programme_from_row(r: &Row<'_>) -> rusqlite::Result<Programme> {
    Ok(Programme {
        channel_id: r.get(0)?,
        start: r.get(1)?,
        stop: r.get(2)?,
        title: r.get(3)?,
        desc: r.get(4)?,
        category: r.get(5)?,
    })
}

const PROG_COLS: &str = "channel_id, start, stop, title, desc, category";

impl Store {
    /// Grava (substituindo) os canais declarados no XMLTV. Devolve quantos foram gravados.
    pub fn import_epg_channels<I>(&mut self, channels: I) -> Result<usize>
    where
        I: IntoIterator<Item = XmltvChannel>,
    {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        {
            let mut st = tx.prepare(
                "INSERT INTO epg_channels (id, display_names, icon) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET display_names = excluded.display_names,
                                               icon = excluded.icon",
            )?;
            for c in channels {
                st.execute(params![
                    c.id,
                    serde_json::to_string(&c.display_names)?,
                    c.icon
                ])?;
                n += 1;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Canais do EPG no formato do casamento de `iptv_core::epg`; `future_programs` conta os
    /// programas que começam em `now` ou depois.
    pub fn epg_channels(&self, now: i64) -> Result<Vec<EpgChannel>> {
        let mut st = self.conn.prepare(
            "SELECT e.id, e.display_names,
                    (SELECT COUNT(*) FROM programmes p WHERE p.channel_id = e.id AND p.start >= ?1)
             FROM epg_channels e ORDER BY e.id",
        )?;
        let rows = st.query_map([now], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, names, future) = row?;
            out.push(EpgChannel {
                id,
                display_names: serde_json::from_str(&names)?,
                future_programs: future as usize,
            });
        }
        Ok(out)
    }

    /// Importa programas em lote. Programas com o mesmo `(channel_id, start)` são substituídos
    /// (reimportar o mesmo XMLTV é idempotente). Grava em transações de até 5 000 linhas, sem
    /// materializar o iterador; se o iterador ou o banco falhar no meio, os lotes já
    /// confirmados permanecem. Devolve a quantidade gravada.
    pub fn import_programmes<I>(&mut self, programmes: I) -> Result<usize>
    where
        I: IntoIterator<Item = Programme>,
    {
        let mut iter = programmes.into_iter().peekable();
        let mut total = 0;
        while iter.peek().is_some() {
            let tx = self.conn.transaction()?;
            {
                let mut st = tx.prepare_cached(
                    "INSERT OR REPLACE INTO programmes (channel_id, start, stop, title, desc, category)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?;
                for p in iter.by_ref().take(BATCH) {
                    st.execute(params![
                        p.channel_id,
                        p.start,
                        p.stop,
                        p.title,
                        p.desc,
                        p.category
                    ])?;
                    total += 1;
                }
            }
            tx.commit()?;
        }
        Ok(total)
    }

    /// Remove programas que terminaram antes de `ts`. Devolve quantos foram removidos.
    pub fn purge_programmes_before(&mut self, ts: i64) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM programmes WHERE stop < ?1", [ts])?)
    }

    /// Programas que intersectam `[from, to)` para cada canal, agrupados na ordem de
    /// `channel_ids` e, dentro de cada canal, por início.
    pub fn epg_window<S: AsRef<str>>(
        &self,
        channel_ids: &[S],
        from: i64,
        to: i64,
    ) -> Result<Vec<Programme>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {PROG_COLS} FROM programmes
             WHERE channel_id = ?1 AND stop > ?2 AND start < ?3 ORDER BY start"
        ))?;
        let mut out = Vec::new();
        for id in channel_ids {
            let rows = st.query_map(params![id.as_ref(), from, to], programme_from_row)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// Programa no ar em `now` e o seguinte, para um canal do EPG.
    pub fn now_next(
        &self,
        channel_id: &str,
        now: i64,
    ) -> Result<(Option<Programme>, Option<Programme>)> {
        let current = self
            .conn
            .query_row(
                &format!(
                    "SELECT {PROG_COLS} FROM programmes
                     WHERE channel_id = ?1 AND start <= ?2 AND stop > ?2
                     ORDER BY start DESC LIMIT 1"
                ),
                params![channel_id, now],
                programme_from_row,
            )
            .optional()?;
        let after = current.as_ref().map(|c| c.stop).unwrap_or(now + 1);
        let next = self
            .conn
            .query_row(
                &format!(
                    "SELECT {PROG_COLS} FROM programmes
                     WHERE channel_id = ?1 AND start >= ?2 AND start > ?3
                     ORDER BY start LIMIT 1"
                ),
                params![channel_id, after, now],
                programme_from_row,
            )
            .optional()?;
        Ok((current, next))
    }
}
