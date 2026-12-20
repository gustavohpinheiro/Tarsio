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

/// Filtro adicional de consultas multi-fonte (B1 + dedup SQL via `tkey`, sem varredura em Rust).
#[derive(Debug, Clone, Default)]
pub struct MultiSourceScope<'a> {
    pub prior_sources: &'a [String],
    pub check_self_dups: bool,
    pub extra_locked_categories: &'a [String],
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
        if has_favorites {
            use iptv_core::favorites::{favorite_key, FavoriteKey};
            let mut candidates: HashMap<FavoriteKey, Option<String>> = HashMap::new();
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
                    let changed = tx.execute(
                        "UPDATE OR IGNORE favorites SET item_key = ?1
                         WHERE profile_id = ?2 AND source_id = ?3 AND kind = ?4 AND item_key = ?5",
                        params![nk, profile, source_id, kind, key],
                    )?;
                    rebound += changed;
                    if changed > 0 {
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

    /// Filtro adicional de consultas multi-fonte (B1 + dedup SQL via `tkey`, sem varredura em Rust).
    ///
    /// * `prior_sources`: fontes ligadas anteriores a esta na grade (oculta títulos que já apareceram lá).
    /// * `check_self_dups`: confere repetidos anteriores dentro da própria fonte (só quando `GROUP BY tkey` achou).
    /// * `extra_locked_categories`: ids crus de categorias bloqueadas por PIN em outras fontes (B1).
    pub fn multi_scope_sql<'a>(
        prior_sources: &'a [String],
        check_self_dups: bool,
        extra_locked_categories: &'a [String],
    ) -> MultiSourceScope<'a> {
        MultiSourceScope { prior_sources, check_self_dups, extra_locked_categories }
    }

    #[allow(clippy::too_many_arguments)]
    fn scope_filter_sql(
        &self,
        profile_id: Option<i64>,
        source_id: &str,
        kind: CategoryKind,
        category: Option<&str>,
        allow_locked: bool,
        opts: PageOpts,
        min_param: usize,
        allowed_param: Option<usize>,
        scope: &MultiSourceScope<'_>,
        args: &mut Vec<rusqlite::types::Value>,
    ) -> Result<String> {
        let mut out = String::new();
        let lock_idx = if !allow_locked && !scope.extra_locked_categories.is_empty() {
            args.push(serde_json::to_string(scope.extra_locked_categories)?.into());
            let idx = args.len();
            out.push_str(&format!(
                " AND (ch.category_id IS NULL OR ch.category_id NOT IN (SELECT value FROM json_each(?{idx})))"
            ));
            Some(idx)
        } else {
            None
        };
        if kind == CategoryKind::Live || (scope.prior_sources.is_empty() && !scope.check_self_dups) {
            return Ok(out);
        }
        let table = table_of(kind);
        let kind_s = cat_kind_str(kind);
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let (ch_year, c2_year, rk) = match kind {
            CategoryKind::Vod => ("ch.year", "c2.year", 'm'),
            CategoryKind::Series => ("NULL", "NULL", 's'),
            CategoryKind::Live => return Ok(out),
        };
        let cat_eq = if category.is_some() { " AND c2.category_id = ?2" } else { "" };
        let c2_extra_lock = match lock_idx {
            Some(li) => format!(" AND (c2.category_id IS NULL OR c2.category_id NOT IN (SELECT value FROM json_each(?{li})))"),
            None => String::new(),
        };
        let c2_min_rating = if opts.min_rating10 > 0 {
            format!(" AND EXISTS (SELECT 1 FROM imdb_ratings r2 WHERE r2.kind = '{rk}' AND r2.k = c2.rkey AND r2.rating10 >= ?{min_param})")
        } else {
            String::new()
        };
        let mut parts: Vec<String> = Vec::new();
        if !scope.prior_sources.is_empty() {
            let policy = profile_id.map(|pid| self.child_policy(pid)).transpose()?;
            for p_src in scope.prior_sources {
                let Some(p_gen) = self
                    .conn
                    .query_row("SELECT generation FROM sources WHERE id = ?1", [p_src], |r| r.get::<_, i64>(0))
                    .optional()?
                else {
                    continue;
                };
                let mut c2_child = String::new();
                if let Some(pol) = policy.as_ref().filter(|p| p.child) {
                    let allowed_cats: Vec<&str> = pol
                        .allowed
                        .iter()
                        .filter(|g| g.kind == kind && g.source_id == *p_src)
                        .map(|g| g.category_id.as_str())
                        .collect();
                    if allowed_cats.is_empty() {
                        continue;
                    }
                    args.push(serde_json::to_string(&allowed_cats)?.into());
                    let ci = args.len();
                    c2_child = format!(" AND c2.category_id IN (SELECT value FROM json_each(?{ci}))");
                }
                let p_blocked = self.has_blocked_categories(p_src, kind, allow_locked)?;
                let c2_cat_block = if p_blocked {
                    format!(
                        " AND (c2.category_id IS NULL OR NOT EXISTS (
                            SELECT 1 FROM categories c WHERE c.source_id = c2.source_id AND c.kind = '{kind_s}'
                              AND c.id = c2.category_id AND {blocked}))"
                    )
                } else {
                    String::new()
                };
                args.push(p_src.clone().into());
                let ps_i = args.len();
                args.push(p_gen.into());
                let pg_i = args.len();
                parts.push(format!(
                    "NOT EXISTS (
                        SELECT 1 FROM {table} c2
                        WHERE c2.source_id = ?{ps_i} AND c2.generation = ?{pg_i}
                          AND c2.tkey IS NOT NULL AND c2.tkey != 0
                          AND c2.tkey = ch.tkey
                          AND tkey_same('{kind_s}', ch.title, {ch_year}, c2.title, {c2_year})
                          {cat_eq}
                          {c2_cat_block}
                          {c2_extra_lock}
                          {c2_min_rating}
                          {c2_child}
                    )"
                ));
            }
        }
        if scope.check_self_dups {
            let (c2_rjoin, c2_rwhere, c2_earlier) = if opts.by_rating {
                let rw = if opts.min_rating10 > 0 {
                    format!(" AND COALESCE(r2.rating10, 0) >= ?{min_param}")
                } else {
                    String::new()
                };
                (
                    format!("LEFT JOIN imdb_ratings r2 ON r2.kind = '{rk}' AND r2.k = c2.rkey"),
                    rw,
                    "((r2.rating10 IS NULL), -COALESCE(r2.rating10, 0), -COALESCE(r2.votes, 0), c2.position) < \
                     ((r.rating10 IS NULL), -COALESCE(r.rating10, 0), -COALESCE(r.votes, 0), ch.position)",
                )
            } else {
                (String::new(), c2_min_rating, "c2.position < ch.position")
            };
            let c2_self_child = match allowed_param {
                Some(ai) => format!(" AND c2.category_id IN (SELECT value FROM json_each(?{ai}))"),
                None => String::new(),
            };
            let self_blocked = self.has_blocked_categories(source_id, kind, allow_locked)?;
            let c2_cat_block = if self_blocked {
                format!(
                    " AND (c2.category_id IS NULL OR NOT EXISTS (
                        SELECT 1 FROM categories c WHERE c.source_id = c2.source_id AND c.kind = '{kind_s}'
                          AND c.id = c2.category_id AND {blocked}))"
                )
            } else {
                String::new()
            };
            parts.push(format!(
                "NOT EXISTS (
                    SELECT 1 FROM {table} c2 {c2_rjoin}
                    WHERE c2.source_id = ch.source_id AND c2.generation = ch.generation
                      AND c2.tkey IS NOT NULL AND c2.tkey != 0
                      AND c2.tkey = ch.tkey
                      AND tkey_same('{kind_s}', ch.title, {ch_year}, c2.title, {c2_year})
                      AND {c2_earlier}
                      {cat_eq}
                      {c2_cat_block}
                      {c2_extra_lock}
                      {c2_rwhere}
                      {c2_self_child}
                )"
            ));
        }
        if !parts.is_empty() {
            out.push_str(&format!(
                " AND (ch.tkey IS NULL OR ch.tkey = 0 OR ({}))",
                parts.join(" AND ")
            ));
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
    ) -> Result<(Vec<T>, Option<Cursor>)> {
        if let Some(cat) = category {
            if !allow_locked && (self.is_locked(source_id, kind, cat)? || scope.extra_locked_categories.iter().any(|x| x == cat)) {
                return Err(StoreError::Locked);
            }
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
        let (join, rating_filter, order) = rating_sql(kind, opts, 5);
        let mut args: Vec<rusqlite::types::Value> = vec![
            source_id.to_string().into(),
            category.map(str::to_string).into(),
            (limit as i64).into(),
            0i64.into(),
        ];
        if opts.joined() && kind != CategoryKind::Live {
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
            }
            Start::After(Some(_)) => {
                return Err(StoreError::Invalid(
                    "cursor de outra ordem de listagem".into(),
                ))
            }
        }
        let mut allowed_param = None;
        let allowed_filter = if let Some(categories) = allowed_categories {
            args.push(serde_json::to_string(categories)?.into());
            let idx = args.len();
            allowed_param = Some(idx);
            format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
        } else {
            String::new()
        };
        let extra_sql = self.scope_filter_sql(profile_id, source_id, kind, category, allow_locked, opts, 5, allowed_param, scope, &mut args)?;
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
        let (extra_in, extra_out) = if by_rating {
            (
                ", (r.rating10 IS NULL) AS k1, -COALESCE(r.rating10, 0) AS k2, -COALESCE(r.votes, 0) AS k3",
                ", ch.position, ch.k1, ch.k2, ch.k3",
            )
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
        let mut last = None;
        for row in rows {
            let (item, cur) = row?;
            items.push(item);
            last = Some(cur);
        }
        Ok((items, last))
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

    /// Há chaves `tkey` repetidas dentro desta geração da fonte (`GROUP BY tkey HAVING COUNT(*) > 1`)?
    pub fn source_has_internal_dups(&self, source_id: &str, generation: i64, kind: CategoryKind) -> Result<bool> {
        if kind == CategoryKind::Live {
            return Ok(false);
        }
        let table = table_of(kind);
        let n: i64 = self.conn.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM {table} WHERE source_id = ?1 AND generation = ?2 AND tkey IS NOT NULL AND tkey != 0 GROUP BY tkey HAVING COUNT(*) > 1)"
            ),
            params![source_id, generation],
            |r| r.get(0),
        )?;
        Ok(n != 0)
    }

    /// Há chaves `tkey` repetidas entre esta fonte e alguma das anteriores (`GROUP BY tkey HAVING COUNT(*) > 1`)?
    pub fn source_has_cross_dups(&self, prior: &[(String, i64)], source_id: &str, generation: i64, kind: CategoryKind) -> Result<bool> {
        if kind == CategoryKind::Live || prior.is_empty() {
            return Ok(false);
        }
        let table = table_of(kind);
        for (p_src, p_gen) in prior {
            let n: i64 = self.conn.query_row(
                &format!(
                    "SELECT EXISTS(
                        SELECT 1 FROM (
                            SELECT DISTINCT tkey FROM {table} WHERE source_id = ?1 AND generation = ?2 AND tkey IS NOT NULL AND tkey != 0
                            UNION ALL
                            SELECT DISTINCT tkey FROM {table} WHERE source_id = ?3 AND generation = ?4 AND tkey IS NOT NULL AND tkey != 0
                        ) GROUP BY tkey HAVING COUNT(*) > 1
                    )"
                ),
                params![p_src, p_gen, source_id, generation],
                |r| r.get(0),
            )?;
            if n != 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Página de canais multi-fonte por cursor (com filtro de categorias bloqueadas entre listas).
    #[allow(clippy::too_many_arguments)]
    pub fn channels_page_multi(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<(Vec<Channel>, Option<Cursor>)> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Live)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped(Some(profile_id), CategoryKind::Live, (CHANNEL_COLS, CHANNEL_NCOLS), source_id, category, start, limit, allow_locked, PageOpts::default(), allowed.as_deref(), scope, channel_from_row)
    }

    /// Página de filmes multi-fonte por cursor e com dedup SQL (`NOT EXISTS` de `tkey` visível anterior).
    #[allow(clippy::too_many_arguments)]
    pub fn vod_page_multi(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<(Vec<Vod>, Option<Cursor>)> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Vod)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped(Some(profile_id), CategoryKind::Vod, (VOD_COLS, VOD_NCOLS), source_id, category, start, limit, allow_locked, opts, allowed.as_deref(), scope, vod_from_row)
    }

    /// Página de séries multi-fonte por cursor e com dedup SQL (`NOT EXISTS` de `tkey` visível anterior).
    #[allow(clippy::too_many_arguments)]
    pub fn series_page_multi(&self, profile_id: i64, source_id: &str, category: Option<&str>, after: Option<&Cursor>, offset: usize, limit: usize, opts: PageOpts, allow_locked: bool, scope: &MultiSourceScope<'_>) -> Result<(Vec<Series>, Option<Cursor>)> {
        let allowed = self.profile_categories(profile_id, source_id, CategoryKind::Series)?;
        let start = match after { Some(c) => Start::After(Some(c)), None if offset > 0 => Start::Offset(offset), None => Start::After(None) };
        self.page_scoped(Some(profile_id), CategoryKind::Series, (SERIES_COLS, SERIES_NCOLS), source_id, category, start, limit, allow_locked, opts, allowed.as_deref(), scope, series_from_row)
    }

    /// Total com filtro multi-fonte (B1 + dedup SQL via `tkey`).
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
        let has_blocked = self.has_blocked_categories(source_id, kind, allow_locked)?;
        let blocked = if allow_locked { "c.hidden = 1" } else { "(c.hidden = 1 OR c.locked = 1)" };
        let allowed = profile_id.map(|id| self.profile_categories(id, source_id, kind)).transpose()?.flatten();
        let table = table_of(kind);
        let cat_filter = if category.is_some() { "AND ch.category_id = ?2" } else { "AND (?2 IS NULL)" };
        let need_join = kind != CategoryKind::Live && (opts.min_rating10 > 0 || (opts.by_rating && scope.check_self_dups));
        let (join, rating_filter, _) = if need_join {
            rating_sql(kind, opts, 3)
        } else {
            (String::new(), String::new(), String::new())
        };
        let mut args: Vec<rusqlite::types::Value> = vec![source_id.to_string().into(), category.map(str::to_string).into()];
        if need_join {
            args.push(i64::from(opts.min_rating10).into());
        }
        let mut allowed_param = None;
        let allowed_filter = if let Some(categories) = &allowed {
            args.push(serde_json::to_string(categories)?.into());
            let idx = args.len();
            allowed_param = Some(idx);
            format!("AND ch.category_id IN (SELECT value FROM json_each(?{idx}))")
        } else {
            String::new()
        };
        let extra_sql = self.scope_filter_sql(profile_id, source_id, kind, category, allow_locked, opts, 3, allowed_param, scope, &mut args)?;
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
