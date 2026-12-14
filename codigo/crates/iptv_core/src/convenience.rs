//! Regras puras para conveniências de reprodução.

/// Momento em que deve aparecer a oferta de próximo episódio.
pub fn next_episode_due(position_ms: u64, duration_ms: u64, credits_ms: Option<u64>) -> bool {
    if let Some(start) = credits_ms.filter(|x| *x > 0 && (duration_ms == 0 || *x < duration_ms)) {
        return position_ms >= start;
    }
    duration_ms > 0 && position_ms >= duration_ms.saturating_sub(20_000)
}

/// Ponto de salto quando o vídeo está dentro da abertura marcada.
pub fn intro_skip_target(position_ms: u64, start_ms: u64, end_ms: u64) -> Option<u64> {
    (end_ms > start_ms && position_ms >= start_ms && position_ms < end_ms).then_some(end_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proximo_e_abertura() {
        assert!(!next_episode_due(79_999, 100_000, None));
        assert!(next_episode_due(80_000, 100_000, None));
        assert!(next_episode_due(50_000, 100_000, Some(50_000)));
        assert_eq!(intro_skip_target(999, 0, 1000), Some(1000));
        assert_eq!(intro_skip_target(1000, 0, 1000), None);
    }
}
