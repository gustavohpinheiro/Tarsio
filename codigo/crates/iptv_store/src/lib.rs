//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Armazenamento local (SQLite) do player IPTV.
//!
//! * WAL + migrações por `PRAGMA user_version` ([`migrations`]).
//! * Catálogo versionado por `generation`: a atualização de uma fonte é uma única transação
//!   (A8), então leitores em outras conexões nunca veem um catálogo parcial ou misto.
//! * Senhas de fontes **não** são guardadas: só `secret_ref` (ver `iptv_core::secrets`).
//! * O PIN parental é guardado como PBKDF2-HMAC-SHA256 com sal aleatório.

mod catalog;
mod epg;
mod epg_robusto;
pub mod error;
mod extras;
mod maintenance;
mod metadata;
pub mod migrations;
mod prefix;
mod ratings;
mod rebind;
mod reclass;
mod recommendations;
mod recording;
mod taste;
mod tmdb;
mod user;

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use iptv_core::model::{CategoryKind, Source, SourceKind};
use rusqlite::{params, Connection, OptionalExtension, Row};

pub use catalog::{Catalog, Cursor, CursorPage, MultiSourceScope, PageOpts, RefreshStats, WebDupInsert};
pub use epg_robusto::{ChannelBinding, TopicGuidePage, TopicProgrammeRow};
pub use error::{Result, StoreError};
pub use extras::{RecentItem, VodProgressRow};
pub use ratings::ImdbRating;
pub use reclass::ReclassStats;
pub use recommendations::{RecommendedCatalogItem, RecommendationMatch};
pub use taste::ItemTaste;
pub use tmdb::TmdbApplied;
pub use user::{HistoryProgressRow, Profile, Progress, DEFAULT_PROFILE_ID};

/// Conexão com o banco. `Send`, mas não `Sync`: use uma instância por thread (ou um `Mutex`).
pub struct Store {
    pub(crate) conn: Connection,
    /// Quando falso (sessão anônima), os detalhes abertos não alimentam o gosto por título.
    pub(crate) record_taste: bool,
    /// Contexto das recomendações reaproveitado enquanto o banco não muda.
    pub(crate) recommendation_cache: std::sync::Mutex<Option<recommendations::CachedContext>>,
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn source_kind_str(k: SourceKind) -> &'static str {
    match k {
        SourceKind::M3uUrl => "m3u_url",
        SourceKind::M3uFile => "m3u_file",
        SourceKind::Xtream => "xtream",
    }
}

fn parse_source_kind(s: &str) -> Result<SourceKind> {
    match s {
        "m3u_url" => Ok(SourceKind::M3uUrl),
        "m3u_file" => Ok(SourceKind::M3uFile),
        "xtream" => Ok(SourceKind::Xtream),
        other => Err(StoreError::Invalid(format!(
            "tipo de fonte desconhecido: {other}"
        ))),
    }
}

pub(crate) fn cat_kind_str(k: CategoryKind) -> &'static str {
    match k {
        CategoryKind::Live => "live",
        CategoryKind::Vod => "vod",
        CategoryKind::Series => "series",
    }
}

fn source_from_row(r: &Row<'_>) -> rusqlite::Result<(Source, String)> {
    let kind: String = r.get(2)?;
    Ok((
        Source {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: SourceKind::M3uUrl,
            url: r.get(3)?,
            username: r.get(4)?,
            secret_ref: r.get(5)?,
            user_agent: r.get(6)?,
            refresh_hours: r.get(7)?,
        },
        kind,
    ))
}

const SOURCE_COLS: &str = "id, name, kind, url, username, secret_ref, user_agent, refresh_hours";

impl Store {
    /// Abre (ou cria) o banco em `path`, ativa WAL e aplica as migrações pendentes, inclusive os
    /// passos longos que elas deixam marcados (reclassificação de listas M3U antigas, índice de
    /// busca, compactação). Ver [`Store::open_deferred`] para não esperar por eles.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut st = Self::open_deferred(path)?;
        st.run_pending_upgrades()?;
        Ok(st)
    }

    /// Como [`Store::open`], mas os passos longos pós-migração ficam para
    /// [`Store::run_pending_upgrades`] (o executor os roda numa thread, sem travar a abertura).
    pub fn open_deferred(path: impl AsRef<Path>) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    /// Conexão somente-leitura para consultas em segundo plano sem disputar o leitor da UI (WAL).
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
        let conn = Connection::open_with_flags(path, flags)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let _ = conn.pragma_update(None, "cache_size", -8000);
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        extras::register_functions(&conn)?;
        Ok(Self {
            conn,
            record_taste: true,
            recommendation_cache: std::sync::Mutex::new(None),
        })
    }

    /// Banco em memória (testes, modo efêmero). Sem WAL.
    pub fn open_in_memory() -> Result<Self> {
        let mut st = Self::init(Connection::open_in_memory()?)?;
        st.run_pending_upgrades()?;
        Ok(st)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        // `journal_mode` devolve uma linha; em memória o resultado é "memory" (aceito).
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let _ = conn.pragma_update(None, "cache_size", -8000);
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        extras::register_functions(&conn)?;
        let before = migrations::current_version(&conn)?;
        migrations::migrate(&mut conn)?;
        let mut st = Self {
            conn,
            record_taste: true,
            recommendation_cache: std::sync::Mutex::new(None),
        };
        st.backfill_rating_keys()?;
        // banco de uma versão anterior: o catálogo foi reescrito; devolver o espaço ao sistema
        // fica para `run_pending_upgrades` (melhor-esforço)
        if before > 0 && before < migrations::LATEST_VERSION {
            st.set_setting("needs_optimize", "1")?;
        }
        Ok(st)
    }

    /// Versão do esquema do banco aberto.
    pub fn schema_version(&self) -> Result<u32> {
        migrations::current_version(&self.conn)
    }

    // ------------------------------------------------------------------ fontes

    /// Cadastra (ou atualiza os metadados de) uma fonte. Não mexe no catálogo já importado.
    pub fn add_source(&mut self, s: &Source) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sources (id, name, kind, url, username, secret_ref, user_agent, refresh_hours)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name, kind = excluded.kind, url = excluded.url,
               username = excluded.username, secret_ref = excluded.secret_ref,
               user_agent = excluded.user_agent, refresh_hours = excluded.refresh_hours",
            params![
                s.id,
                s.name,
                source_kind_str(s.kind),
                s.url,
                s.username,
                s.secret_ref,
                s.user_agent,
                s.refresh_hours
            ],
        )?;
        Ok(())
    }

    pub fn source(&self, id: &str) -> Result<Option<Source>> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {SOURCE_COLS} FROM sources WHERE id = ?1"),
                [id],
                source_from_row,
            )
            .optional()?;
        row.map(|(mut s, k)| {
            s.kind = parse_source_kind(&k)?;
            Ok(s)
        })
        .transpose()
    }

    pub fn sources(&self) -> Result<Vec<Source>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {SOURCE_COLS} FROM sources ORDER BY name, id"
        ))?;
        let rows = st.query_map([], source_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            let (mut s, k) = r?;
            s.kind = parse_source_kind(&k)?;
            out.push(s);
        }
        Ok(out)
    }

    /// Remove a fonte e todo o seu catálogo/categorias (favoritos e progresso ficam).
    pub fn remove_source(&mut self, id: &str) -> Result<bool> {
        let sx: Option<i64> = self
            .conn
            .query_row("SELECT rowid FROM sources WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(sx) = sx {
            for t in ["fts_live", "fts_vod", "fts_series"] {
                self.conn
                    .execute(&format!("DELETE FROM {t} WHERE sx = ?1"), [sx])?;
            }
        }
        self.conn.execute(
            "DELETE FROM settings WHERE key IN (?1, ?2, ?3)",
            [format!("tkey_rev:{id}"), format!("xtream_conn:{id}"), format!("tkey_local_rev:{id}")],
        )?;
        self.forget_aliases(id)?;
        Ok(self
            .conn
            .execute("DELETE FROM sources WHERE id = ?1", [id])?
            > 0)
    }

    /// Geração atual do catálogo da fonte (0 = nunca importado).
    pub fn generation(&self, source_id: &str) -> Result<i64> {
        self.conn
            .query_row(
                "SELECT generation FROM sources WHERE id = ?1",
                [source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("fonte {source_id}")))
    }

    /// Instante Unix (UTC) da última atualização do catálogo, se houve.
    pub fn last_refresh(&self, source_id: &str) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT last_refresh FROM sources WHERE id = ?1",
                [source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("fonte {source_id}")))
    }

    // ----------------------------------------------------------- configurações

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Versão da conexão SQLite, incrementada ao observar commits de outras conexões.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// Liga ou desliga o registro do gosto por título (desligado no modo anônimo).
    pub fn set_record_taste(&mut self, enabled: bool) {
        self.record_taste = enabled;
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
