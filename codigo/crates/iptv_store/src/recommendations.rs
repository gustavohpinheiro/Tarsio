//! Recomendações do perfil a partir dos índices e sinais persistidos no SQLite.

use std::collections::{HashMap, HashSet};

use iptv_core::access::ChildPolicy;
use iptv_core::metadata::{MediaMetadata, MetadataKind, METADATA_MAX_ENTRIES};
use iptv_core::model::{CategoryKind, Series, Vod};
use iptv_core::recommendations::{self, Attributes, Candidate, Ranker, Signal};
use iptv_core::source_selection::SourceSelection;
use iptv_ratings::Kind as RatingKind;
use rusqlite::params;

use crate::{PageOpts, Result, Store};

const CANDIDATE_BUDGET: usize = 3000;
const RANK_CAPACITY: usize = 240;

/// Filme ou série retornada pelo armazenamento ao rankeador nativo.
#[derive(Debug, Clone)]
pub enum RecommendedCatalogItem {
    Movie(Vod),
    Series(Series),
}

/// Item recomendado e os dados necessários para apresentá-lo.
#[derive(Debug, Clone)]
pub struct RecommendationMatch {
    pub item: RecommendedCatalogItem,
    pub score: f64,
    pub because: Option<String>,
    pub category: String,
    pub favorite: bool,
    pub progress_secs: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    source: String,
    kind: CategoryKind,
    id: String,
}

impl Key {
    fn rank_id(&self) -> Result<String> {
        Ok(serde_json::to_string(&(self.kind, &self.source, &self.id))?)
    }
}

impl RecommendedCatalogItem {
    fn category(&self) -> Option<&str> {
        match self {
            Self::Movie(v) => v.category_id.as_deref(),
            Self::Series(s) => s.category_id.as_deref(),
        }
    }
    fn title(&self) -> &str {
        match self {
            Self::Movie(v) => &v.title,
            Self::Series(s) => &s.title,
        }
    }
    fn year(&self) -> Option<i32> {
        match self {
            Self::Movie(v) => v.year,
            Self::Series(_) => None,
        }
    }
}

#[derive(Default)]
struct SignalProgress {
    fraction: f64,
    at: i64,
    has_episode: bool,
}

struct Group {
    source: String,
    kind: CategoryKind,
    category: String,
    count: usize,
}

type AccessCache = HashMap<(String, CategoryKind, Option<String>), bool>;

impl Store {
    fn recommendation_item(&self, key: &Key) -> Result<Option<RecommendedCatalogItem>> {
        match key.kind {
            CategoryKind::Vod => Ok(self
                .vod(&key.source, &key.id)?
                .map(RecommendedCatalogItem::Movie)),
            CategoryKind::Series => Ok(self
                .series(&key.source, &key.id)?
                .map(RecommendedCatalogItem::Series)),
            CategoryKind::Live => Ok(None),
        }
    }

    fn recommendation_allowed(
        &self,
        selection: &SourceSelection,
        policy: &ChildPolicy,
        cache: &mut AccessCache,
        key: &Key,
        item: &RecommendedCatalogItem,
    ) -> Result<bool> {
        let cache_key = (
            key.source.clone(),
            key.kind,
            item.category().map(str::to_owned),
        );
        if let Some(allowed) = cache.get(&cache_key) {
            return Ok(*allowed);
        }
        if !selection.enabled(&key.source)
            || !policy.allows(&key.source, key.kind, item.category(), false)
        {
            cache.insert(cache_key, false);
            return Ok(false);
        }
        if self.category_hidden(&key.source, key.kind, item.category())? {
            cache.insert(cache_key, false);
            return Ok(false);
        }
        if let Some(category) = item.category() {
            if self.is_locked(&key.source, key.kind, category)? {
                cache.insert(cache_key, false);
                return Ok(false);
            }
        }
        cache.insert(cache_key, true);
        Ok(true)
    }

    fn recommendation_attributes(
        &self,
        key: &Key,
        item: &RecommendedCatalogItem,
        now: i64,
        include_rating: bool,
    ) -> Result<Attributes> {
        let metadata_kind = if key.kind == CategoryKind::Vod {
            MetadataKind::Vod
        } else {
            MetadataKind::Series
        };
        // Como o `peek` do motor web, metadados vencidos permanecem disponíveis offline.
        let genres = self
            .get_media_metadata(metadata_kind, &key.source, &key.id, Some(now))?
            .map_or_else(Vec::new, |meta| meta.genre_ids);
        let rating = if include_rating {
            let kind = if key.kind == CategoryKind::Vod {
                RatingKind::Movie
            } else {
                RatingKind::Series
            };
            self.imdb_for(kind, item.title(), item.year())?
                .map(|r| r.rating())
        } else {
            None
        };
        Ok(Attributes {
            category: item.category().unwrap_or_default().to_owned(),
            year: item.year(),
            series: key.kind == CategoryKind::Series,
            rating,
            genres,
        })
    }

    fn recommendation_series_progress(&self, profile: i64, key: &Key) -> Result<(f64, i64)> {
        let (total, completed, partial, at): (i64, i64, f64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN p.duration_secs > 0 AND p.position_secs * 100 >= p.duration_secs * 95 THEN 1 ELSE 0 END), 0),
              COALESCE(SUM(CASE WHEN p.duration_secs > 0 AND p.position_secs * 100 < p.duration_secs * 95 THEN MAX(0.0, 1.0 * p.position_secs / p.duration_secs) ELSE 0 END), 0),
              COALESCE(MAX(p.updated_at), 0)
             FROM episodes e LEFT JOIN progress p ON p.profile_id = ?1 AND p.source_id = e.source_id AND p.kind = 'series' AND p.item_key = e.id
             WHERE e.source_id = ?2 AND e.series_id = ?3 AND e.generation = (SELECT generation FROM sources WHERE id = ?2)",
            params![profile, key.source, key.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        Ok((
            if total > 0 {
                ((completed as f64 + partial.max(0.0)) / total as f64).min(1.0)
            } else {
                0.0
            },
            at,
        ))
    }

    /// Seleciona até 3000 candidatos indexados e ranqueia para o perfil ativo.
    /// Fontes desligadas, categorias ocultas/bloqueadas e concessões infantis são aplicadas
    /// tanto aos sinais quanto aos candidatos, antes de fornecer dados ao rankeador.
    pub fn recommendations(
        &self,
        profile: i64,
        now: i64,
        limit: usize,
    ) -> Result<Vec<RecommendationMatch>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let selection = self.source_selection()?;
        let policy = self.child_policy(profile)?;
        let mut access = AccessCache::new();
        let mut raw = self.conn.prepare(
            "SELECT source_id, kind, item_key FROM progress WHERE profile_id = ?1 AND kind IN ('vod','series')
             UNION SELECT source_id, kind, item_key FROM favorites WHERE profile_id = ?1 AND kind IN ('vod','series')
             UNION SELECT source_id, kind, item_key FROM preferences WHERE profile_id = ?1 AND kind IN ('vod','series')"
        )?;
        let keys = raw.query_map([profile], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut aggregate: HashMap<Key, SignalProgress> = HashMap::new();
        for row in keys {
            let (source, kind, id) = row?;
            if !selection.enabled(&source) {
                continue;
            }
            let kind = if kind == "vod" {
                CategoryKind::Vod
            } else {
                CategoryKind::Series
            };
            let progress = self.get_progress(profile, &source, kind, &id)?;
            let mut key = Key { source, kind, id };
            let mut episode = false;
            if kind == CategoryKind::Series && self.series(&key.source, &key.id)?.is_none() {
                if let Some(ep) = self.episode(&key.source, &key.id)? {
                    key.id = ep.series_id;
                    episode = true;
                } else {
                    continue;
                }
            }
            let Some(item) = self.recommendation_item(&key)? else {
                continue;
            };
            if !self.recommendation_allowed(&selection, &policy, &mut access, &key, &item)? {
                continue;
            }
            let entry = aggregate.entry(key).or_default();
            entry.has_episode |= episode;
            if !episode {
                if let Some(p) = progress {
                    let fraction = p
                        .duration_secs
                        .filter(|d| *d > 0)
                        .map_or(0.0, |d| p.position_secs as f64 / d as f64);
                    entry.fraction = entry.fraction.max(fraction);
                    entry.at = entry.at.max(p.updated_at);
                }
            }
        }
        let mut signals = Vec::new();
        for (key, mut progress) in aggregate {
            let Some(item) = self.recommendation_item(&key)? else {
                continue;
            };
            if progress.has_episode {
                let (fraction, at) = self.recommendation_series_progress(profile, &key)?;
                progress.fraction = progress.fraction.max(fraction);
                progress.at = progress.at.max(at);
            }
            signals.push(Signal {
                id: key.rank_id()?,
                title: item.title().to_owned(),
                attributes: self.recommendation_attributes(&key, &item, now, false)?,
                fraction: progress.fraction,
                at: if progress.at > 0 { progress.at } else { now },
                favorite: self.is_favorite(profile, &key.source, key.kind, &key.id)?,
                vote: self.preference(profile, &key.source, key.kind, &key.id)?,
            });
        }
        let mut ranker = Ranker::new(signals, now, RANK_CAPACITY);
        if !ranker.has_signals() {
            return Ok(Vec::new());
        }
        let genres: HashSet<u32> = ranker.positive_genres().into_iter().collect();
        let mut candidates = HashMap::<String, Key>::new();
        // O cache de metadados tem teto de 400 entradas; não varre o catálogo para achar gêneros.
        if !genres.is_empty() {
            let mut stmt = self.conn.prepare("SELECT kind, source_id, item_id, payload_json FROM media_metadata ORDER BY accessed_at DESC, source_id, kind, item_id LIMIT ?1")?;
            let rows = stmt.query_map([METADATA_MAX_ENTRIES as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (kind, source, id, payload) = row?;
                let Ok(meta) = serde_json::from_str::<MediaMetadata>(&payload) else {
                    continue;
                };
                if !meta.genre_ids.iter().any(|id| genres.contains(id)) {
                    continue;
                }
                let kind = match kind.as_str() {
                    "vod" => CategoryKind::Vod,
                    "series" => CategoryKind::Series,
                    _ => continue,
                };
                let key = Key { source, kind, id };
                self.push_recommendation_candidate(
                    &selection,
                    &policy,
                    &mut access,
                    &mut ranker,
                    &mut candidates,
                    key,
                    now,
                )?;
                if candidates.len() >= CANDIDATE_BUDGET {
                    break;
                }
            }
        }
        let top = ranker.top_categories(5);
        let weight_sum: f64 = top.iter().map(|(_, weight)| weight).sum();
        let sources = self.sources()?;
        for (category, weight) in top {
            let mut groups = Vec::new();
            for kind in [CategoryKind::Vod, CategoryKind::Series] {
                for source in &sources {
                    if !selection.enabled(&source.id) {
                        continue;
                    }
                    for cat in self.categories(&source.id, kind, false)? {
                        if cat.locked
                            || !policy.allows(&source.id, kind, Some(&cat.id), false)
                            || recommendations::normalize_category(&cat.id) != category
                        {
                            continue;
                        }
                        let count = self.count_items_for_profile(
                            Some(profile),
                            kind,
                            &source.id,
                            Some(&cat.id),
                            PageOpts::default(),
                        )?;
                        if count > 0 {
                            groups.push(Group {
                                source: source.id.clone(),
                                kind,
                                category: cat.id,
                                count,
                            });
                        }
                    }
                }
            }
            let total: usize = groups.iter().map(|g| g.count).sum();
            let remaining = CANDIDATE_BUDGET.saturating_sub(candidates.len());
            let budget = ((CANDIDATE_BUDGET as f64 * weight / weight_sum).ceil() as usize)
                .min(total)
                .min(remaining);
            if budget == 0 {
                continue;
            }
            let mut global = 0usize;
            let mut sample = 0usize;
            for group in groups {
                let table = if group.kind == CategoryKind::Vod {
                    "vod"
                } else {
                    "series"
                };
                let sql = format!("SELECT id FROM {table} WHERE source_id = ?1 AND generation = (SELECT generation FROM sources WHERE id = ?1) AND category_id = ?2 ORDER BY position");
                let mut stmt = self.conn.prepare(&sql)?;
                let mut rows = stmt.query(params![group.source, group.category])?;
                while let Some(row) = rows.next()? {
                    if sample < budget && global == sample * total / budget {
                        let id: String = row.get(0)?;
                        let key = Key {
                            source: group.source.clone(),
                            kind: group.kind,
                            id,
                        };
                        self.push_recommendation_candidate(
                            &selection,
                            &policy,
                            &mut access,
                            &mut ranker,
                            &mut candidates,
                            key,
                            now,
                        )?;
                        sample += 1;
                    }
                    global += 1;
                    if sample >= budget {
                        break;
                    }
                }
                if sample >= budget {
                    break;
                }
            }
        }
        let mut result = Vec::new();
        for recommendation in ranker.finish(4).into_iter().take(limit.min(RANK_CAPACITY)) {
            let Some(key) = candidates.get(&recommendation.id) else {
                continue;
            };
            let Some(item) = self.recommendation_item(key)? else {
                continue;
            };
            let progress_secs = self
                .get_progress(profile, &key.source, key.kind, &key.id)?
                .map_or(0, |p| p.position_secs);
            result.push(RecommendationMatch {
                item,
                score: recommendation.score,
                because: recommendation.because,
                category: recommendation.category,
                favorite: self.is_favorite(profile, &key.source, key.kind, &key.id)?,
                progress_secs,
            });
        }
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    fn push_recommendation_candidate(
        &self,
        selection: &SourceSelection,
        policy: &ChildPolicy,
        access: &mut AccessCache,
        ranker: &mut Ranker,
        candidates: &mut HashMap<String, Key>,
        key: Key,
        now: i64,
    ) -> Result<()> {
        if candidates.len() >= CANDIDATE_BUDGET {
            return Ok(());
        }
        let id = key.rank_id()?;
        if candidates.contains_key(&id) {
            return Ok(());
        }
        let Some(item) = self.recommendation_item(&key)? else {
            return Ok(());
        };
        if !self.recommendation_allowed(selection, policy, access, &key, &item)? {
            return Ok(());
        }
        let attributes = self.recommendation_attributes(&key, &item, now, true)?;
        ranker.push(Candidate {
            id: id.clone(),
            attributes,
        });
        candidates.insert(id, key);
        Ok(())
    }
}
