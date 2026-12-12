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
    fn joined(self) -> bool {
        self.by_rating || self.min_rating10 > 0
    }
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
        "(r.rating10 IS NULL), r.rating10 DESC, r.votes DESC, ch.position"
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

        // 1) categorias: preserva o estado escolhido pelo usuário.
        type Flags = (Option<String>, bool, bool);
        let mut flags: HashMap<(String, String), Flags> = HashMap::new();
        {
            let mut st = tx.prepare(
                "SELECT kind, id, renamed, hidden, locked FROM categories WHERE source_id = ?1",
            )?;
            let rows = st.query_map([source_id], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                    (
                        r.get(2)?,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, i64>(4)? != 0,
                    ),
                ))
            })?;
            for row in rows {
                let (k, v) = row?;
                flags.insert(k, v);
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
                let (renamed, hidden, locked) = flags
                    .get(&(kind.to_string(), c.id.clone()))
                    .cloned()
                    .unwrap_or((None, false, false));
                n_cat += ins.execute(params![
                    source_id,
                    kind,
                    c.id,
                    c.name,
                    renamed,
                    c.order,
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
                  duration_secs, container, category_id, url, rkey, url_pfx, cover_pfx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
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
                    url_pfx,
                    cover_pfx
                ])?;
            }
        }
        let mut n_series = 0;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO series
                 (source_id, generation, id, position, title, cover, plot, rating, category_id, rkey,
                  cover_pfx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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

        // 3) re-vincula favoritos cuja chave natural sumiu mas cuja chave alternativa existe.
        let mut rebound = 0;
        {
            let favs: Vec<(i64, String, String, String)> = {
                let mut st = tx.prepare(
                    "SELECT profile_id, kind, item_key, alt_key FROM favorites
                     WHERE source_id = ?1 AND alt_key IS NOT NULL AND kind = 'live'",
                )?;
                let rows = st.query_map([source_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for (profile, kind, key, alt) in favs {
                let still_there: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM channels WHERE source_id = ?1 AND generation = ?2 AND id = ?3)",
                    params![source_id, gen, key],
                    |r| r.get(0),
                )?;
                if still_there {
                    continue;
                }
                let new_key: Option<String> = tx
                    .query_row(
                        "SELECT id FROM channels WHERE source_id = ?1 AND generation = ?2 AND tvg_id = ?3
                         ORDER BY position LIMIT 1",
                        params![source_id, gen, alt],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(nk) = new_key {
                    rebound += tx.execute(
                        "UPDATE OR IGNORE favorites SET item_key = ?1
                         WHERE profile_id = ?2 AND source_id = ?3 AND kind = ?4 AND item_key = ?5",
                        params![nk, profile, source_id, kind, key],
                    )?;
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

    // ---------------------------------------------------------------- páginas

    /// Consulta paginada genérica sobre a geração atual da fonte.
    /// Esconde itens de categorias ocultas; categorias bloqueadas só entram com `allow_locked`.
    #[allow(clippy::too_many_arguments)]
    fn page<T>(
        &self,
        kind: CategoryKind,
        cols: &str,
        source_id: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
        allow_locked: bool,
        opts: PageOpts,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        if let Some(cat) = category {
            if !allow_locked && self.is_locked(source_id, kind, cat)? {
                return Err(StoreError::Locked);
            }
        }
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
        let (join, rating_filter, order) = rating_sql(kind, opts, 5);
        // Uma única instrução: o SQLite lê a geração e os itens no mesmo instantâneo.
        let inner = format!(
            "SELECT ch.* FROM {table} ch {join}
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               {cat_filter}
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND {blocked}))
               {rating_filter}
             ORDER BY {order}
             LIMIT ?3 OFFSET ?4",
            kind_s = cat_kind_str(kind)
        );
        let sql = expanded(cols, &inner);
        let mut st = self.conn.prepare_cached(&sql)?;
        let rows = if opts.joined() {
            st.query_map(
                params![
                    source_id,
                    category,
                    limit as i64,
                    offset as i64,
                    opts.min_rating10
                ],
                map,
            )?
        } else {
            st.query_map(
                params![source_id, category, limit as i64, offset as i64],
                map,
            )?
        };
        Ok(rows.collect::<rusqlite::Result<_>>()?)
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
        self.page(
            CategoryKind::Live,
            CHANNEL_COLS,
            source_id,
            category,
            offset,
            limit,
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
        self.page(
            CategoryKind::Live,
            CHANNEL_COLS,
            source_id,
            category,
            offset,
            limit,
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
        self.page(
            CategoryKind::Vod,
            VOD_COLS,
            source_id,
            category,
            offset,
            limit,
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
        self.page(
            CategoryKind::Series,
            SERIES_COLS,
            source_id,
            category,
            offset,
            limit,
            false,
            opts,
            series_from_row,
        )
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
        let table = table_of(kind);
        let cat_filter = if category.is_some() {
            "AND ch.category_id = ?2"
        } else {
            "AND (?2 IS NULL)"
        };
        let (join, rating_filter, _) = rating_sql(kind, opts, 3);
        let sql = format!(
            "SELECT COUNT(*) FROM {table} ch {join}
             WHERE ch.source_id = ?1
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?1)
               {cat_filter}
               AND (ch.category_id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM categories c
                     WHERE c.source_id = ch.source_id AND c.kind = '{kind_s}'
                       AND c.id = ch.category_id AND (c.hidden = 1 OR c.locked = 1)))
               {rating_filter}",
            kind_s = cat_kind_str(kind)
        );
        let n: i64 = if opts.joined() {
            self.conn
                .query_row(&sql, params![source_id, category, opts.min_rating10], |r| {
                    r.get(0)
                })?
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
