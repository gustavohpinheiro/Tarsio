// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `Core`: guarda o estado atual, aplica `reduce` e publica *snapshots* `Arc<AppState>`
//! aos assinantes via `std::sync::mpsc` (sem runtime assíncrono nesta fase).

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use crate::action::Action;
use crate::effect::Effect;
use crate::reduce::reduce;
use crate::state::AppState;

pub struct Core {
    state: Arc<AppState>,
    subscribers: Vec<Sender<Arc<AppState>>>,
    anonymous: bool,
    active_was_anonymous: bool,
    saved_last_channel: Option<Option<iptv_core::model::Channel>>,
}

impl Default for Core {
    fn default() -> Self {
        Self::new(AppState::default())
    }
}

impl Core {
    pub fn new(state: AppState) -> Self {
        Self {
            state: Arc::new(state),
            subscribers: Vec::new(),
            anonymous: false,
            active_was_anonymous: false,
            saved_last_channel: None,
        }
    }

    /// Snapshot atual (barato: só incrementa a contagem de referências).
    pub fn snapshot(&self) -> Arc<AppState> {
        Arc::clone(&self.state)
    }

    pub fn set_anonymous(&mut self, enabled: bool) {
        if enabled && !self.anonymous { self.saved_last_channel = Some(self.state.last_channel.clone()); }
        if !enabled && self.anonymous {
            if let Some(saved) = self.saved_last_channel.take() { Arc::make_mut(&mut self.state).last_channel = saved; }
        }
        self.anonymous = enabled;
        if enabled && self.state.sessions.active().is_some() { self.active_was_anonymous = true; }
    }

    pub fn take_last_channel(&mut self, source: &str, id: &str) -> Option<iptv_core::model::Channel> {
        let matches = |c: &iptv_core::model::Channel| (source.is_empty() || c.source_id == source) && (id.is_empty() || c.id == id);
        let saved = self.saved_last_channel.as_mut().and_then(|last| if last.as_ref().is_some_and(matches) { last.take() } else { None });
        let current = if self.state.last_channel.as_ref().is_some_and(matches) { Arc::make_mut(&mut self.state).last_channel.take() } else { None };
        saved.or(current)
    }

    pub fn restore_last_channel(&mut self, channel: iptv_core::model::Channel) {
        if let Some(saved) = self.saved_last_channel.as_mut() {
            if saved.is_none() { *saved = Some(channel.clone()); }
        }
        if self.state.last_channel.is_none() {
            Arc::make_mut(&mut self.state).last_channel = Some(channel);
        }
    }

    /// Assina as mudanças; o assinante já recebe o snapshot atual.
    pub fn subscribe(&mut self) -> Receiver<Arc<AppState>> {
        let (tx, rx) = channel();
        let _ = tx.send(self.snapshot());
        self.subscribers.push(tx);
        rx
    }

    /// Aplica a ação, publica o novo snapshot e devolve os efeitos para o executor.
    /// Assinantes desconectados são descartados.
    pub fn dispatch(&mut self, action: Action) -> Vec<Effect> {
        let before_channel = self.state.sessions.active().map(|s| s.channel.id.clone());
        let before_last = self.state.last_channel.clone();
        let before_profile = self.state.profile.id.clone();
        let effects = reduce(Arc::make_mut(&mut self.state), action);
        let after_channel = self.state.sessions.active().map(|s| s.channel.id.clone());
        if before_profile != self.state.profile.id {
            self.active_was_anonymous = after_channel.is_some() && (self.anonymous || self.active_was_anonymous);
            if self.anonymous { self.saved_last_channel = Some(self.state.last_channel.clone()); }
        } else if before_channel != after_channel {
            if after_channel.is_some() && !self.anonymous && self.active_was_anonymous {
                Arc::make_mut(&mut self.state).last_channel = before_last;
            }
            self.active_was_anonymous = after_channel.is_some() && self.anonymous;
        }
        let snap = Arc::clone(&self.state);
        self.subscribers
            .retain(|tx| tx.send(Arc::clone(&snap)).is_ok());
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Screen;

    #[test]
    fn publica_snapshots_e_descarta_assinantes_mortos() {
        let mut core = Core::default();
        let rx = core.subscribe();
        let dead = core.subscribe();
        drop(dead);
        assert_eq!(rx.recv().unwrap().screen, Screen::Onboarding);
        core.dispatch(Action::OnboardingSkip);
        let snap = rx.recv().unwrap();
        assert_eq!(snap.screen, Screen::Home);
        assert_eq!(core.snapshot().screen, Screen::Home);
        assert_eq!(core.subscribers.len(), 1);
        // snapshot antigo permanece imutável após novas ações
        core.dispatch(Action::Navigate(Screen::Live));
        assert_eq!(snap.screen, Screen::Home);
    }
}
