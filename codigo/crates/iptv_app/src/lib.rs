//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Estado reativo do player IPTV no padrão Elm/MVI: `Action` → `reduce` (puro) → novo
//! `AppState` + `Vec<Effect>` (I/O descrito como dados). Sem I/O, sem relógio do sistema,
//! sem aleatoriedade: a plataforma fornece tempo (`Action::Tick`) e entropia (token).

pub mod action;
pub mod effect;
pub mod focus;
pub mod i18n;
pub mod keys;
pub mod onboarding;
pub mod pairing;
pub mod reduce;
pub mod refresh;
pub mod runtime;
pub mod selectors;
pub mod sessions;
pub mod settings;
pub mod state;

#[cfg(test)]
mod testutil;

pub use action::Action;
pub use effect::Effect;
pub use reduce::reduce;
pub use runtime::Core;
pub use state::{AppState, Screen};
