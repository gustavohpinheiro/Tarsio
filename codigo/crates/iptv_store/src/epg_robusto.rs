// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Persistência SQLite e consultas da v2 de EPG robusto: múltiplas fontes com prioridade,
//! ajuste de fuso por fonte, vínculos manuais, cache persistido de vínculos, guia por tema e
//! lista de desejos agrupada com histórico de alertas vistos.

use std::collections::{BTreeSet, HashMap, HashSet};

use iptv_core::epg::{
    self, clamp_epg_offset_minutes, epg_err, fold, search_epg_channels, EpgChannel,
    EpgChannelCandidate, EpgIndex, EpgSourceConfig, EpgSourceOrigin, ManualEpgBinding, MatchRule,
};
use iptv_core::epg_topics::{
    classify_programme, normalize_wishlist_keyword, title_matches_keyword, SportModality, Topic,
    WishlistChannelOption, WishlistMatch, WISHLIST_LEAD_SECS,
};
use iptv_core::m3u::stable_id;
use iptv_core::model::{CategoryKind, Channel, Programme};
use iptv_core::xmltv::XmltvChannel;
use rusqlite::{params, OptionalExtension, Row};

use crate::error::{Result, StoreError};
use crate::{now_unix, Store};

const BATCH: usize = 5_000;
const PROG_COLS: &str = "channel_id, start, stop, title, desc, category";
const SETTING_LEGACY_EPG_SOURCE_ID: &str = "epg_legacy_source_id";
const WISHLIST_SEEN_TTL_SECS: i64 = 48 * 3600;

fn origin_str(o: EpgSourceOrigin) -> &'static str {
    match o {
        EpgSourceOrigin::Manual => "manual",
        EpgSourceOrigin::AutoPlaylist => "auto_playlist",
    }
}

fn parse_origin(s: &str) -> EpgSourceOrigin {
    match s {
        "auto_playlist" => EpgSourceOrigin::AutoPlaylist,
        _ => EpgSourceOrigin::Manual,
    }
}

fn parse_rule(s: &str) -> MatchRule {
    match s {
        "manual" => MatchRule::Manual,
        "tvg_id_exact" => MatchRule::TvgIdExact,
        "tvg_id_normalized" => MatchRule::TvgIdNormalized,
        "xtream_stream_id" => MatchRule::XtreamStreamId,
        "name_exact" => MatchRule::NameExact,
        "name_stripped" => MatchRule::NameStripped,
        _ => MatchRule::Fuzzy,
    }
}

fn prog_from_row(r: &Row<'_>) -> rusqlite::Result<Programme> {
    Ok(Programme {
        channel_id: r.get(0)?,
        start: r.get(1)?,
        stop: r.get(2)?,
        title: r.get(3)?,
        desc: r.get(4)?,
        category: r.get(5)?,
    })
}

fn source_from_row(r: &Row<'_>) -> rusqlite::Result<EpgSourceConfig> {
    let origin_s: String = r.get(3)?;
    Ok(EpgSourceConfig {
        id: r.get(0)?,
        name: r.get(1)?,
        url: r.get(2)?,
        origin: parse_origin(&origin_s),
        enabled: r.get::<_, i64>(4)? != 0,
        offset_minutes: r.get(5)?,
        last_loaded_at: r.get(6)?,
        channel_count: r.get::<_, i64>(7)?.max(0) as u64,
        programme_count: r.get::<_, i64>(8)?.max(0) as u64,
        last_error: r.get(9)?,
                panel: None,
    })
}

#[derive(Debug, Clone)]
pub struct TopicProgrammeRow {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
    pub channel_logo: Option<String>,
    pub title: String,
    pub desc: Option<String>,
    pub category: Option<String>,
    pub start: i64,
    pub stop: i64,
    pub progress: f32,
    pub sport_modality: Option<SportModality>,
}

#[derive(Debug, Clone)]
pub struct TopicGuidePage {
    pub total: usize,
    pub items: Vec<TopicProgrammeRow>,
    pub sport_modalities: Vec<SportModality>,
}

#[derive(Debug, Clone)]
pub struct ChannelBinding {
    pub channel_id: String,
    pub epg_source_id: String,
    pub epg_channel_id: String,
    pub rule: MatchRule,
    pub offset_minutes: i32,
    pub timeshift_secs: i64,
}

impl Store {
    // -------------------------------------------------------------- Fontes EPG

    pub fn epg_sources(&self) -> Result<Vec<EpgSourceConfig>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, url, origin, enabled, offset_minutes,
                    last_loaded_at, channel_count, programme_count, last_error
             FROM epg_sources
             ORDER BY priority ASC, name ASC",
        )?;
        let rows = st.query_map([], source_from_row)?;
        let mut sources: Vec<EpgSourceConfig> = rows.collect::<rusqlite::Result<_>>()?;
        for source in &mut sources { source.panel = self.get_setting(&format!("epg_panel:{}", source.id)).ok().flatten().filter(|p| !p.is_empty()); }
        Ok(sources)
    }

    pub fn epg_source(&self, id: &str) -> Result<Option<EpgSourceConfig>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, url, origin, enabled, offset_minutes,
                        last_loaded_at, channel_count, programme_count, last_error
                 FROM epg_sources WHERE id = ?1",
                [id],
                source_from_row,
            )
            .optional()?)
    }

    pub fn has_any_epg_source_programmes(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM epg_source_programmes LIMIT 1)",
            [],
            |r| r.get(0),
        )?)
    }

    fn next_epg_priority(&self) -> Result<i64> {
        let max_p: Option<i64> = self
            .conn
            .query_row("SELECT MAX(priority) FROM epg_sources", [], |r| r.get(0))?;
        Ok(max_p.map_or(0, |p| p + 1))
    }

    /// Move credenciais em texto claro (fontes de guia e a lista pg_urls:*) para o cofre.
    /// protect devolve a referência pg-secret:// de uma URL sensível. Devolve quantas linhas mudaram.
    pub fn migrate_plain_epg_urls(&mut self, protect: &dyn Fn(&str) -> Option<String>) -> Result<usize> {
        let is_plain_sensitive = |url: &str| !url.starts_with("epg-secret://") && iptv_core::m3u::is_sensitive_url(url);
        let mut changed = 0;
        for source in self.epg_sources()? {
            if is_plain_sensitive(&source.url) {
                if let Some(safe) = protect(&source.url) {
                    self.conn.execute("UPDATE epg_sources SET url = ?2 WHERE id = ?1", params![source.id, safe])?;
                    changed += 1;
                }
            }
        }
        let rows: Vec<(String, String)> = {
            let mut st = self.conn.prepare("SELECT key, value FROM settings WHERE key LIKE 'epg_urls:%'")?;
            let found = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            found
        };
        for (key, value) in rows {
            let Ok(list) = serde_json::from_str::<Vec<String>>(&value) else { continue };
            if !list.iter().any(|u| is_plain_sensitive(u)) { continue; }
            let safe: Vec<String> = list.iter().filter_map(|u| if is_plain_sensitive(u) { protect(u) } else { Some(u.clone()) }).collect();
            self.set_setting(&key, &serde_json::to_string(&safe).unwrap_or_else(|_| "[]".into()))?;
            changed += 1;
        }
        Ok(changed)
    }

    pub fn register_auto_epg_sources(&mut self, urls: &[String]) -> Result<Vec<EpgSourceConfig>> {
        for raw in urls {
            let url = raw.trim();
            if url.is_empty() {
                continue;
            }
            let exists: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM epg_sources WHERE url = ?1)",
                [url],
                |r| r.get(0),
            )?;
            if exists {
                continue;
            }
            let id = format!("epg:{}", stable_id(url));
            if self.get_setting(&format!("epg_dismissed:{id}"))?.as_deref() == Some("1") {
                continue;
            }
            let prio = self.next_epg_priority()?;
            let host = url
                .split("://")
                .nth(1)
                .and_then(|s| s.split('/').next())
                // sem o usuário e a senha que o endereço possa trazer
                .and_then(|s| s.rsplit('@').next())
                .unwrap_or("EPG");
            self.conn.execute(
                "INSERT INTO epg_sources
                 (id, name, url, origin, priority, enabled, offset_minutes)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 0)",
                params![
                    id,
                    format!("Auto ({host})"),
                    url,
                    origin_str(EpgSourceOrigin::AutoPlaylist),
                    prio
                ],
            )?;
        }
        self.epg_sources()
    }

    /// panel_url é a URL legível do mesmo painel (nunca gravada): dela sai só o identificador do painel.
    pub fn register_provider_epg_source(&mut self, secret_url: &str, panel_url: Option<&str>) -> Result<()> {
        let exists = self.epg_sources()?.iter().any(|s| s.url == secret_url);
        self.register_auto_epg_sources(&[secret_url.to_string()])?;
        if !exists {
            self.conn.execute("UPDATE epg_sources SET name = 'Automático do provedor' WHERE url = ?1", [secret_url])?;
        }
        if let (Some(panel), Some(source)) = (panel_url.and_then(iptv_core::m3u::panel_key), self.epg_sources()?.into_iter().find(|s| s.url == secret_url)) {
            self.set_setting(&format!("epg_panel:{}", source.id), &panel)?;
        }
        Ok(())
    }

    /// Fonte automática removida pela pessoa: não deve ser registrada nem sondada de novo.
    pub fn epg_source_dismissed(&self, url: &str) -> Result<bool> {
        let id = format!("epg:{}", stable_id(url));
        Ok(self.get_setting(&format!("epg_dismissed:{id}"))?.as_deref() == Some("1"))
    }

    pub fn add_manual_epg_source(&mut self, name: &str, url: &str) -> Result<EpgSourceConfig> {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("epg-secret://")) {
            return Err(StoreError::Invalid(epg_err::INVALID_URL.into()));
        }
        let id = format!("epg:{}", stable_id(url));
        self.set_setting(&format!("epg_dismissed:{id}"), "0")?;
        let display = if name.trim().is_empty() {
            url.split("://")
                .nth(1)
                .and_then(|s| s.split('/').next())
                // sem o usuário e a senha que o endereço possa trazer
                .and_then(|s| s.rsplit('@').next())
                .unwrap_or("EPG")
                .to_string()
        } else {
            name.trim().to_string()
        };
        let existing = self.epg_source(&id)?;
        if existing.is_some() {
            self.conn.execute(
                "UPDATE epg_sources
                 SET name = ?2, origin = 'manual', enabled = 1, last_error = NULL
                 WHERE id = ?1",
                params![id, display],
            )?;
        } else {
            let prio = self.next_epg_priority()?;
            self.conn.execute(
                "INSERT INTO epg_sources
                 (id, name, url, origin, priority, enabled, offset_minutes)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 0)",
                params![
                    id,
                    display,
                    url,
                    origin_str(EpgSourceOrigin::Manual),
                    prio
                ],
            )?;
        }
        self.epg_source(&id)?
            .ok_or_else(|| StoreError::NotFound(epg_err::UNKNOWN_SOURCE.into()))
    }

    /// Migra a URL legada (`epg_url`) para uma fonte estruturada de EPG (usada pelo Android).
    pub fn migrate_legacy_epg_url(&mut self, url: Option<&str>) -> Result<Option<EpgSourceConfig>> {
        let prev_id = self.get_setting(SETTING_LEGACY_EPG_SOURCE_ID)?;
        let clean = url.map(str::trim).filter(|u| !u.is_empty());
        let Some(url) = clean else {
            if let Some(old_id) = prev_id.filter(|s| !s.is_empty()) {
                self.remove_epg_source(&old_id)?;
                self.set_setting(SETTING_LEGACY_EPG_SOURCE_ID, "")?;
                self.rebuild_all_epg_bindings(now_unix())?;
            }
            return Ok(None);
        };
        if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("epg-secret://")) {
            return Err(StoreError::Invalid(epg_err::INVALID_URL.into()));
        }
        let target_id = format!("epg:{}", stable_id(url));
        if let Some(old_id) = prev_id.filter(|s| !s.is_empty() && s != &target_id) {
            self.remove_epg_source(&old_id)?;
        }
        let src = if let Some(existing) = self.epg_source(&target_id)? {
            if !existing.enabled {
                self.set_epg_source_enabled(&target_id, true)?;
                self.epg_source(&target_id)?.unwrap_or(existing)
            } else {
                existing
            }
        } else {
            self.add_manual_epg_source("EPG", url)?
        };
        self.set_setting(SETTING_LEGACY_EPG_SOURCE_ID, &src.id)?;
        Ok(Some(src))
    }

    pub fn set_epg_source_enabled(&mut self, id: &str, enabled: bool) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE epg_sources SET enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(epg_err::UNKNOWN_SOURCE.into()));
        }
        self.rebuild_all_epg_bindings(now_unix())?;
        Ok(())
    }

    pub fn move_epg_source(&mut self, id: &str, delta: i32) -> Result<()> {
        let mut list = self.epg_sources()?;
        let Some(idx) = list.iter().position(|s| s.id == id) else {
            return Err(StoreError::NotFound(epg_err::UNKNOWN_SOURCE.into()));
        };
        let target = if delta < 0 {
            idx.saturating_sub((-delta) as usize)
        } else {
            (idx + delta as usize).min(list.len().saturating_sub(1))
        };
        if target != idx {
            let item = list.remove(idx);
            list.insert(target, item);
            let tx = self.conn.transaction()?;
            for (i, s) in list.iter().enumerate() {
                tx.execute(
                    "UPDATE epg_sources SET priority = ?2 WHERE id = ?1",
                    params![s.id, i as i64],
                )?;
            }
            tx.commit()?;
            self.rebuild_all_epg_bindings(now_unix())?;
        }
        Ok(())
    }

    pub fn set_epg_source_offset(&mut self, id: &str, offset_minutes: i32) -> Result<i32> {
        let clamped = clamp_epg_offset_minutes(offset_minutes);
        let n = self.conn.execute(
            "UPDATE epg_sources SET offset_minutes = ?2 WHERE id = ?1",
            params![id, clamped],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(epg_err::UNKNOWN_SOURCE.into()));
        }
        Ok(clamped)
    }

    pub fn remove_epg_source(&mut self, id: &str) -> Result<()> {
        if let Some(source) = self.epg_source(id)?.filter(|s| s.origin == EpgSourceOrigin::AutoPlaylist) {
            self.set_setting(&format!("epg_dismissed:{id}"), "1")?;
            // Fonte migrada para o cofre guarda o id da URL em claro, mas a consulta de dispensa usa o id da URL
            // atual (`epg-secret://`): registra os dois, senão o guia removido voltaria.
            let by_url = format!("epg:{}", stable_id(&source.url));
            if by_url != id { self.set_setting(&format!("epg_dismissed:{by_url}"), "1")?; }
        }
        self.conn
            .execute("DELETE FROM epg_sources WHERE id = ?1", [id])?;
        self.rebuild_all_epg_bindings(now_unix())?;
        Ok(())
    }

    pub fn clear_epg_source_cache(&mut self, id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM epg_source_channels WHERE epg_source_id = ?1",
            [id],
        )?;
        tx.execute(
            "DELETE FROM epg_source_programmes WHERE epg_source_id = ?1",
            [id],
        )?;
        tx.execute(
            "UPDATE epg_sources
             SET last_loaded_at = NULL, channel_count = 0, programme_count = 0, last_error = NULL
             WHERE id = ?1",
            [id],
        )?;
        tx.commit()?;
        self.set_setting(&format!("epg_http:{id}"), "")?;
        self.set_setting(&format!("epg_checked:{id}"), "0")?;
        self.set_setting(&format!("epg_backoff:{id}"), "0")?;
        self.rebuild_all_epg_bindings(now_unix())?;
        Ok(())
    }

    pub fn record_epg_source_error(&mut self, id: &str, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE epg_sources SET last_error = ?2 WHERE id = ?1",
            params![id, error],
        )?;
        Ok(())
    }

    /// Calcula quais `epg_channel_id` desta fonte realmente precisam guardar grade em SQLite:
    /// fontes de menor prioridade NÃO guardam grade para canais já cobertos por fonte maior.
    fn needed_epg_channel_ids_for_source(
        &self,
        epg_source_id: &str,
        channels: &[XmltvChannel],
        with_progs: &HashSet<&str>,
        now: i64,
    ) -> Result<Option<HashSet<String>>> {
        let all_sources = self.epg_sources()?;
        let Some(pos) = all_sources.iter().position(|s| s.id == epg_source_id) else {
            return Ok(None);
        };
        let higher_loaded: Vec<&EpgSourceConfig> = all_sources[..pos]
            .iter()
            .filter(|s| s.enabled && s.programme_count > 0)
            .collect();
        if higher_loaded.is_empty() {
            return Ok(None);
        }

        let cat_sources = self.sources()?;
        if cat_sources.is_empty() {
            return Ok(None);
        }

        let mut needed: HashSet<String> = HashSet::new();
        let epg_list: Vec<EpgChannel> = channels
            .iter()
            .map(|c| EpgChannel {
                id: c.id.clone(),
                display_names: c.display_names.clone(),
                future_programs: usize::from(with_progs.contains(c.id.as_str())),
            })
            .collect();
        let mut index = EpgIndex::new(&epg_list);
        index.set_panel(all_sources[pos].panel.clone());

        let mut higher_indices: Vec<(String, EpgIndex, HashSet<String>)> = Vec::new();
        for hs in &higher_loaded {
            let list = self.epg_source_channels(&hs.id, now)?;
            let ids_with_progs: HashSet<String> = list
                .iter()
                .filter(|e| e.future_programs > 0)
                .map(|e| e.id.clone())
                .collect();
            let mut higher = EpgIndex::new(&list);
            higher.set_panel(hs.panel.clone());
            higher_indices.push((hs.id.clone(), higher, ids_with_progs));
        }

        let mut has_any_live = false;
        for src in cat_sources {
            let live = self.all_live_channels(&src.id)?;
            if live.is_empty() {
                continue;
            }
            has_any_live = true;
            let overrides = self.channel_epg_overrides(&src.id)?;
            for ov in overrides.values() {
                if ov.source_id.as_deref() == Some(epg_source_id) || ov.source_id.is_none() {
                    needed.insert(ov.epg_id.clone());
                }
            }
            let empty_ov = HashMap::new();
            for ch in &live {
                if let Some(ov) = overrides.get(&ch.id) {
                    if let Some(target_src) = ov.source_id.as_deref() {
                        if target_src == epg_source_id {
                            needed.insert(ov.epg_id.clone());
                        }
                        continue;
                    }
                }
                let covered_by_higher = higher_indices.iter().any(|(_, hidx, with_p)| {
                    hidx.match_one(ch, &empty_ov)
                        .is_some_and(|m| with_p.contains(&m.epg_id))
                });
                if covered_by_higher {
                    continue;
                }
                if let Some(m) = index.match_one(ch, &empty_ov) {
                    needed.insert(m.epg_id);
                }
            }
        }

        if !has_any_live {
            return Ok(None);
        }
        Ok(Some(needed))
    }

    /// Substitui os canais/programas cacheados de uma fonte de EPG em lotes,
    /// descartando grades já cobertas por fontes de maior prioridade e atualizando o cache de vínculos.
    pub fn replace_epg_source_data(
        &mut self,
        epg_source_id: &str,
        channels: Vec<XmltvChannel>,
        programmes: Vec<Programme>,
        loaded_at: i64,
    ) -> Result<(usize, usize)> {
        if self.epg_source(epg_source_id)?.is_none() {
            return Err(StoreError::NotFound(epg_err::UNKNOWN_SOURCE.into()));
        }
        let with_progs: HashSet<&str> = programmes
            .iter()
            .map(|p| p.channel_id.as_str())
            .collect();
        let needed_ids = self.needed_epg_channel_ids_for_source(
            epg_source_id,
            &channels,
            &with_progs,
            loaded_at,
        )?;
        let filtered_progs: Vec<Programme> = match needed_ids {
            Some(ref keep) => programmes
                .into_iter()
                .filter(|p| keep.contains(&p.channel_id))
                .collect(),
            None => programmes,
        };

        let ch_count = channels.len();
        let prog_count = filtered_progs.len();
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM epg_source_channels WHERE epg_source_id = ?1",
            [epg_source_id],
        )?;
        tx.execute(
            "DELETE FROM epg_source_programmes WHERE epg_source_id = ?1",
            [epg_source_id],
        )?;
        {
            let mut st = tx.prepare(
                "INSERT OR REPLACE INTO epg_source_channels (epg_source_id, id, display_names, icon)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for c in &channels {
                st.execute(params![
                    epg_source_id,
                    c.id,
                    serde_json::to_string(&c.display_names)?,
                    c.icon
                ])?;
            }
        }
        for chunk in filtered_progs.chunks(BATCH) {
            let mut st = tx.prepare_cached(
                "INSERT OR REPLACE INTO epg_source_programmes
                 (epg_source_id, channel_id, start, stop, title, desc, category)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for p in chunk {
                st.execute(params![
                    epg_source_id,
                    p.channel_id,
                    p.start,
                    p.stop,
                    p.title,
                    p.desc,
                    p.category
                ])?;
            }
        }
        tx.execute(
            "UPDATE epg_sources
             SET last_loaded_at = ?2, channel_count = ?3, programme_count = ?4, last_error = NULL
             WHERE id = ?1",
            params![epg_source_id, loaded_at, ch_count as i64, prog_count as i64],
        )?;
        // o guia mudou: até a comparação abaixo terminar (ou se ela não terminar), nenhum canal conta como comparado
        tx.execute("DELETE FROM epg_channel_scans", [])?;
        tx.commit()?;
        self.rebuild_all_epg_bindings(loaded_at)?;
        Ok((ch_count, prog_count))
    }

    pub fn epg_source_channels(&self, epg_source_id: &str, now: i64) -> Result<Vec<EpgChannel>> {
        let mut st = self.conn.prepare(
            "SELECT c.id, c.display_names,
                    (SELECT COUNT(*) FROM epg_source_programmes p
                     WHERE p.epg_source_id = c.epg_source_id AND p.channel_id = c.id AND p.stop > ?2)
             FROM epg_source_channels c
             WHERE c.epg_source_id = ?1
             ORDER BY c.id",
        )?;
        let rows = st.query_map(params![epg_source_id, now], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, names, fut) = row?;
            out.push(EpgChannel {
                id,
                display_names: serde_json::from_str(&names)?,
                future_programs: fut.max(0) as usize,
            });
        }
        Ok(out)
    }

    // --------------------------------------------------- Vínculos manuais e cache de casamento

    pub fn set_channel_epg_override(
        &mut self,
        source_id: &str,
        channel_id: &str,
        epg_source_id: Option<&str>,
        epg_channel_id: &str,
    ) -> Result<()> {
        let epg_channel_id = epg_channel_id.trim();
        if epg_channel_id.is_empty() {
            return Err(StoreError::Invalid(epg_err::EMPTY_CHANNEL_ID.into()));
        }
        self.conn.execute(
            "INSERT INTO epg_channel_overrides (source_id, channel_id, epg_source_id, epg_channel_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(source_id, channel_id) DO UPDATE SET
               epg_source_id = excluded.epg_source_id,
               epg_channel_id = excluded.epg_channel_id",
            params![source_id, channel_id, epg_source_id, epg_channel_id],
        )?;
        self.rebind_single_channel(source_id, channel_id, now_unix())?;
        Ok(())
    }

    pub fn clear_channel_epg_override(
        &mut self,
        source_id: &str,
        channel_id: &str,
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM epg_channel_overrides WHERE source_id = ?1 AND channel_id = ?2",
            params![source_id, channel_id],
        )?;
        self.rebind_single_channel(source_id, channel_id, now_unix())?;
        Ok(())
    }

    pub fn channel_epg_overrides(
        &self,
        source_id: &str,
    ) -> Result<HashMap<String, ManualEpgBinding>> {
        let mut st = self.conn.prepare(
            "SELECT channel_id, epg_source_id, epg_channel_id
             FROM epg_channel_overrides WHERE source_id = ?1",
        )?;
        let rows = st.query_map([source_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ManualEpgBinding {
                    source_id: r.get(1)?,
                    epg_id: r.get(2)?,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            out.insert(k, v);
        }
        Ok(out)
    }

    fn all_live_channels(&self, source_id: &str) -> Result<Vec<Channel>> {
        let total = self.channel_count(source_id, None)?;
        if total == 0 {
            return Ok(Vec::new());
        }
        self.channels_page(source_id, None, 0, total)
    }

    fn compute_epg_bindings(
        &self,
        source_id: &str,
        now: i64,
    ) -> Result<HashMap<String, ChannelBinding>> {
        let channels = self.all_live_channels(source_id)?;
        self.compute_epg_bindings_for(source_id, now, &channels)
    }

    fn compute_epg_bindings_for(&self, source_id: &str, now: i64, channels: &[Channel]) -> Result<HashMap<String, ChannelBinding>> {
        if channels.is_empty() {
            return Ok(HashMap::new());
        }
        let overrides = self.channel_epg_overrides(source_id)?;
        let sources: Vec<EpgSourceConfig> = self
            .epg_sources()?
            .into_iter()
            .filter(|s| s.enabled)
            .collect();
        if sources.is_empty() {
            return Ok(HashMap::new());
        }

        let mut loaded_channels: HashMap<String, Vec<EpgChannel>> = HashMap::new();
        for s in &sources {
            loaded_channels.insert(s.id.clone(), self.epg_source_channels(&s.id, now)?);
        }

        let mut out: HashMap<String, ChannelBinding> = HashMap::new();
        // 1) Manuais
        for ch in channels {
            let Some(ov) = overrides.get(&ch.id) else {
                continue;
            };
            let chosen = ov
                .source_id
                .as_deref()
                .and_then(|sid| sources.iter().find(|s| s.id == sid))
                .filter(|s| {
                    loaded_channels
                        .get(&s.id)
                        .is_some_and(|list| list.iter().any(|e| e.id == ov.epg_id))
                })
                .or_else(|| {
                    sources.iter().find(|s| {
                        loaded_channels
                            .get(&s.id)
                            .is_some_and(|list| list.iter().any(|e| e.id == ov.epg_id))
                    })
                });
            if let Some(src) = chosen {
                out.insert(
                    ch.id.clone(),
                    ChannelBinding {
                        channel_id: ch.id.clone(),
                        epg_source_id: src.id.clone(),
                        epg_channel_id: ov.epg_id.clone(),
                        rule: MatchRule::Manual,
                        offset_minutes: src.offset_minutes,
                        timeshift_secs: 0,
                    },
                );
            }
        }

        // 2) Automático por prioridade com índice reutilizável
        let mut fallback: HashMap<String, ChannelBinding> = HashMap::new();
        for src in &sources {
            let Some(epg_list) = loaded_channels.get(&src.id) else {
                continue;
            };
            if epg_list.is_empty() {
                continue;
            }
            let unmatched: Vec<&Channel> = channels
                .iter()
                .filter(|c| !out.contains_key(&c.id))
                .collect();
            if unmatched.is_empty() {
                break;
            }
            let by_id: HashMap<&str, usize> = epg_list
                .iter()
                .map(|e| (e.id.as_str(), e.future_programs))
                .collect();
            let mut index = EpgIndex::new(epg_list);
            index.set_panel(src.panel.clone());
            let empty_ov = HashMap::new();
            for ch in unmatched {
                if let Some(m) = index.match_one(ch, &empty_ov) {
                    let has_progs = by_id.get(m.epg_id.as_str()).copied().unwrap_or(0) > 0;
                    let binding = ChannelBinding {
                        channel_id: m.channel_id.clone(),
                        epg_source_id: src.id.clone(),
                        epg_channel_id: m.epg_id,
                        rule: m.rule,
                        offset_minutes: src.offset_minutes,
                        timeshift_secs: m.timeshift_secs,
                    };
                    if has_progs {
                        out.insert(m.channel_id, binding);
                    } else {
                        fallback.entry(m.channel_id).or_insert(binding);
                    }
                }
            }
        }
        for (cid, b) in fallback {
            out.entry(cid).or_insert(b);
        }
        Ok(out)
    }

    /// Atualiza apenas o vínculo de 1 canal no cache persistido (`epg_channel_bindings`).
    fn rebind_single_channel(
        &mut self,
        source_id: &str,
        channel_id: &str,
        now: i64,
    ) -> Result<()> {
        let Some(ch) = self.channel(source_id, channel_id)? else {
            self.conn.execute(
                "DELETE FROM epg_channel_bindings WHERE source_id = ?1 AND channel_id = ?2",
                params![source_id, channel_id],
            )?;
            return Ok(());
        };
        let overrides = self.channel_epg_overrides(source_id)?;
        let sources: Vec<EpgSourceConfig> = self
            .epg_sources()?
            .into_iter()
            .filter(|s| s.enabled)
            .collect();

        let mut chosen: Option<ChannelBinding> = None;
        if let Some(ov) = overrides.get(channel_id) {
            let found = ov
                .source_id
                .as_deref()
                .and_then(|sid| sources.iter().find(|s| s.id == sid))
                .filter(|s| {
                    self.conn
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM epg_source_channels WHERE epg_source_id = ?1 AND id = ?2)",
                            params![s.id, ov.epg_id],
                            |r| r.get::<_, bool>(0),
                        )
                        .unwrap_or(false)
                })
                .or_else(|| {
                    sources.iter().find(|s| {
                        self.conn
                            .query_row(
                                "SELECT EXISTS(SELECT 1 FROM epg_source_channels WHERE epg_source_id = ?1 AND id = ?2)",
                                params![s.id, ov.epg_id],
                                |r| r.get::<_, bool>(0),
                            )
                            .unwrap_or(false)
                    })
                });
            if let Some(src) = found {
                chosen = Some(ChannelBinding {
                    channel_id: channel_id.to_string(),
                    epg_source_id: src.id.clone(),
                    epg_channel_id: ov.epg_id.clone(),
                    rule: MatchRule::Manual,
                    offset_minutes: src.offset_minutes,
                    timeshift_secs: 0,
                });
            }
        }

        if chosen.is_none() {
            let empty_ov = HashMap::new();
            let mut fallback: Option<ChannelBinding> = None;
            for src in &sources {
                let list = self.epg_source_channels(&src.id, now)?;
                if list.is_empty() {
                    continue;
                }
                let mut idx = EpgIndex::new(&list);
                idx.set_panel(src.panel.clone());
                if let Some(m) = idx.match_one(&ch, &empty_ov) {
                    let has_progs = list
                        .iter()
                        .find(|e| e.id == m.epg_id)
                        .is_some_and(|e| e.future_programs > 0);
                    let b = ChannelBinding {
                        channel_id: m.channel_id,
                        epg_source_id: src.id.clone(),
                        epg_channel_id: m.epg_id,
                        rule: m.rule,
                        offset_minutes: src.offset_minutes,
                        timeshift_secs: m.timeshift_secs,
                    };
                    if has_progs {
                        chosen = Some(b);
                        break;
                    } else if fallback.is_none() {
                        fallback = Some(b);
                    }
                }
            }
            if chosen.is_none() {
                chosen = fallback;
            }
        }

        if let Some(b) = chosen {
            self.conn.execute(
                "INSERT INTO epg_channel_bindings
                 (source_id, channel_id, epg_source_id, epg_channel_id, rule, timeshift_secs)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(source_id, channel_id) DO UPDATE SET
                   epg_source_id = excluded.epg_source_id,
                   epg_channel_id = excluded.epg_channel_id,
                   rule = excluded.rule,
                   timeshift_secs = excluded.timeshift_secs",
                params![
                    source_id,
                    b.channel_id,
                    b.epg_source_id,
                    b.epg_channel_id,
                    b.rule.as_str(),
                    b.timeshift_secs
                ],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM epg_channel_bindings WHERE source_id = ?1 AND channel_id = ?2",
                params![source_id, channel_id],
            )?;
        }
        Ok(())
    }

    pub fn rebuild_epg_bindings(
        &mut self,
        source_id: &str,
        now: i64,
    ) -> Result<HashMap<String, ChannelBinding>> {
        let bindings = self.compute_epg_bindings(source_id, now)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM epg_channel_bindings WHERE source_id = ?1",
            [source_id],
        )?;
        tx.execute("DELETE FROM epg_channel_scans WHERE source_id = ?1", [source_id])?;
        tx.execute("INSERT INTO epg_channel_scans (source_id, channel_id) SELECT c.source_id, c.id FROM channels c JOIN sources s ON s.id = c.source_id AND s.generation = c.generation WHERE c.source_id = ?1", [source_id])?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO epg_channel_bindings
                 (source_id, channel_id, epg_source_id, epg_channel_id, rule, timeshift_secs)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for b in bindings.values() {
                st.execute(params![
                    source_id,
                    b.channel_id,
                    b.epg_source_id,
                    b.epg_channel_id,
                    b.rule.as_str(),
                    b.timeshift_secs
                ])?;
            }
        }
        tx.commit()?;
        Ok(bindings)
    }

    /// Reaproveita também os resultados sem vínculo; apenas novos canais são comparados.
    pub fn update_epg_bindings(&mut self, source_id: &str, now: i64) -> Result<()> {
        let scanned: HashSet<String> = {
            let mut stmt = self.conn.prepare("SELECT channel_id FROM epg_channel_scans WHERE source_id = ?1")?;
            let rows = stmt.query_map([source_id], |r| r.get(0))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let channels = self.all_live_channels(source_id)?;
        let fresh: Vec<Channel> = channels.into_iter().filter(|ch| !scanned.contains(&ch.id)).collect();
        let bindings = if fresh.is_empty() { HashMap::new() } else { self.compute_epg_bindings_for(source_id, now, &fresh)? };
        let tx = self.conn.transaction()?;
        for table in ["epg_channel_bindings", "epg_channel_scans"] {
            tx.execute(&format!("DELETE FROM {table} WHERE source_id = ?1 AND NOT EXISTS (SELECT 1 FROM channels c JOIN sources s ON s.id = c.source_id AND s.generation = c.generation WHERE c.source_id = ?1 AND c.id = {table}.channel_id)"), [source_id])?;
        }
        for ch in &fresh { tx.execute("INSERT OR IGNORE INTO epg_channel_scans (source_id, channel_id) VALUES (?1, ?2)", params![source_id, ch.id])?; }
        for b in bindings.values() {
            tx.execute("INSERT OR REPLACE INTO epg_channel_bindings (source_id, channel_id, epg_source_id, epg_channel_id, rule, timeshift_secs) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![source_id, b.channel_id, b.epg_source_id, b.epg_channel_id, b.rule.as_str(), b.timeshift_secs])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn rebuild_all_epg_bindings(&mut self, now: i64) -> Result<()> {
        for src in self.sources()? {
            self.rebuild_epg_bindings(&src.id, now)?;
        }
        Ok(())
    }

    /// Lê todos os vínculos já em cache para a fonte (sem refazer casamento).
    pub fn epg_binding_count(&self, source_id: &str) -> Result<u64> {
        let count: i64 = self.conn.query_row("SELECT COUNT(*) FROM epg_channel_bindings b JOIN epg_sources s ON s.id = b.epg_source_id AND s.enabled = 1 WHERE b.source_id = ?1", [source_id], |row| row.get(0))?;
        Ok(count.max(0) as u64)
    }

    pub fn cached_epg_bindings(&self, source_id: &str) -> Result<HashMap<String, ChannelBinding>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.channel_id, b.epg_source_id, b.epg_channel_id, b.rule, s.offset_minutes, b.timeshift_secs
             FROM epg_channel_bindings b
             JOIN epg_sources s ON s.id = b.epg_source_id AND s.enabled = 1
             WHERE b.source_id = ?1",
        )?;
        let rows = st.query_map([source_id], |r| {
            let rule_s: String = r.get(3)?;
            Ok((
                r.get::<_, String>(0)?,
                ChannelBinding {
                    channel_id: r.get(0)?,
                    epg_source_id: r.get(1)?,
                    epg_channel_id: r.get(2)?,
                    rule: parse_rule(&rule_s),
                    offset_minutes: r.get(4)?,
                    timeshift_secs: r.get(5)?,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            out.insert(k, v);
        }
        Ok(out)
    }

    /// Lê do cache apenas os vínculos dos `channel_ids` pedidos (para `now_next` / `epg_window`).
    pub fn cached_epg_bindings_for(
        &self,
        source_id: &str,
        channel_ids: &[String],
    ) -> Result<HashMap<String, ChannelBinding>> {
        if channel_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut st = self.conn.prepare_cached(
            "SELECT b.epg_source_id, b.epg_channel_id, b.rule, s.offset_minutes, b.timeshift_secs
             FROM epg_channel_bindings b
             JOIN epg_sources s ON s.id = b.epg_source_id AND s.enabled = 1
             WHERE b.source_id = ?1 AND b.channel_id = ?2",
        )?;
        let mut out = HashMap::with_capacity(channel_ids.len());
        for cid in channel_ids {
            if let Some(b) = st
                .query_row(params![source_id, cid], |r| {
                    let rule_s: String = r.get(2)?;
                    Ok(ChannelBinding {
                        channel_id: cid.clone(),
                        epg_source_id: r.get(0)?,
                        epg_channel_id: r.get(1)?,
                        rule: parse_rule(&rule_s),
                        offset_minutes: r.get(3)?,
                        timeshift_secs: r.get(4)?,
                    })
                })
                .optional()?
            {
                out.insert(cid.clone(), b);
            }
        }
        Ok(out)
    }

    /// Devolve vínculos do cache (ou resolve uma vez se ainda não houver cache persistido).
    pub fn resolve_epg_bindings(
        &self,
        source_id: &str,
        now: i64,
    ) -> Result<HashMap<String, ChannelBinding>> {
        let cached = self.cached_epg_bindings(source_id)?;
        if !cached.is_empty() || !self.epg_match_pending(source_id)? {
            return Ok(cached);
        }
        self.compute_epg_bindings(source_id, now)
    }

    /// Se os canais da lista ainda não foram comparados com o guia. Depois de comparados, o
    /// resultado vazio vale como qualquer outro: guia e lista refazem o cache quando mudam.
    pub fn epg_match_pending(&self, source_id: &str) -> Result<bool> {
        let scanned: bool = self.conn.query_row("SELECT EXISTS (SELECT 1 FROM epg_channel_scans WHERE source_id = ?1)", [source_id], |row| row.get(0))?;
        Ok(!scanned && self.has_any_epg_source_programmes()?)
    }

    pub fn epg_candidates(
        &self,
        source_id: &str,
        channel_id: &str,
        query: Option<&str>,
        limit: usize,
        now: i64,
    ) -> Result<Vec<EpgChannelCandidate>> {
        let ch = self
            .channel(source_id, channel_id)?
            .ok_or_else(|| StoreError::NotFound(epg_err::UNKNOWN_CHANNEL.into()))?;
        let sources: Vec<EpgSourceConfig> = self
            .epg_sources()?
            .into_iter()
            .filter(|s| s.enabled)
            .collect();
        let mut per_source: Vec<(String, String, Vec<EpgChannel>)> = Vec::new();
        for s in sources {
            let list = self.epg_source_channels(&s.id, now)?;
            per_source.push((s.id, s.name, list));
        }
        let refs: Vec<(Option<&str>, Option<&str>, &EpgChannel)> = per_source
            .iter()
            .flat_map(|(sid, sname, list)| {
                list.iter()
                    .map(move |e| (Some(sid.as_str()), Some(sname.as_str()), e))
            })
            .collect();
        Ok(search_epg_channels(&ch, query, &refs, limit))
    }

    pub fn source_now_next(
        &self,
        epg_source_id: &str,
        epg_channel_id: &str,
        now_unshifted: i64,
    ) -> Result<(Option<Programme>, Option<Programme>)> {
        let current = self
            .conn
            .query_row(
                &format!(
                    "SELECT {PROG_COLS} FROM epg_source_programmes
                     WHERE epg_source_id = ?1 AND channel_id = ?2 AND start <= ?3 AND stop > ?3
                     ORDER BY start DESC LIMIT 1"
                ),
                params![epg_source_id, epg_channel_id, now_unshifted],
                prog_from_row,
            )
            .optional()?;
        let after = current
            .as_ref()
            .map(|c| c.stop)
            .unwrap_or(now_unshifted + 1);
        let next = self
            .conn
            .query_row(
                &format!(
                    "SELECT {PROG_COLS} FROM epg_source_programmes
                     WHERE epg_source_id = ?1 AND channel_id = ?2 AND start >= ?3 AND start > ?4
                     ORDER BY start LIMIT 1"
                ),
                params![epg_source_id, epg_channel_id, after, now_unshifted],
                prog_from_row,
            )
            .optional()?;
        Ok((current, next))
    }

    pub fn source_epg_window(
        &self,
        epg_source_id: &str,
        epg_channel_id: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<Programme>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {PROG_COLS} FROM epg_source_programmes
             WHERE epg_source_id = ?1 AND channel_id = ?2 AND stop > ?3 AND start < ?4
             ORDER BY start"
        ))?;
        let rows = st.query_map(params![epg_source_id, epg_channel_id, from, to], prog_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // --------------------------------------------------- Guia por tema e desejos

    #[allow(clippy::too_many_arguments)]
    pub fn topic_guide_now(
        &self,
        source_id: &str,
        topic: Topic,
        modality: Option<SportModality>,
        now: i64,
        global_shift_h: f64,
        offset: usize,
        limit: usize,
    ) -> Result<TopicGuidePage> {
        self.topic_guide_now_for_profile(None, source_id, topic, modality, now, global_shift_h, offset, limit)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn topic_guide_now_for_profile(
        &self, profile_id: Option<i64>, source_id: &str, topic: Topic,
        modality: Option<SportModality>, now: i64, global_shift_h: f64,
        offset: usize, limit: usize,
    ) -> Result<TopicGuidePage> {
        let policy = profile_id.map(|id| self.child_policy(id)).transpose()?;
        let channels = self.all_live_channels(source_id)?;
        let bindings = self.resolve_epg_bindings(source_id, now)?;
        let mut modalities_set: BTreeSet<SportModality> = BTreeSet::new();
        let mut items: Vec<TopicProgrammeRow> = Vec::new();

        for ch in channels {
            if policy.as_ref().is_some_and(|p| !p.allows(source_id, CategoryKind::Live, ch.category_id.as_deref(), false)) { continue; }
            if let Some(cat) = ch.category_id.as_deref() {
                if self.is_locked(source_id, CategoryKind::Live, cat).unwrap_or(false) {
                    continue;
                }
            }
            let Some(b) = bindings.get(&ch.id) else {
                continue;
            };
            let shift = ((global_shift_h + ch.tvg_shift.unwrap_or(0.0)) * 3600.0).round() as i64
                + i64::from(b.offset_minutes) * 60
                + b.timeshift_secs;
            let (Some(mut p), _) =
                self.source_now_next(&b.epg_source_id, &b.epg_channel_id, now - shift)?
            else {
                continue;
            };
            let cls = classify_programme(&p.title, p.category.as_deref());
            if cls.has_topic(Topic::Sports) {
                if let Some(m) = cls.sport_modality {
                    modalities_set.insert(m);
                }
            }
            if !cls.has_topic(topic) {
                continue;
            }
            if topic == Topic::Sports {
                if let Some(want) = modality {
                    if cls.sport_modality != Some(want) {
                        continue;
                    }
                }
            }
            p.start += shift;
            p.stop += shift;
            let prog_ratio = epg::progress(&p, now) as f32;
            items.push(TopicProgrammeRow {
                channel_id: ch.id,
                channel_name: ch.name,
                channel_number: ch.number,
                channel_logo: ch.logo,
                title: p.title,
                desc: p.desc,
                category: p.category,
                start: p.start,
                stop: p.stop,
                progress: prog_ratio,
                sport_modality: cls.sport_modality,
            });
        }

        let total = items.len();
        let end = offset.saturating_add(limit).min(total);
        let page = if offset < total {
            items[offset..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(TopicGuidePage {
            total,
            items: page,
            sport_modalities: modalities_set.into_iter().collect(),
        })
    }

    pub fn epg_wishlist(&self, profile_id: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT keyword FROM epg_wishlist WHERE profile_id = ?1 ORDER BY created_at ASC, keyword ASC",
        )?;
        let rows = st.query_map([profile_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_epg_wishlist(&mut self, profile_id: i64, keyword: &str) -> Result<Vec<String>> {
        let trimmed = keyword.trim();
        let norm = normalize_wishlist_keyword(trimmed);
        if norm.is_empty() {
            return Err(StoreError::Invalid(epg_err::EMPTY_KEYWORD.into()));
        }
        self.conn.execute(
            "INSERT INTO epg_wishlist (profile_id, keyword_norm, keyword, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(profile_id, keyword_norm) DO UPDATE SET keyword = excluded.keyword",
            params![profile_id, norm, trimmed, now_unix()],
        )?;
        self.epg_wishlist(profile_id)
    }

    pub fn remove_epg_wishlist(&mut self, profile_id: i64, keyword: &str) -> Result<Vec<String>> {
        let norm = normalize_wishlist_keyword(keyword);
        self.conn.execute(
            "DELETE FROM epg_wishlist WHERE profile_id = ?1 AND (keyword_norm = ?2 OR keyword = ?3)",
            params![profile_id, norm, keyword],
        )?;
        self.epg_wishlist(profile_id)
    }

    pub fn mark_epg_wishlist_seen(
        &mut self,
        profile_id: i64,
        alert_key: &str,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO epg_wishlist_seen (profile_id, alert_key, seen_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(profile_id, alert_key) DO UPDATE SET seen_at = excluded.seen_at",
            params![profile_id, alert_key, now],
        )?;
        self.conn.execute(
            "DELETE FROM epg_wishlist_seen WHERE profile_id = ?1 AND seen_at < ?2",
            params![profile_id, now - WISHLIST_SEEN_TTL_SECS],
        )?;
        Ok(())
    }

    pub fn epg_wishlist_seen_keys(&self, profile_id: i64, now: i64) -> Result<HashSet<String>> {
        let mut st = self.conn.prepare(
            "SELECT alert_key FROM epg_wishlist_seen WHERE profile_id = ?1 AND seen_at >= ?2",
        )?;
        let rows = st.query_map(params![profile_id, now - WISHLIST_SEEN_TTL_SECS], |r| r.get(0))?;
        let mut out = HashSet::new();
        for r in rows {
            out.insert(r?);
        }
        Ok(out)
    }

    pub fn epg_wishlist_matches(
        &self,
        profile_id: i64,
        source_id: &str,
        now: i64,
        global_shift_h: f64,
    ) -> Result<Vec<WishlistMatch>> {
        let kws = self.epg_wishlist(profile_id)?;
        if kws.is_empty() {
            return Ok(Vec::new());
        }
        let seen_alerts = self.epg_wishlist_seen_keys(profile_id, now)?;
        let folded_kws: Vec<(String, String)> = kws
            .into_iter()
            .filter_map(|kw| {
                let kf = normalize_wishlist_keyword(&kw);
                (!kf.is_empty()).then_some((kw, kf))
            })
            .collect();
        if folded_kws.is_empty() {
            return Ok(Vec::new());
        }

        let channels = self.all_live_channels(source_id)?;
        let policy = self.child_policy(profile_id)?;
        let bindings = self.resolve_epg_bindings(source_id, now)?;
        let mut grouped: HashMap<(String, i64), WishlistMatch> = HashMap::new();

        for ch in channels {
            if !policy.allows(source_id, CategoryKind::Live, ch.category_id.as_deref(), false) { continue; }
            if let Some(cat) = ch.category_id.as_deref() {
                if self.is_locked(source_id, CategoryKind::Live, cat).unwrap_or(false) {
                    continue;
                }
            }
            let Some(b) = bindings.get(&ch.id) else {
                continue;
            };
            let shift = ((global_shift_h + ch.tvg_shift.unwrap_or(0.0)) * 3600.0).round() as i64
                + i64::from(b.offset_minutes) * 60
                + b.timeshift_secs;
            let t = now - shift;
            let progs = self.source_epg_window(
                &b.epg_source_id,
                &b.epg_channel_id,
                t,
                t + WISHLIST_LEAD_SECS + 1,
            )?;
            for p in progs {
                let eff_start = p.start + shift;
                let eff_stop = p.stop + shift;
                if eff_stop <= now || eff_start > now + WISHLIST_LEAD_SECS {
                    continue;
                }
                let is_live = eff_start <= now && now < eff_stop;
                let minutes_until = if is_live {
                    0
                } else {
                    ((eff_start - now + 59) / 60).max(1) as i32
                };
                let Some((raw_kw, _)) = folded_kws
                    .iter()
                    .find(|(_, kf)| title_matches_keyword(&p.title, kf))
                else {
                    continue;
                };
                let title_key = fold(&p.title);
                let start_bucket = eff_start / 60;
                let alert_key = format!("{title_key}|{start_bucket}");
                if seen_alerts.contains(&alert_key) {
                    continue;
                }
                let opt = WishlistChannelOption {
                    channel_id: ch.id.clone(),
                    channel_name: ch.name.clone(),
                    channel_number: ch.number,
                };
                match grouped.get_mut(&(title_key, start_bucket)) {
                    Some(entry) => {
                        if !entry.channels.iter().any(|c| c.channel_id == opt.channel_id) {
                            entry.channels.push(opt);
                        }
                        if is_live && !entry.is_live {
                            entry.is_live = true;
                            entry.minutes_until = 0;
                        }
                    }
                    None => {
                        grouped.insert(
                            (fold(&p.title), start_bucket),
                            WishlistMatch {
                                keyword: raw_kw.clone(),
                                channel_id: ch.id.clone(),
                                channel_name: ch.name.clone(),
                                channel_number: ch.number,
                                channels: vec![opt],
                                programme_title: p.title.clone(),
                                start: eff_start,
                                stop: eff_stop,
                                is_live,
                                minutes_until,
                                alert_key,
                            },
                        );
                    }
                }
            }
        }

        let mut matches: Vec<WishlistMatch> = grouped.into_values().collect();
        for m in &mut matches {
            m.channels.sort_by(|a, b| {
                a.channel_number
                    .unwrap_or(u32::MAX)
                    .cmp(&b.channel_number.unwrap_or(u32::MAX))
                    .then_with(|| a.channel_name.cmp(&b.channel_name))
            });
            if let Some(first) = m.channels.first() {
                m.channel_id = first.channel_id.clone();
                m.channel_name = first.channel_name.clone();
                m.channel_number = first.channel_number;
            }
        }
        matches.sort_by(|a, b| {
            b.is_live
                .cmp(&a.is_live)
                .then_with(|| a.minutes_until.cmp(&b.minutes_until))
                .then_with(|| {
                    a.channel_number
                        .unwrap_or(u32::MAX)
                        .cmp(&b.channel_number.unwrap_or(u32::MAX))
                })
                .then_with(|| a.channel_name.cmp(&b.channel_name))
        });
        Ok(matches)
    }
}
