// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Conta conhecimento-zero (Argon2id + HKDF + XChaCha20Poly1305) e sincronização entre várias TVs.
//!
//! Reaproveita o formato `TSBK\x01` e a cifra `XChaCha20Poly1305` de [`crate::cloud_backup`]:
//! - O usuário normalizado e a senha alimentam `Argon2id` no aparelho para derivar um segredo mestre de 32 bytes.
//! - Desse segredo saem, via `HKDF-SHA256` com rótulos distintos:
//!   1. `account_id` (32 caracteres no alfabeto de backup, 160 bits): depende do usuário **e** da senha;
//!   2. `kek`: chave de embrulho da DEK;
//!   3. `write_token` (`tbk.<base64url>`): token de autorização do servidor (que guarda apenas o hash SHA-256).
//! - Os dados da conta (índice de aparelhos e gaveta cifrada de cada TV) são cifrados com uma DEK aleatória de
//!   32 bytes, embrulhada duas vezes (`wrapped_pw` pela KEK da senha e `wrapped_rec` pela KEK do código de
//!   recuperação de 128 bits). Troca de senha e recuperação reembrulham apenas a DEK; os blobs de dados
//!   não são cifrados de novo.

use std::collections::{HashMap, HashSet};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::{STANDARD as BASE64_STD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use hkdf::Hkdf;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

use crate::audio::AudioPrefs;
use crate::avatar::Avatar;
use crate::cloud_backup::{
    open_with_master_key, seal_with_master_key, unwrap_key_tsbk, wrap_key_tsbk, CloudBackupError,
    BACKUP_CODE_ALPHABET, MAX_BACKUP_BYTES,
};
use crate::config_export::{export_json, import_json, ConfigExport, ExportedSource};

/// Parâmetros do Argon2id calibrados para TV ARM de 1 GB (~1 s, 32 MiB de RAM, single-thread para wasm/TV).
/// Justificativa: 32 MiB (32768 KiB) cabem na memória linear WebAssembly de 32 bits em TVs Tizen 5.5 de 1 GB
/// sem estourar o orçamento junto ao catálogo; 3 passadas e 1 lane mantêm ~85–180 ms no PC x86_64 e ~0,7–1,3 s
/// estimados em ARM Cortex-A53 / wasm.
pub const ARGON2_M_COST_KIB: u32 = 32 * 1024;
pub const ARGON2_T_COST: u32 = 3;
pub const ARGON2_P_COST: u32 = 1;

pub const ACCOUNT_ID_LEN: usize = 32;
pub const DRAWER_ID_LEN: usize = 16;
pub const RECOVERY_ENTROPY_BYTES: usize = 16; // 128 bits exatos
pub const RECOVERY_DATA_CHARS: usize = 26; // 26 * 5 = 130 bits (2 bits finais = 0)
pub const RECOVERY_CHK_CHARS: usize = 2; // 10 bits SHA-256
pub const RECOVERY_CODE_LEN: usize = RECOVERY_DATA_CHARS + RECOVERY_CHK_CHARS; // 28 chars (7x4)
pub const MIN_PASSWORD_CHARS: usize = 12;
pub const MIN_PASSPHRASE_WORDS: usize = 4;

const MAX_USERNAME_LEN: usize = 64;
const MIN_USERNAME_LEN: usize = 2;

/// Lista embutida de senhas comuns e bases previsíveis (pt/en/es + clubes + teclado), em minúsculas.
const COMMON_PASSWORDS: &[&str] = &[
    "123456",
    "12345678",
    "123456789",
    "1234567890",
    "123456789012",
    "1234567890123",
    "012345678901",
    "000000000000",
    "111111111111",
    "222222222222",
    "999999999999",
    "123123123123",
    "123412341234",
    "123456123456",
    "password",
    "password123",
    "password1234",
    "password12345",
    "password2024",
    "password2025",
    "password2026",
    "passw0rd1234",
    "p@ssword1234",
    "qwerty",
    "qwerty123",
    "qwerty123456",
    "qwertyuiop",
    "qwertyuiop12",
    "qwertyuiopas",
    "qwertyuiopasdf",
    "asdfghjkl123",
    "asdfghjklasd",
    "zxcvbnm12345",
    "zxcvbnmasdfg",
    "abc123456789",
    "abcdefghijkl",
    "abcdefgh1234",
    "admin1234567",
    "administrator",
    "letmein12345",
    "welcome12345",
    "iloveyou1234",
    "sunshine1234",
    "princess1234",
    "football1234",
    "baseball1234",
    "monkey123456",
    "dragon123456",
    "trustno11234",
    "master123456",
    "superman1234",
    "batman123456",
    "spiderman123",
    "liverpool123",
    "barcelona123",
    "realmadrid12",
    "senhaforte12",
    "senhasegura1",
    "minhasenha12",
    "minhasenhapt",
    "senha1234567",
    "senha12345678",
    "mudar1234567",
    "trocarsenha1",
    "brasil123456",
    "brasil202425",
    "flamengo1234",
    "flamengo2024",
    "flamengo2025",
    "flamengo2026",
    "corinthians1",
    "palmeiras123",
    "saopaulo1234",
    "vascodagama1",
    "cruzeiro1234",
    "atletico1234",
    "botafogo1234",
    "fluminense12",
    "contrasena12",
    "contraseña12",
    "micontrasena",
    "micontraseña",
    "clave1234567",
    "seguridad123",
    "bienvenido12",
    "teamo1234567",
    "tarsio123456",
    "tarsioiptv12",
    "iptv12345678",
    "iptvpassword",
    "smarttv12345",
    "samsungtv123",
    "androidtv123",
    "correcthorsebatterystaple",
    "correct horse battery staple",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AccountError {
    #[error("nome de usuário inválido")]
    InvalidUsername,
    #[error("senha muito fraca")]
    WeakPassword,
    #[error("código de recuperação inválido")]
    InvalidRecoveryCode,
    #[error("erro na derivação da chave")]
    KdfFailed,
    #[error("envelope ou gaveta inválidos")]
    InvalidFormat,
    #[error("falha ao decifrar com as credenciais ou código informados")]
    DecryptFailed,
    #[error("dados excedem o limite permitido")]
    TooLarge,
}

impl From<CloudBackupError> for AccountError {
    fn from(value: CloudBackupError) -> Self {
        match value {
            CloudBackupError::InvalidCode => AccountError::InvalidRecoveryCode,
            CloudBackupError::PlaintextTooLarge { .. } | CloudBackupError::BlobTooLarge { .. } => {
                AccountError::TooLarge
            }
            CloudBackupError::InvalidBlob => AccountError::InvalidFormat,
            CloudBackupError::DecryptFailed => AccountError::DecryptFailed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordStrength {
    pub accepted: bool,
    pub score: u8,
    pub max_score: u8,
    pub level: String,
    pub reasons: Vec<String>,
    pub char_count: usize,
    pub word_count: usize,
}

/// Normaliza o nome de usuário (trim + NFKC + minúsculas).
pub fn normalize_username(raw: &str) -> Result<String, AccountError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AccountError::InvalidUsername);
    }
    let norm: String = trimmed.nfkc().collect::<String>().to_lowercase();
    let char_len = norm.chars().count();
    if !(MIN_USERNAME_LEN..=MAX_USERNAME_LEN).contains(&char_len) {
        return Err(AccountError::InvalidUsername);
    }
    Ok(norm)
}

fn is_repeated_or_sequential(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return true;
    }
    if chars.iter().all(|&c| c == chars[0]) {
        return true;
    }
    let unique: HashSet<char> = chars.iter().copied().collect();
    if unique.len() <= 2 && chars.len() >= 8 {
        return true;
    }
    let lower: Vec<char> = s.chars().flat_map(|c| c.to_lowercase()).collect();
    // Padrão cíclico/repetido: ex. "abcabcabcabc", "ab12ab12ab12", "aaaa..."
    for p in 1..=(lower.len() / 2).min(6) {
        if lower.len() >= p * 2 && lower.iter().enumerate().all(|(i, c)| *c == lower[i % p]) {
            return true;
        }
    }
    // Verifica sequência monotônica de código ASCII (+1 ou -1) ou faixa longa >= 6 seguidos (ex: qwertyuiop)
    if chars.len() >= 8 && chars.iter().all(|c| c.is_ascii_alphanumeric()) {
        let mut asc = true;
        let mut desc = true;
        for w in chars.windows(2) {
            let a = w[0].to_ascii_lowercase() as i32;
            let b = w[1].to_ascii_lowercase() as i32;
            if b - a != 1 {
                asc = false;
            }
            if a - b != 1 {
                desc = false;
            }
        }
        if asc || desc {
            return true;
        }
    }
    // Caminhos contínuos de teclado comuns (prefixos/fatias com >= 6 chars)
    const KEYBOARD_ROWS: &[&str] = &["qwertyuiop", "asdfghjkl", "zxcvbnm", "1234567890"];
    let folded_ascii: String = lower.iter().collect();
    for row in KEYBOARD_ROWS {
        for win in row.as_bytes().windows(6) {
            if let Ok(pat) = std::str::from_utf8(win) {
                if folded_ascii.contains(pat) {
                    return true;
                }
            }
        }
    }
    // Padrão previsível de palavra única + ano/dígitos no final (ex.: Flamengo2024, Senha2025!)
    let trimmed_sym = lower
        .iter()
        .copied()
        .collect::<String>();
    let without_trailing_sym = trimmed_sym.trim_end_matches(|c: char| !c.is_alphanumeric());
    if !without_trailing_sym.is_empty() && !without_trailing_sym.contains(' ') {
        let letters_prefix: usize = without_trailing_sym
            .chars()
            .take_while(|c| c.is_alphabetic())
            .count();
        let tail: String = without_trailing_sym.chars().skip(letters_prefix).collect();
        if letters_prefix >= 3 && !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) && chars.len() < 16 {
            return true;
        }
    }
    false
}

fn is_common_password(password: &str) -> bool {
    let nfkc: String = password.trim().nfkc().collect::<String>().to_lowercase();
    if COMMON_PASSWORDS.contains(&nfkc.as_str()) {
        return true;
    }
    let compact: String = nfkc.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '_').collect();
    COMMON_PASSWORDS.contains(&compact.as_str())
}

/// Avalia força da senha no núcleo (obrigatória: >= 12 caracteres ou >= 4 palavras, sem senhas comuns).
pub fn evaluate_password(password: &str, username: Option<&str>) -> PasswordStrength {
    let pw_nfc: Zeroizing<String> = Zeroizing::new(password.nfc().collect());
    let pw = pw_nfc.as_str();
    let char_count = pw.chars().count();
    let words: Vec<&str> = pw.split_whitespace().filter(|w| !w.is_empty()).collect();
    let word_count = words.len();
    let non_ws_chars: usize = words.iter().map(|w| w.chars().count()).sum();
    let unique_words: HashSet<String> = words.iter().map(|w| w.to_lowercase()).collect();

    let meets_chars = char_count >= MIN_PASSWORD_CHARS;
    let meets_passphrase = word_count >= MIN_PASSPHRASE_WORDS
        && non_ws_chars >= 10
        && unique_words.len() >= 3
        && words.iter().filter(|w| w.chars().count() >= 2).count() >= 3;
    let meets_length = meets_chars || meets_passphrase;

    let mut reasons = Vec::new();
    if !meets_length {
        reasons.push("too_short".to_string());
    }
    let common = is_common_password(pw);
    if common {
        reasons.push("common".to_string());
    }
    let simple_pattern = is_repeated_or_sequential(pw.trim());
    if simple_pattern && !common {
        reasons.push("pattern".to_string());
    }
    let norm_user = username.and_then(|u| normalize_username(u).ok());
    let matches_user = norm_user.as_ref().is_some_and(|u| {
        let lp: String = pw.nfkc().collect::<String>().to_lowercase();
        lp == *u || (u.chars().count() >= 4 && lp.contains(u.as_str()) && lp.chars().count() <= u.chars().count() + 4)
    });
    if matches_user {
        reasons.push("contains_username".to_string());
    }

    let mut classes = 0u8;
    if pw.chars().any(|c| c.is_lowercase()) {
        classes += 1;
    }
    if pw.chars().any(|c| c.is_uppercase()) {
        classes += 1;
    }
    if pw.chars().any(|c| c.is_ascii_digit()) {
        classes += 1;
    }
    if pw.chars().any(|c| !c.is_alphanumeric() && !c.is_whitespace()) {
        classes += 1;
    }

    let mut score: u8 = if !meets_length || common || simple_pattern || matches_user {
        u8::from(non_ws_chars >= 8 && !common && !simple_pattern)
    } else {
        let mut s = 2u8;
        if char_count >= 16 || (word_count >= 5 && unique_words.len() >= 5) {
            s += 1;
        }
        if classes >= 3 || (word_count >= 4 && non_ws_chars >= 18) || char_count >= 20 {
            s += 1;
        }
        s.min(4)
    };
    if common || simple_pattern || matches_user {
        score = score.min(1);
    }

    let accepted = meets_length && !common && !simple_pattern && !matches_user && score >= 2;
    let level = match score {
        0 | 1 => "weak",
        2 => "fair",
        3 => "good",
        _ => "strong",
    }
    .to_string();

    PasswordStrength {
        accepted,
        score,
        max_score: 4,
        level,
        reasons,
        char_count,
        word_count,
    }
}

pub fn require_strong_password(password: &str, username: Option<&str>) -> Result<(), AccountError> {
    if evaluate_password(password, username).accepted {
        Ok(())
    } else {
        Err(AccountError::WeakPassword)
    }
}

fn encode_alphabet_5bit(bytes: &[u8], out_chars: usize) -> String {
    let mut out = String::with_capacity(out_chars);
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 && out.len() < out_chars {
            bits -= 5;
            let idx = ((acc >> bits) & 0x1f) as usize;
            out.push(BACKUP_CODE_ALPHABET[idx] as char);
        }
    }
    if bits > 0 && out.len() < out_chars {
        let idx = ((acc << (5 - bits)) & 0x1f) as usize;
        out.push(BACKUP_CODE_ALPHABET[idx] as char);
    }
    out
}

fn decode_alphabet_5bit(chars: &[u8], out_bytes: usize) -> Result<Zeroizing<Vec<u8>>, AccountError> {
    let mut out = Zeroizing::new(Vec::with_capacity(out_bytes));
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for &ch in chars {
        let Some(pos) = BACKUP_CODE_ALPHABET.iter().position(|&c| c == ch) else {
            return Err(AccountError::InvalidRecoveryCode);
        };
        acc = (acc << 5) | (pos as u32);
        bits += 5;
        if bits >= 8 && out.len() < out_bytes {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    if out.len() != out_bytes {
        return Err(AccountError::InvalidRecoveryCode);
    }
    // Os 2 bits de preenchimento do último caractere precisam ser zero para evitar maleabilidade textual
    if bits > 0 && (acc & ((1 << bits) - 1)) != 0 {
        return Err(AccountError::InvalidRecoveryCode);
    }
    Ok(out)
}

fn format_groups_of_4(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len() + raw.len() / 4);
    for (i, &b) in raw.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(b as char);
    }
    out
}

fn recovery_checksum(prefix: &[u8]) -> [u8; RECOVERY_CHK_CHARS] {
    let mut h = Sha256::new();
    h.update(b"tarsio/recovery/chk/v1|");
    h.update(prefix);
    let d = h.finalize();
    [
        BACKUP_CODE_ALPHABET[(d[0] >> 3) as usize],
        BACKUP_CODE_ALPHABET[(d[1] >> 3) as usize],
    ]
}

/// Gera código de recuperação aleatório de 128 bits (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`).
pub fn generate_recovery_code() -> String {
    let mut entropy = Zeroizing::new([0u8; RECOVERY_ENTROPY_BYTES]);
    rand::rng().fill_bytes(&mut *entropy);
    let body = encode_alphabet_5bit(&*entropy, RECOVERY_DATA_CHARS);
    let mut raw = Zeroizing::new(Vec::with_capacity(RECOVERY_CODE_LEN));
    raw.extend_from_slice(body.as_bytes());
    raw.extend_from_slice(&recovery_checksum(body.as_bytes()));
    format_groups_of_4(&raw)
}

pub struct DerivedAuthKeys {
    pub account_id: String,
    pub kek: Zeroizing<[u8; 32]>,
    pub write_token: Zeroizing<String>,
}

pub struct DerivedRecoveryKeys {
    pub formatted_code: String,
    pub recovery_id: String,
    pub kek: Zeroizing<[u8; 32]>,
    pub write_token: Zeroizing<String>,
}

fn hkdf_expand_32(hk: &Hkdf<sha2_010::Sha256>, label: &[u8]) -> Result<Zeroizing<[u8; 32]>, AccountError> {
    let mut out = Zeroizing::new([0u8; 32]);
    hk.expand(label, &mut *out)
        .map_err(|_| AccountError::KdfFailed)?;
    Ok(out)
}

/// Deriva `(account_id, kek, write_token)` a partir do usuário (normalizado) e da senha (em NFC) via Argon2id + HKDF.
pub fn derive_account_keys(username: &str, password: &str) -> Result<DerivedAuthKeys, AccountError> {
    let norm = normalize_username(username)?;
    let pw_nfc: Zeroizing<String> = Zeroizing::new(password.nfc().collect());
    if pw_nfc.is_empty() {
        return Err(AccountError::WeakPassword);
    }
    let mut salt_hasher = Sha256::new();
    salt_hasher.update(b"tarsio/account/argon2-salt/v1|");
    salt_hasher.update(norm.as_bytes());
    let salt_full = salt_hasher.finalize();

    let params = Params::new(ARGON2_M_COST_KIB, ARGON2_T_COST, ARGON2_P_COST, Some(32))
        .map_err(|_| AccountError::KdfFailed)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut master = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(pw_nfc.as_bytes(), &salt_full[..16], &mut *master)
        .map_err(|_| AccountError::KdfFailed)?;

    let hk = Hkdf::<sha2_010::Sha256>::new(Some(b"tarsio/account/hkdf/v1"), &*master);
    let addr_raw = hkdf_expand_32(&hk, b"tarsio/account/address/v1")?;
    let kek = hkdf_expand_32(&hk, b"tarsio/account/kek/v1")?;
    let tok_raw = hkdf_expand_32(&hk, b"tarsio/account/write-token/v1")?;

    let account_id = encode_alphabet_5bit(&addr_raw[..20], ACCOUNT_ID_LEN);
    let write_token = Zeroizing::new(format!("tbk.{}", URL_SAFE_NO_PAD.encode(*tok_raw)));
    Ok(DerivedAuthKeys {
        account_id,
        kek,
        write_token,
    })
}

/// Valida e deriva `(recovery_id, kek, write_token)` a partir do código de recuperação de 128 bits.
pub fn derive_recovery_keys(code: &str) -> Result<DerivedRecoveryKeys, AccountError> {
    let mut clean = Zeroizing::new(Vec::with_capacity(RECOVERY_CODE_LEN));
    for b in code.bytes() {
        if b == b'-' || b.is_ascii_whitespace() {
            continue;
        }
        let up = b.to_ascii_uppercase();
        if !BACKUP_CODE_ALPHABET.contains(&up) || clean.len() >= RECOVERY_CODE_LEN {
            return Err(AccountError::InvalidRecoveryCode);
        }
        clean.push(up);
    }
    if clean.len() != RECOVERY_CODE_LEN {
        return Err(AccountError::InvalidRecoveryCode);
    }
    let data_part = &clean[..RECOVERY_DATA_CHARS];
    let chk = recovery_checksum(data_part);
    if clean[RECOVERY_DATA_CHARS..] != chk {
        return Err(AccountError::InvalidRecoveryCode);
    }
    let recovery_bytes = decode_alphabet_5bit(data_part, RECOVERY_ENTROPY_BYTES)?;
    let hk = Hkdf::<sha2_010::Sha256>::new(Some(b"tarsio/recovery/hkdf/v1"), &recovery_bytes);
    let addr_raw = hkdf_expand_32(&hk, b"tarsio/recovery/address/v1")?;
    let kek = hkdf_expand_32(&hk, b"tarsio/recovery/kek/v1")?;
    let tok_raw = hkdf_expand_32(&hk, b"tarsio/recovery/write-token/v1")?;

    Ok(DerivedRecoveryKeys {
        formatted_code: format_groups_of_4(&clean),
        recovery_id: encode_alphabet_5bit(&addr_raw[..20], ACCOUNT_ID_LEN),
        kek,
        write_token: Zeroizing::new(format!("tbk.{}", URL_SAFE_NO_PAD.encode(*tok_raw))),
    })
}

pub fn generate_drawer_id() -> String {
    let mut entropy = [0u8; 10];
    rand::rng().fill_bytes(&mut entropy);
    encode_alphabet_5bit(&entropy, DRAWER_ID_LEN)
}

pub fn generate_dek() -> Zeroizing<[u8; 32]> {
    let mut dek = Zeroizing::new([0u8; 32]);
    rand::rng().fill_bytes(&mut *dek);
    dek
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountDevice {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_sync_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountIndex {
    pub v: u32,
    pub devices: Vec<AccountDevice>,
}

impl Default for AccountIndex {
    fn default() -> Self {
        Self {
            v: 1,
            devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountEnvelope {
    pub v: u32,
    pub wrapped_pw: String,
    pub wrapped_rec: String,
    pub index: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerProfileFavorite {
    pub source_id: String,
    pub kind: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerProfile {
    pub id: String,
    /// Identidade estável do perfil em qualquer aparelho, gerada uma vez.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    pub name: String,
    #[serde(default)]
    pub child: bool,
    #[serde(default)]
    pub ask_pin_on_open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Avatar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioPrefs>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<DrawerProfileFavorite>,
    /// Lista vazia de propósito (os favoritos foram tirados). Sem a marca, `favorites` vazio é "sem informação",
    /// como nas gavetas já gravadas e nos perfis só preparados, e a TV mantém os seus.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub favorites_cleared: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawerPayload {
    pub v: u32,
    pub device_id: String,
    pub device_name: String,
    pub logical_clock: u64,
    pub updated_at: i64,
    pub config: ConfigExport,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<DrawerProfile>,
    /// Exclusões de listas e perfis deste aparelho. Versões anteriores do app ignoram o campo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deletions: Vec<DrawerDeletion>,
}

/// Uma marca de exclusão vale por 90 dias.
pub const DELETION_TTL_SECS: i64 = 90 * 24 * 60 * 60;
/// Teto de marcas guardadas; as mais antigas saem primeiro.
pub const MAX_DELETIONS: usize = 50;
/// Quanto as cópias para "Desfazer" podem ocupar na gaveta; passando disso saem as mais antigas.
pub const MAX_UNDO_BYTES: usize = 128 * 1024;
/// Folga tolerada para uma marca "do futuro" (relógio do aparelho que a escreveu).
const CLOCK_SLACK_SECS: i64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeletionKind {
    Source,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerDeletion {
    pub kind: DeletionKind,
    pub id: String,
    /// Identidade do perfil que vale em qualquer aparelho (ids como "2" se repetem entre TVs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    #[serde(default)]
    pub name: String,
    pub at: i64,
    /// Pedida pelo painel e ainda sem resposta da TV.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    /// Cópia do item tirado pelo painel, para desfazer enquanto a TV não confirma. A TV não usa.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<serde_json::Value>,
}

/// Nome que o app dá ao perfil principal em cada idioma.
pub const DEFAULT_PROFILE_NAMES: [&str; 3] = ["Padrão", "Default", "Predeterminado"];

fn is_default_name(name: &str) -> bool {
    DEFAULT_PROFILE_NAMES.iter().any(|d| same_name(d, name))
}

/// O principal desta TV (ainda com um nome padrão) é o principal que veio, em outro idioma? Um principal tem id
/// "default" no núcleo wasm e "1" no nativo. Fora disso o id nunca decide: com nome diferente entra um perfil a
/// mais, e nada é trocado.
pub fn same_untouched_main(incoming: &DrawerProfile, local_name: &str) -> bool {
    matches!(incoming.id.trim(), "default" | "1") && is_default_name(&incoming.name) && is_default_name(local_name)
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Mesmo perfil? Com identidade global dos dois lados, só ela vale; sem ela (gaveta antiga), id e nome juntos.
/// Na dúvida não é o mesmo.
pub fn same_profile(a: (&str, Option<&str>, &str), b: (&str, Option<&str>, &str)) -> bool {
    match (a.1, b.1) {
        (Some(x), Some(y)) => x == y,
        _ => a.0 == b.0 && same_name(a.2, b.2),
    }
}

impl DrawerDeletion {
    fn key(&self) -> &str {
        self.gid.as_deref().unwrap_or(&self.id)
    }

    /// A marca é deste perfil da gaveta?
    pub fn matches_profile(&self, p: &DrawerProfile) -> bool {
        self.kind == DeletionKind::Profile
            && same_profile((&self.id, self.gid.as_deref(), &self.name), (&p.id, p.gid.as_deref(), &p.name))
    }

    pub fn matches_source(&self, id: &str) -> bool {
        self.kind == DeletionKind::Source && self.id == id
    }

    fn expired(&self, reference_secs: i64) -> bool {
        // uma data muito à frente da referência é relógio errado: vale como agora
        let at = if self.at > reference_secs.saturating_add(CLOCK_SLACK_SECS) { reference_secs } else { self.at };
        reference_secs.saturating_sub(at) >= DELETION_TTL_SECS
    }
}

/// Tira marcas vencidas e repetidas (vale a mais nova) e aplica o teto. A referência é a data de quem gravou
/// a gaveta, nunca o relógio de quem a lê.
pub fn prune_deletions(marks: &mut Vec<DrawerDeletion>, reference_secs: i64) {
    marks.retain(|m| !m.id.is_empty() && !m.expired(reference_secs));
    marks.sort_by_key(|m| std::cmp::Reverse(m.at));
    let mut seen = HashSet::new();
    marks.retain(|m| seen.insert((m.kind == DeletionKind::Profile, m.key().to_string())));
    marks.truncate(MAX_DELETIONS);
}

/// Guarda cópias para desfazer só até `budget` bytes, das marcas mais novas para as mais antigas.
fn limit_undo_copies(marks: &mut [DrawerDeletion], budget: usize) {
    let mut order: Vec<usize> = (0..marks.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(marks[i].at));
    let mut used = 0usize;
    for i in order {
        let Some(item) = &marks[i].item else { continue };
        used = used.saturating_add(item.to_string().len());
        if used > budget {
            marks[i].item = None;
        }
    }
}

fn alias_in<'a>(aliases: &'a [(String, String)], key: &str) -> Option<&'a String> {
    aliases.iter().find(|(other, _)| other == key).map(|(_, local)| local)
}

/// O que a TV guarda sobre uma exclusão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub kind: DeletionKind,
    /// Id do item neste aparelho.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    #[serde(default)]
    pub name: String,
    pub at: i64,
    /// Pedida pela conta e ainda não aplicada (o item continua no aparelho).
    #[serde(default)]
    pub pending: bool,
    /// A conta já recebeu a marca.
    #[serde(default)]
    pub published: bool,
}

impl LedgerEntry {
    fn key(&self) -> &str {
        self.gid.as_deref().unwrap_or(&self.id)
    }
}

/// Registro local de exclusões de uma TV. Vale só para o aparelho da conta em que foi feito (`owner`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeletionLedger {
    /// Id do aparelho na conta; vazio sem conta conectada (nada é registrado).
    pub owner: String,
    pub entries: Vec<LedgerEntry>,
    /// Outro nome que um perfil tem na conta (id de gaveta antiga ou identidade que não ficou) -> id dado por este
    /// aparelho. Em ordem de chegada, para o teto descartar o mais antigo.
    pub aliases: Vec<(String, String)>,
    /// Marcas já respondidas aqui (tipo, identidade, data): não são perguntadas nem aplicadas de novo.
    pub resolved: Vec<(DeletionKind, String, i64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalProfileView {
    pub id: String,
    pub gid: String,
    pub name: String,
    pub child: bool,
    pub has_pin: bool,
    pub has_recordings: bool,
}

pub const BLOCKED_ACTIVE: &str = "active";
pub const BLOCKED_MAIN: &str = "main";
pub const BLOCKED_LAST_ADULT: &str = "last_adult";

/// Exclusão que alcança um item existente neste aparelho, como é mostrada na confirmação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedDeletion {
    pub kind: DeletionKind,
    pub id: String,
    pub name: String,
    pub child: bool,
    pub has_pin: bool,
    pub has_recordings: bool,
    /// Por que não pode ser apagada agora; vazio quando pode.
    pub blocked: &'static str,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeletionDecision {
    /// A pessoa confirmou.
    Delete,
    /// "Manter nesta TV": a marca é descartada e o item volta para a conta.
    Keep,
    /// Sem resposta ou durante a reprodução: fica pendente.
    #[default]
    Defer,
}

/// Resposta da tela de confirmação: a decisão vale só para os itens que foram mostrados (`tipo:id`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DeletionRequest {
    pub choice: DeletionDecision,
    pub items: Vec<String>,
}

impl DeletionRequest {
    pub fn parse(raw: &str) -> Self {
        serde_json::from_str(raw).unwrap_or_default()
    }

    fn shown(&self, item: &PlannedDeletion) -> bool {
        let kind = match item.kind {
            DeletionKind::Source => "source",
            DeletionKind::Profile => "profile",
        };
        self.items.iter().any(|i| i.split_once(':') == Some((kind, item.id.as_str())))
    }
}

pub struct DeletionContext<'a> {
    pub sources: &'a [(String, String)],
    pub profiles: &'a [LocalProfileView],
    pub active_profile: &'a str,
    pub main_profile: &'a str,
}

impl DeletionContext<'_> {
    fn has(&self, kind: DeletionKind, id: &str) -> bool {
        match kind {
            DeletionKind::Source => self.sources.iter().any(|(s, _)| s == id),
            DeletionKind::Profile => self.profiles.iter().any(|p| p.id == id),
        }
    }
}

impl DeletionLedger {
    pub fn is_empty(&self) -> bool {
        self.owner.is_empty() && self.entries.is_empty() && self.aliases.is_empty() && self.resolved.is_empty()
    }

    /// Liga o registro ao aparelho da conta. Entrar, sair ou trocar de aparelho começa um registro vazio.
    pub fn bind(&mut self, owner: &str) -> bool {
        if self.owner == owner {
            return false;
        }
        *self = Self { owner: owner.to_string(), ..Self::default() };
        true
    }

    /// Id local a que a marca se refere, se o item existe aqui.
    fn local_id(&self, ctx: &DeletionContext<'_>, mark: &DrawerDeletion) -> Option<String> {
        match mark.kind {
            DeletionKind::Source => ctx.has(mark.kind, &mark.id).then(|| mark.id.clone()),
            DeletionKind::Profile => {
                if let Some(gid) = mark.gid.as_deref() {
                    let known = self.alias_of(gid);
                    return ctx.profiles.iter().find(|p| p.gid == gid || known == Some(&p.id)).map(|p| p.id.clone());
                }
                // gaveta antiga: o apelido vale mais que o id, e o nome tem de ser o mesmo
                let id = self.alias_of(&mark.id).map_or(mark.id.as_str(), String::as_str);
                ctx.profiles.iter().find(|p| p.id == id && same_name(&p.name, &mark.name)).map(|p| p.id.clone())
            }
        }
    }

    pub fn alias(&mut self, drawer_id: &str, local_id: &str) {
        // "default" é o principal de toda TV: nunca é apelido de outro perfil
        if !drawer_id.is_empty() && drawer_id != "default" && drawer_id != local_id {
            self.aliases.retain(|(other, _)| other != drawer_id);
            self.aliases.push((drawer_id.to_string(), local_id.to_string()));
            let excess = self.aliases.len().saturating_sub(MAX_DELETIONS);
            self.aliases.drain(..excess);
        }
    }

    /// Dois aparelhos podem ter dado identidades diferentes ao mesmo perfil. Fica sempre a menor (assim uma TV nunca
    /// desfaz a troca da outra) e a outra continua valendo aqui, para achar o que a conta disser com ela. O que está
    /// registrado sobre o perfil passa para a que fica.
    pub fn unify_gid(&mut self, local_id: &str, local: &str, incoming: &str) -> String {
        let (keep, other) = if incoming < local { (incoming, local) } else { (local, incoming) };
        if keep != other {
            // as duas apontam para o perfil: a conta pode usar qualquer uma, na marca ou no item
            self.alias(other, local_id);
            self.alias(keep, local_id);
        }
        for e in self.entries.iter_mut().filter(|e| e.kind == DeletionKind::Profile && e.id == local_id) {
            e.gid = Some(keep.to_string());
        }
        keep.to_string()
    }

    /// O perfil que veio na gaveta é este perfil daqui?
    /// Id local conhecido por este outro nome, se houver.
    pub fn alias_of(&self, other: &str) -> Option<&String> {
        alias_in(&self.aliases, other)
    }

    pub fn is_local_profile(&self, view: &LocalProfileView, p: &DrawerProfile) -> bool {
        same_profile((&view.id, Some(&view.gid), &view.name), (&p.id, p.gid.as_deref(), &p.name))
            || p.gid.as_ref().and_then(|g| self.alias_of(g)) == Some(&view.id)
    }

    fn is_resolved(&self, mark: &DrawerDeletion) -> bool {
        self.resolved.iter().any(|(k, key, at)| *k == mark.kind && key == mark.key() && *at == mark.at)
    }

    fn resolve(&mut self, kind: DeletionKind, key: &str, at: i64) {
        // cada pedido respondido fica: a marca antiga e a exclusão daqui têm datas diferentes
        self.resolved.retain(|(k, x, t)| (*k, x.as_str(), *t) != (kind, key, at));
        self.resolved.push((kind, key.to_string(), at));
        let excess = self.resolved.len().saturating_sub(2 * MAX_DELETIONS);
        self.resolved.drain(..excess);
    }

    fn put(&mut self, entry: LedgerEntry) {
        self.forget(entry.kind, &entry.id);
        self.entries.push(entry);
        self.prune(0);
    }

    fn forget(&mut self, kind: DeletionKind, id: &str) {
        self.entries.retain(|e| e.kind != kind || e.id != id);
    }

    /// `now_secs` zero só aplica o teto.
    pub fn prune(&mut self, now_secs: i64) {
        if now_secs > 0 {
            self.entries.retain(|e| now_secs.saturating_sub(e.at) < DELETION_TTL_SECS);
        }
        let excess = self.entries.len().saturating_sub(MAX_DELETIONS);
        if excess > 0 {
            self.entries.sort_by_key(|e| e.at);
            self.entries.drain(..excess);
        }
    }

    /// Item apagado neste aparelho. Sem conta conectada nada é registrado.
    pub fn record(&mut self, kind: DeletionKind, id: &str, gid: Option<&str>, name: &str, now_secs: i64) {
        if self.owner.is_empty() {
            return;
        }
        let entry = LedgerEntry {
            kind,
            id: id.into(),
            gid: gid.map(str::to_string),
            name: name.into(),
            at: now_secs,
            pending: false,
            published: false,
        };
        self.resolve(kind, entry.key(), now_secs);
        self.put(entry);
    }

    /// O item foi criado de novo aqui (a demonstração usa sempre o mesmo id): a marca antiga deixa de valer.
    pub fn restored(&mut self, kind: DeletionKind, id: &str) {
        let old: Vec<(String, i64)> =
            self.entries.iter().filter(|e| e.kind == kind && e.id == id).map(|e| (e.key().to_string(), e.at)).collect();
        for (key, at) in old {
            self.resolve(kind, &key, at);
        }
        self.forget(kind, id);
    }

    /// Exclusão feita aqui que a conta ainda não recebeu: o conteúdo que chega não devolve o item.
    pub fn blocks_source(&self, id: &str) -> bool {
        self.entries.iter().any(|e| e.kind == DeletionKind::Source && !e.pending && !e.published && e.id == id)
    }

    pub fn blocks_profile(&self, p: &DrawerProfile) -> bool {
        let local = self.alias_of(&p.id).map(String::as_str);
        self.entries.iter().any(|e| {
            let id = if local == Some(e.id.as_str()) { e.id.as_str() } else { p.id.as_str() };
            e.kind == DeletionKind::Profile
                && !e.pending
                && !e.published
                && (same_profile((&e.id, e.gid.as_deref(), &e.name), (id, p.gid.as_deref(), &p.name))
                    || p.gid.as_ref().and_then(|g| self.alias_of(g)) == Some(&e.id))
        })
    }

    pub fn mark_published(&mut self) {
        for e in &mut self.entries {
            e.published = true;
        }
    }

    /// Confere o que chegou com o que este aparelho já sabe: marcas já respondidas saem, perfil recriado com o
    /// mesmo nome não é apagado pela marca do antigo e item de volta sem marca é exclusão desfeita.
    pub fn reconcile(&mut self, payload: &mut DrawerPayload) {
        let profiles = &payload.profiles;
        // duas identidades que o mesmo perfil daqui já teve não são um perfil recriado
        let linked = |a: Option<&str>, b: Option<&str>| {
            let local = |g: Option<&str>| g.and_then(|g| self.alias_of(g));
            local(a).is_some() && local(a) == local(b)
        };
        payload.deletions.retain(|m| {
            !self.is_resolved(m)
                && (m.kind != DeletionKind::Profile
                    || !profiles.iter().any(|p| {
                        !m.matches_profile(p) && !linked(m.gid.as_deref(), p.gid.as_deref()) && same_name(&p.name, &m.name)
                    }))
        });
        let aliases = &self.aliases;
        self.entries.retain(|e| {
            if !e.pending {
                return true;
            }
            !match e.kind {
                DeletionKind::Source => {
                    !payload.deletions.iter().any(|m| m.matches_source(&e.id))
                        && payload.config.sources.iter().any(|s| s.id == e.id)
                }
                DeletionKind::Profile => {
                    // o perfil é conhecido pela identidade que ficou e pelas outras que já teve aqui
                    let known = |gid: Option<&str>| {
                        gid.is_some_and(|g| e.gid.as_deref() == Some(g) || alias_in(aliases, g) == Some(&e.id))
                    };
                    let asked = payload.deletions.iter().any(|m| m.kind == e.kind && known(m.gid.as_deref()));
                    !asked
                        && payload.profiles.iter().any(|p| {
                            let same = known(p.gid.as_deref())
                                || ((e.gid.is_none() || p.gid.is_none())
                                    && *alias_in(aliases, &p.id).unwrap_or(&p.id) == e.id
                                    && same_name(&p.name, &e.name));
                            // o mesmo nome basta: recriado com outra identidade, o perfil também não é o que se
                            // quis apagar
                            (same || same_name(&p.name, &e.name)) && !payload.deletions.iter().any(|m| m.matches_profile(p))
                        })
                }
            }
        });
    }

    /// Marcas que vão na gaveta deste aparelho.
    pub fn export(&self, ctx: &DeletionContext<'_>, now_secs: i64) -> Vec<DrawerDeletion> {
        let mut out: Vec<DrawerDeletion> = self
            .entries
            .iter()
            .filter(|e| e.pending == ctx.has(e.kind, &e.id))
            .map(Self::mark_of)
            .collect();
        prune_deletions(&mut out, now_secs);
        out
    }

    fn mark_of(e: &LedgerEntry) -> DrawerDeletion {
        DrawerDeletion {
            kind: e.kind,
            id: e.id.clone(),
            gid: e.gid.clone(),
            name: e.name.clone(),
            at: e.at,
            waiting: false,
            item: None,
        }
    }

    /// Exclusões (da gaveta, com data de referência `written_at`, e as que ficaram pendentes) que alcançam itens
    /// deste aparelho.
    pub fn plan(&self, remote: &[DrawerDeletion], written_at: i64, ctx: &DeletionContext<'_>) -> Vec<PlannedDeletion> {
        let mut marks: Vec<DrawerDeletion> = remote.iter().filter(|m| !self.is_resolved(m)).cloned().collect();
        prune_deletions(&mut marks, written_at);
        marks.extend(self.entries.iter().filter(|e| e.pending).map(Self::mark_of));
        let mut adults = ctx.profiles.iter().filter(|p| !p.child).count();
        let mut out: Vec<PlannedDeletion> = Vec::new();
        for mark in &marks {
            let Some(id) = self.local_id(ctx, mark) else { continue };
            if out.iter().any(|p| p.kind == mark.kind && p.id == id) {
                continue;
            }
            match mark.kind {
                DeletionKind::Source => {
                    let Some((_, name)) = ctx.sources.iter().find(|(s, _)| *s == id) else { continue };
                    out.push(PlannedDeletion {
                        kind: mark.kind,
                        name: name.clone(),
                        id,
                        child: false,
                        has_pin: false,
                        has_recordings: false,
                        blocked: "",
                    });
                }
                DeletionKind::Profile => {
                    let Some(p) = ctx.profiles.iter().find(|p| p.id == id) else { continue };
                    let blocked = if p.id == ctx.main_profile {
                        BLOCKED_MAIN
                    } else if !p.child && adults <= 1 {
                        BLOCKED_LAST_ADULT
                    } else if p.id == ctx.active_profile {
                        BLOCKED_ACTIVE
                    } else {
                        ""
                    };
                    if blocked.is_empty() && !p.child {
                        adults -= 1;
                    }
                    out.push(PlannedDeletion {
                        kind: mark.kind,
                        id,
                        name: p.name.clone(),
                        child: p.child,
                        has_pin: p.has_pin,
                        has_recordings: p.has_recordings,
                        blocked,
                    });
                }
            }
        }
        out
    }

    /// Guarda a resposta e devolve o que deve ser apagado agora (cada item é então registrado com
    /// [`DeletionLedger::record`]) e se a conta precisa receber o estado novo. Chamar antes de importar a gaveta.
    pub fn settle(
        &mut self,
        remote: &[DrawerDeletion],
        written_at: i64,
        ctx: &DeletionContext<'_>,
        request: &DeletionRequest,
        now_secs: i64,
    ) -> (Vec<PlannedDeletion>, bool) {
        let plan = self.plan(remote, written_at, ctx);
        let mut marks: Vec<DrawerDeletion> = remote.iter().filter(|m| !self.is_resolved(m)).cloned().collect();
        prune_deletions(&mut marks, written_at);
        let mut publish = false;
        // Marca de item que este aparelho não tem: nada a perguntar; o painel precisa saber.
        for mark in marks.iter().filter(|m| self.local_id(ctx, m).is_none()).cloned().collect::<Vec<_>>() {
            publish |= mark.waiting;
            if self.owner.is_empty() || self.entries.iter().any(|e| e.kind == mark.kind && e.key() == mark.key()) {
                continue;
            }
            self.resolve(mark.kind, mark.key(), mark.at);
            // continua valendo contra cópias de outras TVs
            self.put(LedgerEntry {
                kind: mark.kind,
                id: mark.id,
                gid: mark.gid,
                name: mark.name,
                at: mark.at,
                pending: false,
                published: true,
            });
        }
        let mut delete = Vec::new();
        for item in plan {
            let mark = marks.iter().find(|m| m.kind == item.kind && self.local_id(ctx, m).as_deref() == Some(item.id.as_str()));
            let gid = ctx.profiles.iter().find(|p| item.kind == DeletionKind::Profile && p.id == item.id).map(|p| p.gid.clone());
            let at = mark
                .map(|m| m.at)
                .or_else(|| self.entries.iter().find(|e| e.kind == item.kind && e.id == item.id).map(|e| e.at))
                .unwrap_or(now_secs);
            let key = mark.map(|m| m.key().to_string()).or_else(|| gid.clone()).unwrap_or_else(|| item.id.clone());
            let shown = request.shown(&item);
            let never = item.blocked == BLOCKED_MAIN || item.blocked == BLOCKED_LAST_ADULT;
            if never || (shown && request.choice == DeletionDecision::Keep) {
                self.forget(item.kind, &item.id);
                self.resolve(item.kind, &key, at);
                publish = true;
            } else if shown && request.choice == DeletionDecision::Delete && item.blocked.is_empty() {
                self.resolve(item.kind, &key, at);
                self.forget(item.kind, &item.id);
                delete.push(item);
                publish = true;
            } else {
                self.put(LedgerEntry {
                    kind: item.kind,
                    id: item.id,
                    gid,
                    name: item.name,
                    at,
                    pending: true,
                    published: false,
                });
            }
        }
        (delete, publish)
    }
}

const INDEX_AAD: &str = "account:index";

pub fn seal_index(dek: &[u8; 32], index: &AccountIndex) -> Result<String, AccountError> {
    let json = serde_json::to_string(index).map_err(|_| AccountError::InvalidFormat)?;
    let blob = seal_with_master_key(dek, INDEX_AAD, json.as_bytes())?;
    Ok(BASE64_STD.encode(blob))
}

pub fn open_index(dek: &[u8; 32], index_b64: &str) -> Result<AccountIndex, AccountError> {
    let blob = BASE64_STD
        .decode(index_b64.trim())
        .map_err(|_| AccountError::InvalidFormat)?;
    let plain = open_with_master_key(dek, INDEX_AAD, &blob)?;
    let idx: AccountIndex =
        serde_json::from_slice(&plain).map_err(|_| AccountError::InvalidFormat)?;
    if idx.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    Ok(idx)
}

pub fn create_account_envelope(
    auth: &DerivedAuthKeys,
    rec: &DerivedRecoveryKeys,
    dek: &[u8; 32],
    index: &AccountIndex,
) -> Result<AccountEnvelope, AccountError> {
    let wrapped_pw = wrap_key_tsbk(&auth.kek, &auth.account_id, dek)?;
    let wrapped_rec = wrap_key_tsbk(&rec.kek, &rec.recovery_id, dek)?;
    let index_b64 = seal_index(dek, index)?;
    Ok(AccountEnvelope {
        v: 1,
        wrapped_pw: BASE64_STD.encode(wrapped_pw),
        wrapped_rec: BASE64_STD.encode(wrapped_rec),
        index: index_b64,
    })
}

pub fn open_envelope_with_password(
    auth: &DerivedAuthKeys,
    env: &AccountEnvelope,
) -> Result<(Zeroizing<[u8; 32]>, AccountIndex), AccountError> {
    if env.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    let wrapped = BASE64_STD
        .decode(env.wrapped_pw.trim())
        .map_err(|_| AccountError::InvalidFormat)?;
    let dek = unwrap_key_tsbk(&auth.kek, &auth.account_id, &wrapped)?;
    let index = open_index(&dek, &env.index)?;
    Ok((dek, index))
}

pub fn open_envelope_with_recovery(
    rec: &DerivedRecoveryKeys,
    env: &AccountEnvelope,
) -> Result<(Zeroizing<[u8; 32]>, AccountIndex), AccountError> {
    if env.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    let wrapped = BASE64_STD
        .decode(env.wrapped_rec.trim())
        .map_err(|_| AccountError::InvalidFormat)?;
    let dek = unwrap_key_tsbk(&rec.kek, &rec.recovery_id, &wrapped)?;
    let index = open_index(&dek, &env.index)?;
    Ok((dek, index))
}

/// Reembrulha a DEK com a nova KEK de senha sem tocar em `wrapped_rec` nem no índice/gavetas.
pub fn rewrap_envelope_password(
    env: &AccountEnvelope,
    dek: &[u8; 32],
    new_auth: &DerivedAuthKeys,
) -> Result<AccountEnvelope, AccountError> {
    if env.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    let wrapped_pw = wrap_key_tsbk(&new_auth.kek, &new_auth.account_id, dek)?;
    Ok(AccountEnvelope {
        v: 1,
        wrapped_pw: BASE64_STD.encode(wrapped_pw),
        wrapped_rec: env.wrapped_rec.clone(),
        index: env.index.clone(),
    })
}

/// Reembrulha a DEK com a KEK de um novo código de recuperação sem tocar em `wrapped_pw` nem nos dados.
pub fn rewrap_envelope_recovery(
    env: &AccountEnvelope,
    dek: &[u8; 32],
    new_rec: &DerivedRecoveryKeys,
) -> Result<AccountEnvelope, AccountError> {
    if env.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    let wrapped_rec = wrap_key_tsbk(&new_rec.kek, &new_rec.recovery_id, dek)?;
    Ok(AccountEnvelope {
        v: 1,
        wrapped_pw: env.wrapped_pw.clone(),
        wrapped_rec: BASE64_STD.encode(wrapped_rec),
        index: env.index.clone(),
    })
}

pub fn update_envelope_index(
    env: &AccountEnvelope,
    dek: &[u8; 32],
    index: &AccountIndex,
) -> Result<AccountEnvelope, AccountError> {
    if env.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    Ok(AccountEnvelope {
        v: 1,
        wrapped_pw: env.wrapped_pw.clone(),
        wrapped_rec: env.wrapped_rec.clone(),
        index: seal_index(dek, index)?,
    })
}

pub fn seal_drawer(dek: &[u8; 32], drawer_id: &str, payload: &DrawerPayload) -> Result<Vec<u8>, AccountError> {
    let mut payload = payload.clone();
    let written_at = payload.updated_at;
    for mark in &mut payload.deletions {
        if mark.at > written_at.saturating_add(CLOCK_SLACK_SECS) {
            mark.at = written_at;
        }
    }
    prune_deletions(&mut payload.deletions, written_at);
    limit_undo_copies(&mut payload.deletions, MAX_UNDO_BYTES);
    let mut json = serde_json::to_string(&payload).map_err(|_| AccountError::InvalidFormat)?;
    if json.len() > MAX_BACKUP_BYTES {
        // as cópias nunca podem ser o motivo de a gaveta não caber
        limit_undo_copies(&mut payload.deletions, 0);
        json = serde_json::to_string(&payload).map_err(|_| AccountError::InvalidFormat)?;
    }
    if json.len() > MAX_BACKUP_BYTES {
        return Err(AccountError::TooLarge);
    }
    Ok(seal_with_master_key(dek, drawer_id, json.as_bytes())?)
}

pub fn open_drawer(dek: &[u8; 32], drawer_id: &str, blob: &[u8]) -> Result<DrawerPayload, AccountError> {
    let plain = open_with_master_key(dek, drawer_id, blob)?;
    let p: DrawerPayload = serde_json::from_slice(&plain).map_err(|_| AccountError::InvalidFormat)?;
    if p.v != 1 {
        return Err(AccountError::InvalidFormat);
    }
    // Revalida o subdocumento de configuração
    let _ = import_json(&export_json(&p.config)).map_err(|_| AccountError::InvalidFormat)?;
    Ok(p)
}

pub fn seal_drawer_base64(dek: &[u8; 32], drawer_id: &str, payload: &DrawerPayload) -> Result<String, AccountError> {
    let blob = seal_drawer(dek, drawer_id, payload)?;
    Ok(BASE64_STD.encode(blob))
}

pub fn open_drawer_base64(dek: &[u8; 32], drawer_id: &str, blob_b64: &str) -> Result<DrawerPayload, AccountError> {
    let blob = BASE64_STD
        .decode(blob_b64.trim())
        .map_err(|_| AccountError::InvalidFormat)?;
    open_drawer(dek, drawer_id, &blob)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TransferScope {
    Full,
    Sources {
        #[serde(default)]
        source_ids: Option<Vec<String>>,
    },
    Profiles,
    ProfileFavorites {
        profile_name: String,
    },
}

/// Transfere configuração inteira ou por partes (listas IPTV, perfis, favoritos de um perfil) de `source` para `target`.
pub fn transfer_drawer(
    target: &DrawerPayload,
    source: &DrawerPayload,
    scope: &TransferScope,
    now_secs: i64,
) -> DrawerPayload {
    let mut next = target.clone();
    next.logical_clock = target.logical_clock.max(source.logical_clock) + 1;
    next.updated_at = now_secs;
    // As marcas são de cada TV: o destino mantém as suas, o que ele apagou (ou a origem está apagando) não é copiado.
    let mut origin = source.clone();
    let marked_source = |id: &str| target.deletions.iter().chain(&source.deletions).any(|m| m.matches_source(id));
    origin.config.sources.retain(|s| !marked_source(&s.id));
    origin.profiles.retain(|p| !target.deletions.iter().chain(&source.deletions).any(|m| m.matches_profile(p)));
    let source = &origin;

    match scope {
        TransferScope::Full => {
            next.config = source.config.clone();
            next.profiles = source.profiles.clone();
        }
        TransferScope::Sources { source_ids } => {
            for s in &source.config.sources {
                if let Some(ids) = source_ids {
                    if !ids.iter().any(|id| id == &s.id) {
                        continue;
                    }
                }
                upsert_exported_source(&mut next.config.sources, s.clone());
            }
        }
        TransferScope::Profiles => {
            let existing_favs: HashMap<String, Vec<DrawerProfileFavorite>> = next
                .profiles
                .iter()
                .map(|p| (p.name.trim().to_lowercase(), p.favorites.clone()))
                .collect();
            next.profiles = source
                .profiles
                .iter()
                .map(|p| {
                    let mut cloned = p.clone();
                    if cloned.favorites.is_empty() && !cloned.favorites_cleared {
                        if let Some(prev) = existing_favs.get(&p.name.trim().to_lowercase()) {
                            cloned.favorites = prev.clone();
                        }
                    }
                    cloned
                })
                .collect();
            next.config.audio_profiles = source.config.audio_profiles.clone();
        }
        TransferScope::ProfileFavorites { profile_name } => {
            let key = profile_name.trim().to_lowercase();
            if let Some(src_prof) = source
                .profiles
                .iter()
                .find(|p| p.name.trim().to_lowercase() == key)
            {
                if let Some(dst_prof) = next
                    .profiles
                    .iter_mut()
                    .find(|p| p.name.trim().to_lowercase() == key)
                {
                    dst_prof.favorites = src_prof.favorites.clone();
                    dst_prof.favorites_cleared = src_prof.favorites_cleared;
                } else {
                    next.profiles.push(src_prof.clone());
                }
            }
        }
    }
    next
}

pub fn upsert_exported_source(list: &mut Vec<ExportedSource>, incoming: ExportedSource) {
    if let Some(slot) = list.iter_mut().find(|s| s.id == incoming.id) {
        *slot = incoming;
    } else {
        list.push(incoming);
    }
}

/// Envia uma única lista IPTV para uma gaveta destino.
pub fn send_source_to_drawer(
    target: &DrawerPayload,
    source: ExportedSource,
    now_secs: i64,
) -> DrawerPayload {
    let mut next = target.clone();
    next.logical_clock = target.logical_clock + 1;
    next.updated_at = now_secs;
    // Enviar a lista é pedir que ela exista de novo.
    next.deletions.retain(|m| m.kind != DeletionKind::Source || m.id != source.id);
    upsert_exported_source(&mut next.config.sources, source);
    next
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    InSync,
    PushLocal,
    RemoteChangedNeedsConfirmation,
    RemoteWinsLocalDiscarded,
}

/// Regra de resolução de conflito de gaveta pela versão. Se o servidor mudou, nada é gravado por cima sem a pessoa
/// confirmar, mesmo que o contador local (que só conta ajustes não enviados) seja maior que o relógio remoto.
pub fn resolve_drawer_conflict(
    _local_clock: u64,
    local_dirty: bool,
    remote_version: u64,
    _remote_clock: u64,
    last_synced_version: u64,
) -> ConflictResolution {
    if remote_version == last_synced_version {
        return if local_dirty {
            ConflictResolution::PushLocal
        } else {
            ConflictResolution::InSync
        };
    }
    if !local_dirty {
        return ConflictResolution::RemoteChangedNeedsConfirmation;
    }
    ConflictResolution::RemoteWinsLocalDiscarded
}

pub fn decode_dek_b64(dek_b64: &str) -> Result<Zeroizing<[u8; 32]>, AccountError> {
    let bytes = Zeroizing::new(
        BASE64_STD
            .decode(dek_b64.trim())
            .map_err(|_| AccountError::InvalidFormat)?,
    );
    if bytes.len() != 32 {
        return Err(AccountError::InvalidFormat);
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&bytes);
    Ok(out)
}

pub fn encode_dek_b64(dek: &[u8; 32]) -> String {
    BASE64_STD.encode(dek)
}

/// Remove um aparelho do índice da conta.
pub fn remove_device_from_index(index: &mut AccountIndex, device_id: &str) -> bool {
    let before = index.devices.len();
    index.devices.retain(|d| d.id != device_id);
    index.devices.len() != before
}

/// Limpa strings sensíveis de um array temporário se precisar zerar manualmente.
pub fn zeroize_string(mut s: String) {
    s.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_export::Preferences;
    use crate::model::{Source, SourceKind};

    fn sample_config(name: &str) -> ConfigExport {
        let src = Source {
            id: "s1".into(),
            name: name.into(),
            kind: SourceKind::Xtream,
            url: "http://painel.invalid:8080".into(),
            username: Some("joao".into()),
            secret_ref: Some("src:s1".into()),
            user_agent: None,
            refresh_hours: Some(1),
        };
        ConfigExport::new_with_secrets(&[src], Preferences::default(), |_| Some("segredo".into()))
    }

    #[test]
    fn kdf_argon2id_hkdf_depende_de_usuario_e_senha_e_separa_valores() {
        let a1 = derive_account_keys("  João.Silva ", "minha senha forte aqui").unwrap();
        let a2 = derive_account_keys("joão.silva", "minha senha forte aqui").unwrap();
        assert_eq!(a1.account_id, a2.account_id);
        assert_eq!(*a1.kek, *a2.kek);
        assert_eq!(*a1.write_token, *a2.write_token);
        assert_eq!(a1.account_id.len(), ACCOUNT_ID_LEN);
        assert!(a1.write_token.starts_with("tbk."));
        assert_eq!(a1.write_token.len(), 4 + 43);

        // Mudou o usuário -> endereço, KEK e token mudam
        let b = derive_account_keys("maria.silva", "minha senha forte aqui").unwrap();
        assert_ne!(a1.account_id, b.account_id);
        assert_ne!(*a1.kek, *b.kek);
        assert_ne!(*a1.write_token, *b.write_token);

        // Mudou a senha -> endereço, KEK e token mudam
        let c = derive_account_keys("joão.silva", "outra senha forte aqui").unwrap();
        assert_ne!(a1.account_id, c.account_id);
        assert_ne!(*a1.kek, *c.kek);
        assert_ne!(*a1.write_token, *c.write_token);
    }

    #[test]
    fn politica_de_senha_forte_recusa_fracas_e_comuns_e_aceita_longas_ou_4_palavras() {
        for weak in [
            "",
            "curta",
            "12345678901",
            "123456789012",
            "password1234",
            "senha1234567",
            "aaaaaaaaaaaa",
            "abcdefghijkl",
            "a b c d",
        ] {
            let st = evaluate_password(weak, Some("joao"));
            assert!(!st.accepted, "esperava recusa para {weak:?}");
        }
        let user_eq = evaluate_password("joaocarlos12", Some("joaocarlos"));
        assert!(!user_eq.accepted);

        // >= 12 caracteres válidos
        let s1 = evaluate_password("X9!kLm#2pQr8", Some("joao"));
        assert!(s1.accepted);
        assert!(s1.score >= 3);

        // Frase de 4 palavras ou mais
        let s2 = evaluate_password("casa azul pedra rio", Some("joao"));
        assert!(s2.accepted);
        assert!(s2.score >= 2);
    }

    #[test]
    fn troca_de_senha_e_recuperacao_reembrulham_apenas_dek_sem_recifrar_dados() {
        let auth1 = derive_account_keys("ana", "primeira senha bem forte").unwrap();
        let rec_code = generate_recovery_code();
        assert_eq!(rec_code.len(), 28 + 6);
        let rec = derive_recovery_keys(&rec_code).unwrap();
        assert_eq!(rec.formatted_code, rec_code);

        let dek = generate_dek();
        let dev_id = generate_drawer_id();
        let idx = AccountIndex {
            v: 1,
            devices: vec![AccountDevice {
                id: dev_id.clone(),
                name: "Sala".into(),
                created_at: 100,
                last_sync_at: 100,
            }],
        };
        let env1 = create_account_envelope(&auth1, &rec, &dek, &idx).unwrap();
        let drawer = DrawerPayload {
            v: 1,
            device_id: dev_id.clone(),
            device_name: "Sala".into(),
            logical_clock: 1,
            updated_at: 100,
            config: sample_config("Lista Sala"),
            profiles: vec![],
            deletions: vec![],
        };
        let drawer_blob = seal_drawer(&dek, &dev_id, &drawer).unwrap();

        // Troca de senha: só `wrapped_pw` muda; `wrapped_rec`, `index` e `drawer_blob` não são recifrados
        let auth2 = derive_account_keys("ana", "segunda senha bem forte").unwrap();
        let env2 = rewrap_envelope_password(&env1, &dek, &auth2).unwrap();
        assert_ne!(env2.wrapped_pw, env1.wrapped_pw);
        assert_eq!(env2.wrapped_rec, env1.wrapped_rec);
        assert_eq!(env2.index, env1.index);
        assert!(open_envelope_with_password(&auth1, &env2).is_err());
        let (dek_from_pw2, idx_from_pw2) = open_envelope_with_password(&auth2, &env2).unwrap();
        assert_eq!(*dek_from_pw2, *dek);
        assert_eq!(idx_from_pw2, idx);
        assert_eq!(open_drawer(&dek_from_pw2, &dev_id, &drawer_blob).unwrap(), drawer);

        // Recuperação pelo código (com dígito errado falha antes da rede)
        // A conferência tem 10 bits: 1 em 1024 trocas coincide por acaso, por isso conta sobre todas.
        let first = rec_code.as_bytes()[0];
        let rejected = BACKUP_CODE_ALPHABET
            .iter()
            .filter(|&&c| c != first)
            .filter(|&&c| {
                let mut bad_rec = rec_code.as_bytes().to_vec();
                bad_rec[0] = c;
                matches!(
                    derive_recovery_keys(std::str::from_utf8(&bad_rec).unwrap()),
                    Err(AccountError::InvalidRecoveryCode)
                )
            })
            .count();
        assert!(rejected >= 28, "{rejected} de 31 trocas recusadas");

        let rec_parsed = derive_recovery_keys(&rec_code.to_lowercase().replace('-', " ")).unwrap();
        let (dek_from_rec, _) = open_envelope_with_recovery(&rec_parsed, &env2).unwrap();
        assert_eq!(*dek_from_rec, *dek);
        let auth3 = derive_account_keys("ana", "terceira senha bem forte").unwrap();
        let env3 = rewrap_envelope_password(&env2, &dek_from_rec, &auth3).unwrap();
        assert_eq!(env3.wrapped_rec, env1.wrapped_rec);
        assert_eq!(env3.index, env1.index);
        let (dek_from_pw3, _) = open_envelope_with_password(&auth3, &env3).unwrap();
        assert_eq!(open_drawer(&dek_from_pw3, &dev_id, &drawer_blob).unwrap(), drawer);
    }

    #[test]
    fn favoritos_vazios_sem_marca_sao_sem_informacao() {
        let old: DrawerProfile = serde_json::from_str(r#"{"id":"1","name":"Ana","favorites":[]}"#).unwrap();
        assert!(!old.favorites_cleared);
        assert!(!serde_json::to_string(&old).unwrap().contains("favorites"));
        let cleared: DrawerProfile = serde_json::from_str(r#"{"id":"1","name":"Ana","favorites_cleared":true}"#).unwrap();
        assert!(serde_json::to_string(&cleared).unwrap().contains("\"favorites_cleared\":true"));
    }

    fn mark(kind: DeletionKind, id: &str, name: &str, at: i64) -> DrawerDeletion {
        DrawerDeletion { kind, id: id.into(), gid: None, name: name.into(), at, waiting: false, item: None }
    }

    fn view(id: &str, gid: &str, name: &str, child: bool) -> LocalProfileView {
        LocalProfileView { id: id.into(), gid: gid.into(), name: name.into(), child, has_pin: false, has_recordings: false }
    }

    fn drawer(profiles: serde_json::Value, deletions: serde_json::Value) -> DrawerPayload {
        serde_json::from_value(serde_json::json!({
            "v": 1, "device_id": "D", "device_name": "TV", "logical_clock": 1, "updated_at": 100,
            "config": {"version": 1, "sources": [], "preferences": {}}, "profiles": profiles, "deletions": deletions,
        }))
        .unwrap()
    }

    fn connected() -> DeletionLedger {
        let mut ledger = DeletionLedger::default();
        ledger.bind("DEV");
        ledger
    }

    fn ask(choice: DeletionDecision, items: &[&str]) -> DeletionRequest {
        DeletionRequest { choice, items: items.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn marcas_vencem_nao_repetem_e_tem_teto() {
        let now = DELETION_TTL_SECS + 1000;
        let mut marks: Vec<_> = (0..60).map(|i| mark(DeletionKind::Source, &format!("s{i}"), "L", now - 60 + i)).collect();
        marks.push(mark(DeletionKind::Source, "velha", "L", 1000));
        marks.push(mark(DeletionKind::Source, "s59", "L", now - 100));
        prune_deletions(&mut marks, now);
        assert_eq!(marks.len(), MAX_DELETIONS);
        assert!(!marks.iter().any(|m| m.id == "velha"));
        assert_eq!(marks.iter().filter(|m| m.id == "s59").count(), 1);
        assert_eq!(marks[0].at, now - 1);
    }

    #[test]
    fn relogio_errado_nao_apaga_nem_eterniza_marcas() {
        // a referência é a data de quem gravou: o relógio da TV não entra
        let sources = [("s1".to_string(), "Lista".to_string())];
        let ctx = DeletionContext { sources: &sources, profiles: &[], active_profile: "1", main_profile: "1" };
        let written = 1_000_000;
        assert_eq!(connected().plan(&[mark(DeletionKind::Source, "s1", "L", written - 5)], written, &ctx).len(), 1);
        assert_eq!(connected().plan(&[mark(DeletionKind::Source, "s1", "L", written + 400 * 86_400)], written, &ctx).len(), 1);
        // gravada com o relógio adiantado: a data é trazida para a da gravação
        let mut payload = drawer(serde_json::json!([]), serde_json::json!([]));
        payload.deletions = vec![mark(DeletionKind::Source, "s1", "L", 100 + 400 * 86_400)];
        let dek = generate_dek();
        let opened = open_drawer(&dek, "D", &seal_drawer(&dek, "D", &payload).unwrap()).unwrap();
        assert_eq!(opened.deletions[0].at, 100);
    }

    #[test]
    fn copias_para_desfazer_tem_teto_e_as_antigas_saem_primeiro() {
        let big = serde_json::Value::String("x".repeat(MAX_UNDO_BYTES * 2 / 3));
        let mut payload = drawer(serde_json::json!([]), serde_json::json!([]));
        for (id, at) in [("velha", 50), ("nova", 90)] {
            let mut m = mark(DeletionKind::Source, id, id, at);
            (m.waiting, m.item) = (true, Some(big.clone()));
            payload.deletions.push(m);
        }
        let dek = generate_dek();
        let opened = open_drawer(&dek, "D", &seal_drawer(&dek, "D", &payload).unwrap()).unwrap();
        let copy = |id: &str| opened.deletions.iter().find(|m| m.id == id).unwrap().item.is_some();
        assert!(copy("nova") && !copy("velha"));
        assert!(opened.deletions.iter().all(|m| m.waiting), "sem a cópia o pedido continua");
    }

    #[test]
    fn gaveta_sem_marcas_nao_muda_e_campo_desconhecido_e_ignorado() {
        let old = r#"{"v":1,"device_id":"D","device_name":"Sala","logical_clock":1,"updated_at":1,"config":{"version":1,"sources":[],"preferences":{}},"novo":1}"#;
        let p: DrawerPayload = serde_json::from_str(old).unwrap();
        assert!(p.deletions.is_empty());
        assert!(!serde_json::to_string(&p).unwrap().contains("deletions"));
    }

    #[test]
    fn plano_protege_principal_ultimo_adulto_e_ativo_e_so_apaga_o_que_foi_mostrado() {
        let profiles = [view("default", "g0", "D", false), view("ana", "g1", "A", false), view("kid", "g2", "K", true)];
        let sources = [("s1".to_string(), "Lista".to_string())];
        let ctx = DeletionContext { sources: &sources, profiles: &profiles, active_profile: "ana", main_profile: "default" };
        let remote = [
            mark(DeletionKind::Source, "s1", "nome antigo", 10),
            mark(DeletionKind::Source, "outra", "Lista", 10),
            mark(DeletionKind::Profile, "default", "D", 10),
            mark(DeletionKind::Profile, "ana", "A", 10),
            mark(DeletionKind::Profile, "kid", "K", 10),
        ];
        let plan = connected().plan(&remote, 20, &ctx);
        let blocked = |id: &str| plan.iter().find(|p| p.id == id).map(|p| p.blocked);
        assert_eq!((blocked("s1"), blocked("outra")), (Some(""), None));
        assert_eq!(blocked("default"), Some(BLOCKED_MAIN));
        assert_eq!(blocked("ana"), Some(BLOCKED_ACTIVE));
        assert_eq!(blocked("kid"), Some(""));

        let mut ledger = connected();
        let (none, publish) = ledger.settle(&remote, 20, &ctx, &ask(DeletionDecision::Delete, &[]), 20);
        assert!(none.is_empty(), "nada que não foi mostrado é apagado");
        assert!(publish, "o principal nunca é apagado: a marca é descartada");
        assert_eq!(ledger.entries.iter().filter(|e| e.pending).count(), 3);

        let (delete, _) = ledger.settle(&remote, 20, &ctx, &ask(DeletionDecision::Delete, &["source:s1", "profile:ana"]), 20);
        assert_eq!(delete.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["s1"]);
        ledger.settle(&remote, 20, &ctx, &ask(DeletionDecision::Keep, &["profile:kid", "profile:ana"]), 20);
        assert!(!ledger.entries.iter().any(|e| e.pending));
        assert!(ledger.plan(&remote, 20, &ctx).iter().all(|p| p.id == "default"), "respondido não volta");

        // o único adulto não é apagado mesmo sem ser o principal
        let only = [view("default", "g0", "default", true), view("ana", "g1", "A", false)];
        let ctx = DeletionContext { sources: &[], profiles: &only, active_profile: "default", main_profile: "default" };
        assert_eq!(connected().plan(&remote[3..4], 20, &ctx)[0].blocked, BLOCKED_LAST_ADULT);
    }

    #[test]
    fn id_numerico_repetido_entre_tvs_nao_apaga_o_perfil_errado() {
        // nesta TV "2" é Bia; Ana veio de outra TV, onde era "2", e aqui ganhou o id "7"
        let profiles = [view("1", "g0", "Padrão", false), view("2", "gb", "Bia", false), view("7", "ga", "Ana", false)];
        let ctx = DeletionContext { sources: &[], profiles: &profiles, active_profile: "1", main_profile: "1" };
        let mut ledger = connected();
        ledger.alias("2", "7");
        let planned = |m: DrawerDeletion| ledger.plan(&[m], 100, &ctx).iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let mut with_gid = mark(DeletionKind::Profile, "2", "Ana", 10);
        with_gid.gid = Some("ga".into());
        assert_eq!(planned(with_gid.clone()), ["7"]);
        // identidade desconhecida aqui: nada, mesmo com id e nome iguais aos de um perfil
        with_gid.gid = Some("outro".into());
        with_gid.name = "Bia".into();
        assert!(planned(with_gid).is_empty());
        // gaveta antiga: o apelido vem antes do id e o nome tem de bater
        assert_eq!(planned(mark(DeletionKind::Profile, "2", "Ana", 10)), ["7"]);
        assert!(planned(mark(DeletionKind::Profile, "2", "Bia", 10)).is_empty());
    }

    #[test]
    fn identidades_diferentes_convergem_e_a_outra_continua_achando_o_perfil() {
        let mut a = connected();
        let mut b = connected();
        // as duas TVs trocam gavetas: ambas ficam com a mesma, sem ida e volta
        assert_eq!(a.unify_gid("2", "gb", "ga"), "ga");
        assert_eq!(b.unify_gid("7", "ga", "gb"), "ga");
        assert_eq!(a.unify_gid("2", "ga", "gb"), "ga");
        let profiles = [view("1", "g0", "P", false), view("7", "ga", "Ana", false)];
        let ctx = DeletionContext { sources: &[], profiles: &profiles, active_profile: "1", main_profile: "1" };
        let mut request = mark(DeletionKind::Profile, "9", "Ana", 10);
        request.gid = Some("gb".into());
        assert_eq!(b.plan(&[request], 20, &ctx)[0].id, "7");
        b.alias("default", "7");
        assert!(b.alias_of("default").is_none());
    }

    #[test]
    fn teto_de_apelidos_descarta_o_mais_antigo() {
        let mut ledger = connected();
        // chegam em ordem alfabética inversa
        for n in (0..60).rev() {
            ledger.alias(&format!("g{n:02}"), "7");
        }
        assert_eq!(ledger.aliases.len(), MAX_DELETIONS);
        assert!(ledger.alias_of("g59").is_none() && ledger.alias_of("g50").is_none());
        assert!(ledger.alias_of("g00").is_some() && ledger.alias_of("g49").is_some());
    }

    #[test]
    fn desfazer_vale_mesmo_com_identidade_e_nome_trocados() {
        let request = serde_json::json!([{"kind": "profile", "id": "a", "gid": "gb", "name": "Ana", "at": 1}]);
        let renamed = serde_json::json!([{"id": "a", "gid": "gb", "name": "Aninha"}]);
        let pending = |gid: &str| {
            let mut ledger = connected();
            ledger.entries.push(LedgerEntry {
                kind: DeletionKind::Profile,
                id: "a".into(),
                gid: Some(gid.into()),
                name: "Ana".into(),
                at: 1,
                pending: true,
                published: false,
            });
            ledger
        };
        // pedido adiado; depois o perfil passou a ser conhecido por outra identidade
        let mut ledger = pending("gb");
        assert_eq!(ledger.unify_gid("a", "gb", "ga"), "ga");
        assert_eq!(ledger.entries[0].gid.as_deref(), Some("ga"));
        // enquanto a marca estiver lá, com qualquer das identidades, o pedido continua
        ledger.reconcile(&mut drawer(serde_json::json!([]), request.clone()));
        ledger.reconcile(&mut drawer(serde_json::json!([{"id": "a", "gid": "ga", "name": "Ana"}]), request));
        assert_eq!(ledger.entries.len(), 1);
        // o painel desfez: o item volta sem marca, com a outra identidade e outro nome
        ledger.reconcile(&mut drawer(renamed, serde_json::json!([])));
        assert!(ledger.entries.is_empty());
    }

    #[test]
    fn so_registra_com_conta_e_troca_de_aparelho_zera() {
        let mut ledger = DeletionLedger::default();
        ledger.record(DeletionKind::Source, "s1", None, "L", 10);
        assert!(ledger.entries.is_empty());
        assert!(ledger.bind("DEV"));
        ledger.record(DeletionKind::Source, "s1", None, "L", 10);
        assert!(ledger.blocks_source("s1"));
        assert!(!ledger.bind("DEV"));
        ledger.bind("OUTRO");
        assert!(ledger.entries.is_empty() && ledger.resolved.is_empty());
        ledger.bind("");
        assert!(ledger.entries.is_empty());
    }

    #[test]
    fn exclusao_feita_na_tv_bloqueia_a_volta_ate_a_conta_receber() {
        let mut ledger = connected();
        ledger.alias("p_painel", "3");
        ledger.record(DeletionKind::Profile, "3", Some("ga"), "Ana", 10);
        let profile = |id: &str, gid: serde_json::Value| -> DrawerProfile {
            serde_json::from_value(serde_json::json!({"id": id, "gid": gid, "name": "Ana"})).unwrap()
        };
        assert!(ledger.blocks_profile(&profile("9", "ga".into())));
        assert!(ledger.blocks_profile(&profile("p_painel", serde_json::Value::Null)));
        assert!(!ledger.blocks_profile(&profile("3", "outro".into())));
        let ctx = DeletionContext { sources: &[], profiles: &[], active_profile: "1", main_profile: "1" };
        assert_eq!(ledger.export(&ctx, 20).len(), 1);
        ledger.mark_published();
        assert!(!ledger.blocks_profile(&profile("9", "ga".into())));
    }

    #[test]
    fn recriar_o_mesmo_id_nao_e_apagado_pela_marca_antiga() {
        let sources = [("demo".to_string(), "Demo".to_string())];
        let ctx = DeletionContext { sources: &sources, profiles: &[], active_profile: "1", main_profile: "1" };
        let mut ledger = connected();
        ledger.record(DeletionKind::Source, "demo", None, "Demo", 10);
        ledger.mark_published();
        ledger.restored(DeletionKind::Source, "demo");
        assert!(ledger.entries.is_empty());
        // a gaveta ainda traz a marca daquela exclusão
        assert!(ledger.plan(&[mark(DeletionKind::Source, "demo", "Demo", 10)], 20, &ctx).is_empty());
        // um pedido novo vale
        assert_eq!(ledger.plan(&[mark(DeletionKind::Source, "demo", "Demo", 15)], 20, &ctx).len(), 1);
    }

    #[test]
    fn desfazer_e_recriar_vencem_a_marca_antiga() {
        let pending = || {
            let mut ledger = connected();
            ledger.entries.push(LedgerEntry {
                kind: DeletionKind::Profile,
                id: "a".into(),
                gid: Some("ga".into()),
                name: "Ana".into(),
                at: 1,
                pending: true,
                published: false,
            });
            ledger
        };
        let profile = serde_json::json!([{"id": "a", "gid": "ga", "name": "Ana"}]);
        let request = serde_json::json!([{"kind": "profile", "id": "a", "gid": "ga", "name": "Ana", "at": 1}]);
        // a marca continua: segue pendente
        let mut ledger = pending();
        ledger.reconcile(&mut drawer(profile.clone(), request.clone()));
        assert_eq!(ledger.entries.len(), 1);
        // o painel desfez (ou um app anterior gravou por cima, sem os campos novos): o item volta sem marca
        ledger.reconcile(&mut drawer(profile, serde_json::json!([])));
        assert!(ledger.entries.is_empty());
        let mut ledger = pending();
        ledger.reconcile(&mut drawer(serde_json::json!([{"id": "a", "name": "Ana"}]), serde_json::json!([])));
        assert!(ledger.entries.is_empty());
        // recriado com o mesmo nome e outra identidade
        let mut ledger = pending();
        let mut recreated = drawer(serde_json::json!([{"id": "b", "gid": "gb", "name": "ana"}]), request);
        ledger.reconcile(&mut recreated);
        assert!(recreated.deletions.is_empty() && ledger.entries.is_empty());
    }

    #[test]
    fn transferencia_e_envio_nao_levam_marcas_nem_ressuscitam() {
        let tv = |sources: ConfigExport, profiles: serde_json::Value, deletions: Vec<DrawerDeletion>| {
            let mut p = drawer(profiles, serde_json::json!([]));
            (p.config, p.deletions) = (sources, deletions);
            p
        };
        let src = tv(
            sample_config("A"),
            serde_json::json!([{"id": "2", "gid": "ga", "name": "Ana"}, {"id": "3", "gid": "gb", "name": "Bia"}]),
            vec![mark(DeletionKind::Source, "x", "X", 5)],
        );
        let mut removed = mark(DeletionKind::Profile, "9", "Outro nome", 5);
        removed.gid = Some("ga".into());
        let dst = tv(
            ConfigExport::new(&[], Preferences::default()),
            serde_json::json!([]),
            vec![mark(DeletionKind::Source, "s1", "A", 5), removed, mark(DeletionKind::Profile, "3", "Carla", 5)],
        );
        for scope in [TransferScope::Full, TransferScope::Sources { source_ids: None }] {
            let next = transfer_drawer(&dst, &src, &scope, 200);
            assert!(next.config.sources.is_empty());
            assert_eq!(next.deletions, dst.deletions);
        }
        let full = transfer_drawer(&dst, &src, &TransferScope::Full, 200);
        assert_eq!(full.profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Bia"]);
        let sent = send_source_to_drawer(&dst, src.config.sources[0].clone(), 200);
        assert_eq!(sent.config.sources.len(), 1);
        assert!(!sent.deletions.iter().any(|m| m.kind == DeletionKind::Source));
    }

    #[test]
    fn conflito_e_transferencia_entre_tvs() {
        assert_eq!(resolve_drawer_conflict(10, false, 1, 10, 1), ConflictResolution::InSync);
        assert_eq!(resolve_drawer_conflict(11, true, 1, 10, 1), ConflictResolution::PushLocal);
        assert_eq!(
            resolve_drawer_conflict(10, false, 2, 15, 1),
            ConflictResolution::RemoteChangedNeedsConfirmation
        );
        assert_eq!(
            resolve_drawer_conflict(12, true, 2, 15, 1),
            ConflictResolution::RemoteWinsLocalDiscarded
        );
        assert_eq!(
            resolve_drawer_conflict(20, true, 2, 15, 1),
            ConflictResolution::RemoteWinsLocalDiscarded
        );

        let src = DrawerPayload {
            v: 1,
            device_id: "DEV1".into(),
            device_name: "Sala".into(),
            logical_clock: 5,
            updated_at: 200,
            deletions: vec![],
            config: sample_config("Lista A"),
            profiles: vec![DrawerProfile {
                id: "default".into(),
                gid: None,
                name: "Principal".into(),
                child: false,
                ask_pin_on_open: false,
                avatar: None,
                audio: None,
                favorites_cleared: false,
                favorites: vec![DrawerProfileFavorite {
                    source_id: "s1".into(),
                    kind: "live".into(),
                    id: "c1".into(),
                    name: Some("Canal 1".into()),
                }],
            }],
        };
        let dst = DrawerPayload {
            v: 1,
            device_id: "DEV2".into(),
            device_name: "Quarto".into(),
            logical_clock: 2,
            updated_at: 100,
            deletions: vec![],
            config: ConfigExport::new(&[], Preferences::default()),
            profiles: vec![],
        };
        let favs_only = transfer_drawer(
            &dst,
            &src,
            &TransferScope::ProfileFavorites {
                profile_name: "principal".into(),
            },
            300,
        );
        assert!(favs_only.config.sources.is_empty());
        assert_eq!(favs_only.profiles.len(), 1);
        assert_eq!(favs_only.profiles[0].favorites.len(), 1);

        let one_src = send_source_to_drawer(&dst, src.config.sources[0].clone(), 305);
        assert_eq!(one_src.config.sources.len(), 1);
        assert_eq!(one_src.config.sources[0].name, "Lista A");
    }

    #[test]
    fn mede_tempo_argon2id() {
        let t0 = std::time::Instant::now();
        let res = derive_account_keys("usuario_teste", "minha frase secreta muito forte").unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(res.account_id.len(), ACCOUNT_ID_LEN);
        eprintln!(
            "[account bench] argon2id m={ARGON2_M_COST_KIB} KiB t={ARGON2_T_COST} p={ARGON2_P_COST} => {ms:.2} ms"
        );
    }

    #[test]
    fn nfc_e_nfd_na_senha_derivam_mesmas_chaves() {
        let k_nfc = derive_account_keys("Joao", "café nuvem estrela rio").unwrap();
        let k_nfd = derive_account_keys("Joao", "cafe\u{0301} nuvem estrela rio").unwrap();
        assert_eq!(k_nfc.account_id, k_nfd.account_id);
        assert_eq!(*k_nfc.kek, *k_nfd.kek);
        assert_eq!(*k_nfc.write_token, *k_nfd.write_token);

        let rec = derive_recovery_keys(&generate_recovery_code()).unwrap();
        let dek = generate_dek();
        let env = create_account_envelope(&k_nfc, &rec, &dek, &AccountIndex::default()).unwrap();
        let (opened_dek, _) = open_envelope_with_password(&k_nfd, &env).unwrap();
        assert_eq!(*opened_dek, *dek);
    }

    #[test]
    fn recusa_padroes_repetidos_teclado_e_palavra_com_ano() {
        for weak in [
            "abcabcabcabc",
            "ab12ab12ab12",
            "Flamengo2024",
            "Palmeiras2025!",
            "qwertyuiopasdf",
            "corinthians1",
        ] {
            let ev = evaluate_password(weak, Some("usuario"));
            assert!(!ev.accepted, "esperava recusa para {weak}");
        }
        assert!(evaluate_password("M3!xQ9$kL2#pZ", Some("usuario")).accepted);
        assert!(evaluate_password("cafe nuvem estrela rio", Some("usuario")).accepted);
    }

    #[test]
    fn gaveta_de_um_aparelho_nao_abre_como_outro_e_codigo_recuperacao_rotaciona() {
        let k = derive_account_keys("ana", "aurora vento folha rio").unwrap();
        let rec1 = derive_recovery_keys(&generate_recovery_code()).unwrap();
        let rec2 = derive_recovery_keys(&generate_recovery_code()).unwrap();
        let dek = generate_dek();
        let env1 = create_account_envelope(&k, &rec1, &dek, &AccountIndex::default()).unwrap();

        let payload = DrawerPayload {
            v: 1,
            device_id: "DEV_A".into(),
            device_name: "Sala".into(),
            logical_clock: 1,
            updated_at: 100,
            config: sample_config("Lista"),
            profiles: vec![],
            deletions: vec![],
        };
        let blob_a = seal_drawer(&dek, "DEV_A", &payload).unwrap();
        assert!(open_drawer(&dek, "DEV_A", &blob_a).is_ok());
        assert_eq!(open_drawer(&dek, "DEV_B", &blob_a).err(), Some(AccountError::DecryptFailed));

        let env2 = rewrap_envelope_recovery(&env1, &dek, &rec2).unwrap();
        assert_eq!(open_envelope_with_recovery(&rec1, &env2).err(), Some(AccountError::DecryptFailed));
        let (opened_dek, _) = open_envelope_with_recovery(&rec2, &env2).unwrap();
        assert_eq!(*opened_dek, *dek);
    }
}
