//! Leitura incremental de XMLTV, sem manter o documento inteiro em memória.

use std::io::{Cursor, Write};

use flate2::write::GzDecoder;

use crate::xmltv::{XmltvError, XmltvItem, XmltvReader};

const MAX_ELEMENT: usize = 8 * 1024 * 1024;

/// Recebe blocos arbitrários de XML simples ou gzip e devolve itens completos.
/// Um elemento individual é limitado para impedir crescimento ilimitado em resposta inválida.
pub struct XmltvStream {
    mode: Option<bool>,
    prefix: Vec<u8>,
    gzip: Option<GzDecoder<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    depth: usize,
    element: Option<usize>,
    root_seen: bool,
    root_closed: bool,
}

impl Default for XmltvStream {
    fn default() -> Self {
        Self { mode: None, prefix: Vec::new(), gzip: None, buf: Vec::new(), pos: 0,
            depth: 0, element: None, root_seen: false, root_closed: false }
    }
}

impl XmltvStream {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<XmltvItem>, XmltvError> {
        if self.mode.is_none() {
            self.prefix.extend_from_slice(bytes);
            if self.prefix.len() < 2 { return Ok(Vec::new()); }
            let gzip = self.prefix.starts_with(&[0x1f, 0x8b]);
            self.mode = Some(gzip);
            if gzip { self.gzip = Some(GzDecoder::new(Vec::new())); }
            let prefix = std::mem::take(&mut self.prefix);
            return self.push(&prefix);
        }
        if let Some(gz) = &mut self.gzip {
            gz.write_all(bytes)?;
            self.buf.extend_from_slice(gz.get_ref());
            gz.get_mut().clear();
        } else {
            self.buf.extend_from_slice(bytes);
        }
        self.parse_available()
    }

    /// Valida a terminação do gzip e informa se o fechamento de `tv` estava ausente.
    pub fn finish(&mut self) -> Result<(Vec<XmltvItem>, bool), XmltvError> {
        if self.mode.is_none() {
            let prefix = std::mem::take(&mut self.prefix);
            self.mode = Some(false);
            self.buf.extend_from_slice(&prefix);
        }
        if let Some(mut gz) = self.gzip.take() {
            gz.try_finish()?;
            self.buf.extend_from_slice(gz.get_ref());
        }
        let items = self.parse_available()?;
        if !self.root_seen { return Err(XmltvError::Xml("raiz XMLTV ausente".into())); }
        Ok((items, !self.root_closed))
    }

    fn parse_available(&mut self) -> Result<Vec<XmltvItem>, XmltvError> {
        let mut out = Vec::new();
        while self.pos < self.buf.len() {
            let Some(relative) = self.buf[self.pos..].iter().position(|b| *b == b'<') else {
                self.pos = self.buf.len(); break;
            };
            let start = self.pos + relative;
            let tail = &self.buf[start..];
            let (end, special) = if tail.starts_with(b"<!--") {
                match find(tail, b"-->") { Some(i) => (start + i + 3, true), None => break }
            } else if tail.starts_with(b"<![CDATA[") {
                match find(tail, b"]]>") { Some(i) => (start + i + 3, true), None => break }
            } else if tail.starts_with(b"<?") {
                match find(tail, b"?>") { Some(i) => (start + i + 2, true), None => break }
            } else {
                let mut quote = 0u8; let mut bracket = 0usize; let mut found = None;
                for (i, &b) in tail.iter().enumerate().skip(1) {
                    if quote != 0 { if b == quote { quote = 0; } continue; }
                    match b { b'\'' | b'"' => quote = b, b'[' if tail.starts_with(b"<!") => bracket += 1,
                        b']' if bracket > 0 => bracket -= 1,
                        b'>' if bracket == 0 => { found = Some(start + i + 1); break; }, _ => {} }
                }
                match found { Some(end) => (end, tail.starts_with(b"<!")), None => break }
            };
            if !special {
                let tag = &self.buf[start + 1..end - 1];
                let closing = tag.first() == Some(&b'/');
                let name_start = usize::from(closing);
                let name_end = tag[name_start..].iter().position(|b| b.is_ascii_whitespace() || *b == b'/').map_or(tag.len(), |i| i + name_start);
                let name = &tag[name_start..name_end];
                let empty = tag.iter().rev().find(|b| !b.is_ascii_whitespace()) == Some(&b'/');
                if !self.root_seen {
                    if closing || name != b"tv" { return Err(XmltvError::Xml("raiz XMLTV inválida".into())); }
                    self.root_seen = true;
                    if empty { self.root_closed = true; } else { self.depth = 1; }
                } else if closing {
                    if self.depth == 0 { return Err(XmltvError::Xml("fechamento inesperado".into())); }
                    self.depth -= 1;
                    if self.depth == 0 {
                        if name != b"tv" { return Err(XmltvError::Xml("raiz XMLTV inválida".into())); }
                        self.root_closed = true;
                    } else if self.depth == 1 {
                        if let Some(from) = self.element.take() { parse_item(&self.buf[from..end], &mut out)?; }
                    }
                } else if self.depth > 0 {
                    if self.depth == 1 && (name == b"channel" || name == b"programme") {
                        self.element = Some(start);
                    }
                    if !empty { self.depth += 1; }
                    else if self.depth == 1 {
                        if let Some(from) = self.element.take() { parse_item(&self.buf[from..end], &mut out)?; }
                    }
                }
            }
            self.pos = end;
            if self.element.is_none() && self.pos > 64 * 1024 {
                self.buf.drain(..self.pos); self.pos = 0;
            }
            if self.buf.len().saturating_sub(self.element.unwrap_or(self.pos)) > MAX_ELEMENT {
                return Err(XmltvError::Xml("elemento XMLTV excede o limite".into()));
            }
        }
        if self.element.is_none() && self.pos > 0 {
            self.buf.drain(..self.pos); self.pos = 0;
        }
        if self.buf.len() > MAX_ELEMENT { return Err(XmltvError::Xml("elemento XMLTV excede o limite".into())); }
        Ok(out)
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|part| part == needle)
}

fn parse_item(bytes: &[u8], out: &mut Vec<XmltvItem>) -> Result<(), XmltvError> {
    let mut xml = Vec::with_capacity(bytes.len() + 9);
    xml.extend_from_slice(b"<tv>"); xml.extend_from_slice(bytes); xml.extend_from_slice(b"</tv>");
    for item in XmltvReader::new(Cursor::new(xml)) { out.push(item?); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};

    #[test]
    fn divide_xml_e_gzip_em_fronteiras_arbitrarias() {
        let xml = b"<?xml version=\"1.0\"?><tv><!-- x --><channel id=\"a\"><display-name>A &amp; B</display-name></channel><programme channel=\"a\" start=\"20250101000000 +0000\" stop=\"20250101010000 +0000\"><title><![CDATA[Um < dois]]></title></programme></tv>";
        let expected: Vec<_> = XmltvReader::new(Cursor::new(xml)).collect::<Result<_, _>>().unwrap();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default()); encoder.write_all(xml).unwrap();
        for data in [xml.to_vec(), encoder.finish().unwrap()] {
            for size in [1, 2, 7, 97] {
                let mut parser = XmltvStream::default(); let mut got = Vec::new();
                for chunk in data.chunks(size) { got.extend(parser.push(chunk).unwrap()); }
                let (tail, incomplete) = parser.finish().unwrap(); got.extend(tail);
                assert!(!incomplete); assert_eq!(got, expected);
            }
        }
    }

    #[test]
    fn cinquenta_megabytes_nao_acumulam_o_documento() {
        let mut stream = XmltvStream::default();
        stream.push(b"<tv>").unwrap();
        let entry = format!("<programme channel=\"a\" start=\"20250101000000 +0000\" stop=\"20250101010000 +0000\"><title>{}</title></programme>", "x".repeat(1000));
        let block = entry.repeat(16);
        let mut count = 0usize;
        let mut peak = 0usize;
        for _ in 0..3200 {
            count += stream.push(block.as_bytes()).unwrap().len();
            peak = peak.max(stream.buf.len());
        }
        count += stream.push(b"</tv>").unwrap().len();
        assert!(!stream.finish().unwrap().1);
        assert!(block.len() * 3200 > 50 * 1024 * 1024);
        assert_eq!(count, 51200);
        assert!(peak < 64 * 1024, "buffer máximo: {peak}");
    }

    #[test]
    fn detecta_gzip_truncado_e_xml_incompleto() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(b"<tv><channel id='a'><display-name>A</display-name></channel></tv>").unwrap();
        let gzip = encoder.finish().unwrap();
        let mut stream = XmltvStream::default();
        stream.push(&gzip[..gzip.len() - 5]).unwrap();
        assert!(stream.finish().is_err());
        let mut stream = XmltvStream::default();
        assert_eq!(stream.push(b"<tv><channel id='a'><display-name>A</display-name></channel>").unwrap().len(), 1);
        assert!(stream.finish().unwrap().1);
    }
}
