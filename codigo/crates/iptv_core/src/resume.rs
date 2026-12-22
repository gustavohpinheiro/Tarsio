// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Regras compartilhadas de conclusão e retomada.

/// Um item está concluído a partir de 95% da duração conhecida.
pub fn finished(position: i64, duration: i64) -> bool {
    duration > 0 && i128::from(position) * 100 >= i128::from(duration) * 95
}

/// Só mostra na lista quando há 30 segundos assistidos e o item não terminou.
pub fn show_continue(position: i64, duration: Option<i64>) -> bool {
    position >= 30 && duration.is_none_or(|d| !finished(position, d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiares_e_valores_extremos() {
        assert!(!show_continue(29, Some(100)));
        assert!(show_continue(30, Some(100)));
        assert!(show_continue(94, Some(100)));
        assert!(!show_continue(95, Some(100)));
        assert!(show_continue(30, None));
        assert!(finished(i64::MAX, i64::MAX));
    }
}
