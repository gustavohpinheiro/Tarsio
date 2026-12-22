// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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

/// Indica se o temporizador de desligamento terminou.
pub fn sleep_due(deadline: f64, now: f64, at_end: bool, ended: bool) -> bool {
    (deadline != 0.0 && now >= deadline) || (at_end && ended)
}
/// Indica se o aviso de desligamento deve ser mostrado.
pub fn sleep_warning(deadline: f64, now: f64, at_end: bool, duration: f64, position: f64, warned: bool) -> bool {
    !warned && ((deadline > 0.0 && deadline - now <= 60_000.0) || (at_end && duration > 0.0 && duration - position <= 60_000.0))
}
/// Calcula o prazo de desligamento a partir dos minutos escolhidos.
pub fn sleep_deadline(now: f64, minutes: f64) -> f64 { if minutes > 0.0 { now + minutes * 60_000.0 } else { 0.0 } }
/// Prorroga o desligamento por quinze minutos.
pub fn sleep_extend(deadline: f64, now: f64, at_end: bool) -> f64 { (if at_end { now } else { deadline }) + 900_000.0 }
/// Decide se o próximo episódio deve ser oferecido.
pub fn next_offer(automatic: bool, playing: bool, ended: bool, due: bool) -> bool {
    if automatic { (playing || ended) && due } else { ended }
}
/// Calcula o prazo da contagem automática do próximo episódio.
pub fn next_deadline(now: f64, automatic: bool) -> f64 { if automatic { now + 10_000.0 } else { 0.0 } }
/// Calcula os segundos restantes da oferta do próximo episódio.
pub fn next_seconds(deadline: f64, now: f64) -> f64 { ((deadline - now) / 1000.0).ceil().max(0.0) }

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
        assert!(sleep_due(100., 100., false, false));
        assert!(sleep_due(0., 100., true, true));
        assert!(sleep_warning(120_000., 60_000., false, 0., 0., false));
        assert_eq!(sleep_extend(100., 200., true), 900_200.);
        assert!(next_offer(true, true, false, true));
        assert!(!next_offer(false, true, false, true));
        assert_eq!(next_seconds(next_deadline(1_000., true), 1_001.), 10.);
    }
}
