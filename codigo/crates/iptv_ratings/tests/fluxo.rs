// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Três passagens sobre bases sintéticas (gzip pequeno): casamento, fluxo em pedaços e erros.

use std::io::Write;

use flate2::write::GzEncoder;
use flate2::Compression;
use iptv_ratings::{DataFile, Kind, NeededSet, RatingsJob, RatingsOnlyJob};

fn gz(text: &str) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

const AKAS: &str =
    "titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n\
tt0000001\t1\tO Grande Farol\tBR\tpt\t\\N\t\\N\t0\n\
tt0000002\t1\tSentinelas\tBR\tpt\t\\N\t\\N\t0\n\
tt0000003\t1\tThe Silver Falcon\tUS\ten\t\\N\t\\N\t0\n\
tt0000004\t1\tAreia\tBR\tpt\t\\N\t\\N\t0\n\
tt0000005\t1\tAreia\tBR\tpt\t\\N\t\\N\t0\n";

const BASICS: &str = "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n\
tt0000001\tmovie\tThe Lighthouse Keeper\tThe Lighthouse Keeper\t0\t1972\t\\N\t175\tCrime,Drama\n\
tt0000002\tmovie\tThe Sentinels\tThe Sentinels\t0\t2012\t\\N\t143\tAction,Adventure\n\
tt0000003\tmovie\tThe Silver Falcon\tThe Silver Falcon\t0\t2008\t\\N\t152\tAction,Crime\n\
tt0000004\tmovie\tSand\tSand\t0\t1984\t\\N\t137\tAdventure,Sci-Fi\n\
tt0000005\tmovie\tSand\tSand\t0\t2021\t\\N\t155\tAdventure,Sci-Fi\n\
tt0000006\ttvEpisode\tSand\tSand\t0\t2021\t\\N\t10\tDrama\n\
tt0000007\ttvSeries\tDesert Road\tDesert Road\t0\t2008\t2013\t45\tCrime,Drama\n\
tt0000008\tmovie\tSem Nota\tSem Nota\t0\t2000\t\\N\t90\tDrama\n";

const RATINGS: &str = "tconst\taverageRating\tnumVotes\n\
tt0000001\t9.2\t2000000\n\
tt0000002\t8.0\t1400000\n\
tt0000003\t9.0\t2800000\n\
tt0000004\t6.3\t180000\n\
tt0000005\t8.0\t700000\n\
tt0000007\t9.5\t2100000\n";

fn run(needed: NeededSet, chunk: usize) -> iptv_ratings::RatingsResult {
    let mut job = RatingsJob::new(needed, 2026);
    for (f, text) in [
        (DataFile::Akas, AKAS),
        (DataFile::Basics, BASICS),
        (DataFile::Ratings, RATINGS),
    ] {
        job.begin(f).unwrap();
        for c in gz(text).chunks(chunk) {
            job.push(c).unwrap();
        }
        job.end().unwrap();
    }
    job.finish(1_700_000_000).unwrap()
}

fn needed() -> NeededSet {
    let mut n = NeededSet::new();
    n.add(
        Kind::Movie,
        "O Grande Farol (1972) [L]",
        None,
        "FILMES | DRAMA",
    );
    n.add(Kind::Movie, "Sentinelas [HDR]", None, "FILMES | AÇÃO");
    n.add(Kind::Movie, "The Silver Falcon", None, "FILMES | AÇÃO");
    n.add(Kind::Movie, "Areia 2021", None, "FILMES | FICÇÃO E FANTASIA");
    n.add(Kind::Movie, "Areia 2005", None, "FILMES | FICÇÃO E FANTASIA");
    n.add(Kind::Series, "Desert Road", None, "SÉRIES | DRAMA");
    n.add(Kind::Movie, "Filme Adulto", None, "FILMES | ADULTOS");
    n.add(Kind::Movie, "Sem Nota", None, "FILMES | DRAMA");
    n
}

#[test]
fn casa_por_titulo_original_aka_e_ano() {
    let r = run(needed(), 1 << 20);
    let get = |k: &str| r.records.iter().find(|x| x.key == k).cloned();
    // aka BR + ano 1972
    let g = get("o grande farol|1972").unwrap();
    assert_eq!(
        (g.imdb_id.as_str(), g.rating10, g.votes),
        ("tt0000001", 92, 2_000_000)
    );
    // sem ano: único candidato (aka)
    assert_eq!(get("sentinelas|0").unwrap().imdb_id, "tt0000002");
    // título original em inglês
    assert_eq!(get("the silver falcon|0").unwrap().rating10, 90);
    // ano escolhe entre duas versões
    assert_eq!(get("areia|2021").unwrap().imdb_id, "tt0000005");
    // 2005 não bate com nenhuma (1984/2021): recusa
    assert!(get("areia|2005").is_none());
    // série e item sem nota / adulto fora
    assert_eq!(get("desert road|0").unwrap().rating10, 95);
    assert!(get("sem nota|0").is_none());
    assert!(get("filme adulto|0").is_none());
    assert_eq!(r.stats.movies_matched, 3 + 1);
    assert_eq!(r.stats.series_matched, 1);
    assert_eq!(r.stats.year_rejected, 1);
}

#[test]
fn fluxo_em_pedacos_minusculos_da_o_mesmo_resultado() {
    let a = run(needed(), 1 << 20);
    let b = run(needed(), 7);
    let mut ra = a.records.clone();
    let mut rb = b.records.clone();
    ra.sort_by(|x, y| x.key.cmp(&y.key));
    rb.sort_by(|x, y| x.key.cmp(&y.key));
    assert_eq!(ra, rb);
}

#[test]
fn gzip_truncado_e_ordem_invalida_dao_erro() {
    let mut job = RatingsJob::new(needed(), 2026);
    assert!(job.begin(DataFile::Basics).is_err(), "akas vem primeiro");
    job.begin(DataFile::Akas).unwrap();
    let z = gz(AKAS);
    job.push(&z[..z.len() / 2]).unwrap();
    assert!(job.end().is_err(), "download cortado precisa falhar");
}

#[test]
fn gzip_sem_rodape_completo_falha() {
    let z = gz(AKAS);
    for missing in 1..=8 {
        let mut job = RatingsJob::new(needed(), 2026);
        job.begin(DataFile::Akas).unwrap();
        for chunk in z[..z.len() - missing].chunks(7) { job.push(chunk).unwrap(); }
        assert!(job.end().is_err(), "faltam {missing} bytes do rodapé");
    }
}

#[test]
fn gzip_com_crc_ou_tamanho_corrompido_falha() {
    let z = gz(AKAS);
    for offset in [8, 4] {
        let mut broken = z.clone();
        let index = broken.len() - offset;
        broken[index] ^= 1;
        let mut job = RatingsJob::new(needed(), 2026);
        job.begin(DataFile::Akas).unwrap();
        let mut failed = false;
        for chunk in broken.chunks(7) {
            if job.push(chunk).is_err() { failed = true; break; }
        }
        assert!(failed || job.end().is_err(), "rodapé corrompido aceito");
    }
}

#[test]
fn html_no_lugar_de_tsv_e_rejeitado() {
    let mut full = RatingsJob::new(needed(), 2026);
    full.begin(DataFile::Akas).unwrap();
    full.push(b"<html>erro</html>\n").unwrap();
    assert!(full.end().is_err());
    let mut ratings = RatingsOnlyJob::new(["tt0000001"]);
    ratings.begin().unwrap();
    ratings.push(b"<html>erro</html>\n").unwrap();
    assert!(ratings.end().is_err());
}

#[test]
fn aceita_texto_puro_e_feed_reader() {
    let mut job = RatingsJob::new(needed(), 2026);
    let mut last = 0;
    for (f, text) in [
        (DataFile::Akas, AKAS),
        (DataFile::Basics, BASICS),
        (DataFile::Ratings, RATINGS),
    ] {
        job.feed_reader(f, text.as_bytes(), &mut |n| {
            last = n;
            true
        })
        .unwrap();
    }
    assert!(last > 0);
    assert_eq!(job.finish(1_700_000_000).unwrap().stats.series_matched, 1);
}

#[test]
fn cancelamento_pelo_leitor() {
    let mut job = RatingsJob::new(needed(), 2026);
    let z = gz(AKAS);
    let r = job.feed_reader(DataFile::Akas, &z[..], &mut |_| false);
    assert_eq!(r.unwrap_err(), "cancelado");
}

#[test]
fn matched_len_acompanha_progresso_durante_basics() {
    let mut job = RatingsJob::new(needed(), 2026);
    assert_eq!(job.needed_len(), 7);
    assert_eq!(job.matched_len(), 0);
    job.begin(DataFile::Akas).unwrap();
    job.push(&gz(AKAS)).unwrap();
    job.end().unwrap();
    assert_eq!(job.matched_len(), 0);

    job.begin(DataFile::Basics).unwrap();
    job.push(&gz(BASICS)).unwrap();
    job.end().unwrap();
    // Grande Farol (1972), Sentinelas, The Silver Falcon, Areia (2021), Desert Road, Sem Nota -> 6;
    // Areia 2005 é rejeitada pelo ano (1984/2021) e Filme Adulto foi filtrado.
    assert_eq!(job.matched_len(), 6);
    assert!(job.matched_len() <= job.needed_len());
}

#[test]
fn checkpoint_compacto_retomado_casa_igual_e_valida_fila_e_limite() {
    let mut first = RatingsJob::new(needed(), 2026);
    for (file, data) in [(DataFile::Akas, AKAS), (DataFile::Basics, BASICS)] {
        first.feed_reader(file, &gz(data)[..], &mut |_| true).unwrap();
    }
    assert!(first.checkpoint(16).is_err());
    let checkpoint = first.checkpoint(8 * 1024 * 1024).unwrap();
    let mut changed = RatingsJob::new(NeededSet::new(), 2026);
    assert!(changed.restore_checkpoint(&checkpoint, 8 * 1024 * 1024).is_err());
    let mut resumed = RatingsJob::new(needed(), 2026);
    assert_eq!(resumed.restore_checkpoint(&checkpoint, 8 * 1024 * 1024).unwrap(), 2);
    resumed.feed_reader(DataFile::Ratings, &gz(RATINGS)[..], &mut |_| true).unwrap();
    let mut got = resumed.finish(1_700_000_000).unwrap().records;
    let mut expected = run(needed(), 64).records;
    got.sort_by(|a, b| a.key.cmp(&b.key)); expected.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(got, expected);
}
