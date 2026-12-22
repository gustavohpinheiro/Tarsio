// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Desempenho da busca com 300 mil nomes sintéticos (meta: < 50 ms por consulta).
//! Roda em `--release`: `cargo test -p iptv_core --release --test busca_perf -- --ignored`.

use std::time::{Duration, Instant};

use iptv_core::search::{MatchTier, SearchIndex, SearchItem};

fn corpus(n: usize) -> Vec<SearchItem> {
    const PAL: [&str; 24] = [
        "Casa",
        "Grande",
        "Sentinelas",
        "Estrada",
        "Noite",
        "Dia",
        "Mundo",
        "Perdido",
        "Rei",
        "Leão",
        "Cidade",
        "Deus",
        "Amor",
        "Guerra",
        "Tempo",
        "Sol",
        "Lua",
        "Terra",
        "Fogo",
        "Água",
        "Sombra",
        "Final",
        "Origem",
        "Retorno",
    ];
    (0..n)
        .map(|i| {
            let a = PAL[i % 24];
            let b = PAL[(i / 24) % 24];
            let c = PAL[(i / 576) % 24];
            SearchItem {
                id: format!("id{i}"),
                name: format!(
                    "{a} {b} {c} S{:02}E{:02} - Titulo {i}",
                    i % 9 + 1,
                    i % 30 + 1
                ),
                number: (i % 100 == 0).then_some(i as u32),
            }
        })
        .collect()
}

#[test]
fn correcao_em_corpus_pequeno() {
    let idx = SearchIndex::build(corpus(5_000));
    let r = idx.search("sentinelas grande", 20);
    assert!(!r.is_empty());
    assert!(r.iter().all(|h| h.tier >= MatchTier::PrefixAnyToken));
    let r = idx.search("titulo 4999", 5);
    assert_eq!(r[0].item.id, "id4999");
}

#[test]
#[ignore = "desempenho: rode em --release"]
fn busca_300_mil_em_menos_de_50ms() {
    let t0 = Instant::now();
    let idx = SearchIndex::build(corpus(300_000));
    eprintln!("build 300k: {:?}", t0.elapsed());
    for q in [
        "sentinelas",
        "a",
        "ca",
        "casa gra",
        "s01e02",
        "titulo 29999",
        "zzzz",
        "dscvry",
        "leao noite sol",
    ] {
        let t = Instant::now();
        let r = idx.search(q, 80);
        let dt = t.elapsed();
        eprintln!("{q:?}: {} hits em {dt:?}", r.len());
        assert!(dt < Duration::from_millis(50), "{q:?} levou {dt:?}");
    }
}

#[test]
fn indice_incremental_equivale_ao_convencional() {
    use iptv_core::search::SearchIndexBuilder;
    let items = corpus(5_000);
    let normal = SearchIndex::build(items.clone());
    let mut builder = SearchIndexBuilder::new();
    for item in items {
        builder.push(item);
    }
    while !builder.step(113) {}
    let incremental = builder.finish().unwrap();
    for query in [
        "sentinelas",
        "casa gra",
        "titulo 4999",
        "zzzz",
        "leao noite sol",
    ] {
        let a: Vec<_> = normal
            .search(query, 20)
            .iter()
            .map(|h| (&h.item.id, h.tier))
            .collect();
        let b: Vec<_> = incremental
            .search(query, 20)
            .iter()
            .map(|h| (&h.item.id, h.tier))
            .collect();
        assert_eq!(a, b, "consulta {query}");
    }
}

#[test]
#[ignore = "benchmark em release"]
fn indice_incremental_300_mil_mede_fatias() {
    use iptv_core::search::SearchIndexBuilder;
    let items = corpus(300_000);
    let start = Instant::now();
    let mut max_slice = Duration::ZERO;
    let mut builder = SearchIndexBuilder::new();
    let mut items = items.into_iter();
    loop {
        let t = Instant::now();
        let mut count = 0;
        for item in items.by_ref().take(250) {
            builder.push(item);
            count += 1;
        }
        max_slice = max_slice.max(t.elapsed());
        if count == 0 {
            break;
        }
    }
    loop {
        let t = Instant::now();
        let done = builder.step(2_000);
        max_slice = max_slice.max(t.elapsed());
        if done {
            break;
        }
    }
    let index = builder.finish().unwrap();
    eprintln!(
        "índice incremental 300k: total {:?}, maior fatia {:?}",
        start.elapsed(),
        max_slice
    );
    assert_eq!(index.len(), 300_000);
    assert_eq!(index.search("titulo 299999", 1)[0].item.id, "id299999");
}
