//! Regras puras para decidir quando uma fonte precisa ser atualizada.

/// Fontes antigas sem intervalo passam a usar doze horas; zero significa somente manual.
pub const DEFAULT_REFRESH_HOURS: u32 = 12;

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
        Some(last) => now_ms.saturating_sub(last) >= i64::from(hours) * 3_600_000,
    }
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
        assert_eq!(migrate_refresh_hours(None), 12);
        assert_eq!(migrate_refresh_hours(Some(0)), 0);
        assert!(refresh_due(None, None, 0, false));
        assert!(!refresh_due(Some(0), None, 100, false));
        assert!(!refresh_due(None, Some(0), 12 * 3_600_000 - 1, false));
        assert!(refresh_due(None, Some(0), 12 * 3_600_000, false));
        assert!(!refresh_due(Some(6), Some(0), 6 * 3_600_000, true));
        assert!(refresh_due(Some(6), Some(0), 6 * 3_600_000, false));
        assert!(!refresh_due(Some(24), Some(0), 24 * 3_600_000 - 1, false));
        assert!(refresh_due(Some(24), Some(0), 24 * 3_600_000, false));
        assert!(!refresh_due(Some(48), Some(0), 48 * 3_600_000 - 1, false));
        assert!(refresh_due(Some(48), Some(0), 48 * 3_600_000, false));
        assert!(!refresh_due(Some(48), Some(100), 0, false));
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
