// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Gzip com vários membros que tolera lixo depois do último membro completo.
//!
//! Servidores e CDNs às vezes acrescentam bytes depois do fim do `.xml.gz` (preenchimento de zeros, rodapé de
//! proxy). O `MultiGzDecoder` puro falha com "invalid gzip header" ao tentar ler um novo membro nesses bytes; o
//! `GzDecoder` antigo (um membro só) ignorava a sobra. Aqui vale a regra: depois de pelo menos um membro COMPLETO
//! (CRC e tamanho conferidos), uma sobra que não começa com `1f 8b` ou cujo cabeçalho é inválido encerra o fluxo
//! sem erro. Erros dentro de um membro (dados corrompidos, truncado) continuam sendo erros, e os membros
//! concatenados válidos continuam sendo todos lidos.

use std::io::{self, BufRead, Read, Write};

use flate2::bufread::GzDecoder as ReadOne;
use flate2::write::GzDecoder as WriteOne;

use crate::limits::DecodedTooLarge;

/// Limite máximo para lixo aceito depois do último membro gzip completo.
const MAX_TRAILING_GARBAGE: usize = 64 * 1024;
const GZIP_SIGNATURE: [u8; 3] = [0x1f, 0x8b, 0x08];

#[derive(Default)]
struct TrailingCheck {
    bytes: usize,
    tail: [u8; 2],
    tail_len: usize,
}

impl TrailingCheck {
    fn feed(&mut self, chunk: &[u8]) -> io::Result<()> {
        self.bytes = self.bytes.saturating_add(chunk.len());
        if self.bytes > MAX_TRAILING_GARBAGE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "sobra após gzip excede 64 KiB"));
        }
        for &byte in chunk {
            if self.tail_len == 2 && self.tail == [GZIP_SIGNATURE[0], GZIP_SIGNATURE[1]] && byte == GZIP_SIGNATURE[2] {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "assinatura gzip após sobra"));
            }
            if self.tail_len < 2 {
                self.tail[self.tail_len] = byte;
                self.tail_len += 1;
            } else {
                self.tail[0] = self.tail[1];
                self.tail[1] = byte;
            }
        }
        Ok(())
    }
}

/// Sentinela em volta do leitor de baixo: distingue erro do próprio leitor de EOF real e guarda os bytes lidos do
/// cabeçalho do próximo membro (para checagem de `1f 8b 08` e do teto de 64 KiB caso ele falhe).
struct SentinelReader<R> {
    inner: R,
    failed: bool,
    eof: bool,
    header_bytes: Vec<u8>,
    track_header: bool,
}

impl<R> SentinelReader<R> {
    fn new(inner: R, track_header: bool) -> Self {
        Self { inner, failed: false, eof: false, header_bytes: Vec::new(), track_header }
    }

    fn record(&mut self, bytes: &[u8]) {
        if !self.track_header || bytes.is_empty() {
            return;
        }
        if self.header_bytes.len() <= MAX_TRAILING_GARBAGE {
            let take = (MAX_TRAILING_GARBAGE + 1 - self.header_bytes.len()).min(bytes.len());
            self.header_bytes.extend_from_slice(&bytes[..take]);
        }
    }
}

impl<R: Read> Read for SentinelReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.inner.read(buf) {
            Ok(0) => {
                self.eof = true;
                Ok(0)
            }
            Ok(n) => {
                self.eof = false;
                self.record(&buf[..n]);
                Ok(n)
            }
            Err(error) => {
                if error.kind() != io::ErrorKind::Interrupted {
                    self.failed = true;
                }
                Err(error)
            }
        }
    }
}

impl<R: BufRead> BufRead for SentinelReader<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        match self.inner.fill_buf() {
            Ok(buf) => {
                self.eof = buf.is_empty();
                Ok(buf)
            }
            Err(error) => {
                if error.kind() != io::ErrorKind::Interrupted {
                    self.failed = true;
                }
                Err(error)
            }
        }
    }

    fn consume(&mut self, amt: usize) {
        if self.track_header && amt > 0 {
            if let Ok(buf) = self.inner.fill_buf() {
                let count = amt.min(buf.len());
                if count > 0 {
                    let slice = buf[..count].to_vec();
                    self.record(&slice);
                }
            }
        }
        self.inner.consume(amt);
    }
}

fn drain_trailing<R: Read>(mut reader: R, already_seen: &[u8]) -> io::Result<()> {
    let mut check = TrailingCheck::default();
    check.feed(already_seen)?;
    let mut scratch = [0u8; 8192];
    loop {
        let n = reader.read(&mut scratch)?;
        if n == 0 {
            return Ok(());
        }
        check.feed(&scratch[..n])?;
    }
}

enum ReaderState<R: BufRead> {
    Member(ReadOne<SentinelReader<R>>),
    Done,
    Empty,
}

/// Leitor de gzip multimembro que termina limpo na sobra curta sem novo membro depois do último membro completo.
pub struct TolerantGzReader<R: BufRead> {
    state: ReaderState<R>,
    members: u32,
    /// Teto do texto descomprimido (soma de todos os membros); passar dele é erro, nunca truncamento.
    max_output: u64,
    produced: u64,
}

impl<R: BufRead> TolerantGzReader<R> {
    pub fn new(reader: R) -> Self {
        Self::with_limit(reader, u64::MAX)
    }

    /// Como [`new`](Self::new), com teto para o fluxo DESCOMPRIMIDO: ao passar de `max_output` bytes a leitura falha
    /// com [`DecodedTooLarge`](crate::limits::DecodedTooLarge) (bomba de descompressão).
    pub fn with_limit(reader: R, max_output: u64) -> Self {
        Self { state: ReaderState::Member(ReadOne::new(SentinelReader::new(reader, false))), members: 0, max_output, produced: 0 }
    }
}

impl<R: BufRead> Read for TolerantGzReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let ReaderState::Member(mut decoder) = std::mem::replace(&mut self.state, ReaderState::Empty) else {
                self.state = ReaderState::Done;
                return Ok(0);
            };
            match decoder.read(buf) {
                Ok(0) => {
                    // Fim de membro completo (CRC e tamanho conferidos).
                    self.members += 1;
                    let mut inner = decoder.into_inner().inner;
                    let head = inner.fill_buf()?;
                    if head.is_empty() {
                        self.state = ReaderState::Done;
                        return Ok(0);
                    }
                    if head.len() >= 2 && head[..2] != [GZIP_SIGNATURE[0], GZIP_SIGNATURE[1]] {
                        drain_trailing(inner, &[])?;
                        self.state = ReaderState::Done;
                        return Ok(0);
                    }
                    self.state = ReaderState::Member(ReadOne::new(SentinelReader::new(inner, true)));
                }
                Ok(count) => {
                    if decoder.header().is_some() {
                        decoder.get_mut().track_header = false;
                        decoder.get_mut().header_bytes.clear();
                    }
                    self.produced = self.produced.saturating_add(count as u64);
                    if self.produced > self.max_output {
                        self.state = ReaderState::Done;
                        return Err(DecodedTooLarge { limit: self.max_output }.into_io());
                    }
                    self.state = ReaderState::Member(decoder);
                    return Ok(count);
                }
                Err(error) => {
                    let sentinel = decoder.get_ref();
                    let started_magic = sentinel.header_bytes.starts_with(&[GZIP_SIGNATURE[0], GZIP_SIGNATURE[1]]);
                    let can_tolerate = self.members >= 1
                        && decoder.header().is_none()
                        && !sentinel.failed
                        && matches!(error.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof)
                        && (error.kind() != io::ErrorKind::UnexpectedEof || (sentinel.eof && !started_magic));
                    if can_tolerate {
                        let sentinel = decoder.into_inner();
                        let seen = sentinel.header_bytes;
                        let inner = sentinel.inner;
                        drain_trailing(inner, &seen)?;
                        self.state = ReaderState::Done;
                        return Ok(0);
                    }
                    self.state = ReaderState::Member(decoder);
                    return Err(error);
                }
            }
        }
    }
}

/// Descompressor gzip multimembro para blocos empurrados (`write`), com a mesma tolerância à sobra curta do fim.
pub struct TolerantGzPush {
    member: Option<WriteOne<Vec<u8>>>,
    /// Membros completos já fechados.
    members: u32,
    /// Bytes depois de um membro, ainda curtos demais para saber se começam outro (`1f 8b`).
    lead: Vec<u8>,
    /// Bytes de um possível cabeçalho novo (ainda não confirmado) para checagem caso falhe.
    pending_header: Vec<u8>,
    /// Sobra sendo conferida (até 64 KiB e sem assinatura `1f 8b 08`).
    trailing: Option<TrailingCheck>,
    out: Vec<u8>,
    /// Teto do texto descomprimido (soma de todos os membros).
    max_output: u64,
    /// Bytes descomprimidos já entregues por `take_output`.
    taken: u64,
}

impl Default for TolerantGzPush {
    fn default() -> Self {
        Self::with_limit(u64::MAX)
    }
}

impl TolerantGzPush {
    /// Descompressor com teto para o fluxo DESCOMPRIMIDO: ao passar de `max_output` bytes, `push`/`finish` falham com
    /// [`DecodedTooLarge`](crate::limits::DecodedTooLarge). A memória pendente nunca passa de uma fatia empurrada
    /// expandida (no máximo ~1000x o bloco) além do teto.
    pub fn with_limit(max_output: u64) -> Self {
        Self {
            member: Some(WriteOne::new(Vec::new())),
            members: 0,
            lead: Vec::new(),
            pending_header: Vec::new(),
            trailing: None,
            out: Vec::new(),
            max_output,
            taken: 0,
        }
    }

    fn check_limit(&self) -> io::Result<()> {
        if self.taken.saturating_add(self.out.len() as u64) > self.max_output {
            return Err(DecodedTooLarge { limit: self.max_output }.into_io());
        }
        Ok(())
    }

    /// Alimenta com bytes comprimidos. O texto descomprimido fica em [`take_output`](Self::take_output).
    pub fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some(check) = self.trailing.as_mut() {
            return check.feed(bytes);
        }
        let joined;
        let mut data = bytes;
        if !self.lead.is_empty() {
            self.lead.extend_from_slice(bytes);
            joined = std::mem::take(&mut self.lead);
            data = &joined;
        }
        while !data.is_empty() {
            if self.member.is_none() {
                if data.len() < 2 {
                    self.lead = data.to_vec();
                    return Ok(());
                }
                if data[..2] != [GZIP_SIGNATURE[0], GZIP_SIGNATURE[1]] {
                    let mut check = TrailingCheck::default();
                    check.feed(data)?;
                    self.trailing = Some(check);
                    return Ok(());
                }
                self.member = Some(WriteOne::new(Vec::new()));
                self.pending_header.clear();
            }
            let Some(member) = self.member.as_mut() else { return Ok(()) };
            match member.write(data) {
                Ok(0) => {
                    // Fim do membro: confere CRC/tamanho e passa para o próximo (que pode ser lixo).
                    member.try_finish()?;
                    self.out.append(member.get_mut());
                    self.check_limit()?;
                    self.member = None;
                    self.pending_header.clear();
                    self.members += 1;
                }
                Ok(consumed) => {
                    if self.members >= 1 {
                        if member.header().is_some() {
                            self.pending_header.clear();
                        } else {
                            self.pending_header.extend_from_slice(&data[..consumed]);
                            if self.pending_header.len() > MAX_TRAILING_GARBAGE {
                                return Err(io::Error::new(io::ErrorKind::InvalidData, "cabeçalho após sobra excede 64 KiB"));
                            }
                        }
                    }
                    self.out.append(member.get_mut());
                    self.check_limit()?;
                    data = &data[consumed..];
                }
                // Cabeçalho inválido de um membro novo depois de pelo menos um completo: confere como sobra.
                Err(_) if member.header().is_none() && self.members >= 1 => {
                    self.member = None;
                    let mut check = TrailingCheck::default();
                    check.feed(&std::mem::take(&mut self.pending_header))?;
                    check.feed(data)?;
                    self.trailing = Some(check);
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Fim do fluxo: valida o último membro (cabeçalho `1f 8b` começado ou membro truncado é erro).
    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(mut member) = self.member.take() {
            member.try_finish()?;
            self.out.append(member.get_mut());
            self.members += 1;
            self.check_limit()?;
        }
        self.lead.clear();
        self.pending_header.clear();
        Ok(())
    }

    /// Texto descomprimido desde a última chamada.
    pub fn take_output(&mut self, into: &mut Vec<u8>) {
        self.taken = self.taken.saturating_add(self.out.len() as u64);
        into.append(&mut self.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;

    fn membro(texto: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(texto).unwrap();
        encoder.finish().unwrap()
    }

    fn ler(data: &[u8]) -> io::Result<String> {
        let mut texto = String::new();
        TolerantGzReader::new(data).read_to_string(&mut texto).map(|_| texto)
    }

    fn empurrar(data: &[u8], tamanho: usize) -> io::Result<String> {
        let mut gz = TolerantGzPush::default();
        let mut out = Vec::new();
        for chunk in data.chunks(tamanho) {
            gz.push(chunk)?;
            gz.take_output(&mut out);
        }
        gz.finish()?;
        gz.take_output(&mut out);
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn defeito_original_multigzdecoder_puro_falha_com_lixo_no_fim() {
        // Controle: é o comportamento que motivou este módulo.
        let mut data = membro(b"<tv></tv>");
        data.extend_from_slice(b"\0\0\0lixo");
        let mut texto = String::new();
        assert!(flate2::bufread::MultiGzDecoder::new(&data[..]).read_to_string(&mut texto).is_err());
    }

    #[test]
    fn lixo_depois_do_ultimo_membro_e_aceito_sem_perder_membros() {
        let mut data = membro(b"<tv><a/>");
        data.extend(membro(b"<b/></tv>"));
        for lixo in [&b"\0\0\0\0"[..], b"lixo qualquer", b"\x1f", b"\x1f\x8b\x00\x00 cabecalho invalido"] {
            let mut com_lixo = data.clone();
            com_lixo.extend_from_slice(lixo);
            assert_eq!(ler(&com_lixo).unwrap(), "<tv><a/><b/></tv>", "leitor, lixo {lixo:?}");
            for tamanho in [1, 3, 4096] {
                assert_eq!(empurrar(&com_lixo, tamanho).unwrap(), "<tv><a/><b/></tv>", "empurrado {tamanho}, lixo {lixo:?}");
            }
        }
    }

    #[test]
    fn leitor_consome_o_resto_do_corpo_cru_depois_do_lixo() {
        let mut data = membro(b"<tv></tv>");
        data.extend(std::iter::repeat_n(0u8, 32_000));
        let mut reader = io::BufReader::new(&data[..]);
        let mut texto = String::new();
        TolerantGzReader::new(&mut reader).read_to_string(&mut texto).unwrap();
        assert!(reader.fill_buf().unwrap().is_empty(), "a sobra curta foi lida até o fim");
    }

    #[test]
    fn membro_bom_lixo_membro_bom_ou_sobra_grande_e_erro() {
        let primeiro = membro(b"<tv><a/>");
        let segundo = membro(b"<b/></tv>");
        for lixo in [&b"lixo"[..], b"\x1f", b"\x1f\x8b\x00\x00", b"\x1f\x8b\x00\x00lixo"] {
            let mut misturado = primeiro.clone();
            misturado.extend_from_slice(lixo);
            misturado.extend_from_slice(&segundo);
            assert!(ler(&misturado).is_err(), "leitor deveria recusar lixo no meio {lixo:?}");
            for tamanho in [1, 3, 4096] {
                assert!(empurrar(&misturado, tamanho).is_err(), "empurrado {tamanho} deveria recusar lixo no meio {lixo:?}");
            }
        }
        // Sobra maior que 64 KiB também é erro (impede engolir parte truncada grande).
        let mut grande = primeiro;
        grande.extend(std::iter::repeat_n(0u8, MAX_TRAILING_GARBAGE + 1));
        assert!(ler(&grande).is_err(), "leitor deveria recusar sobra > 64 KiB");
        for tamanho in [1, 4096] {
            assert!(empurrar(&grande, tamanho).is_err(), "empurrado {tamanho} deveria recusar sobra > 64 KiB");
        }
    }

    #[test]
    fn erro_do_leitor_de_baixo_e_cabecalho_comecado_nao_sao_tolerados() {
        struct FailingReader {
            data: Vec<u8>,
            pos: usize,
            kind: io::ErrorKind,
        }
        impl Read for FailingReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.pos >= self.data.len() {
                    return Err(io::Error::new(self.kind, "queda simulada"));
                }
                let n = (self.data.len() - self.pos).min(buf.len());
                buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
                self.pos += n;
                Ok(n)
            }
        }

        let base = membro(b"<tv><a/></tv>");
        for kind in [io::ErrorKind::UnexpectedEof, io::ErrorKind::InvalidData] {
            for sufixo in [&b""[..], b"\x1f", b"lixo"] {
                let mut data = base.clone();
                data.extend_from_slice(sufixo);
                let mut reader = TolerantGzReader::new(io::BufReader::new(FailingReader { data, pos: 0, kind }));
                let mut texto = String::new();
                assert!(reader.read_to_string(&mut texto).is_err(), "erro {kind:?} com sufixo {sufixo:?} não pode virar EOF limpo");
            }
        }

        // Leitura com buffer de tamanho 0 não pode encerrar o membro nem disparar dreno.
        let mut reader = TolerantGzReader::new(&base[..]);
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        let mut texto = String::new();
        reader.read_to_string(&mut texto).unwrap();
        assert_eq!(texto, "<tv><a/></tv>");

        // Cabeçalho `1f 8b...` começado no fim é membro cortado, não sobra (nas duas versões).
        for cabecalho in [&b"\x1f\x8b"[..], b"\x1f\x8b\x08"] {
            let mut cortado = base.clone();
            cortado.extend_from_slice(cabecalho);
            assert!(ler(&cortado).is_err(), "leitor deveria recusar {cabecalho:?} no fim");
            for tamanho in [1, 3, 4096] {
                assert!(empurrar(&cortado, tamanho).is_err(), "empurrado {tamanho} deveria recusar {cabecalho:?} no finish");
            }
        }
    }

    #[test]
    fn membro_truncado_ou_corrompido_continua_sendo_erro() {
        let completo = membro(b"<tv><a/></tv>");
        assert!(ler(&completo[..completo.len() - 4]).is_err());
        assert!(empurrar(&completo[..completo.len() - 4], 5).is_err());
        // Primeiro membro bom, segundo truncado: não é "lixo", é guia cortado.
        let mut dois = completo.clone();
        let segundo = membro(b"<b/>");
        dois.extend_from_slice(&segundo[..segundo.len() - 3]);
        assert!(ler(&dois).is_err());
        assert!(empurrar(&dois, 7).is_err());
        // Corrupção dentro do primeiro membro.
        let mut ruim = completo.clone();
        let meio = ruim.len() / 2;
        ruim[meio] ^= 0xff;
        assert!(ler(&ruim).is_err(), "o CRC pega a corrupção");
        assert!(empurrar(&ruim, 4).is_err());
    }

    #[test]
    fn lixo_sem_nenhum_membro_decodificado_continua_sendo_erro() {
        assert!(ler(b"\x1f\x8b\x00lixo").is_err());
        assert!(empurrar(b"\x1f\x8b\x00lixo de novo", 3).is_err());
    }

    /// Bomba sintética gerada aqui: 8 MiB de zeros viram ~8 KB comprimidos.
    fn bomba(mib: usize) -> Vec<u8> {
        membro(&vec![0u8; mib * 1024 * 1024])
    }

    #[test]
    fn bomba_de_descompressao_passa_do_teto_com_erro_claro_no_leitor() {
        let dados = bomba(8);
        assert!(dados.len() < 64 * 1024, "a bomba tem de ser pequena comprimida: {}", dados.len());
        // Sem teto o controle prova que a bomba é válida.
        let mut total = 0usize;
        let mut leitor = TolerantGzReader::new(&dados[..]);
        let mut buf = [0u8; 65536];
        loop {
            let n = leitor.read(&mut buf).unwrap();
            if n == 0 { break; }
            total += n;
        }
        assert_eq!(total, 8 * 1024 * 1024);
        // Com teto de 1 MiB: erro explícito, nunca texto truncado "com sucesso".
        let mut leitor = TolerantGzReader::with_limit(&dados[..], 1024 * 1024);
        let mut lidos = 0u64;
        let erro = loop {
            match leitor.read(&mut buf) {
                Ok(0) => panic!("a bomba terminou sem erro ({lidos} bytes)"),
                Ok(n) => lidos += n as u64,
                Err(e) => break e,
            }
        };
        assert_eq!(crate::limits::decoded_too_large(&erro), Some(DecodedTooLarge { limit: 1024 * 1024 }));
        assert!(erro.to_string().contains("1 MiB"), "{erro}");
        assert!(lidos <= 1024 * 1024, "nada além do teto é entregue: {lidos}");
        // Depois do erro o leitor não volta a produzir bytes.
        assert_eq!(leitor.read(&mut buf).unwrap(), 0);
    }

    #[test]
    fn teto_vale_para_a_soma_dos_membros_e_o_tamanho_exato_passa() {
        let mut dois = membro(&vec![b'a'; 600]);
        dois.extend(membro(&vec![b'b'; 600]));
        let mut texto = String::new();
        TolerantGzReader::with_limit(&dois[..], 1200).read_to_string(&mut texto).unwrap();
        assert_eq!(texto.len(), 1200);
        let erro = TolerantGzReader::with_limit(&dois[..], 1199).read_to_string(&mut String::new()).unwrap_err();
        assert!(crate::limits::decoded_too_large(&erro).is_some());
    }

    #[test]
    fn bomba_de_descompressao_passa_do_teto_com_erro_claro_nos_blocos_empurrados() {
        let dados = bomba(8);
        for tamanho in [1024, 4096, 64 * 1024] {
            let mut gz = TolerantGzPush::with_limit(1024 * 1024);
            let mut saida = Vec::new();
            let mut erro = None;
            for bloco in dados.chunks(tamanho) {
                match gz.push(bloco) {
                    Ok(()) => gz.take_output(&mut saida),
                    Err(e) => { erro = Some(e); break; }
                }
            }
            let erro = match erro {
                Some(e) => e,
                None => gz.finish().expect_err("a bomba deveria estourar o teto até o fim"),
            };
            assert_eq!(crate::limits::decoded_too_large(&erro), Some(DecodedTooLarge { limit: 1024 * 1024 }), "bloco {tamanho}");
            // O que foi entregue ao consumidor antes do erro respeita o teto (a sobra pendente não é entregue).
            assert!(saida.len() as u64 <= 1024 * 1024, "{}", saida.len());
        }
        // Dentro do teto o resultado é idêntico ao do decodificador sem teto.
        let mut gz = TolerantGzPush::with_limit(8 * 1024 * 1024);
        let mut saida = Vec::new();
        for bloco in dados.chunks(4096) { gz.push(bloco).unwrap(); gz.take_output(&mut saida); }
        gz.finish().unwrap();
        gz.take_output(&mut saida);
        assert_eq!(saida.len(), 8 * 1024 * 1024);
    }
}
