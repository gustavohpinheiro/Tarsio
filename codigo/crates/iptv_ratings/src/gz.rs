// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Leitor gzip incremental que entrega linhas: recebe bytes à medida que chegam (rede) e nunca
//! guarda mais que um bloco de saída e uma linha parcial. Rust puro (compila para wasm32).

use flate2::{Crc, Decompress, FlushDecompress, Status};

const OUT_BLOCK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Detectando o formato (precisa dos 2 primeiros bytes).
    Start,
    /// Acumulando o cabeçalho gzip.
    Header,
    Body,
    /// Acumulando o rodapé (CRC32 + tamanho) de um membro.
    Trailer(usize),
    /// Texto sem compressão (fixtures, arquivos já descompactados).
    Plain,
}

/// Decodificador incremental de `.tsv.gz` em linhas.
pub struct GzLines {
    state: State,
    head: Vec<u8>,
    dec: Decompress,
    out: Box<[u8]>,
    carry: Vec<u8>,
    /// Bytes comprimidos recebidos.
    pub bytes_in: u64,
    /// Bytes de texto produzidos.
    pub bytes_out: u64,
    /// Terminou ao menos um membro gzip inteiro.
    finished_member: bool,
    crc: Crc,
    trailer: [u8; 8],
}

impl Default for GzLines {
    fn default() -> Self {
        Self::new()
    }
}

/// Tamanho do cabeçalho gzip se `b` já o contém por inteiro; `Ok(None)` se faltam bytes.
fn header_len(b: &[u8]) -> Result<Option<usize>, String> {
    if b.len() < 10 {
        return Ok(None);
    }
    if b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return Err("cabeçalho gzip inválido".into());
    }
    let flg = b[3];
    let mut p = 10usize;
    if flg & 4 != 0 {
        if b.len() < p + 2 {
            return Ok(None);
        }
        let n = u16::from_le_bytes([b[p], b[p + 1]]) as usize;
        p += 2 + n;
    }
    for bit in [8u8, 16u8] {
        if flg & bit != 0 {
            match b.get(p..).and_then(|r| r.iter().position(|&x| x == 0)) {
                Some(z) => p += z + 1,
                None => return Ok(None),
            }
        }
    }
    if flg & 2 != 0 {
        p += 2;
    }
    Ok((b.len() >= p).then_some(p))
}

impl GzLines {
    pub fn new() -> Self {
        Self {
            state: State::Start,
            head: Vec::new(),
            dec: Decompress::new(false),
            out: vec![0u8; OUT_BLOCK].into_boxed_slice(),
            carry: Vec::new(),
            bytes_in: 0,
            bytes_out: 0,
            finished_member: false,
            crc: Crc::new(),
            trailer: [0; 8],
        }
    }

    /// Entrega mais bytes; chama `f` para cada linha completa (sem a quebra de linha).
    pub fn push(&mut self, data: &[u8], f: &mut dyn FnMut(&[u8])) -> Result<(), String> {
        self.bytes_in += data.len() as u64;
        self.feed(data, f)
    }

    fn feed(&mut self, mut data: &[u8], f: &mut dyn FnMut(&[u8])) -> Result<(), String> {
        while !data.is_empty() {
            match self.state {
                State::Start | State::Header => {
                    self.head.extend_from_slice(data);
                    let head = std::mem::take(&mut self.head);
                    if self.state == State::Start {
                        if head.len() < 2 {
                            self.head = head;
                            return Ok(());
                        }
                        if head[0] != 0x1f || head[1] != 0x8b {
                            self.state = State::Plain;
                            self.bytes_out += head.len() as u64;
                            self.emit(&head, f);
                            return Ok(());
                        }
                        self.state = State::Header;
                    }
                    match header_len(&head)? {
                        None => self.head = head,
                        Some(n) => {
                            self.state = State::Body;
                            return self.feed(&head[n..], f);
                        }
                    }
                    return Ok(());
                }
                State::Plain => {
                    self.bytes_out += data.len() as u64;
                    self.emit(data, f);
                    return Ok(());
                }
                State::Trailer(n) => {
                    let k = n.min(data.len());
                    self.trailer[8 - n..8 - n + k].copy_from_slice(&data[..k]);
                    data = &data[k..];
                    self.state = if k == n {
                        let crc = u32::from_le_bytes(self.trailer[..4].try_into().unwrap());
                        let size = u32::from_le_bytes(self.trailer[4..].try_into().unwrap());
                        if crc != self.crc.sum() || size != self.crc.amount() {
                            return Err("gzip corrompido: rodapé inválido".into());
                        }
                        self.finished_member = true;
                        self.crc.reset();
                        // possível próximo membro
                        self.dec = Decompress::new(false);
                        State::Header
                    } else {
                        State::Trailer(n - k)
                    };
                }
                State::Body => data = self.inflate(data, f)?,
            }
        }
        Ok(())
    }

    /// Descomprime o que der de `data`; devolve o que sobrou (só após o fim de um membro).
    fn inflate<'a>(
        &mut self,
        mut data: &'a [u8],
        f: &mut dyn FnMut(&[u8]),
    ) -> Result<&'a [u8], String> {
        loop {
            let (bi, bo) = (self.dec.total_in(), self.dec.total_out());
            let st = self
                .dec
                .decompress(data, &mut self.out, FlushDecompress::None)
                .map_err(|e| format!("gzip corrompido: {e}"))?;
            let used = (self.dec.total_in() - bi) as usize;
            let made = (self.dec.total_out() - bo) as usize;
            data = &data[used..];
            if made > 0 {
                self.bytes_out += made as u64;
                self.crc.update(&self.out[..made]);
                // `emit` empresta `self`; copia o ponteiro do bloco para evitar o conflito
                let out = std::mem::take(&mut self.out);
                self.emit(&out[..made], f);
                self.out = out;
            }
            match st {
                Status::StreamEnd => {
                    self.state = State::Trailer(8);
                    return Ok(data);
                }
                Status::Ok | Status::BufError => {
                    if used == 0 && made == 0 {
                        return Ok(&[]);
                    }
                    if data.is_empty() && made < self.out.len() {
                        return Ok(&[]);
                    }
                }
            }
        }
    }

    fn emit(&mut self, data: &[u8], f: &mut dyn FnMut(&[u8])) {
        let mut start = 0;
        while let Some(p) = memchr::memchr(b'\n', &data[start..]) {
            let end = start + p;
            if self.carry.is_empty() {
                f(trim_cr(&data[start..end]));
            } else {
                self.carry.extend_from_slice(&data[start..end]);
                f(trim_cr(&self.carry));
                self.carry.clear();
            }
            start = end + 1;
        }
        self.carry.extend_from_slice(&data[start..]);
    }

    /// Fim da entrada: entrega a última linha e confere se o gzip veio inteiro.
    pub fn finish(&mut self, f: &mut dyn FnMut(&[u8])) -> Result<(), String> {
        match self.state {
            State::Start if !self.head.is_empty() => {
                let b = std::mem::take(&mut self.head);
                self.emit(&b, f);
            }
            State::Body | State::Trailer(_) => return Err("download incompleto (gzip truncado)".into()),
            State::Header if !self.head.is_empty() => {
                return Err("download incompleto (gzip truncado)".into())
            }
            _ => {}
        }
        if !self.carry.is_empty() {
            let c = std::mem::take(&mut self.carry);
            f(trim_cr(&c));
        }
        Ok(())
    }

    /// O arquivo era gzip e terminou direito (ou texto puro).
    pub fn complete(&self) -> bool {
        self.finished_member || self.state == State::Plain
    }
}

fn trim_cr(l: &[u8]) -> &[u8] {
    match l.last() {
        Some(b'\r') => &l[..l.len() - 1],
        _ => l,
    }
}
