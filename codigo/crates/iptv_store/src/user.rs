//! Dados do usuário: perfis, favoritos, progresso e controle parental (PIN).

use iptv_core::model::{CategoryKind, Channel};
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
}

/// Posição de reprodução salva.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub position_secs: i64,
    pub duration_secs: Option<i64>,
    pub updated_at: i64,
}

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
    // ----------------------------------------------------------------- perfis

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let mut st = self
            .conn
            .prepare("SELECT id, name FROM profiles ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_profile(&mut self, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Invalid("nome de perfil vazio".into()));
        }
        self.conn.execute(
            "INSERT INTO profiles (name, created_at) VALUES (?1, ?2)",
            params![name, now_unix()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Remove um perfil (com favoritos e progresso). O último perfil não pode ser removido.
    pub fn remove_profile(&mut self, id: i64) -> Result<()> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get(0))?;
        if n <= 1 {
            return Err(StoreError::Invalid(
                "não é possível remover o último perfil".into(),
            ));
        }
        self.conn
            .execute("DELETE FROM profiles WHERE id = ?1", [id])?;
        Ok(())
    }

    // --------------------------------------------------------------- favoritos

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
        let alt: Option<String> = if kind == CategoryKind::Live {
            self.conn
                .query_row(
                    "SELECT tvg_id FROM channels
                     WHERE source_id = ?1 AND id = ?2
                       AND generation = (SELECT generation FROM sources WHERE id = ?1)",
                    params![source_id, item_key],
                    |r| r.get(0),
                )
                .optional()?
                .flatten()
                .filter(|t: &String| !t.is_empty())
        } else {
            None
        };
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
        Ok(self.conn.execute(
            "DELETE FROM favorites WHERE profile_id = ?1 AND source_id = ?2 AND kind = ?3 AND item_key = ?4",
            params![profile_id, source_id, cat_kind_str(kind), item_key],
        )? > 0)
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

    pub fn clear_preferences(&mut self, profile_id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM preferences WHERE profile_id = ?1",
            [profile_id],
        )?;
        Ok(())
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
        Ok(())
    }

    /// Confere o PIN (comparação em tempo constante). Sem PIN configurado, devolve `false`.
    pub fn verify_pin(&self, pin: &str) -> Result<bool> {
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
        Ok(ct_eq(&derive(pin, &salt, iterations), &hash))
    }

    /// Remove o PIN (exige o atual) e desbloqueia todas as categorias.
    pub fn clear_pin(&mut self, pin: &str) -> Result<()> {
        if !self.verify_pin(pin)? {
            return Err(StoreError::WrongPin);
        }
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
}
