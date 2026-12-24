// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Numa lista M3U o id é o hash do endereço: quando os endereços mudam (senha nova, por exemplo), o que foi
//! assistido segue para o id novo pela identidade estável do item, só quando há um único candidato.

use std::collections::{HashMap, HashSet};

use iptv_core::aliases::IdAliases;
use iptv_core::favorites::{favorite_key, FavoriteIdentity, FavoriteKey};
use iptv_core::model::CategoryKind;
use rusqlite::{params, OptionalExtension, Transaction};

use crate::catalog::Catalog;
use crate::{Result, Store};

/// Ids que a casca guarda fora do banco (lista JSON `[id, …]`), gravados por ela.
const TRACKED_IDS: &str = "rebind.tracked";
/// Trocas ainda não buscadas pela casca (objeto JSON antigo → novo).
const REBOUND_IDS: &str = "rebind.map";
/// Trocas guardadas por lista, para o que a conta ainda traz com o id antigo.
const ALIASES: &str = "rebind.aliases";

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

    /// Trocas (objeto JSON antigo → novo) que a casca ainda não confirmou; vazio quando não há.
    pub fn pending_rebound_ids(&self) -> Result<String> {
        Ok(self.get_setting(REBOUND_IDS)?.filter(|json| !json.is_empty() && json != "{}").unwrap_or_default())
    }

    /// A casca gravou estas trocas: só elas saem da fila (as feitas nesse meio tempo ficam).
    pub fn ack_rebound_ids(&mut self, json: &str) -> Result<()> {
        let done: HashMap<String, String> = serde_json::from_str(json)?;
        let Some(stored) = self.get_setting(REBOUND_IDS)?.filter(|json| !json.is_empty()) else { return Ok(()) };
        let mut pending: HashMap<String, String> = serde_json::from_str(&stored).unwrap_or_default();
        pending.retain(|old, new| done.get(old) != Some(new));
        self.set_setting(REBOUND_IDS, &serde_json::to_string(&pending)?)
    }

    /// O id atual de um favorito que chega de fora (conta): a lista pode tê-lo trocado.
    pub fn current_item_id(&self, source: &str, kind: CategoryKind, id: &str) -> Result<String> {
        let exists = match kind {
            CategoryKind::Live => self.channel(source, id)?.is_some(),
            CategoryKind::Vod => self.vod(source, id)?.is_some(),
            CategoryKind::Series => self.series(source, id)?.is_some(),
        };
        if exists {
            return Ok(id.to_string());
        }
        let aliases: IdAliases = self.get_setting(ALIASES)?.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
        Ok(aliases.translate(source, id).unwrap_or(id).to_string())
    }

    pub(crate) fn forget_aliases(&mut self, source: &str) -> Result<()> {
        let Some(mut aliases) = self.get_setting(ALIASES)?.and_then(|json| serde_json::from_str::<IdAliases>(&json).ok()) else { return Ok(()) };
        aliases.remove_source(source);
        self.set_setting(ALIASES, &serde_json::to_string(&aliases)?)
    }
}

/// O que identificava, na geração antiga, cada item que o usuário ainda referencia e que sumiu da nova.
/// Só entra quem era único ali.
pub(crate) struct Rebind {
    generation: i64,
    wanted: Vec<(String, Identity)>,
    /// Havia outro igual no catálogo antigo: nem como favorito é religado.
    ambiguous: HashSet<String>,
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
    for table in USER_TABLES.iter().chain(&["favorites"]) {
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

fn present_ids(catalog: &Catalog) -> HashSet<&str> {
    catalog
        .channels
        .iter()
        .map(|c| c.id.as_str())
        .chain(catalog.vod.iter().map(|v| v.id.as_str()))
        .chain(catalog.series.iter().map(|s| s.id.as_str()))
        .chain(catalog.episodes.iter().map(|e| e.id.as_str()))
        .collect()
}

/// `(tvg-id, nome, grupo)` de cada item de um tipo numa geração; `?3` nulo = todos.
fn identity_query(kind: CategoryKind) -> String {
    let (table, kind_name, tvg, name, group) = match kind {
        CategoryKind::Live => ("channels", "live", "i.tvg_id", "i.name", Some("NULLIF(i.grp, '')")),
        CategoryKind::Vod => ("vod", "vod", "NULL", "i.title", None),
        CategoryKind::Series => ("series", "series", "NULL", "i.title", None),
    };
    let category = format!(
        "COALESCE((SELECT c.name FROM categories c WHERE c.source_id = i.source_id AND c.kind = '{kind_name}' AND c.id = i.category_id), i.category_id)"
    );
    let group = group.map_or(category.clone(), |own| format!("COALESCE({own}, {category})"));
    format!("SELECT {tvg}, {name}, {group}, i.id FROM {table} i WHERE i.source_id = ?1 AND i.generation = ?2")
}

type IdentityRow = (Option<String>, String, Option<String>, String);

fn identity_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<IdentityRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}

/// Tira de `wanted` quem tinha um igual na geração antiga e devolve esses ids.
fn drop_ambiguous(tx: &Transaction<'_>, source: &str, generation: i64, wanted: &mut Vec<(String, Identity)>) -> Result<HashSet<String>> {
    let mut count: HashMap<&FavoriteKey, usize> = HashMap::new();
    let mut episodes: HashMap<(String, i64, i64), usize> = HashMap::new();
    let (mut names, mut externals) = (HashSet::new(), HashSet::new());
    let mut kinds = HashSet::new();
    for (_, identity) in wanted.iter() {
        match identity {
            Identity::Item(key) => {
                kinds.insert(key.kind);
                match &key.identity {
                    FavoriteIdentity::Provider(id) => externals.insert(id.as_str()),
                    FavoriteIdentity::NameGroup { name, .. } => names.insert(name.as_str()),
                };
                count.insert(key, 0);
            }
            Identity::Episode(series, season, number) => {
                episodes.insert((series.clone(), *season, *number), 0);
            }
        }
    }
    let mut folded = String::new();
    for kind in kinds {
        let mut st = tx.prepare(&identity_query(kind))?;
        for row in st.query_map(params![source, generation], identity_row)? {
            let (tvg, name, group, _) = row?;
            match tvg.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                Some(tvg) => if !externals.contains(tvg) { continue },
                None => {
                    iptv_core::epg::fold_into(&name, &mut folded);
                    if !names.contains(folded.as_str()) { continue; }
                }
            }
            if let Some(found) = favorite_key(source, kind, tvg.as_deref(), &name, group.as_deref()).and_then(|key| count.get_mut(&key)) {
                *found += 1;
            }
        }
    }
    if !episodes.is_empty() {
        let mut st = tx.prepare("SELECT series_id, season, number FROM episodes WHERE source_id = ?1 AND generation = ?2")?;
        let mut rows = st.query(params![source, generation])?;
        while let Some(row) = rows.next()? {
            let series: String = row.get(0)?;
            if let Some(found) = episodes.get_mut(&(series, row.get(1)?, row.get(2)?)) {
                *found += 1;
            }
        }
    }
    let ambiguous: HashSet<String> = wanted
        .iter()
        .filter(|(_, identity)| match identity {
            Identity::Item(key) => count.get(key).is_some_and(|n| *n > 1),
            Identity::Episode(series, season, number) => episodes.get(&(series.clone(), *season, *number)).is_some_and(|n| *n > 1),
        })
        .map(|(id, _)| id.clone())
        .collect();
    wanted.retain(|(id, _)| !ambiguous.contains(id));
    Ok(ambiguous)
}

impl Rebind {
    /// Chamada antes de qualquer mudança: nomes de categoria e itens ainda são os antigos.
    pub(crate) fn collect(tx: &Transaction<'_>, source: &str, generation: i64, catalog: &Catalog) -> Result<Self> {
        let mut ids = referenced_ids(tx, source)?;
        let mut wanted = Vec::new();
        if !ids.is_empty() {
            let present = present_ids(catalog);
            ids.retain(|id| !present.contains(id.as_str()));
        }
        if ids.is_empty() {
            return Ok(Self { generation, wanted, ambiguous: HashSet::new() });
        }
        let mut items = Vec::new();
        for kind in [CategoryKind::Live, CategoryKind::Vod, CategoryKind::Series] {
            items.push((kind, tx.prepare(&format!("{} AND i.id = ?3", identity_query(kind)))?));
        }
        let mut episode = tx.prepare(
            "SELECT series_id, season, number FROM episodes WHERE source_id = ?1 AND generation = ?2 AND id = ?3",
        )?;
        for id in ids {
            let at = params![source, generation, id];
            let mut found = episode
                .query_row(at, |r| Ok(Identity::Episode(r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?;
            if found.is_none() {
                for (kind, statement) in &mut items {
                    if let Some((tvg, name, group, _)) = statement.query_row(at, identity_row).optional()? {
                        found = favorite_key(source, *kind, tvg.as_deref(), &name, group.as_deref()).map(Identity::Item);
                        break;
                    }
                }
            }
            if let Some(identity) = found {
                wanted.push((id, identity));
            }
        }
        let ambiguous = drop_ambiguous(tx, source, generation, &mut wanted)?;
        Ok(Self { generation, wanted, ambiguous })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Se o favorito `old` pode passar a `new`: o antigo era único e o destino não existia antes.
    pub(crate) fn allows(&self, tx: &Transaction<'_>, source: &str, old: &str, new: &str) -> Result<bool> {
        Ok(!self.ambiguous.contains(old) && !existed(tx, source, self.generation, new)?)
    }

    /// Troca antigo → novo dos itens que têm um único candidato no catálogo novo, que não existia antes.
    pub(crate) fn resolve(
        self,
        tx: &Transaction<'_>,
        source: &str,
        catalog: &Catalog,
        candidates: &HashMap<FavoriteKey, Option<String>>,
    ) -> Result<HashMap<String, String>> {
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
        let mut map = HashMap::new();
        for (old, identity) in self.wanted {
            let new = match identity {
                Identity::Item(key) => candidates.get(&key).cloned().flatten(),
                Identity::Episode(series, season, number) => {
                    episodes.get(&(series.as_str(), season, number)).copied().flatten().map(str::to_string)
                }
            };
            if let Some(new) = new {
                if !existed(tx, source, self.generation, &new)? {
                    map.insert(old, new);
                }
            }
        }
        Ok(map)
    }
}

/// Se o id já era de algum item na geração antiga.
fn existed(tx: &Transaction<'_>, source: &str, generation: i64, id: &str) -> Result<bool> {
    let mut st = tx.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM channels WHERE source_id = ?1 AND generation = ?2 AND id = ?3)
             OR EXISTS(SELECT 1 FROM vod WHERE source_id = ?1 AND generation = ?2 AND id = ?3)
             OR EXISTS(SELECT 1 FROM series WHERE source_id = ?1 AND generation = ?2 AND id = ?3)
             OR EXISTS(SELECT 1 FROM episodes WHERE source_id = ?1 AND generation = ?2 AND id = ?3)",
    )?;
    Ok(st.query_row(params![source, generation, id], |r| r.get(0))?)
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
    let mut aliases: IdAliases = setting(tx, ALIASES)?.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let favorites: HashSet<String> = {
        let mut st = tx.prepare("SELECT item_key FROM favorites WHERE source_id = ?1")?;
        let rows = st.query_map([source], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    aliases.record(source, map, |id| favorites.contains(id));
    put_setting(tx, ALIASES, &serde_json::to_string(&aliases)?)?;
    pending.retain(|old, new| old != new);
    put_setting(tx, REBOUND_IDS, &serde_json::to_string(&pending)?)
}
