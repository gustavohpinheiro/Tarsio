// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Numa lista M3U o id é o hash do endereço: quando os endereços mudam (senha nova, por exemplo), o que foi
//! assistido segue para o id novo pela identidade estável do item, só quando há um único candidato.

use std::collections::{HashMap, HashSet};

use iptv_core::favorites::{favorite_key, FavoriteKey};
use iptv_core::model::CategoryKind;
use rusqlite::{params, OptionalExtension, Transaction};

use crate::catalog::Catalog;
use crate::{Result, Store};

/// Ids que a casca guarda fora do banco (lista JSON `[id, …]`), gravados por ela.
const TRACKED_IDS: &str = "rebind.tracked";
/// Trocas ainda não buscadas pela casca (objeto JSON antigo → novo).
const REBOUND_IDS: &str = "rebind.map";

const USER_TABLES: [&str; 3] = ["progress", "recommendation_history", "preferences"];
const LIVE_PREFS: &str = "SELECT key, value FROM settings WHERE key LIKE 'pref:%last_live' OR key LIKE 'pref:%recent_live'";

enum Identity {
    Item(FavoriteKey),
    Episode(String, i64, i64),
}

impl Store {
    /// Ids que a casca guarda fora do banco e que também devem seguir o item.
    pub fn set_tracked_ids(&mut self, ids: &[String]) -> Result<()> {
        let json = serde_json::to_string(ids)?;
        if self.get_setting(TRACKED_IDS)?.as_deref() != Some(json.as_str()) {
            self.set_setting(TRACKED_IDS, &json)?;
        }
        Ok(())
    }

    /// Trocas (objeto JSON antigo → novo) desde a última busca; vazio quando não houve.
    pub fn take_rebound_ids(&mut self) -> Result<String> {
        let Some(json) = self.get_setting(REBOUND_IDS)?.filter(|json| !json.is_empty()) else { return Ok(String::new()) };
        self.set_setting(REBOUND_IDS, "")?;
        Ok(json)
    }
}

/// O que identificava, na geração antiga, cada item que o usuário ainda referencia.
pub(crate) struct Rebind {
    wanted: Vec<(String, Identity)>,
}

fn setting(tx: &Transaction<'_>, key: &str) -> Result<Option<String>> {
    Ok(tx.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

fn put_setting(tx: &Transaction<'_>, key: &str, value: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn referenced_ids(tx: &Transaction<'_>, source: &str) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    for table in USER_TABLES {
        let mut st = tx.prepare(&format!("SELECT item_key FROM {table} WHERE source_id = ?1"))?;
        for id in st.query_map([source], |r| r.get::<_, String>(0))? {
            ids.insert(id?);
        }
    }
    let prefix = format!("{source}|");
    let mut st = tx.prepare(LIVE_PREFS)?;
    for value in st.query_map([], |r| r.get::<_, String>(1))? {
        ids.extend(value?.lines().filter_map(|line| line.strip_prefix(&prefix)).map(str::to_string));
    }
    if let Some(tracked) = setting(tx, TRACKED_IDS)? {
        ids.extend(serde_json::from_str::<Vec<String>>(&tracked).unwrap_or_default());
    }
    Ok(ids)
}

impl Rebind {
    /// Chamada antes de qualquer mudança: nomes de categoria e itens ainda são os antigos.
    pub(crate) fn collect(tx: &Transaction<'_>, source: &str, generation: i64) -> Result<Self> {
        let ids = referenced_ids(tx, source)?;
        let mut wanted = Vec::new();
        if ids.is_empty() {
            return Ok(Self { wanted });
        }
        let category = "(SELECT c.name FROM categories c WHERE c.source_id = i.source_id AND c.kind = ";
        let mut channel = tx.prepare(&format!(
            "SELECT i.tvg_id, i.name, COALESCE(NULLIF(i.grp, ''), {category}'live' AND c.id = i.category_id), i.category_id)
             FROM channels i WHERE i.source_id = ?1 AND i.generation = ?2 AND i.id = ?3"
        ))?;
        let titled = |table: &str, kind: &str| {
            format!(
                "SELECT i.title, COALESCE({category}'{kind}' AND c.id = i.category_id), i.category_id)
                 FROM {table} i WHERE i.source_id = ?1 AND i.generation = ?2 AND i.id = ?3"
            )
        };
        let mut vod = tx.prepare(&titled("vod", "vod"))?;
        let mut series = tx.prepare(&titled("series", "series"))?;
        let mut episode = tx.prepare(
            "SELECT series_id, season, number FROM episodes WHERE source_id = ?1 AND generation = ?2 AND id = ?3",
        )?;
        for id in ids {
            let at = params![source, generation, id];
            let found = if let Some(row) = episode.query_row(at, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()? {
                let (series_id, season, number) = row;
                Some(Identity::Episode(series_id, season, number))
            } else if let Some((tvg, name, group)) = channel
                .query_row(at, |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))
                .optional()?
            {
                favorite_key(source, CategoryKind::Live, tvg.as_deref(), &name, group.as_deref()).map(Identity::Item)
            } else {
                let mut found = None;
                for (statement, kind) in [(&mut vod, CategoryKind::Vod), (&mut series, CategoryKind::Series)] {
                    let row = statement.query_row(at, |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))).optional()?;
                    if let Some((title, group)) = row {
                        found = favorite_key(source, kind, None, &title, group.as_deref()).map(Identity::Item);
                        break;
                    }
                }
                found
            };
            if let Some(identity) = found {
                wanted.push((id, identity));
            }
        }
        Ok(Self { wanted })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Fica só com o que sumiu do catálogo novo: sem isso, nada mais precisa ser percorrido.
    pub(crate) fn retain_gone(&mut self, catalog: &Catalog) {
        if self.wanted.is_empty() {
            return;
        }
        let present: HashSet<&str> = catalog
            .channels
            .iter()
            .map(|c| c.id.as_str())
            .chain(catalog.vod.iter().map(|v| v.id.as_str()))
            .chain(catalog.series.iter().map(|s| s.id.as_str()))
            .chain(catalog.episodes.iter().map(|e| e.id.as_str()))
            .collect();
        self.wanted.retain(|(id, _)| !present.contains(id.as_str()));
    }

    /// Troca antigo → novo dos itens que têm um único candidato no catálogo novo.
    pub(crate) fn resolve(
        self,
        catalog: &Catalog,
        candidates: &HashMap<FavoriteKey, Option<String>>,
    ) -> HashMap<String, String> {
        let mut episodes: HashMap<(&str, i64, i64), Option<&str>> = HashMap::new();
        if self.wanted.iter().any(|(_, identity)| matches!(identity, Identity::Episode(..))) {
            for e in &catalog.episodes {
                episodes
                    .entry((e.series_id.as_str(), e.season as i64, e.number as i64))
                    .and_modify(|found| {
                        if *found != Some(e.id.as_str()) {
                            *found = None;
                        }
                    })
                    .or_insert(Some(e.id.as_str()));
            }
        }
        self.wanted
            .into_iter()
            .filter_map(|(old, identity)| {
                let new = match identity {
                    Identity::Item(key) => candidates.get(&key)?.clone()?,
                    Identity::Episode(series, season, number) => {
                        episodes.get(&(series.as_str(), season, number)).copied().flatten()?.to_string()
                    }
                };
                Some((old, new))
            })
            .collect()
    }
}

/// Aplica as trocas ao que está no banco, sem passar por cima do que for mais recente, e as anota para a casca.
pub(crate) fn apply(tx: &Transaction<'_>, source: &str, map: &HashMap<String, String>) -> Result<()> {
    if map.is_empty() {
        return Ok(());
    }
    let columns = [
        ("progress", "kind, item_key, position_secs, duration_secs, updated_at", "kind, ?3, position_secs, duration_secs, updated_at",
         "position_secs = excluded.position_secs, duration_secs = excluded.duration_secs, updated_at = excluded.updated_at"),
        ("recommendation_history", "kind, item_key, updated_at", "kind, ?3, updated_at", "updated_at = excluded.updated_at"),
        ("preferences", "kind, item_key, vote, updated_at", "kind, ?3, vote, updated_at", "vote = excluded.vote, updated_at = excluded.updated_at"),
    ];
    for (table, names, values, update) in columns {
        let mut copy = tx.prepare(&format!(
            "INSERT INTO {table} (profile_id, source_id, {names})
             SELECT profile_id, source_id, {values} FROM {table} WHERE source_id = ?1 AND item_key = ?2
             ON CONFLICT(profile_id, source_id, kind, item_key) DO UPDATE SET {update}
             WHERE excluded.updated_at > {table}.updated_at"
        ))?;
        let mut remove = tx.prepare(&format!("DELETE FROM {table} WHERE source_id = ?1 AND item_key = ?2"))?;
        for (old, new) in map {
            copy.execute(params![source, old, new])?;
            remove.execute(params![source, old])?;
        }
    }
    let prefs: Vec<(String, String)> = {
        let mut st = tx.prepare(LIVE_PREFS)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let prefix = format!("{source}|");
    for (key, value) in prefs {
        let mut seen = HashSet::new();
        let next: Vec<String> = value
            .lines()
            .map(|line| match line.strip_prefix(&prefix).and_then(|id| map.get(id)) {
                Some(new) => format!("{prefix}{new}"),
                None => line.to_string(),
            })
            .filter(|line| seen.insert(line.clone()))
            .collect();
        let next = next.join("\n");
        if next != value {
            put_setting(tx, &key, &next)?;
        }
    }
    let mut pending: HashMap<String, String> =
        setting(tx, REBOUND_IDS)?.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    for new in pending.values_mut() {
        if let Some(next) = map.get(new) {
            new.clone_from(next);
        }
    }
    pending.extend(map.iter().map(|(old, new)| (old.clone(), new.clone())));
    pending.retain(|old, new| old != new);
    put_setting(tx, REBOUND_IDS, &serde_json::to_string(&pending)?)
}
