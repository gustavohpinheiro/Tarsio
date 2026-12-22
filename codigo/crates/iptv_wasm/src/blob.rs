// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Formato dos blobs guardados no IndexedDB: cabeçalho mágico + gzip (nível baixo, barato em ARM
//! lento). Blobs antigos (sem cabeçalho) continuam legíveis; a casca regrava no formato novo.
//!
//! Layout: `T N Z <codec>` (4 bytes) + carga. `codec` 1 = fluxo gzip; 0 = guardado como veio
//! (usado quando a entrada já é gzip, p.ex. um XMLTV `.gz`, que não comprime de novo).
//! O byte 4 não é texto imprimível, então nenhum M3U, JSON ou XML antigo começa assim.

use std::io::{self, Cursor, Read, Write};

use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

pub const MAGIC: [u8; 3] = *b"TNZ";
pub const CODEC_STORED: u8 = 0;
pub const CODEC_GZIP: u8 = 1;
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Bytes começam com o cabeçalho `TNZ<codec>`?
pub fn is_packed(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..3] == MAGIC && bytes[3] <= CODEC_GZIP
}

/// Compressor em fluxo: a casca empurra pedaços e recebe os bytes já comprimidos, sem nunca
/// montar a entrada inteira dentro do wasm.
pub struct Packer {
    enc: Option<GzEncoder<Vec<u8>>>,
    /// Entrada já em gzip: só repassa (codec 0).
    stored: bool,
    started: bool,
}

impl Packer {
    pub fn new(level: u32) -> Self {
        Self {
            enc: Some(GzEncoder::new(Vec::new(), Compression::new(level.min(9)))),
            stored: false,
            started: false,
        }
    }

    fn header(&self) -> [u8; 4] {
        [
            MAGIC[0],
            MAGIC[1],
            MAGIC[2],
            if self.stored {
                CODEC_STORED
            } else {
                CODEC_GZIP
            },
        ]
    }

    /// Empurra um pedaço e devolve os bytes comprimidos prontos até agora.
    pub fn push(&mut self, chunk: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        if !self.started {
            self.started = true;
            self.stored = chunk.starts_with(&GZIP_MAGIC);
            if self.stored {
                self.enc = None;
            }
            out.extend_from_slice(&self.header());
        }
        if self.stored {
            out.extend_from_slice(chunk);
        } else if let Some(enc) = self.enc.as_mut() {
            enc.write_all(chunk)?;
            out.append(enc.get_mut());
        }
        Ok(out)
    }

    /// Encerra o fluxo e devolve o resto.
    pub fn finish(&mut self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        if !self.started {
            self.started = true;
            out.extend_from_slice(&self.header());
        }
        if let Some(enc) = self.enc.take() {
            out.extend(enc.finish()?);
        }
        Ok(out)
    }
}

/// Leitor paginado para ceder o navegador entre blocos de descompressão.
pub struct Unpacker {
    reader: Box<dyn Read>,
}

impl Unpacker {
    pub fn new(packed: &[u8]) -> Self {
        let (codec, body) = if is_packed(packed) {
            (packed[3], &packed[4..])
        } else if packed.starts_with(&GZIP_MAGIC) {
            (CODEC_GZIP, packed)
        } else {
            (CODEC_STORED, packed)
        };
        let input = Cursor::new(body.to_vec());
        let reader: Box<dyn Read> = if codec == CODEC_GZIP {
            Box::new(MultiGzDecoder::new(input))
        } else {
            Box::new(input)
        };
        Self { reader }
    }
    pub fn next(&mut self, limit: usize) -> io::Result<Vec<u8>> {
        let mut out = vec![0u8; limit.clamp(1, 16 * 1024)];
        let n = self.reader.read(&mut out)?;
        out.truncate(n);
        Ok(out)
    }
}

/// Descomprime `packed` em fluxo (formato novo, gzip puro ou texto antigo), entregando pedaços a
/// `sink` (que pode falhar com uma mensagem). Nunca mantém a saída inteira.
pub fn unpack_stream(
    packed: &[u8],
    sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    unpack_stream_limited(packed, u64::MAX, sink)
}

/// Como [`unpack_stream`], aplicando um teto máximo de bytes descomprimidos.
pub fn unpack_stream_limited(
    packed: &[u8],
    max_decoded: u64,
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    const STEP: usize = 256 * 1024;
    let (codec, body) = if is_packed(packed) {
        (packed[3], &packed[4..])
    } else if packed.starts_with(&GZIP_MAGIC) {
        (CODEC_GZIP, packed)
    } else {
        (CODEC_STORED, packed)
    };
    if codec == CODEC_STORED {
        // entrada legada: entrega em pedaços, sem cópia
        let mut total = 0u64;
        for c in body.chunks(STEP * 4) {
            total = total.saturating_add(c.len() as u64);
            if total > max_decoded {
                return Err(iptv_core::limits::DecodedTooLarge { limit: max_decoded }.to_string());
            }
            sink(c)?;
        }
        return Ok(());
    }
    let mut dec = iptv_core::limits::LimitReader::new(MultiGzDecoder::new(body), max_decoded);
    let mut buf = vec![0u8; STEP];
    loop {
        let n = dec
            .read(&mut buf)
            .map_err(|e| format!("gzip inválido: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        sink(&buf[..n])?;
    }
}

/// Descomprime tudo para memória (blobs pequenos: JSON do Xtream, estado do IMDb).
pub fn unpack(packed: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    unpack_stream(packed, |c| {
        out.extend_from_slice(c);
        Ok(())
    })?;
    Ok(out)
}

/// Comprime de uma vez (testes e blobs pequenos).
pub fn pack(bytes: &[u8], level: u32) -> Vec<u8> {
    let mut p = Packer::new(level);
    let mut out = p.push(bytes).unwrap_or_default();
    out.extend(p.finish().unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_ida_e_volta() {
        let src: Vec<u8> = (0..100_000u32)
            .flat_map(|i| format!("linha {i}\n").into_bytes())
            .collect();
        let p = pack(&src, 1);
        assert!(is_packed(&p));
        assert!(p.len() < src.len() / 3);
        assert_eq!(unpack(&p).unwrap(), src);
    }

    #[test]
    fn t_em_pedacos_igual_a_de_uma_vez() {
        let src = b"#EXTM3U\n#EXTINF:-1,A\nhttp://x.invalid/a\n".repeat(5000);
        let mut p = Packer::new(1);
        let mut out = Vec::new();
        for c in src.chunks(777) {
            out.extend(p.push(c).unwrap());
        }
        out.extend(p.finish().unwrap());
        assert_eq!(unpack(&out).unwrap(), src);
    }

    #[test]
    fn t_legado_sem_cabecalho_continua_legivel() {
        assert!(!is_packed(b"#EXTM3U\n"));
        assert_eq!(unpack(b"#EXTM3U\n").unwrap(), b"#EXTM3U\n");
        assert_eq!(unpack(b"{\"a\":1}").unwrap(), b"{\"a\":1}");
    }

    #[test]
    fn t_gzip_de_entrada_nao_recomprime() {
        let gz = {
            let mut e = GzEncoder::new(Vec::new(), Compression::new(1));
            e.write_all(b"<tv></tv>").unwrap();
            e.finish().unwrap()
        };
        let p = pack(&gz, 1);
        assert_eq!(p[3], CODEC_STORED);
        assert_eq!(&p[4..], &gz[..]);
        // codec 0: o corpo é a entrada original (um gzip válido para o importador de XMLTV)
        assert_eq!(unpack(&p).unwrap(), gz);
    }

    #[test]
    fn t_vazio() {
        let p = pack(b"", 1);
        assert_eq!(unpack(&p).unwrap(), b"");
    }
}
