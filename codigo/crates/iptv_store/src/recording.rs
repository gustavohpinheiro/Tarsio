// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Persistência de preferências e metadados de gravações por perfil (migração V18).

use iptv_core::recording::{
    validate_profile_access, validate_recording_ready, RecordingEntry, RecordingPrefs,
    RecordingStatus, RecordingUpdate,
};
use rusqlite::{params, OptionalExtension, Row};

use crate::error::{Result, StoreError};
use crate::{now_unix, Store};

fn recording_from_row(r: &Row<'_>) -> rusqlite::Result<RecordingEntry> {
    let status_str: String = r.get(11)?;
    let status = RecordingStatus::parse(&status_str).unwrap_or(RecordingStatus::Failed);
    let size_i64: i64 = r.get(10)?;
    Ok(RecordingEntry {
        id: r.get(0)?,
        source_id: r.get(2)?,
        channel_id: r.get(3)?,
        channel_name: r.get(4)?,
        program_title: r.get(5)?,
        started_at: r.get(6)?,
        scheduled_end_at: r.get(7)?,
        duration_secs: r.get(8)?,
        file_path: r.get(9)?,
        size_bytes: size_i64.max(0) as u64,
        status,
        format: r.get(12)?,
        error: r.get(13)?,
        created_at: r.get(14)?,
        updated_at: r.get(15)?,
    })
}

const REC_COLS: &str = "id, profile_id, source_id, channel_id, channel_name, program_title, started_at, scheduled_end_at, duration_secs, file_path, size_bytes, status, format, error, created_at, updated_at";

impl Store {
    pub(crate) fn recording_key(id: i64) -> String {
        format!("profile.recording.{id}")
    }

    fn ensure_adult_profile(&self, id: i64) -> Result<()> {
        let policy = self.child_policy(id)?;
        if let Err(msg) = validate_profile_access(policy.child, false) {
            return Err(StoreError::Invalid(msg.into()));
        }
        Ok(())
    }

    /// Preferências de gravação do perfil. Perfil infantil devolve padrão desligado.
    pub fn recording_prefs(&self, id: i64) -> Result<RecordingPrefs> {
        let policy = self.child_policy(id)?;
        if policy.child {
            return Ok(RecordingPrefs::default());
        }
        let parsed = self
            .get_setting(&Self::recording_key(id))?
            .and_then(|v| serde_json::from_str::<RecordingPrefs>(&v).ok())
            .unwrap_or_default()
            .sanitize();
        Ok(parsed)
    }

    /// Guarda preferências de gravação do perfil (recusa perfil infantil e exige aceite antes de ligar).
    pub fn set_recording_prefs(&mut self, id: i64, prefs: &RecordingPrefs) -> Result<()> {
        self.ensure_adult_profile(id)?;
        let current = self.recording_prefs(id)?;
        let mut next = prefs.clone();
        // O aceite do aviso só entra por `accept_recording_notice` (ou mantendo um aceite já salvo).
        next.notice_accepted = current.notice_accepted;
        if next.enabled && !next.notice_accepted {
            return Err(StoreError::Invalid("aviso de gravação não aceito".into()));
        }
        let next = next.sanitize();
        if next.is_default() {
            self.conn
                .execute("DELETE FROM settings WHERE key = ?1", [Self::recording_key(id)])?;
            return Ok(());
        }
        self.set_setting(&Self::recording_key(id), &next.to_json())
    }

    /// Registra o aceite explícito do aviso legal de gravação para o perfil.
    pub fn accept_recording_notice(&mut self, id: i64) -> Result<RecordingPrefs> {
        self.ensure_adult_profile(id)?;
        let mut next = self.recording_prefs(id)?;
        next.notice_accepted = true;
        let next = next.sanitize();
        self.set_setting(&Self::recording_key(id), &next.to_json())?;
        Ok(next)
    }

    /// Lista as gravações do perfil (vazia para perfil infantil).
    pub fn recordings(&self, profile_id: i64) -> Result<Vec<RecordingEntry>> {
        let policy = self.child_policy(profile_id)?;
        if policy.child {
            return Ok(Vec::new());
        }
        let mut st = self.conn.prepare(&format!(
            "SELECT {REC_COLS} FROM recordings WHERE profile_id = ?1
             ORDER BY started_at DESC, created_at DESC"
        ))?;
        let rows = st.query_map(params![profile_id], recording_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn recording_by_id(&self, profile_id: i64, id: &str) -> Result<Option<RecordingEntry>> {
        let policy = self.child_policy(profile_id)?;
        if policy.child {
            return Ok(None);
        }
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {REC_COLS} FROM recordings WHERE id = ?1 AND profile_id = ?2"),
                params![id, profile_id],
                recording_from_row,
            )
            .optional()?)
    }

    /// Soma dos bytes usados por todas as gravações armazenadas (todos os perfis compartilham o disco).
    pub fn total_recording_bytes(&self) -> Result<u64> {
        let total: i64 = self
            .conn
            .query_row("SELECT COALESCE(SUM(size_bytes), 0) FROM recordings", [], |r| r.get(0))?;
        Ok(total.max(0) as u64)
    }

    /// Quantas gravações estão ativas no momento (`status = 'recording'`).
    pub fn active_recording_count(&self) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM recordings WHERE status = 'recording'",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    /// Cria uma gravação (em curso ou agendada), validando perfil, aceite e unicidade ativa.
    pub fn create_recording(&mut self, profile_id: i64, entry: &RecordingEntry) -> Result<()> {
        let policy = self.child_policy(profile_id)?;
        let prefs = self.recording_prefs(profile_id)?;
        if let Err(msg) = validate_recording_ready(&prefs, policy.child, false) {
            return Err(StoreError::Invalid(msg.into()));
        }
        if entry.id.trim().is_empty()
            || entry.source_id.trim().is_empty()
            || entry.channel_id.trim().is_empty()
            || entry.channel_name.trim().is_empty()
        {
            return Err(StoreError::Invalid("metadados de gravação incompletos".into()));
        }
        if entry.status == RecordingStatus::Recording && self.active_recording_count()? > 0 {
            return Err(StoreError::Invalid("já existe uma gravação em andamento".into()));
        }
        let now = now_unix();
        let created_at = if entry.created_at > 0 { entry.created_at } else { now };
        let updated_at = if entry.updated_at > 0 { entry.updated_at } else { now };
        self.conn.execute(
            "INSERT INTO recordings (
                id, profile_id, source_id, channel_id, channel_name, program_title,
                started_at, scheduled_end_at, duration_secs, file_path, size_bytes,
                status, format, error, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                entry.id,
                profile_id,
                entry.source_id,
                entry.channel_id,
                entry.channel_name,
                entry.program_title,
                entry.started_at,
                entry.scheduled_end_at,
                entry.duration_secs.max(0),
                entry.file_path,
                entry.size_bytes.min(i64::MAX as u64) as i64,
                entry.status.as_str(),
                entry.format,
                entry.error,
                created_at,
                updated_at
            ],
        )?;
        Ok(())
    }

    /// Lista todos os caminhos de arquivo registrados para um perfil (para remoção limpa em disco).
    pub fn recording_paths_for_profile(&self, profile_id: i64) -> Result<Vec<String>> {
        if !self.profiles()?.iter().any(|p| p.id == profile_id) {
            return Err(StoreError::NotFound(format!("perfil {profile_id}")));
        }
        let mut st = self.conn.prepare(
            "SELECT file_path FROM recordings WHERE profile_id = ?1 AND file_path != ''",
        )?;
        let rows = st.query_map([profile_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Atualiza progresso, caminho, tamanho ou estado de uma gravação usando o `profile_id` dono da gravação.
    pub fn update_recording(
        &mut self,
        profile_id: i64,
        id: &str,
        patch: &RecordingUpdate,
    ) -> Result<RecordingEntry> {
        let starting = patch.status == Some(RecordingStatus::Recording);
        if starting {
            self.ensure_adult_profile(profile_id)?;
        }
        let owner_pid: i64 = self
            .conn
            .query_row(
                "SELECT profile_id FROM recordings WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("gravação {id}")))?;
        if starting && owner_pid != profile_id {
            return Err(StoreError::NotFound(format!("gravação {id}")));
        }
        self.ensure_adult_profile(owner_pid)?;
        let Some(mut cur) = self.recording_by_id(owner_pid, id)? else {
            return Err(StoreError::NotFound(format!("gravação {id}")));
        };
        if let Some(d) = patch.duration_secs {
            cur.duration_secs = d.max(0);
        }
        if let Some(ref p) = patch.file_path {
            cur.file_path = p.clone();
        }
        if let Some(sz) = patch.size_bytes {
            cur.size_bytes = sz;
        }
        if let Some(st) = patch.status {
            if st == RecordingStatus::Recording
                && cur.status != RecordingStatus::Recording
                && self.active_recording_count()? > 0
            {
                return Err(StoreError::Invalid("já existe uma gravação em andamento".into()));
            }
            cur.status = st;
        }
        if let Some(ref fmt) = patch.format {
            cur.format = fmt.clone();
        }
        if let Some(ref err) = patch.error {
            cur.error = (!err.trim().is_empty()).then(|| err.clone());
        }
        cur.updated_at = patch.updated_at.unwrap_or_else(now_unix);
        self.conn.execute(
            "UPDATE recordings SET
                duration_secs = ?1, file_path = ?2, size_bytes = ?3,
                status = ?4, format = ?5, error = ?6, updated_at = ?7
             WHERE id = ?8 AND profile_id = ?9",
            params![
                cur.duration_secs,
                cur.file_path,
                cur.size_bytes.min(i64::MAX as u64) as i64,
                cur.status.as_str(),
                cur.format,
                cur.error,
                cur.updated_at,
                id,
                owner_pid
            ],
        )?;
        Ok(cur)
    }

    pub fn delete_recording(&mut self, profile_id: i64, id: &str) -> Result<bool> {
        self.ensure_adult_profile(profile_id)?;
        Ok(self.conn.execute(
            "DELETE FROM recordings WHERE id = ?1 AND profile_id = ?2",
            params![id, profile_id],
        )? > 0)
    }

    /// Marca gravações que ficaram presas em `recording` (queda do app) como `stopped` ou `failed`.
    pub fn reconcile_interrupted_recordings(&mut self, now: i64) -> Result<usize> {
        let changed = self.conn.execute(
            "UPDATE recordings
             SET status = CASE WHEN size_bytes > 0 AND file_path != '' THEN 'stopped' ELSE 'failed' END,
                 error = CASE WHEN size_bytes > 0 AND file_path != '' THEN error ELSE COALESCE(error, 'interrupted') END,
                 updated_at = ?1
             WHERE status = 'recording'",
            [now],
        )?;
        Ok(changed)
    }
}
