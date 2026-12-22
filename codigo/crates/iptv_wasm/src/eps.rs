// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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

struct EpFinishJob {
    source: Vec<CEp>,
    dest: Vec<CEp>,
    width: usize,
    left: usize,
    middle: usize,
    right: usize,
    end: usize,
    ranges: Vec<(u32, u32)>,
    range_pos: usize,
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
    finish_job: Option<EpFinishJob>,
    cached_range_pos: Option<usize>,
}

pub struct RetiredEpBlock {
    _block: EpBlock,
    prefixes: std::vec::IntoIter<String>,
    prefix_ids: std::collections::hash_map::IntoIter<String, u16>,
    series: std::vec::IntoIter<String>,
    series_ix: std::collections::hash_map::IntoIter<String, u32>,
    phase: u8,
}

impl RetiredEpBlock {
    pub fn step(&mut self, budget: usize) -> bool {
        let mut left = budget.max(1);
        while left > 0 && self.phase < 4 {
            let item = match self.phase {
                0 => self.prefixes.next().is_some(),
                1 => self.prefix_ids.next().is_some(),
                2 => self.series.next().is_some(),
                _ => self.series_ix.next().is_some(),
            };
            if item { left -= 1; } else { self.phase += 1; }
        }
        self.phase == 4
    }
}

/// Prefixo = tudo até a última `/`; sufixo = o resto (ex.: `123.mkv`).
fn split_url(url: &str) -> (&str, &str) {
    match url.rfind('/') {
        Some(i) => url.split_at(i + 1),
        None => ("", url),
    }
}

impl EpBlock {
    pub(crate) fn reserve_records(&mut self, count: usize) { self.recs.reserve_exact(count); }
    pub(crate) fn reserve_arena(&mut self, bytes: usize) { self.arena.reserve_exact(bytes); }
    pub(crate) fn arena_bytes(&self) -> usize { self.arena.len() }
    pub(crate) fn reserve_series(&mut self, count: usize) {
        self.series.reserve_exact(count);
        self.counts.reserve_exact(count);
        self.series_ix.reserve(count);
    }
    pub fn retire(mut self) -> RetiredEpBlock {
        RetiredEpBlock {
            prefixes: std::mem::take(&mut self.prefixes).into_iter(),
            prefix_ids: std::mem::take(&mut self.prefix_ids).into_iter(),
            series: std::mem::take(&mut self.series).into_iter(),
            series_ix: std::mem::take(&mut self.series_ix).into_iter(),
            _block: self, phase: 0,
        }
    }
    /// Ordena por intercalação em passos limitados e monta os intervalos em seguida.
    pub fn finish_step(&mut self, budget: usize) -> bool {
        if self.finish_job.is_none() {
            let source = std::mem::take(&mut self.recs);
            let len = source.len();
            self.finish_job = Some(EpFinishJob {
                source,
                dest: Vec::with_capacity(len),
                width: 1,
                left: 0,
                middle: len.min(1),
                right: len.min(1),
                end: len.min(2),
                ranges: vec![(0, 0); self.series.len()],
                range_pos: 0,
            });
        }
        let job = self.finish_job.as_mut().expect("trabalho iniciado");
        let len = job.source.len();
        let arena = &self.arena;
        let mut remaining = budget.max(1);
        while remaining > 0 && job.width < len {
            if job.left == job.middle && job.right == job.end {
                if job.end == len {
                    std::mem::swap(&mut job.source, &mut job.dest);
                    job.dest.clear();
                    job.width = job.width.saturating_mul(2);
                    if job.width >= len { break; }
                    job.left = 0;
                } else {
                    job.left = job.end;
                }
                job.middle = job.left.saturating_add(job.width).min(len);
                job.right = job.middle;
                job.end = job.middle.saturating_add(job.width).min(len);
            }
            let take_left = if job.left == job.middle {
                false
            } else if job.right == job.end {
                true
            } else {
                let a = job.source[job.left];
                let b = job.source[job.right];
                let title = |r: CEp| &arena[r.title_off as usize..(r.title_off + r.title_len) as usize];
                (a.series, a.season, a.number).cmp(&(b.series, b.season, b.number))
                    .then_with(|| title(a).cmp(title(b))).is_le()
            };
            if take_left { job.dest.push(job.source[job.left]); job.left += 1; }
            else { job.dest.push(job.source[job.right]); job.right += 1; }
            remaining -= 1;
        }
        while remaining > 0 && job.width >= len && job.range_pos < len {
            let i = job.range_pos;
            let slot = job.source[i].series as usize;
            if i == 0 || job.source[i - 1].series as usize != slot { job.ranges[slot].0 = i as u32; }
            job.ranges[slot].1 = (i + 1) as u32;
            job.range_pos += 1;
            remaining -= 1;
        }
        if job.width >= len && job.range_pos == len {
            let job = self.finish_job.take().expect("trabalho iniciado");
            self.recs = job.source;
            self.ranges = job.ranges;
            return true;
        }
        false
    }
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

    /// As páginas do cache já vêm na ordem produzida por `finish`.
    pub fn finish_cached_step(&mut self, budget: usize) -> bool {
        let mut pos = match self.cached_range_pos {
            Some(pos) => pos,
            None => {
                self.ranges = vec![(0, 0); self.series.len()];
                0
            }
        };
        let end = pos.saturating_add(budget.max(1)).min(self.recs.len());
        while pos < end {
            let slot = self.recs[pos].series as usize;
            if pos == 0 || self.recs[pos - 1].series as usize != slot {
                self.ranges[slot].0 = pos as u32;
            }
            self.ranges[slot].1 = (pos + 1) as u32;
            pos += 1;
        }
        if pos == self.recs.len() {
            self.cached_range_pos = None;
            true
        } else {
            self.cached_range_pos = Some(pos);
            false
        }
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

    /// Quantos episódios a série tem neste bloco, sem materializá-los.
    pub fn total(&self, series_id: &str) -> Option<usize> {
        self.range_of(series_id).map(<[CEp]>::len)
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
    fn ordenacao_incremental_equivale_a_ordenacao_original() {
        let mut normal = EpBlock::new();
        let mut incremental = EpBlock::new();
        for i in 0..997 {
            let series = format!("fonte:{}", (i * 23) % 17);
            let number = (i * 37 % 31) as u32;
            let title = format!("Título {}", (i * 7) % 11);
            let url = format!("https://example.invalid/{i}.mkv");
            let a = normal.series_slot(&series);
            let b = incremental.series_slot(&series);
            normal.push(a, (i % 3) as u32, number, &title, &url);
            incremental.push(b, (i % 3) as u32, number, &title, &url);
        }
        normal.finish();
        let mut steps = 0;
        while !incremental.finish_step(7) { steps += 1; assert!(steps < 10_000); }
        assert!(steps > 1);
        for id in &normal.series {
            assert_eq!(normal.episodes(id), incremental.episodes(id));
        }
        assert_eq!(normal.cache_page(0, 997), incremental.cache_page(0, 997));
    }

    #[test]
    fn intervalos_do_cache_sao_construidos_em_passos_limitados() {
        let mut normal = EpBlock::new();
        let mut cached = EpBlock::new();
        for serie in 0..11 {
            let id = format!("fonte:{serie}");
            let a = normal.series_slot(&id);
            let b = cached.series_slot(&id);
            for numero in 0..123 {
                let url = format!("https://example.invalid/{serie}/{numero}.mkv");
                normal.push(a, 1, numero, "Título", &url);
                cached.push(b, 1, numero, "Título", &url);
            }
        }
        normal.finish();
        let mut steps = 0;
        while !cached.finish_cached_step(7) { steps += 1; assert!(steps < 1000); }
        assert!(steps > 1);
        for id in &normal.series {
            assert_eq!(normal.episodes(id), cached.episodes(id));
        }
    }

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
