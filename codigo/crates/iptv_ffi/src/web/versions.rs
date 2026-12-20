//! Versões do mesmo título no casco web fino (; espelha o `Engine` wasm, ).
//!
//! O catálogo nativo fica no SQLite, uma geração por fonte. Aqui as grades e a busca juntam as fontes
//! ligadas e mostram um objeto só por título (`iptv_core::versions::title_key`), como o wasm:
//!
//! * **Chaves por fonte e geração.** Para cada fonte e tipo guardamos só os hashes de 8 bytes das chaves
//!   (ordenados, ~8 B por título), válidos enquanto a geração da fonte não muda. Atualizar uma lista
//!   refaz só os hashes dela; as outras são reaproveitadas (as posições do SQLite são estáveis por
//!   geração, ao contrário do `Store` do wasm).
//! * **Chaves repetidas.** Juntando os hashes das fontes ligadas, só os que aparecem 2+ vezes (`dups`) podem
//!   ter versões. Sem nenhum, nada é varrido e as páginas saem como antes.
//! * **Linhas escondidas.** Com repetidas, uma varredura por cursor das linhas da consulta (categoria,
//!   perfil, bloqueio, nota) marca os índices brutos das versões que não são a primeira (`Hidden`). A página
//!   pula esses índices; o total é o bruto menos os escondidos. A lista fica em cache até a geração, a
//!   seleção de fontes ou o acesso mudarem.
//! * **Versão escolhida.** Como no wasm, a versão escolhida do título (`version_choice`) toma o lugar da
//!   primeira, desde que ela passe no filtro da consulta.

use std::sync::Arc;

use iptv_core::versions::{key_hash, title_key};

use super::*;

type ExactKey = (CategoryKind, String, i32);
type SourceHashes = HashMap<(String, usize), (i64, Arc<Vec<u64>>)>;

/// Linhas por consulta nas varreduras (cursor, nunca `OFFSET`).
const SCAN_PAGE: usize = 2000;
/// Listas agrupadas guardadas (uma por consulta distinta).
const HIDDEN_CACHE: usize = 6;

fn kix(kind: CategoryKind) -> usize {
    match kind {
        CategoryKind::Live => 0,
        CategoryKind::Vod => 1,
        CategoryKind::Series => 2,
    }
}

/// Estado guardado entre chamadas (campo `web_versions` do motor).
#[derive(Default)]
pub(crate) struct VersionCache {
    /// Hashes (ordenados) das chaves de cada fonte e tipo, com a geração a que valem.
    sources: SourceHashes,
    /// Hashes repetidos entre as fontes ligadas, por tipo, com a assinatura (fontes + gerações) a que valem.
    dups: [Option<(String, Arc<HashSet<u64>>)>; 3],
    /// Linhas escondidas por consulta (mais recente por último).
    hidden: Vec<(String, Arc<Hidden>)>,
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
}

fn exact_key(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<ExactKey> {
    title_key(kind, title, year)
}

impl Engine {
    /// Fontes ligadas, a ativa primeiro (a ordem do núcleo no resto).
    pub(super) fn web_sources(&self) -> Vec<String> {
        let selection = self.rt.read(|st| st.source_selection()).ok();
        let mut sources: Vec<String> = self
            .rt
            .snapshot()
            .sources
            .iter()
            .filter(|s| selection.as_ref().is_none_or(|sel| sel.enabled(&s.id)))
            .map(|s| s.id.clone())
            .collect();
        if let Ok(active) = self.active_source() {
            if let Some(i) = sources.iter().position(|s| *s == active) {
                let a = sources.remove(i);
                sources.insert(0, a);
            }
        }
        sources
    }

    /// Fontes e gerações atuais: muda quando uma lista é atualizada, ligada, desligada ou removida.
    pub(super) fn web_signature(&self, sources: &[String]) -> String {
        self.rt.read(|st| {
            sources.iter().map(|s| format!("{s}:{}", st.generation(s).unwrap_or(0))).collect::<Vec<_>>().join(";")
        })
    }

    /// Hashes ordenados das chaves da fonte; refeitos só se a geração mudou desde a última vez.
    fn web_source_hashes(&self, source: &str, kind: CategoryKind) -> Result<Arc<Vec<u64>>, String> {
        let generation = self.rt.read(|st| st.generation(source)).map_err(|e| e.to_string())?;
        let slot = (source.to_string(), kix(kind));
        if let Some((g, hashes)) = lock(&self.web_versions).sources.get(&slot) {
            if *g == generation {
                return Ok(hashes.clone());
            }
        }
        let mut hashes = Vec::new();
        let mut after = -1i64;
        lock(&self.web_versions).scans += 1;
        loop {
            let rows = self.rt.read(|st| st.title_scan(source, kind, after, SCAN_PAGE)).map_err(|e| e.to_string())?;
            let Some(last) = rows.last() else { break };
            after = last.0;
            hashes.extend(rows.iter().filter_map(|(_, title, year)| key_hash(kind, title, *year)));
            if rows.len() < SCAN_PAGE {
                break;
            }
        }
        hashes.sort_unstable();
        let hashes = Arc::new(hashes);
        lock(&self.web_versions).sources.insert(slot, (generation, hashes.clone()));
        Ok(hashes)
    }

    /// Hashes de chave que aparecem 2+ vezes entre as fontes ligadas (só esses podem ter versões).
    fn web_dups(&self, kind: CategoryKind, sources: &[String], signature: &str) -> Result<Arc<HashSet<u64>>, String> {
        if let Some((sig, dups)) = &lock(&self.web_versions).dups[kix(kind)] {
            if sig == signature {
                return Ok(dups.clone());
            }
        }
        let mut all: Vec<u64> = Vec::new();
        for source in sources {
            all.extend_from_slice(&self.web_source_hashes(source, kind)?);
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
        self.web_dups(kind, sources, signature).is_ok_and(|d| !d.is_empty())
    }

    /// Linhas da consulta que são versões repetidas, na ordem fonte a fonte (a primeira de cada título fica).
    pub(super) fn web_hidden(&self, kind: MediaKind, sc: &Scope, sources: &[String], counts: &[usize], signature: &str) -> Result<Arc<Hidden>, String> {
        let ck = kind.store_kind();
        let dups = self.web_dups(ck, sources, signature)?;
        if dups.is_empty() {
            return Ok(Arc::new(Hidden::none(counts.iter().sum())));
        }
        let key = format!(
            "{ck:?}|{}|{}|{}|{}|{}|{}|{signature}",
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
        for source in sources {
            self.web_scan(source, kind, sc, &mut |title, year| {
                if key_hash(ck, title, year).is_some_and(|h| dups.contains(&h)) {
                    if let Some(k) = exact_key(ck, title, year) {
                        if !seen.insert(k) {
                            rows.push(index as u32);
                        }
                    }
                }
                index += 1;
            })?;
        }
        let hidden = Arc::new(Hidden { raw_total: index, rows });
        let mut cache = lock(&self.web_versions);
        cache.hidden.push((key, hidden.clone()));
        if cache.hidden.len() > HIDDEN_CACHE {
            cache.hidden.remove(0);
        }
        Ok(hidden)
    }

    /// Varre as linhas da consulta de uma fonte por cursor, na mesma ordem e com os mesmos filtros das páginas.
    fn web_scan(&self, source: &str, kind: MediaKind, sc: &Scope, f: &mut dyn FnMut(&str, Option<i32>)) -> Result<(), String> {
        let cat = sc.category.as_deref();
        let mut after: Option<String> = None;
        loop {
            let next = self
                .rt
                .read(|st| -> Result<Option<String>, iptv_store::StoreError> {
                    Ok(match kind {
                        MediaKind::Live => {
                            let p = st.channels_page_after_for_profile_ex(sc.pid, source, cat, after.as_deref(), SCAN_PAGE, sc.lk)?;
                            p.items.iter().for_each(|c| f(&c.name, None));
                            p.next
                        }
                        MediaKind::Movie => {
                            let p = st.vod_page_after_for_profile_ex(sc.pid, source, cat, after.as_deref(), SCAN_PAGE, sc.opts, sc.lk)?;
                            p.items.iter().for_each(|v| f(&v.title, v.year));
                            p.next
                        }
                        _ => {
                            let p = st.series_page_after_for_profile_ex(sc.pid, source, cat, after.as_deref(), SCAN_PAGE, sc.opts, sc.lk)?;
                            p.items.iter().for_each(|s| f(&s.title, None));
                            p.next
                        }
                    })
                })
                .map_err(|e| e.to_string())?;
            match next {
                Some(cursor) => after = Some(cursor),
                None => return Ok(()),
            }
        }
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
    pub(super) fn web_prefer(&self, items: Vec<MediaItem>, kind: MediaKind, category: Option<&str>, sources: &[String], signature: &str) -> Vec<MediaItem> {
        let ck = kind.store_kind();
        if items.is_empty() || kind == MediaKind::Episode || !self.web_has_versions(ck, sources, signature) {
            return items;
        }
        let pid = self.profile_id();
        items
            .into_iter()
            .map(|m| {
                let Some(key) = exact_key(ck, &m.title, m.year) else { return m };
                match self.web_chosen(pid, kind, &key, category, sources) {
                    Some(chosen) if !(chosen.source_id == m.source_id && chosen.id == m.id) => chosen,
                    _ => m,
                }
            })
            .collect()
    }

    /// A versão escolhida do título, se ainda existir, estiver visível e passar no filtro.
    fn web_chosen(&self, pid: i64, kind: MediaKind, key: &ExactKey, category: Option<&str>, sources: &[String]) -> Option<MediaItem> {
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
            if m.category_id.as_deref().is_some_and(|c| st.is_hidden(&source, ck, c).unwrap_or(false)) {
                return None;
            }
            Some(m)
        })?;
        if exact_key(ck, &chosen.title, chosen.year).as_ref() != Some(key) || !self.web_category_open(&chosen) {
            return None;
        }
        if category.is_some_and(|c| chosen.category_id.as_deref() != Some(c)) {
            return None;
        }
        Some(chosen)
    }

    /// Busca nas fontes ligadas: uma lista por fonte (a mais relevante primeiro), intercaladas, sem repetir título e
    /// com a versão escolhida no lugar (como a busca do wasm). Canais, filmes e séries, nessa ordem.
    pub(super) fn web_search(&self, query: &str, limit: u32) -> Result<Vec<MediaItem>, String> {
        let sources = self.web_sources();
        if sources.is_empty() {
            return Err("nenhuma fonte cadastrada".into());
        }
        let lim = (limit as usize).clamp(1, 200);
        let signature = self.web_signature(&sources);
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let mut out = Vec::new();
        for kind in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
            let ck = kind.store_kind();
            let lists: Vec<Vec<MediaItem>> = sources
                .iter()
                .map(|src| {
                    self.rt
                        .read(|st| -> Result<Vec<MediaItem>, iptv_store::StoreError> {
                            let fav = self.fav_set(st, src, ck);
                            Ok(match kind {
                                MediaKind::Live => st.search_channels_for_profile(pid, src, None, query, lim)?.into_iter().map(|c| { let f = fav.contains(&c.id); MediaItem::from_channel(c, f) }).collect(),
                                MediaKind::Movie => st.search_vod_for_profile(pid, src, None, query, lim)?.into_iter().map(|v| { let f = fav.contains(&v.id); with_imdb(st, MediaItem::from_vod(v, f, 0)) }).collect(),
                                _ => st.search_series_for_profile(pid, src, None, query, lim)?.into_iter().map(|s| { let f = fav.contains(&s.id); with_imdb(st, MediaItem::from_series(s, f)) }).collect(),
                            })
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
                    if let Some(key) = exact_key(ck, &m.title, m.year) {
                        if !seen.insert(key) {
                            continue;
                        }
                    }
                    merged.push(m.clone());
                    if merged.len() >= lim {
                        break 'rounds;
                    }
                }
            }
            out.extend(self.web_prefer(merged, kind, None, &sources, &signature));
        }
        Ok(out)
    }

    /// Todas as versões visíveis do mesmo título (inclui o próprio item), a primeira da lista é a da fonte mais antiga
    /// na ordem do núcleo. Item sem chave (sem ano, episódio) devolve só ele.
    pub(super) fn web_versions_of(&self, id: &str) -> Result<Vec<MediaItem>, String> {
        let m = self.web_lookup(id).filter(|m| self.web_item_visible(m)).ok_or("item inexistente")?;
        if m.kind == MediaKind::Episode {
            return Ok(vec![m]);
        }
        let reference = FavoriteRef { source_id: m.source_id.clone(), kind: m.kind, item_id: m.id.clone() };
        let mut list: Vec<MediaItem> = self.versions(reference).map_err(|e| e.to_string())?.into_iter().filter(|v| self.web_item_visible(v)).collect();
        if !list.iter().any(|v| v.source_id == m.source_id && v.id == m.id) {
            list.insert(0, m);
        }
        let pid = self.profile_id();
        self.rt.read(|st| {
            for v in &mut list {
                if let Some(full) = Self::web_media(st, pid, v.kind, &v.source_id, &v.id) {
                    *v = full;
                }
            }
        });
        Ok(list)
    }

    /// Ids das outras versões do título (sem o próprio), para unificar favorito, voto e progresso pelo objeto.
    pub(super) fn web_version_siblings(&self, id: &str) -> Result<Vec<String>, String> {
        Ok(self.web_versions_of(id)?.into_iter().map(|v| v.id).filter(|v| v != id).collect())
    }

    /// Torna a versão a preferida do título (a que abre primeiro).
    pub(super) fn web_choose_version(&self, id: &str) -> Result<(), String> {
        let m = self.web_lookup(id).filter(|m| self.web_item_visible(m)).ok_or("item inexistente")?;
        self.choose_version(FavoriteRef { source_id: m.source_id, kind: m.kind, item_id: m.id }).map_err(|e| e.to_string())
    }

    /// Progresso de retomada do objeto: vale o de qualquer versão, o mais recente; se o mais recente já concluiu, 0.
    pub(super) fn web_object_progress(&self, m: &MediaItem) -> i64 {
        // sem chave de título (sem ano) não há outras versões
        if m.kind != MediaKind::Movie || exact_key(CategoryKind::Vod, &m.title, m.year).is_none() {
            return m.progress_secs;
        }
        let pid = self.profile_id();
        let get = |source: &str, id: &str| self.rt.read(|st| st.get_progress(pid, source, CategoryKind::Vod, id).ok().flatten());
        let mut best = get(&m.source_id, &m.id);
        // sem nenhum progresso em andamento no perfil não há o que unificar (e a busca das versões custa)
        if self.rt.read(|st| st.recent_progress(pid, 1)).map(|v| v.is_empty()).unwrap_or(true) && best.is_none() {
            return 0;
        }
        for v in self.web_versions_of(&m.id).unwrap_or_default() {
            if v.source_id == m.source_id && v.id == m.id {
                continue;
            }
            if let Some(p) = get(&v.source_id, &v.id) {
                if best.as_ref().is_none_or(|b| p.updated_at > b.updated_at) {
                    best = Some(p);
                }
            }
        }
        match best {
            Some(p) if !p.duration_secs.is_some_and(|d| iptv_core::resume::finished(p.position_secs, d)) => p.position_secs,
            _ => 0,
        }
    }

    /// "Continuar assistindo" por objeto: um título só, com o progresso da versão mais recente. Versão concluída depois
    /// da em andamento tira o filme da lista (vale a mais recente). Episódio agrupa pela série e pelo número
    /// (S1E3 da versão A = S1E3 da B); a conclusão de episódio em outra versão não é conferida (ids de episódio diferem).
    pub(super) fn web_continue(&self, limit: u32, include_locked: bool) -> Result<Vec<MediaItem>, String> {
        let limit = limit as usize;
        let enabled: HashSet<String> = self.web_sources().into_iter().collect();
        let (pid, candidates) = {
            let _guard = self.rt.profile_guard();
            let pid = self.profile_id();
            let rows = self
                .rt
                .read(|st| -> Result<Vec<(iptv_store::RecentItem, MediaItem)>, iptv_store::StoreError> {
                    let mut out = Vec::new();
                    for r in st.recent_progress(pid, limit.saturating_mul(4).max(8))? {
                        if !enabled.contains(&r.source_id) || !iptv_core::resume::show_continue(r.position_secs, r.duration_secs) {
                            continue;
                        }
                        if let Some(item) = Self::continue_item(st, pid, &r, include_locked)? {
                            out.push((r, item));
                        }
                    }
                    Ok(out)
                })
                .map_err(|e| e.to_string())?;
            (pid, rows)
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for (r, item) in candidates {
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
                if item.kind == MediaKind::Movie && self.finished_later(pid, &item, r.updated_at) {
                    continue;
                }
            }
            out.push(item);
        }
        Ok(out)
    }

    /// Alguma outra versão do filme foi concluída depois de `since`?
    fn finished_later(&self, pid: i64, item: &MediaItem, since: i64) -> bool {
        let reference = FavoriteRef { source_id: item.source_id.clone(), kind: MediaKind::Movie, item_id: item.id.clone() };
        self.versions(reference).unwrap_or_default().iter().filter(|v| !(v.source_id == item.source_id && v.id == item.id)).any(|v| {
            self.rt
                .read(|st| st.get_progress(pid, &v.source_id, CategoryKind::Vod, &v.id).ok().flatten())
                .is_some_and(|p| p.updated_at > since && p.duration_secs.is_some_and(|d| iptv_core::resume::finished(p.position_secs, d)))
        })
    }
}
