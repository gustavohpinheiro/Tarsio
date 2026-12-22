// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A3 — Parser XMLTV em fluxo (eventos do `quick-xml`), com suporte a gzip.
//!
//! O documento nunca é carregado inteiro: [`XmltvReader`] é um iterador que emite
//! canais e programas assim que cada elemento termina. Datas viram `i64` UTC.

use std::io::{self, BufRead, BufReader};

use crate::gzip_tolerante::TolerantGzReader;
use crate::limits::MAX_DECODED_XMLTV;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use thiserror::Error;

use crate::model::Programme;
use crate::timeutil::{from_civil, is_valid_civil};

/// Canal declarado no XMLTV (`<channel id>`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct XmltvChannel {
    pub id: String,
    pub display_names: Vec<String>,
    pub icon: Option<String>,
}

/// Item emitido pelo leitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmltvItem {
    Channel(XmltvChannel),
    Programme(Programme),
}

#[derive(Debug, Error)]
pub enum XmltvError {
    #[error("XML inválido: {0}")]
    Xml(String),
    #[error("erro de leitura: {0}")]
    Io(#[from] io::Error),
}

/// Contadores de avisos (agregados para não acumular memória em arquivos enormes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XmltvStats {
    pub channels: u64,
    pub programmes: u64,
    /// Datas sem fuso (assumidas UTC).
    pub missing_timezone: u64,
    /// Programas descartados por data inválida ou ausente.
    pub skipped_invalid: u64,
    /// O arquivo terminou antes do fechamento de `tv`; itens completos foram mantidos.
    pub incomplete: bool,
}

/// Converte `AAAAMMDDhhmmss ±hhmm` em instante Unix UTC.
///
/// Aceita data com 8, 10, 12 ou 14 dígitos (campos ausentes = zero), fuso `±hhmm`,
/// `±hh:mm`, `±hh`, `Z`/`UTC`/`GMT` ou nenhum. Retorna `(instante, tinha_fuso)`.
pub fn parse_xmltv_time(s: &str) -> Option<(i64, bool)> {
    let s = s.trim();
    let digits_len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if !matches!(digits_len, 8 | 10 | 12 | 14) {
        return None;
    }
    let num = |a: usize, b: usize| -> Option<u32> {
        if b <= digits_len {
            s[a..b].parse().ok()
        } else {
            Some(0)
        }
    };
    let year: i64 = s[0..4].parse().ok()?;
    let (mo, d) = (num(4, 6)?, num(6, 8)?);
    let (h, mi, sec) = (num(8, 10)?, num(10, 12)?, num(12, 14)?);
    if !is_valid_civil(year, mo, d, h, mi, sec.min(59)) {
        return None;
    }
    let local = from_civil(year, mo, d, h, mi, sec.min(59));
    let rest = s[digits_len..].trim();
    if rest.is_empty() {
        return Some((local, false));
    }
    if matches!(rest.to_ascii_uppercase().as_str(), "Z" | "UTC" | "GMT") {
        return Some((local, true));
    }
    let sign = match rest.as_bytes()[0] {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => return None,
    };
    let tz: String = rest[1..].chars().filter(|c| *c != ':').collect();
    if !tz.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (th, tm) = match tz.len() {
        2 => (tz.parse::<i64>().ok()?, 0),
        4 => (tz[0..2].parse::<i64>().ok()?, tz[2..4].parse::<i64>().ok()?),
        _ => return None,
    };
    if tm > 59 || th > 23 {
        return None;
    }
    let offset = sign * (th * 3600 + tm * 60);
    Some((local - offset, true))
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "hellip" => "…",
        "ndash" => "–",
        "mdash" => "—",
        "laquo" => "«",
        "raquo" => "»",
        "copy" => "©",
        "aacute" => "á",
        "eacute" => "é",
        "iacute" => "í",
        "oacute" => "ó",
        "uacute" => "ú",
        "Aacute" => "Á",
        "Eacute" => "É",
        "Iacute" => "Í",
        "Oacute" => "Ó",
        "Uacute" => "Ú",
        "agrave" => "à",
        "egrave" => "è",
        "Agrave" => "À",
        "acirc" => "â",
        "ecirc" => "ê",
        "ocirc" => "ô",
        "Acirc" => "Â",
        "Ecirc" => "Ê",
        "Ocirc" => "Ô",
        "atilde" => "ã",
        "otilde" => "õ",
        "Atilde" => "Ã",
        "Otilde" => "Õ",
        "ccedil" => "ç",
        "Ccedil" => "Ç",
        "ntilde" => "ñ",
        "uuml" => "ü",
        "ouml" => "ö",
        "auml" => "ä",
        _ => return None,
    })
}

/// Resolve o nome de uma referência (`amp`, `#233`, `#xE9`, `eacute`...).
fn resolve_entity(name: &str) -> Option<String> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        return char::from_u32(code).map(|c| c.to_string());
    }
    named_entity(name).map(str::to_string)
}

/// Desfaz entidades XML/HTML em um texto; entidades desconhecidas são preservadas.
pub fn html_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find(';').filter(|&j| j <= 10) {
            Some(j) => match resolve_entity(&tail[..j]) {
                Some(r) => {
                    out.push_str(&r);
                    rest = &tail[j + 1..];
                }
                None => {
                    out.push('&');
                    rest = tail;
                }
            },
            None => {
                out.push('&');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Detecta gzip pelos bytes mágicos (`1f 8b`) e, se for o caso, descomprime em fluxo.
/// O texto descomprimido tem o teto de [`MAX_DECODED_XMLTV`]; passar dele é erro (bomba de descompressão).
pub fn maybe_gzip<'a, R: BufRead + 'a>(r: R) -> io::Result<Box<dyn BufRead + 'a>> {
    maybe_gzip_limited(r, MAX_DECODED_XMLTV)
}

/// Como [`maybe_gzip`], com teto próprio para o texto descomprimido.
pub fn maybe_gzip_limited<'a, R: BufRead + 'a>(mut r: R, max_decoded: u64) -> io::Result<Box<dyn BufRead + 'a>> {
    let is_gz = {
        let head = r.fill_buf()?;
        head.len() >= 2 && head[0] == 0x1f && head[1] == 0x8b
    };
    if is_gz {
        Ok(Box::new(BufReader::new(TolerantGzReader::with_limit(r, max_decoded))))
    } else {
        Ok(Box::new(r))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    DisplayName,
    Title,
    Desc,
    Category,
}

enum Ctx {
    None,
    Channel(XmltvChannel),
    Programme(Box<ProgDraft>),
    /// Programa descartado: ignora o conteúdo até o fim do elemento.
    Skip,
}

struct ProgDraft {
    p: Programme,
    has_title: bool,
    has_desc: bool,
}

/// Leitor XMLTV em fluxo; implementa `Iterator<Item = Result<XmltvItem, XmltvError>>`.
pub struct XmltvReader<R: BufRead> {
    reader: Reader<R>,
    buf: Vec<u8>,
    ctx: Ctx,
    field: Option<Field>,
    text: String,
    stats: XmltvStats,
    root_seen: bool,
    root_closed: bool,
    done: bool,
}

impl<R: BufRead> XmltvReader<R> {
    pub fn new(input: R) -> Self {
        Self {
            reader: Reader::from_reader(input),
            buf: Vec::new(),
            ctx: Ctx::None,
            field: None,
            text: String::new(),
            stats: XmltvStats::default(),
            root_seen: false,
            root_closed: false,
            done: false,
        }
    }

    /// Contadores acumulados até o momento.
    pub fn stats(&self) -> XmltvStats {
        self.stats
    }

    fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
        e.attributes()
            .flatten()
            .find(|a| a.key.as_ref() == name)
            .map(|a| html_unescape(&a.value))
    }

    fn begin_field(&mut self, name: &str) {
        // Só o primeiro valor de título/desc/category é mantido (ver `end_field`).
        let f = match (&self.ctx, name) {
            (Ctx::Channel(_), "display-name") => Field::DisplayName,
            (Ctx::Programme(_), "title") => Field::Title,
            (Ctx::Programme(_), "desc") => Field::Desc,
            (Ctx::Programme(_), "category") => Field::Category,
            _ => return,
        };
        self.field = Some(f);
        self.text.clear();
    }

    fn end_field(&mut self, f: Field) {
        let text = std::mem::take(&mut self.text);
        let text = text.trim().to_string();
        match (&mut self.ctx, f) {
            (Ctx::Channel(c), Field::DisplayName) => {
                if !text.is_empty() {
                    c.display_names.push(text)
                }
            }
            (Ctx::Programme(d), Field::Title) if !d.has_title => {
                d.has_title = true;
                d.p.title = text;
            }
            (Ctx::Programme(d), Field::Desc) if !d.has_desc => {
                d.has_desc = true;
                d.p.desc = Some(text).filter(|t| !t.is_empty());
            }
            (Ctx::Programme(d), Field::Category) if !text.is_empty() => {
                match &mut d.p.category {
                    None => d.p.category = Some(text),
                    Some(existing) => {
                        let low = text.to_lowercase();
                        let dup = existing
                            .split(',')
                            .any(|part| part.trim().to_lowercase() == low);
                        if !dup {
                            existing.push_str(", ");
                            existing.push_str(&text);
                        }
                    }
                }
            }
            _ => {}
        }
        self.field = None;
    }

    fn start_programme(&mut self, e: &BytesStart<'_>) {
        let channel = Self::attr(e, "channel").unwrap_or_default();
        let start = Self::attr(e, "start").and_then(|s| parse_xmltv_time(&s));
        let stop = Self::attr(e, "stop").and_then(|s| parse_xmltv_time(&s));
        match (start, stop) {
            (Some((start, tz1)), Some((stop, tz2))) if !channel.is_empty() => {
                if !(tz1 && tz2) {
                    self.stats.missing_timezone += 1;
                }
                self.ctx = Ctx::Programme(Box::new(ProgDraft {
                    p: Programme {
                        channel_id: channel,
                        start,
                        stop,
                        title: String::new(),
                        desc: None,
                        category: None,
                    },
                    has_title: false,
                    has_desc: false,
                }));
            }
            _ => {
                self.stats.skipped_invalid += 1;
                self.ctx = Ctx::Skip;
            }
        }
    }

    fn icon(&mut self, e: &BytesStart<'_>) {
        if let Ctx::Channel(c) = &mut self.ctx {
            if c.icon.is_none() {
                c.icon = Self::attr(e, "src");
            }
        }
    }

    fn step(&mut self) -> Result<Option<XmltvItem>, XmltvError> {
        let mut buf = std::mem::take(&mut self.buf);
        let r = self.step_with(&mut buf);
        self.buf = buf;
        r
    }

    fn step_with(&mut self, buf: &mut Vec<u8>) -> Result<Option<XmltvItem>, XmltvError> {
        loop {
            buf.clear();
            let ev = self
                .reader
                .read_event_into(buf)
                .map_err(|e| match &e {
                    // Bomba de descompressão: erro de leitura reconhecível (não vira "XML inválido").
                    quick_xml::Error::Io(io_error) if crate::limits::decoded_too_large(io_error).is_some() => {
                        XmltvError::Io(io::Error::new(io::ErrorKind::InvalidData, crate::limits::decoded_too_large(io_error).unwrap_or(crate::limits::DecodedTooLarge { limit: 0 })))
                    }
                    _ => XmltvError::Xml(e.to_string()),
                })?;
            match ev {
                Event::Eof => {
                    if !self.root_seen { return Err(XmltvError::Xml("raiz XMLTV ausente".into())); }
                    self.stats.incomplete = !self.root_closed;
                    return Ok(None);
                }
                Event::Start(e) => {
                    let name = e.local_name().as_ref().to_string();
                    if !self.root_seen {
                        if name != "tv" { return Err(XmltvError::Xml("raiz XMLTV inválida".into())); }
                        self.root_seen = true;
                    }
                    match name.as_str() {
                        "channel" => {
                            self.ctx = Ctx::Channel(XmltvChannel {
                                id: Self::attr(&e, "id").unwrap_or_default(),
                                ..Default::default()
                            })
                        }
                        "programme" => self.start_programme(&e),
                        "icon" => self.icon(&e),
                        other => self.begin_field(other),
                    }
                }
                Event::Empty(e) => {
                    if !self.root_seen {
                        if e.local_name().as_ref() != "tv" { return Err(XmltvError::Xml("raiz XMLTV inválida".into())); }
                        self.root_seen = true;
                        self.root_closed = true;
                    }
                    if e.local_name().as_ref() == "icon" {
                        self.icon(&e);
                    }
                }
                Event::Text(t) => {
                    if self.field.is_some() {
                        self.text.push_str(&t.into_inner());
                    }
                }
                Event::CData(t) => {
                    if self.field.is_some() {
                        self.text.push_str(&t.into_inner());
                    }
                }
                Event::GeneralRef(r) => {
                    if self.field.is_some() {
                        let name = r.into_inner();
                        match resolve_entity(&name) {
                            Some(s) => self.text.push_str(&s),
                            None => {
                                self.text.push('&');
                                self.text.push_str(&name);
                                self.text.push(';');
                            }
                        }
                    }
                }
                Event::End(e) => {
                    let name = e.local_name().as_ref().to_string();
                    match name.as_str() {
                        "display-name" if self.field == Some(Field::DisplayName) => {
                            self.end_field(Field::DisplayName)
                        }
                        "title" if self.field == Some(Field::Title) => self.end_field(Field::Title),
                        "desc" if self.field == Some(Field::Desc) => self.end_field(Field::Desc),
                        "category" if self.field == Some(Field::Category) => {
                            self.end_field(Field::Category)
                        }
                        "channel" => {
                            if let Ctx::Channel(c) = std::mem::replace(&mut self.ctx, Ctx::None) {
                                self.stats.channels += 1;
                                return Ok(Some(XmltvItem::Channel(c)));
                            }
                        }
                        "programme" => match std::mem::replace(&mut self.ctx, Ctx::None) {
                            Ctx::Programme(d) => {
                                self.stats.programmes += 1;
                                return Ok(Some(XmltvItem::Programme(d.p)));
                            }
                            _ => self.field = None,
                        },
                        "tv" => self.root_closed = true,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

impl<R: BufRead> Iterator for XmltvReader<R> {
    type Item = Result<XmltvItem, XmltvError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.step() {
            Ok(Some(i)) => Some(Ok(i)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}

/// Percorre o XMLTV (gzip detectado automaticamente) chamando `on_item` por elemento.
pub fn for_each<R, F>(input: R, mut on_item: F) -> Result<XmltvStats, XmltvError>
where
    R: BufRead,
    F: FnMut(XmltvItem),
{
    let input = maybe_gzip(input)?;
    let mut rd = XmltvReader::new(input);
    for item in rd.by_ref() {
        on_item(item?);
    }
    Ok(rd.stats())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xmltv_sem_fechamento_preserva_itens_completos_e_avisa() {
        let xml = b"<tv><channel id='a'><display-name>A</display-name></channel>";
        let mut items = Vec::new();
        let stats = for_each(&xml[..], |item| items.push(item)).unwrap();
        assert!(stats.incomplete);
        assert_eq!(stats.channels, 1);
        assert_eq!(items.len(), 1);
        assert!(for_each(&b"<html>erro</html>"[..], |_| {}).is_err());
    }

    #[test]
    fn t_a3_entidades() {
        assert_eq!(
            html_unescape("A &amp; B &eacute; &#233; &xyz; &"),
            "A & B é é &xyz; &"
        );
    }
}
