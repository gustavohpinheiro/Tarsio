//! Recomendações do perfil a partir dos índices e sinais persistidos no SQLite.

use std::collections::{HashMap, HashSet};

use iptv_core::access::ChildPolicy;
use iptv_core::model::{CategoryKind, Series, Vod};
use iptv_core::recommendations::{
    weight_of, Attributes, CategoryNormalizer, Candidate, Credits, Ranker, Signal,
};
use iptv_core::source_selection::SourceSelection;
use iptv_ratings::Kind as RatingKind;
use rusqlite::params;

use crate::taste::ItemTaste;
use crate::{PageOpts, Result, Store};

const CANDIDATE_BUDGET: usize = 3000;
const RANK_CAPACITY: usize = 240;
/// O rankeador só retém os 64 sinais mais fortes; resolver os 256 mais fortes dá folga para os
/// que caem por política de acesso e para séries cujo peso final só se conhece depois da soma
/// dos episódios, sem consultar o catálogo para milhares de títulos antigos.
const SIGNAL_SCAN_LIMIT: usize = 256;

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

/// Sinal de um filme ou de uma série (com os episódios já somados) antes de virar `Signal`.
struct Pending {
    item: RecommendedCatalogItem,
    fraction: f64,
    /// Último instante em que o perfil mexeu no título (progresso, favorito ou curtida).
    at: i64,
    has_episode: bool,
    favorite: bool,
    vote: i8,
}

struct Group {
    source: String,
    kind: CategoryKind,
    category: String,
    count: usize,
}

/// Categoria elegível a candidatos, antes de contar seus itens.
struct CategoryRef {
    source: String,
    kind: CategoryKind,
    id: String,
}

type AccessCache = HashMap<(String, CategoryKind, Option<String>), bool>;

/// Dados lidos uma única vez por cálculo e reaproveitados em sinais e candidatos.
struct Context {
    selection: SourceSelection,
    policy: ChildPolicy,
    access: AccessCache,
    /// Nome exibido de cada categoria: é com ele (e não com o id) que a interface agrupa.
    names: HashMap<(String, CategoryKind, String), String>,
    /// Categorias visíveis e liberadas, agrupadas pelo nome normalizado.
    eligible: HashMap<String, Vec<CategoryRef>>,
    normalizer: CategoryNormalizer,
    /// Gêneros, elenco e direção já guardados dos detalhes abertos (do mais recente ao mais antigo).
    taste: Vec<(Key, ItemTaste)>,
    taste_index: HashMap<Key, usize>,
}

struct SignalRow {
    source: String,
    kind: String,
    id: String,
    position: Option<i64>,
    duration: Option<i64>,
    progress_at: Option<i64>,
    favorite_at: Option<i64>,
    vote: Option<i64>,
    vote_at: Option<i64>,
}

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
        ctx: &mut Context,
        key: &Key,
        item: &RecommendedCatalogItem,
    ) -> Result<bool> {
        let cache_key = (
            key.source.clone(),
            key.kind,
            item.category().map(str::to_owned),
        );
        if let Some(allowed) = ctx.access.get(&cache_key) {
            return Ok(*allowed);
        }
        let allowed = ctx.selection.enabled(&key.source)
            && ctx
                .policy
                .allows(&key.source, key.kind, item.category(), false)
            && !self.category_hidden(&key.source, key.kind, item.category())?
            && match item.category() {
                Some(category) => !self.is_locked(&key.source, key.kind, category)?,
                None => true,
            };
        ctx.access.insert(cache_key, allowed);
        Ok(allowed)
    }

    fn recommendation_attributes(
        &self,
        ctx: &Context,
        key: &Key,
        item: &RecommendedCatalogItem,
        include_rating: bool,
    ) -> Result<Attributes> {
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
        let category = item.category().unwrap_or_default();
        let category = ctx
            .names
            .get(&(key.source.clone(), key.kind, category.to_owned()))
            .map_or(category, String::as_str)
            .to_owned();
        Ok(Attributes {
            category,
            year: item.year(),
            series: key.kind == CategoryKind::Series,
            rating,
            // Como o `peek` do motor web, o que já foi guardado vale mesmo vencido e offline.
            genres: ctx
                .taste_index
                .get(key)
                .map_or_else(Vec::new, |i| ctx.taste[*i].1.genres.clone()),
        })
    }

    fn recommendation_credits(ctx: &Context, key: &Key) -> Credits {
        ctx.taste_index
            .get(key)
            .map_or_else(Credits::default, |i| ctx.taste[*i].1.credits.clone())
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

    /// Lê, uma vez, tudo o que sinais e candidatos reaproveitam: fontes, política infantil, nomes e
    /// regra de normalização das categorias, categorias elegíveis e o gosto guardado dos títulos.
    fn recommendation_context(&self, profile: i64) -> Result<Context> {
        let selection = self.source_selection()?;
        let policy = self.child_policy(profile)?;
        let mut names = HashMap::new();
        let mut eligible: HashMap<String, Vec<CategoryRef>> = HashMap::new();
        // Os nomes de cada lista são os mesmos que a interface mostra; só eles definem se um
        // prefixo como "FILMES |" é comum e some ao comparar categorias.
        let mut lists: [Vec<(String, CategoryRef, bool)>; 2] = [Vec::new(), Vec::new()];
        for source in self.sources()? {
            if !selection.enabled(&source.id) {
                continue;
            }
            for (slot, kind) in [CategoryKind::Vod, CategoryKind::Series].into_iter().enumerate() {
                for cat in self.categories(&source.id, kind, false)? {
                    names.insert((source.id.clone(), kind, cat.id.clone()), cat.name.clone());
                    let allowed = !cat.locked && policy.allows(&source.id, kind, Some(&cat.id), false);
                    lists[slot].push((
                        cat.name,
                        CategoryRef {
                            source: source.id.clone(),
                            kind,
                            id: cat.id,
                        },
                        allowed,
                    ));
                }
            }
        }
        let normalizer = CategoryNormalizer::new(
            lists[0].iter().map(|(name, _, _)| name.as_str()),
            lists[1].iter().map(|(name, _, _)| name.as_str()),
        );
        for (slot, list) in lists.into_iter().enumerate() {
            for (name, category, allowed) in list {
                if allowed {
                    eligible
                        .entry(normalizer.normalize(&name, slot == 1))
                        .or_default()
                        .push(category);
                }
            }
        }
        let mut taste = Vec::new();
        let mut taste_index = HashMap::new();
        for (kind, source, id, row) in self.all_item_taste()? {
            let kind = if kind == "series" {
                CategoryKind::Series
            } else {
                CategoryKind::Vod
            };
            let key = Key { source, kind, id };
            taste_index.insert(key.clone(), taste.len());
            taste.push((key, row));
        }
        Ok(Context {
            selection,
            policy,
            access: AccessCache::new(),
            names,
            eligible,
            normalizer,
            taste,
            taste_index,
        })
    }

    /// Peso do sinal só com os dados da linha. Exato para filmes; para linhas de série (que podem
    /// ser episódios, somados depois à série) vale o teto, para que nenhuma seja descartada cedo.
    fn preliminary_weight(row: &SignalRow, now: i64) -> f64 {
        let watched = row.position.is_some() && row.progress_at.is_some();
        let fraction = if !watched {
            0.0
        } else if row.kind == "series" {
            1.0
        } else {
            row.duration
                .filter(|d| *d > 0)
                .map_or(0.0, |d| row.position.unwrap_or(0) as f64 / d as f64)
        };
        let vote = row.vote.unwrap_or(0).clamp(-1, 1) as i8;
        let at = [row.progress_at, row.favorite_at, row.vote_at]
            .into_iter()
            .flatten()
            .max()
            .filter(|at| *at > 0)
            .unwrap_or(now);
        weight_of(fraction, row.favorite_at.is_some(), vote, at, now)
    }

    /// Progresso, favorito e curtida de cada título do perfil, numa consulta só.
    fn recommendation_signal_rows(&self, profile: i64) -> Result<Vec<SignalRow>> {
        let mut raw = self.conn.prepare(
            "SELECT k.source_id, k.kind, k.item_key,
                    p.position_secs, p.duration_secs, p.updated_at,
                    f.added_at, pr.vote, pr.updated_at
             FROM (SELECT source_id, kind, item_key FROM progress WHERE profile_id = ?1 AND kind IN ('vod','series')
                   UNION SELECT source_id, kind, item_key FROM favorites WHERE profile_id = ?1 AND kind IN ('vod','series')
                   UNION SELECT source_id, kind, item_key FROM preferences WHERE profile_id = ?1 AND kind IN ('vod','series')) k
             LEFT JOIN progress p ON p.profile_id = ?1 AND p.source_id = k.source_id AND p.kind = k.kind AND p.item_key = k.item_key
             LEFT JOIN favorites f ON f.profile_id = ?1 AND f.source_id = k.source_id AND f.kind = k.kind AND f.item_key = k.item_key
             LEFT JOIN preferences pr ON pr.profile_id = ?1 AND pr.source_id = k.source_id AND pr.kind = k.kind AND pr.item_key = k.item_key",
        )?;
        let rows = raw.query_map([profile], |r| {
            Ok(SignalRow {
                source: r.get(0)?,
                kind: r.get(1)?,
                id: r.get(2)?,
                position: r.get(3)?,
                duration: r.get(4)?,
                progress_at: r.get(5)?,
                favorite_at: r.get(6)?,
                vote: r.get(7)?,
                vote_at: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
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
        let mut ctx = self.recommendation_context(profile)?;
        let mut pending: HashMap<Key, Pending> = HashMap::new();
        let mut rows: Vec<(f64, SignalRow)> = self
            .recommendation_signal_rows(profile)?
            .into_iter()
            .map(|row| (Self::preliminary_weight(&row, now), row))
            .collect();
        rows.sort_by(|a, b| {
            b.0.abs()
                .total_cmp(&a.0.abs())
                .then_with(|| (&a.1.source, &a.1.kind, &a.1.id).cmp(&(&b.1.source, &b.1.kind, &b.1.id)))
        });
        for (_, row) in rows {
            if pending.len() >= SIGNAL_SCAN_LIMIT {
                break;
            }
            if !ctx.selection.enabled(&row.source) {
                continue;
            }
            let SignalRow { source, kind, id, .. } = &row;
            let (key, episode, item) = if kind == "vod" {
                let key = Key {
                    source: source.clone(),
                    kind: CategoryKind::Vod,
                    id: id.clone(),
                };
                let Some(movie) = self.vod(source, id)? else {
                    continue;
                };
                (key, false, RecommendedCatalogItem::Movie(movie))
            } else if let Some(series) = self.series(source, id)? {
                let key = Key {
                    source: source.clone(),
                    kind: CategoryKind::Series,
                    id: id.clone(),
                };
                (key, false, RecommendedCatalogItem::Series(series))
            } else {
                // Episódio: o sinal pertence à série, somando todos os episódios vistos.
                let Some(episode) = self.episode(source, id)? else {
                    continue;
                };
                let key = Key {
                    source: source.clone(),
                    kind: CategoryKind::Series,
                    id: episode.series_id,
                };
                let Some(series) = self.series(&key.source, &key.id)? else {
                    continue;
                };
                (key, true, RecommendedCatalogItem::Series(series))
            };
            if !pending.contains_key(&key) && !self.recommendation_allowed(&mut ctx, &key, &item)? {
                continue;
            }
            let entry = pending.entry(key).or_insert_with(|| Pending {
                item,
                fraction: 0.0,
                at: 0,
                has_episode: false,
                favorite: false,
                vote: 0,
            });
            entry.has_episode |= episode;
            if episode {
                continue;
            }
            if let (Some(position), Some(at)) = (row.position, row.progress_at) {
                let fraction = row
                    .duration
                    .filter(|d| *d > 0)
                    .map_or(0.0, |d| position as f64 / d as f64);
                entry.fraction = entry.fraction.max(fraction);
                entry.at = entry.at.max(at);
            }
            // Curtidas e favoritos envelhecem a partir de quando foram dados, não de "agora".
            if let Some(at) = row.favorite_at {
                entry.favorite = true;
                entry.at = entry.at.max(at);
            }
            if let Some(vote) = row.vote {
                entry.vote = vote.clamp(-1, 1) as i8;
                entry.at = entry.at.max(row.vote_at.unwrap_or(0));
            }
        }
        let mut signals = Vec::new();
        let mut signal_credits = HashMap::new();
        for (key, mut progress) in pending {
            if progress.has_episode {
                let (fraction, at) = self.recommendation_series_progress(profile, &key)?;
                progress.fraction = progress.fraction.max(fraction);
                progress.at = progress.at.max(at);
            }
            let id = key.rank_id()?;
            signal_credits.insert(id.clone(), Self::recommendation_credits(&ctx, &key));
            signals.push(Signal {
                id,
                title: progress.item.title().to_owned(),
                attributes: self.recommendation_attributes(&ctx, &key, &progress.item, false)?,
                fraction: progress.fraction,
                at: if progress.at > 0 { progress.at } else { now },
                favorite: progress.favorite,
                vote: progress.vote,
            });
        }
        let mut ranker = Ranker::with_normalizer(
            signals,
            now,
            RANK_CAPACITY,
            Some(ctx.normalizer.clone()),
        );
        if !ranker.has_signals() {
            return Ok(Vec::new());
        }
        ranker.attach_credits(|id| signal_credits.get(id).cloned());
        let genres: HashSet<u32> = ranker.positive_genres().into_iter().collect();
        let people: HashSet<u32> = ranker.positive_people().into_iter().collect();
        let mut candidates = HashMap::<String, Key>::new();
        // O gosto guardado dos detalhes já abertos aponta, sem varrer o catálogo, quem divide
        // gênero, elenco ou direção com o que o perfil gosta.
        if !genres.is_empty() || !people.is_empty() {
            let related: Vec<Key> = ctx
                .taste
                .iter()
                .filter(|(_, row)| {
                    row.genres.iter().any(|g| genres.contains(g))
                        || row
                            .credits
                            .cast
                            .iter()
                            .chain(&row.credits.directors)
                            .any(|p| people.contains(p))
                })
                .map(|(key, _)| key.clone())
                .collect();
            for key in related {
                self.push_recommendation_candidate(&mut ctx, &mut ranker, &mut candidates, key)?;
                if candidates.len() >= CANDIDATE_BUDGET {
                    break;
                }
            }
        }
        let top = ranker.top_categories(5);
        let weight_sum: f64 = top.iter().map(|(_, weight)| weight).sum();
        for (category, weight) in top {
            let mut groups = Vec::new();
            for reference in ctx.eligible.get(&category).into_iter().flatten() {
                let count = self.count_items_for_profile(
                    Some(profile),
                    reference.kind,
                    &reference.source,
                    Some(&reference.id),
                    PageOpts::default(),
                )?;
                if count > 0 {
                    groups.push(Group {
                        source: reference.source.clone(),
                        kind: reference.kind,
                        category: reference.id.clone(),
                        count,
                    });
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
                            &mut ctx,
                            &mut ranker,
                            &mut candidates,
                            key,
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

    fn push_recommendation_candidate(
        &self,
        ctx: &mut Context,
        ranker: &mut Ranker,
        candidates: &mut HashMap<String, Key>,
        key: Key,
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
        if !self.recommendation_allowed(ctx, &key, &item)? {
            return Ok(());
        }
        let attributes = self.recommendation_attributes(ctx, &key, &item, true)?;
        let credits = Self::recommendation_credits(ctx, &key);
        ranker.push_with_credits(
            Candidate {
                id: id.clone(),
                attributes,
            },
            &credits,
        );
        candidates.insert(id, key);
        Ok(())
    }
}
