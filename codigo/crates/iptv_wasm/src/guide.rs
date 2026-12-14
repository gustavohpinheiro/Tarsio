//! Armazenamento de EPG em memória (por canal de EPG) e consultas de agora/próximo/janela.

use std::collections::HashMap;
use std::io::{BufRead, Cursor};

use iptv_core::epg::{self, EpgChannel};
use iptv_core::model::{Channel, Programme};
use iptv_core::xmltv::{self, XmltvItem, XmltvReader};

/// Descrições longas são cortadas para poupar memória em TVs.
const MAX_DESC_CHARS: usize = 240;

#[derive(Default)]
pub struct Guide {
    pub programmes: HashMap<String, Vec<Programme>>,
    /// id do canal do catálogo → id no XMLTV.
    pub map: HashMap<String, String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportStats {
    pub epg_channels: usize,
    pub programmes: u64,
    pub kept: u64,
    pub matched: usize,
    pub skipped_invalid: u64,
}

/// Importação em memória temporária, com XML e gzip processados por passos.
pub struct GuideJob {
    reader: XmltvReader<Box<dyn BufRead>>,
    guide: Guide,
    channels: Vec<EpgChannel>,
    keep_from: i64,
    keep_to: i64,
    kept: u64,
    phase: u8,
    keys: Vec<String>,
    pos: usize,
}

impl GuideJob {
    pub fn new(bytes: &[u8], keep_from: i64, keep_to: i64) -> Result<Self, String> {
        let body = if crate::blob::is_packed(bytes) {
            &bytes[4..]
        } else {
            bytes
        };
        let input = xmltv::maybe_gzip(Cursor::new(body.to_vec())).map_err(|e| e.to_string())?;
        Ok(Self {
            reader: XmltvReader::new(input),
            guide: Guide::default(),
            channels: Vec::new(),
            keep_from,
            keep_to,
            kept: 0,
            phase: 0,
            keys: Vec::new(),
            pos: 0,
        })
    }
    pub fn step(&mut self, limit: usize, live: &[Channel]) -> Result<bool, String> {
        if self.phase == 1 {
            if let Some(key) = self.keys.get(self.pos) {
                if let Some(list) = self.guide.programmes.get_mut(key) {
                    epg::normalize_schedule(list);
                }
                self.pos += 1;
                return Ok(false);
            }
            self.phase = 2;
            self.pos = 0;
        }
        if self.phase == 2 {
            let end = self
                .pos
                .saturating_add(limit.clamp(1, 64))
                .min(self.channels.len());
            for c in &mut self.channels[self.pos..end] {
                c.future_programs = self.guide.programmes.get(&c.id).map_or(0, Vec::len);
            }
            self.pos = end;
            if end == self.channels.len() {
                self.phase = 3;
                self.pos = 0;
            }
            return Ok(false);
        }
        if self.phase == 3 {
            let end = self.pos.saturating_add(8).min(live.len());
            for m in epg::match_channels(&live[self.pos..end], &self.channels) {
                self.guide.map.insert(m.channel_id, m.epg_id);
            }
            self.pos = end;
            if end == live.len() {
                self.phase = 4;
                return Ok(true);
            }
            return Ok(false);
        }
        if self.phase == 4 {
            return Ok(true);
        }
        for _ in 0..limit.clamp(1, 64) {
            match self.reader.next() {
                Some(Ok(XmltvItem::Channel(c))) => self.channels.push(EpgChannel::from(&c)),
                Some(Ok(XmltvItem::Programme(mut p))) => {
                    if (self.keep_from > 0 && p.stop < self.keep_from)
                        || (self.keep_to > 0 && p.start > self.keep_to)
                    {
                        continue;
                    }
                    let key = std::mem::take(&mut p.channel_id);
                    if let Some(d) = p.desc.as_mut() {
                        if d.chars().count() > MAX_DESC_CHARS {
                            *d = d.chars().take(MAX_DESC_CHARS).collect();
                        }
                    }
                    self.kept += 1;
                    self.guide.programmes.entry(key).or_default().push(p);
                }
                Some(Err(e)) => return Err(e.to_string()),
                None => {
                    self.keys = self.guide.programmes.keys().cloned().collect();
                    self.phase = 1;
                    self.pos = 0;
                    return Ok(false);
                }
            }
        }
        Ok(false)
    }
    pub fn finish(self) -> Result<(Guide, ImportStats), String> {
        if self.phase != 4 {
            return Err("importação EPG incompleta".into());
        }
        let stats = self.reader.stats();
        let result = ImportStats {
            epg_channels: self.channels.len(),
            programmes: stats.programmes,
            kept: self.kept,
            matched: self.guide.map.len(),
            skipped_invalid: stats.skipped_invalid,
        };
        Ok((self.guide, result))
    }
}

impl Guide {
    pub fn clear(&mut self) {
        self.programmes.clear();
        self.map.clear();
    }

    /// Importa XMLTV (gzip detectado). Programas fora de `[keep_from, keep_to]` são descartados
    /// quando os limites são positivos. Substitui o EPG anterior.
    pub fn import(
        &mut self,
        bytes: &[u8],
        live: &[Channel],
        keep_from: i64,
        keep_to: i64,
    ) -> Result<ImportStats, String> {
        self.clear();
        let mut epg_channels: Vec<EpgChannel> = Vec::new();
        let mut kept = 0u64;
        let stats = xmltv::for_each(Cursor::new(bytes), |item| match item {
            XmltvItem::Channel(c) => epg_channels.push(EpgChannel::from(&c)),
            XmltvItem::Programme(mut p) => {
                if (keep_from > 0 && p.stop < keep_from) || (keep_to > 0 && p.start > keep_to) {
                    return;
                }
                let key = std::mem::take(&mut p.channel_id);
                if let Some(d) = p.desc.as_mut() {
                    if d.chars().count() > MAX_DESC_CHARS {
                        *d = d.chars().take(MAX_DESC_CHARS).collect();
                    }
                }
                kept += 1;
                self.programmes.entry(key).or_default().push(p);
            }
        })
        .map_err(|e| e.to_string())?;
        for list in self.programmes.values_mut() {
            epg::normalize_schedule(list);
            list.shrink_to_fit();
        }
        for c in &mut epg_channels {
            c.future_programs = self.programmes.get(&c.id).map_or(0, Vec::len);
        }
        for m in epg::match_channels(live, &epg_channels) {
            self.map.insert(m.channel_id, m.epg_id);
        }
        Ok(ImportStats {
            epg_channels: epg_channels.len(),
            programmes: stats.programmes,
            kept,
            matched: self.map.len(),
            skipped_invalid: stats.skipped_invalid,
        })
    }

    fn list_for(&self, channel_id: &str) -> Option<&Vec<Programme>> {
        let key = self.map.get(channel_id)?;
        self.programmes.get(key)
    }

    /// Agora e próximo, com `shift_secs` já aplicado aos instantes devolvidos.
    pub fn now_next(
        &self,
        channel_id: &str,
        now: i64,
        shift_secs: i64,
    ) -> (Option<Programme>, Option<Programme>) {
        let Some(list) = self.list_for(channel_id) else {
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

    pub fn window(&self, channel_id: &str, from: i64, to: i64, shift_secs: i64) -> Vec<Programme> {
        let Some(list) = self.list_for(channel_id) else {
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
}
