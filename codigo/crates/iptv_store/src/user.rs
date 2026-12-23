// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Dados do usuário: perfis, favoritos, progresso e controle parental (PIN).

use iptv_core::model::{CategoryKind, Channel};
use iptv_core::access::{CategoryGrant, ChildPolicy};
use iptv_core::favorites::FavoriteFolders;
use iptv_core::favorites::{favorite_key, FavoriteKey};
use iptv_core::model::SourceKind;
use rand::Rng;
use rusqlite::{params, OptionalExtension};
use sha2::Sha256;

use crate::catalog::{channel_from_row, CHANNEL_COLS};
use crate::error::{Result, StoreError};
use crate::{cat_kind_str, now_unix, Store};

/// Perfil criado pela migração 2.
pub const DEFAULT_PROFILE_ID: i64 = 1;

/// Iterações do PBKDF2-HMAC-SHA256 (mínimo exigido pelo plano: 100 000).
const PIN_ITERATIONS: u32 = 120_000;
const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub avatar: Option<iptv_core::avatar::Avatar>,
}

/// Posição de reprodução salva.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub position_secs: i64,
    pub duration_secs: Option<i64>,
    pub updated_at: i64,
}

/// Item, posição, duração e data de um progresso removido.
pub type HistoryProgressRow = (String, i64, Option<i64>, i64);

fn derive(pin: &str, salt: &[u8], iterations: u32) -> [u8; HASH_LEN] {
    let mut out = [0u8; HASH_LEN];
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.as_bytes(), salt, iterations, &mut out);
    out
}

/// Comparação em tempo constante.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Store {
    pub fn source_selection(&self) -> Result<iptv_core::source_selection::SourceSelection> {
        self.get_setting("source_selection")?.map(|s| serde_json::from_str(&s).map_err(Into::into)).unwrap_or_else(|| Ok(Default::default()))
    }

    pub fn save_source_selection(&mut self, selection: &iptv_core::source_selection::SourceSelection) -> Result<()> {
        self.set_setting("source_selection", &serde_json::to_string(selection)?)
    }
    // ----------------------------------------------------------------- perfis

    fn child_policy_key(id: i64) -> String { format!("profile.child.{id}") }

    fn favorite_folders_key(id: i64) -> String { format!("profile.folders.{id}") }

    fn audio_key(id: i64) -> String { format!("profile.audio.{id}") }
    const AUDIO_MIGRATED_KEY: &'static str = "audio.migrated";

    fn profile_exists(&self, id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM profiles WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some())
    }

    /// Indica se a migração única da preferência de áudio do localStorage já foi concluída.
    pub fn audio_migrated(&self) -> Result<bool> {
        Ok(self.get_setting(Self::AUDIO_MIGRATED_KEY)?.as_deref() == Some("1"))
    }

    /// Áudio do perfil (normalização, equalizador, amplificador); sem registro = padrão desligado.
    /// Dado guardado ilegível volta ao padrão (preferência de apresentação, nunca bloqueia o app).
    pub fn audio_prefs(&self, id: i64) -> Result<iptv_core::audio::AudioPrefs> {
        if !self.profile_exists(id)? { return Err(StoreError::NotFound(format!("perfil {id}"))); }
        Ok(self.get_setting(&Self::audio_key(id))?
            .and_then(|value| serde_json::from_str(&value).ok())
            .unwrap_or_default())
    }

    /// Guarda o áudio do perfil; o valor neutro apaga o registro (perfil sem registro = padrão).
    pub fn set_audio_prefs(&mut self, id: i64, prefs: &iptv_core::audio::AudioPrefs) -> Result<()> {
        if !self.profile_exists(id)? { return Err(StoreError::NotFound(format!("perfil {id}"))); }
        if prefs.is_neutral() {
            self.conn.execute("DELETE FROM settings WHERE key = ?1", [Self::audio_key(id)])?;
            return Ok(());
        }
        self.set_setting(&Self::audio_key(id), &serde_json::to_string(prefs)?)
    }

    /// Áudio dos perfis com escolha não neutra (nome, valores), para exportar a configuração.
    pub fn audio_prefs_by_profile(&self) -> Result<Vec<(String, iptv_core::audio::AudioPrefs)>> {
        let mut out = Vec::new();
        for p in self.profiles()? {
            let prefs = self.audio_prefs(p.id)?;
            if !prefs.is_neutral() {
                out.push((p.name, prefs));
            }
        }
        Ok(out)
    }

    /// Migração única do mapa antigo da web (id do perfil -> valores): se a marca `audio.migrated` já
    /// estiver gravada, não faz nada; caso contrário só preenche perfil existente sem registro e
    /// grava a marca na mesma transação. Devolve quantos perfis receberam a preferência.
    pub fn migrate_audio_prefs(&mut self, legacy: &[(String, iptv_core::audio::AudioPrefs)]) -> Result<u32> {
        if self.audio_migrated()? { return Ok(0); }
        let tx = self.conn.transaction()?;
        let mut done = 0;
        for (key, prefs) in legacy {
            if prefs.is_neutral() { continue; }
            let Ok(id) = key.parse::<i64>() else { continue };
            let exists = tx.query_row("SELECT 1 FROM profiles WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some();
            if !exists { continue; }
            let audio_key = Self::audio_key(id);
            let has_audio = tx.query_row("SELECT 1 FROM settings WHERE key = ?1", [&audio_key], |_| Ok(())).optional()?.is_some();
            if has_audio { continue; }
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![audio_key, serde_json::to_string(prefs)?],
            )?;
            done += 1;
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, '1') ON CONFLICT(key) DO UPDATE SET value = '1'",
            [Self::AUDIO_MIGRATED_KEY],
        )?;
        tx.commit()?;
        Ok(done)
    }

    pub fn favorite_folders(&self, id: i64) -> Result<FavoriteFolders> {
        if !self.profiles()?.iter().any(|p| p.id == id) { return Err(StoreError::NotFound(format!("perfil {id}"))); }
        self.get_setting(&Self::favorite_folders_key(id))?
            .map(|value| serde_json::from_str(&value).map_err(StoreError::from))
            .unwrap_or_else(|| Ok(FavoriteFolders::default()))
    }

    pub fn save_favorite_folders(&mut self, id: i64, folders: &FavoriteFolders) -> Result<()> {
        if !self.profiles()?.iter().any(|p| p.id == id) { return Err(StoreError::NotFound(format!("perfil {id}"))); }
        self.set_setting(&Self::favorite_folders_key(id), &serde_json::to_string(folders)?)
    }

    pub fn favorite_folder_item_key(source_id: &str, kind: CategoryKind, item_id: &str) -> Result<String> {
        Ok(serde_json::to_string(&(source_id, cat_kind_str(kind), item_id))?)
    }

    pub fn set_favorites_batch(&mut self, profile_id: i64, items: &[(String, CategoryKind, String)], on: bool) -> Result<()> {
        let mut folders = self.favorite_folders(profile_id)?;
        let mut stable = Vec::with_capacity(items.len());
        if on {
            for (source, kind, id) in items {
                stable.push(self.favorite_stable_key(source, *kind, id)?.map(|key| serde_json::to_string(&key).map(|s| format!("stable:{s}"))).transpose()?);
            }
        }
        if !on {
            for (source, kind, id) in items { folders.remove_everywhere(&Self::favorite_folder_item_key(source, *kind, id)?); }
        }
        let serialized = serde_json::to_string(&folders)?;
        let tx = self.conn.transaction()?;
        for (index, (source, kind, id)) in items.iter().enumerate() {
            if on {
                let alt = &stable[index];
                tx.execute("INSERT OR IGNORE INTO favorites (profile_id, source_id, kind, item_key, alt_key, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![profile_id, source, cat_kind_str(*kind), id, alt, now_unix()])?;
            } else {
                tx.execute("DELETE FROM favorites WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4", params![profile_id, source, cat_kind_str(*kind), id])?;
            }
        }
        if !on { tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![Self::favorite_folders_key(profile_id), serialized])?; }
        tx.commit()?;
        Ok(())
    }

    /// Retorna a política persistida. Dados inválidos causam erro, sem liberar acesso.
    pub fn child_policy(&self, id: i64) -> Result<ChildPolicy> {
        if !self.profiles()?.iter().any(|p| p.id == id) {
            return Err(StoreError::NotFound(format!("perfil {id}")));
        }
        self.get_setting(&Self::child_policy_key(id))?
            .map(|value| serde_json::from_str(&value).map_err(StoreError::from))
            .unwrap_or_else(|| Ok(ChildPolicy::default()))
    }

    /// A edição de uma política infantil exige o PIN parental quando configurado.
    pub fn set_child_policy(&mut self, id: i64, policy: &ChildPolicy, pin: &str) -> Result<()> {
        if self.has_pin()? && !self.verify_pin(pin)? {
            return Err(StoreError::WrongPin);
        }
        if !self.profiles()?.iter().any(|p| p.id == id) {
            return Err(StoreError::NotFound(format!("perfil {id}")));
        }
        if policy.allowed.iter().any(|g: &CategoryGrant| g.source_id.is_empty() || g.category_id.is_empty()) {
            return Err(StoreError::Invalid("categoria inválida".into()));
        }
        self.set_setting(&Self::child_policy_key(id), &serde_json::to_string(policy)?)
    }

    /// Restringe o perfil ao modo infantil sem nunca afrouxar (`true -> false` é impossível aqui).
    pub fn restrict_profile_to_child(&mut self, id: i64) -> Result<()> {
        let mut policy = self.child_policy(id)?;
        if !policy.child {
            policy.child = true;
            self.set_setting(&Self::child_policy_key(id), &serde_json::to_string(&policy)?)?;
        }
        Ok(())
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let mut st = self
            .conn
            .prepare("SELECT id, name FROM profiles ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
                avatar: None,
            })
        })?;
        let mut profiles = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for profile in &mut profiles {
            profile.avatar = self.get_setting(&format!("profile.avatar.{}", profile.id))?
                .and_then(|value| serde_json::from_str::<iptv_core::avatar::Avatar>(&value).ok())
                .filter(|avatar| avatar.valid()).or(Some(iptv_core::avatar::Avatar::default_profile()));
        }
        Ok(profiles)
    }

    pub fn set_profile_avatar(&mut self, id: i64, avatar: &iptv_core::avatar::Avatar) -> Result<()> {
        if !avatar.valid() { return Err(StoreError::Invalid("avatar inválido".into())); }
        if !self.profiles()?.iter().any(|p| p.id == id) { return Err(StoreError::NotFound(format!("perfil {id}"))); }
        self.set_setting(&format!("profile.avatar.{id}"), &serde_json::to_string(avatar)?)
    }

    pub fn add_profile(&mut self, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Invalid("nome de perfil vazio".into()));
        }
        let used: Vec<u8> = self.profiles()?.iter().filter_map(|p| p.avatar.as_ref().map(|a| a.gallery)).collect();
        let gallery = (0..iptv_core::avatar::Avatar::GALLERY_SIZE).find(|n| !used.contains(n)).unwrap_or(0);
        let avatar = serde_json::to_string(&iptv_core::avatar::Avatar { gallery, tmdb_path: None })?;
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO profiles (name, created_at) VALUES (?1, ?2)", params![name, now_unix()])?;
        let id = tx.last_insert_rowid();
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", params![format!("profile.avatar.{id}"), avatar])?;
        tx.commit()?;
        Ok(id)
    }

    pub fn rename_profile(&mut self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() { return Err(StoreError::Invalid("nome de perfil vazio".into())); }
        if self.conn.execute("UPDATE profiles SET name = ?1 WHERE id = ?2", params![name, id])? == 0 {
            return Err(StoreError::NotFound(format!("perfil {id}")));
        }
        Ok(())
    }

    /// Remove um perfil (com favoritos e progresso). O último perfil não pode ser removido.
    pub fn remove_profile(&mut self, id: i64) -> Result<()> {
        if self.has_profile_pin(id)? { return Err(StoreError::WrongPin); }
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get(0))?;
        if n <= 1 {
            return Err(StoreError::Invalid(
                "não é possível remover o último perfil".into(),
            ));
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM profiles WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [format!("profile.avatar.{id}")])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::child_policy_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::favorite_folders_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::audio_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::profile_gid_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::recording_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::profile_pin_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::profile_pin_throttle_key(id)])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [format!("profile.parent_throttle.{id}")])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::recommendation_cleared_at_key(id)])?;
        tx.commit()?;
        Ok(())
    }

    /// Exclusão pedida pela conta e confirmada na TV (com o PIN do perfil principal): vale mesmo que o perfil
    /// tenha PIN próprio.
    pub fn remove_profile_confirmed(&mut self, id: i64) -> Result<()> {
        if self.profiles()?.len() <= 1 {
            return Err(StoreError::Invalid("não é possível remover o último perfil".into()));
        }
        self.conn.execute("DELETE FROM settings WHERE key = ?1", [Self::profile_pin_key(id)])?;
        self.remove_profile(id)
    }

    fn profile_gid_key(id: i64) -> String { format!("profile.gid.{id}") }

    /// Identidade estável do perfil entre aparelhos: gerada na primeira leitura.
    pub fn profile_gid(&mut self, id: i64, fresh: &str) -> Result<String> {
        if let Some(gid) = self.get_setting(&Self::profile_gid_key(id))? {
            return Ok(gid);
        }
        self.set_setting(&Self::profile_gid_key(id), fresh)?;
        Ok(fresh.to_string())
    }

    pub fn set_profile_gid(&mut self, id: i64, gid: &str) -> Result<()> {
        self.set_setting(&Self::profile_gid_key(id), gid)
    }

    /// Passa os registros com arquivo para outro perfil, antes de apagar o dono.
    pub fn move_recordings(&mut self, from: i64, to: i64) -> Result<()> {
        self.conn.execute("UPDATE recordings SET profile_id = ?2 WHERE profile_id = ?1 AND file_path <> ''", [from, to])?;
        Ok(())
    }

    fn profile_pin_key(id: i64) -> String { format!("profile.pin.{id}") }
    fn profile_pin_throttle_key(id: i64) -> String { format!("profile.pin_throttle.{id}") }

    /// PINs de perfil são independentes do PIN parental e de outros perfis.
    pub fn has_profile_pin(&self, id: i64) -> Result<bool> {
        if !self.profiles()?.iter().any(|p| p.id == id) { return Err(StoreError::NotFound(format!("perfil {id}"))); }
        Ok(self.get_setting(&Self::profile_pin_key(id))?.is_some())
    }

    /// O PIN parental administra qualquer perfil; o titular pode trocar o seu próprio PIN.
    pub fn set_profile_pin(&mut self, id: i64, current_id: i64, auth: &str, new: &str, ask_on_open: bool) -> Result<()> {
        let exists = self.has_profile_pin(id)?;
        if !new.is_empty() { Self::validate_pin(new)?; }
        if !exists && !new.is_empty() && !self.has_pin()? { return Err(StoreError::NoPin); }
        let own = id == current_id && exists && self.verify_profile_pin(id, auth)?;
        let parental = !own && self.has_pin()? && if exists { self.verify_parental_for_profile(id, auth)? } else { self.verify_pin(auth)? };
        if !parental && !own { return Err(StoreError::WrongPin); }
        let key = Self::profile_pin_key(id);
        let throttle = Self::profile_pin_throttle_key(id);
        let tx = self.conn.transaction()?;
        if new.is_empty() {
            tx.execute("DELETE FROM settings WHERE key = ?1", [&key])?;
        } else {
            let mut salt = [0u8; SALT_LEN];
            rand::rng().fill_bytes(&mut salt);
            let hash = derive(new, &salt, PIN_ITERATIONS);
            let value = serde_json::json!({"salt": salt, "hash": hash, "iterations": PIN_ITERATIONS, "ask_on_open": ask_on_open}).to_string();
            tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
        }
        tx.execute("DELETE FROM settings WHERE key = ?1", [&throttle])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [format!("profile.parent_throttle.{id}")])?;
        tx.execute("DELETE FROM settings WHERE key = ?1", [Self::recommendation_cleared_at_key(id)])?;
        tx.commit()?;
        Ok(())
    }

    pub fn profile_pin_on_open(&self, id: i64) -> Result<bool> {
        let Some(value) = self.get_setting(&Self::profile_pin_key(id))? else { return Ok(false) };
        let value: serde_json::Value = serde_json::from_str(&value)?;
        Ok(value.get("ask_on_open").and_then(|v| v.as_bool()).unwrap_or(true))
    }

    /// A tentativa de recuperação não consome o limite global do PIN parental.
    pub fn verify_parental_for_profile(&self, id: i64, pin: &str) -> Result<bool> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let key = format!("profile.parent_throttle.{id}");
        let state: Option<String> = tx.query_row("SELECT value FROM settings WHERE key = ?1", [&key], |r| r.get(0)).optional()?;
        let mut throttle: iptv_core::pin_throttle::PinThrottle = state.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default();
        let now = now_unix();
        if !throttle.allowed(now) { return Ok(false); }
        let row: Option<(Vec<u8>, Vec<u8>, u32)> = tx.query_row("SELECT salt, hash, iterations FROM parental WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let ok = row.is_some_and(|(salt, hash, iterations)| ct_eq(&derive(pin, &salt, iterations), &hash));
        throttle.record(now, ok);
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, serde_json::to_string(&throttle)?])?;
        tx.commit()?;
        Ok(ok)
    }

    pub fn profile_pin_wait_seconds(&self, id: i64) -> Result<u64> {
        let remaining = |key: &str| -> Result<u64> {
            let state: Option<iptv_core::pin_throttle::PinThrottle> = self.get_setting(key)?.map(|s| serde_json::from_str(&s)).transpose()?;
            Ok(state.map_or(0, |s| s.blocked_until.saturating_sub(now_unix()).max(0) as u64))
        };
        Ok(remaining(&Self::profile_pin_throttle_key(id))?.max(remaining(&format!("profile.parent_throttle.{id}"))?).max(remaining("pin_throttle")?))
    }

    pub fn verify_profile_pin(&self, id: i64, pin: &str) -> Result<bool> {
        self.verify_profile_pin_at(id, pin, now_unix())
    }

    pub fn verify_profile_pin_at(&self, id: i64, pin: &str, now: i64) -> Result<bool> {
        if !self.has_profile_pin(id)? { return Ok(false); }
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let key = Self::profile_pin_throttle_key(id);
        let state: Option<String> = tx.query_row("SELECT value FROM settings WHERE key = ?1", [&key], |r| r.get(0)).optional()?;
        let mut throttle: iptv_core::pin_throttle::PinThrottle = state.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default();
        if !throttle.allowed(now) { return Ok(false); }
        let value: String = tx.query_row("SELECT value FROM settings WHERE key = ?1", [Self::profile_pin_key(id)], |r| r.get(0))?;
        let value: serde_json::Value = serde_json::from_str(&value)?;
        let salt: Vec<u8> = serde_json::from_value(value["salt"].clone())?;
        let hash: Vec<u8> = serde_json::from_value(value["hash"].clone())?;
        let iterations: u32 = serde_json::from_value(value["iterations"].clone())?;
        if salt.len() != SALT_LEN || hash.len() != HASH_LEN || !(PIN_ITERATIONS..=1_000_000).contains(&iterations) { return Err(StoreError::Invalid("PIN de perfil inválido".into())); }
        let ok = ct_eq(&derive(pin, &salt, iterations), &hash);
        throttle.record(now, ok);
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, serde_json::to_string(&throttle)?])?;
        tx.commit()?;
        Ok(ok)
    }

    // --------------------------------------------------------------- favoritos

    pub fn favorite_stable_key(&self, source_id: &str, kind: CategoryKind, item_id: &str) -> Result<Option<FavoriteKey>> {
        let Some(source) = self.source(source_id)? else { return Ok(None) };
        let provider = source.kind == SourceKind::Xtream;
        let categories: std::collections::HashMap<String, String> = {
            let mut st = self.conn.prepare("SELECT id, name FROM categories WHERE source_id = ?1 AND kind = ?2")?;
            let rows = st.query_map(params![source_id, cat_kind_str(kind)], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let group = |id: Option<&str>| id.map(|id| categories.get(id).cloned().unwrap_or_else(|| id.to_string()));
        Ok(match kind {
            CategoryKind::Live => self.channel(source_id, item_id)?.and_then(|c| {
                let id = if provider { Some(c.id.as_str()) } else { c.tvg_id.as_deref() };
                let category = group(c.category_id.as_deref());
                favorite_key(source_id, kind, id, &c.name, c.group.as_deref().or(category.as_deref()))
            }),
            CategoryKind::Vod => self.vod(source_id, item_id)?.and_then(|v| {
                favorite_key(source_id, kind, provider.then_some(v.id.as_str()), &v.title, group(v.category_id.as_deref()).as_deref())
            }),
            CategoryKind::Series => self.series(source_id, item_id)?.and_then(|s| {
                favorite_key(source_id, kind, provider.then_some(s.id.as_str()), &s.title, group(s.category_id.as_deref()).as_deref())
            }),
        })
    }

    /// Marca um item como favorito do perfil. `item_key` é a chave natural (`Channel::id`,
    /// `Vod::id`, `Series::id`). Para canais, o `tvg_id` atual é guardado como chave alternativa
    /// e permite re-vincular o favorito se o `id` mudar numa atualização.
    pub fn add_favorite(
        &mut self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
    ) -> Result<()> {
        let alt = self.favorite_stable_key(source_id, kind, item_key)?.map(|key| serde_json::to_string(&key).map(|s| format!("stable:{s}"))).transpose()?;
        self.conn.execute(
            "INSERT INTO favorites (profile_id, source_id, kind, item_key, alt_key, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(profile_id, source_id, kind, item_key) DO NOTHING",
            params![
                profile_id,
                source_id,
                cat_kind_str(kind),
                item_key,
                alt,
                now_unix()
            ],
        )?;
        Ok(())
    }

    pub fn remove_favorite(
        &mut self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
    ) -> Result<bool> {
        let mut folders = self.favorite_folders(profile_id)?;
        folders.remove_everywhere(&Self::favorite_folder_item_key(source_id, kind, item_key)?);
        let serialized = serde_json::to_string(&folders)?;
        let tx = self.conn.transaction()?;
        let removed = tx.execute(
            "DELETE FROM favorites WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4",
            params![profile_id, source_id, cat_kind_str(kind), item_key],
        )? > 0;
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![Self::favorite_folders_key(profile_id), serialized])?;
        tx.commit()?;
        Ok(removed)
    }

    pub fn is_favorite(
        &self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
    ) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM favorites
             WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4)",
            params![profile_id, source_id, cat_kind_str(kind), item_key],
            |r| r.get(0),
        )?)
    }

    /// Chaves favoritas do perfil (mais recentes primeiro).
    pub fn favorite_keys(
        &self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
    ) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT item_key FROM favorites
             WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3
             ORDER BY added_at DESC, item_key",
        )?;
        let rows = st.query_map(params![profile_id, source_id, cat_kind_str(kind)], |r| {
            r.get(0)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Lista todos os favoritos de um perfil `(source_id, kind_str, item_key)`.
    pub fn list_profile_favorites(&self, profile_id: i64) -> Result<Vec<(String, String, String)>> {
        let mut st = self.conn.prepare(
            "SELECT source_id, kind, item_key FROM favorites
             WHERE profile_id = ?1
             ORDER BY added_at DESC, item_key",
        )?;
        let rows = st.query_map(params![profile_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Substitui os favoritos de um perfil pela lista sincronizada (conta zero-conhecimento).
    pub fn replace_profile_favorites(
        &mut self,
        profile_id: i64,
        items: &[(String, CategoryKind, String)],
    ) -> Result<()> {
        let mut folders = self.favorite_folders(profile_id)?;
        let keep: std::collections::HashSet<String> = items
            .iter()
            .filter_map(|(s, k, id)| Self::favorite_folder_item_key(s, *k, id).ok())
            .collect();
        let folder_list = folders.list().to_vec();
        for f in folder_list {
            let rm: Vec<String> = f.items.into_iter().filter(|k| !keep.contains(k)).collect();
            if !rm.is_empty() {
                let _ = folders.remove(&f.id, &rm);
            }
        }
        let serialized_folders = serde_json::to_string(&folders)?;
        let mut stables = Vec::with_capacity(items.len());
        for (source, kind, id) in items {
            stables.push(
                self.favorite_stable_key(source, *kind, id)?
                    .map(|k| serde_json::to_string(&k).map(|s| format!("stable:{s}")))
                    .transpose()?,
            );
        }
        let now = now_unix();
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM favorites WHERE profile_id = ?1", params![profile_id])?;
        for (idx, (source, kind, id)) in items.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO favorites (profile_id, source_id, kind, item_key, alt_key, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![profile_id, source, cat_kind_str(*kind), id, &stables[idx], now],
            )?;
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![Self::favorite_folders_key(profile_id), serialized_folders],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Canais favoritos do perfil que existem na geração atual (itens sumidos ficam de fora,
    /// mas o favorito é mantido caso voltem).
    pub fn favorite_channels(&self, profile_id: i64, source_id: &str) -> Result<Vec<Channel>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {CHANNEL_COLS}
             FROM favorites f
             JOIN channels ch ON ch.source_id = f.source_id AND ch.id = f.item_key
             WHERE f.profile_id = ?1 AND f.source_id = ?2 AND f.kind = 'live'
               AND ch.generation = (SELECT generation FROM sources WHERE id = ?2)
             ORDER BY f.added_at DESC, ch.position"
        ))?;
        let rows = st.query_map(params![profile_id, source_id], channel_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Registra voto local (-1, 0 ou 1); zero remove o voto.
    pub fn set_preference(
        &mut self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
        vote: i8,
    ) -> Result<()> {
        if kind == CategoryKind::Live || !(-1..=1).contains(&vote) {
            return Err(StoreError::Invalid("preferência inválida".into()));
        }
        if vote == 0 {
            self.conn.execute("DELETE FROM preferences WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4", params![profile_id, source_id, cat_kind_str(kind), item_key])?;
        } else {
            self.conn.execute("INSERT INTO preferences (profile_id, source_id, kind, item_key, vote, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(profile_id, source_id, kind, item_key) DO UPDATE SET vote = excluded.vote, updated_at = excluded.updated_at", params![profile_id, source_id, cat_kind_str(kind), item_key, vote, now_unix()])?;
        }
        Ok(())
    }

    pub fn preference(
        &self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
    ) -> Result<i8> {
        Ok(self.conn.query_row("SELECT vote FROM preferences WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4", params![profile_id, source_id, cat_kind_str(kind), item_key], |r| r.get(0)).optional()?.unwrap_or(0))
    }

    fn recommendation_cleared_at_key(profile_id: i64) -> String {
        format!("profile.rec_cleared_at.{profile_id}")
    }

    pub fn recommendation_cleared_at(&self, profile_id: i64) -> Result<i64> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [Self::recommendation_cleared_at_key(profile_id)],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0))
    }

    pub fn clear_preferences(&mut self, profile_id: i64) -> Result<()> {
        self.clear_preferences_at(profile_id, now_unix())
    }

    pub fn clear_preferences_at(&mut self, profile_id: i64, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM preferences WHERE profile_id = ?1",
            [profile_id],
        )?;
        tx.execute("DELETE FROM recommendation_history WHERE profile_id = ?1", [profile_id])?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![Self::recommendation_cleared_at_key(profile_id), now.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Marca ou desmarca um título no histórico de recomendações sem gravar progresso.
    pub fn set_recommendation_watched(
        &mut self,
        profile: i64,
        source: &str,
        kind: &str,
        id: &str,
        watched: bool,
        now: i64,
    ) -> Result<()> {
        if watched {
            let cleared_at = self.recommendation_cleared_at(profile)?;
            let at = now.max(cleared_at.saturating_add(1));
            self.conn.execute(
                "INSERT INTO recommendation_history (profile_id, source_id, kind, item_key, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(profile_id, source_id, kind, item_key)
                 DO UPDATE SET updated_at = excluded.updated_at",
                params![profile, source, kind, id, at],
            )?;
            if kind == "episode" {
                // Paridade wasm: marcar um episódio tira o seu progresso parcial de "continuar assistindo".
                self.conn.execute(
                    "DELETE FROM progress WHERE profile_id = ?1 AND source_id = ?2 AND kind = 'series' AND item_key = ?3",
                    params![profile, source, id],
                )?;
            }
        } else {
            self.conn.execute(
                "DELETE FROM recommendation_history
                 WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4",
                params![profile, source, kind, id],
            )?;
        }
        Ok(())
    }

    pub fn recommendation_watched_at(&self, profile: i64, source: &str, kind: &str, id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT updated_at FROM recommendation_history
                 WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4",
                params![profile, source, kind, id],
                |r| r.get(0),
            )
            .optional()?)
    }

    // --------------------------------------------------------------- progresso

    pub fn set_progress(
        &mut self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
        position_secs: i64,
        duration_secs: Option<i64>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO progress (profile_id, source_id, kind, item_key, position_secs, duration_secs, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(profile_id, source_id, kind, item_key) DO UPDATE SET
               position_secs = excluded.position_secs,
               duration_secs = excluded.duration_secs,
               updated_at = excluded.updated_at",
            params![
                profile_id,
                source_id,
                cat_kind_str(kind),
                item_key,
                position_secs,
                duration_secs,
                now_unix()
            ],
        )?;
        Ok(())
    }

    pub fn get_progress(
        &self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
    ) -> Result<Option<Progress>> {
        Ok(self
            .conn
            .query_row(
                "SELECT position_secs, duration_secs, updated_at FROM progress
                 WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4",
                params![profile_id, source_id, cat_kind_str(kind), item_key],
                |r| {
                    Ok(Progress {
                        position_secs: r.get(0)?,
                        duration_secs: r.get(1)?,
                        updated_at: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn clear_progress(
        &mut self,
        profile_id: i64,
        source_id: &str,
        kind: CategoryKind,
        item_key: &str,
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM progress WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4",
            params![profile_id, source_id, cat_kind_str(kind), item_key],
        )?;
        Ok(())
    }

    /// Remove histórico de reprodução e canais do perfil em uma transação.
    pub fn clear_profile_history(&mut self, profile_id: i64, last_key: &str, recent_key: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM progress WHERE profile_id = ?1", [profile_id])?;
        tx.execute("DELETE FROM recommendation_history WHERE profile_id = ?1", [profile_id])?;
        tx.execute("DELETE FROM settings WHERE key IN (?1, ?2)", params![last_key, recent_key])?;
        tx.commit()?;
        Ok(())
    }

    pub fn take_recent_live(&mut self, last_key: &str, recent_key: &str, item: &str) -> Result<Option<(usize, bool)>> {
        let tx = self.conn.transaction()?;
        let list: Option<String> = tx.query_row("SELECT value FROM settings WHERE key=?1", [recent_key], |r| r.get(0)).optional()?;
        let Some(list) = list else { return Ok(None); };
        let mut items: Vec<&str> = list.lines().filter(|s| !s.is_empty()).collect();
        let Some(index) = items.iter().position(|s| *s == item) else { return Ok(None); };
        items.remove(index);
        let last: Option<String> = tx.query_row("SELECT value FROM settings WHERE key=?1", [last_key], |r| r.get(0)).optional()?;
        let was_last = last.as_deref() == Some(item);
        tx.execute("UPDATE settings SET value=?2 WHERE key=?1", params![recent_key, items.join("\n")])?;
        if was_last { tx.execute("DELETE FROM settings WHERE key=?1", [last_key])?; }
        tx.commit()?;
        Ok(Some((index, was_last)))
    }

    pub fn restore_recent_live(&mut self, last_key: &str, recent_key: &str, item: &str, index: usize, was_last: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        let list: String = tx.query_row("SELECT value FROM settings WHERE key=?1", [recent_key], |r| r.get(0)).optional()?.unwrap_or_default();
        let mut items: Vec<&str> = list.lines().filter(|s| !s.is_empty()).collect();
        if !items.contains(&item) { items.insert(index.min(items.len()), item); }
        items.truncate(20);
        tx.execute("INSERT INTO settings (key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![recent_key, items.join("\n")])?;
        if was_last { tx.execute("INSERT INTO settings (key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE settings.value=''", params![last_key, item])?; }
        tx.commit()?;
        Ok(())
    }

    pub fn take_finished(&mut self, profile: i64, source: &str, kind: CategoryKind, id: &str, series: bool) -> Result<Vec<HistoryProgressRow>> {
        let tx = self.conn.transaction()?;
        let rows = {
            let sql = if series {
                "SELECT p.item_key, p.position_secs, p.duration_secs, p.updated_at FROM progress p JOIN episodes e ON e.source_id=p.source_id AND e.id=p.item_key JOIN sources s ON s.id=e.source_id AND s.generation=e.generation WHERE p.profile_id=?1 AND p.source_id=?2 AND p.kind=?3 AND e.series_id=?4 AND p.duration_secs > 0 AND p.position_secs * 100 >= p.duration_secs * 95"
            } else {
                "SELECT p.item_key, p.position_secs, p.duration_secs, p.updated_at FROM progress p WHERE p.profile_id=?1 AND p.source_id=?2 AND p.kind=?3 AND p.item_key=?4 AND p.duration_secs > 0 AND p.position_secs * 100 >= p.duration_secs * 95"
            };
            let mut stmt = tx.prepare(sql)?;
            let mapped = stmt.query_map(params![profile, source, cat_kind_str(kind), id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (key, _, _, _) in &rows {
            tx.execute("DELETE FROM progress WHERE profile_id=?1 AND source_id=?2 AND kind=?3 AND item_key=?4", params![profile, source, cat_kind_str(kind), key])?;
        }
        tx.commit()?;
        Ok(rows)
    }

    pub fn take_progress(&mut self, profile: i64, source: &str, kind: CategoryKind, id: &str) -> Result<Vec<HistoryProgressRow>> {
        let tx = self.conn.transaction()?;
        let row = tx.query_row("SELECT item_key, position_secs, duration_secs, updated_at FROM progress WHERE profile_id=?1 AND source_id=?2 AND kind=?3 AND item_key=?4", params![profile, source, cat_kind_str(kind), id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        tx.execute("DELETE FROM progress WHERE profile_id=?1 AND source_id=?2 AND kind=?3 AND item_key=?4", params![profile, source, cat_kind_str(kind), id])?;
        tx.commit()?;
        Ok(row.into_iter().collect())
    }

    pub fn restore_history_rows(&mut self, profile: i64, source: &str, kind: CategoryKind, rows: &[HistoryProgressRow]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (key, pos, dur, at) in rows {
            tx.execute("INSERT OR IGNORE INTO progress (profile_id, source_id, kind, item_key, position_secs, duration_secs, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![profile, source, cat_kind_str(kind), key, pos, dur, at])?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------- controle parental

    fn validate_pin(pin: &str) -> Result<()> {
        if (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) {
            Ok(())
        } else {
            Err(StoreError::InvalidPin)
        }
    }

    pub fn has_pin(&self) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT EXISTS(SELECT 1 FROM parental)", [], |r| r.get(0))?)
    }

    /// Define o PIN pela primeira vez: 4 a 8 dígitos, guardado como PBKDF2-HMAC-SHA256 com
    /// sal aleatório de 16 bytes. Se já houver PIN, use [`Store::change_pin`].
    pub fn set_pin(&mut self, pin: &str) -> Result<()> {
        Self::validate_pin(pin)?;
        if self.has_pin()? {
            return Err(StoreError::Invalid(
                "já existe um PIN; use change_pin".into(),
            ));
        }
        if self.profiles()?.iter().any(|p| self.has_profile_pin(p.id).unwrap_or(true)) {
            return Err(StoreError::Invalid("informe o PIN de todos os perfis protegidos".into()));
        }
        self.store_pin(pin)
    }

    /// Recupera a criação do PIN parental quando há perfis protegidos legados.
    pub fn set_pin_with_profiles(&mut self, pin: &str, proofs: &[(i64, String)]) -> Result<()> {
        Self::validate_pin(pin)?;
        if self.has_pin()? { return Err(StoreError::Invalid("já existe um PIN parental".into())); }
        let protected: Vec<i64> = self.profiles()?.into_iter().filter_map(|p| match self.has_profile_pin(p.id) { Ok(true) => Some(Ok(p.id)), Ok(false) => None, Err(e) => Some(Err(e)) }).collect::<Result<_>>()?;
        if protected.len() != proofs.len() || protected.iter().any(|id| proofs.iter().filter(|(given, _)| given == id).count() != 1) { return Err(StoreError::WrongPin); }
        for id in protected {
            let proof = &proofs.iter().find(|(given, _)| *given == id).unwrap().1;
            if !self.verify_profile_pin(id, proof)? { return Err(StoreError::WrongPin); }
        }
        self.store_pin(pin)
    }

    /// Troca o PIN, exigindo o atual.
    pub fn change_pin(&mut self, current: &str, new: &str) -> Result<()> {
        Self::validate_pin(new)?;
        if !self.verify_pin(current)? {
            return Err(StoreError::WrongPin);
        }
        self.store_pin(new)
    }

    fn store_pin(&mut self, pin: &str) -> Result<()> {
        let mut salt = [0u8; SALT_LEN];
        rand::rng().fill_bytes(&mut salt);
        let hash = derive(pin, &salt, PIN_ITERATIONS);
        self.conn.execute(
            "INSERT INTO parental (id, salt, hash, iterations) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET salt = excluded.salt, hash = excluded.hash,
                                           iterations = excluded.iterations",
            params![salt.as_slice(), hash.as_slice(), PIN_ITERATIONS],
        )?;
        self.conn.execute("DELETE FROM settings WHERE key = 'pin_throttle'", [])?;
        Ok(())
    }

    /// Confere o PIN (comparação em tempo constante). Sem PIN configurado, devolve `false`.
    pub fn verify_pin(&self, pin: &str) -> Result<bool> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
        self.verify_pin_at(pin, now)
    }

    /// Permite teste determinístico do relógio; a transação serializa tentativas simultâneas.
    pub fn verify_pin_at(&self, pin: &str, now: i64) -> Result<bool> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let state: Option<String> = tx.query_row("SELECT value FROM settings WHERE key = 'pin_throttle'", [], |r| r.get(0)).optional()?;
        let mut throttle: iptv_core::pin_throttle::PinThrottle = state.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default();
        if !throttle.allowed(now) { return Ok(false); }
        let row: Option<(Vec<u8>, Vec<u8>, u32)> = self
            .conn
            .query_row(
                "SELECT salt, hash, iterations FROM parental WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((salt, hash, iterations)) = row else {
            return Ok(false);
        };
        let ok = ct_eq(&derive(pin, &salt, iterations), &hash);
        throttle.record(now, ok);
        tx.execute("INSERT INTO settings (key, value) VALUES ('pin_throttle', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [serde_json::to_string(&throttle)?])?;
        tx.commit()?;
        Ok(ok)
    }

    /// Remove o PIN (exige o atual) e desbloqueia todas as categorias.
    pub fn clear_pin(&mut self, pin: &str) -> Result<()> {
        if !self.verify_pin(pin)? {
            return Err(StoreError::WrongPin);
        }
        // Dados inválidos não devem liberar acesso; perfis infantis válidos não exigem PIN.
        for profile in self.profiles()? { self.child_policy(profile.id)?; }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM parental", [])?;
        tx.execute("UPDATE categories SET locked = 0", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Bloqueia uma categoria atrás do PIN (exige que haja um PIN configurado).
    pub fn lock_category(
        &mut self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
    ) -> Result<()> {
        if !self.has_pin()? {
            return Err(StoreError::NoPin);
        }
        self.set_category_locked(source_id, kind, category_id, true)
    }

    /// Remove o bloqueio de uma categoria (exige o PIN).
    pub fn unlock_category(
        &mut self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
        pin: &str,
    ) -> Result<()> {
        if !self.verify_pin(pin)? {
            return Err(StoreError::WrongPin);
        }
        self.set_category_locked(source_id, kind, category_id, false)
    }

    /// Remove o bloqueio sem pedir o PIN de novo: o chamador já provou o PIN na sessão (casco web fino) ou não
    /// há PIN cadastrado (categoria que ficou bloqueada depois de o PIN ser removido).
    pub fn unlock_category_authorized(
        &mut self,
        source_id: &str,
        kind: CategoryKind,
        category_id: &str,
    ) -> Result<()> {
        self.set_category_locked(source_id, kind, category_id, false)
    }
}
