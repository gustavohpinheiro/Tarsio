// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Atualização diferencial (só `title.ratings`), índice local compacto e fila de itens novos.

use std::io::Write;

use flate2::write::GzEncoder;
use flate2::Compression;
use iptv_ratings::{
    match_index, DataFile, Kind, NeededSet, RatingsJob, RatingsOnlyJob, INDEX_MIN_VOTES,
};

fn gz(text: &str) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

const AKAS: &str =
    "titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n\
tt0000001\t1\tO Grande Farol\tBR\tpt\t\\N\t\\N\t0\n\
tt0000009\t1\tFilme Raro\tBR\tpt\t\\N\t\\N\t0\n";

const BASICS: &str = "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n\
tt0000001\tmovie\tThe Lighthouse Keeper\tThe Lighthouse Keeper\t0\t1972\t\\N\t175\tCrime,Drama\n\
tt0000002\tmovie\tFrost\tFrost\t0\t1995\t\\N\t170\tCrime\n\
tt0000009\tmovie\tRare Film\tRare Film\t0\t2001\t\\N\t90\tDrama\n\
tt0000007\ttvSeries\tDesert Road\tDesert Road\t0\t2008\t2013\t45\tCrime,Drama\n";

const RATINGS: &str = "tconst\taverageRating\tnumVotes\n\
tt0000001\t9.2\t2000000\n\
tt0000002\t8.3\t700000\n\
tt0000009\t7.0\t50\n\
tt0000007\t9.5\t2100000\n";

const RATINGS_NEW: &str = "tconst\taverageRating\tnumVotes\n\
tt0000001\t9.3\t2100000\n\
tt0000002\t8.2\t710000\n\
tt0000099\t1.0\t5\n";

fn needed(titles: &[(Kind, &str)]) -> NeededSet {
    let mut n = NeededSet::new();
    for (k, t) in titles {
        n.add(*k, t, None, "FILMES | DRAMA");
    }
    n
}

fn index_run(
    n: NeededSet,
) -> (
    iptv_ratings::RatingsResult,
    Vec<u8>,
    iptv_ratings::IndexStats,
) {
    let mut job = RatingsJob::with_index(n, 2026);
    assert_eq!(
        job.order(),
        [DataFile::Ratings, DataFile::Basics, DataFile::Akas]
    );
    for (f, t) in [
        (DataFile::Ratings, RATINGS),
        (DataFile::Basics, BASICS),
        (DataFile::Akas, AKAS),
    ] {
        job.feed_reader(f, &gz(t)[..], &mut |_| true).unwrap();
    }
    let mut out = Vec::new();
    let (r, st) = job.finish_with_index(42, &mut out).unwrap();
    (r, out, st)
}

#[test]
fn diferencial_atualiza_so_os_ids_conhecidos() {
    let mut job = RatingsOnlyJob::new(["tt0000001", "tt0000002", "tt0000007", "xx"]);
    assert_eq!(job.known_len(), 3);
    let z = gz(RATINGS_NEW);
    job.begin().unwrap();
    for c in z.chunks(3) {
        job.push(c).unwrap();
    }
    job.end().unwrap();
    let mut up = job.finish().unwrap();
    up.sort_by(|a, b| a.imdb_id.cmp(&b.imdb_id));
    assert_eq!(up.len(), 2, "tt0000007 não veio; tt0000099 não é conhecido");
    assert_eq!(
        (up[0].imdb_id.as_str(), up[0].rating10, up[0].votes),
        ("tt0000001", 93, 2_100_000)
    );
    assert_eq!(up[1].rating10, 82);
}

#[test]
fn diferencial_truncado_falha() {
    let mut job = RatingsOnlyJob::new(["tt0000001"]);
    let z = gz(RATINGS_NEW);
    job.begin().unwrap();
    job.push(&z[..z.len() - 10]).unwrap();
    assert!(job.end().is_err());
}

#[test]
fn indice_local_casa_itens_novos_sem_rede() {
    let (r, idx, st) = index_run(needed(&[(Kind::Movie, "O Grande Farol (1972)")]));
    assert_eq!(r.records.len(), 1);
    assert_eq!(r.records[0].matched_at, 42);
    // só títulos com >= INDEX_MIN_VOTES votos entram (o de 50 votos fica de fora)
    const { assert!(INDEX_MIN_VOTES > 50) };
    assert_eq!(st.titles, 3, "lighthouse keeper, frost, desert road");
    assert_eq!(st.bytes as usize, idx.len());

    // itens novos: um existente no índice (por aka e por título original), um fora (poucos votos)
    let n = needed(&[
        (Kind::Movie, "Frost"),
        (Kind::Movie, "Filme Raro"),
        (Kind::Series, "Desert Road"),
        (Kind::Movie, "Não Existe"),
    ]);
    let m = match_index(&idx[..], n, 2026, 100).unwrap();
    let keys: Vec<_> = m.records.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(keys.contains(&"frost|0") && keys.contains(&"desert road|0"));
    assert_eq!(
        m.processed.len(),
        4,
        "todas viram cache (as sem nota são o cache negativo)"
    );
    assert!(m.records.iter().all(|r| r.matched_at == 100));
    // a nota guardada no índice é a da época da geração
    let frost = m.records.iter().find(|r| r.key == "frost|0").unwrap();
    assert_eq!((frost.rating10, frost.votes), (83, 700_000));
}

#[test]
fn indice_corrompido_ou_de_outra_versao_e_recusado() {
    assert!(match_index(&gz("outra coisa\n")[..], needed(&[]), 2026, 0).is_err());
    let z = gz("TNIDX1\n");
    assert!(match_index(&z[..z.len() - 12], needed(&[]), 2026, 0).is_err());
}

#[test]
fn fila_so_com_chaves_novas() {
    let mut n = needed(&[
        (Kind::Movie, "Frost"),
        (Kind::Movie, "Alien"),
        (Kind::Series, "Dark"),
    ]);
    let seen: std::collections::HashSet<(Kind, String)> =
        [(Kind::Movie, "frost|0".to_string())].into();
    n.retain(|k, key| !seen.contains(&(k, key.to_string())));
    let mut left: Vec<_> = n.keys().map(|(_, k)| k).collect();
    left.sort();
    assert_eq!(left, ["alien|0", "dark|0"]);
}

#[test]
fn contagem_filtrada_incremental_preserva_categorias_ignoradas() {
    use iptv_ratings::{Kind, NeededSet};
    let mut set = NeededSet::new();
    assert!(set.add_if(Kind::Movie, "Alpha", None, "Drama", |_, _| true));
    assert_eq!(set.len(), 1);
    assert!(!set.add_if(Kind::Movie, "Alpha", None, "ADULTOS", |_, _| true));
    assert_eq!(set.len(), 0);
    assert!(set.add_if(Kind::Movie, "Alpha", None, "Drama", |_, _| true));
    assert_eq!(set.len(), 0);
    assert!(!set.add_if(Kind::Movie, "Beta", None, "Drama", |_, _| false));
    assert_eq!(set.len(), 0);
    set.add(Kind::Movie, "Gamma", None, "Drama");
    set.retain(|_, key| key.starts_with("gamma"));
    assert_eq!(set.len(), 1);
}
