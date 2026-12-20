//! Gzip com vários membros que tolera lixo depois do último membro completo.
//!
//! Servidores e CDNs às vezes acrescentam bytes depois do fim do `.xml.gz` (preenchimento de zeros, rodapé de
//! proxy). O `MultiGzDecoder` puro falha com "invalid gzip header" ao tentar ler um novo membro nesses bytes; o
//! `GzDecoder` antigo (um membro só) ignorava a sobra. Aqui vale a regra: depois de pelo menos um membro COMPLETO
//! (CRC e tamanho conferidos), uma sobra que não começa com `1f 8b` ou cujo cabeçalho é inválido encerra o fluxo
//! sem erro. Erros dentro de um membro (dados corrompidos, truncado) continuam sendo erros, e os membros
//! concatenados válidos continuam sendo todos lidos.

use std::io::{self, BufRead, Read, Write};

use flate2::bufread::MultiGzDecoder as ReadMulti;
use flate2::write::GzDecoder as WriteOne;

/// Leitor de gzip multimembro que termina limpo na sobra depois do último membro completo.
pub struct TolerantGzReader<R: BufRead> {
    inner: ReadMulti<R>,
    produced: bool,
    done: bool,
}

impl<R: BufRead> TolerantGzReader<R> {
    pub fn new(reader: R) -> Self {
        Self { inner: ReadMulti::new(reader), produced: false, done: false }
    }
}

impl<R: BufRead> Read for TolerantGzReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done {
            return Ok(0);
        }
        match self.inner.read(buf) {
            Ok(count) => {
                if count > 0 {
                    self.produced = true;
                }
                Ok(count)
            }
            // `header()` vazio = o erro veio do cabeçalho de um membro novo (os membros anteriores, se houve saída, já
            // fecharam com CRC conferido); erro dentro de um membro tem cabeçalho.
            // Só erros de formato (ou cabeçalho curto no fim): falha de rede ou cancelamento continuam erros.
            Err(error)
                if self.produced
                    && self.inner.header().is_none()
                    && matches!(error.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof) =>
            {
                self.done = true;
                // Consome o resto do corpo cru para que a contagem de bytes lidos seja a do arquivo inteiro. Falha de
                // rede aqui continua sendo falha de rede.
                io::copy(self.inner.get_mut(), &mut io::sink())?;
                Ok(0)
            }
            Err(error) => Err(error),
        }
    }
}

/// Descompressor gzip multimembro para blocos empurrados (`write`), com a mesma tolerância à sobra do fim.
pub struct TolerantGzPush {
    member: Option<WriteOne<Vec<u8>>>,
    /// Membros completos já fechados.
    members: u32,
    /// Bytes depois de um membro, ainda curtos demais para saber se começam outro (`1f 8b`).
    lead: Vec<u8>,
    /// Sobra descartada: o resto do fluxo é ignorado.
    ignoring: bool,
    out: Vec<u8>,
}

impl Default for TolerantGzPush {
    fn default() -> Self {
        Self { member: Some(WriteOne::new(Vec::new())), members: 0, lead: Vec::new(), ignoring: false, out: Vec::new() }
    }
}

impl TolerantGzPush {
    /// Alimenta com bytes comprimidos. O texto descomprimido fica em [`take_output`](Self::take_output).
    pub fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.ignoring {
            return Ok(());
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
                if data[..2] != [0x1f, 0x8b] {
                    self.ignoring = true;
                    return Ok(());
                }
                self.member = Some(WriteOne::new(Vec::new()));
            }
            let Some(member) = self.member.as_mut() else { return Ok(()) };
            match member.write(data) {
                Ok(0) => {
                    // Fim do membro: confere CRC/tamanho e passa para o próximo (que pode ser lixo).
                    member.try_finish()?;
                    self.out.append(member.get_mut());
                    self.member = None;
                    self.members += 1;
                }
                Ok(consumed) => {
                    self.out.append(member.get_mut());
                    data = &data[consumed..];
                }
                // Cabeçalho inválido de um membro novo depois de pelo menos um completo: é sobra.
                Err(_) if member.header().is_none() && self.members >= 1 => {
                    self.member = None;
                    self.ignoring = true;
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Fim do fluxo: valida o último membro (truncado é erro) e ignora sobra curta.
    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(mut member) = self.member.take() {
            match member.try_finish() {
                Ok(()) => {
                    self.out.append(member.get_mut());
                    self.members += 1;
                }
                Err(error)
                    if self.members >= 1
                        && member.header().is_none()
                        && matches!(
                            error.kind(),
                            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                        ) => {}
                Err(error) => return Err(error),
            }
        }
        self.lead.clear();
        Ok(())
    }

    /// Texto descomprimido desde a última chamada.
    pub fn take_output(&mut self, into: &mut Vec<u8>) {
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
        for lixo in [&b"\0\0\0\0"[..], b"lixo qualquer", b"\x1f", b"\x1f\x8b", b"\x1f\x8b\x08", b"\x1f\x8b\x00\x00 cabecalho invalido"] {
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
        data.extend(std::iter::repeat_n(0u8, 100_000));
        let mut reader = io::BufReader::new(&data[..]);
        let mut texto = String::new();
        TolerantGzReader::new(&mut reader).read_to_string(&mut texto).unwrap();
        assert!(reader.fill_buf().unwrap().is_empty(), "a sobra foi lida até o fim");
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
}
