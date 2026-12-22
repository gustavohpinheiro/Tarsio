// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Catálogo em memória: canais, filmes, séries, episódios e índices. Nada aqui é serializado
//! por inteiro; as páginas são recortadas sob demanda (listas de 80+ MB não cruzam a ponte).

use std::collections::HashMap;
use std::rc::Rc;

use crate::eps::EpBlock;
use iptv_core::model::{Category, CategoryKind, Channel, Episode, Series, Vod};
use iptv_core::search::{SearchIndex, SearchIndexBuilder, SearchItem};

/// Tipo de item do catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Live = 0,
    Vod = 1,
    Series = 2,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "live" => Some(Kind::Live),
            "vod" | "movie" | "movies" => Some(Kind::Vod),
            "series" => Some(Kind::Series),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Live => "live",
            Kind::Vod => "vod",
            Kind::Series => "series",
        }
    }

    pub fn category_kind(self) -> CategoryKind {
        match self {
            Kind::Live => CategoryKind::Live,
            Kind::Vod => CategoryKind::Vod,
            Kind::Series => CategoryKind::Series,
        }
    }
}

/// Credenciais de uma fonte Xtream (ficam só em memória; nunca entram em `snapshot`).
#[derive(Debug, Clone)]
pub struct Account {
    pub base: String,
    pub username: String,
    pub password: String,
}

#[derive(Default)]
pub struct Store {
    pub live: Vec<Channel>,
    pub vod: Vec<Vod>,
    pub series: Vec<Series>,
    pub cats: [Vec<Category>; 3],
    category_names: [HashMap<String, String>; 3],
    /// categoria → posições; a chave "" agrupa os itens sem categoria.
    pub by_cat: [HashMap<String, Vec<u32>>; 3],
    /// Nome normalizado → categorias originais; reconstruído com o mesmo epoch de `by_cat`.
    pub recommendation_categories: HashMap<String, Vec<(Kind, String)>>,
    /// Regra de prefixo comum da interface (`catnames.ts`), calculada uma vez por geração.
    pub recommendation_normalizer: iptv_core::recommendations::CategoryNormalizer,
    pub by_id: HashMap<String, (Kind, u32)>,
    pub by_number: HashMap<u32, u32>,
    /// Episódios Xtream (carregados sob demanda por série), em forma completa.
    pub episodes: HashMap<String, Rc<Vec<Episode>>>,
    /// Episódios de fontes M3U, em forma compacta (um bloco por fonte).
    pub m3u_eps: HashMap<String, Rc<EpBlock>>,
    pub accounts: HashMap<String, Account>,
    /// canais cujo número foi atribuído automaticamente (não veio de `tvg-chno`).
    auto_numbered: std::collections::HashSet<String>,
    index: Option<SearchIndex>,
    index_job: Option<IndexJob>,
    /// Muda a cada recarga do catálogo (invalida caches derivados, como a ordem por nota).
    pub epoch: u64,
}

struct IndexJob {
    kind: usize,
    pos: usize,
    builder: SearchIndexBuilder,
    renumber: Option<RenumberJob>,
    reserve_phase: u8,
}

/// Preserva a prioridade dos números explícitos sem percorrer os canais de uma vez.
#[derive(Default)]
struct RenumberJob {
    phase: u8,
    pos: usize,
    next: u32,
    used: std::collections::HashSet<u32>,
    auto: std::collections::HashSet<String>,
    retired: Option<std::collections::hash_set::IntoIter<String>>,
}

impl RenumberJob {
    fn step(&mut self, store: &mut Store, budget: usize) -> bool {
        let mut left = budget.max(1);
        while left > 0 && self.phase < 6 {
            if self.phase == 3 {
                if self.retired.as_mut().is_some_and(|old| old.next().is_some()) { left -= 1; continue; }
                self.retired = None;
                self.phase = 4;
                continue;
            }
            if self.pos == store.live.len() {
                self.pos = 0;
                self.phase += 1;
                if self.phase == 3 {
                    let old = std::mem::replace(&mut store.auto_numbered, std::mem::take(&mut self.auto));
                    self.retired = Some(old.into_iter());
                    store.by_number.clear();
                }
                continue;
            }
            let channel = &mut store.live[self.pos];
            match self.phase {
                0 => if let Some(number) = channel.number { if !store.auto_numbered.contains(&channel.id) { self.used.insert(number); } },
                1 => if store.auto_numbered.contains(&channel.id) {
                    match channel.number {
                        Some(number) if !self.used.contains(&number) => { self.used.insert(number); self.auto.insert(channel.id.clone()); }
                        _ => channel.number = None,
                    }
                },
                2 => if channel.number.is_none() {
                    if self.next == 0 { self.next = 1; }
                    if self.used.contains(&self.next) {
                        self.next += 1;
                        left -= 1;
                        continue;
                    }
                    channel.number = Some(self.next);
                    self.used.insert(self.next);
                    self.auto.insert(channel.id.clone());
                },
                phase => if let Some(number) = channel.number {
                    if store.auto_numbered.contains(&channel.id) == (phase == 5) {
                        store.by_number.entry(number).or_insert(self.pos as u32);
                    }
                },
            }
            self.pos += 1;
            left -= 1;
        }
        self.phase >= 6
    }
}

/// Uma geração retirada pode ser destruída em lotes após a troca atômica.
pub struct RetiredStore {
    store: Store,
    live: std::vec::IntoIter<Channel>,
    vod: std::vec::IntoIter<Vod>,
    series: std::vec::IntoIter<Series>,
    ids: std::collections::hash_map::IntoIter<String, (Kind, u32)>,
    auto: std::collections::hash_set::IntoIter<String>,
    m3u: std::collections::hash_map::IntoIter<String, Rc<EpBlock>>,
    active_eps: Option<crate::eps::RetiredEpBlock>,
    phase: u8,
}

impl RetiredStore {
    pub fn step(&mut self, budget: usize) -> bool {
        let mut left = budget.max(1);
        while left > 0 && self.phase < 7 {
            let consumed = match self.phase {
                0 => self.live.next().is_some(),
                1 => self.vod.next().is_some(),
                2 => self.series.next().is_some(),
                3 => self.ids.next().is_some(),
                4 => self.auto.next().is_some(),
                5 => {
                    if let Some(index) = self.store.index.as_mut() {
                        if !index.clear_step(left) { return false; }
                        self.store.index = None;
                    }
                    self.phase += 1;
                    return false;
                }
                _ => {
                    if let Some(block) = self.active_eps.as_mut() {
                        if !block.step(left) { return false; }
                        self.active_eps = None;
                        return false;
                    }
                    if let Some((_, block)) = self.m3u.next() {
                        if let Ok(block) = Rc::try_unwrap(block) { self.active_eps = Some(block.retire()); }
                        true
                    } else { false }
                }
            };
            if consumed { left -= 1; } else { self.phase += 1; }
        }
        self.phase >= 7
    }
}

impl Store {
    pub fn retire(mut self) -> RetiredStore {
        RetiredStore {
            live: std::mem::take(&mut self.live).into_iter(),
            vod: std::mem::take(&mut self.vod).into_iter(),
            series: std::mem::take(&mut self.series).into_iter(),
            ids: std::mem::take(&mut self.by_id).into_iter(),
            auto: std::mem::take(&mut self.auto_numbered).into_iter(),
            m3u: std::mem::take(&mut self.m3u_eps).into_iter(),
            active_eps: None,
            store: self, phase: 0,
        }
    }
    /// Inicia uma cópia da geração, preservando dados grandes compartilhados até a troca.
    pub fn merge_shell(&self, incoming: &Store, source: &str) -> Store {
        let prefix = format!("{source}:");
        let mut out = Store { epoch: self.epoch, accounts: self.accounts.clone(),
            episodes: self.episodes.iter().filter(|(id, _)| !id.starts_with(&prefix)).map(|(id, eps)| (id.clone(), Rc::clone(eps))).collect(),
            m3u_eps: self.m3u_eps.iter().filter(|(id, _)| id.as_str() != source).map(|(id, eps)| (id.clone(), Rc::clone(eps))).collect(),
            ..Store::default() };
        out.episodes.extend(incoming.episodes.iter().filter(|(id, _)| id.starts_with(&prefix))
            .map(|(id, eps)| (id.clone(), Rc::clone(eps))));
        for k in 0..3 {
            out.cats[k] = self.cats[k].clone();
            let known: std::collections::HashSet<_> = self.cats[k].iter().map(|c| &c.id).collect();
            out.cats[k].extend(incoming.cats[k].iter().filter(|c| !known.contains(&c.id)).cloned());
        }
        out
    }

    /// Copia um único item e mantém a origem automática do número dos canais existentes.
    pub fn merge_item(&mut self, from: &Store, kind: usize, pos: usize) {
        match kind {
            0 => { let item = &from.live[pos]; if from.is_auto_numbered(&item.id) { self.auto_numbered.insert(item.id.clone()); } self.live.push(item.clone()); }
            1 => self.vod.push(from.vod[pos].clone()),
            _ => self.series.push(from.series[pos].clone()),
        }
    }

    /// Inclui episódios carregados sob demanda enquanto a geração era construída.
    pub fn refresh_merge_aux(&mut self, old: &Store, source: &str) {
        let prefix = format!("{source}:");
        self.accounts = old.accounts.clone();
        self.episodes.retain(|id, _| id.starts_with(&prefix));
        self.episodes.extend(old.episodes.iter().filter(|(id, _)| !id.starts_with(&prefix))
            .map(|(id, eps)| (id.clone(), Rc::clone(eps))));
        self.m3u_eps.retain(|id, _| id == source);
        self.m3u_eps.extend(old.m3u_eps.iter().filter(|(id, _)| id.as_str() != source)
            .map(|(id, eps)| (id.clone(), Rc::clone(eps))));
    }
    /// Constrói a geração temporária em fatias antes de publicá-la.
    pub fn begin_incremental_index(&mut self) {
        self.epoch += 1;
        self.by_id.clear();
        // Evita rehash síncrono durante uma fatia de indexação de catálogo grande.
        self.by_id.reserve(self.live.len() + self.vod.len() + self.series.len());
        self.by_number.clear();
        for map in &mut self.by_cat {
            map.clear();
        }
        for k in 0..3 {
            self.category_names[k].clear();
            for category in &self.cats[k] { self.category_names[k].insert(category.id.clone(), category.name.clone()); }
        }
        self.index = None;
        self.index_job = Some(IndexJob {
            kind: 0,
            pos: 0,
            builder: SearchIndexBuilder::new(),
            renumber: Some(RenumberJob::default()),
            reserve_phase: 0,
        });
    }

    pub fn incremental_index_step(&mut self, budget: usize) -> Result<bool, String> {
        let mut job = self.index_job.take().ok_or("índice não iniciado")?;
        if job.reserve_phase < 9 {
            let total = self.live.len() + self.vod.len() + self.series.len();
            match job.reserve_phase {
                0..=5 => job.builder.reserve_step(job.reserve_phase, total),
                6 => job.renumber.as_mut().unwrap().used.reserve(self.live.len()),
                7 => job.renumber.as_mut().unwrap().auto.reserve(self.live.len()),
                _ => self.by_number.reserve(self.live.len()),
            }
            job.reserve_phase += 1;
            self.index_job = Some(job);
            return Ok(false);
        }
        if let Some(renumber) = job.renumber.as_mut() {
            if !renumber.step(self, budget) { self.index_job = Some(job); return Ok(false); }
            job.renumber = None;
            self.index_job = Some(job);
            return Ok(false);
        }
        let mut remaining = budget.max(1);
        while job.kind < 3 && remaining > 0 {
            let item = match job.kind {
                0 => self.live.get(job.pos).map(|x| {
                    (
                        x.id.clone(),
                        x.name.clone(),
                        x.number,
                        x.category_id.clone(),
                    )
                }),
                1 => self
                    .vod
                    .get(job.pos)
                    .map(|x| (x.id.clone(), x.title.clone(), None, x.category_id.clone())),
                _ => self
                    .series
                    .get(job.pos)
                    .map(|x| (x.id.clone(), x.title.clone(), None, x.category_id.clone())),
            };
            if let Some((id, name, number, category)) = item {
                let kind = [Kind::Live, Kind::Vod, Kind::Series][job.kind];
                self.by_id.insert(id.clone(), (kind, job.pos as u32));
                self.by_cat[job.kind]
                    .entry(category.unwrap_or_default())
                    .or_default()
                    .push(job.pos as u32);
                job.builder.push(SearchItem { id, name, number });
                job.pos += 1;
                remaining -= 1;
            } else {
                job.kind += 1;
                job.pos = 0;
            }
        }
        if job.kind < 3 || !job.builder.step(remaining.max(1)) {
            self.index_job = Some(job);
            return Ok(false);
        }
        self.index = Some(job.builder.finish().ok_or("índice incompleto")?);
        for k in 0..3 {
            let map = &self.by_cat[k];
            self.cats[k].retain(|c| map.contains_key(&c.id));
            for (i, c) in self.cats[k].iter_mut().enumerate() {
                c.order = i as u32;
            }
        }
        self.rebuild_recommendation_categories();
        Ok(true)
    }

    /// Índices mínimos para associar favoritos em uma geração temporária, sem renumerar canais.
    pub fn prepare_favorite_identity_index(&mut self) {
        self.by_id.clear();
        for (i, c) in self.live.iter().enumerate() { self.by_id.insert(c.id.clone(), (Kind::Live, i as u32)); }
        for (i, v) in self.vod.iter().enumerate() { self.by_id.insert(v.id.clone(), (Kind::Vod, i as u32)); }
        for (i, s) in self.series.iter().enumerate() { self.by_id.insert(s.id.clone(), (Kind::Series, i as u32)); }
        for k in 0..3 {
            self.category_names[k].clear();
            for c in &self.cats[k] { self.category_names[k].insert(c.id.clone(), c.name.clone()); }
        }
    }
    pub fn is_auto_numbered(&self, id: &str) -> bool {
        self.auto_numbered.contains(id)
    }

    pub fn len(&self, kind: Kind) -> usize {
        match kind {
            Kind::Live => self.live.len(),
            Kind::Vod => self.vod.len(),
            Kind::Series => self.series.len(),
        }
    }

    /// Nome que a interface mostra para a categoria (o id quando não há nome, como nas listas M3U).
    pub fn display_category(&self, kind: Kind, id: &str) -> String {
        self.category_name(kind, id).unwrap_or(id).to_string()
    }

    /// Reconstrói o índice de recomendação pelo nome exibido (prefixo comum removido como em
    /// `displayCategoryNames`), igual ao do núcleo nativo; chamado ao fim de cada indexação.
    fn rebuild_recommendation_categories(&mut self) {
        use iptv_core::recommendations::CategoryNormalizer;
        let names = |k: usize| self.cats[k].iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
        let normalizer = CategoryNormalizer::new(names(Kind::Vod as usize), names(Kind::Series as usize));
        self.recommendation_categories.clear();
        for kind in [Kind::Vod, Kind::Series] {
            let mut keys: Vec<_> = self.by_cat[kind as usize].keys().collect();
            keys.sort_unstable();
            for id in keys {
                let name = self.category_name(kind, id).unwrap_or(id);
                let normalized = normalizer.normalize(name, kind == Kind::Series);
                if !normalized.is_empty() {
                    self.recommendation_categories.entry(normalized).or_default().push((kind, id.clone()));
                }
            }
        }
        self.recommendation_normalizer = normalizer;
    }

    pub fn category_name(&self, kind: Kind, id: &str) -> Option<&str> {
        self.category_names[kind as usize].get(id).map(String::as_str)
    }

    pub fn category_of(&self, kind: Kind, pos: u32) -> Option<&str> {
        let p = pos as usize;
        match kind {
            Kind::Live => self.live.get(p)?.category_id.as_deref(),
            Kind::Vod => self.vod.get(p)?.category_id.as_deref(),
            Kind::Series => self.series.get(p)?.category_id.as_deref(),
        }
    }

    /// Episódios de uma série (Xtream: o que `get_series_info` trouxe; M3U: remontados do bloco
    /// compacto). `None` = ainda não carregados.
    pub fn episodes_of(&self, series_id: &str) -> Option<Vec<Episode>> {
        if let Some(v) = self.episodes.get(series_id) {
            return Some((**v).clone());
        }
        self.m3u_eps.values().find_map(|b| b.episodes(series_id))
    }

    /// Total de episódios conhecidos da série (Xtream carregado ou bloco M3U); `None` se ainda não vieram.
    pub fn episode_total(&self, series_id: &str) -> Option<usize> {
        if let Some(v) = self.episodes.get(series_id) {
            return Some(v.len());
        }
        self.m3u_eps.values().find_map(|b| b.total(series_id))
    }

    /// Procura um episódio pelo id `ep:<série>:<resto>` (o id da série pode conter `:`).
    pub fn find_episode(&self, id: &str) -> Option<Episode> {
        let rest = id.strip_prefix("ep:")?;
        rest.match_indices(':').find_map(|(i, _)| {
            let sid = &rest[..i];
            if let Some(e) = self
                .episodes
                .get(sid)
                .and_then(|l| l.iter().find(|e| e.id == id))
            {
                return Some(e.clone());
            }
            self.m3u_eps.values().find_map(|b| b.find(sid, id))
        })
    }

    /// Remove tudo que pertence a uma fonte (antes de recarregar ou ao excluir).
    pub fn remove_source(&mut self, source_id: &str) {
        self.drop_items(source_id);
        self.accounts.remove(source_id);
        self.reindex();
    }

    /// Remove os itens da fonte sem reconstruir índices (o chamador chama `reindex`).
    pub fn drop_items(&mut self, source_id: &str) {
        for c in self.live.iter().filter(|c| c.source_id == source_id) {
            self.auto_numbered.remove(&c.id);
        }
        self.live.retain(|c| c.source_id != source_id);
        self.vod.retain(|c| c.source_id != source_id);
        self.series.retain(|c| c.source_id != source_id);
        let prefix = format!("{source_id}:");
        self.episodes.retain(|k, _| !k.starts_with(&prefix));
        self.m3u_eps.remove(source_id);
    }

    /// Reconstrói índices auxiliares após qualquer carga.
    pub fn reindex(&mut self) {
        self.epoch += 1;
        for k in 0..3 {
            self.category_names[k].clear();
            for c in &self.cats[k] { self.category_names[k].insert(c.id.clone(), c.name.clone()); }
        }
        self.by_id.clear();
        self.by_number.clear();
        for m in &mut self.by_cat {
            m.clear();
        }
        self.index = None;
        self.index_job = None;

        self.renumber_live();
        for (i, c) in self.live.iter().enumerate() {
            let i = i as u32;
            self.by_id.insert(c.id.clone(), (Kind::Live, i));
            self.by_cat[0]
                .entry(c.category_id.clone().unwrap_or_default())
                .or_default()
                .push(i);
        }
        for (i, v) in self.vod.iter().enumerate() {
            self.by_id.insert(v.id.clone(), (Kind::Vod, i as u32));
            self.by_cat[1]
                .entry(v.category_id.clone().unwrap_or_default())
                .or_default()
                .push(i as u32);
        }
        for (i, s) in self.series.iter().enumerate() {
            self.by_id.insert(s.id.clone(), (Kind::Series, i as u32));
            self.by_cat[2]
                .entry(s.category_id.clone().unwrap_or_default())
                .or_default()
                .push(i as u32);
        }
        // categorias sem itens somem; ordem estável
        for k in 0..3 {
            let map = &self.by_cat[k];
            self.cats[k].retain(|c| map.contains_key(&c.id));
            for (i, c) in self.cats[k].iter_mut().enumerate() {
                c.order = i as u32;
            }
        }
        self.rebuild_recommendation_categories();
    }

    /// Numeração dos canais: números explícitos (`tvg-chno`) têm prioridade absoluta; os
    /// automáticos mantêm o número anterior quando não colide (estabilidade entre cargas) e,
    /// senão, recebem o menor número livre. `by_number` prefere sempre o canal explícito.
    fn renumber_live(&mut self) {
        let mut used: std::collections::HashSet<u32> = std::collections::HashSet::new();
        // 1) explícitos
        for c in &self.live {
            if let Some(n) = c.number {
                if !self.auto_numbered.contains(&c.id) {
                    used.insert(n);
                }
            }
        }
        // 2) automáticos anteriores que continuam livres; os demais voltam a "sem número"
        let mut still_auto: std::collections::HashSet<String> = std::collections::HashSet::new();
        for c in &mut self.live {
            if self.auto_numbered.contains(&c.id) {
                match c.number {
                    Some(n) if !used.contains(&n) => {
                        used.insert(n);
                        still_auto.insert(c.id.clone());
                    }
                    _ => c.number = None,
                }
            }
        }
        // 3) novos sem número: sequência pulando os já usados
        let mut next = 1u32;
        for c in &mut self.live {
            if c.number.is_none() {
                while used.contains(&next) {
                    next += 1;
                }
                c.number = Some(next);
                used.insert(next);
                still_auto.insert(c.id.clone());
            }
        }
        self.auto_numbered = still_auto;
        // by_number: explícitos primeiro, depois automáticos
        self.by_number.clear();
        for pass_auto in [false, true] {
            for (i, c) in self.live.iter().enumerate() {
                if let Some(n) = c.number {
                    if self.auto_numbered.contains(&c.id) == pass_auto {
                        self.by_number.entry(n).or_insert(i as u32);
                    }
                }
            }
        }
    }

    /// Constrói o índice de busca agora (chamado ao fim de cada carga para que a primeira
    /// consulta já seja instantânea).
    pub fn prepare_search(&mut self) {
        self.search_index();
    }

    /// Índice de busca (construído sob demanda e descartado a cada recarga).
    pub fn search_index(&mut self) -> &SearchIndex {
        if self.index.is_none() {
            let items = self
                .live
                .iter()
                .map(|c| SearchItem {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    number: c.number,
                })
                .chain(self.vod.iter().map(|v| SearchItem {
                    id: v.id.clone(),
                    name: v.title.clone(),
                    number: None,
                }))
                .chain(self.series.iter().map(|s| SearchItem {
                    id: s.id.clone(),
                    name: s.title.clone(),
                    number: None,
                }));
            self.index = Some(SearchIndex::build(items));
        }
        self.index.as_ref().expect("índice recém-construído")
    }
}
