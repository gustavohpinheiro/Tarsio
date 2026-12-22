// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Sessões de reprodução simultâneas para multiview/PiP. A plataforma decodifica;
//! o núcleo só modela até [`MAX_SESSIONS`] sessões.

use iptv_core::model::Channel;

/// Máximo de reproduções simultâneas.
pub const MAX_SESSIONS: usize = 4;

/// Identificador estável (monotônico) de uma sessão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: SessionId,
    pub channel: Channel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    /// Já existem [`MAX_SESSIONS`] sessões.
    LimitReached,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sessions {
    items: Vec<Session>,
    active: Option<SessionId>,
    next_id: u32,
}

impl Sessions {
    pub fn items(&self) -> &[Session] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn active_id(&self) -> Option<SessionId> {
        self.active
    }

    pub fn active(&self) -> Option<&Session> {
        let id = self.active?;
        self.items.iter().find(|s| s.id == id)
    }

    /// Abre uma nova sessão e a torna ativa; recusa a quinta.
    pub fn open(&mut self, channel: Channel) -> Result<SessionId, SessionError> {
        if self.items.len() >= MAX_SESSIONS {
            return Err(SessionError::LimitReached);
        }
        let id = SessionId(self.next_id);
        self.next_id += 1;
        self.items.push(Session { id, channel });
        self.active = Some(id);
        Ok(id)
    }

    /// Troca o canal da sessão ativa; sem sessão ativa, abre uma.
    pub fn replace_active(&mut self, channel: Channel) -> Result<SessionId, SessionError> {
        match self.active {
            Some(id) => {
                if let Some(s) = self.items.iter_mut().find(|s| s.id == id) {
                    s.channel = channel;
                }
                Ok(id)
            }
            None => self.open(channel),
        }
    }

    /// Torna ativa a sessão `id` (se existir).
    pub fn set_active(&mut self, id: SessionId) -> bool {
        let ok = self.items.iter().any(|s| s.id == id);
        if ok {
            self.active = Some(id);
        }
        ok
    }

    /// Fecha a sessão; se era a ativa, a última restante passa a ser a ativa.
    pub fn close(&mut self, id: SessionId) -> bool {
        let before = self.items.len();
        self.items.retain(|s| s.id != id);
        let removed = self.items.len() != before;
        if removed && self.active == Some(id) {
            self.active = self.items.last().map(|s| s.id);
        }
        removed
    }

    /// Fecha todas e devolve os identificadores fechados.
    pub fn close_all(&mut self) -> Vec<SessionId> {
        self.active = None;
        self.items.drain(..).map(|s| s.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::canal;

    #[test]
    fn t_ate_4_sessoes() {
        let mut s = Sessions::default();
        let ids: Vec<_> = (1..=4).map(|n| s.open(canal(n)).unwrap()).collect();
        assert_eq!(s.len(), 4);
        assert_eq!(ids, (0..4).map(SessionId).collect::<Vec<_>>());
        // a 5ª é recusada e nada muda
        assert_eq!(s.open(canal(5)), Err(SessionError::LimitReached));
        assert_eq!(s.len(), 4);
        assert_eq!(s.active_id(), Some(SessionId(3)));
        // fechar libera vaga; ids nunca são reaproveitados
        assert!(s.close(SessionId(3)));
        assert_eq!(s.active_id(), Some(SessionId(2)));
        assert_eq!(s.open(canal(6)), Ok(SessionId(4)));
        assert!(!s.close(SessionId(99)));
        assert!(s.set_active(SessionId(0)));
        assert_eq!(s.active().unwrap().channel.id, "c1");
        assert_eq!(s.close_all().len(), 4);
        assert!(s.is_empty() && s.active().is_none());
    }

    #[test]
    fn trocar_canal_da_sessao_ativa() {
        let mut s = Sessions::default();
        let a = s.replace_active(canal(1)).unwrap();
        let b = s.replace_active(canal(2)).unwrap();
        assert_eq!(a, b);
        assert_eq!(s.len(), 1);
        assert_eq!(s.active().unwrap().channel.id, "c2");
    }
}
