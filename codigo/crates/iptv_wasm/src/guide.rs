// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Armazenamento de EPG em memória multi-fonte, casamento indexado/em fatias,
//! classificação por tema (janela de 6 h) e alertas agrupados da lista de desejos.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Cursor};

use iptv_core::epg::{
    self, EpgChannel, EpgChannelCandidate, EpgIndex, EpgSourceConfig, ManualEpgBinding,
    MatchKind, epg_err,
};
use iptv_core::epg_topics::{
    SportModality, Topic, WishlistMatch, classify_programme, find_wishlist_matches,
};
use iptv_core::model::{Channel, Programme};
use iptv_core::xmltv::{self, XmltvItem, XmltvReader};
use serde::{Deserialize, Serialize};

/// Descrições longas são cortadas para poupar memória em TVs.
const MAX_DESC_CHARS: usize = 240;

/// Programmes one guide source may keep on a TV. With the description cut at 240 characters a programme takes about
/// 380 bytes of wasm memory (measured), so this is about 75 MB, and 150 MB at the peak of a refresh with the previous
/// guide still loaded: what a 1 GB set can give. 1,700 channels of 40-minute programmes fit the whole 78-hour window;
/// a guide that does not fit keeps every channel and a shorter future instead.
const MAX_GUIDE_PROGRAMMES: u64 = 200_000;

/// Futures tried, longest first, when the programmes of the requested window do not fit.
const SHORTER_HORIZONS_SECS: [i64; 2] = [36 * 3600, 18 * 3600];

fn truncate_chars(s: &mut String, max_chars: usize) {
    if let Some((i, _)) = s.char_indices().nth(max_chars) {
        s.truncate(i);
        s.push('…');
    }
}

/// Temas indexam apenas o programa atual e as próximas 6 horas.
pub const TOPIC_WINDOW_SECS: i64 = 6 * 3600;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportStats {
    pub epg_channels: usize,
    pub programmes: u64,
    pub kept: u64,
    pub matched: usize,
    pub skipped_invalid: u64,
    pub incomplete: bool,
    /// Seconds of future kept, when the guide had to be shortened to fit.
    pub horizon_secs: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ChannelBinding {
    pub source_id: String,
    pub source_name: String,
    pub epg_id: String,
    pub epg_display_name: String,
    pub method: MatchKind,
    pub timeshift_secs: i64,
}

#[derive(Serialize, Deserialize)]
pub struct CachedBinding {
    pub channel_id: String,
    pub binding: Option<ChannelBinding>,
    /// Impressão do canal quando casou (nome, ids, grupo, painel/stream): canal renomeado com o mesmo id é recasado.
    #[serde(default)]
    pub fp: u64,
}

/// Impressão estável (FNV-1a) do que influencia o casamento de um canal; a URL entra só como referência sem credenciais.
pub fn channel_fingerprint(ch: &Channel) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let reference = iptv_core::m3u::xtream_ref_url(&ch.url).unwrap_or_default();
    for part in [ch.name.as_str(), ch.tvg_id.as_deref().unwrap_or(""), ch.tvg_name.as_deref().unwrap_or(""), ch.group.as_deref().unwrap_or(""), reference.as_str()] {
        for byte in part.bytes().chain(std::iter::once(0x1f)) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash | 1
}

#[derive(Clone, Serialize)]
pub struct TopicProgrammeDto {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_number: Option<u32>,
    pub channel_logo: Option<String>,
    pub title: String,
    pub desc: Option<String>,
    pub category: Option<String>,
    pub start: i64,
    pub stop: i64,
    pub progress: f64,
    pub sport_modality: Option<SportModality>,
}

#[derive(Clone, Serialize)]
pub struct TopicGuideResult {
    pub total: usize,
    pub ready: bool,
    pub index_ready: bool,
    pub topic_counts: HashMap<String, usize>,
    pub available_modalities: Vec<SportModality>,
    pub sport_modalities: Vec<SportModality>,
    pub items: Vec<TopicProgrammeDto>,
}

#[derive(Clone)]
struct TopicIndexedItem {
    topics_mask: u8,
    sport_modality: Option<SportModality>,
    dto: TopicProgrammeDto,
}

pub struct SourceGuide {
    pub channels: Vec<EpgChannel>,
    pub by_id: HashMap<String, usize>,
    pub index: EpgIndex,
    pub programmes: HashMap<String, Vec<Programme>>,
    pub kept_programmes: u64,
    pub pruned: bool,
}

#[derive(Serialize, Deserialize)]
pub struct GuidePageItem {
    pub channel: EpgChannel,
    pub programmes: Vec<Programme>,
}

impl SourceGuide {
    fn from_raw(
        channels: Vec<EpgChannel>,
        programmes: HashMap<String, Vec<Programme>>,
        index: EpgIndex,
        kept_programmes: u64,
    ) -> Self {
        let mut by_id = HashMap::with_capacity(channels.len());
        for (i, c) in channels.iter().enumerate() {
            by_id.insert(c.id.clone(), i);
        }
        Self {
            channels,
            by_id,
            index,
            programmes,
            kept_programmes,
            pruned: false,
        }
    }
}

fn map_xmltv_err(e: iptv_core::xmltv::XmltvError) -> String {
    match &e {
        iptv_core::xmltv::XmltvError::Io(io_e) if iptv_core::limits::decoded_too_large(io_e).is_some() => {
            format!("{}: {e}", epg_err::TOO_LARGE)
        }
        _ => format!("{}: {e}", epg_err::INVALID_XML),
    }
}

/// Importação em fatias de uma fonte XMLTV (sem inchar a janela do fuso).
pub struct GuideSourceJob {
    pub source_id: String,
    reader: Option<XmltvReader<Box<dyn BufRead>>>,
    stream: Option<iptv_core::xmltv_stream::XmltvStream>,
    incomplete: bool,
    channels: Vec<EpgChannel>,
    programmes_by_epg: HashMap<String, Vec<Programme>>,
    has_from: bool,
    has_to: bool,
    eff_from: i64,
    eff_to: i64,
    now: i64,
    offset_secs: i64,
    horizon_secs: Option<i64>,
    /// A stored window was accepted when it was built: reading it back is never limited.
    adopting: bool,
    programmes: u64,
    kept: u64,
    skipped_invalid: u64,
    phase: u8,
    keys: Vec<String>,
    pos: usize,
    index: Option<EpgIndex>,
    by_id: HashMap<String, usize>,
}

impl GuideSourceJob {
    pub fn new(
        source_id: String,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
        offset_minutes: i32,
        now: i64,
    ) -> Result<Self, String> {
        let body = if crate::blob::is_packed(bytes) {
            &bytes[4..]
        } else {
            bytes
        };
        // Reserva limitada reduz rehash e realocações durante a importação XMLTV.
        let expected_channels = (body.len() / 256).min(16_384);
        let input = xmltv::maybe_gzip(Cursor::new(body.to_vec()))
            .map_err(|e| format!("{}: {e}", epg_err::INVALID_XML))?;
        let offset_secs = i64::from(offset_minutes) * 60;
        let has_from = keep_from != 0;
        let has_to = keep_to != 0;
        // Janela exata compensada apenas pelo deslocamento da fonte (sem +33%).
        let eff_from = if has_from {
            keep_from.saturating_sub(offset_secs)
        } else {
            0
        };
        let eff_to = if has_to {
            keep_to.saturating_sub(offset_secs)
        } else {
            0
        };
        Ok(Self {
            source_id,
            reader: Some(XmltvReader::new(input)),
            stream: None,
            incomplete: false,
            channels: Vec::with_capacity(expected_channels),
            programmes_by_epg: HashMap::with_capacity(expected_channels),
            has_from,
            has_to,
            eff_from,
            eff_to,
            now,
            offset_secs,
            horizon_secs: None,
            adopting: false,
            programmes: 0,
            kept: 0,
            skipped_invalid: 0,
            phase: 0,
            keys: Vec::with_capacity(expected_channels),
            pos: 0,
            index: None,
            by_id: HashMap::new(),
        })
    }

    pub fn new_stream(source_id: String, keep_from: i64, keep_to: i64, offset_minutes: i32, now: i64) -> Result<Self, String> {
        let mut job = Self::new(source_id, b"<tv></tv>", keep_from, keep_to, offset_minutes, now)?;
        job.reader = None;
        job.stream = Some(iptv_core::xmltv_stream::XmltvStream::default());
        Ok(job)
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        let items = self.stream.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.push(bytes)
            .map_err(map_xmltv_err)?;
        for item in items { self.accept(item)?; }
        Ok(())
    }

    pub fn end_stream(&mut self) -> Result<(), String> {
        let (items, incomplete) = self.stream.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.finish()
            .map_err(map_xmltv_err)?;
        for item in items { self.accept(item)?; }
        self.incomplete = incomplete;
        self.stream = None;
        self.phase = 1;
        self.pos = 0;
        Ok(())
    }

    pub fn adopt_page(&mut self, json: &str) -> Result<(), String> {
        let page: Vec<GuidePageItem> = serde_json::from_str(json).map_err(|_| epg_err::INVALID_XML.to_string())?;
        self.adopting = true;
        for entry in page {
            self.accept(XmltvItem::Channel(iptv_core::xmltv::XmltvChannel { id: entry.channel.id, display_names: entry.channel.display_names, icon: None }))?;
            for programme in entry.programmes { self.accept(XmltvItem::Programme(programme))?; }
        }
        Ok(())
    }

    pub fn end_adopt(&mut self) {
        self.stream = None; self.phase = 1; self.pos = 0;
    }

    fn accept(&mut self, item: XmltvItem) -> Result<(), String> {
        match item {
            XmltvItem::Channel(ch) => self.channels.push(EpgChannel::from(&ch)),
            XmltvItem::Programme(mut p) => {
                self.programmes += 1;
                if p.stop <= p.start { self.skipped_invalid += 1; return Ok(()); }
                if (self.has_from && p.stop <= self.eff_from) || (self.has_to && p.start >= self.eff_to) { return Ok(()); }
                while !self.adopting && self.kept >= MAX_GUIDE_PROGRAMMES {
                    // refused only when the shortest future does not fit either: the guide already loaded stays
                    if !self.shorten() { return Err(format!("{}: more than {MAX_GUIDE_PROGRAMMES} programmes", epg_err::TOO_LARGE)); }
                    if p.start >= self.eff_to { return Ok(()); }
                }
                if let Some(d) = p.desc.as_mut() { truncate_chars(d, MAX_DESC_CHARS); }
                self.kept += 1;
                use std::collections::hash_map::Entry;
                match self.programmes_by_epg.entry(p.channel_id.clone()) {
                    Entry::Occupied(mut entry) => entry.get_mut().push(p),
                    Entry::Vacant(entry) => { self.keys.push(p.channel_id.clone()); entry.insert(vec![p]); }
                }
            }
        }
        Ok(())
    }

    /// Ends the window earlier, for every channel alike, and drops what was already accepted past the new end.
    fn shorten(&mut self) -> bool {
        let base = self.now.saturating_sub(self.offset_secs);
        let Some(horizon) = SHORTER_HORIZONS_SECS.into_iter().find(|secs| !self.has_to || base.saturating_add(*secs) < self.eff_to) else { return false };
        let end = base.saturating_add(horizon);
        self.has_to = true;
        self.eff_to = end;
        self.horizon_secs = Some(horizon);
        let mut kept = 0;
        for list in self.programmes_by_epg.values_mut() {
            list.retain(|p| p.start < end);
            list.shrink_to_fit();
            kept += list.len() as u64;
        }
        self.kept = kept;
        true
    }

    pub fn step(&mut self, limit: usize) -> Result<bool, String> {
        let limit = limit.max(1);
        match self.phase {
            0 => {
                for _ in 0..limit {
                    match self.reader.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.next() {
                        Some(Ok(item)) => self.accept(item)?,
                        None => {
                            self.pos = 0;
                            self.phase = 1;
                            return Ok(true);
                        }
                        Some(Err(e)) => return Err(map_xmltv_err(e)),
                    }
                }
                Ok(true)
            }
            1 => {
                let end = (self.pos + limit).min(self.keys.len());
                for k in &self.keys[self.pos..end] {
                    if let Some(list) = self.programmes_by_epg.get_mut(k) {
                        list.sort_by_key(|p| (p.start, p.stop));
                        list.dedup_by(|a, b| a.start == b.start && a.stop == b.stop);
                    }
                }
                self.pos = end;
                if self.pos >= self.keys.len() {
                    self.phase = 2;
                    self.pos = 0;
                }
                Ok(true)
            }
            2 => {
                let end = (self.pos + limit).min(self.channels.len());
                for ch in &mut self.channels[self.pos..end] {
                    ch.future_programs = self.programmes_by_epg.get(&ch.id)
                        .map(|list| list.iter().filter(|p| p.stop > self.now).count())
                        .unwrap_or(0);
                }
                self.pos = end;
                if self.pos == self.channels.len() {
                    self.phase = 3;
                    self.pos = 0;
                    self.index = Some(EpgIndex::with_capacity(self.channels.len()));
                    self.by_id = HashMap::with_capacity(self.channels.len());
                }
                Ok(true)
            }
            _ => {
                let end = (self.pos + limit).min(self.channels.len());
                self.index.as_mut().expect("índice iniciado")
                    .add_range(&self.channels, self.pos, end - self.pos);
                for i in self.pos..end {
                    self.by_id.insert(self.channels[i].id.clone(), i);
                }
                self.pos = end;
                Ok(self.pos < self.channels.len())
            }
        }
    }

    pub fn finish(self) -> (String, SourceGuide, ImportStats) {
        let incomplete = self.reader.as_ref().map_or(self.incomplete, |r| r.stats().incomplete);
        let mut channels = self.channels;
        if self.index.is_none() {
            for ch in &mut channels {
                ch.future_programs = self
                    .programmes_by_epg
                    .get(&ch.id)
                    .map(|list| list.iter().filter(|p| p.stop > self.now).count())
                    .unwrap_or(0);
            }
        }
        let completed = self.phase >= 3 && self.pos == channels.len();
        let index = if completed { self.index.unwrap_or_else(|| EpgIndex::new(&channels)) } else { EpgIndex::new(&channels) };
        let epg_channels = channels.len();
        let kept = self.kept;
        let sg = if completed {
            SourceGuide { channels, by_id: self.by_id, index, programmes: self.programmes_by_epg, kept_programmes: kept, pruned: false }
        } else {
            SourceGuide::from_raw(channels, self.programmes_by_epg, index, kept)
        };
        let stats = ImportStats {
            epg_channels,
            programmes: self.programmes,
            kept,
            matched: 0,
            skipped_invalid: self.skipped_invalid,
            incomplete,
            horizon_secs: self.horizon_secs,
        };
        (self.source_id, sg, stats)
    }
}

/// Trabalho em fatias para casar o catálogo contra os índices já construídos das fontes ativas.
pub struct RematchJob {
    pos: usize,
    source_order: Vec<(String, String)>,
    overrides_by_source: HashMap<String, HashMap<String, String>>,
    all_overrides: HashMap<String, ManualEpgBinding>,
    bindings: HashMap<String, ChannelBinding>,
    scanned: HashSet<String>,
    incremental: bool,
    prune_shadowed: bool,
}

impl RematchJob {
    pub fn new(
        guide: &Guide,
        sources: &[EpgSourceConfig],
        overrides: &HashMap<String, ManualEpgBinding>,
        prune_shadowed: bool,
    ) -> Self {
        let mut source_order = Vec::new();
        for s in sources {
            if s.enabled && guide.sources.contains_key(&s.id) {
                source_order.push((s.id.clone(), s.name.clone()));
            }
        }
        if source_order.is_empty() {
            for id in guide.sources.keys() {
                source_order.push((id.clone(), id.clone()));
            }
        }
        let mut overrides_by_source: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (ch_id, ov) in overrides {
            if let Some(sid) = ov.source_id.as_deref() {
                overrides_by_source
                    .entry(sid.to_string())
                    .or_default()
                    .insert(ch_id.clone(), ov.epg_id.clone());
            } else {
                overrides_by_source
                    .entry(String::new())
                    .or_default()
                    .insert(ch_id.clone(), ov.epg_id.clone());
            }
        }
        Self {
            pos: 0,
            source_order,
            overrides_by_source,
            all_overrides: overrides.clone(),
            bindings: HashMap::new(),
            scanned: HashSet::new(),
            incremental: false,
            prune_shadowed,
        }
    }

    pub fn incremental(mut self) -> Self {
        self.incremental = true;
        self
    }

    pub fn step(&mut self, limit: usize, guide: &Guide, live: &[Channel]) -> bool {
        let limit = limit.max(1);
        let end = (self.pos + limit).min(live.len());
        let empty_map = HashMap::new();
        for ch in &live[self.pos..end] {
            self.scanned.insert(ch.id.clone());
            if self.incremental && guide.matched_channels.contains(&ch.id) {
                if let Some(binding) = guide.bindings.get(&ch.id) {
                    self.bindings.insert(ch.id.clone(), binding.clone());
                }
                continue;
            }
            if let Some(binding) = bind_channel_with_precomputed(
                ch,
                guide,
                &self.source_order,
                &self.all_overrides,
                &self.overrides_by_source,
                &empty_map,
            ) {
                self.bindings.insert(ch.id.clone(), binding);
            }
        }
        self.pos = end;
        self.pos < live.len()
    }

    pub fn finish(self, guide: &mut Guide, sources: &[EpgSourceConfig]) -> usize {
        guide.bindings = self.bindings;
        guide.matched_channels = self.scanned;
        guide.topic_ready = false;
        guide.topic_items.clear();
        if self.prune_shadowed {
            guide.prune_shadowed(sources);
        }
        guide.bindings.len()
    }
}

fn bind_channel_with_precomputed(
    ch: &Channel,
    guide: &Guide,
    source_order: &[(String, String)],
    all_overrides: &HashMap<String, ManualEpgBinding>,
    overrides_by_source: &HashMap<String, HashMap<String, String>>,
    empty_map: &HashMap<String, String>,
) -> Option<ChannelBinding> {
    if let Some(ov) = all_overrides.get(&ch.id) {
        if let Some(sid) = ov.source_id.as_deref() {
            if let Some(sg) = guide.sources.get(sid) {
                let ov_map = overrides_by_source.get(sid).unwrap_or(empty_map);
                if let Some(m) = sg.index.match_one(ch, ov_map) {
                    if m.rule == iptv_core::epg::MatchRule::Manual {
                        let sname = source_order
                            .iter()
                            .find(|(id, _)| id == sid)
                            .map(|(_, n)| n.as_str())
                            .unwrap_or(sid);
                        let disp = sg
                            .by_id
                            .get(&m.epg_id)
                            .and_then(|&i| sg.channels[i].display_names.first())
                            .cloned()
                            .unwrap_or_else(|| m.epg_id.clone());
                        return Some(ChannelBinding {
                            source_id: sid.to_string(),
                            source_name: sname.to_string(),
                            epg_id: m.epg_id,
                            epg_display_name: disp,
                            method: m.kind,
                            timeshift_secs: m.timeshift_secs,
                        });
                    }
                }
            }
        }
    }

    let global_ov = overrides_by_source.get("").unwrap_or(empty_map);
    let mut fallback: Option<ChannelBinding> = None;

    for (sid, sname) in source_order {
        let Some(sg) = guide.sources.get(sid) else {
            continue;
        };
        if let Some(m) = sg.index.match_one(ch, global_ov) {
            let disp = sg
                .by_id
                .get(&m.epg_id)
                .and_then(|&i| sg.channels[i].display_names.first())
                .cloned()
                .unwrap_or_else(|| m.epg_id.clone());
            let has_progs = sg
                .programmes
                .get(&m.epg_id)
                .is_some_and(|v| !v.is_empty());
            let candidate = ChannelBinding {
                source_id: sid.clone(),
                source_name: sname.clone(),
                epg_id: m.epg_id,
                epg_display_name: disp,
                method: m.kind,
                timeshift_secs: m.timeshift_secs,
            };
            if has_progs {
                return Some(candidate);
            }
            if fallback.is_none() {
                fallback = Some(candidate);
            }
        }
    }
    fallback
}

/// Trabalho legado em 1 chamada (`epg_import_begin`/`step`/`finish`) sobre `GuideSourceJob`.
/// Nota: segue a convenção de `epg_import_step` devolvendo `Ok(true)` ao CONCLUIR.
pub struct GuideJob {
    job: GuideSourceJob,
    live: Vec<Channel>,
    done: bool,
}

impl GuideJob {
    pub fn new(bytes: &[u8], keep_from: i64, keep_to: i64) -> Result<Self, String> {
        Ok(Self {
            job: GuideSourceJob::new("__legacy__".into(), bytes, keep_from, keep_to, 0, 0)?,
            live: Vec::new(),
            done: false,
        })
    }

    pub fn step(&mut self, limit: usize, live: &[Channel]) -> Result<bool, String> {
        if self.done {
            return Ok(true);
        }
        let more = self.job.step(limit)?;
        if !more {
            self.live = live.to_vec();
            self.done = true;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn finish(self) -> Result<(Guide, ImportStats), String> {
        if !self.done {
            return Err(epg_err::IMPORT_INCOMPLETE.into());
        }
        let (sid, sg, mut stats) = self.job.finish();
        let mut guide = Guide::default();
        guide.sources.insert(sid.clone(), sg);
        let src_cfg = EpgSourceConfig {
            id: sid.clone(),
            name: "EPG".into(),
            url: String::new(),
            origin: iptv_core::epg::EpgSourceOrigin::Manual,
            enabled: true,
            offset_minutes: 0,
            last_loaded_at: None,
            channel_count: stats.epg_channels as u64,
            programme_count: stats.kept,
            last_error: None,
                panel: None,
        };
        let srcs = [src_cfg];
        let ovs = HashMap::new();
        let mut rj = RematchJob::new(&guide, &srcs, &ovs, false);
        while rj.step(512, &guide, &self.live) {}
        stats.matched = rj.finish(&mut guide, &srcs);
        Ok((guide, stats))
    }
}

#[derive(Default)]
pub struct Guide {
    pub sources: HashMap<String, SourceGuide>,
    pub bindings: HashMap<String, ChannelBinding>,
    matched_channels: HashSet<String>,
    topic_items: Vec<TopicIndexedItem>,
    topic_pos: usize,
    topic_window_now: i64,
    topic_ready: bool,
}

impl Guide {
    pub fn match_batch(&self, channels: &[Channel], sources: &[EpgSourceConfig], overrides: &HashMap<String, ManualEpgBinding>) -> Vec<CachedBinding> {
        let mut job = RematchJob::new(self, sources, overrides, false);
        job.step(channels.len().max(1), self, channels);
        channels.iter().map(|ch| CachedBinding { channel_id: ch.id.clone(), binding: job.bindings.remove(&ch.id), fp: channel_fingerprint(ch) }).collect()
    }

    pub fn cached_binding(&self, ch: &Channel) -> Option<CachedBinding> {
        self.matched_channels.contains(&ch.id).then(|| CachedBinding { channel_id: ch.id.clone(), binding: self.bindings.get(&ch.id).cloned(), fp: channel_fingerprint(ch) })
    }

    pub fn restore_binding(&mut self, entry: CachedBinding) -> Result<(), String> {
        if let Some(binding) = &entry.binding {
            let source = self.sources.get(&binding.source_id).ok_or(epg_err::UNKNOWN_SOURCE)?;
            if !source.by_id.contains_key(&binding.epg_id) { return Err(epg_err::UNKNOWN_CHANNEL.into()); }
        }
        self.matched_channels.insert(entry.channel_id.clone());
        if let Some(binding) = entry.binding { self.bindings.insert(entry.channel_id, binding); }
        Ok(())
    }

    /// Informa a cada índice o painel de origem do guia derivado (só ele casa por id de stream).
    pub fn apply_panels(&mut self, sources: &[EpgSourceConfig]) {
        for (id, sg) in &mut self.sources {
            let panel = sources.iter().find(|s| &s.id == id).and_then(|s| s.panel.clone());
            sg.index.set_panel(panel);
        }
    }

    pub fn is_matched(&self, id: &str) -> bool { self.matched_channels.contains(id) }

    pub fn clear_bindings(&mut self) {
        self.bindings.clear(); self.matched_channels.clear(); self.topic_ready = false; self.topic_items.clear();
    }

    pub fn total_epg_channels(&self) -> usize {
        self.sources.values().map(|s| s.channels.len()).sum()
    }

    pub fn clear(&mut self) {
        self.sources.clear();
        self.bindings.clear();
        self.matched_channels.clear();
        self.topic_items.clear();
        self.topic_pos = 0;
        self.topic_ready = false;
    }

    pub fn clear_source(&mut self, source_id: &str) {
        self.sources.remove(source_id);
        self.matched_channels.clear();
        self.topic_ready = false;
        self.topic_items.clear();
    }

    pub fn set_source_data(&mut self, source_id: String, data: SourceGuide) {
        self.sources.insert(source_id, data);
        self.matched_channels.clear();
        self.topic_ready = false;
        self.topic_items.clear();
    }

    pub fn source_needs_rehydrate(&self, source_id: &str) -> bool {
        self.sources.get(source_id).is_some_and(|s| s.pruned)
    }

    pub fn pruned_source_ids(&self) -> Vec<String> {
        self.sources
            .iter()
            .filter(|(_, sg)| sg.pruned)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Remove das fontes de menor prioridade as grades de canais que já estão cobertos por uma
    /// fonte de maior prioridade (economia de memória em TVs com múltiplas listas XMLTV).
    pub fn prune_shadowed(&mut self, sources: &[EpgSourceConfig]) {
        let mut active_with_data = 0usize;
        for s in sources {
            if !s.enabled {
                continue;
            }
            let has_progs = self
                .sources
                .get(&s.id)
                .is_some_and(|sg| !sg.programmes.is_empty());
            if !has_progs {
                continue;
            }
            active_with_data += 1;
            if active_with_data == 1 {
                // Fonte principal ativa: mantém tudo para busca imediata e ajustes manuais.
                continue;
            }
            let used_ids: HashSet<String> = self
                .bindings
                .values()
                .filter(|b| b.source_id == s.id)
                .map(|b| b.epg_id.clone())
                .collect();
            if let Some(sg) = self.sources.get_mut(&s.id) {
                let before = sg.programmes.len();
                sg.programmes.retain(|epg_id, _| used_ids.contains(epg_id));
                if sg.programmes.len() < before {
                    sg.pruned = true;
                }
            }
        }
    }

    /// Reaplica o casamento de apenas 1 canal (ex.: após vínculo manual ou limpeza de vínculo),
    /// evitando refazer o casamento dos outros 3.000 canais.
    pub fn rebind_single_channel(
        &mut self,
        ch: &Channel,
        sources: &[EpgSourceConfig],
        overrides: &HashMap<String, ManualEpgBinding>,
    ) {
        let mut source_order = Vec::new();
        for s in sources {
            if s.enabled && self.sources.contains_key(&s.id) {
                source_order.push((s.id.clone(), s.name.clone()));
            }
        }
        if source_order.is_empty() {
            for id in self.sources.keys() {
                source_order.push((id.clone(), id.clone()));
            }
        }
        let mut overrides_by_source: HashMap<String, HashMap<String, String>> = HashMap::new();
        if let Some(ov) = overrides.get(&ch.id) {
            let key = ov.source_id.clone().unwrap_or_default();
            overrides_by_source
                .entry(key)
                .or_default()
                .insert(ch.id.clone(), ov.epg_id.clone());
        }
        let empty = HashMap::new();
        match bind_channel_with_precomputed(
            ch,
            self,
            &source_order,
            overrides,
            &overrides_by_source,
            &empty,
        ) {
            Some(b) => {
                self.bindings.insert(ch.id.clone(), b);
            }
            None => {
                self.bindings.remove(&ch.id);
            }
        }
        self.topic_ready = false;
        self.topic_items.clear();
    }

    /// Importação síncrona auxiliar (usada nos testes de integração do `iptv_wasm`).
    pub fn import(
        &mut self,
        bytes: &[u8],
        live: &[Channel],
        keep_from: i64,
        keep_to: i64,
    ) -> Result<ImportStats, String> {
        let mut job = GuideJob::new(bytes, keep_from, keep_to)?;
        while !job.step(10_000, live)? {}
        let (guide, stats) = job.finish()?;
        *self = guide;
        Ok(stats)
    }

    fn source_offset_secs(sources: &[EpgSourceConfig], source_id: &str) -> i64 {
        sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| i64::from(s.offset_minutes) * 60)
            .unwrap_or(0)
    }

    fn channel_schedule(
        &self,
        channel_id: &str,
        sources: &[EpgSourceConfig],
        base_shift_secs: i64,
    ) -> Option<(&[Programme], i64)> {
        let binding = self.bindings.get(channel_id)?;
        let sg = self.sources.get(&binding.source_id)?;
        let list = sg.programmes.get(&binding.epg_id)?;
        let src_offset = Self::source_offset_secs(sources, &binding.source_id);
        let total_shift = base_shift_secs + src_offset + binding.timeshift_secs;
        Some((list.as_slice(), total_shift))
    }

    pub fn now_next(
        &self,
        channel_id: &str,
        now: i64,
        base_shift_secs: i64,
        sources: &[EpgSourceConfig],
    ) -> (Option<Programme>, Option<Programme>) {
        let Some((list, shift_secs)) = self.channel_schedule(channel_id, sources, base_shift_secs)
        else {
            return (None, None);
        };
        let t = now - shift_secs;
        let shifted = |p: &Programme| {
            let mut q = p.clone();
            q.start += shift_secs;
            q.stop += shift_secs;
            q
        };
        (
            epg::current_program(list, t).map(shifted),
            epg::next_program(list, t).map(shifted),
        )
    }

    pub fn window(
        &self,
        channel_id: &str,
        from: i64,
        to: i64,
        base_shift_secs: i64,
        sources: &[EpgSourceConfig],
    ) -> Vec<Programme> {
        let Some((list, shift_secs)) = self.channel_schedule(channel_id, sources, base_shift_secs)
        else {
            return Vec::new();
        };
        epg::window(list, from - shift_secs, to - shift_secs)
            .iter()
            .map(|p| {
                let mut q = p.clone();
                q.start += shift_secs;
                q.stop += shift_secs;
                q
            })
            .collect()
    }

    pub fn channel_candidates(
        &self,
        ch: &Channel,
        sources: &[EpgSourceConfig],
        query: &str,
        limit: usize,
    ) -> Vec<EpgChannelCandidate> {
        let mut entries: Vec<(Option<&str>, Option<&str>, &EpgChannel)> = Vec::new();
        let mut seen = HashSet::new();
        for s in sources {
            if let Some(sg) = self.sources.get(&s.id) {
                seen.insert(s.id.as_str());
                for c in &sg.channels {
                    entries.push((Some(s.id.as_str()), Some(s.name.as_str()), c));
                }
            }
        }
        for (id, sg) in &self.sources {
            if !seen.contains(id.as_str()) {
                for c in &sg.channels {
                    entries.push((Some(id.as_str()), Some(id.as_str()), c));
                }
            }
        }
        let q = Some(query.trim()).filter(|q| !q.is_empty());
        epg::search_epg_channels(ch, q, &entries, limit)
    }

    /// Inicia a indexação por temas apenas da janela atual + próximas 6 horas.
    pub fn topic_index_begin(&mut self, live: &[Channel], now: i64) -> usize {
        self.topic_items.clear();
        self.topic_pos = 0;
        self.topic_window_now = now;
        self.topic_ready = false;
        self.topic_ready = live.is_empty() || self.bindings.is_empty();
        if self.topic_ready { 0 } else { live.len() }
    }

    pub fn topic_index_step(
        &mut self,
        budget: usize,
        live: &[Channel],
        _by_id: &HashMap<String, (crate::store::Kind, u32)>,
        sources: &[EpgSourceConfig],
        global_shift_hours: f64,
    ) -> bool {
        if self.topic_ready {
            return false;
        }
        let budget = budget.max(1);
        let end = (self.topic_pos + budget).min(live.len());
        let win_from = self.topic_window_now;
        let win_to = self.topic_window_now + TOPIC_WINDOW_SECS;
        let mut batch: Vec<TopicIndexedItem> = Vec::new();

        for ch in &live[self.topic_pos..end] {
            let cid = &ch.id;
            if !self.bindings.contains_key(cid) { continue; }
            let base_shift =
                ((ch.tvg_shift.unwrap_or(0.0) + global_shift_hours) * 3600.0).round() as i64;
            let Some((list, shift_secs)) = self.channel_schedule(cid, sources, base_shift) else {
                continue;
            };
            for p in epg::window(list, win_from - shift_secs, win_to - shift_secs) {
                let class = classify_programme(&p.title, p.category.as_deref());
                if class.topics_mask == 0 {
                    continue;
                }
                batch.push(TopicIndexedItem {
                    topics_mask: class.topics_mask,
                    sport_modality: class.sport_modality,
                    dto: TopicProgrammeDto {
                        channel_id: ch.id.clone(),
                        channel_name: ch.name.clone(),
                        channel_number: ch.number,
                        channel_logo: ch.logo.clone(),
                        title: p.title.clone(),
                        desc: p.desc.clone(),
                        category: p.category.clone(),
                        start: p.start + shift_secs,
                        stop: p.stop + shift_secs,
                        progress: 0.0,
                        sport_modality: class.sport_modality,
                    },
                });
            }
        }
        self.topic_items.extend(batch);
        self.topic_pos = end;
        if self.topic_pos >= live.len() {
            self.topic_items
                .sort_by(|a, b| a.dto.start.cmp(&b.dto.start).then_with(|| a.dto.channel_name.cmp(&b.dto.channel_name)));
            self.topic_ready = true;
            return false;
        }
        true
    }

    pub fn is_topic_ready(&self) -> bool {
        self.topic_ready
    }

    pub fn topic_now(
        &self,
        topic: Topic,
        modality: Option<SportModality>,
        now: i64,
        offset: usize,
        limit: usize,
        allowed: impl Fn(&str) -> bool,
    ) -> TopicGuideResult {
        if !self.topic_ready {
            return TopicGuideResult {
                total: 0,
                ready: false,
                index_ready: false,
                topic_counts: HashMap::new(),
                available_modalities: Vec::new(),
                sport_modalities: Vec::new(),
                items: Vec::new(),
            };
        }
        let bit = topic.bit();
        let mut mod_set: HashSet<SportModality> = HashSet::new();
        let mut topic_counts: HashMap<String, usize> = HashMap::new();
        for t in Topic::ALL {
            topic_counts.insert(t.as_str().to_string(), 0);
        }
        let mut matched: Vec<&TopicProgrammeDto> = Vec::new();
        for item in &self.topic_items {
            if !allowed(&item.dto.channel_id) { continue; }
            if item.dto.start > now || item.dto.stop <= now {
                continue;
            }
            for t in Topic::ALL {
                if (item.topics_mask & t.bit()) != 0 {
                    *topic_counts.entry(t.as_str().to_string()).or_insert(0) += 1;
                }
            }
            if (item.topics_mask & bit) == 0 {
                continue;
            }
            if topic == Topic::Sports {
                if let Some(m) = item.sport_modality {
                    mod_set.insert(m);
                }
            }
            if let Some(want_m) = modality {
                if item.sport_modality != Some(want_m) {
                    continue;
                }
            }
            matched.push(&item.dto);
        }
        let mut available_modalities: Vec<SportModality> = mod_set.into_iter().collect();
        available_modalities.sort();
        let total = matched.len();
        let start = offset.min(total);
        let end = (start + limit).min(total);
        let items = matched[start..end]
            .iter()
            .map(|d| {
                let mut cloned = (*d).clone();
                let dur = (cloned.stop - cloned.start).max(1) as f64;
                cloned.progress = ((now - cloned.start) as f64 / dur).clamp(0.0, 1.0);
                cloned
            })
            .collect();
        TopicGuideResult {
            total,
            ready: true,
            index_ready: true,
            topic_counts,
            available_modalities: available_modalities.clone(),
            sport_modalities: available_modalities,
            items,
        }
    }

    pub fn wishlist_matches(
        &self,
        live: &[Channel],
        sources: &[EpgSourceConfig],
        keywords: &[String],
        seen_alerts: &HashSet<String>,
        now: i64,
        global_shift_hours: f64,
    ) -> Vec<WishlistMatch> {
        let mut list = find_wishlist_matches(keywords, live, now, |ch| {
            let base = ((ch.tvg_shift.unwrap_or(0.0) + global_shift_hours) * 3600.0).round() as i64;
            self.channel_schedule(&ch.id, sources, base)
        });
        list.retain(|m| !seen_alerts.contains(&m.alert_key));
        list
    }
}

pub fn normalize_error_code(err: &str) -> String {
    let trimmed = err.trim();
    if trimmed.starts_with("epg_") {
        return trimmed
            .split([':', ' '])
            .next()
            .unwrap_or(epg_err::IO_ERROR)
            .to_string();
    }
    trimmed.to_string()
}

#[cfg(test)]
mod cap_tests {
    use super::*;

    fn programme(index: usize) -> XmltvItem {
        // all within 17 hours: no shorter future helps
        let start = 1_000 + (index % 1_000) as i64 * 60;
        XmltvItem::Programme(Programme { channel_id: format!("c{}", index % 100), start, stop: start + 60,
            title: "t".into(), desc: None, category: None })
    }

    const NOW: i64 = 1_000_000;

    /// Forty-minute programmes from now to three days ahead, channel by channel, as XMLTV files usually come.
    fn schedule(channels: usize) -> GuideSourceJob {
        let mut job = GuideSourceJob::new_stream("s".into(), NOW - 6 * 3600, NOW + 3 * 86400, 0, NOW).unwrap();
        for channel in 0..channels {
            job.accept(XmltvItem::Channel(iptv_core::xmltv::XmltvChannel { id: format!("c{channel}"), display_names: vec![format!("C {channel}")], icon: None })).unwrap();
            for index in 0..108 {
                let start = NOW + index * 2400;
                job.accept(XmltvItem::Programme(Programme { channel_id: format!("c{channel}"), start, stop: start + 2400, title: "t".into(), desc: None, category: None })).unwrap();
            }
        }
        job
    }

    fn every_channel_ends_at(job: GuideSourceJob, channels: usize, programmes: usize, horizon: Option<i64>) {
        let (_, guide, stats) = job.finish();
        assert_eq!(stats.horizon_secs, horizon);
        assert_eq!(stats.kept, (channels * programmes) as u64);
        assert_eq!(guide.channels.len(), channels);
        assert!(guide.programmes.values().all(|list| list.len() == programmes));
    }

    #[test]
    fn a_guide_that_fits_keeps_the_whole_window() {
        every_channel_ends_at(schedule(1_800), 1_800, 108, None);
    }

    #[test]
    fn a_large_guide_keeps_every_channel_for_36_hours() {
        every_channel_ends_at(schedule(2_500), 2_500, 54, Some(36 * 3600));
    }

    #[test]
    fn a_larger_guide_keeps_every_channel_for_18_hours() {
        every_channel_ends_at(schedule(5_000), 5_000, 27, Some(18 * 3600));
    }

    #[test]
    fn a_stored_window_above_the_limit_is_still_read() {
        let mut job = GuideSourceJob::new_stream("s".into(), 0, 0, 0, 0).unwrap();
        job.adopting = true;
        for index in 0..=MAX_GUIDE_PROGRAMMES as usize { job.accept(programme(index)).unwrap(); }
    }

    #[test]
    fn a_guide_larger_than_a_tv_can_hold_is_refused() {
        let mut job = GuideSourceJob::new_stream("s".into(), 0, 0, 0, 0).unwrap();
        for index in 0..MAX_GUIDE_PROGRAMMES as usize { job.accept(programme(index)).unwrap(); }
        let error = job.accept(programme(MAX_GUIDE_PROGRAMMES as usize)).unwrap_err();
        assert!(error.starts_with(epg_err::TOO_LARGE), "{error}");
    }

    #[test]
    fn the_limit_applies_to_what_is_kept_not_to_what_is_read() {
        let mut job = GuideSourceJob::new_stream("s".into(), 10_000_000_000, 0, 0, 0).unwrap();
        for index in 0..=MAX_GUIDE_PROGRAMMES as usize { job.accept(programme(index)).unwrap(); }
    }
}
