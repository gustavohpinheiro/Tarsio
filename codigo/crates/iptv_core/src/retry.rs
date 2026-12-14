//! A7 — Política de nova tentativa com recuo exponencial limitado e *jitter* (referência interna05 §5.5).

use std::time::Duration;

use rand::Rng;

/// `δ_k = min(δ_max, δ_0 · 2^k) · (1 + U(−j; +j))`, limitado a `δ_max`, para `k < max_attempts`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryPolicy {
    pub base: Duration,
    pub max: Duration,
    pub max_attempts: u32,
    /// Fração de jitter (0,2 = ±20 %).
    pub jitter: f64,
}

impl Default for RetryPolicy {
    /// δ₀ = 0,5 s, δ_max = 8 s, 6 tentativas, ±20 %.
    fn default() -> Self {
        Self {
            base: Duration::from_millis(500),
            max: Duration::from_secs(8),
            max_attempts: 6,
            jitter: 0.2,
        }
    }
}

impl RetryPolicy {
    /// Atraso antes da tentativa `attempt` (base 0). `None` quando esgotou `max_attempts`.
    ///
    /// O resultado nunca excede `max` (o teto vale mesmo com *jitter* positivo).
    pub fn next_delay<R: Rng + ?Sized>(&self, attempt: u32, rng: &mut R) -> Option<Duration> {
        if attempt >= self.max_attempts {
            return None;
        }
        let exp = self.base.as_secs_f64() * 2f64.powi(attempt.min(60) as i32);
        let capped = exp.min(self.max.as_secs_f64());
        let j = self.jitter.clamp(0.0, 1.0);
        // U[0,1) a partir de 53 bits → U(−j, +j)
        let u = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        let factor = 1.0 + (2.0 * u - 1.0) * j;
        let secs = (capped * factor).clamp(0.0, self.max.as_secs_f64());
        Some(Duration::from_secs_f64(secs))
    }

    /// Atraso sem *jitter* (determinístico); útil para exibir ao usuário e para testes.
    pub fn nominal_delay(&self, attempt: u32) -> Option<Duration> {
        if attempt >= self.max_attempts {
            return None;
        }
        let exp = self.base.as_secs_f64() * 2f64.powi(attempt.min(60) as i32);
        Some(Duration::from_secs_f64(exp.min(self.max.as_secs_f64())))
    }
}

/// Recuo determinístico para reconexão de reprodução, em milissegundos.
pub fn playback_retry_delay(attempt: usize) -> Option<u32> {
    [1000, 3000, 6000].get(attempt).copied()
}

#[cfg(test)]
mod playback_retry_tests {
    #[test]
    fn tres_tentativas() {
        assert_eq!(
            (0..4).map(super::playback_retry_delay).collect::<Vec<_>>(),
            vec![Some(1000), Some(3000), Some(6000), None]
        );
    }
}
