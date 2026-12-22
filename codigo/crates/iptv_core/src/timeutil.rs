// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Aritmética de calendário civil (proléptico gregoriano) sobre instantes Unix em UTC.
//!
//! Implementação própria e pequena (algoritmo de datas civis de Howard Hinnant) para
//! evitar dependências em módulos que só precisam converter data/hora e segundos.

/// Dias desde 1970-01-01 para a data civil informada.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Data civil `(ano, mês, dia)` a partir de dias desde 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Componentes de data/hora (UTC) de um instante Unix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// Decompõe um instante Unix (segundos) em data civil UTC.
pub fn to_civil(ts: i64) -> Civil {
    let days = ts.div_euclid(86_400);
    let rem = ts.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    Civil {
        year,
        month,
        day,
        hour: rem / 3600,
        minute: rem % 3600 / 60,
        second: rem % 60,
    }
}

/// Compõe um instante Unix a partir de componentes (aritmética pura, sem validação).
pub fn from_civil(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> i64 {
    days_from_civil(year, month, day) * 86_400
        + hour as i64 * 3600
        + minute as i64 * 60
        + second as i64
}

/// `true` se a combinação ano/mês/dia/hora/min/seg é válida.
pub fn is_valid_civil(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> bool {
    if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 60 {
        return false;
    }
    let dim = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
    };
    (1..=dim).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_timeutil_ida_e_volta() {
        for ts in [
            0,
            86_399,
            951_782_400,
            1_765_500_000,
            -86_400,
            4_102_444_800,
        ] {
            let c = to_civil(ts);
            assert_eq!(
                from_civil(c.year, c.month, c.day, c.hour, c.minute, c.second),
                ts
            );
        }
        assert_eq!(from_civil(2000, 2, 29, 0, 0, 0), 951_782_400);
        assert!(!is_valid_civil(2026, 2, 29, 0, 0, 0));
    }
}
