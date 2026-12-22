// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Cifra e compressão no aparelho para backup das configurações na nuvem.
//!
//! Código aleatório de 24 caracteres (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`) em alfabeto sem
//! ambiguidade (`23456789ABCDEFGHJKLMNPQRSTUVWXYZ`):
//! - 10 caracteres (50 bits): identificador público do backup (`id`) no servidor;
//! - 13 caracteres (65 bits): segredo de entrada do KDF;
//! - 1 caractere (5 bits): dígito verificador SHA-256 para pegar erro de digitação antes da rede.
//!
//! KDF: uma passada única de PBKDF2-HMAC-SHA256 (200 000 iterações, saída de 32 bytes) alimenta
//! expansão por HMAC-SHA256 com rótulos distintos para o token de escrita (`tbk.<base64url>`) e a
//! chave mestra de cifra, isolados entre si. A carga (JSON do `ConfigExport`) é comprimida com gzip
//! e cifrada com XChaCha20-Poly1305 usando sal e nonce aleatórios por gravação, vinculando cabeçalho
//! e `id` como AAD.

use std::io::{Read, Write};

use base64::engine::general_purpose::{STANDARD as BASE64_STD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use rand::Rng;
use sha2::{Digest, Sha256};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

use crate::config_export::MAX_CONFIG_BYTES;
use crate::limits::{decoded_too_large, LimitReader};

/// Alfabeto de 32 caracteres sem `0`/`O` nem `1`/`I` (5 bits exatos por caractere).
pub const BACKUP_CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
pub const BACKUP_ID_LEN: usize = 10;
pub const BACKUP_SECRET_LEN: usize = 13;
pub const BACKUP_CODE_LEN: usize = BACKUP_ID_LEN + BACKUP_SECRET_LEN + 1;
pub const KDF_ITERATIONS: u32 = 200_000;
/// Teto do blob cifrado (600 KiB): acompanha `MAX_CONFIG_BYTES` (512 KiB JSON) com folga para cabeçalho e gzip.
pub const MAX_BACKUP_BYTES: usize = 600 * 1024;

const BLOB_MAGIC: [u8; 4] = *b"TSBK";
const BLOB_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = 4 + 1 + SALT_LEN + NONCE_LEN;
const TAG_LEN: usize = 16;
const MIN_BLOB_BYTES: usize = HEADER_LEN + TAG_LEN;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CloudBackupError {
    #[error("código de backup inválido")]
    InvalidCode,
    #[error("configuração grande demais ({size} bytes; máximo {max})")]
    PlaintextTooLarge { size: usize, max: usize },
    #[error("backup cifrado grande demais ({size} bytes; máximo {max})")]
    BlobTooLarge { size: usize, max: usize },
    #[error("arquivo de backup inválido ou incompleto")]
    InvalidBlob,
    #[error("código incorreto ou backup adulterado")]
    DecryptFailed,
}

#[derive(Clone)]
pub struct ParsedBackupCode {
    pub id: String,
    secret: Zeroizing<String>,
    pub formatted: String,
}

impl Drop for ParsedBackupCode {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

pub struct SealedBackup {
    pub id: String,
    pub formatted_code: String,
    pub write_token: Zeroizing<String>,
    pub blob: Vec<u8>,
}

struct DerivedKeys {
    write_token: Zeroizing<String>,
    enc_master: Zeroizing<[u8; 32]>,
}

fn checksum_char(prefix: &[u8]) -> u8 {
    let mut h = Sha256::new();
    h.update(b"tarsio/backup/chk/v1|");
    h.update(prefix);
    let digest = h.finalize();
    BACKUP_CODE_ALPHABET[(digest[0] >> 3) as usize]
}

fn format_code(raw: &[u8]) -> String {
    let mut out = String::with_capacity(BACKUP_CODE_LEN + 5);
    for (i, &b) in raw.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(b as char);
    }
    out
}

/// Gera um código de backup aleatório agrupado (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`).
pub fn generate_backup_code() -> String {
    let mut entropy = [0u8; BACKUP_ID_LEN + BACKUP_SECRET_LEN];
    rand::rng().fill_bytes(&mut entropy);
    let mut raw = [0u8; BACKUP_CODE_LEN];
    for (i, &b) in entropy.iter().enumerate() {
        raw[i] = BACKUP_CODE_ALPHABET[(b & 0x1f) as usize];
    }
    entropy.zeroize();
    raw[BACKUP_CODE_LEN - 1] = checksum_char(&raw[..BACKUP_CODE_LEN - 1]);
    let formatted = format_code(&raw);
    raw.zeroize();
    formatted
}

/// Valida e normaliza um código digitado pelo usuário (ignora espaços, hifens e caixa).
pub fn parse_backup_code(input: &str) -> Result<ParsedBackupCode, CloudBackupError> {
    let mut clean = Zeroizing::new(Vec::with_capacity(BACKUP_CODE_LEN));
    for b in input.bytes() {
        if b == b'-' || b.is_ascii_whitespace() {
            continue;
        }
        let up = b.to_ascii_uppercase();
        if !BACKUP_CODE_ALPHABET.contains(&up) || clean.len() >= BACKUP_CODE_LEN {
            return Err(CloudBackupError::InvalidCode);
        }
        clean.push(up);
    }
    if clean.len() != BACKUP_CODE_LEN {
        return Err(CloudBackupError::InvalidCode);
    }
    let expected_chk = checksum_char(&clean[..BACKUP_CODE_LEN - 1]);
    if clean[BACKUP_CODE_LEN - 1] != expected_chk {
        return Err(CloudBackupError::InvalidCode);
    }
    let id = String::from_utf8(clean[..BACKUP_ID_LEN].to_vec())
        .map_err(|_| CloudBackupError::InvalidCode)?;
    let secret = Zeroizing::new(
        String::from_utf8(clean[BACKUP_ID_LEN..BACKUP_ID_LEN + BACKUP_SECRET_LEN].to_vec())
            .map_err(|_| CloudBackupError::InvalidCode)?,
    );
    let formatted = format_code(&clean);
    Ok(ParsedBackupCode {
        id,
        secret,
        formatted,
    })
}

fn expand_label(prk: &[u8; 32], label: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(prk).expect("HMAC aceita 32 bytes");
    mac.update(label);
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

fn derive_keys(parsed: &ParsedBackupCode) -> DerivedKeys {
    // 32 bytes = 1 bloco SHA-256 no PBKDF2 (metade do custo de 64 bytes), separado depois por HMAC.
    let salt = format!("tarsio/backup/kdf/v2|{}", parsed.id);
    let mut prk = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<Sha256>(
        parsed.secret.as_bytes(),
        salt.as_bytes(),
        KDF_ITERATIONS,
        &mut *prk,
    );
    let token_raw = expand_label(&prk, b"tarsio/backup/write-token/v2");
    let write_token = Zeroizing::new(format!("tbk.{}", URL_SAFE_NO_PAD.encode(*token_raw)));
    let enc_master = expand_label(&prk, b"tarsio/backup/enc-key/v2");
    DerivedKeys {
        write_token,
        enc_master,
    }
}

fn derive_aead_key(enc_master: &[u8; 32], blob_salt: &[u8; SALT_LEN]) -> Zeroizing<[u8; 32]> {
    let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(enc_master).expect("HMAC aceita 32 bytes");
    mac.update(b"tarsio/backup/aead/v1|");
    mac.update(blob_salt);
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

fn build_aad(header: &[u8], backup_id: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(header.len() + backup_id.len());
    aad.extend_from_slice(header);
    aad.extend_from_slice(backup_id.as_bytes());
    aad
}

fn encrypt_tsbk(enc_master: &[u8; 32], aad_id: &str, payload: &[u8]) -> Result<Vec<u8>, CloudBackupError> {
    let mut blob_salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut blob_salt);
    rand::rng().fill_bytes(&mut nonce);

    let aead_key = derive_aead_key(enc_master, &blob_salt);
    let mut header = [0u8; HEADER_LEN];
    header[..4].copy_from_slice(&BLOB_MAGIC);
    header[4] = BLOB_VERSION;
    header[5..5 + SALT_LEN].copy_from_slice(&blob_salt);
    header[5 + SALT_LEN..].copy_from_slice(&nonce);

    let aad = build_aad(&header, aad_id);
    let cipher = XChaCha20Poly1305::new((&*aead_key).into());
    let ciphertext = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: payload,
                aad: &aad,
            },
        )
        .map_err(|_| CloudBackupError::InvalidBlob)?;

    let mut blob = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    blob.extend_from_slice(&header);
    blob.extend_from_slice(&ciphertext);
    if blob.len() > MAX_BACKUP_BYTES {
        return Err(CloudBackupError::BlobTooLarge {
            size: blob.len(),
            max: MAX_BACKUP_BYTES,
        });
    }
    Ok(blob)
}

fn decrypt_tsbk(enc_master: &[u8; 32], aad_id: &str, blob: &[u8]) -> Result<Vec<u8>, CloudBackupError> {
    if blob.len() > MAX_BACKUP_BYTES {
        return Err(CloudBackupError::BlobTooLarge {
            size: blob.len(),
            max: MAX_BACKUP_BYTES,
        });
    }
    if blob.len() < MIN_BLOB_BYTES || blob[..4] != BLOB_MAGIC || blob[4] != BLOB_VERSION {
        return Err(CloudBackupError::InvalidBlob);
    }
    let mut blob_salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    blob_salt.copy_from_slice(&blob[5..5 + SALT_LEN]);
    nonce.copy_from_slice(&blob[5 + SALT_LEN..HEADER_LEN]);

    let aead_key = derive_aead_key(enc_master, &blob_salt);
    let aad = build_aad(&blob[..HEADER_LEN], aad_id);
    let cipher = XChaCha20Poly1305::new((&*aead_key).into());
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &blob[HEADER_LEN..],
                aad: &aad,
            },
        )
        .map_err(|_| CloudBackupError::DecryptFailed)
}

/// Comprime (gzip) e cifra `plaintext` no formato `TSBK\x01` usando uma chave mestra de 32 bytes.
pub fn seal_with_master_key(enc_master: &[u8; 32], aad_id: &str, plaintext: &[u8]) -> Result<Vec<u8>, CloudBackupError> {
    if plaintext.len() > MAX_CONFIG_BYTES {
        return Err(CloudBackupError::PlaintextTooLarge {
            size: plaintext.len(),
            max: MAX_CONFIG_BYTES,
        });
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(plaintext)
        .map_err(|_| CloudBackupError::InvalidBlob)?;
    let compressed = gz.finish().map_err(|_| CloudBackupError::InvalidBlob)?;
    encrypt_tsbk(enc_master, aad_id, &compressed)
}

/// Decifra e descomprime um blob `TSBK\x01` usando a chave mestra de 32 bytes.
pub fn open_with_master_key(enc_master: &[u8; 32], aad_id: &str, blob: &[u8]) -> Result<Vec<u8>, CloudBackupError> {
    let compressed = decrypt_tsbk(enc_master, aad_id, blob)?;
    let mut reader = LimitReader::new(GzDecoder::new(&compressed[..]), MAX_CONFIG_BYTES as u64);
    let mut out = Vec::new();
    if let Err(err) = reader.read_to_end(&mut out) {
        if let Some(too_large) = decoded_too_large(&err) {
            return Err(CloudBackupError::PlaintextTooLarge {
                size: too_large.limit as usize + 1,
                max: MAX_CONFIG_BYTES,
            });
        }
        return Err(CloudBackupError::InvalidBlob);
    }
    Ok(out)
}

/// Embrulha uma chave de 32 bytes (DEK) no mesmo envelope autenticado `TSBK\x01` sem compressão.
pub fn wrap_key_tsbk(kek: &[u8; 32], context_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, CloudBackupError> {
    encrypt_tsbk(kek, context_id, key)
}

/// Desembrulha uma chave de 32 bytes (DEK) a partir de um envelope `TSBK\x01`.
pub fn unwrap_key_tsbk(kek: &[u8; 32], context_id: &str, blob: &[u8]) -> Result<Zeroizing<[u8; 32]>, CloudBackupError> {
    let raw = Zeroizing::new(decrypt_tsbk(kek, context_id, blob)?);
    if raw.len() != 32 {
        return Err(CloudBackupError::InvalidBlob);
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&raw);
    Ok(out)
}

/// Deriva apenas `(id, write_token, formatted_code)` para autenticar remoção sem baixar o blob.
pub fn derive_write_token(code: &str) -> Result<(String, Zeroizing<String>, String), CloudBackupError> {
    let parsed = parse_backup_code(code)?;
    let keys = derive_keys(&parsed);
    Ok((parsed.id.clone(), keys.write_token, parsed.formatted.clone()))
}

/// Valida o código e devolve JSON `{"id","code"}` (sem executar o KDF).
pub fn parse_backup_code_json(code: &str) -> Result<String, CloudBackupError> {
    let parsed = parse_backup_code(code)?;
    Ok(serde_json::json!({
        "id": parsed.id,
        "code": parsed.formatted,
    })
    .to_string())
}

/// Valida o código, deriva o token de escrita e devolve JSON `{"id","token","code"}`.
pub fn backup_token_json(code: &str) -> Result<String, CloudBackupError> {
    let (id, token, formatted) = derive_write_token(code)?;
    Ok(serde_json::json!({
        "id": id,
        "token": &*token,
        "code": formatted,
    })
    .to_string())
}

/// Comprime e cifra a configuração, devolvendo JSON `{"id","token","code","blob"}` (blob em Base64).
pub fn seal_backup_json(code: &str, plaintext: &[u8]) -> Result<String, CloudBackupError> {
    let sealed = seal_backup(code, plaintext)?;
    Ok(serde_json::json!({
        "id": sealed.id,
        "token": &*sealed.write_token,
        "code": sealed.formatted_code,
        "blob": BASE64_STD.encode(&sealed.blob),
    })
    .to_string())
}

/// Decodifica Base64, decifra e descomprime o blob de backup.
pub fn open_backup_base64(code: &str, blob_b64: &str) -> Result<Vec<u8>, CloudBackupError> {
    let clean = blob_b64.trim();
    let max_b64 = MAX_BACKUP_BYTES.div_ceil(3) * 4 + 4;
    if clean.len() > max_b64 {
        return Err(CloudBackupError::BlobTooLarge {
            size: MAX_BACKUP_BYTES + 1,
            max: MAX_BACKUP_BYTES,
        });
    }
    let blob = BASE64_STD
        .decode(clean)
        .map_err(|_| CloudBackupError::InvalidBlob)?;
    open_backup(code, &blob)
}

/// Comprime e cifra a configuração com o código informado.
pub fn seal_backup(code: &str, plaintext: &[u8]) -> Result<SealedBackup, CloudBackupError> {
    let parsed = parse_backup_code(code)?;
    let keys = derive_keys(&parsed);
    let blob = seal_with_master_key(&keys.enc_master, &parsed.id, plaintext)?;
    Ok(SealedBackup {
        id: parsed.id.clone(),
        formatted_code: parsed.formatted.clone(),
        write_token: keys.write_token,
        blob,
    })
}

/// Decifra e descomprime o blob com o código informado (protegido contra bomba de descompressão).
pub fn open_backup(code: &str, blob: &[u8]) -> Result<Vec<u8>, CloudBackupError> {
    let parsed = parse_backup_code(code)?;
    let keys = derive_keys(&parsed);
    open_with_master_key(&keys.enc_master, &parsed.id, blob)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_export::{export_json, import_json, ConfigExport, Preferences};
    use crate::model::{Source, SourceKind};

    #[test]
    fn codigo_gerado_tem_formato_sem_ambiguidade_e_valida() {
        let code = generate_backup_code();
        assert_eq!(code.len(), 29);
        assert_eq!(code.split('-').count(), 6);
        for c in code.bytes().filter(|&b| b != b'-') {
            assert!(BACKUP_CODE_ALPHABET.contains(&c));
            assert!(!b"01IO".contains(&c));
        }
        let p1 = parse_backup_code(&code).unwrap();
        let p2 = parse_backup_code(&code.to_lowercase().replace('-', "  ")).unwrap();
        assert_eq!(p1.id.len(), 10);
        assert_eq!(p1.secret.len(), 13);
        assert_eq!(p1.id, p2.id);
        assert_eq!(p1.formatted, code);
        assert_eq!(*p1.secret, *p2.secret);
    }

    #[test]
    fn digito_trocado_ou_caractere_ambiguo_falha() {
        // Código fixo: o dígito de conferência tem 5 bits, então 1 em 32 trocas coincide por acaso.
        let mut raw = b"ABCDEFGHJKLMNPQRSTUVWXY2".to_vec();
        raw[BACKUP_CODE_LEN - 1] = checksum_char(&raw[..BACKUP_CODE_LEN - 1]);
        let code = format_code(&raw);
        assert!(parse_backup_code(&code).is_ok());
        let accepted = BACKUP_CODE_ALPHABET[1..]
            .iter()
            .filter(|&&c| c != raw[0])
            .filter(|&&c| {
                let mut other = code.as_bytes().to_vec();
                other[0] = c;
                parse_backup_code(std::str::from_utf8(&other).unwrap()).is_ok()
            })
            .count();
        assert!(accepted <= 4, "{accepted} trocas aceitas de 30");
        let mut bad = code.as_bytes().to_vec();
        bad[0] = b'2';
        assert_eq!(
            parse_backup_code(std::str::from_utf8(&bad).unwrap()).err(),
            Some(CloudBackupError::InvalidCode)
        );
        let mut ambig = code.as_bytes().to_vec();
        ambig[0] = b'0';
        assert_eq!(
            parse_backup_code(std::str::from_utf8(&ambig).unwrap()).err(),
            Some(CloudBackupError::InvalidCode)
        );
        assert_eq!(
            parse_backup_code("CURTO").err(),
            Some(CloudBackupError::InvalidCode)
        );
    }

    #[test]
    fn ida_e_volta_preserva_credenciais_e_comprime() {
        let sources = vec![
            Source {
                id: "s1".into(),
                name: "Minha Lista".into(),
                kind: SourceKind::M3uUrl,
                url: "https://provedor.invalid/lista.m3u?password=segredo123".into(),
                username: None,
                secret_ref: None,
                user_agent: None,
                refresh_hours: Some(1),
            },
            Source {
                id: "s2".into(),
                name: "Painel".into(),
                kind: SourceKind::Xtream,
                url: "http://painel.invalid:8080".into(),
                username: Some("joao".into()),
                secret_ref: Some("src:s2".into()),
                user_agent: None,
                refresh_hours: Some(24),
            },
        ];
        let big_prefs = Preferences {
            allowed_cleartext_hosts: Some((0..120).map(|i| format!("host-{i}.invalid")).collect()),
            ..Default::default()
        };
        let doc = ConfigExport::new_with_secrets(&sources, big_prefs, |s| {
            (s.id == "s2").then(|| "senha-secreta-xtream".to_string())
        });
        let json = export_json(&doc);
        assert!(json.contains("segredo123"));
        assert!(json.contains("senha-secreta-xtream"));

        let code = generate_backup_code();
        let sealed = seal_backup(&code, json.as_bytes()).unwrap();
        assert!(sealed.blob.len() < json.len(), "compressão deve reduzir JSON repetitivo");
        assert!(sealed.write_token.starts_with("tbk."));
        assert_eq!(sealed.write_token.len(), 4 + 43);

        // Não vaza texto legível no blob cifrado
        let blob_lossy = String::from_utf8_lossy(&sealed.blob);
        assert!(!blob_lossy.contains("segredo123"));
        assert!(!blob_lossy.contains("senha-secreta-xtream"));
        assert!(!blob_lossy.contains("Minha Lista"));

        let opened = open_backup(&code, &sealed.blob).unwrap();
        assert_eq!(opened, json.as_bytes());
        let restored = import_json(std::str::from_utf8(&opened).unwrap()).unwrap();
        assert_eq!(restored.sources[0].url, sources[0].url);
        assert_eq!(restored.sources[1].secret.as_deref(), Some("senha-secreta-xtream"));
    }

    #[test]
    fn codigo_errado_e_blob_adulterado_falham() {
        let code1 = generate_backup_code();
        let mut code2 = generate_backup_code();
        while code2 == code1 {
            code2 = generate_backup_code();
        }
        let sealed = seal_backup(&code1, br#"{"version":1,"sources":[],"preferences":{}}"#).unwrap();

        assert_eq!(
            open_backup(&code2, &sealed.blob),
            Err(CloudBackupError::DecryptFailed)
        );

        // Adultera payload cifrado
        let mut tampered_body = sealed.blob.clone();
        let last = tampered_body.len() - 1;
        tampered_body[last] ^= 0xff;
        assert_eq!(
            open_backup(&code1, &tampered_body),
            Err(CloudBackupError::DecryptFailed)
        );

        // Adultera sal/cabeçalho (AAD)
        let mut tampered_header = sealed.blob.clone();
        tampered_header[10] ^= 0x01;
        assert_eq!(
            open_backup(&code1, &tampered_header),
            Err(CloudBackupError::DecryptFailed)
        );

        // Blob truncado ou cabeçalho errado
        assert_eq!(open_backup(&code1, &sealed.blob[..20]), Err(CloudBackupError::InvalidBlob));
        let mut bad_magic = sealed.blob.clone();
        bad_magic[0] = b'X';
        assert_eq!(open_backup(&code1, &bad_magic), Err(CloudBackupError::InvalidBlob));
    }

    #[test]
    fn limites_de_tamanho_e_bomba_de_descompressao() {
        let code = generate_backup_code();
        let too_big_plain = vec![b'a'; MAX_CONFIG_BYTES + 1];
        assert_eq!(
            seal_backup(&code, &too_big_plain).err(),
            Some(CloudBackupError::PlaintextTooLarge {
                size: MAX_CONFIG_BYTES + 1,
                max: MAX_CONFIG_BYTES,
            })
        );

        let too_big_blob = vec![0u8; MAX_BACKUP_BYTES + 1];
        assert_eq!(
            open_backup(&code, &too_big_blob).err(),
            Some(CloudBackupError::BlobTooLarge {
                size: MAX_BACKUP_BYTES + 1,
                max: MAX_BACKUP_BYTES,
            })
        );

        // Bomba de descompressão: gzip válido com saída acima de MAX_CONFIG_BYTES cifrado com a chave válida
        let parsed = parse_backup_code(&code).unwrap();
        let keys = derive_keys(&parsed);
        let mut gz = GzEncoder::new(Vec::new(), Compression::best());
        gz.write_all(&vec![0u8; MAX_CONFIG_BYTES + 64]).unwrap();
        let compressed = gz.finish().unwrap();
        let blob_salt = [1u8; SALT_LEN];
        let nonce = [2u8; NONCE_LEN];
        let aead_key = derive_aead_key(&keys.enc_master, &blob_salt);
        let mut header = [0u8; HEADER_LEN];
        header[..4].copy_from_slice(&BLOB_MAGIC);
        header[4] = BLOB_VERSION;
        header[5..5 + SALT_LEN].copy_from_slice(&blob_salt);
        header[5 + SALT_LEN..].copy_from_slice(&nonce);
        let aad = build_aad(&header, &parsed.id);
        let ct = XChaCha20Poly1305::new((&*aead_key).into())
            .encrypt((&nonce).into(), Payload { msg: &compressed, aad: &aad })
            .unwrap();
        let mut bomb = Vec::with_capacity(HEADER_LEN + ct.len());
        bomb.extend_from_slice(&header);
        bomb.extend_from_slice(&ct);

        assert_eq!(
            open_backup(&code, &bomb).err(),
            Some(CloudBackupError::PlaintextTooLarge {
                size: MAX_CONFIG_BYTES + 1,
                max: MAX_CONFIG_BYTES,
            })
        );
    }

    #[test]
    fn regravacao_gera_sal_e_nonce_distintos_mas_mesmo_id_e_token() {
        let code = generate_backup_code();
        let a = seal_backup(&code, b"{\"version\":1}").unwrap();
        let b = seal_backup(&code, b"{\"version\":1}").unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.write_token, b.write_token);
        assert_ne!(a.blob, b.blob);
        let (id, tok, fmt) = derive_write_token(&code).unwrap();
        assert_eq!(id, a.id);
        assert_eq!(tok, a.write_token);
        assert_eq!(fmt, code);
    }

    #[test]
    fn mede_tempo_kdf_e_cifra() {
        let code = generate_backup_code();
        let payload = br#"{"version":1,"sources":[],"preferences":{}}"#;
        let t0 = std::time::Instant::now();
        let sealed = seal_backup(&code, payload).unwrap();
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let _ = open_backup(&code, &sealed.blob).unwrap();
        let open_ms = t1.elapsed().as_secs_f64() * 1000.0;
        eprintln!("[cloud_backup bench] seal={seal_ms:.2} ms open={open_ms:.2} ms (iter={KDF_ITERATIONS})");
    }
}
