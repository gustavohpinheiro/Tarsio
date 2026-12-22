// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Leitura incremental de XMLTV, sem manter o documento inteiro em memória.

use std::io::Cursor;

use crate::gzip_tolerante::TolerantGzPush;
use crate::limits::{DecodedTooLarge, MAX_DECODED_XMLTV};

use crate::xmltv::{XmltvError, XmltvItem, XmltvReader};

const MAX_ELEMENT: usize = 8 * 1024 * 1024;

/// Recebe blocos arbitrários de XML simples ou gzip (inclusive com vários membros) e devolve itens completos.
/// Um elemento individual é limitado para impedir crescimento ilimitado em resposta inválida.
/// A busca do fim de comentário, CDATA, instrução ou marca continua de onde parou a cada bloco (custo linear).
#[derive(Default)]
pub struct XmltvStream {
    mode: Option<bool>,
    prefix: Vec<u8>,
    gzip: Option<TolerantGzPush>,
    buf: Vec<u8>,
    pos: usize,
    depth: usize,
    element: Option<usize>,
    root_seen: bool,
    root_closed: bool,
    /// Bytes já examinados da construção incompleta que começa em `pos`.
    resume: usize,
    quote: u8,
    bracket: usize,
    /// Itens descartados por XML malformado dentro do próprio elemento.
    skipped: u64,
    /// Itens entregues até agora: guia em que tudo foi descartado é inválido, não vazio.
    produced: u64,
    /// Teto do texto descomprimido (`None` = [`MAX_DECODED_XMLTV`]).
    max_decoded: Option<u64>,
    /// Texto XML já produzido (descomprimido, se gzip).
    decoded: u64,
}

impl XmltvStream {
    /// Como `default`, com teto próprio para o fluxo descomprimido (bomba de descompressão = erro, não truncamento).
    pub fn with_max_decoded(limit: u64) -> Self {
        Self { max_decoded: Some(limit), ..Self::default() }
    }

    fn limit(&self) -> u64 {
        self.max_decoded.unwrap_or(MAX_DECODED_XMLTV)
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<XmltvItem>, XmltvError> {
        if self.mode.is_none() {
            self.prefix.extend_from_slice(bytes);
            if self.prefix.len() < 2 { return Ok(Vec::new()); }
            let gzip = self.prefix.starts_with(&[0x1f, 0x8b]);
            self.mode = Some(gzip);
            if gzip { self.gzip = Some(TolerantGzPush::with_limit(self.limit())); }
            let prefix = std::mem::take(&mut self.prefix);
            return self.push(&prefix);
        }
        if let Some(gz) = &mut self.gzip {
            gz.push(bytes)?;
            gz.take_output(&mut self.buf);
        } else {
            self.decoded = self.decoded.saturating_add(bytes.len() as u64);
            if self.decoded > self.limit() { return Err(DecodedTooLarge { limit: self.limit() }.into_io().into()); }
            self.buf.extend_from_slice(bytes);
        }
        let items = self.parse_available()?;
        self.produced += items.len() as u64;
        Ok(items)
    }

    /// Valida a terminação do gzip e informa se o fechamento de `tv` estava ausente.
    pub fn finish(&mut self) -> Result<(Vec<XmltvItem>, bool), XmltvError> {
        if self.mode.is_none() {
            let prefix = std::mem::take(&mut self.prefix);
            self.mode = Some(false);
            self.buf.extend_from_slice(&prefix);
        }
        if let Some(mut gz) = self.gzip.take() {
            gz.finish()?;
            gz.take_output(&mut self.buf);
        }
        let items = self.parse_available()?;
        self.produced += items.len() as u64;
        if !self.root_seen { return Err(XmltvError::Xml("raiz XMLTV ausente".into())); }
        if self.produced == 0 && self.skipped > 0 { return Err(XmltvError::Xml("nenhum elemento XMLTV válido".into())); }
        Ok((items, !self.root_closed))
    }

    /// Elementos ignorados por conterem XML irrecuperável (o resto do guia segue válido).
    pub fn skipped_items(&self) -> u64 { self.skipped }

    fn reset_scan(&mut self) { self.resume = 0; self.quote = 0; self.bracket = 0; }

    fn parse_available(&mut self) -> Result<Vec<XmltvItem>, XmltvError> {
        let mut out = Vec::new();
        while self.pos < self.buf.len() {
            let Some(relative) = self.buf[self.pos..].iter().position(|b| *b == b'<') else {
                self.pos = self.buf.len(); self.reset_scan(); break;
            };
            if relative > 0 { self.reset_scan(); }
            let start = self.pos + relative;
            self.pos = start;
            let tail = &self.buf[start..];
            if tail.len() < 2 { break; }
            // '<' sem escape no texto ("A < B") não abre marca: segue como texto.
            if !(tail[1].is_ascii_alphabetic() || matches!(tail[1], b'/' | b'!' | b'?' | b'_' | b':')) {
                self.pos = start + 1; self.reset_scan(); continue;
            }
            let incomplete_prefix = |needle: &[u8]| tail.len() < needle.len() && needle.starts_with(tail);
            if incomplete_prefix(b"<!--") || incomplete_prefix(b"<![CDATA[") { break; }
            let (end, special) = if tail.starts_with(b"<!--") {
                match find_from(tail, b"-->", self.resume) { Ok(i) => (start + i + 3, true), Err(seen) => { self.resume = seen; break; } }
            } else if tail.starts_with(b"<![CDATA[") {
                match find_from(tail, b"]]>", self.resume) { Ok(i) => (start + i + 3, true), Err(seen) => { self.resume = seen; break; } }
            } else if tail.starts_with(b"<?") {
                match find_from(tail, b"?>", self.resume) { Ok(i) => (start + i + 2, true), Err(seen) => { self.resume = seen; break; } }
            } else {
                let declaration = tail.starts_with(b"<!");
                let mut quote = self.quote; let mut bracket = self.bracket; let mut found = None;
                for (i, &b) in tail.iter().enumerate().skip(self.resume.max(1)) {
                    if quote != 0 { if b == quote { quote = 0; } continue; }
                    match b { b'\'' | b'"' => quote = b, b'[' if declaration => bracket += 1,
                        b']' if bracket > 0 => bracket -= 1,
                        b'>' if bracket == 0 => { found = Some(start + i + 1); break; }, _ => {} }
                }
                match found {
                    Some(end) => (end, declaration),
                    None => { self.resume = tail.len(); self.quote = quote; self.bracket = bracket; break; }
                }
            };
            self.reset_scan();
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
                        if let Some(from) = self.element.take() { self.skipped += parse_item(&self.buf[from..end], &mut out)?; }
                    }
                } else if self.depth > 0 {
                    if self.depth == 1 && (name == b"channel" || name == b"programme") {
                        self.element = Some(start);
                    }
                    if !empty { self.depth += 1; }
                    else if self.depth == 1 {
                        if let Some(from) = self.element.take() { self.skipped += parse_item(&self.buf[from..end], &mut out)?; }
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

/// Procura `needle` em `haystack` a partir de `from` (menos a sobreposição possível). `Err(n)` = já examinados `n` bytes.
fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Result<usize, usize> {
    let begin = from.saturating_sub(needle.len() - 1);
    match haystack.get(begin..).and_then(|rest| rest.windows(needle.len()).position(|part| part == needle)) {
        Some(i) => Ok(begin + i),
        None => Err(haystack.len()),
    }
}

/// Escapa `<` e `&` soltos no texto, para recuperar um elemento com XML quase válido.
fn sanitize(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 16);
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'<' if !bytes.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, b'/' | b'!' | b'?' | b'_' | b':')) => out.extend_from_slice(b"&lt;"),
            b'&' => {
                let rest = &bytes[i + 1..];
                let semicolon = rest.iter().take(12).position(|c| *c == b';');
                let valid = semicolon.is_some_and(|n| n > 0 && rest[..n].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'#'));
                if valid { out.push(b); } else { out.extend_from_slice(b"&amp;"); }
            }
            _ => out.push(b),
        }
    }
    out
}

/// Lê um elemento completo. Devolve quantos itens foram descartados (0 ou 1): XML ruim dentro de um
/// único canal/programa não invalida o guia inteiro.
fn parse_item(bytes: &[u8], out: &mut Vec<XmltvItem>) -> Result<u64, XmltvError> {
    let attempt = |source: &[u8]| -> Result<Vec<XmltvItem>, XmltvError> {
        let mut xml = Vec::with_capacity(source.len() + 9);
        xml.extend_from_slice(b"<tv>"); xml.extend_from_slice(source); xml.extend_from_slice(b"</tv>");
        XmltvReader::new(Cursor::new(xml)).collect()
    };
    match attempt(bytes).or_else(|_| attempt(&sanitize(bytes))) {
        Ok(items) => { out.extend(items); Ok(0) }
        Err(_) => Ok(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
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

    fn collect(data: &[u8], size: usize) -> (Vec<XmltvItem>, bool, u64) {
        let mut parser = XmltvStream::default(); let mut got = Vec::new();
        for chunk in data.chunks(size) { got.extend(parser.push(chunk).unwrap()); }
        let (tail, incomplete) = parser.finish().unwrap(); got.extend(tail);
        (got, incomplete, parser.skipped_items())
    }

    #[test]
    fn comentario_grande_e_procurado_em_tempo_linear() {
        let mut xml = b"<tv><!--".to_vec();
        xml.extend(std::iter::repeat_n(b'x', 4 * 1024 * 1024));
        xml.extend_from_slice(b"--><channel id='a'><display-name>A</display-name></channel></tv>");
        let started = std::time::Instant::now();
        let (items, incomplete, _) = collect(&xml, 64);
        assert_eq!(items.len(), 1); assert!(!incomplete);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "busca quadrática: {:?}", started.elapsed());
    }

    #[test]
    fn menor_e_e_comercial_sem_escape_nao_derrubam_o_guia() {
        let xml = b"<tv><channel id='a'><display-name>A</display-name></channel><programme channel='a' start='20250101000000 +0000' stop='20250101010000 +0000'><title>Fulano < Beltrano & Cia</title></programme><programme channel='a' start='20250101010000 +0000' stop='20250101020000 +0000'><title>Normal</title></programme></tv>";
        for size in [1, 5, 4096] {
            let (items, incomplete, skipped) = collect(xml, size);
            assert_eq!(items.len(), 3, "tamanho {size}"); assert!(!incomplete); assert_eq!(skipped, 0);
            let titles: Vec<String> = items.iter().filter_map(|i| match i { XmltvItem::Programme(p) => Some(p.title.clone()), _ => None }).collect();
            assert_eq!(titles, ["Fulano < Beltrano & Cia", "Normal"]);
        }
    }

    #[test]
    fn elemento_irrecuperavel_e_descartado_sem_perder_o_resto() {
        let xml = b"<tv><programme channel='a' start='x'><title>Ruim texto</titulo></programme><channel id='ok'><display-name>Ok</display-name></channel></tv>";
        let (items, _, skipped) = collect(xml, 7);
        assert_eq!(skipped, 1);
        assert!(items.iter().any(|i| matches!(i, XmltvItem::Channel(c) if c.id == "ok")));
    }

    #[test]
    fn guia_inteiro_ilegivel_e_erro_e_nao_guia_vazio() {
        let mut stream = XmltvStream::default();
        let mut bytes = b"<tv><channel id=\"a\"><display-name>Not".to_vec();
        bytes.extend_from_slice(&[0xed, 0x63, 0x69, 0x61]);
        bytes.extend_from_slice(b"s</display-name></channel></tv>");
        stream.push(&bytes).unwrap();
        assert!(stream.finish().is_err());
    }

    #[test]
    fn gzip_com_lixo_no_fim_e_aceito_e_sem_membro_valido_nao() {
        let parte = |texto: &[u8]| { let mut e = GzEncoder::new(Vec::new(), Compression::default()); e.write_all(texto).unwrap(); e.finish().unwrap() };
        let mut data = parte(b"<tv><channel id='a'><display-name>A</display-name></channel>");
        data.extend(parte(b"<channel id='b'><display-name>B</display-name></channel></tv>"));
        data.extend_from_slice(b"\0\0\0\0 lixo depois do ultimo membro");
        for size in [1, 13, 4096] {
            let (items, incomplete, _) = collect(&data, size);
            assert_eq!(items.len(), 2, "tamanho {size}"); assert!(!incomplete);
        }
        // Sem nenhum membro completo antes, a sobra com cabeçalho inválido continua sendo erro.
        let mut stream = XmltvStream::default();
        let result = stream.push(b"\x1f\x8b\x00 isto nao e gzip").map(|_| ()).and_then(|()| stream.finish().map(|_| ()));
        assert!(result.is_err());
    }

    #[test]
    fn bomba_de_descompressao_no_guia_e_erro_claro_com_gzip_e_com_texto_puro() {
        // Bomba sintética: ~6 MiB de espaços dentro de um <tv> viram poucos KB comprimidos.
        let mut xml = b"<tv>".to_vec();
        xml.extend(std::iter::repeat_n(b' ', 6 * 1024 * 1024));
        xml.extend_from_slice(b"<channel id='a'><display-name>A</display-name></channel></tv>");
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default()); encoder.write_all(&xml).unwrap();
        let gzip = encoder.finish().unwrap();
        assert!(gzip.len() < 64 * 1024);
        let rodar = |dados: &[u8], limite: u64, tamanho: usize| -> Result<usize, XmltvError> {
            let mut parser = XmltvStream::with_max_decoded(limite);
            let mut itens = 0;
            for bloco in dados.chunks(tamanho) { itens += parser.push(bloco)?.len(); }
            itens += parser.finish()?.0.len();
            Ok(itens)
        };
        // Dentro do teto funciona e entrega o canal.
        assert_eq!(rodar(&gzip, 8 * 1024 * 1024, 4096).unwrap(), 1);
        assert_eq!(rodar(&xml, 8 * 1024 * 1024, 65536).unwrap(), 1);
        // Acima do teto: erro de leitura com a mensagem da bomba, em gzip e em texto puro.
        for (dados, tamanho) in [(&gzip[..], 1024), (&gzip[..], 4096), (&xml[..], 65536)] {
            let erro = rodar(dados, 1024 * 1024, tamanho).expect_err("deveria estourar o teto");
            assert!(matches!(&erro, XmltvError::Io(e) if crate::limits::decoded_too_large(e).is_some()), "{erro:?}");
            assert!(erro.to_string().contains("arquivo grande demais"), "{erro}");
        }
    }

    #[test]
    fn gzip_com_varios_membros() {
        let parte = |texto: &[u8]| { let mut e = GzEncoder::new(Vec::new(), Compression::default()); e.write_all(texto).unwrap(); e.finish().unwrap() };
        let mut data = parte(b"<tv><channel id='a'><display-name>A</display-name></channel>");
        data.extend(parte(b"<channel id='b'><display-name>B</display-name></channel></tv>"));
        for size in [1, 13, 4096] {
            let (items, incomplete, _) = collect(&data, size);
            assert_eq!(items.len(), 2, "tamanho {size}"); assert!(!incomplete);
        }
    }
}