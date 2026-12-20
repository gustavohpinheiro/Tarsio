//! Versões do mesmo título no casco web fino (; espelha o `Engine` wasm, ).
//!
//! O catálogo nativo fica no SQLite, uma geração por fonte. Aqui as grades e a busca juntam as fontes
//! ligadas e mostram um objeto só por título (`iptv_core::versions::title_key`), como o wasm:
//!
//! * **Chaves por fonte e geração.** Para cada fonte e tipo (`Vod`/`Series`) guardamos os hashes de 8 bytes
//!   das chaves (por posição e ordenados), válidos enquanto `(generation, last_refresh)` não mudam.
//!   Atualizar uma lista refaz só os hashes dela; `Live` é pulado (sem ano não há `key_hash`).
//! * **Chaves repetidas.** Juntando os hashes das fontes ligadas, só os que aparecem 2+ vezes (`dups`) podem
//!   ter versões. Sem nenhum, nada é varrido e as páginas saem como antes.
//! * **Linhas escondidas.** Com repetidas, uma varredura única contínua (`scan_query_titles`, só `position`,
//!   título e ano, sem decodificar linhas nem expandir prefixos de URL) marca os índices brutos das versões
//!   que não são a primeira (`Hidden`). O hash por posição evita rodar `title_key` fora de `dups`.
//! * **Versão escolhida.** Como no wasm, a versão escolhida do título (`version_choice`) toma o lugar da
//!   primeira, desde que ela passe no filtro da consulta (incluindo categorias ocultas/bloqueadas e id M2).

use std::sync::atomic::Ordering;
use std::sync::Arc;

use iptv_core::model::SourceKind;
use iptv_core::versions::{key_hash, title_key};

use super::*;

type ExactKey = (CategoryKind, String, i32);

pub(super) struct SourceIndex {
    pub generation: i64,
    pub last_refresh: Option<i64>,
    /// `key_hash | 1` por `position` (`0` = sem ano/chave), quando as posições são densas `0..N-1`.
    pub by_pos: Option<Vec<u64>>,
    /// Hashes não-zero ordenados.
    pub sorted: Vec<u64>,
}

type SourceHashes = HashMap<(String, usize), Arc<SourceIndex>>;

/// Linhas por leitura nas varreduras de `title_scan` (dedup por fonte).
const SCAN_PAGE: usize = 4000;
/// Listas agrupadas guardadas (uma por consulta distinta).
const HIDDEN_CACHE: usize = 6;
/// Limite de entradas guardadas no cache de irmãs (`version_siblings`).
const SIBLINGS_CACHE: usize = 512;

fn kix(kind: CategoryKind) -> usize {
    match kind {
        CategoryKind::Live => 0,
        CategoryKind::Vod => 1,
        CategoryKind::Series => 2,
    }
}

type ProgressMap = HashMap<ExactKey, (i64, Option<i64>, i64)>;

/// Estado guardado entre chamadas (campo `web_versions` do motor).
#[derive(Default)]
pub(crate) struct VersionCache {
    /// Hashes das chaves de cada fonte e tipo, com `(generation, last_refresh)` a que valem.
    sources: SourceHashes,
    /// Hashes repetidos entre as fontes ligadas, por tipo, com a assinatura (fontes + gerações) a que valem.
    dups: [Option<(String, Arc<HashSet<u64>>)>; 3],
    /// Linhas escondidas por consulta (mais recente por último).
    hidden: Vec<(String, Arc<Hidden>)>,
    /// Cache de `version_siblings` por `(pid, signature, access_revision)`.
    siblings_key: (i64, String, u64),
    siblings: HashMap<String, Vec<String>>,
    /// Progresso de filmes por `ExactKey`, válido enquanto `(pid, progress_revision, signature, access_revision)` não muda.
    progress_key: (i64, u64, String, u64),
    progress_by_key: ProgressMap,
    /// Quantas varreduras de títulos de uma fonte já rodaram (a que a geração não mudou não conta; para teste e medição).
    pub scans: u64,
}

/// Linhas brutas de uma consulta que são versões repetidas (não a primeira) de um título.
pub(super) struct Hidden {
    pub raw_total: usize,
    /// Índices brutos (na ordem fonte a fonte da consulta), crescentes.
    rows: Vec<u32>,
}

impl Hidden {
    pub fn none(raw_total: usize) -> Self {
        Self { raw_total, rows: Vec::new() }
    }

    /// Linhas visíveis (sem as escondidas).
    pub fn visible(&self) -> usize {
        self.raw_total.saturating_sub(self.rows.len())
    }

    pub fn contains(&self, raw: usize) -> bool {
        u32::try_from(raw).is_ok_and(|r| self.rows.binary_search(&r).is_ok())
    }

    /// Faixa bruta `(início, quantidade)` que cobre `limit` linhas visíveis a partir da visível `offset`.
    pub fn window(&self, offset: usize, limit: usize) -> (usize, usize) {
        let mut start = offset;
        let mut j = 0;
        while j < self.rows.len() && self.rows[j] as usize <= start {
            start += 1;
            j += 1;
        }
        let mut end = start;
        let mut need = limit;
        while need > 0 && end < self.raw_total {
            if j < self.rows.len() && self.rows[j] as usize == end {
                j += 1;
            } else {
                need -= 1;
            }
            end += 1;
        }
        (start, end - start)
    }
}

/// O que a consulta filtra (igual para todas as fontes).
pub(super) struct Scope {
    pub pid: i64,
    pub category: Option<String>,
    pub opts: PageOpts,
    /// Categorias bloqueadas por PIN entram (sessão liberada).
    pub lk: bool,
    pub ratings_rev: u64,
}

fn exact_key(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<ExactKey> {
    title_key(kind, title, year)
}

/// Id de categoria exposto à página: Xtream usa `{source}:{raw}` (como o wasm, evita colisão entre provedores);
/// M3U mantém o nome cru para juntar grupos iguais entre listas.
pub(super) fn web_cat_id(source: &str, kind: SourceKind, raw: &str) -> String {
    if kind == SourceKind::Xtream {
        format!("{source}:{raw}")
    } else {
        raw.to_string()
    }
}

/// Id cru da categoria para uma fonte específica a partir do id exposto à página (`None` se não pertence à fonte).
pub(super) fn raw_cat_for_source<'a>(
    sources: &[(String, SourceKind)],
    src: &str,
    kind: SourceKind,
    web_cat: &'a str,
) -> Option<&'a str> {
    if kind == SourceKind::Xtream {
        web_cat.strip_prefix(src).and_then(|rest| rest.strip_prefix(':'))
    } else if sources.iter().any(|(sid, sk)| {
        *sk == SourceKind::Xtream && web_cat.starts_with(sid.as_str()) && web_cat.as_bytes().get(sid.len()) == Some(&b':')
    }) {
        None
    } else {
        Some(web_cat)
    }
}

/// Codifica o id qualificado pela fonte quando o mesmo id M3U aparece em mais de uma lista.
pub(super) fn encode_source_id(source: &str, raw_id: &str) -> String {
    format!("vsrc:{}:{source}:{raw_id}", source.len())
}

/// Decodifica `(Some(source_id), raw_id)` de um id qualificado, ou `(None, id)` se for id comum.
pub(super) fn decode_source_id(id: &str) -> (Option<&str>, &str) {
    let Some(rest) = id.strip_prefix("vsrc:") else {
        return (None, id);
    };
    let Some((len_s, tail)) = rest.split_once(':') else {
        return (None, id);
    };
    let Ok(len) = len_s.parse::<usize>() else {
        return (None, id);
    };
    if !tail.is_char_boundary(len) || tail.as_bytes().get(len) != Some(&b':') {
        return (None, id);
    }
    (Some(&tail[..len]), &tail[len + 1..])
}

impl Engine {
    /// Limpa caches derivados da fachada web (contagens, totais, dedup, irmãs).
    pub(crate) fn forget_web_caches(&self) {
        super::forget_counts();
        let mut cache = lock(&self.web_versions);
        cache.dups = [None, None, None];
        cache.hidden.clear();
        cache.siblings.clear();
        cache.progress_key = Default::default();
        cache.progress_by_key.clear();
    }

    /// Limpa também os hashes guardados de uma fonte removida (evita reuso se for readicionada com geração 1).
    pub(crate) fn forget_web_source(&self, source_id: &str) {
        super::forget_counts();
        let mut cache = lock(&self.web_versions);
        cache.sources.retain(|(s, _), _| s != source_id);
        cache.dups = [None, None, None];
        cache.hidden.clear();
        cache.siblings.clear();
        cache.progress_key = Default::default();
        cache.progress_by_key.clear();
    }

    /// Fontes ligadas com seus tipos, a ativa primeiro (a ordem do núcleo no resto).
    pub(super) fn web_sources_with_kind(&self) -> Vec<(String, SourceKind)> {
        let selection = self.rt.read(|st| st.source_selection()).ok();
        let mut sources: Vec<(String, SourceKind)> = self
            .rt
            .snapshot()
            .sources
            .iter()
            .filter(|s| selection.as_ref().is_none_or(|sel| sel.enabled(&s.id)))
            .map(|s| (s.id.clone(), s.kind))
            .collect();
        if let Ok(active) = self.active_source() {
            if let Some(i) = sources.iter().position(|(s, _)| *s == active) {
                let a = sources.remove(i);
                sources.insert(0, a);
            }
        }
        sources
    }

    /// Fontes ligadas, a ativa primeiro.
    pub(super) fn web_sources(&self) -> Vec<String> {
        self.web_sources_with_kind().into_iter().map(|(s, _)| s).collect()
    }

    /// Mapa `source_id -> SourceKind` das fontes cadastradas.
    pub(super) fn web_source_kinds(&self) -> HashMap<String, SourceKind> {
        self.rt.snapshot().sources.iter().map(|s| (s.id.clone(), s.kind)).collect()
    }

    /// Conjunto de `web_cat_id` bloqueados por PIN em qualquer fonte ligada (garante bloqueio uniforme entre listas).
    pub(super) fn web_locked_set(&self, sources: &[(String, SourceKind)], ck: CategoryKind) -> HashSet<String> {
        let kinds: HashMap<&str, SourceKind> = sources.iter().map(|(id, k)| (id.as_str(), *k)).collect();
        self.rt
            .read(|st| st.locked_categories_of_kind(ck))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(src, raw)| kinds.get(src.as_str()).map(|sk| web_cat_id(&src, *sk, &raw)))
            .collect()
    }

    /// Fontes e gerações atuais: muda quando uma lista é atualizada, ligada, desligada ou removida.
    pub(super) fn web_signature(&self, sources: &[String]) -> String {
        self.rt.read(|st| {
            sources
                .iter()
                .map(|s| format!("{s}:{}:{}", st.generation(s).unwrap_or(0), st.last_refresh(s).ok().flatten().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join(";")
        })
    }

    /// Se o mesmo id bruto existir em alguma fonte anterior na lista `sources`, devolve o id qualificado `vsrc:...`.
    pub(super) fn web_disambiguated_id(&self, st: &Store, sources: &[String], m: &MediaItem) -> String {
        if m.kind == MediaKind::Episode || sources.len() <= 1 {
            return m.id.clone();
        }
        let Some(pos) = sources.iter().position(|s| *s == m.source_id) else {
            return m.id.clone();
        };
        if pos == 0 {
            return m.id.clone();
        }
        let exists_earlier = sources[..pos].iter().any(|earlier| match m.kind {
            MediaKind::Live => st.channel(earlier, &m.id).ok().flatten().is_some(),
            MediaKind::Movie => st.vod(earlier, &m.id).ok().flatten().is_some(),
            MediaKind::Series => st.series(earlier, &m.id).ok().flatten().is_some(),
            MediaKind::Episode => false,
        });
        if exists_earlier { encode_source_id(&m.source_id, &m.id) } else { m.id.clone() }
    }

    /// Hashes das chaves da fonte; refeitos só se `(generation, last_refresh)` mudou. `Live` retorna vazio (sem ano).
    fn web_source_hashes(&self, source: &str, kind: CategoryKind) -> Result<Arc<SourceIndex>, String> {
        if kind == CategoryKind::Live {
            return Ok(Arc::new(SourceIndex { generation: 0, last_refresh: None, by_pos: None, sorted: Vec::new() }));
        }
        let (generation, last_refresh) = self
            .rt
            .read(|st| Ok::<_, iptv_store::StoreError>((st.generation(source)?, st.last_refresh(source)?)))
            .map_err(|e| e.to_string())?;
        let slot = (source.to_string(), kix(kind));
        if let Some(idx) = lock(&self.web_versions).sources.get(&slot) {
            if idx.generation == generation && idx.last_refresh == last_refresh {
                return Ok(idx.clone());
            }
        }
        let mut by_pos = Vec::new();
        let mut sorted = Vec::new();
        let mut dense = true;
        let mut after = -1i64;
        lock(&self.web_versions).scans += 1;
        loop {
            let rows = self.rt.read(|st| st.title_scan(source, kind, after, SCAN_PAGE)).map_err(|e| e.to_string())?;
            let Some(last) = rows.last() else { break };
            after = last.0;
            for (pos, title, year) in &rows {
                let h = key_hash(kind, title, *year).map(|x| x | 1).unwrap_or(0);
                if h != 0 {
                    sorted.push(h);
                }
                if dense {
                    if *pos >= 0 && (*pos as usize) == by_pos.len() {
                        by_pos.push(h);
                    } else {
                        dense = false;
                        by_pos = Vec::new();
                    }
                }
            }
            if rows.len() < SCAN_PAGE {
                break;
            }
        }
        sorted.sort_unstable();
        let idx = Arc::new(SourceIndex {
            generation,
            last_refresh,
            by_pos: dense.then_some(by_pos),
            sorted,
        });
        lock(&self.web_versions).sources.insert(slot, idx.clone());
        Ok(idx)
    }

    /// Hashes de chave que aparecem 2+ vezes entre as fontes ligadas (só esses podem ter versões).
    fn web_dups(&self, kind: CategoryKind, sources: &[String], signature: &str) -> Result<Arc<HashSet<u64>>, String> {
        if kind == CategoryKind::Live {
            return Ok(Arc::new(HashSet::new()));
        }
        if let Some((sig, dups)) = &lock(&self.web_versions).dups[kix(kind)] {
            if sig == signature {
                return Ok(dups.clone());
            }
        }
        let mut all: Vec<u64> = Vec::new();
        for source in sources {
            all.extend_from_slice(&self.web_source_hashes(source, kind)?.sorted);
        }
        all.sort_unstable();
        let dups: HashSet<u64> = all.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0]).collect();
        let dups = Arc::new(dups);
        let existing: HashSet<String> = self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        let mut cache = lock(&self.web_versions);
        // fontes removidas não ficam ocupando memória; desligadas ficam (ligar de novo é instantâneo)
        cache.sources.retain(|(s, _), _| existing.contains(s));
        cache.dups[kix(kind)] = Some((signature.to_string(), dups.clone()));
        Ok(dups)
    }

    /// Há alguma chave repetida entre as fontes ligadas neste tipo?
    pub(super) fn web_has_versions(&self, kind: CategoryKind, sources: &[String], signature: &str) -> bool {
        kind != CategoryKind::Live && self.web_dups(kind, sources, signature).is_ok_and(|d| !d.is_empty())
    }

    /// Linhas da consulta que são versões repetidas, na ordem fonte a fonte (a primeira de cada título fica).
    pub(super) fn web_hidden(
        &self,
        kind: MediaKind,
        sc: &Scope,
        sources_kind: &[(String, SourceKind)],
        counts: &[usize],
        signature: &str,
    ) -> Result<Arc<Hidden>, String> {
        if kind == MediaKind::Live {
            return Ok(Arc::new(Hidden::none(counts.iter().sum())));
        }
        let ck = kind.store_kind();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let dups = self.web_dups(ck, &sources, signature)?;
        if dups.is_empty() {
            return Ok(Arc::new(Hidden::none(counts.iter().sum())));
        }
        let rrev = if sc.opts.joined() { sc.ratings_rev } else { 0 };
        let key = format!(
            "{ck:?}|{}|{}|{}|{}|{}|{}|{rrev}|{signature}",
            sc.category.as_deref().unwrap_or_default(),
            sc.opts.by_rating,
            sc.opts.min_rating10,
            sc.pid,
            self.access_revision(),
            sc.lk
        );
        {
            let mut cache = lock(&self.web_versions);
            if let Some(i) = cache.hidden.iter().position(|(k, _)| *k == key) {
                let entry = cache.hidden.remove(i);
                let hit = entry.1.clone();
                cache.hidden.push(entry);
                return Ok(hit);
            }
        }
        let mut seen: HashSet<ExactKey> = HashSet::new();
        let mut rows: Vec<u32> = Vec::new();
        let mut index = 0usize;
        for (source, sk) in sources_kind {
            let raw_cat = match sc.category.as_deref() {
                Some(wc) => match raw_cat_for_source(sources_kind, source, *sk, wc) {
                    Some(raw) => Some(raw),
                    None => continue,
                },
                None => None,
            };
            let idx = self.web_source_hashes(source, ck)?;
            self.rt
                .read(|st| {
                    st.scan_query_titles(sc.pid, source, ck, raw_cat, sc.opts, sc.lk, |pos, title, year| {
                        let candidate = match &idx.by_pos {
                            Some(bp) => match bp.get(pos as usize).copied() {
                                Some(0) => false,
                                Some(h) => dups.contains(&h),
                                None => key_hash(ck, title, year).is_some_and(|h| dups.contains(&(h | 1))),
                            },
                            None => key_hash(ck, title, year).is_some_and(|h| dups.contains(&(h | 1))),
                        };
                        if candidate {
                            if let Some(k) = exact_key(ck, title, year) {
                                if !seen.insert(k) {
                                    rows.push(index as u32);
                                }
                            }
                        }
                        index += 1;
                    })
                })
                .map_err(|e| e.to_string())?;
        }
        let hidden = Arc::new(Hidden { raw_total: index, rows });
        let mut cache = lock(&self.web_versions);
        cache.hidden.push((key, hidden.clone()));
        if cache.hidden.len() > HIDDEN_CACHE {
            cache.hidden.remove(0);
        }
        Ok(hidden)
    }

    /// Um item pelo id, na fonte indicada, com favorito e nota (sem progresso).
    pub(super) fn web_media(st: &Store, pid: i64, kind: MediaKind, source: &str, id: &str) -> Option<MediaItem> {
        let fav = |k| st.is_favorite(pid, source, k, id).unwrap_or(false);
        match kind {
            MediaKind::Live => st.channel(source, id).ok().flatten().map(|c| MediaItem::from_channel(c, fav(CategoryKind::Live))),
            MediaKind::Movie => st.vod(source, id).ok().flatten().map(|v| with_imdb(st, MediaItem::from_vod(v, fav(CategoryKind::Vod), 0))),
            MediaKind::Series => st.series(source, id).ok().flatten().map(|s| with_imdb(st, MediaItem::from_series(s, fav(CategoryKind::Series)))),
            MediaKind::Episode => None,
        }
    }

    /// Troca cada item pela versão escolhida do título, se houver e se ela passar no filtro da consulta
    /// (mesma regra do wasm: mesmo tipo, mesma chave, visível e, com categoria, na mesma categoria).
    pub(super) fn web_prefer(
        &self,
        items: Vec<MediaItem>,
        kind: MediaKind,
        category: Option<&str>,
        sources_kind: &[(String, SourceKind)],
        signature: &str,
    ) -> Vec<MediaItem> {
        let ck = kind.store_kind();
        if items.is_empty() || kind == MediaKind::Episode || !self.web_has_versions(ck, &sources_kind.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>(), signature) {
            return items;
        }
        let pid = self.profile_id();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let locked_set = if self.web_session_unlocked() { HashSet::new() } else { self.web_locked_set(sources_kind, ck) };
        items
            .into_iter()
            .map(|m| {
                let Some(key) = exact_key(ck, &m.title, m.year) else { return m };
                match self.web_chosen(pid, kind, &key, category, &sources, sources_kind, &locked_set) {
                    Some(chosen) if !(chosen.source_id == m.source_id && chosen.id == m.id) => chosen,
                    _ => m,
                }
            })
            .collect()
    }

    /// A versão escolhida do título, se ainda existir, estiver visível e passar no filtro.
    #[allow(clippy::too_many_arguments)]
    fn web_chosen(
        &self,
        pid: i64,
        kind: MediaKind,
        key: &ExactKey,
        category: Option<&str>,
        sources: &[String],
        sources_kind: &[(String, SourceKind)],
        locked_set: &HashSet<String>,
    ) -> Option<MediaItem> {
        let ck = kind.store_kind();
        let setting = format!("version_choice:{pid}:{}", serde_json::to_string(key).ok()?);
        let (source, id): (String, String) = serde_json::from_str(&self.rt.read(|st| st.get_setting(&setting).ok().flatten())?).ok()?;
        if !sources.contains(&source) {
            return None;
        }
        let chosen = self.rt.read(|st| {
            let m = Self::web_media(st, pid, kind, &source, &id)?;
            if !Self::category_allowed(st, pid, &source, ck, m.category_id.as_deref()) {
                return None;
            }
            Some(m)
        })?;
        let sk = sources_kind.iter().find(|(s, _)| *s == source).map(|(_, k)| *k).unwrap_or(SourceKind::M3uUrl);
        let chosen_web_cat = chosen.category_id.as_deref().map(|c| web_cat_id(&source, sk, c));
        if !self.web_session_unlocked()
            && (!self.web_category_open(&chosen) || chosen_web_cat.as_deref().is_some_and(|wc| locked_set.contains(wc)))
        {
            return None;
        }
        if exact_key(ck, &chosen.title, chosen.year).as_ref() != Some(key) {
            return None;
        }
        if category.is_some_and(|wc| chosen_web_cat.as_deref() != Some(wc)) {
            return None;
        }
        Some(chosen)
    }

    /// Busca nas fontes ligadas: uma lista por fonte (a mais relevante primeiro), intercaladas, sem repetir título e
    /// com a versão escolhida no lugar (como a busca do wasm). Canais, filmes e séries, nessa ordem.
    pub(super) fn web_search(&self, query: &str, limit: u32) -> Result<Vec<(String, MediaItem)>, String> {
        let sources_kind = self.web_sources_with_kind();
        if sources_kind.is_empty() {
            return Err("nenhuma fonte cadastrada".into());
        }
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let lim = (limit as usize).clamp(1, 200);
        let signature = self.web_signature(&sources);
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let unlocked = self.web_session_unlocked();
        let mut out = Vec::new();
        for kind in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
            let ck = kind.store_kind();
            let locked_set = if unlocked { HashSet::new() } else { self.web_locked_set(&sources_kind, ck) };
            let lists: Vec<Vec<MediaItem>> = sources_kind
                .iter()
                .map(|(src, sk)| {
                    self.rt
                        .read(|st| -> Result<Vec<MediaItem>, iptv_store::StoreError> {
                            let fav = self.fav_set(st, src, ck);
                            let mut items: Vec<MediaItem> = match kind {
                                MediaKind::Live => st
                                    .search_channels_for_profile_ex(pid, src, None, query, lim, unlocked)?
                                    .into_iter()
                                    .map(|c| {
                                        let f = fav.contains(&c.id);
                                        MediaItem::from_channel(c, f)
                                    })
                                    .collect(),
                                MediaKind::Movie => st
                                    .search_vod_for_profile_ex(pid, src, None, query, lim, unlocked)?
                                    .into_iter()
                                    .map(|v| {
                                        let f = fav.contains(&v.id);
                                        with_imdb(st, MediaItem::from_vod(v, f, 0))
                                    })
                                    .collect(),
                                _ => st
                                    .search_series_for_profile_ex(pid, src, None, query, lim, unlocked)?
                                    .into_iter()
                                    .map(|s| {
                                        let f = fav.contains(&s.id);
                                        with_imdb(st, MediaItem::from_series(s, f))
                                    })
                                    .collect(),
                            };
                            if !unlocked && !locked_set.is_empty() {
                                items.retain(|m| m.category_id.as_deref().is_none_or(|c| !locked_set.contains(&web_cat_id(src, *sk, c))));
                            }
                            Ok(items)
                        })
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<_, _>>()?;
            // intercala: o 1º de cada fonte, depois o 2º de cada fonte...
            let mut seen: HashSet<ExactKey> = HashSet::new();
            let mut merged = Vec::new();
            'rounds: for round in 0..lim {
                for list in &lists {
                    let Some(m) = list.get(round) else { continue };
                    if kind != MediaKind::Live {
                        if let Some(key) = exact_key(ck, &m.title, m.year) {
                            if !seen.insert(key) {
                                continue;
                            }
                        }
                    }
                    merged.push(m.clone());
                    if merged.len() >= lim {
                        break 'rounds;
                    }
                }
            }
            let preferred = self.web_prefer(merged, kind, None, &sources_kind, &signature);
            self.rt
                .read(|st| {
                    for m in preferred {
                        let web_id = self.web_disambiguated_id(st, &sources, &m);
                        out.push((web_id, m));
                    }
                });
        }
        Ok(out)
    }

    /// Todas as versões visíveis do mesmo título `(web_id, MediaItem)`, incluindo o próprio item.
    /// Quando duas fontes M3U geram o mesmo id, a ocorrência repetida recebe `vsrc:<len>:<fonte>:<id>`.
    pub(super) fn web_versions_of(&self, id: &str) -> Result<Vec<(String, MediaItem)>, String> {
        let Some(m) = self.web_lookup(id).filter(|m| self.web_item_visible(m)) else {
            return Err("item inexistente".into());
        };
        if m.kind == MediaKind::Episode {
            return Ok(vec![(id.to_string(), m)]);
        }
        let allow_locked = self.web_session_unlocked();
        let reference = FavoriteRef { source_id: m.source_id.clone(), kind: m.kind, item_id: m.id.clone() };
        let mut list: Vec<MediaItem> = self
            .versions_ex(reference, allow_locked)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|v| self.web_item_visible(v))
            .collect();
        if !list.iter().any(|v| v.source_id == m.source_id && v.id == m.id) {
            list.insert(0, m);
        }
        let pid = self.profile_id();
        let sources = self.web_sources();
        // ordena na ordem de `sources` (ativa primeiro) para o primeiro id coincidir com `web_lookup`
        list.sort_by_key(|v| sources.iter().position(|s| *s == v.source_id).unwrap_or(usize::MAX));
        self.rt.read(|st| {
            for v in &mut list {
                if let Some(full) = Self::web_media(st, pid, v.kind, &v.source_id, &v.id) {
                    *v = full;
                }
            }
        });
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut out = Vec::with_capacity(list.len());
        for v in list {
            let web_id = if seen_ids.insert(v.id.clone()) {
                v.id.clone()
            } else {
                encode_source_id(&v.source_id, &v.id)
            };
            out.push((web_id, v));
        }
        Ok(out)
    }

    /// Ids das outras versões visíveis do título (sem o próprio), guardados em cache por `(pid, signature, access_revision)`.
    /// Item desconhecido, bloqueado ou com troca de perfil pendente devolve `[]` (como o wasm).
    pub(super) fn web_version_siblings(&self, id: &str) -> Vec<String> {
        if self.rt.pending_profile_id().is_some() {
            return Vec::new();
        }
        let pid = self.profile_id();
        let sources = self.web_sources();
        let signature = self.web_signature(&sources);
        let rev = self.access_revision();
        {
            let cache = lock(&self.web_versions);
            if cache.siblings_key == (pid, signature.clone(), rev) {
                if let Some(hit) = cache.siblings.get(id) {
                    return hit.clone();
                }
            }
        }
        let result: Vec<String> = self
            .web_versions_of(id)
            .map(|list| list.into_iter().map(|(wid, _)| wid).filter(|wid| wid != id).collect())
            .unwrap_or_default();
        let mut cache = lock(&self.web_versions);
        if cache.siblings_key != (pid, signature.clone(), rev) {
            cache.siblings_key = (pid, signature, rev);
            cache.siblings.clear();
        }
        if cache.siblings.len() >= SIBLINGS_CACHE {
            cache.siblings.clear();
        }
        cache.siblings.insert(id.to_string(), result.clone());
        result
    }

    /// Torna a versão a preferida do título (a que abre primeiro).
    pub(super) fn web_choose_version(&self, id: &str) -> Result<(), String> {
        let m = self.web_lookup(id).filter(|m| self.web_item_visible(m)).ok_or("item inexistente")?;
        self.choose_version(FavoriteRef { source_id: m.source_id, kind: m.kind, item_id: m.id }).map_err(|e| e.to_string())
    }

    /// Mapa `ExactKey -> (position_secs, duration_secs, updated_at)` só para os filmes com progresso no perfil.
    fn web_vod_progress_map(&self) -> HashMap<ExactKey, (i64, Option<i64>, i64)> {
        let pid = self.profile_id();
        let prev = self.progress_revision.load(Ordering::SeqCst);
        let sources_kind = self.web_sources_with_kind();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let signature = self.web_signature(&sources);
        let rev = self.access_revision();
        let key = (pid, prev, signature, rev);
        {
            let cache = lock(&self.web_versions);
            if cache.progress_key == key {
                return cache.progress_by_key.clone();
            }
        }
        let unlocked = self.web_session_unlocked();
        let enabled: HashSet<&str> = sources.iter().map(String::as_str).collect();
        let locked_set = if unlocked { HashSet::new() } else { self.web_locked_set(&sources_kind, CategoryKind::Vod) };
        let kinds: HashMap<&str, SourceKind> = sources_kind.iter().map(|(s, k)| (s.as_str(), *k)).collect();
        let mut by_key: HashMap<ExactKey, (i64, Option<i64>, i64)> = HashMap::new();
        let rows = self.rt.read(|st| {
            let rows = st.vod_progress_all(pid).unwrap_or_default();
            let mut visible = Vec::new();
            for r in rows {
                if !enabled.contains(r.source_id.as_str()) {
                    continue;
                }
                if !Self::category_allowed(st, pid, &r.source_id, CategoryKind::Vod, r.category_id.as_deref()) {
                    continue;
                }
                if !unlocked {
                    let sk = kinds.get(r.source_id.as_str()).copied().unwrap_or(SourceKind::M3uUrl);
                    if r.category_id.as_deref().is_some_and(|c| st.is_locked(&r.source_id, CategoryKind::Vod, c).unwrap_or(false) || locked_set.contains(&web_cat_id(&r.source_id, sk, c))) {
                        continue;
                    }
                }
                visible.push(r);
            }
            visible
        });
        for r in rows {
            let Some(k) = exact_key(CategoryKind::Vod, &r.title, r.year) else { continue };
            match by_key.get(&k) {
                Some((_, _, at)) if *at >= r.updated_at => {}
                _ => {
                    by_key.insert(k, (r.position_secs, r.duration_secs, r.updated_at));
                }
            }
        }
        let mut cache = lock(&self.web_versions);
        cache.progress_key = key;
        cache.progress_by_key = by_key.clone();
        by_key
    }

    /// Progresso de retomada do objeto (M5/M6): vale o de qualquer versão, sem consultar o FTS.
    /// Se a versão mais recente já concluiu (>95 %), devolve 0.
    pub(super) fn web_object_progress(&self, m: &MediaItem) -> i64 {
        if m.kind != MediaKind::Movie {
            return m.progress_secs;
        }
        if let Some(k) = exact_key(CategoryKind::Vod, &m.title, m.year) {
            let map = self.web_vod_progress_map();
            if let Some(&(pos, dur, _)) = map.get(&k) {
                return if dur.is_some_and(|d| iptv_core::resume::finished(pos, d)) { 0 } else { pos };
            }
            return 0;
        }
        let pid = self.profile_id();
        let own = self.rt.read(|st| st.get_progress(pid, &m.source_id, CategoryKind::Vod, &m.id).ok().flatten());
        match own {
            Some(p) if !p.duration_secs.is_some_and(|d| iptv_core::resume::finished(p.position_secs, d)) => p.position_secs,
            _ => 0,
        }
    }

    /// "Continuar assistindo" por objeto: um título só, com o progresso da versão mais recente (só fontes ligadas).
    /// Percorre `recent_progress_page` até preencher `limit` (ou acabar a tabela), respeitando PIN/oculta/infantil.
    pub(super) fn web_continue(&self, limit: u32, include_locked: bool) -> Result<Vec<(String, MediaItem)>, String> {
        let limit = limit as usize;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let sources_kind = self.web_sources_with_kind();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let enabled: HashSet<&str> = sources.iter().map(String::as_str).collect();
        let kinds: HashMap<&str, SourceKind> = sources_kind.iter().map(|(s, k)| (s.as_str(), *k)).collect();
        let locked_vod = if include_locked { HashSet::new() } else { self.web_locked_set(&sources_kind, CategoryKind::Vod) };
        let locked_series = if include_locked { HashSet::new() } else { self.web_locked_set(&sources_kind, CategoryKind::Series) };

        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let batch = limit.saturating_mul(2).max(32);
        let mut offset = 0usize;
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<(String, MediaItem)> = Vec::new();
        let mut vod_progress: Option<ProgressMap> = None;

        while out.len() < limit {
            let rows = self
                .rt
                .read(|st| st.recent_progress_page(pid, offset, batch))
                .map_err(|e| e.to_string())?;
            let read_len = rows.len();
            if read_len == 0 {
                break;
            }
            offset += read_len;

            let candidates: Vec<(iptv_store::RecentItem, String, MediaItem)> = self
                .rt
                .read(|st| -> Result<_, iptv_store::StoreError> {
                    let mut list = Vec::new();
                    for r in rows {
                        if !enabled.contains(r.source_id.as_str()) || !iptv_core::resume::show_continue(r.position_secs, r.duration_secs) {
                            continue;
                        }
                        let Some(item) = Self::continue_item(st, pid, &r, include_locked)? else { continue };
                        if !include_locked {
                            let sk = kinds.get(r.source_id.as_str()).copied().unwrap_or(SourceKind::M3uUrl);
                            let locked = match item.kind {
                                MediaKind::Movie => item.category_id.as_deref().is_some_and(|c| locked_vod.contains(&web_cat_id(&r.source_id, sk, c))),
                                MediaKind::Episode => {
                                    let cat = st.series(&r.source_id, item.parent_id.as_deref().unwrap_or_default())?.and_then(|s| s.category_id);
                                    cat.as_deref().is_some_and(|c| locked_series.contains(&web_cat_id(&r.source_id, sk, c)))
                                }
                                _ => false,
                            };
                            if locked {
                                continue;
                            }
                        }
                        let web_id = self.web_disambiguated_id(st, &sources, &item);
                        list.push((r, web_id, item));
                    }
                    Ok(list)
                })
                .map_err(|e| e.to_string())?;

            for (r, web_id, item) in candidates {
                if out.len() >= limit {
                    break;
                }
                let group = match item.kind {
                    MediaKind::Movie => exact_key(CategoryKind::Vod, &item.title, item.year).map(|k| format!("v{k:?}")),
                    _ => match (item.subtitle.as_deref().and_then(|t| exact_key(CategoryKind::Series, t, None)), item.season, item.episode) {
                        (Some(k), Some(s), Some(ep)) => Some(format!("e{k:?}|{s}|{ep}")),
                        _ => None,
                    },
                };
                if let Some(g) = group {
                    if !seen.insert(g) {
                        continue;
                    }
                    if item.kind == MediaKind::Movie {
                        if let Some(k) = exact_key(CategoryKind::Vod, &item.title, item.year) {
                            let map = vod_progress.get_or_insert_with(|| self.web_vod_progress_map());
                            if let Some(&(pos, dur, at)) = map.get(&k) {
                                if at > r.updated_at && dur.is_some_and(|d| iptv_core::resume::finished(pos, d)) {
                                    continue;
                                }
                            }
                        }
                    }
                }
                out.push((web_id, item));
            }

            if read_len < batch {
                break;
            }
        }
        Ok(out)
    }
}
