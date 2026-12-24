// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Catálogo (categorias, canais, filmes, séries, episódios) com troca atômica por geração.

use std::collections::{HashMap, HashSet};

use iptv_core::model::{
    CatchupConfig, Category, CategoryKind, Channel, Episode, Series, StreamOptions, Vod,
};
use rusqlite::{params, OptionalExtension, Row, TransactionBehavior};

use crate::error::{Result, StoreError};
use crate::prefix::Prefixes;
use crate::{cat_kind_str, now_unix, Store};

/// Conteúdo completo de uma fonte, pronto para ser gravado como nova geração.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub categories: Vec<Category>,
    pub channels: Vec<Channel>,
    pub vod: Vec<Vod>,
    pub series: Vec<Series>,
    pub episodes: Vec<Episode>,
}

impl Catalog {
    /// Catálogo de uma lista M3U já classificada (`iptv_core::m3u_catalog`).
    pub fn from_m3u(c: iptv_core::m3u_catalog::M3uCatalog) -> Self {
        Self {
            categories: c.categories,
            channels: c.channels,
            vod: c.vod,
            series: c.series,
            episodes: c.episodes,
        }
    }

    /// Monta um catálogo ao vivo a partir de canais M3U: cada `group-title` vira uma categoria
    /// (id = nome do grupo, ordem de primeira aparição) e `category_id` é preenchido.
    pub fn from_m3u_channels(mut channels: Vec<Channel>) -> Self {
        let mut categories: Vec<Category> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for ch in &mut channels {
            let Some(g) = ch.group.as_ref().filter(|g| !g.trim().is_empty()) else {
                continue;
            };
            if seen.insert(g.clone()) {
                categories.push(Category {
                    id: g.clone(),
                    name: g.clone(),
                    kind: CategoryKind::Live,
                    order: categories.len() as u32,
                    hidden: false,
                    locked: false,
                });
            }
            ch.category_id = Some(g.clone());
        }
        Self {
            categories,
            channels,
            ..Self::default()
        }
    }
}

/// Resumo de uma atualização de fonte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshStats {
    pub generation: i64,
    pub categories: usize,
    pub channels: usize,
    pub vod: usize,
    pub series: usize,
    pub episodes: usize,
    /// Favoritos cuja chave mudou e foram re-vinculados pela chave alternativa.
    pub favorites_rebound: usize,
}

// Colunas de leitura. O catálogo é gravado de forma compacta (ver `prefix.rs`): URLs e imagens
// guardam só o sufixo + o id do prefixo, e `grp`/`tvg_name` iguais a `category_id`/`name` guardam
// `''`. Estas expressões devolvem os valores originais. Funcionam sobre a tabela `ch` ou sobre
// uma CTE com as mesmas colunas (como `page`, que só expande as linhas já limitadas).
pub(crate) const CHANNEL_COLS: &str = "ch.id, ch.source_id, ch.name, ch.number, \
    CASE WHEN ch.logo IS NULL THEN NULL ELSE COALESCE((SELECT p.prefix FROM url_prefixes p \
      WHERE p.source_id = ch.source_id AND p.generation = ch.generation AND p.id = ch.logo_pfx), '') \
      || ch.logo END, \
    CASE WHEN ch.grp = '' THEN ch.category_id ELSE ch.grp END, \
    ch.category_id, ch.tvg_id, \
    CASE WHEN ch.tvg_name = '' THEN ch.name ELSE ch.tvg_name END, \
    ch.tvg_shift, \
    COALESCE((SELECT p.prefix FROM url_prefixes p \
      WHERE p.source_id = ch.source_id AND p.generation = ch.generation AND p.id = ch.url_pfx), '') \
      || ch.url, \
    ch.catchup, ch.user_agent, ch.referrer";
pub(crate) const VOD_COLS: &str = "ch.id, ch.source_id, ch.title, \
    CASE WHEN ch.cover IS NULL THEN NULL ELSE COALESCE((SELECT p.prefix FROM url_prefixes p \
      WHERE p.source_id = ch.source_id AND p.generation = ch.generation AND p.id = ch.cover_pfx), '') \
      || ch.cover END, \
    ch.plot, ch.year, ch.rating, ch.duration_secs, ch.container, ch.category_id, \
    COALESCE((SELECT p.prefix FROM url_prefixes p \
      WHERE p.source_id = ch.source_id AND p.generation = ch.generation AND p.id = ch.url_pfx), '') \
      || ch.url";
pub(crate) const SERIES_COLS: &str = "ch.id, ch.source_id, ch.title, \
    CASE WHEN ch.cover IS NULL THEN NULL ELSE COALESCE((SELECT p.prefix FROM url_prefixes p \
      WHERE p.source_id = ch.source_id AND p.generation = ch.generation AND p.id = ch.cover_pfx), '') \
      || ch.cover END, \
    ch.plot, ch.rating, ch.category_id";
pub(crate) const EPISODE_COLS: &str = "ch.id, ch.series_id, ch.season, ch.number, ch.title, \
    ch.duration_secs, ch.container, \
    COALESCE((SELECT p.prefix FROM url_prefixes p \
      WHERE p.source_id = ch.source_id AND p.generation = ch.generation AND p.id = ch.url_pfx), '') \
      || ch.url";

// Número de colunas de cada leitura (o cursor vem logo depois).
pub(crate) const CHANNEL_NCOLS: usize = 14;
pub(crate) const VOD_NCOLS: usize = 11;
pub(crate) const SERIES_NCOLS: usize = 7;

/// Envolve uma consulta `SELECT ch.* ...` (com ORDER BY/LIMIT) numa CTE materializada e expande
/// as colunas só nas linhas que sobraram: o SQLite não calcula os prefixos para cada candidato
/// antes de ordenar.
pub(crate) fn expanded(cols: &str, inner: &str) -> String {
    format!("WITH pg AS MATERIALIZED ({inner}) SELECT {cols} FROM pg ch")
}

pub(crate) fn channel_from_row(r: &Row<'_>) -> rusqlite::Result<Channel> {
    let catchup: Option<String> = r.get(11)?;
    let catchup: Option<CatchupConfig> = match catchup {
        Some(j) => Some(serde_json::from_str(&j).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(11, rusqlite::types::Type::Text, Box::new(e))
        })?),
        None => None,
    };
    Ok(Channel {
        id: r.get(0)?,
        source_id: r.get(1)?,
        name: r.get(2)?,
        number: r.get(3)?,
        logo: r.get(4)?,
        group: r.get(5)?,
        category_id: r.get(6)?,
        tvg_id: r.get(7)?,
        tvg_name: r.get(8)?,
        tvg_shift: r.get(9)?,
        url: r.get(10)?,
        catchup,
        options: StreamOptions {
            user_agent: r.get(12)?,
            referrer: r.get(13)?,
        },
    })
}

pub(crate) fn vod_from_row(r: &Row<'_>) -> rusqlite::Result<Vod> {
    Ok(Vod {
        id: r.get(0)?,
        source_id: r.get(1)?,
        title: r.get(2)?,
        cover: r.get(3)?,
        plot: r.get(4)?,
        year: r.get(5)?,
        rating: r.get(6)?,
        duration_secs: r.get(7)?,
        container: r.get(8)?,
        category_id: r.get(9)?,
        url: r.get(10)?,
    })
}

pub(crate) fn series_from_row(r: &Row<'_>) -> rusqlite::Result<Series> {
    Ok(Series {
        id: r.get(0)?,
        source_id: r.get(1)?,
        title: r.get(2)?,
        cover: r.get(3)?,
        plot: r.get(4)?,
        rating: r.get(5)?,
        category_id: r.get(6)?,
    })
}

/// Opções extras de listagem de filmes/séries: ordem por nota do IMDb e nota mínima.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageOpts {
    /// Ordena da maior para a menor nota (sem nota por último).
    pub by_rating: bool,
    /// Só itens com nota >= este valor (x10; 0 = sem filtro).
    pub min_rating10: u16,
}

impl PageOpts {
    pub fn joined(self) -> bool {
        self.by_rating || self.min_rating10 > 0
    }
}

/// Ordem por nota: com nota primeiro, maior nota e mais votos antes, depois a ordem do provedor.
/// É uma tupla de inteiros crescentes, para servir também de cursor (`tupla > (?, ?, ?, ?)`).
const RATING_ORDER: &str =
    "(r.rating10 IS NULL), -COALESCE(r.rating10, 0), -COALESCE(r.votes, 0), ch.position";

/// Cursor de paginação (por chave, sem `OFFSET`): identifica o último item já entregue.
/// Na ordem do provedor é a `position` dele; na ordem por nota, a tupla de [`RATING_ORDER`].
/// Na API é um texto opaco (`Cursor::encode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    Pos(i64),
    Rating {
        nulls: i64,
        neg_rating: i64,
        neg_votes: i64,
        pos: i64,
    },
}

impl Cursor {
    pub fn encode(&self) -> String {
        match self {
            Cursor::Pos(p) => format!("p{p}"),
            Cursor::Rating {
                nulls,
                neg_rating,
                neg_votes,
                pos,
            } => format!("r{nulls}.{neg_rating}.{neg_votes}.{pos}"),
        }
    }

    pub fn decode(s: &str) -> Option<Self> {
        if let Some(p) = s.strip_prefix('p') {
            return Some(Cursor::Pos(p.parse().ok()?));
        }
        let mut it = s.strip_prefix('r')?.split('.');
        let c = Cursor::Rating {
            nulls: it.next()?.parse().ok()?,
            neg_rating: it.next()?.parse().ok()?,
            neg_votes: it.next()?.parse().ok()?,
            pos: it.next()?.parse().ok()?,
        };
        it.next().is_none().then_some(c)
    }
}

/// Uma página de itens e o cursor da próxima (`None` = não há mais).
#[derive(Debug, Clone, PartialEq)]
pub struct CursorPage<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
}

/// Filtro adicional de consultas multi-fonte (B1 + marcas pré-calculadas em `web_dups`, sem `NOT EXISTS` por `tkey`).
#[derive(Debug, Clone, Default)]
pub struct MultiSourceScope<'a> {
    pub dup_scope: Option<&'a str>,
    pub dup_same_cat_only: bool,
    pub dup_min_rating10: u16,
    pub extra_locked_categories: &'a [String],
    /// Dica opcional pré-aquecida em segundo plano: total líquido de itens com nota visíveis na fonte (evita recontar em `Start::Offset`).
    pub rated_count_hint: Option<usize>,
    /// Dica opcional pré-aquecida em segundo plano: maior `rating10` existente na fonte (pula faixas vazias no topo de `imdb_ratings`).
    pub rated_max_r10: Option<u16>,
    /// Quando verdadeiro, não preenche a parte sem nota (usado na mesclagem global por nota entre fontes).
    pub rated_only: bool,
}

/// Linha de duplicata gravada em lote na tabela `web_dups`.
#[derive(Debug, Clone, Copy)]
pub struct WebDupInsert<'a> {
    pub kind: CategoryKind,
    pub source_id: &'a str,
    pub position: i64,
    pub same_cat: bool,
    pub category_id: Option<&'a str>,
    pub self_r10: i16,
    pub prev_max_r10: i16,
    pub cat_prev_max_r10: i16,
}

/// Onde a página começa: deslocamento (legado, lento em listas grandes) ou depois de um cursor.
#[derive(Clone, Copy)]
enum Start<'a> {
    Offset(usize),
    After(Option<&'a Cursor>),
}

/// Trechos de SQL para ordem/filtro por nota: (JOIN, filtro extra, ORDER BY).
/// `min_param` é o número do parâmetro `?N` que leva a nota mínima.
fn rating_sql(kind: CategoryKind, opts: PageOpts, min_param: u8) -> (String, String, String) {
    let k = match kind {
        CategoryKind::Vod => 'm',
        CategoryKind::Series => 's',
        CategoryKind::Live => return (String::new(), String::new(), "ch.position".into()),
    };
    if !opts.joined() {
        return (String::new(), String::new(), "ch.position".into());
    }
    let join = format!("LEFT JOIN imdb_ratings r ON r.kind = '{k}' AND r.k = ch.rkey");
    let filter = format!("AND (?{min_param} = 0 OR COALESCE(r.rating10, 0) >= ?{min_param})");
    let order = if opts.by_rating {
        RATING_ORDER
    } else {
        "ch.position"
    };
    (join, filter, order.to_string())
}

/// Nome da tabela de itens por tipo de categoria.
pub(crate) fn table_of(kind: CategoryKind) -> &'static str {
    match kind {
        CategoryKind::Live => "channels",
        CategoryKind::Vod => "vod",
        CategoryKind::Series => "series",
    }
}

impl Store {
    // ------------------------------------------------------------ atualização

    /// Troca atômica do catálogo de uma fonte (A8), em **uma** transação:
    /// grava a nova geração (`generation + 1`), preserva o estado do usuário nas categorias
    /// (oculta/renomeada/bloqueada), re-vincula favoritos cuja chave mudou e apaga a geração
    /// antiga. Se qualquer passo falhar, nada é alterado.
    ///
    /// Itens com `id` repetido dentro do mesmo catálogo: vale o primeiro.
    pub fn refresh_source(&mut self, source_id: &str, catalog: &Catalog) -> Result<RefreshStats> {
        let mut ordered = std::collections::HashSet::new();
        for kind in [CategoryKind::Live, CategoryKind::Vod, CategoryKind::Series] {
            let key = format!("category_order:{}:{}", source_id, cat_kind_str(kind));
            if self.get_setting(&key)?.as_deref() == Some("1") { ordered.insert(cat_kind_str(kind).to_string()); }
        }
        let source = self.source(source_id)?.ok_or_else(|| StoreError::NotFound(format!("fonte {source_id}")))?;
        let pending: Vec<(i64, String, String)> = {
            let mut st = self.conn.prepare("SELECT profile_id, kind, item_key FROM favorites WHERE source_id = ?1 AND (alt_key IS NULL OR alt_key NOT LIKE 'stable:%')")?;
            let rows = st.query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut upgrades = Vec::new();
        for (profile, kind, id) in pending {
            let parsed = match kind.as_str() { "live" => CategoryKind::Live, "vod" => CategoryKind::Vod, "series" => CategoryKind::Series, _ => continue };
            if let Some(key) = self.favorite_stable_key(source_id, parsed, &id)? {
                upgrades.push((profile, kind, id, format!("stable:{}", serde_json::to_string(&key)?)));
            }
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old_gen: i64 = tx
            .query_row(
                "SELECT generation FROM sources WHERE id = ?1",
                [source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("fonte {source_id}")))?;
        let gen = old_gen + 1;
        // ids da Xtream vêm do provedor e não mudam com o endereço
        let history = match source.kind {
            iptv_core::model::SourceKind::Xtream => None,
            _ => Some(crate::rebind::Rebind::collect(&tx, source_id, old_gen, catalog)?),
        };
        for (profile, kind, id, key) in upgrades {
            tx.execute("UPDATE favorites SET alt_key = ?1 WHERE profile_id = ?2 AND source_id = ?3 AND kind = ?4 AND item_key = ?5", params![key, profile, source_id, kind, id])?;
        }

        // 1) categorias: preserva o estado escolhido pelo usuário e herda `locked` de outra lista M3U em categorias novas.
        type Flags = (Option<String>, bool, bool, i64);
        let mut flags: HashMap<(String, String), Flags> = HashMap::new();
        {
            let mut st = tx.prepare(
                "SELECT kind, id, renamed, hidden, locked, sort_order FROM categories WHERE source_id = ?1",
            )?;
            let rows = st.query_map([source_id], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                    (
                        r.get(2)?,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, i64>(4)? != 0,
                        r.get(5)?,
                    ),
                ))
            })?;
            for row in rows {
                let (k, v) = row?;
                flags.insert(k, v);
            }
        }
        let m3u_source = matches!(
            source.kind,
            iptv_core::model::SourceKind::M3uUrl | iptv_core::model::SourceKind::M3uFile
        );
        let mut inherited_locked: HashSet<(String, String)> = HashSet::new();
        if m3u_source {
            let mut st = tx.prepare(
                "SELECT c.kind, c.id FROM categories c
                 JOIN sources s ON s.id = c.source_id
                 WHERE c.source_id != ?1 AND s.kind IN ('m3u_url', 'm3u_file') AND c.locked = 1",
            )?;
            let rows = st.query_map([source_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                inherited_locked.insert(row?);
            }
        }
        tx.execute("DELETE FROM categories WHERE source_id = ?1", [source_id])?;
        let mut n_cat = 0;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO categories (source_id, kind, id, name, renamed, sort_order, hidden, locked)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for c in &catalog.categories {
                let kind = cat_kind_str(c.kind);
                let known = flags.get(&(kind.to_string(), c.id.clone())).cloned();
                let inherit = known.is_none() && inherited_locked.contains(&(kind.to_string(), c.id.clone()));
                let (renamed, hidden, locked, order) = known.unwrap_or((None, false, inherit, c.order as i64));
                n_cat += ins.execute(params![
                    source_id,
                    kind,
                    c.id,
                    c.name,
                    renamed,
                    if ordered.contains(kind) { order } else { c.order as i64 },
                    hidden || c.hidden,
                    locked || c.locked
                ])?;
            }
        }

        // 2) itens da nova geração (URLs e imagens como prefixo compartilhado + sufixo).
        let mut pfx = Prefixes::new();
        let mut n_ch = 0;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO channels
                 (source_id, generation, id, position, name, number, logo, logo_pfx, grp,
                  category_id, tvg_id, tvg_name, tvg_shift, url, url_pfx, catchup, user_agent,
                  referrer)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                         ?17, ?18)",
            )?;
            for (pos, c) in catalog.channels.iter().enumerate() {
                let catchup = c.catchup.as_ref().map(serde_json::to_string).transpose()?;
                let (logo_pfx, logo) = split_opt(&mut pfx, c.logo.as_deref());
                let (url_pfx, url) = pfx.intern(&c.url);
                // `''` = igual a `category_id` / `name` (a leitura devolve o original)
                let grp = same_as(c.group.as_deref(), c.category_id.as_deref());
                let tvg_name = same_as(c.tvg_name.as_deref(), Some(c.name.as_str()));
                n_ch += ins.execute(params![
                    source_id,
                    gen,
                    c.id,
                    pos as i64,
                    c.name,
                    c.number,
                    logo,
                    logo_pfx,
                    grp,
                    c.category_id,
                    c.tvg_id,
                    tvg_name,
                    c.tvg_shift,
                    url,
                    url_pfx,
                    catchup,
                    c.options.user_agent,
                    c.options.referrer
                ])?;
            }
        }
        let mut n_vod = 0;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO vod
                 (source_id, generation, id, position, title, cover, plot, year, rating,
                  duration_secs, container, category_id, url, rkey, tkey, url_pfx, cover_pfx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            )?;
            for (pos, v) in catalog.vod.iter().enumerate() {
                let (cover_pfx, cover) = split_opt(&mut pfx, v.cover.as_deref());
                let (url_pfx, url) = pfx.intern(&v.url);
                n_vod += ins.execute(params![
                    source_id,
                    gen,
                    v.id,
                    pos as i64,
                    v.title,
                    cover,
                    v.plot,
                    v.year,
                    v.rating,
                    v.duration_secs,
                    v.container,
                    v.category_id,
                    url,
                    iptv_ratings::item_key(&v.title, v.year).unwrap_or_default(),
                    iptv_core::versions::stable_tkey(CategoryKind::Vod, &v.title, v.year),
                    url_pfx,
                    cover_pfx
                ])?;
            }
        }
        let mut n_series = 0;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO series
                 (source_id, generation, id, position, title, cover, plot, rating, category_id, rkey, tkey,
                  cover_pfx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for (pos, s) in catalog.series.iter().enumerate() {
                let (cover_pfx, cover) = split_opt(&mut pfx, s.cover.as_deref());
                n_series += ins.execute(params![
                    source_id,
                    gen,
                    s.id,
                    pos as i64,
                    s.title,
                    cover,
                    s.plot,
                    s.rating,
                    s.category_id,
                    iptv_ratings::item_key(&s.title, None).unwrap_or_default(),
                    iptv_core::versions::stable_tkey(CategoryKind::Series, &s.title, None),
                    cover_pfx
                ])?;
            }
        }
        let mut n_eps = 0;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO episodes
                 (source_id, generation, id, series_id, season, number, title, duration_secs,
                  container, url, url_pfx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for e in &catalog.episodes {
                let (url_pfx, url) = pfx.intern(&e.url);
                n_eps += ins.execute(params![
                    source_id,
                    gen,
                    e.id,
                    e.series_id,
                    e.season,
                    e.number,
                    e.title,
                    e.duration_secs,
                    e.container,
                    url,
                    url_pfx
                ])?;
            }
        }
        pfx.save(&tx, source_id, gen)?;

        // 3) re-vincula somente quando a identidade estável tem um único candidato.
        let mut rebound = 0;
        let has_favorites: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM favorites WHERE source_id = ?1 AND alt_key IS NOT NULL)", [source_id], |r| r.get(0))?;
        use iptv_core::favorites::{favorite_key, FavoriteKey};
        let mut candidates: HashMap<FavoriteKey, Option<String>> = HashMap::new();
        let mut moved: HashMap<String, String> = HashMap::new();
        if has_favorites || history.as_ref().is_some_and(|h| !h.is_empty()) {
            let mut seen = HashSet::new();
            let provider = source.kind == iptv_core::model::SourceKind::Xtream;
            let names: HashMap<(CategoryKind, &str), &str> = catalog.categories.iter().map(|c| ((c.kind, c.id.as_str()), c.name.as_str())).collect();
            let group = |kind: CategoryKind, id: Option<&str>| -> Option<String> {
                let id = id?;
                Some(names.get(&(kind, id)).copied().unwrap_or(id).to_string())
            };
            let mut add = |kind, id: &str, name: &str, group: Option<&str>, external: Option<&str>| {
                if !seen.insert((kind, id.to_string())) { return; }
                if let Some(key) = favorite_key(source_id, kind, external, name, group) {
                    candidates.entry(key).and_modify(|v| *v = None).or_insert_with(|| Some(id.to_string()));
                }
            };
            for c in &catalog.channels {
                let category = group(CategoryKind::Live, c.category_id.as_deref());
                add(CategoryKind::Live, &c.id, &c.name, c.group.as_deref().or(category.as_deref()), if provider { Some(&c.id) } else { c.tvg_id.as_deref() });
            }
            for v in &catalog.vod {
                add(CategoryKind::Vod, &v.id, &v.title, group(CategoryKind::Vod, v.category_id.as_deref()).as_deref(), provider.then_some(v.id.as_str()));
            }
            for s in &catalog.series {
                add(CategoryKind::Series, &s.id, &s.title, group(CategoryKind::Series, s.category_id.as_deref()).as_deref(), provider.then_some(s.id.as_str()));
            }
            let favs: Vec<(i64, String, String, String)> = {
                let mut st = tx.prepare(
                    "SELECT profile_id, kind, item_key, alt_key FROM favorites
                     WHERE source_id = ?1 AND alt_key IS NOT NULL",
                )?;
                let rows = st.query_map([source_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for (profile, kind, key, alt) in favs {
                let table = match kind.as_str() { "live" => "channels", "vod" => "vod", "series" => "series", _ => continue };
                let still_there: bool = tx.query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE source_id = ?1 AND generation = ?2 AND id = ?3)"),
                    params![source_id, gen, key],
                    |r| r.get(0),
                )?;
                if still_there {
                    continue;
                }
                let new_key: Option<String> = if let Some(json) = alt.strip_prefix("stable:") {
                    serde_json::from_str::<FavoriteKey>(json).ok().and_then(|k| candidates.get(&k).cloned().flatten())
                } else if kind == "live" { tx.query_row(
                        "SELECT MIN(id) FROM channels WHERE source_id = ?1 AND generation = ?2 AND tvg_id = ?3
                         HAVING COUNT(*) = 1",
                        params![source_id, gen, alt],
                        |r| r.get(0),
                    )
                    .optional()? } else { None };
                if let Some(nk) = new_key {
                    if let Some(history) = history.as_ref() {
                        if !history.allows(&tx, source_id, &key, &nk)? {
                            continue;
                        }
                    }
                    let changed = tx.execute(
                        "UPDATE OR IGNORE favorites SET item_key = ?1
                         WHERE profile_id = ?2 AND source_id = ?3 AND kind = ?4 AND item_key = ?5",
                        params![nk, profile, source_id, kind, key],
                    )?;
                    rebound += changed;
                    if changed > 0 {
                        moved.insert(key.clone(), nk.clone());
                        let setting = format!("profile.folders.{profile}");
                        let stored: Option<String> = tx.query_row("SELECT value FROM settings WHERE key = ?1", [&setting], |r| r.get(0)).optional()?;
                        if let Some(stored) = stored {
                            let mut folders: iptv_core::favorites::FavoriteFolders = serde_json::from_str(&stored)?;
                            let old_key = serde_json::to_string(&(source_id, kind.as_str(), key.as_str()))?;
                            let new_key = serde_json::to_string(&(source_id, kind.as_str(), nk.as_str()))?;
                            folders.rebind(&old_key, &new_key);
                            tx.execute("UPDATE settings SET value = ?1 WHERE key = ?2", params![serde_json::to_string(&folders)?, setting])?;
                        }
                    }
                }
            }
        }

        if let Some(history) = history {
            moved.extend(history.resolve(&tx, source_id, catalog, &candidates)?);
            crate::rebind::apply(&tx, source_id, &moved)?;
        }

        // 4) apaga a geração antiga e publica a nova.
        for t in ["channels", "vod", "series", "episodes", "url_prefixes"] {
            tx.execute(
                &format!("DELETE FROM {t} WHERE source_id = ?1 AND generation < ?2"),
                params![source_id, gen],
            )?;
        }
        tx.execute(
            "UPDATE sources SET generation = ?1, last_refresh = ?2 WHERE id = ?3",
            params![gen, now_unix(), source_id],
        )?;
        // índice de busca da nova geração (na mesma transação: nunca fica fora de sincronia)
        crate::extras::rebuild_search(&tx, source_id)?;
        tx.commit()?;
        Ok(RefreshStats {
            generation: gen,
            categories: n_cat,
            channels: n_ch,
            vod: n_vod,
            series: n_series,
            episodes: n_eps,
            favorites_rebound: rebound,
        })
    }

    // ------------------------------------------------------------- categorias

    /// Categorias da fonte, na ordem definida pelo provedor. Ocultas só com `include_hidden`.
    pub fn categories(
        &self,
        source_id: &str,
        kind: CategoryKind,
        include_hidden: bool,
    ) -> Result<Vec<Category>> {
        let mut st = self.conn.prepare(
            "SELECT id, COALESCE(renamed, name), sort_order, hidden, locked FROM categories
             WHERE source_id = ?1 AND kind = ?2 AND (?3 OR hidden = 0)
             ORDER BY sort_order, name, id",
        )?;
        let rows = st.query_map(
            params![source_id, cat_kind_str(kind), include_hidden],
            |r| {
                Ok(Category {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    kind,
                    order: r.get(2)?,
                    hidden: r.get::<_, i64>(3)? != 0,
                    locked: r.get::<_, i64>(4)? != 0,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn set_category_flag(
        &mut self,
        column: &str,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
        value: bool,
    ) -> Result<()> {
        let n = self.conn.execute(
            &format!("UPDATE categories SET {column} = ?1 WHERE source_id = ?2 AND kind = ?3 AND id = ?4"),
            params![value, source_id, cat_kind_str(kind), category_id],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("categoria {category_id}")));
        }
        Ok(())
    }

    /// Oculta (ou reexibe) uma categoria; os itens dela somem das listagens.
    pub fn hide_category(
        &mut self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
        hidden: bool,
    ) -> Result<()> {
        self.set_category_flag("hidden", source_id, kind, category_id, hidden)
    }

    pub fn category_hidden(&self, source_id: &str, kind: CategoryKind, category_id: Option<&str>) -> Result<bool> {
        let Some(id) = category_id else { return Ok(false); };
        Ok(self.conn.query_row("SELECT hidden FROM categories WHERE source_id = ?1 AND kind = ?2 AND id = ?3", params![source_id, cat_kind_str(kind), id], |r| r.get::<_, i64>(0)).optional()?.unwrap_or(0) != 0)
    }

    /// Aplica a ocultação a todo o lote, ou não altera nenhuma categoria.
    pub fn hide_categories(&mut self, source_id: &str, kind: CategoryKind, ids: &[String], hidden: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            if tx.execute("UPDATE categories SET hidden = ?1 WHERE source_id = ?2 AND kind = ?3 AND id = ?4", params![hidden, source_id, cat_kind_str(kind), id])? == 0 {
                return Err(StoreError::NotFound(format!("categoria {id}")));
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Reordena as categorias da fonte e tipo, incluindo as ocultas.
    pub fn reorder_categories(&mut self, source_id: &str, kind: CategoryKind, ids: &[String], movement: iptv_core::categories::CategoryMove) -> Result<()> {
        let mut order: Vec<String> = self.categories(source_id, kind, true)?.into_iter().map(|c| c.id).collect();
        if let Some(id) = ids.iter().find(|id| !order.contains(id)) {
            return Err(StoreError::NotFound(format!("categoria {id}")));
        }
        iptv_core::categories::reorder(&mut order, ids, movement);
        let tx = self.conn.transaction()?;
        for (i, id) in order.iter().enumerate() {
            tx.execute("UPDATE categories SET sort_order = ?1 WHERE source_id = ?2 AND kind = ?3 AND id = ?4", params![i as i64, source_id, cat_kind_str(kind), id])?;
        }
        let key = format!("category_order:{}:{}", source_id, cat_kind_str(kind));
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, '1') ON CONFLICT(key) DO UPDATE SET value = '1'", [key])?;
        tx.commit()?;
        Ok(())
    }

    /// Renomeia a categoria (`None` volta ao nome do provedor).
    pub fn rename_category(
        &mut self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
        name: Option<&str>,
    ) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE categories SET renamed = ?1 WHERE source_id = ?2 AND kind = ?3 AND id = ?4",
            params![name, source_id, cat_kind_str(kind), category_id],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("categoria {category_id}")));
        }
        Ok(())
    }

    pub(crate) fn set_category_locked(
        &mut self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
        locked: bool,
    ) -> Result<()> {
        self.set_category_flag("locked", source_id, kind, category_id, locked)
    }

    /// Categoria está bloqueada por PIN?
    pub fn is_locked(
        &self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
    ) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT locked FROM categories WHERE source_id = ?1 AND kind = ?2 AND id = ?3",
                params![source_id, cat_kind_str(kind), category_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            != 0)
    }

    /// Categoria está oculta?
    pub fn is_hidden(
        &self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
    ) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT hidden FROM categories WHERE source_id = ?1 AND kind = ?2 AND id = ?3",
                params![source_id, cat_kind_str(kind), category_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            != 0)
    }

    // ---------------------------------------------------------------- páginas

    #[allow(clippy::too_many_arguments)]
    fn scope_filter_sql(
        &self,
        kind: CategoryKind,
        scope: &MultiSourceScope<'_>,
        args: &mut Vec<rusqlite::types::Value>,
    ) -> Result<String> {
        let mut out = String::new();
        if !scope.extra_locked_categories.is_empty() {
            args.push(serde_json::to_string(scope.extra_locked_categories)?.into());
            let idx = args.len();
            out.push_str(&format!(
                " AND (ch.category_id IS NULL OR ch.category_id NOT IN (SELECT value FROM json_each(?{idx})))"
            ));
        }
        if kind != CategoryKind::Live {
            if let Some(ds) = scope.dup_scope {
                args.push(ds.to_string().into());
                let di = args.len();
                let kind_s = cat_kind_str(kind);
                let sc = if scope.dup_same_cat_only { " AND d.same_cat = 1" } else { "" };
                let mr = if scope.dup_min_rating10 > 0 {
                    args.push(i64::from(scope.dup_min_rating10).into());
                    let mi = args.len();
                    let col = if scope.dup_same_cat_only { "d.cat_prev_max_r10" } else { "d.prev_max_r10" };
                    format!(" AND {col} >= ?{mi}")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    " AND NOT EXISTS (SELECT 1 FROM web_dups d WHERE d.scope = ?{di} AND d.kind = '{kind_s}' AND d.source_id = ch.source_id AND d.position = ch.position{sc}{mr})"
                ));
            }
        }
        Ok(out)
    }

    /// Consulta paginada genérica sobre a geração atual da fonte.
    /// Esconde itens de categorias ocultas; categorias bloqueadas só entram com `allow_locked`.
    /// Devolve também o cursor do último item (para a próxima página sem `OFFSET`).
    #[allow(clippy::too_many_arguments)]
    fn page<T>(
        &self,
        kind: CategoryKind,
        (cols, ncols): (&str, usize),
        source_id: &str,
        category: Option<&str>,
        start: Start<'_>,
        limit: usize,
        allow_locked: bool,
        opts: PageOpts,
        allowed_categories: Option<&[String]>,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<(Vec<T>, Option<Cursor>)> {
        self.page_scoped(
            None,
            kind,
            (cols, ncols),
            source_id,
            category,
            start,
            limit,
            allow_locked,
            opts,
            allowed_categories,
            &MultiSourceScope::default(),
            map,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn page_scoped<T>(
        &self,
        profile_id: Option<i64>,
        kind: CategoryKind,
        cols: (&str, usize),
        source_id: &str,
        category: Option<&str>,
        start: Start<'_>,
        limit: usize,
        allow_locked: bool,
        opts: PageOpts,
        allowed_categories: Option<&[String]>,
        scope: &MultiSourceScope<'_>,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<(Vec<T>, Option<Cursor>)> {
        let rows = self.page_scoped_items(
            profile_id,
            kind,
            cols,
            source_id,
            category,
            start,
            limit,
            allow_locked,
            opts,
            allowed_categories,
            scope,
            map,
        )?;
        let last = rows.last().map(|(_, c)| *c);
        let items = rows.into_iter().map(|(it, _)| it).collect();
        Ok((items, last))
    }

    #[allow(clippy::too_many_arguments)]
    fn page_scoped_items<T>(
        &self,
        _profile_id: Option<i64>,
        kind: CategoryKind,
        (cols, ncols): (&str, usize),
        source_id: &str,
        category: Option<&str>,
        start: Start<'_>,
        limit: usize,
        allow_locked: bool,
        opts: PageOpts,
        allowed_categories: Option<&[String]>,
        scope: &MultiSourceScope<'_>,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<(T, Cursor)>> {
        if let Some(cat) = category {
            if !allow_locked && (self.is_locked(source_id, kind, cat)? || scope.extra_locked_categories.iter().any(|x| x == cat)) {
                return Err(StoreError::Locked);
            }
        }
        let has_ratings = if opts.joined() && kind != CategoryKind::Live { self.has_ratings_of(kind)? } else { false };
        if opts.min_rating10 > 0 && kind != CategoryKind::Live && !has_ratings {
            return Ok(Vec::new());
        }
        let has_blocked = self.has_blocked_categories(source_id, kind, allow_locked)?;
        let table = table_of(kind);
        let blocked = if allow_locked {
            "c.hidden = 1"
        } else {
            "(c.hidden = 1 OR c.locked = 1)"
        };
        let cat_filter = if category.is_some() {
            "AND ch.category_id = ?2"
        } else {
            "AND (?2 IS NULL)"
        };
        let by_rating = opts.by_rating && kind != CategoryKind::Live;
        let join_ratings = opts.joined() && kind != CategoryKind::Live && has_ratings;
        if by_rating
            && join_ratings
            && matches!(start, Start::After(_) | Start::Offset(_))
        {
            let use_idx = if category.is_none() && allowed_categories.is_none() {
                true
            } else if let Some(cat) = category {
                let gen = self.generation(source_id)?;
                let cnt: i64 = self.conn.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE source_id = ?1 AND generation = ?2 AND category_id = ?3"),
                    params![source_id, gen, cat],
                    |r| r.get(0),
                )?;
                cnt > 5_000
            } else {
                false
            };
            if use_idx {
                if let Some(res) = self.page_scoped_by_rating_indexed(
                    kind,
                    (cols, ncols),
                    source_id,
                    category,
                    start,
                    limit,
                    allow_locked,
                    opts,
                    allowed_categories,
                    scope,
                    has_blocked,
                    map,
                )? {
                    return Ok(res);
                }
            }
        }
        let (join, rating_filter, order) = if join_ratings {
            rating_sql(kind, opts, 5)
        } else {
            (String::new(), String::new(), "ch.position".to_string())
        };
        let mut args: Vec<rusqlite::types::Value> = vec![
            source_id.to_string().into(),
            category.map(str::to_string).into(),
            (limit as i64).into(),
            0i64.into(),
        ];
        if join_ratings {
            args.push(i64::from(opts.min_rating10).into());
        }
        let n = args.len();
        let mut keyset = String::new();
        match start {
            Start::Offset(off) => args[3] = (off as i64).into(),
            Start::After(None) => {}
            Start::After(Some(Cursor::Pos(p))) if !by_rating => {
                keyset = format!("AND ch.position > ?{}", n + 1);
                args.push((*p).into());
            }
            Start::After(Some(Cursor::Rating {
                nulls,
                neg_rating,
                neg_votes,
                pos,
            })) if by_rating => {
                if join_ratings {
                    keyset = format!(
                        "AND ({RATING_ORDER}) > (?{}, ?{}, ?{}, ?{})",
                        n + 1,
                        n + 2,
                        n + 3,
                        n + 4
                    );
                    args.extend([
                        (*nulls).into(),
                        (*neg_rating).into(),
                        (*neg_votes).into(),
                        (*pos).into(),
                    ]);
                } else {
                    keyset = format!("AND ch.position > ?{}", n + 1);
                    args.push((*pos).into());
                }
            }
            Start::After(Some(_)) => {
                return Err(StoreError::Invalid(
                    "cursor de outra ordem de listagem".into(),
                ))
            }
        }
        let allowed_filter = if let Some(categories) = allowed_categories {
            args.push(serde_json::to_string(categories)?.into());
            let idx = args.len();
            format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
        } else {
            String::new()
        };
        let eff_scope = if allow_locked { MultiSourceScope { extra_locked_categories: &[], ..*scope } } else { scope.clone() };
        let extra_sql = self.scope_filter_sql(kind, &eff_scope, &mut args)?;
        let kind_s = cat_kind_str(kind);
        let cat_block = if has_blocked {
            format!(
                "AND (ch.category_id IS NULL OR NOT EXISTS (
                    SELECT 1 FROM categories c
                    WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                      AND c.id = ch.category_id AND {blocked}))"
            )
        } else {
            String::new()
        };
        // colunas do cursor: posição e, na ordem por nota, a tupla da nota
        let (extra_in, extra_out) = if by_rating && join_ratings {
            (
                ", (r.rating10 IS NULL) AS k1, -COALESCE(r.rating10, 0) AS k2, -COALESCE(r.votes, 0) AS k3",
                ", ch.position, ch.k1, ch.k2, ch.k3",
            )
        } else if by_rating {
            (", 1 AS k1, 0 AS k2, 0 AS k3", ", ch.position, ch.k1, ch.k2, ch.k3")
        } else {
            ("", ", ch.position")
        };
        // Uma única instrução: o SQLite lê a geração e os itens no mesmo instantâneo.
        let inner = format!(
            "SELECT ch.*{extra_in} FROM {table} ch {join}
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               {cat_filter}
               {cat_block}
               {rating_filter}
               {allowed_filter}
               {extra_sql}
               {keyset}
             ORDER BY {order}
             LIMIT ?3 OFFSET ?4"
        );
        let sql = expanded(&format!("{cols}{extra_out}"), &inner);
        let mut st = self.conn.prepare_cached(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(args), |r| {
            let item = map(r)?;
            let pos: i64 = r.get(ncols)?;
            let cur = if by_rating {
                Cursor::Rating {
                    nulls: r.get(ncols + 1)?,
                    neg_rating: r.get(ncols + 2)?,
                    neg_votes: r.get(ncols + 3)?,
                    pos,
                }
            } else {
                Cursor::Pos(pos)
            };
            Ok((item, cur))
        })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    /// Paginação por nota conduzida pelos índices `(kind, rating10 DESC, votes DESC, k)` e `(source_id, generation, rkey, position)`
    /// (e por `idx_*_pos` para os itens sem nota): evita juntar e ordenar 150 mil linhas na abertura.
    #[allow(clippy::too_many_arguments)]
    fn page_scoped_by_rating_indexed<T>(
        &self,
        kind: CategoryKind,
        (cols, ncols): (&str, usize),
        source_id: &str,
        category: Option<&str>,
        start: Start<'_>,
        limit: usize,
        allow_locked: bool,
        opts: PageOpts,
        allowed_categories: Option<&[String]>,
        scope: &MultiSourceScope<'_>,
        has_blocked: bool,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Option<Vec<(T, Cursor)>>> {
        let table = table_of(kind);
        let kind_s = cat_kind_str(kind);
        let rk = if kind == CategoryKind::Vod { 'm' } else { 's' };
        let imdb_idx = self.indexed_by("idx_imdb_ratings_order")?;
        let rkey_idx = self.indexed_by(if kind == CategoryKind::Vod { "idx_vod_rkey" } else { "idx_series_rkey" })?;
        let pos_idx = self.indexed_by(if kind == CategoryKind::Vod { "idx_vod_pos" } else { "idx_series_pos" })?;
        let gen = self.generation(source_id)?;
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let cat_filter = if category.is_some() { "AND ch.category_id = ?4" } else { "AND (?4 IS NULL)" };
        let cat_block = if has_blocked {
            format!(
                "AND (ch.category_id IS NULL OR NOT EXISTS (
                    SELECT 1 FROM categories c
                    WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                      AND c.id = ch.category_id AND {blocked}))"
            )
        } else {
            String::new()
        };
        let eff_scope = if allow_locked {
            MultiSourceScope { extra_locked_categories: &[], ..*scope }
        } else {
            scope.clone()
        };

        let append_extra = |args: &mut Vec<rusqlite::types::Value>| -> Result<(String, String)> {
            let af = if let Some(categories) = allowed_categories {
                args.push(serde_json::to_string(categories)?.into());
                let idx = args.len();
                format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
            } else {
                String::new()
            };
            let es = self.scope_filter_sql(kind, &eff_scope, args)?;
            Ok((af, es))
        };

        let mut items: Vec<(T, Cursor)> = Vec::with_capacity(limit);
        let mut unrated_offset: usize = 0;

        if matches!(start, Start::After(Some(Cursor::Pos(_)))) {
            return Err(StoreError::Invalid("cursor de outra ordem de listagem".into()));
        }

        // Para `Start::Offset(off > 0)`: conta itens com nota (ou usa dica pré-aquecida); se `off >= rated_cnt`, pula direto para Arm 2 (sem nota).
        let skip_arm1 = match start {
            Start::Offset(off) if off > 0 => {
                if opts.min_rating10 > 0 {
                    return Ok(None);
                }
                let rated_cnt = if let Some(h) = scope.rated_count_hint {
                    h
                } else {
                    let mut cargs: Vec<rusqlite::types::Value> = vec![
                        source_id.to_string().into(),
                        gen.into(),
                        i64::from(opts.min_rating10).into(),
                        category.map(str::to_string).into(),
                    ];
                    let (af, es) = append_extra(&mut cargs)?;
                    let csql = format!(
                        "SELECT COUNT(*) FROM {table} ch {rkey_idx}
                         CROSS JOIN imdb_ratings r
                         WHERE r.kind = '{rk}' AND r.k = ch.rkey
                           AND ch.source_id = ?1 AND ch.generation = ?2
                           AND ch.rkey IS NOT NULL AND ch.rkey != ''
                           AND (?3 = 0 OR r.rating10 >= ?3)
                           {cat_filter} {cat_block} {af} {es}"
                    );
                    self.conn.query_row(&csql, rusqlite::params_from_iter(cargs), |r| r.get::<_, i64>(0))? as usize
                };
                if off >= rated_cnt {
                    unrated_offset = off - rated_cnt;
                    true
                } else {
                    return Ok(None);
                }
            }
            Start::Offset(0) | Start::After(None) if opts.min_rating10 == 0 && scope.rated_count_hint == Some(0) => true,
            _ => false,
        };

        // Arm 1: itens com nota (`nulls = 0`)
        let cur_rated = if skip_arm1 {
            None
        } else {
            match start {
                Start::Offset(0) | Start::After(None) => Some(None),
                Start::After(Some(Cursor::Rating { nulls: 0, neg_rating, neg_votes, pos })) => {
                    Some(Some((-neg_rating, -neg_votes, *pos)))
                }
                _ => None,
            }
        };
        if let Some(after_rated) = cur_rated {
            // 1a: desempate no mesmo `(rating10, votes)` com `position > cur_pos`
            if let Some((cur_r10, cur_votes, cur_pos)) = after_rated {
                if cur_r10 >= i64::from(opts.min_rating10) {
                    let mut args: Vec<rusqlite::types::Value> = vec![
                        source_id.to_string().into(),
                        gen.into(),
                        i64::from(opts.min_rating10).into(),
                        category.map(str::to_string).into(),
                        cur_r10.into(),
                        cur_votes.into(),
                        cur_pos.into(),
                    ];
                    let (af, es) = append_extra(&mut args)?;
                    args.push((limit as i64).into());
                    let lim_p = args.len();
                    let sql = format!(
                        "SELECT {cols}, ch.position, r.rating10, r.votes
                         FROM imdb_ratings r {imdb_idx}
                         CROSS JOIN {table} ch {rkey_idx}
                         WHERE r.kind = '{rk}'
                           AND ch.source_id = ?1 AND ch.generation = ?2 AND ch.rkey = r.k
                           AND ch.rkey IS NOT NULL AND ch.rkey != ''
                           AND r.rating10 = ?5 AND r.votes = ?6 AND r.rating10 >= ?3
                           AND ch.position > ?7
                           {cat_filter} {cat_block} {af} {es}
                         ORDER BY ch.position ASC
                         LIMIT ?{lim_p}"
                    );
                    let mut st = self.conn.prepare_cached(&sql)?;
                    let rows = st.query_map(rusqlite::params_from_iter(args), |r| {
                        let item = map(r)?;
                        let p: i64 = r.get(ncols)?;
                        let r10: i64 = r.get(ncols + 1)?;
                        let votes: i64 = r.get(ncols + 2)?;
                        Ok((item, Cursor::Rating { nulls: 0, neg_rating: -r10, neg_votes: -votes, pos: p }))
                    })?;
                    for row in rows {
                        items.push(row?);
                    }
                }
            }

            // 1b: notas/votos estritamente menores; testa uma janela curta em `imdb_ratings` primeiro (caso comum ~1 ms)
            // e, se for esparso/fim da cauda (< limit em 1000 linhas IMDb), cai na varredura ordenada por `idx_*_rkey` (evita varrer 280 mil linhas do IMDb).
            const IMDB_WIN: i64 = 2_500;
            let scan_bounds: Vec<(&str, Vec<rusqlite::types::Value>)> = match after_rated {
                None => match scope.rated_max_r10 {
                    Some(mr) => vec![("AND r.rating10 <= ?5", vec![i64::from(mr).into()])],
                    None => vec![("", Vec::new())],
                },
                Some((cur_r10, cur_votes, _)) => vec![
                    ("AND r.rating10 = ?5 AND r.votes < ?6", vec![cur_r10.into(), cur_votes.into()]),
                    ("AND r.rating10 < ?5", vec![cur_r10.into()]),
                ],
            };
            for (bound_sql, bound_args) in scan_bounds {
                if items.len() >= limit {
                    break;
                }
                let saved_len = items.len();
                let mut args: Vec<rusqlite::types::Value> = vec![
                    source_id.to_string().into(),
                    gen.into(),
                    i64::from(opts.min_rating10).into(),
                    category.map(str::to_string).into(),
                ];
                args.extend(bound_args.clone());
                let (af, es) = append_extra(&mut args)?;
                let mut wargs = args.clone();
                wargs.push(IMDB_WIN.into());
                let win_lim_p = wargs.len();
                let sql_win = format!(
                    "WITH win AS (
                        SELECT k, rating10, votes
                        FROM imdb_ratings r {imdb_idx}
                        WHERE r.kind = '{rk}'
                          AND (?3 = 0 OR r.rating10 >= ?3)
                          {bound_sql}
                        ORDER BY r.rating10 DESC, r.votes DESC
                        LIMIT ?{win_lim_p}
                     )
                     SELECT {cols}, ch.position, win.rating10, win.votes
                     FROM win
                     CROSS JOIN {table} ch {rkey_idx}
                     WHERE ch.source_id = ?1 AND ch.generation = ?2 AND ch.rkey = win.k
                       AND ch.rkey IS NOT NULL AND ch.rkey != ''
                       {cat_filter} {cat_block} {af} {es}
                     ORDER BY win.rating10 DESC, win.votes DESC"
                );
                let mut st = self.conn.prepare_cached(&sql_win)?;
                let mut rows = st.query(rusqlite::params_from_iter(wargs))?;
                let mut bucket: Vec<(T, i64, Cursor)> = Vec::new();
                let mut cur_rv: Option<(i64, i64)> = None;
                let mut full = false;
                while let Some(r) = rows.next()? {
                    let p: i64 = r.get(ncols)?;
                    let r10: i64 = r.get(ncols + 1)?;
                    let votes: i64 = r.get(ncols + 2)?;
                    if cur_rv.is_some_and(|rv| rv != (r10, votes)) {
                        bucket.sort_unstable_by_key(|x| x.1);
                        for (it, _, cur) in bucket.drain(..) {
                            items.push((it, cur));
                            if items.len() >= limit {
                                full = true;
                                break;
                            }
                        }
                        if full {
                            break;
                        }
                    }
                    cur_rv = Some((r10, votes));
                    let item = map(r)?;
                    bucket.push((item, p, Cursor::Rating { nulls: 0, neg_rating: -r10, neg_votes: -votes, pos: p }));
                }
                if !full {
                    // Checa se `imdb_ratings` tinha mais além da janela `IMDB_WIN` (usando parâmetros ?3/?5/?6 se houver)
                    let mut chk_args: Vec<rusqlite::types::Value> = vec![
                        rusqlite::types::Value::Null,
                        0i64.into(),
                        i64::from(opts.min_rating10).into(),
                        rusqlite::types::Value::Null,
                    ];
                    chk_args.extend(bound_args.clone());
                    chk_args.push(IMDB_WIN.into());
                    let off_p = chk_args.len();
                    let chk_sql = format!(
                        "SELECT EXISTS(
                            SELECT 1 FROM imdb_ratings r {imdb_idx}
                            WHERE r.kind = '{rk}'
                              AND (?3 = 0 OR r.rating10 >= ?3)
                              {bound_sql}
                            ORDER BY r.rating10 DESC, r.votes DESC
                            LIMIT 1 OFFSET ?{off_p}
                        )"
                    );
                    let truncated: bool = self.conn.query_row(&chk_sql, rusqlite::params_from_iter(chk_args), |r| r.get::<_, i64>(0))? != 0;
                    if !truncated {
                        if !bucket.is_empty() {
                            bucket.sort_unstable_by_key(|x| x.1);
                            for (it, _, cur) in bucket {
                                items.push((it, cur));
                                if items.len() >= limit {
                                    break;
                                }
                            }
                        }
                    } else {
                        // Caso esparso/cauda: varre pela fonte em ordem de `rkey` (índice cobrindo `position`) e só expande `{cols}` nos 30 escolhidos.
                        drop(bucket);
                        items.truncate(saved_len);
                        let rem = (limit - items.len()) as i64;
                        let mut bargs = args;
                        bargs.push(rem.into());
                        let rem_p = bargs.len();
                        let covering = category.is_none() && allowed_categories.is_none() && !has_blocked;
                        let sql_b = if covering {
                            format!(
                                "WITH best AS MATERIALIZED (
                                    SELECT ch.position AS wpos, r.rating10 AS wr10, r.votes AS wvotes
                                    FROM {table} ch {rkey_idx}
                                    CROSS JOIN imdb_ratings r
                                    WHERE ch.source_id = ?1 AND ch.generation = ?2
                                      AND ch.rkey IS NOT NULL AND ch.rkey != ''
                                      AND r.kind = '{rk}' AND r.k = ch.rkey
                                      AND (?3 = 0 OR r.rating10 >= ?3)
                                      {bound_sql}
                                      {es}
                                    ORDER BY r.rating10 DESC, r.votes DESC, ch.position ASC
                                    LIMIT ?{rem_p}
                                 )
                                 SELECT {cols}, best.wpos, best.wr10, best.wvotes
                                 FROM best
                                 CROSS JOIN {table} ch {pos_idx}
                                 WHERE ch.source_id = ?1 AND ch.generation = ?2 AND ch.position = best.wpos
                                 ORDER BY best.wr10 DESC, best.wvotes DESC, best.wpos ASC"
                            )
                        } else {
                            format!(
                                "WITH best AS MATERIALIZED (
                                    SELECT ch.id AS wid, ch.position AS wpos, r.rating10 AS wr10, r.votes AS wvotes
                                    FROM {table} ch {rkey_idx}
                                    CROSS JOIN imdb_ratings r
                                    WHERE ch.source_id = ?1 AND ch.generation = ?2
                                      AND ch.rkey IS NOT NULL AND ch.rkey != ''
                                      AND r.kind = '{rk}' AND r.k = ch.rkey
                                      AND (?3 = 0 OR r.rating10 >= ?3)
                                      {bound_sql}
                                      {cat_filter} {cat_block} {af} {es}
                                    ORDER BY r.rating10 DESC, r.votes DESC, ch.position ASC
                                    LIMIT ?{rem_p}
                                 )
                                 SELECT {cols}, best.wpos, best.wr10, best.wvotes
                                 FROM best
                                 CROSS JOIN {table} ch
                                 WHERE ch.source_id = ?1 AND ch.generation = ?2 AND ch.id = best.wid
                                 ORDER BY best.wr10 DESC, best.wvotes DESC, best.wpos ASC"
                            )
                        };
                        let mut sb = self.conn.prepare_cached(&sql_b)?;
                        let rows_b = sb.query_map(rusqlite::params_from_iter(bargs), |r| {
                            let item = map(r)?;
                            let p: i64 = r.get(ncols)?;
                            let r10: i64 = r.get(ncols + 1)?;
                            let votes: i64 = r.get(ncols + 2)?;
                            Ok((item, Cursor::Rating { nulls: 0, neg_rating: -r10, neg_votes: -votes, pos: p }))
                        })?;
                        for row in rows_b {
                            items.push(row?);
                        }
                    }
                }
            }
        }

        // Arm 2: itens sem nota (`nulls = 1`, apenas quando `min_rating10 == 0`, `!scope.rated_only` e faltam itens para completar a página)
        if items.len() < limit && opts.min_rating10 == 0 && !scope.rated_only {
            let after_unrated = match start {
                Start::After(Some(Cursor::Rating { nulls: 1, pos, .. })) => Some(*pos),
                _ => None,
            };
            let rem = (limit - items.len()) as i64;
            let mut args: Vec<rusqlite::types::Value> = vec![
                source_id.to_string().into(),
                gen.into(),
                0i64.into(),
                category.map(str::to_string).into(),
            ];
            let pos_bound = if let Some(p) = after_unrated {
                args.push(p.into());
                format!("AND ch.position > ?{}", args.len())
            } else {
                String::new()
            };
            let (af, es) = append_extra(&mut args)?;
            args.push(rem.into());
            let lim_p = args.len();
            args.push((unrated_offset as i64).into());
            let off_p = args.len();
            let sql = format!(
                "WITH pg AS MATERIALIZED (
                    SELECT ch.id AS wid, ch.position AS wpos
                    FROM {table} ch {pos_idx}
                    WHERE ch.source_id = ?1 AND ch.generation = ?2
                      AND (?3 = 0)
                      {pos_bound}
                      AND (ch.rkey IS NULL OR ch.rkey = '' OR NOT EXISTS (SELECT 1 FROM imdb_ratings r WHERE r.kind = '{rk}' AND r.k = ch.rkey))
                      {cat_filter} {cat_block} {af} {es}
                    ORDER BY ch.position ASC
                    LIMIT ?{lim_p} OFFSET ?{off_p}
                 )
                 SELECT {cols}, pg.wpos
                 FROM pg
                 CROSS JOIN {table} ch
                 WHERE ch.source_id = ?1 AND ch.generation = ?2 AND ch.id = pg.wid
                 ORDER BY pg.wpos ASC"
            );
            let mut st = self.conn.prepare_cached(&sql)?;
            let rows = st.query_map(rusqlite::params_from_iter(args), |r| {
                let item = map(r)?;
                let p: i64 = r.get(ncols)?;
                Ok((item, Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: p }))
            })?;
            for row in rows {
                items.push(row?);
            }
        }

        Ok(Some(items))
    }

    /// Página por deslocamento (API antiga), só os itens.
    fn page_items<T>(
        &self,
        kind: CategoryKind,
        cols: (&str, usize),
        q: (&str, Option<&str>, usize, usize),
        allow_locked: bool,
        opts: PageOpts,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let (source_id, category, offset, limit) = q;
        Ok(self
            .page(
                kind,
                cols,
                source_id,
                category,
                Start::Offset(offset),
                limit,
                allow_locked,
                opts,
                None,
                map,
            )?
            .0)
    }

    /// Página depois de `after` (cursor devolvido pela página anterior; `None` = começo).
    fn page_after<T>(
        &self,
        kind: CategoryKind,
        cols: (&str, usize),
        q: (&str, Option<&str>, Option<&str>, usize),
        opts: PageOpts,
        allowed_categories: Option<&[String]>,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<CursorPage<T>> {
        self.page_after_locked(kind, cols, q, opts, allowed_categories, false, map)
    }

    /// Como `page_after`, com `allow_locked` (sessão já liberada pelo PIN: categorias bloqueadas entram).
    #[allow(clippy::too_many_arguments)]
    fn page_after_locked<T>(
        &self,
        kind: CategoryKind,
        cols: (&str, usize),
        (source_id, category, after, limit): (&str, Option<&str>, Option<&str>, usize),
        opts: PageOpts,
        allowed_categories: Option<&[String]>,
        allow_locked: bool,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<CursorPage<T>> {
        let cur = after
            .filter(|a| !a.is_empty())
            .map(|a| {
                Cursor::decode(a)
                    .ok_or_else(|| StoreError::Invalid(format!("cursor inválido: {a}")))
            })
            .transpose()?;
        let (items, last) = self.page(
            kind,
            cols,
            source_id,
            category,
            Start::After(cur.as_ref()),
            limit,
            allow_locked,
            opts,
            allowed_categories,
            map,
        )?;
        let next = if items.len() >= limit.max(1) {
            last.map(|c| c.encode())
        } else {
            None
        };
        Ok(CursorPage { items, next })
    }

    /// Canais ao vivo depois do cursor `after` (ver [`Cursor`]), na ordem do provedor.
    pub fn channels_page_after(
        &self,
        source_id: &str,
        category: Option<&str>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<CursorPage<Channel>> {
        self.page_after(
            CategoryKind::Live,
            (CHANNEL_COLS, CHANNEL_NCOLS),
            (source_id, category, after, limit),
            PageOpts::default(),
            None,
            channel_from_row,
        )
    }

    /// Filmes depois do cursor `after`, com ordem por nota e/ou nota mínima opcionais.
    pub fn vod_page_after(
        &self,
        source_id: &str,
        category: Option<&str>,
        after: Option<&str>,
        limit: usize,
        opts: PageOpts,
    ) -> Result<CursorPage<Vod>> {
        self.page_after(
            CategoryKind::Vod,
            (VOD_COLS, VOD_NCOLS),
            (source_id, category, after, limit),
            opts,
            None,
            vod_from_row,
        )
    }

    /// Séries depois do cursor `after`, com ordem por nota e/ou nota mínima opcionais.
    pub fn series_page_after(
        &self,
        source_id: &str,
        category: Option<&str>,
        after: Option<&str>,
        limit: usize,
        opts: PageOpts,
    ) -> Result<CursorPage<Series>> {
        self.page_after(
            CategoryKind::Series,
            (SERIES_COLS, SERIES_NCOLS),
            (source_id, category, after, limit),
            opts,
            None,
            series_from_row,
        )
    }

    pub(crate) fn profile_categories(&self, profile_id: i64, source_id: &str, kind: CategoryKind) -> Result<Option<Vec<String>>> {
        let policy = self.child_policy(profile_id)?;
        Ok(policy.child.then(|| policy.allowed.into_iter().filter(|g| g.source_id == source_id && g.kind == kind).map(|g| g.category_id).collect()))
    }

    pub fn channels_page_after_for_profile(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&str>, limit: usize) -> Result<CursorPage<Channel>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Live)?;
        self.page_after(CategoryKind::Live, (CHANNEL_COLS, CHANNEL_NCOLS), (source_id, category, after, limit), PageOpts::default(), allowed.as_deref(), channel_from_row)
    }

    /// Como `channels_page_for_profile`, liberando categorias bloqueadas quando a sessão já foi desbloqueada pelo PIN.
    #[allow(clippy::too_many_arguments)]
    pub fn channels_page_for_profile_ex(&self, profile_id: i64, source_id: &str, category: Option<&str>, offset: usize, limit: usize, allow_locked: bool) -> Result<Vec<Channel>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Live)?;
        Ok(self.page(CategoryKind::Live, (CHANNEL_COLS, CHANNEL_NCOLS), source_id, category, Start::Offset(offset), limit, allow_locked, PageOpts::default(), allowed.as_deref(), channel_from_row)?.0)
    }

    pub fn channels_page_for_profile(&self, profile_id: i64, source_id: &str, category: Option<&str>, offset: usize, limit: usize) -> Result<Vec<Channel>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Live)?;
        Ok(self.page(CategoryKind::Live, (CHANNEL_COLS, CHANNEL_NCOLS), source_id, category, Start::Offset(offset), limit, false, PageOpts::default(), allowed.as_deref(), channel_from_row)?.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn vod_page_after_for_profile(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&str>, limit: usize, opts: PageOpts) -> Result<CursorPage<Vod>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Vod)?;
        self.page_after(CategoryKind::Vod, (VOD_COLS, VOD_NCOLS), (source_id, category, after, limit), opts, allowed.as_deref(), vod_from_row)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn series_page_after_for_profile(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&str>, limit: usize, opts: PageOpts) -> Result<CursorPage<Series>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Series)?;
        self.page_after(CategoryKind::Series, (SERIES_COLS, SERIES_NCOLS), (source_id, category, after, limit), opts, allowed.as_deref(), series_from_row)
    }

    /// Canais depois do cursor, para o perfil e com `allow_locked` (sessão liberada pelo PIN). Varredura do casco web fino.
    pub fn channels_page_after_for_profile_ex(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&str>, limit: usize, allow_locked: bool) -> Result<CursorPage<Channel>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Live)?;
        self.page_after_locked(CategoryKind::Live, (CHANNEL_COLS, CHANNEL_NCOLS), (source_id, category, after, limit), PageOpts::default(), allowed.as_deref(), allow_locked, channel_from_row)
    }

    /// Filmes depois do cursor, para o perfil e com `allow_locked` (sessão liberada pelo PIN). Varredura do casco web fino.
    #[allow(clippy::too_many_arguments)]
    pub fn vod_page_after_for_profile_ex(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&str>, limit: usize, opts: PageOpts, allow_locked: bool) -> Result<CursorPage<Vod>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Vod)?;
        self.page_after_locked(CategoryKind::Vod, (VOD_COLS, VOD_NCOLS), (source_id, category, after, limit), opts, allowed.as_deref(), allow_locked, vod_from_row)
    }

    /// Séries depois do cursor, para o perfil e com `allow_locked` (sessão liberada pelo PIN). Varredura do casco web fino.
    #[allow(clippy::too_many_arguments)]
    pub fn series_page_after_for_profile_ex(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&str>, limit: usize, opts: PageOpts, allow_locked: bool) -> Result<CursorPage<Series>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Series)?;
        self.page_after_locked(CategoryKind::Series, (SERIES_COLS, SERIES_NCOLS), (source_id, category, after, limit), opts, allowed.as_deref(), allow_locked, series_from_row)
    }

    /// Títulos da geração atual da fonte, na ordem de `position` e depois de `after_position`, sem filtro de
    /// categoria, perfil nem bloqueio: `(position, título, ano)` (canais: nome e sem ano). Só para achar
    /// títulos repetidos (versões) sem decodificar as linhas inteiras.
    pub fn title_scan(&self, source_id: &str, kind: CategoryKind, after_position: i64, limit: usize) -> Result<Vec<(i64, String, Option<i32>)>> {
        let (table, title, year) = match kind {
            CategoryKind::Live => ("channels", "name", "NULL"),
            CategoryKind::Vod => ("vod", "title", "year"),
            CategoryKind::Series => ("series", "title", "NULL"),
        };
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT position, {title}, {year} FROM {table}
             WHERE source_id = ?1 AND generation = (SELECT generation FROM sources WHERE id = ?1) AND position > ?2
             ORDER BY position LIMIT ?3"
        ))?;
        let rows = st.query_map(params![source_id, after_position, limit as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i32>>(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Varre os títulos visíveis de uma consulta (com os mesmos filtros e ordem de `page`), em uma
    /// única leitura contínua e sem expandir prefixos de URL nem alocar linhas completas.
    #[allow(clippy::too_many_arguments)]
    pub fn scan_query_titles(
        &self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        category: Option<&str>,
        opts: PageOpts,
        allow_locked: bool,
        mut f: impl FnMut(i64, &str, Option<i32>),
    ) -> Result<()> {
        if let Some(cat) = category {
            if !allow_locked && self.is_locked(source_id, kind, cat)? {
                return Err(StoreError::Locked);
            }
        }
        let table = table_of(kind);
        let (title_col, year_col) = match kind {
            CategoryKind::Live => ("ch.name", "NULL"),
            CategoryKind::Vod => ("ch.title", "ch.year"),
            CategoryKind::Series => ("ch.title", "NULL"),
        };
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let cat_filter = if category.is_some() { "AND ch.category_id = ?2" } else { "AND (?2 IS NULL)" };
        let (join, rating_filter, order) = rating_sql(kind, opts, 3);
        let mut args: Vec<rusqlite::types::Value> = vec![source_id.to_string().into(), category.map(str::to_string).into()];
        if opts.joined() && kind != CategoryKind::Live {
            args.push(i64::from(opts.min_rating10).into());
        }
        let allowed = self.profile_categories(profile_id, source_id, kind)?;
        let allowed_filter = if let Some(categories) = &allowed {
            args.push(rusqlite::types::Value::Text(serde_json::to_string(categories)?));
            format!("AND ch.category_id IN (SELECT value FROM json_each(?{}))", args.len())
        } else {
            String::new()
        };
        let sql = format!(
            "SELECT ch.position, {title_col}, {year_col} FROM {table} ch {join}
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               {cat_filter}
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND {blocked}))
               {rating_filter}
               {allowed_filter}
             ORDER BY {order}",
            kind_s = cat_kind_str(kind)
        );
        let mut st = self.conn.prepare_cached(&sql)?;
        let mut rows = st.query(rusqlite::params_from_iter(args))?;
        while let Some(r) = rows.next()? {
            let pos = r.get::<_, i64>(0)?;
            let title = r
                .get_ref(1)?
                .as_str()
                .map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e)))?;
            let year = r.get::<_, Option<i32>>(2)?;
            f(pos, title, year);
        }
        Ok(())
    }

    /// Há alguma categoria oculta ou bloqueada (ou só oculta se `allow_locked`) nesta fonte e tipo?
    pub fn has_blocked_categories(&self, source_id: &str, kind: CategoryKind, allow_locked: bool) -> Result<bool> {
        let cond = if allow_locked { "hidden = 1" } else { "(hidden = 1 OR locked = 1)" };
        Ok(self.conn.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM categories WHERE source_id = ?1 AND kind = ?2 AND {cond})"),
            params![source_id, cat_kind_str(kind)],
            |r| r.get::<_, i64>(0),
        )? != 0)
    }

    /// Há filtro de perfil infantil ativo para esta fonte e tipo?
    pub fn is_child_restricted(&self, profile_id: i64, source_id: &str, kind: CategoryKind) -> Result<bool> {
        Ok(self.profile_categories(profile_id, source_id, kind)?.is_some())
    }

    /// Verifica se um índice auxiliar existe no esquema (compatibilidade caso o banco ainda não tenha subido).
    fn has_index(&self, name: &str) -> Result<bool> {
        let mut st = self
            .conn
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)")?;
        Ok(st.query_row([name], |r| r.get::<_, i64>(0))? != 0)
    }

    fn indexed_by(&self, name: &str) -> Result<String> {
        Ok(if self.has_index(name)? {
            format!("INDEXED BY {name}")
        } else {
            String::new()
        })
    }

    /// Há notas do IMDb carregadas para este tipo?
    pub fn has_ratings_of(&self, kind: CategoryKind) -> Result<bool> {
        let rk = match kind {
            CategoryKind::Vod => "m",
            CategoryKind::Series => "s",
            CategoryKind::Live => return Ok(false),
        };
        Ok(self
            .conn
            .query_row("SELECT EXISTS(SELECT 1 FROM imdb_ratings WHERE kind = ?1)", [rk], |r| r.get::<_, i64>(0))?
            != 0)
    }

    /// Todos os `tkey != 0` ordenados da geração, devolvendo `(distintos, repetidos_internos)` pelo índice parcial.
    pub fn distinct_tkeys(&self, source_id: &str, generation: i64, kind: CategoryKind) -> Result<(Vec<i64>, Vec<i64>)> {
        if kind == CategoryKind::Live {
            return Ok((Vec::new(), Vec::new()));
        }
        let table = table_of(kind);
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT tkey FROM {table} WHERE source_id = ?1 AND generation = ?2 AND tkey IS NOT NULL AND tkey != 0 ORDER BY tkey"
        ))?;
        let mut rows = st.query(params![source_id, generation])?;
        let mut unique = Vec::new();
        let mut internal_dups = Vec::new();
        let mut prev: Option<i64> = None;
        let mut pushed_dup = false;
        while let Some(r) = rows.next()? {
            let tk: i64 = r.get(0)?;
            if prev == Some(tk) {
                if !pushed_dup {
                    internal_dups.push(tk);
                    pushed_dup = true;
                }
            } else {
                prev = Some(tk);
                pushed_dup = false;
                unique.push(tk);
            }
        }
        Ok((unique, internal_dups))
    }

    /// Percorre candidatas a duplicatas cujo `tkey` está em `tkeys`, emprestando `title` e `category_id`
    /// direto da linha SQLite (zero alocações de `String` por linha). `tkeys` precisa estar ordenado.
    pub fn visit_dup_candidates<F>(
        &self,
        source_id: &str,
        generation: i64,
        kind: CategoryKind,
        tkeys: &[i64],
        mut on_row: F,
    ) -> Result<()>
    where
        F: FnMut(i64, i64, &str, Option<i32>, Option<&str>, i16) -> bool,
    {
        if kind == CategoryKind::Live || tkeys.is_empty() {
            return Ok(());
        }
        let table = table_of(kind);
        let year_col = if kind == CategoryKind::Vod { "ch.year" } else { "NULL" };
        let rk = if kind == CategoryKind::Vod { 'm' } else { 's' };
        let has_r = self.has_ratings_of(kind)?;
        let (join_r, r10_expr) = if has_r {
            (
                format!("LEFT JOIN imdb_ratings ir ON ir.kind = '{rk}' AND ir.k = ch.rkey"),
                "COALESCE(ir.rating10, -1)",
            )
        } else {
            (String::new(), "-1")
        };
        let emit_row = |r: &Row<'_>, on_row: &mut F, filter: bool| -> Result<bool> {
            let tk: i64 = r.get(0)?;
            if filter && tkeys.binary_search(&tk).is_err() {
                return Ok(true);
            }
            let pos: i64 = r.get(1)?;
            let title = r.get_ref(2)?.as_str().map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e)))?;
            let year: Option<i32> = r.get(3)?;
            let cat = match r.get_ref(4)? {
                rusqlite::types::ValueRef::Null => None,
                v => Some(v.as_str().map_err(|e| rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e)))?),
            };
            let r10 = r.get::<_, i64>(5)? as i16;
            Ok(on_row(tk, pos, title, year, cat, r10))
        };

        if tkeys.len() > 1_500 {
            let mut st = self.conn.prepare_cached(&format!(
                "SELECT ch.tkey, ch.position, ch.title, {year_col}, ch.category_id, ch.rkey
                 FROM {table} ch
                 WHERE ch.source_id = ?1 AND ch.generation = ?2 AND ch.tkey IS NOT NULL AND ch.tkey != 0"
            ))?;
            let mut st_rat = if has_r {
                Some(self.conn.prepare_cached(&format!(
                    "SELECT rating10 FROM imdb_ratings WHERE kind = '{rk}' AND k = ?1"
                ))?)
            } else {
                None
            };
            let mut rows = st.query(params![source_id, generation])?;
            while let Some(r) = rows.next()? {
                let tk: i64 = r.get(0)?;
                if tkeys.binary_search(&tk).is_err() {
                    continue;
                }
                let pos: i64 = r.get(1)?;
                let title = r.get_ref(2)?.as_str().map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e)))?;
                let year: Option<i32> = r.get(3)?;
                let cat = match r.get_ref(4)? {
                    rusqlite::types::ValueRef::Null => None,
                    v => Some(v.as_str().map_err(|e| rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e)))?),
                };
                let r10 = match (&mut st_rat, r.get_ref(5)?) {
                    (Some(sr), rusqlite::types::ValueRef::Text(bytes)) if !bytes.is_empty() => {
                        let k = std::str::from_utf8(bytes).map_err(|e| rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e)))?;
                        sr.query_row([k], |rr| rr.get::<_, i64>(0)).optional()?.unwrap_or(-1) as i16
                    }
                    _ => -1,
                };
                if !on_row(tk, pos, title, year, cat, r10) {
                    return Ok(());
                }
            }
            return Ok(());
        }
        for chunk in tkeys.chunks(500) {
            let placeholders: String = (0..chunk.len()).map(|i| format!("?{}", i + 3)).collect::<Vec<_>>().join(",");
            let sql = format!(
                "SELECT ch.tkey, ch.position, ch.title, {year_col}, ch.category_id, {r10_expr}
                 FROM {table} ch {join_r}
                 WHERE ch.source_id = ?1 AND ch.generation = ?2 AND ch.tkey IS NOT NULL AND ch.tkey != 0
                   AND ch.tkey IN ({placeholders})"
            );
            let mut args: Vec<rusqlite::types::Value> = vec![source_id.to_string().into(), generation.into()];
            args.extend(chunk.iter().map(|&k| k.into()));
            let mut st = self.conn.prepare(&sql)?;
            let mut rows = st.query(rusqlite::params_from_iter(args))?;
            while let Some(r) = rows.next()? {
                if !emit_row(r, &mut on_row, false)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Há alguma linha gravada atualmente em `web_dups`?
    pub fn has_any_web_dups(&self) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM web_dups)", [], |r| r.get::<_, i64>(0))? != 0)
    }

    /// Lista os escopos distintos atualmente persistidos em `web_dups`.
    pub fn distinct_web_dups_scopes(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT DISTINCT scope FROM web_dups")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Insere um lote curto de duplicatas em `web_dups` para `scope`, mantendo a trava de escrita breve.
    pub fn insert_web_dups_batch(&mut self, scope: &str, rows: &[WebDupInsert<'_>]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut st = tx.prepare_cached(
                "INSERT OR REPLACE INTO web_dups
                 (scope, kind, source_id, position, same_cat, category_id, self_r10, prev_max_r10, cat_prev_max_r10)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for r in rows {
                st.execute(params![
                    scope,
                    cat_kind_str(r.kind),
                    r.source_id,
                    r.position,
                    i64::from(r.same_cat),
                    r.category_id,
                    i64::from(r.self_r10),
                    i64::from(r.prev_max_r10),
                    i64::from(r.cat_prev_max_r10),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Apaga até `limit` linhas obsoletas de `web_dups` cujo `scope` não está em `keep_scopes`,
    /// lendo antes da transação para liberar o escritor entre lotes. Devolve `true` ao zerar.
    pub fn delete_stale_web_dups_step(&mut self, keep_scopes: &[&str], limit: usize) -> Result<bool> {
        let lim = limit.max(1) as i64;
        let batch: Vec<(String, String, String, i64)> = if keep_scopes.is_empty() {
            let mut st = self.conn.prepare_cached(
                "SELECT scope, kind, source_id, position FROM web_dups LIMIT ?1",
            )?;
            let rows = st.query_map([lim], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        } else {
            let placeholders: String = (0..keep_scopes.len()).map(|i| format!("?{}", i + 2)).collect::<Vec<_>>().join(",");
            let sql = format!(
                "SELECT scope, kind, source_id, position FROM web_dups WHERE scope NOT IN ({placeholders}) LIMIT ?1"
            );
            let mut args: Vec<rusqlite::types::Value> = vec![lim.into()];
            args.extend(keep_scopes.iter().map(|s| (*s).to_string().into()));
            let mut st = self.conn.prepare(&sql)?;
            let rows = st.query_map(rusqlite::params_from_iter(args), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if batch.is_empty() {
            return Ok(true);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut del = tx.prepare_cached(
                "DELETE FROM web_dups WHERE scope = ?1 AND kind = ?2 AND source_id = ?3 AND position = ?4",
            )?;
            for (scope, kind, src, pos) in &batch {
                del.execute(params![scope, kind, src, pos])?;
            }
        }
        tx.commit()?;
        Ok(false)
    }

    /// Apaga até `limit` linhas de um escopo específico de `web_dups` (ex.: lote cancelado).
    pub fn delete_web_dups_scope_step(&mut self, scope: &str, limit: usize) -> Result<bool> {
        let lim = limit.max(1) as i64;
        let batch: Vec<(String, String, i64)> = {
            let mut st = self.conn.prepare_cached(
                "SELECT kind, source_id, position FROM web_dups WHERE scope = ?1 LIMIT ?2",
            )?;
            let rows = st.query_map(params![scope, lim], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if batch.is_empty() {
            return Ok(true);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut del = tx.prepare_cached(
                "DELETE FROM web_dups WHERE scope = ?1 AND kind = ?2 AND source_id = ?3 AND position = ?4",
            )?;
            for (kind, src, pos) in &batch {
                del.execute(params![scope, kind, src, pos])?;
            }
        }
        tx.commit()?;
        Ok(false)
    }

    /// Conta quantas duplicatas pré-calculadas em `web_dups` passam na nota mínima (`min_rating10 > 0`)
    /// e também tinham uma cópia anterior visível passando na mesma nota mínima.
    pub fn count_web_dups_min_rating(
        &self,
        scope: &str,
        kind: CategoryKind,
        source_id: &str,
        category: Option<&str>,
        same_cat_only: bool,
        min_rating10: u16,
    ) -> Result<usize> {
        if kind == CategoryKind::Live {
            return Ok(0);
        }
        let cat_cond = if category.is_some() { "AND d.category_id = ?4" } else { "AND (?4 IS NULL)" };
        let sc = if same_cat_only { "AND d.same_cat = 1" } else { "" };
        let prev_col = if same_cat_only { "d.cat_prev_max_r10" } else { "d.prev_max_r10" };
        let sql = format!(
            "SELECT COUNT(*) FROM web_dups d
             WHERE d.scope = ?1 AND d.kind = ?2 AND d.source_id = ?3
               {cat_cond} {sc}
               AND d.self_r10 >= ?5 AND {prev_col} >= ?5"
        );
        let n: i64 = self.conn.query_row(
            &sql,
            params![scope, cat_kind_str(kind), source_id, category, i64::from(min_rating10)],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Página de canais multi-fonte por cursor (com filtro de categorias bloqueadas entre listas).
    #[allow(clippy::too_many_arguments)]
    pub fn channels_page_multi(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<(Vec<Channel>, Option<Cursor>)> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Live)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped(Some(profile_id), CategoryKind::Live, (CHANNEL_COLS, CHANNEL_NCOLS), source_id, category, start, limit, allow_locked, PageOpts::default(), allowed.as_deref(), scope, channel_from_row)
    }

    /// Página de filmes multi-fonte por cursor e com marcas `web_dups`.
    #[allow(clippy::too_many_arguments)]
    pub fn vod_page_multi(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<(Vec<Vod>, Option<Cursor>)> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Vod)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped(Some(profile_id), CategoryKind::Vod, (VOD_COLS, VOD_NCOLS), source_id, category, start, limit, allow_locked, opts, allowed.as_deref(), scope, vod_from_row)
    }

    /// Página de filmes multi-fonte por cursor devolvendo o cursor de cada linha (para mesclagem global por nota).
    #[allow(clippy::too_many_arguments)]
    pub fn vod_page_multi_with_cursors(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<Vec<(Vod, Cursor)>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Vod)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped_items(Some(profile_id), CategoryKind::Vod, (VOD_COLS, VOD_NCOLS), source_id, category, start, limit, allow_locked, opts, allowed.as_deref(), scope, vod_from_row)
    }

    /// Página de séries multi-fonte por cursor e com marcas `web_dups`.
    #[allow(clippy::too_many_arguments)]
    pub fn series_page_multi(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<(Vec<Series>, Option<Cursor>)> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Series)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped(Some(profile_id), CategoryKind::Series, (SERIES_COLS, SERIES_NCOLS), source_id, category, start, limit, allow_locked, opts, allowed.as_deref(), scope, series_from_row)
    }

    /// Página de séries multi-fonte por cursor devolvendo o cursor de cada linha (para mesclagem global por nota).
    #[allow(clippy::too_many_arguments)]
    pub fn series_page_multi_with_cursors(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<Vec<(Series, Cursor)>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Series)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped_items(Some(profile_id), CategoryKind::Series, (SERIES_COLS, SERIES_NCOLS), source_id, category, start, limit, allow_locked, opts, allowed.as_deref(), scope, series_from_row)
    }

    /// Total bruto (ou filtrado por B1/nota/dups) sem `NOT EXISTS` por `tkey`.
    #[allow(clippy::too_many_arguments)]
    pub fn count_items_multi(
        &self,
        profile_id: Option<i64>,
        kind: CategoryKind,
        source_id: &str,
        category: Option<&str>,
        opts: PageOpts,
        allow_locked: bool,
        scope: &MultiSourceScope<'_>,
    ) -> Result<usize> {
        let need_join = kind != CategoryKind::Live && opts.min_rating10 > 0;
        if need_join && !self.has_ratings_of(kind)? {
            return Ok(0);
        }
        let has_blocked = self.has_blocked_categories(source_id, kind, allow_locked)?;
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let allowed = profile_id.map(|id| self.profile_categories(id, source_id, kind)).transpose()?.flatten();
        let table = table_of(kind);
        let eff_scope = if allow_locked { MultiSourceScope { extra_locked_categories: &[], ..*scope } } else { scope.clone() };
        let kind_s = cat_kind_str(kind);
        let cat_block = if has_blocked {
            format!(
                "AND (ch.category_id IS NULL OR NOT EXISTS (
                    SELECT 1 FROM categories c
                    WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                      AND c.id = ch.category_id AND {blocked}))"
            )
        } else {
            String::new()
        };

        if need_join {
            let use_idx_join = if category.is_none() && allowed.is_none() {
                true
            } else if let Some(cat) = category {
                let gen = self.generation(source_id)?;
                let cnt: i64 = self.conn.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE source_id = ?1 AND generation = ?2 AND category_id = ?3"),
                    params![source_id, gen, cat],
                    |r| r.get(0),
                )?;
                cnt > 5_000
            } else {
                false
            };
            if use_idx_join {
                let gen = self.generation(source_id)?;
                let rk = if kind == CategoryKind::Vod { 'm' } else { 's' };
                let imdb_idx = self.indexed_by("idx_imdb_ratings_order")?;
                let rkey_idx = self.indexed_by(if kind == CategoryKind::Vod { "idx_vod_rkey" } else { "idx_series_rkey" })?;
                let cat_filter = if category.is_some() { "AND ch.category_id = ?4" } else { "AND (?4 IS NULL)" };
                let mut args: Vec<rusqlite::types::Value> = vec![
                    source_id.to_string().into(),
                    gen.into(),
                    i64::from(opts.min_rating10).into(),
                    category.map(str::to_string).into(),
                ];
                let allowed_filter = if let Some(categories) = &allowed {
                    args.push(serde_json::to_string(categories)?.into());
                    let idx = args.len();
                    format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
                } else {
                    String::new()
                };
                let extra_sql = self.scope_filter_sql(kind, &eff_scope, &mut args)?;
                let sql = format!(
                    "SELECT COUNT(*) FROM imdb_ratings r {imdb_idx}
                     CROSS JOIN {table} ch {rkey_idx}
                     WHERE r.kind = '{rk}' AND r.rating10 >= ?3
                       AND ch.source_id = ?1 AND ch.generation = ?2 AND ch.rkey = r.k
                       AND ch.rkey IS NOT NULL AND ch.rkey != ''
                       {cat_filter}
                       {cat_block}
                       {allowed_filter}
                       {extra_sql}"
                );
                let n: i64 = self.conn.query_row(&sql, rusqlite::params_from_iter(args), |r| r.get(0))?;
                return Ok(n as usize);
            }
        }

        let cat_filter = if category.is_some() { "AND ch.category_id = ?2" } else { "AND (?2 IS NULL)" };
        let (join, rating_filter, _) = if need_join {
            rating_sql(kind, opts, 3)
        } else {
            (String::new(), String::new(), String::new())
        };
        let mut args: Vec<rusqlite::types::Value> = vec![source_id.to_string().into(), category.map(str::to_string).into()];
        if need_join {
            args.push(i64::from(opts.min_rating10).into());
        }
        let allowed_filter = if let Some(categories) = &allowed {
            args.push(serde_json::to_string(categories)?.into());
            let idx = args.len();
            format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
        } else {
            String::new()
        };
        let extra_sql = self.scope_filter_sql(kind, &eff_scope, &mut args)?;
        let sql = format!(
            "SELECT COUNT(*) FROM {table} ch {join}
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               {cat_filter}
               {cat_block}
               {rating_filter}
               {allowed_filter}
               {extra_sql}"
        );
        let n: i64 = self.conn.query_row(&sql, rusqlite::params_from_iter(args), |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Histograma acumulado de notas IMDb visíveis na fonte (`hist[m]` = total com `rating10 >= m`, para `m` em `0..=100`):
    /// computado em uma única passada em segundo plano para tornar O(1) os filtros `min_rating10` sem categoria.
    pub fn count_ratings_histogram(
        &self,
        profile_id: Option<i64>,
        kind: CategoryKind,
        source_id: &str,
        allow_locked: bool,
        scope: &MultiSourceScope<'_>,
    ) -> Result<[usize; 101]> {
        let mut hist = [0usize; 101];
        if kind == CategoryKind::Live || !self.has_ratings_of(kind)? {
            return Ok(hist);
        }
        let gen = self.generation(source_id)?;
        if gen == 0 {
            return Ok(hist);
        }
        let table = table_of(kind);
        let rk = if kind == CategoryKind::Vod { 'm' } else { 's' };
        let rkey_idx = self.indexed_by(if kind == CategoryKind::Vod { "idx_vod_rkey" } else { "idx_series_rkey" })?;
        let kind_s = cat_kind_str(kind);
        let has_blocked = self.has_blocked_categories(source_id, kind, allow_locked)?;
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let allowed = profile_id.map(|id| self.profile_categories(id, source_id, kind)).transpose()?.flatten();
        let eff_scope = if allow_locked { MultiSourceScope { extra_locked_categories: &[], ..*scope } } else { scope.clone() };
        let mut args: Vec<rusqlite::types::Value> = vec![source_id.to_string().into(), gen.into()];
        let allowed_filter = if let Some(categories) = &allowed {
            args.push(serde_json::to_string(categories)?.into());
            let idx = args.len();
            format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
        } else {
            String::new()
        };
        let extra_sql = self.scope_filter_sql(kind, &eff_scope, &mut args)?;
        let cat_block = if has_blocked {
            format!(
                "AND (ch.category_id IS NULL OR NOT EXISTS (
                    SELECT 1 FROM categories c
                    WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                      AND c.id = ch.category_id AND {blocked}))"
            )
        } else {
            String::new()
        };
        // `ch` dirigido pelo índice de `rkey` lê em ordem alfabética de `rkey`, mantendo quentes as páginas folha de `imdb_ratings`
        let sql = format!(
            "SELECT r.rating10, COUNT(*) FROM {table} ch {rkey_idx}
             CROSS JOIN imdb_ratings r
             WHERE r.kind = '{rk}' AND r.k = ch.rkey
               AND ch.source_id = ?1 AND ch.generation = ?2
               AND ch.rkey IS NOT NULL AND ch.rkey != ''
               {cat_block} {allowed_filter} {extra_sql}
             GROUP BY r.rating10"
        );
        let mut st = self.conn.prepare_cached(&sql)?;
        let mut rows = st.query(rusqlite::params_from_iter(args))?;
        while let Some(r) = rows.next()? {
            let r10 = r.get::<_, i64>(0)?.clamp(0, 100) as usize;
            let c = r.get::<_, i64>(1)?.max(0) as usize;
            hist[r10] += c;
        }
        for i in (0..100).rev() {
            hist[i] += hist[i + 1];
        }
        Ok(hist)
    }

    /// Pares `(source_id, category_id)` bloqueados por PIN neste tipo (todas as fontes).
    pub fn locked_categories_of_kind(&self, kind: CategoryKind) -> Result<Vec<(String, String)>> {
        let mut st = self.conn.prepare_cached("SELECT source_id, id FROM categories WHERE kind = ?1 AND locked = 1")?;
        let rows = st.query_map([cat_kind_str(kind)], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Página de filmes por deslocamento, restrita às categorias liberadas ao perfil infantil.
    #[allow(clippy::too_many_arguments)]
    pub fn vod_page_for_profile(&self, profile_id: i64, source_id: &str, category: Option<&str>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool) -> Result<Vec<Vod>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Vod)?;
        Ok(self.page(CategoryKind::Vod, (VOD_COLS, VOD_NCOLS), source_id, category, Start::Offset(offset), limit, allow_locked, opts, allowed.as_deref(), vod_from_row)?.0)
    }

    /// Página de séries por deslocamento, restrita às categorias liberadas ao perfil infantil.
    #[allow(clippy::too_many_arguments)]
    pub fn series_page_for_profile(&self, profile_id: i64, source_id: &str, category: Option<&str>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool) -> Result<Vec<Series>> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Series)?;
        Ok(self.page(CategoryKind::Series, (SERIES_COLS, SERIES_NCOLS), source_id, category, Start::Offset(offset), limit, allow_locked, opts, allowed.as_deref(), series_from_row)?.0)
    }

    /// Página de canais ao vivo (`offset`/`limit`), na ordem do provedor. Sem `category`,
    /// lista todos, exceto os de categorias ocultas ou bloqueadas. Com uma categoria
    /// bloqueada devolve [`StoreError::Locked`] (use [`Store::channels_page_unlocked`]).
    pub fn channels_page(
        &self,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Channel>> {
        self.page_items(
            CategoryKind::Live,
            (CHANNEL_COLS, CHANNEL_NCOLS),
            (source_id, category, offset, limit),
            false,
            PageOpts::default(),
            channel_from_row,
        )
    }

    /// Como [`Store::channels_page`], mas valida o PIN para liberar categorias bloqueadas.
    pub fn channels_page_unlocked(
        &self,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
        pin: &str,
    ) -> Result<Vec<Channel>> {
        if !self.verify_pin(pin)? {
            return Err(StoreError::WrongPin);
        }
        self.page_items(
            CategoryKind::Live,
            (CHANNEL_COLS, CHANNEL_NCOLS),
            (source_id, category, offset, limit),
            true,
            PageOpts::default(),
            channel_from_row,
        )
    }

    pub fn vod_page(
        &self,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Vod>> {
        self.vod_page_by(source_id, category, offset, limit, PageOpts::default())
    }

    /// Como [`Store::vod_page`], com ordem por nota do IMDb e/ou nota mínima.
    pub fn vod_page_by(
        &self,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
        opts: PageOpts,
    ) -> Result<Vec<Vod>> {
        self.page_items(
            CategoryKind::Vod,
            (VOD_COLS, VOD_NCOLS),
            (source_id, category, offset, limit),
            false,
            opts,
            vod_from_row,
        )
    }

    pub fn series_page(
        &self,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Series>> {
        self.series_page_by(source_id, category, offset, limit, PageOpts::default())
    }

    /// Como [`Store::series_page`], com ordem por nota do IMDb e/ou nota mínima.
    pub fn series_page_by(
        &self,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
        opts: PageOpts,
    ) -> Result<Vec<Series>> {
        self.page_items(
            CategoryKind::Series,
            (SERIES_COLS, SERIES_NCOLS),
            (source_id, category, offset, limit),
            false,
            opts,
            series_from_row,
        )
    }

    /// Total da geração atual incluindo categorias ocultas ou bloqueadas.
    pub fn source_catalog_count(&self, source_id: &str) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM channels WHERE source_id = ?1 AND generation = s.generation) +
                    (SELECT COUNT(*) FROM vod WHERE source_id = ?1 AND generation = s.generation) +
                    (SELECT COUNT(*) FROM series WHERE source_id = ?1 AND generation = s.generation)
             FROM sources s WHERE s.id = ?1", [source_id], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Total de canais visíveis (mesmo filtro de [`Store::channels_page`]).
    pub fn channel_count(&self, source_id: &str, category: Option<&str>) -> Result<usize> {
        self.count_items(CategoryKind::Live, source_id, category, PageOpts::default())
    }

    pub fn vod_count(&self, source_id: &str, category: Option<&str>) -> Result<usize> {
        self.count_items(CategoryKind::Vod, source_id, category, PageOpts::default())
    }

    pub fn series_count(&self, source_id: &str, category: Option<&str>) -> Result<usize> {
        self.count_items(
            CategoryKind::Series,
            source_id,
            category,
            PageOpts::default(),
        )
    }

    /// Total respeitando a nota mínima (a ordem não altera a contagem).
    pub fn vod_count_by(
        &self,
        source_id: &str,
        category: Option<&str>,
        opts: PageOpts,
    ) -> Result<usize> {
        self.count_items(CategoryKind::Vod, source_id, category, opts)
    }

    pub fn series_count_by(
        &self,
        source_id: &str,
        category: Option<&str>,
        opts: PageOpts,
    ) -> Result<usize> {
        self.count_items(CategoryKind::Series, source_id, category, opts)
    }

    fn count_items(
        &self,
        kind: CategoryKind,
        source_id: &str,
        category: Option<&str>,
        opts: PageOpts,
    ) -> Result<usize> {
        self.count_items_for_profile(None, kind, source_id, category, opts)
    }

    /// Itens por categoria da geração atual da fonte (uma consulta só, em vez de uma contagem por categoria).
    /// Itens sem categoria entram sob a chave vazia.
    pub fn category_item_counts(&self, source_id: &str, kind: CategoryKind) -> Result<std::collections::HashMap<String, usize>> {
        let table = table_of(kind);
        let sql = format!(
            "SELECT COALESCE(category_id, ''), COUNT(*) FROM {table}
             WHERE source_id = ?1 AND generation = (SELECT generation FROM sources WHERE id = ?1)
             GROUP BY category_id"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([source_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn count_items_for_profile(&self, profile_id: Option<i64>, kind: CategoryKind, source_id: &str, category: Option<&str>, opts: PageOpts) -> Result<usize> {
        self.count_items_for_profile_ex(profile_id, kind, source_id, category, opts, false)
    }

    /// `allow_locked`: conta também as categorias bloqueadas por PIN (sessão desbloqueada).
    #[allow(clippy::too_many_arguments)]
    pub fn count_items_for_profile_ex(&self, profile_id: Option<i64>, kind: CategoryKind, source_id: &str, category: Option<&str>, opts: PageOpts, allow_locked: bool) -> Result<usize> {
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let allowed = profile_id.map(|id| self.profile_categories(id, source_id, kind)).transpose()?.flatten();
        let table = table_of(kind);
        let cat_filter = if category.is_some() {
            "AND ch.category_id = ?2"
        } else {
            "AND (?2 IS NULL)"
        };
        let (join, rating_filter, _) = rating_sql(kind, opts, 3);
        let joined = opts.joined() && kind != CategoryKind::Live;
        let allowed_filter = if allowed.is_some() { if joined { "AND ch.category_id IN (SELECT value FROM json_each(?4))" } else { "AND ch.category_id IN (SELECT value FROM json_each(?3))" } } else { "" };
        let sql = format!(
            "SELECT COUNT(*) FROM {table} ch {join}
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               {cat_filter}
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND {blocked}))
               {rating_filter} {allowed_filter}",
            kind_s = cat_kind_str(kind)
        );
        let allowed_json = allowed.map(|v| serde_json::to_string(&v)).transpose()?;
        let n: i64 = if joined && allowed_json.is_some() {
            self.conn.query_row(&sql, params![source_id, category, opts.min_rating10, allowed_json], |r| r.get(0))?
        } else if joined {
            self.conn
                .query_row(&sql, params![source_id, category, opts.min_rating10], |r| {
                    r.get(0)
                })?
        } else if allowed_json.is_some() {
            self.conn.query_row(&sql, params![source_id, category, allowed_json], |r| r.get(0))?
        } else {
            self.conn
                .query_row(&sql, params![source_id, category], |r| r.get(0))?
        };
        Ok(n as usize)
    }

    /// Busca um canal da geração atual pela chave natural (`Channel::id`).
    pub fn channel(&self, source_id: &str, id: &str) -> Result<Option<Channel>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {CHANNEL_COLS} FROM channels ch
                     WHERE ch.source_id = ?1 AND ch.id = ?2
                       AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)"
                ),
                params![source_id, id],
                channel_from_row,
            )
            .optional()?)
    }

    /// Episódios de uma série, por temporada e número.
    pub fn episodes(&self, source_id: &str, series_id: &str) -> Result<Vec<Episode>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {EPISODE_COLS} FROM episodes ch
             WHERE ch.source_id = ?1 AND ch.series_id = ?2
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
             ORDER BY ch.season, ch.number"
        ))?;
        let rows = st.query_map(params![source_id, series_id], |r| {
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
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// (id do prefixo, sufixo) de um texto opcional (logo/capa).
fn split_opt<'a>(p: &mut Prefixes, text: Option<&'a str>) -> (i64, Option<&'a str>) {
    match text {
        Some(t) => {
            let (id, suffix) = p.intern(t);
            (id, Some(suffix))
        }
        None => (0, None),
    }
}

/// `Some("")` quando `value` repete `reference` (a leitura restaura o valor); senão `value`.
fn same_as<'a>(value: Option<&'a str>, reference: Option<&str>) -> Option<&'a str> {
    match (value, reference) {
        (Some(""), _) => None,
        (Some(v), Some(r)) if v == r => Some(""),
        _ => value,
    }
}
