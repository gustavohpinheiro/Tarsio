// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Turns the page audio plan (`audioPlanJson` in `apps/tizen_web/src/core/audio.ts`) into an mpv filter.

use serde_json::Value;

fn number(value: &Value, default: f64, min: f64, max: f64) -> f64 {
    value.as_f64().filter(|v| v.is_finite()).unwrap_or(default).clamp(min, max)
}

fn linear(decibels: f64) -> f64 {
    10f64.powf(decibels / 20.0)
}

/// Value of the mpv `af` property; empty = no processing.
pub fn filter(plan_json: &str) -> String {
    let Ok(plan) = serde_json::from_str::<Value>(plan_json) else { return String::new() };
    let mut chain = Vec::new();
    if plan["comp"].is_object() {
        let comp = &plan["comp"];
        chain.push(format!(
            "acompressor=threshold={:.5}:ratio={:.2}:attack={:.2}:release={:.2}:knee={:.3}",
            linear(number(&comp["th"], -24.0, -60.0, 0.0)),
            number(&comp["ratio"], 3.0, 1.0, 20.0),
            number(&comp["att"], 0.01, 0.0005, 1.0) * 1000.0,
            number(&comp["rel"], 0.25, 0.01, 3.0) * 1000.0,
            linear(number(&comp["knee"], 12.0, 0.0, 40.0)).min(8.0),
        ));
    }
    for (index, band) in plan["bands"].as_array().into_iter().flatten().take(8).enumerate() {
        let gain = number(&plan["eq"][index], 0.0, -12.0, 12.0);
        let name = match band[0].as_str() {
            Some("lowshelf") => "bass",
            Some("peaking") => "equalizer",
            Some("highshelf") => "treble",
            _ => continue,
        };
        if gain.abs() >= 0.05 {
            let hertz = number(&band[1], 1000.0, 20.0, 20000.0);
            let q = number(&band[2], 1.0, 0.1, 10.0);
            chain.push(format!("{name}=f={hertz:.0}:t=q:w={q:.2}:g={gain:.2}"));
        }
    }
    let gain = number(&plan["gain"], 0.0, 0.0, 24.0);
    if gain >= 0.05 {
        chain.push(format!("volume={gain:.2}dB"));
    }
    if chain.is_empty() {
        return String::new();
    }
    let ceiling = number(&plan["limit"], -1.0, -12.0, 0.0);
    chain.push(format!("alimiter=limit={:.5}:level=false", linear(ceiling)));
    format!("lavfi=[{}]", chain.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_plan_means_no_filter() {
        assert_eq!(filter("{}"), "");
        assert_eq!(filter("not json"), "");
    }

    #[test]
    fn a_plan_becomes_compressor_equalizer_gain_and_limiter() {
        let plan = r#"{"comp":{"th":-20,"knee":6,"ratio":4,"att":0.01,"rel":0.2},"eq":[3,0],
            "bands":[["lowshelf",100,0.7],["peaking",1000,1]],"gain":6,"limit":-1}"#;
        assert_eq!(
            filter(plan),
            "lavfi=[acompressor=threshold=0.10000:ratio=4.00:attack=10.00:release=200.00:knee=1.995,\
             bass=f=100:t=q:w=0.70:g=3.00,volume=6.00dB,alimiter=limit=0.89125:level=false]"
        );
    }
}
