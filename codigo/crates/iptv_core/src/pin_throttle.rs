// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Intervalos crescentes entre tentativas de PIN, persistíveis pelas plataformas.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinThrottle { pub failures: u32, pub blocked_until: i64 }
impl PinThrottle {
    pub fn allowed(&self, now: i64) -> bool { now >= self.blocked_until }
    pub fn record(&mut self, now: i64, success: bool) {
        if success { *self = Self::default(); return; }
        self.failures = self.failures.saturating_add(1);
        let delay = match self.failures { 0..=4 => 0, 5 => 30, 6 => 60, _ => 300 };
        self.blocked_until = now.saturating_add(delay);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limita_e_reinicia() {
        let mut t = PinThrottle::default();
        for _ in 0..5 { t.record(100, false); }
        assert!(!t.allowed(129));
        assert!(t.allowed(130));
        t.record(130, false);
        assert!(!t.allowed(189));
        t.record(190, true);
        assert!(t.allowed(190));
        assert_eq!(t.failures, 0);
    }
}
