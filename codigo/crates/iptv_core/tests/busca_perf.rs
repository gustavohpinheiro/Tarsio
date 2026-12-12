//! Desempenho da busca com 300 mil nomes sintéticos (meta: < 50 ms por consulta, referência interna05 §5.4).
//! Roda em `--release`: `cargo test -p iptv_core --release --test busca_perf -- --ignored`.

use std::time::{Duration, Instant};

use iptv_core::search::{MatchTier, SearchIndex, SearchItem};

fn corpus(n: usize) -> Vec<SearchItem> {
    const PAL: [&str; 24] = [
        "Casa",
        "Grande",
        "Vingadores",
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
    let r = idx.search("vingadores grande", 20);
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
        "vingadores",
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
