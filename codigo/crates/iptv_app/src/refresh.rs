// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Regras puras para decidir quando uma fonte precisa ser atualizada.

/// Fontes sem intervalo usam 24 horas; valores explícitos são preservados e zero é manual.
pub const DEFAULT_REFRESH_HOURS: u32 = 24;

/// Valor de `refresh_hours` que significa "ao abrir o app" (não existe intervalo de 1 h).
pub const REFRESH_ON_OPEN: u32 = 1;
/// Intervalo mínimo entre duas atualizações "ao abrir" (reaberturas seguidas não rebaixam a lista).
pub const ON_OPEN_MIN_GAP_MS: i64 = 10 * 60_000;

pub fn migrate_refresh_hours(hours: Option<u32>) -> u32 {
    hours.unwrap_or(DEFAULT_REFRESH_HOURS)
}

/// Horários usam a mesma unidade (milissegundos). Reprodução adia qualquer atualização automática.
pub fn refresh_due(
    hours: Option<u32>,
    last_success_ms: Option<i64>,
    now_ms: i64,
    playing: bool,
) -> bool {
    if playing {
        return false;
    }
    let hours = migrate_refresh_hours(hours);
    if hours == 0 {
        return false;
    }
    match last_success_ms {
        None => true,
        Some(last) => {
            let interval = if hours == REFRESH_ON_OPEN { ON_OPEN_MIN_GAP_MS } else { i64::from(hours) * 3_600_000 };
            now_ms.saturating_sub(last) >= interval
        }
    }
}

/// Situação observável pela plataforma antes de iniciar a atualização automática.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshActivity { Menu, Live, Vod }

/// Só roda com o menu ocioso, em VOD protegido por limite, ou após o prazo de tolerância.
/// Canal ao vivo e buffering sempre têm precedência sobre o prazo.
#[allow(clippy::too_many_arguments)]
pub fn refresh_in_window(
    hours: Option<u32>, last_success_ms: Option<i64>, now_ms: i64, activity: RefreshActivity,
    idle_ms: i64, buffering: bool, rate_limited: bool, worker: bool,
) -> bool {
    if !refresh_due(hours, last_success_ms, now_ms, false) || activity == RefreshActivity::Live || buffering { return false; }
    if activity == RefreshActivity::Vod { return worker && rate_limited; }
    // "ao abrir": em segundo plano logo na abertura, sem esperar o menu ficar ocioso
    if migrate_refresh_hours(hours) == REFRESH_ON_OPEN { return true; }
    let overdue = last_success_ms.is_some_and(|last| {
        let interval = i64::from(migrate_refresh_hours(hours)) * 3_600_000;
        now_ms.saturating_sub(last) >= interval.saturating_add(24 * 3_600_000)
    });
    idle_ms >= 3 * 60_000 || overdue
}

/// Notas já ativadas vencem diariamente e obedecem à mesma janela da lista.
#[allow(clippy::too_many_arguments)]
pub fn maintenance_notes_due(enabled: bool, updated_ms: i64, checked_ms: i64, now_ms: i64,
    activity: RefreshActivity, idle_ms: i64, buffering: bool, rate_limited: bool, worker: bool) -> bool {
    if !enabled { return false; }
    if updated_ms <= 0 {
        return activity != RefreshActivity::Live && !buffering &&
            ((activity == RefreshActivity::Menu && idle_ms >= 180_000) ||
             (activity == RefreshActivity::Vod && worker && rate_limited));
    }
    let last = if checked_ms > 0 { checked_ms } else { updated_ms };
    refresh_in_window(Some(24), Some(last), now_ms, activity, idle_ms, buffering, rate_limited, worker)
}

/// Espera após falhas consecutivas, limitada ao intervalo da fonte.
pub fn retry_due(
    hours: Option<u32>,
    last_attempt_ms: Option<i64>,
    failures: u32,
    now_ms: i64,
) -> bool {
    if failures == 0 || last_attempt_ms.is_none() {
        return true;
    }
    let max_ms = i64::from(migrate_refresh_hours(hours).max(1)) * 3_600_000;
    let delay = 900_000_i64
        .saturating_mul(1_i64 << failures.saturating_sub(1).min(20))
        .min(max_ms);
    now_ms.saturating_sub(last_attempt_ms.unwrap_or(now_ms)) >= delay
}

/// Diferença por identificador estável; entradas repetidas são contadas apenas uma vez.
pub fn diff_ids<'a>(
    old: impl IntoIterator<Item = &'a str>,
    new: impl IntoIterator<Item = &'a str>,
) -> (Vec<&'a str>, Vec<&'a str>) {
    use std::collections::HashSet;
    let old: HashSet<&str> = old.into_iter().collect();
    let new: HashSet<&str> = new.into_iter().collect();
    let mut added: Vec<_> = new.difference(&old).copied().collect();
    let mut removed: Vec<_> = old.difference(&new).copied().collect();
    added.sort_unstable();
    removed.sort_unstable();
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agenda_e_migracao() {
        assert_eq!(migrate_refresh_hours(None), 24);
        assert_eq!(migrate_refresh_hours(Some(0)), 0);
        assert!(refresh_due(None, None, 0, false));
        assert!(!refresh_due(Some(0), None, 100, false));
        assert!(!refresh_due(None, Some(0), 24 * 3_600_000 - 1, false));
        assert!(refresh_due(None, Some(0), 24 * 3_600_000, false));
        assert_eq!(migrate_refresh_hours(Some(12)), 12);
        assert!(!refresh_due(Some(6), Some(0), 6 * 3_600_000, true));
        assert!(refresh_due(Some(6), Some(0), 6 * 3_600_000, false));
        assert!(!refresh_due(Some(24), Some(0), 24 * 3_600_000 - 1, false));
        assert!(refresh_due(Some(24), Some(0), 24 * 3_600_000, false));
        assert!(!refresh_due(Some(48), Some(0), 48 * 3_600_000 - 1, false));
        assert!(refresh_due(Some(48), Some(0), 48 * 3_600_000, false));
        assert!(!refresh_due(Some(48), Some(100), 0, false));
    }

    #[test]
    fn ao_abrir_atualiza_na_abertura_com_intervalo_minimo() {
        let min = ON_OPEN_MIN_GAP_MS;
        assert!(refresh_due(Some(REFRESH_ON_OPEN), None, 0, false));
        assert!(!refresh_due(Some(REFRESH_ON_OPEN), Some(0), min - 1, false));
        assert!(refresh_due(Some(REFRESH_ON_OPEN), Some(0), min, false));
        assert!(!refresh_due(Some(REFRESH_ON_OPEN), Some(0), min, true));
        let w = |activity, idle, buffering, limited, worker|
            refresh_in_window(Some(REFRESH_ON_OPEN), Some(0), min, activity, idle, buffering, limited, worker);
        assert!(w(RefreshActivity::Menu, 0, false, false, false));
        assert!(!w(RefreshActivity::Live, 0, false, false, false));
        assert!(!w(RefreshActivity::Menu, 0, true, false, false));
        assert!(!w(RefreshActivity::Vod, 0, false, false, true));
    }

    #[test]
    fn janela_automatica_respeita_player_e_prazo() {
        let due = 24 * 3_600_000;
        let allow = |activity, idle, buffering, limited, worker, now|
            refresh_in_window(None, Some(0), now, activity, idle, buffering, limited, worker);
        assert!(!allow(RefreshActivity::Menu, 179_999, false, false, true, due));
        assert!(allow(RefreshActivity::Menu, 180_000, false, false, false, due));
        assert!(!allow(RefreshActivity::Live, 999_999, false, true, true, 2 * due));
        assert!(!allow(RefreshActivity::Vod, 0, true, true, true, 2 * due));
        assert!(!allow(RefreshActivity::Vod, 0, false, false, true, due));
        assert!(!allow(RefreshActivity::Vod, 0, false, true, false, due));
        assert!(allow(RefreshActivity::Vod, 0, false, true, true, due));
        assert!(allow(RefreshActivity::Menu, 0, false, false, false, 2 * due));
        assert!(allow(RefreshActivity::Menu, 0, false, false, true, 2 * due));
        assert!(!refresh_in_window(Some(0), None, 2 * due, RefreshActivity::Menu, 999_999, false, true, true));
    }

    #[test]
    fn notas_diarias_usam_mesma_janela_e_exigem_ativacao() {
        let day = 24 * 3_600_000;
        let due = |enabled, updated, checked, now, activity, idle|
            maintenance_notes_due(enabled, updated, checked, now, activity, idle, false, true, true);
        assert!(!due(false, 1, 1, day + 1, RefreshActivity::Menu, 180_000));
        assert!(due(true, 0, 0, day + 1, RefreshActivity::Menu, 180_000));
        assert!(!due(true, 0, 0, day + 1, RefreshActivity::Menu, 179_999));
        assert!(!due(true, 0, 0, day + 1, RefreshActivity::Live, 180_000));
        assert!(!due(true, 1, 1, day, RefreshActivity::Menu, 180_000));
        assert!(due(true, 1, 1, day + 1, RefreshActivity::Menu, 180_000));
        assert!(!due(true, 1, 1, day + 1, RefreshActivity::Live, 180_000));
        assert!(due(true, 1, 1, day + 1, RefreshActivity::Vod, 0));
    }

    #[test]
    fn espera_exponencial_e_limitada() {
        assert!(retry_due(None, None, 0, 0));
        assert!(!retry_due(Some(6), Some(0), 1, 899_999));
        assert!(retry_due(Some(6), Some(0), 1, 900_000));
        assert!(!retry_due(Some(6), Some(0), 2, 1_799_999));
        assert!(retry_due(Some(6), Some(0), 2, 1_800_000));
        assert!(retry_due(Some(6), Some(0), 100, 6 * 3_600_000));
        assert!(!retry_due(Some(6), Some(100), 1, 0));
    }

    #[test]
    fn diferenca_de_ids() {
        let (added, removed) = diff_ids(["a", "b", "b"], ["b", "c", "c"]);
        assert_eq!(added, ["c"]);
        assert_eq!(removed, ["a"]);
    }
}
