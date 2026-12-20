//! Versões do mesmo título no casco web fino (; espelha o `Engine` wasm, ).
//!
//! O catálogo nativo fica no SQLite com a coluna `tkey` (hash FNV-1a 64 bits do título+ano) persistida
//! por geração na importação e indexada em `(source_id, generation, tkey, position)`:
//!
//! * **Não bloqueia a UI.** O índice de repetidos (`GROUP BY tkey HAVING COUNT(*) > 1`) roda numa thread
//!   em segundo plano (conexão WAL somente-leitura, sem disputar o leitor da UI); enquanto não termina,
//!   a grade sai na hora sem agrupar e redesenha quando `versions_ready` vira `true` no snapshot.
//! * **Total e página em SQL.** Com `versions_ready`, `count_items_multi` e `*_page_multi` filtram as
//!   versões repetidas via `NOT EXISTS` sobre o índice de `tkey` (com desempate exato `tkey_same`), sem
//!   varredura em Rust nem vetor de linhas escondidas, e paginam por cursor de conjunto de chaves.
//! * **Versão escolhida.** A versão escolhida (`version_choice`) toma o lugar da primeira dentro dos `<= 500`
//!   itens da página retornada, desde que passe no filtro da consulta e no bloqueio por PIN.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};

use iptv_core::model::SourceKind;
use iptv_core::versions::title_key;
use iptv_runtime::Runtime;
use iptv_store::{Cursor, MultiSourceScope, Store};

use super::*;

type ExactKey = (CategoryKind, String, i32);

/// Quantos checkpoints de cursor de paginação sequencial ficam em cache.
const CURSOR_CACHE: usize = 64;
/// Limite de entradas guardadas no cache de irmãs (`version_siblings`).
const SIBLINGS_CACHE: usize = 512;

pub(super) fn kix(kind: CategoryKind) -> usize {
    match kind {
        CategoryKind::Live => 0,
        CategoryKind::Vod => 1,
        CategoryKind::Series => 2,
    }
}

#[derive(Clone)]
pub(super) struct ReadyVersions {
    pub signature: String,
    pub has_dups: [bool; 3],
    pub self_dups: [HashSet<String>; 3],
    pub cross_dups: [HashSet<String>; 3],
}

impl ReadyVersions {
    pub fn scope_for<'a>(
        &'a self,
        ck: CategoryKind,
        prior_sources: &'a [String],
        source: &str,
        extra_locked: &'a [String],
    ) -> MultiSourceScope<'a> {
        let i = kix(ck);
        if ck == CategoryKind::Live || !self.has_dups[i] {
            return MultiSourceScope {
                prior_sources: &[],
                check_self_dups: false,
                extra_locked_categories: extra_locked,
            };
        }
        let check_cross = !prior_sources.is_empty() && self.cross_dups[i].contains(source);
        MultiSourceScope {
            prior_sources: if check_cross { prior_sources } else { &[] },
            check_self_dups: self.self_dups[i].contains(source),
            extra_locked_categories: extra_locked,
        }
    }
}

type ProgressMap = HashMap<ExactKey, (i64, Option<i64>, i64)>;
type SourceDupKey = (String, usize);
type SourceDupVal = (i64, Option<i64>, bool);

/// Estado guardado entre chamadas (campo `web_versions` do motor).
#[derive(Default)]
pub(crate) struct VersionCache {
    /// Por `(source_id, kix(kind))`: `(generation, last_refresh, has_internal_dups)`.
    source_dups: HashMap<SourceDupKey, SourceDupVal>,
    /// Estado de repetidos pronto para a assinatura atual de fontes ligadas.
    ready: Option<ReadyVersions>,
    /// Assinatura atualmente em montagem em segundo plano.
    building: Option<String>,
    /// Checkpoints recentes de cursor `(query_key, next_offset, source_idx, cursor)`.
    cursors: Vec<(String, usize, usize, Cursor)>,
    /// Cache de `version_siblings` por `(pid, signature, access_revision)`.
    siblings_key: (i64, String, u64),
    siblings: HashMap<String, Vec<String>>,
    /// Progresso de filmes por `ExactKey`, válido enquanto `(pid, progress_revision, signature, access_revision)` não muda.
    progress_key: (i64, u64, String, u64),
    progress_by_key: ProgressMap,
    /// Totais por tipo da fonte para o snapshot (evita contar 300k linhas a cada tecla).
    pub(super) counts: Option<(String, (usize, usize, usize))>,
    /// Totais por listagem (tipo, categoria, nota, assinatura).
    pub(super) totals: HashMap<String, usize>,
    /// Quantas verificações por fonte/geração rodaram (`source_has_internal_dups`; para teste e medição).
    pub scans: u64,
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

/// Codifica o id qualificado pela fonte quando o mesmo id bruto de série aparece em mais de uma lista.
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

struct BgGuard(Arc<(Mutex<usize>, Condvar)>);
impl Drop for BgGuard {
    fn drop(&mut self) {
        let (mtx, cv) = &*self.0;
        let mut g = mtx.lock().unwrap_or_else(|e| e.into_inner());
        *g = g.saturating_sub(1);
        if *g == 0 {
            cv.notify_all();
        }
    }
}

impl Engine {
    /// Limpa caches derivados de contagens/categorias/progresso (NÃO chamar em lock/unlock/PIN errado).
    pub(crate) fn forget_web_caches(&self) {
        let mut cache = lock(&self.web_versions);
        cache.counts = None;
        cache.totals.clear();
        cache.ready = None;
        cache.cursors.clear();
        cache.siblings.clear();
        cache.progress_key = Default::default();
        cache.progress_by_key.clear();
    }

    /// Limpa também o estado guardado de uma fonte removida (evita reuso se for readicionada com geração 1).
    pub(crate) fn forget_web_source(&self, source_id: &str) {
        let mut cache = lock(&self.web_versions);
        cache.counts = None;
        cache.totals.clear();
        cache.source_dups.retain(|(s, _), _| s != source_id);
        cache.ready = None;
        cache.cursors.clear();
        cache.siblings.clear();
        cache.progress_key = Default::default();
        cache.progress_by_key.clear();
    }

    pub(super) fn web_counts_get(&self, key: &str) -> Option<(usize, usize, usize)> {
        let cache = lock(&self.web_versions);
        cache.counts.as_ref().and_then(|(k, v)| (k == key).then_some(*v))
    }

    pub(super) fn web_counts_set(&self, key: String, val: (usize, usize, usize)) {
        lock(&self.web_versions).counts = Some((key, val));
    }

    pub(super) fn web_cached_total(
        &self,
        key: String,
        count: impl FnOnce() -> Result<usize, iptv_store::StoreError>,
    ) -> Result<usize, iptv_store::StoreError> {
        if let Some(n) = lock(&self.web_versions).totals.get(&key).copied() {
            return Ok(n);
        }
        let n = count()?;
        let mut cache = lock(&self.web_versions);
        if cache.totals.len() >= 256 {
            cache.totals.clear();
        }
        cache.totals.insert(key, n);
        Ok(n)
    }

    /// Todas as fontes cadastradas com seus tipos, em ordem fixa por id.
    pub(super) fn web_all_sources_with_kind(&self) -> Vec<(String, SourceKind)> {
        self.rt.snapshot().sources.iter().map(|s| (s.id.clone(), s.kind)).collect()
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

    /// Conjunto de `web_cat_id` bloqueados por PIN em QUALQUER fonte cadastrada (inclusive desligada; B1).
    pub(super) fn web_locked_set(&self, ck: CategoryKind) -> HashSet<String> {
        let kinds = self.web_source_kinds();
        self.rt
            .read(|st| st.locked_categories_of_kind(ck))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(src, raw)| kinds.get(&src).map(|sk| web_cat_id(&src, *sk, &raw)))
            .collect()
    }

    /// Ids crus de categorias bloqueadas compartilháveis entre listas M3U (para filtrar a grade no SQL; B1).
    pub(super) fn web_extra_locked_raw(&self, ck: CategoryKind) -> Vec<String> {
        let kinds = self.web_source_kinds();
        let mut raw: Vec<String> = self
            .rt
            .read(|st| st.locked_categories_of_kind(ck))
            .unwrap_or_default()
            .into_iter()
            .filter(|(src, _)| kinds.get(src).is_some_and(|sk| *sk != SourceKind::Xtream))
            .map(|(_, id)| id)
            .collect();
        raw.sort();
        raw.dedup();
        raw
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

    /// Desambiguação estável independente de qual fonte está ativa ou ligada:
    /// * Filmes/canais M3U têm id gerado da URL -> cópias com o mesmo id são o mesmo stream (sem `vsrc:`, preserva progresso).
    /// * Séries M3U têm id do título+ano e servidores diferentes -> se o mesmo id existir em outra fonte, ambas recebem `vsrc:`
    ///   (assim `web_lookup` sempre resolve a lista certa, mesmo quando `b < a` na ordem de `source_id`).
    pub(super) fn web_disambiguated_id(&self, st: &Store, m: &MediaItem) -> String {
        if m.kind != MediaKind::Series {
            return m.id.clone();
        }
        let all_ids: Vec<String> = self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        if all_ids.len() <= 1 {
            return m.id.clone();
        }
        if all_ids.iter().any(|other| *other != m.source_id && st.series(other, &m.id).ok().flatten().is_some()) {
            encode_source_id(&m.source_id, &m.id)
        } else {
            m.id.clone()
        }
    }

    /// Consulta rápida ao checkpoint de cursor para `offset` na mesma consulta.
    pub(super) fn web_cursor_get(&self, qkey: &str, offset: usize) -> Option<(usize, Cursor)> {
        if offset == 0 {
            return None;
        }
        let cache = lock(&self.web_versions);
        cache.cursors.iter().rev().find(|(k, off, _, _)| k == qkey && *off == offset).map(|(_, _, si, c)| (*si, *c))
    }

    /// Guarda o cursor de saída de uma página para que a próxima (`offset + len`) use `Start::After` sem `OFFSET`.
    pub(super) fn web_cursor_put(&self, qkey: String, next_offset: usize, source_idx: usize, cur: Cursor) {
        let mut cache = lock(&self.web_versions);
        if let Some(i) = cache.cursors.iter().position(|(k, off, _, _)| *k == qkey && *off == next_offset) {
            cache.cursors.remove(i);
        }
        cache.cursors.push((qkey, next_offset, source_idx, cur));
        if cache.cursors.len() > CURSOR_CACHE {
            cache.cursors.remove(0);
        }
    }

    /// Estado pronto para `signature`, se o índice em segundo plano já terminou para ela.
    pub(super) fn web_ready_for(&self, signature: &str) -> Option<ReadyVersions> {
        let cache = lock(&self.web_versions);
        cache.ready.as_ref().filter(|r| r.signature == signature).cloned()
    }

    /// O agrupamento das fontes atuais está pronto?
    pub(crate) fn web_versions_ready(&self) -> bool {
        let sources = self.web_sources();
        if sources.is_empty() {
            return true;
        }
        let sig = self.web_signature(&sources);
        self.web_ready_for(&sig).is_some()
    }

    /// Inicia (em segundo plano, sem bloquear a UI) o cálculo de `tkey` pendentes e de repetidos por geração.
    pub(crate) fn ensure_versions_bg(&self) {
        let sources = self.web_sources();
        let signature = self.web_signature(&sources);
        if sources.is_empty() {
            let mut cache = lock(&self.web_versions);
            cache.ready = Some(ReadyVersions {
                signature,
                has_dups: [false; 3],
                self_dups: Default::default(),
                cross_dups: Default::default(),
            });
            return;
        }
        {
            let mut cache = lock(&self.web_versions);
            if cache.ready.as_ref().is_some_and(|r| r.signature == signature)
                || cache.building.as_deref() == Some(signature.as_str())
            {
                return;
            }
            cache.building = Some(signature.clone());
        }
        {
            let (mtx, _) = &*self.versions_cond;
            let mut g = mtx.lock().unwrap_or_else(|e| e.into_inner());
            *g += 1;
        }
        let rt = self.rt.clone();
        let data_dir = self.data_dir.clone();
        let web_versions = Arc::clone(&self.web_versions);
        let cond = Arc::clone(&self.versions_cond);
        let existing: HashSet<String> = self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        std::thread::spawn(move || {
            let _bg = BgGuard(cond);
            while let Ok(false) = rt.write(|st| st.backfill_tkey_step(5000)) {}
            let ro = Store::open_read_only(Runtime::db_path_in(&data_dir)).ok();
            let with_store = |f: &mut dyn FnMut(&Store)| {
                if let Some(st) = &ro {
                    f(st);
                } else {
                    rt.read(f);
                }
            };

            let mut gens: Vec<(String, i64, Option<i64>)> = Vec::with_capacity(sources.len());
            with_store(&mut |st| {
                for src in &sources {
                    let gen = st.generation(src).unwrap_or(0);
                    let lr = st.last_refresh(src).ok().flatten();
                    gens.push((src.clone(), gen, lr));
                }
            });

            let mut ready = ReadyVersions {
                signature: signature.clone(),
                has_dups: [false; 3],
                self_dups: Default::default(),
                cross_dups: Default::default(),
            };
            let mut new_scans = 0u64;
            let mut fresh_source_dups: Vec<(SourceDupKey, SourceDupVal)> = Vec::new();
            let cached_dups: HashMap<SourceDupKey, SourceDupVal> = {
                web_versions.lock().unwrap_or_else(|e| e.into_inner()).source_dups.clone()
            };

            for ck in [CategoryKind::Vod, CategoryKind::Series] {
                let ki = kix(ck);
                let mut prior: Vec<(String, i64)> = Vec::new();
                for (src, gen, lr) in &gens {
                    if *gen == 0 {
                        continue;
                    }
                    let has_internal = match cached_dups.get(&(src.clone(), ki)) {
                        Some((cg, clr, val)) if *cg == *gen && *clr == *lr => *val,
                        _ => {
                            let mut found = false;
                            with_store(&mut |st| {
                                found = st.source_has_internal_dups(src, *gen, ck).unwrap_or(false);
                            });
                            new_scans += 1;
                            fresh_source_dups.push(((src.clone(), ki), (*gen, *lr, found)));
                            found
                        }
                    };
                    if has_internal {
                        ready.self_dups[ki].insert(src.clone());
                        ready.has_dups[ki] = true;
                    }
                    if !prior.is_empty() {
                        let mut cross = false;
                        with_store(&mut |st| {
                            cross = st.source_has_cross_dups(&prior, src, *gen, ck).unwrap_or(false);
                        });
                        if cross {
                            ready.cross_dups[ki].insert(src.clone());
                            ready.has_dups[ki] = true;
                        }
                    }
                    prior.push((src.clone(), *gen));
                }
            }

            let mut cache = web_versions.lock().unwrap_or_else(|e| e.into_inner());
            cache.source_dups.retain(|(s, _), _| existing.contains(s));
            for (k, v) in fresh_source_dups {
                cache.source_dups.insert(k, v);
            }
            cache.scans += new_scans;
            if cache.building.as_deref() == Some(signature.as_str()) {
                cache.ready = Some(ready);
                cache.building = None;
            }
        });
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
        has_dups: bool,
    ) -> Vec<MediaItem> {
        let ck = kind.store_kind();
        if items.is_empty() || kind == MediaKind::Episode || !has_dups {
            return items;
        }
        let pid = self.profile_id();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let locked_set = if self.web_session_unlocked() { HashSet::new() } else { self.web_locked_set(ck) };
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
        let ready = self.web_ready_for(&signature);
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let unlocked = self.web_session_unlocked();
        let mut out = Vec::new();
        for kind in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
            let ck = kind.store_kind();
            let locked_set = if unlocked { HashSet::new() } else { self.web_locked_set(ck) };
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
            let has_dups = ready.as_ref().is_some_and(|r| r.has_dups[kix(ck)]);
            let preferred = self.web_prefer(merged, kind, None, &sources_kind, has_dups);
            self.rt.read(|st| {
                for m in preferred {
                    let web_id = self.web_disambiguated_id(st, &m);
                    out.push((web_id, m));
                }
            });
        }
        Ok(out)
    }

    /// Todas as versões visíveis do mesmo título `(web_id, MediaItem)`, incluindo o próprio item.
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
        list.sort_by_key(|v| sources.iter().position(|s| *s == v.source_id).unwrap_or(usize::MAX));
        let mut out = Vec::with_capacity(list.len());
        self.rt.read(|st| {
            for v in &mut list {
                if let Some(full) = Self::web_media(st, pid, v.kind, &v.source_id, &v.id) {
                    *v = full;
                }
                let wid = self.web_disambiguated_id(st, v);
                out.push((wid, v.clone()));
            }
        });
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
        let kinds = self.web_source_kinds();
        let locked_set = if unlocked { HashSet::new() } else { self.web_locked_set(CategoryKind::Vod) };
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
                    let sk = kinds.get(&r.source_id).copied().unwrap_or(SourceKind::M3uUrl);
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
        let kinds = self.web_source_kinds();
        let locked_vod = if include_locked { HashSet::new() } else { self.web_locked_set(CategoryKind::Vod) };
        let locked_series = if include_locked { HashSet::new() } else { self.web_locked_set(CategoryKind::Series) };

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
                            let sk = kinds.get(&r.source_id).copied().unwrap_or(SourceKind::M3uUrl);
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
                        let web_id = self.web_disambiguated_id(st, &item);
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
