//! Catálogo em memória: canais, filmes, séries, episódios e índices. Nada aqui é serializado
//! por inteiro; as páginas são recortadas sob demanda (listas de 80+ MB não cruzam a ponte).

use std::collections::HashMap;

use iptv_core::model::{Category, CategoryKind, Channel, Episode, Series, Vod};
use iptv_core::search::{SearchIndex, SearchItem};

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
    /// categoria → posições; a chave "" agrupa os itens sem categoria.
    pub by_cat: [HashMap<String, Vec<u32>>; 3],
    pub by_id: HashMap<String, (Kind, u32)>,
    pub by_number: HashMap<u32, u32>,
    pub episodes: HashMap<String, Vec<Episode>>,
    pub accounts: HashMap<String, Account>,
    index: Option<SearchIndex>,
}

impl Store {
    pub fn len(&self, kind: Kind) -> usize {
        match kind {
            Kind::Live => self.live.len(),
            Kind::Vod => self.vod.len(),
            Kind::Series => self.series.len(),
        }
    }

    pub fn category_name(&self, kind: Kind, id: &str) -> Option<&str> {
        self.cats[kind as usize]
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
    }

    pub fn category_of(&self, kind: Kind, pos: u32) -> Option<&str> {
        let p = pos as usize;
        match kind {
            Kind::Live => self.live.get(p)?.category_id.as_deref(),
            Kind::Vod => self.vod.get(p)?.category_id.as_deref(),
            Kind::Series => self.series.get(p)?.category_id.as_deref(),
        }
    }

    /// Remove tudo que pertence a uma fonte (antes de recarregar ou ao excluir).
    pub fn remove_source(&mut self, source_id: &str) {
        self.drop_items(source_id);
        self.accounts.remove(source_id);
        self.reindex();
    }

    /// Remove os itens da fonte sem reconstruir índices (o chamador chama `reindex`).
    pub fn drop_items(&mut self, source_id: &str) {
        self.live.retain(|c| c.source_id != source_id);
        self.vod.retain(|c| c.source_id != source_id);
        self.series.retain(|c| c.source_id != source_id);
        let prefix = format!("{source_id}:");
        self.episodes.retain(|k, _| !k.starts_with(&prefix));
    }

    /// Reconstrói índices auxiliares após qualquer carga.
    pub fn reindex(&mut self) {
        self.by_id.clear();
        self.by_number.clear();
        for m in &mut self.by_cat {
            m.clear();
        }
        self.index = None;

        // numeração dos canais sem `tvg-chno`: sequencial, pulando números já usados
        let mut used: std::collections::HashSet<u32> =
            self.live.iter().filter_map(|c| c.number).collect();
        let mut next = 1u32;
        for c in &mut self.live {
            if c.number.is_none() {
                while used.contains(&next) {
                    next += 1;
                }
                c.number = Some(next);
                used.insert(next);
            }
        }
        for (i, c) in self.live.iter().enumerate() {
            let i = i as u32;
            self.by_id.insert(c.id.clone(), (Kind::Live, i));
            if let Some(n) = c.number {
                self.by_number.entry(n).or_insert(i);
            }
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
