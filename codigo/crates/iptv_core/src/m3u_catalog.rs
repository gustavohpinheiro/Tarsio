// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Catálogo completo (ao vivo, filmes, séries e episódios) a partir de uma lista M3U.
//!
//! A classificação de cada entrada vem de [`crate::episode::classify`] (a mesma do motor wasm):
//! pela URL (`/live/`, `/movie/`, `/series/`), pela extensão de vídeo e pelo marcador de episódio
//! no título (`S01E02`, `T01 E02`, `1x02`). Episódios do mesmo nome de série (comparado sem
//! acento/caixa/pontuação) são agrupados numa série; episódios sem número são numerados na ordem.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::episode::{classify, extension_of, series_hash, series_key, EntryClass, ParsedEpisode};
use crate::m3u::{entry_to_channel, stable_id, M3uEntry};
use crate::model::{Category, CategoryKind, Channel, Episode, Series, Vod};

/// Conteúdo classificado de uma lista M3U.
#[derive(Debug, Clone, Default)]
pub struct M3uCatalog {
    pub categories: Vec<Category>,
    pub channels: Vec<Channel>,
    pub vod: Vec<Vod>,
    pub series: Vec<Series>,
    pub episodes: Vec<Episode>,
}

/// Id da série de uma lista M3U (único por fonte; a fonte é outra coluna no banco).
pub fn series_id_for(key: &str) -> String {
    format!("m3u-{}", series_hash(key))
}

/// Id do episódio: `e` + hash da URL (a mesma URL é o mesmo episódio).
pub fn episode_id_for(url: &str) -> String {
    format!("e{}", stable_id(url))
}

/// Dados mínimos de uma entrada que não é canal ao vivo: (título, URL, grupo).
type Raw<'a> = (&'a str, &'a str, Option<&'a str>);

/// Monta um [`M3uCatalog`] entrada a entrada.
pub struct M3uCatalogBuilder {
    source_id: String,
    header: BTreeMap<String, String>,
    seen: HashSet<(CategoryKind, String)>,
    /// Nome dobrado da série -> posição em `out.series`.
    series_ix: HashMap<String, usize>,
    /// Episódios já recebidos por série (numera os que vêm sem número).
    series_eps: Vec<u32>,
    out: M3uCatalog,
}

impl M3uCatalogBuilder {
    pub fn new(source_id: &str) -> Self {
        Self {
            source_id: source_id.to_string(),
            header: BTreeMap::new(),
            seen: HashSet::new(),
            series_ix: HashMap::new(),
            series_eps: Vec::new(),
            out: M3uCatalog::default(),
        }
    }

    /// Atributos do cabeçalho `#EXTM3U` (padrões de catch-up e `tvg-shift` dos canais).
    pub fn set_header(&mut self, header: BTreeMap<String, String>) {
        self.header = header;
    }

    /// Categoria (por tipo) do grupo; o id é o próprio nome do grupo, na ordem de aparição.
    fn category(&mut self, kind: CategoryKind, group: Option<&str>) -> Option<String> {
        let g = group.filter(|g| !g.trim().is_empty())?;
        if self.seen.insert((kind, g.to_string())) {
            let order = self
                .out
                .categories
                .iter()
                .filter(|c| c.kind == kind)
                .count();
            self.out.categories.push(Category {
                id: g.to_string(),
                name: g.to_string(),
                kind,
                order: order as u32,
                hidden: false,
                locked: false,
            });
        }
        Some(g.to_string())
    }

    /// Classifica e acrescenta uma entrada da lista.
    pub fn push_entry(&mut self, e: &M3uEntry) {
        let (class, parsed) = classify(&e.url, &e.title);
        if class == EntryClass::Live {
            let mut ch = entry_to_channel(e, &self.source_id, &self.header);
            ch.category_id = self.category(CategoryKind::Live, e.group.as_deref());
            self.out.channels.push(ch);
        } else {
            let logo = e.attrs.get("tvg-logo").filter(|s| !s.is_empty()).cloned();
            self.push_vod_or_episode(class, parsed, (&e.title, &e.url, e.group.as_deref()), logo);
        }
    }

    /// Reclassifica um canal já importado como ao vivo (bancos anteriores à classificação):
    /// só título, URL, grupo e logo estão disponíveis. Canais ao vivo voltam como estão.
    pub fn push_channel(&mut self, mut ch: Channel) {
        let (class, parsed) = classify(&ch.url, &ch.name);
        if class == EntryClass::Live {
            ch.category_id = self.category(CategoryKind::Live, ch.group.as_deref());
            self.out.channels.push(ch);
        } else {
            let (title, url, group, logo) = (ch.name, ch.url, ch.group, ch.logo);
            self.push_vod_or_episode(class, parsed, (&title, &url, group.as_deref()), logo);
        }
    }

    fn push_vod_or_episode(
        &mut self,
        class: EntryClass,
        parsed: Option<ParsedEpisode>,
        (title, url, group): Raw<'_>,
        logo: Option<String>,
    ) {
        if class == EntryClass::Movie {
            let category_id = self.category(CategoryKind::Vod, group);
            self.out.vod.push(Vod {
                id: stable_id(url),
                source_id: self.source_id.clone(),
                title: title.to_string(),
                cover: logo,
                plot: None,
                year: None,
                rating: None,
                duration_secs: None,
                container: extension_of(url),
                category_id,
                url: url.to_string(),
            });
            return;
        }
        let (name, season, number, ep_title) = match parsed {
            Some(p) => (p.series, p.season, p.number, p.title),
            None => (title.to_string(), 1, 0, String::new()),
        };
        let key = series_key(&name);
        let ix = match self.series_ix.get(&key) {
            Some(i) => *i,
            None => {
                let category_id = self.category(CategoryKind::Series, group);
                let i = self.out.series.len();
                self.out.series.push(Series {
                    id: series_id_for(&key),
                    source_id: self.source_id.clone(),
                    title: name,
                    cover: logo,
                    plot: None,
                    rating: None,
                    category_id,
                });
                self.series_eps.push(0);
                self.series_ix.insert(key, i);
                i
            }
        };
        let number = if number == 0 {
            self.series_eps[ix] + 1
        } else {
            number
        };
        self.series_eps[ix] += 1;
        let ep_title = if ep_title.is_empty() {
            title.to_string()
        } else {
            ep_title
        };
        self.out.episodes.push(Episode {
            id: episode_id_for(url),
            series_id: self.out.series[ix].id.clone(),
            season,
            number,
            title: ep_title,
            duration_secs: None,
            container: extension_of(url),
            url: url.to_string(),
        });
    }

    /// Conclui: episódios ordenados por série (na ordem das séries), temporada, número e título.
    pub fn finish(mut self) -> M3uCatalog {
        let order: HashMap<String, usize> = self
            .out
            .series
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.clone(), i))
            .collect();
        self.out.episodes.sort_by(|a, b| {
            (order[&a.series_id], a.season, a.number)
                .cmp(&(order[&b.series_id], b.season, b.number))
                .then_with(|| a.title.cmp(&b.title))
        });
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m3u::parse_catalog;

    const LISTA: &str = "#EXTM3U\n\
#EXTINF:-1 tvg-logo=\"http://i.invalid/a.png\" group-title=\"Canais\",Canal Um\nhttp://h.invalid/live/u/p/1.ts\n\
#EXTINF:-1 group-title=\"Ação\",Filme Bom (2020)\nhttp://h.invalid/movie/u/p/2.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E02 - O Plano\nhttp://h.invalid/series/u/p/4.mkv\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E01\nhttp://h.invalid/series/u/p/3.mkv\n\
#EXTINF:-1 group-title=\"Séries\",casa de papel S02E01\nhttp://h.invalid/series/u/p/5.mkv\n";

    #[test]
    fn classifica_e_agrupa() {
        let c = parse_catalog(LISTA.as_bytes(), None, "src").catalog;
        assert_eq!((c.channels.len(), c.vod.len(), c.series.len()), (1, 1, 1));
        assert_eq!(c.episodes.len(), 3);
        assert_eq!(c.series[0].title, "Casa de Papel");
        let ns: Vec<(u32, u32)> = c.episodes.iter().map(|e| (e.season, e.number)).collect();
        assert_eq!(ns, vec![(1, 1), (1, 2), (2, 1)]);
        assert_eq!(c.episodes[1].title, "O Plano");
        assert!(c.episodes.iter().all(|e| e.series_id == c.series[0].id));
        let kinds: Vec<CategoryKind> = c.categories.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            vec![CategoryKind::Live, CategoryKind::Vod, CategoryKind::Series]
        );
        assert_eq!(c.vod[0].category_id.as_deref(), Some("Ação"));
    }
}
