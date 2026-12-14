//! Episódios de uma fonte M3U em forma compacta (uma playlist de 300 mil entradas tem ~260 mil
//! episódios; como `Episode` com 4 `String`s isso custava ~450 B cada, ~115 MB).
//!
//! Cada episódio vira um registro de 28 bytes: título e sufixo da URL ficam num único arenal de
//! texto; o prefixo da URL (esquema + host + `/série/usuário/senha/`), idêntico em quase todas as
//! entradas, é guardado uma só vez numa tabela. O `Episode` completo (id, URL, extensão) é
//! remontado sob demanda, só para os episódios que a UI pede.
//!
//! As credenciais embutidas na URL ficam apenas na tabela de prefixos.

use std::collections::HashMap;

use iptv_core::m3u::stable_id;
use iptv_core::model::Episode;

/// Registro de um episódio (28 bytes).
#[derive(Clone, Copy)]
struct CEp {
    title_off: u32,
    title_len: u32,
    url_off: u32,
    url_len: u32,
    series: u32,
    number: u32,
    season: u16,
    /// Índice em `prefixes` (0 = sem prefixo: a URL inteira está no sufixo).
    prefix: u16,
}

/// Episódios de uma fonte, agrupados por série (ordenados por temporada e número).
#[derive(Default)]
pub struct EpBlock {
    arena: String,
    /// `prefixes[0]` é sempre "".
    prefixes: Vec<String>,
    prefix_ids: HashMap<String, u16>,
    recs: Vec<CEp>,
    /// Ids das séries, por posição local.
    series: Vec<String>,
    series_ix: HashMap<String, u32>,
    /// Intervalo de `recs` de cada série (válido depois de `finish`).
    ranges: Vec<(u32, u32)>,
    /// Episódios já recebidos por série (numeração dos que vêm sem número).
    counts: Vec<u32>,
}

/// Prefixo = tudo até a última `/`; sufixo = o resto (ex.: `123.mkv`).
fn split_url(url: &str) -> (&str, &str) {
    match url.rfind('/') {
        Some(i) => url.split_at(i + 1),
        None => ("", url),
    }
}

impl EpBlock {
    pub fn new() -> Self {
        Self {
            prefixes: vec![String::new()],
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.recs.is_empty()
    }

    pub fn cache_page(&self, offset: usize, limit: usize) -> Vec<Episode> {
        self.recs
            .iter()
            .skip(offset)
            .take(limit)
            .map(|r| self.build(&self.series[r.series as usize], r))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.recs.len()
    }

    /// Posição local de uma série (cria se for nova).
    pub fn series_slot(&mut self, series_id: &str) -> u32 {
        if let Some(s) = self.series_ix.get(series_id) {
            return *s;
        }
        let slot = self.series.len() as u32;
        self.series.push(series_id.to_string());
        self.series_ix.insert(series_id.to_string(), slot);
        self.counts.push(0);
        slot
    }

    pub fn series_id(&self, slot: u32) -> &str {
        &self.series[slot as usize]
    }

    /// Quantos episódios a série já tem (para numerar os que não trazem número).
    pub fn count_of(&self, slot: u32) -> u32 {
        self.counts[slot as usize]
    }

    fn text(&self, off: u32, len: u32) -> &str {
        &self.arena[off as usize..(off + len) as usize]
    }

    fn prefix_id(&mut self, prefix: &str) -> u16 {
        if prefix.is_empty() {
            return 0;
        }
        if let Some(i) = self.prefix_ids.get(prefix) {
            return *i;
        }
        // tabela cheia: o episódio guarda a URL inteira como sufixo
        let Ok(i) = u16::try_from(self.prefixes.len()) else {
            return 0;
        };
        self.prefixes.push(prefix.to_string());
        self.prefix_ids.insert(prefix.to_string(), i);
        i
    }

    pub fn push(&mut self, slot: u32, season: u32, number: u32, title: &str, url: &str) {
        let (prefix, suffix) = split_url(url);
        let prefix_id = self.prefix_id(prefix);
        let suffix = if prefix_id == 0 { url } else { suffix };
        let title_off = self.arena.len() as u32;
        self.arena.push_str(title);
        let url_off = self.arena.len() as u32;
        self.arena.push_str(suffix);
        self.recs.push(CEp {
            title_off,
            title_len: title.len() as u32,
            url_off,
            url_len: suffix.len() as u32,
            series: slot,
            number,
            season: season.min(u32::from(u16::MAX)) as u16,
            prefix: prefix_id,
        });
        self.counts[slot as usize] += 1;
    }

    /// Ordena (série, temporada, número, título) e calcula o intervalo de cada série.
    pub fn finish(&mut self) {
        let mut recs = std::mem::take(&mut self.recs);
        {
            let this = &*self;
            recs.sort_by(|a, b| {
                (a.series, a.season, a.number)
                    .cmp(&(b.series, b.season, b.number))
                    .then_with(|| {
                        this.text(a.title_off, a.title_len)
                            .cmp(this.text(b.title_off, b.title_len))
                    })
            });
        }
        let mut ranges = vec![(0u32, 0u32); self.series.len()];
        let mut i = 0usize;
        while i < recs.len() {
            let s = recs[i].series;
            let mut j = i;
            while j < recs.len() && recs[j].series == s {
                j += 1;
            }
            ranges[s as usize] = (i as u32, j as u32);
            i = j;
        }
        recs.shrink_to_fit();
        self.arena.shrink_to_fit();
        self.recs = recs;
        self.ranges = ranges;
    }

    fn url_of(&self, r: &CEp) -> String {
        format!(
            "{}{}",
            self.prefixes[r.prefix as usize],
            self.text(r.url_off, r.url_len)
        )
    }

    fn build(&self, series_id: &str, r: &CEp) -> Episode {
        let url = self.url_of(r);
        Episode {
            id: format!("ep:{series_id}:{}", stable_id(&url)),
            series_id: series_id.to_string(),
            season: u32::from(r.season),
            number: r.number,
            title: self.text(r.title_off, r.title_len).to_string(),
            duration_secs: None,
            container: crate::engine::extension_of(&url),
            url,
        }
    }

    fn range_of(&self, series_id: &str) -> Option<&[CEp]> {
        let slot = *self.series_ix.get(series_id)?;
        let (a, b) = *self.ranges.get(slot as usize)?;
        (b > a).then(|| &self.recs[a as usize..b as usize])
    }

    /// Episódios da série, já ordenados.
    pub fn episodes(&self, series_id: &str) -> Option<Vec<Episode>> {
        let r = self.range_of(series_id)?;
        Some(r.iter().map(|e| self.build(series_id, e)).collect())
    }

    /// Procura um episódio pelo id (`ep:<série>:<hash da URL>`).
    pub fn find(&self, series_id: &str, id: &str) -> Option<Episode> {
        let r = self.range_of(series_id)?;
        r.iter()
            .map(|e| self.build(series_id, e))
            .find(|e| e.id == id)
    }

    /// Bytes aproximados em uso (diagnóstico).
    pub fn approx_bytes(&self) -> usize {
        self.arena.len()
            + self.recs.len() * std::mem::size_of::<CEp>()
            + self.prefixes.iter().map(String::len).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_ida_e_volta_com_prefixo_comum() {
        let mut b = EpBlock::new();
        let s = b.series_slot("f:m3u-1");
        b.push(
            s,
            1,
            2,
            "Série S01E02",
            "http://h.invalid/series/u/p/22.mkv",
        );
        b.push(
            s,
            1,
            1,
            "Série S01E01",
            "http://h.invalid/series/u/p/21.mkv",
        );
        let s2 = b.series_slot("f:m3u-2");
        b.push(
            s2,
            1,
            1,
            "Outra S01E01",
            "http://h.invalid/series/u/p/31.mp4",
        );
        b.finish();
        assert_eq!(b.prefixes.len(), 2, "prefixo único guardado uma vez");
        let eps = b.episodes("f:m3u-1").unwrap();
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].number, 1);
        assert_eq!(eps[0].url, "http://h.invalid/series/u/p/21.mkv");
        assert_eq!(eps[0].container.as_deref(), Some("mkv"));
        assert_eq!(eps[0].id, format!("ep:f:m3u-1:{}", stable_id(&eps[0].url)));
        assert!(b.find("f:m3u-1", &eps[1].id).is_some());
        assert!(b.find("f:m3u-2", &eps[1].id).is_none());
        assert!(b.episodes("nada").is_none());
    }

    #[test]
    fn t_url_sem_barra_e_vazia() {
        let mut b = EpBlock::new();
        let s = b.series_slot("a");
        b.push(s, 1, 1, "x", "semBarra");
        b.finish();
        assert_eq!(b.episodes("a").unwrap()[0].url, "semBarra");
    }
}
