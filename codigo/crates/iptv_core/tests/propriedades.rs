// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Propriedades (proptest, 256 casos por padrão).

use std::time::Duration;

use iptv_core::epg::{current_program, normalize, normalize_schedule};
use iptv_core::m3u;
use iptv_core::model::Programme;
use iptv_core::retry::RetryPolicy;
use proptest::prelude::*;
use rand::rngs::StdRng;
use rand::SeedableRng;

fn prog(start: i64, stop: i64) -> Programme {
    Programme {
        channel_id: "c".into(),
        start,
        stop,
        title: String::new(),
        desc: None,
        category: None,
    }
}

proptest! {
    /// N(N(x)) = N(x) para qualquer texto Unicode.
    #[test]
    fn p_normalize_idempotente(s in ".*") {
        let n = normalize(&s);
        prop_assert_eq!(normalize(&n), n);
    }

    #[test]
    fn p_normalize_sem_maiusculas_nem_espacos_duplos(s in "\\PC*") {
        let n = normalize(&s);
        prop_assert!(!n.contains("  "));
        prop_assert_eq!(n.trim(), n.as_str());
    }

    /// M3U gerado → parseado preserva nomes, URLs, ids e grupos.
    #[test]
    fn p_m3u_ida_e_volta(
        itens in prop::collection::vec(
            (
                "[A-Za-z0-9À-ÿ][A-Za-z0-9À-ÿ ,.'\"-]{0,22}[A-Za-z0-9À-ÿ]",
                "[a-z0-9]{1,10}",
                "[a-z0-9.]{1,12}",
                "[A-Za-z0-9 ,;]{1,12}",
            ),
            1..30,
        ),
        crlf in any::<bool>(),
    ) {
        let eol = if crlf { "\r\n" } else { "\n" };
        let mut texto = format!("#EXTM3U{eol}");
        for (nome, caminho, tvg, grupo) in &itens {
            texto.push_str(&format!(
                "#EXTINF:-1 tvg-id=\"{tvg}\" group-title=\"{grupo}\",{nome}{eol}http://exemplo.invalid/{caminho}{eol}"
            ));
        }
        let pl = m3u::parse(texto.as_bytes(), None);
        prop_assert!(pl.warnings.is_empty(), "{:?}", pl.warnings);
        prop_assert_eq!(pl.entries.len(), itens.len());
        for (e, (nome, caminho, tvg, grupo)) in pl.entries.iter().zip(&itens) {
            prop_assert_eq!(&e.title, nome);
            prop_assert_eq!(e.url.clone(), format!("http://exemplo.invalid/{caminho}"));
            prop_assert_eq!(e.attrs.get("tvg-id"), Some(tvg));
            prop_assert_eq!(e.group.as_deref(), Some(grupo.as_str()).filter(|g| !g.is_empty()));
        }
    }

    /// O parser nunca entra em pânico, mesmo com bytes arbitrários.
    #[test]
    fn p_m3u_nao_entra_em_panico(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let _ = m3u::parse(&bytes, None);
    }

    /// Após normalizar: ordenado, `início < fim` e sem sobreposição.
    #[test]
    fn p_schedule_sem_sobreposicao(
        raw in prop::collection::vec((0i64..10_000, -100i64..600), 0..60)
    ) {
        let mut l: Vec<Programme> = raw.iter().map(|&(s, d)| prog(s, s + d)).collect();
        normalize_schedule(&mut l);
        for p in &l {
            prop_assert!(p.start < p.stop);
        }
        for w in l.windows(2) {
            prop_assert!(w[0].start < w[1].start);
            prop_assert!(w[0].stop <= w[1].start);
        }
        // idempotência
        let mut again = l.clone();
        normalize_schedule(&mut again);
        prop_assert_eq!(&again, &l);
    }

    /// A busca binária concorda com uma varredura linear.
    #[test]
    fn p_programa_corrente_igual_varredura_linear(
        raw in prop::collection::vec((0i64..10_000, -100i64..600), 0..60),
        now in -50i64..11_000,
    ) {
        let mut l: Vec<Programme> = raw.iter().map(|&(s, d)| prog(s, s + d)).collect();
        normalize_schedule(&mut l);
        let linear = l.iter().find(|p| p.start <= now && now < p.stop);
        prop_assert_eq!(current_program(&l, now), linear);
    }

    /// O atraso nunca excede o teto e some após `max_attempts`; nominal é monotônico.
    #[test]
    fn p_retry_nao_excede_teto(
        base_ms in 1u64..2_000,
        max_ms in 1u64..20_000,
        tentativas in 0u32..70,
        jitter in 0.0f64..0.9,
        seed in any::<u64>(),
    ) {
        let p = RetryPolicy {
            base: Duration::from_millis(base_ms),
            max: Duration::from_millis(max_ms),
            max_attempts: tentativas,
            jitter,
        };
        let mut rng = StdRng::seed_from_u64(seed);
        let mut anterior = Duration::ZERO;
        for k in 0..(tentativas + 3) {
            let d = p.next_delay(k, &mut rng);
            if k >= tentativas {
                prop_assert!(d.is_none());
                prop_assert!(p.nominal_delay(k).is_none());
            } else {
                prop_assert!(d.unwrap() <= p.max);
                let n = p.nominal_delay(k).unwrap();
                prop_assert!(n <= p.max);
                prop_assert!(n >= anterior);
                anterior = n;
            }
        }
    }
}
