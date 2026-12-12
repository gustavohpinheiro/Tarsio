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
        }
    }

    /// Snapshot atual (barato: só incrementa a contagem de referências).
    pub fn snapshot(&self) -> Arc<AppState> {
        Arc::clone(&self.state)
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
        let effects = reduce(Arc::make_mut(&mut self.state), action);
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
