// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use iptv_core::metadata::{
    CastMember, EpisodeMeta, MediaMetadata, MetadataKind, MetadataOrigin, SeasonMeta,
    TMDB_MAX_CACHE_SECS,
};
use iptv_store::Store;

#[test]
fn salva_le_expira_em_30_dias_e_limpa_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.sqlite");
    let mut st = Store::open(&path).unwrap();

    let mut meta = MediaMetadata::empty(MetadataKind::Vod, 1_000);
    meta.origin = MetadataOrigin::Merged;
    meta.tmdb_fetched_at = 1_000;
    meta.tmdb_id = Some(603);
    meta.title = Some("The Grid".into());
    meta.genres = vec!["Ação".into(), "Ficção científica".into()];
    meta.genre_ids = vec![28, 878];
    meta.directors = vec!["Lana Wachowski".into(), "Lilly Wachowski".into()];
    meta.cast.push(CastMember {
        tmdb_id: None,
        name: "Keanu Reeves".into(),
        character: Some("Neo".into()),
        photo: Some("/rRdru6REr9i3WIHv2mntpcgxnoY.jpg".into()),
    });
    meta.trailer_youtube_key = Some("vKQi3bBA1y8".into());
    meta.seasons.push(SeasonMeta {
        season: 1,
        name: Some("Temporada 1".into()),
        overview: Some("Resumo".into()),
        air_date: None,
        poster: None,
        tmdb_loaded: true,
        episodes: vec![EpisodeMeta {
            season: 1,
            number: 1,
            name: Some("Piloto".into()),
            overview: Some("Abertura".into()),
            rating: Some(8.4),
            still: Some("/ep1.jpg".into()),
            duration_secs: Some(2700),
            air_date: None,
        }],
    });

    st.save_media_metadata(MetadataKind::Vod, "src1", "vod1", &meta, Some(1_000))
        .unwrap();

    let got = st
        .get_media_metadata(MetadataKind::Vod, "src1", "vod1", Some(1_000 + 86_400))
        .unwrap()
        .expect("cache dentro da validade de 30 dias");
    assert_eq!(got.tmdb_id, Some(603));
    assert_eq!(got.cast[0].name, "Keanu Reeves");
    assert_eq!(got.trailer_youtube_key.as_deref(), Some("vKQi3bBA1y8"));

    // Após 30 dias segue servindo offline como fallback, embora marcada como vencida (`!is_fresh`)
    let stale_ts = 1_000 + 31 * 86_400;
    let stale = st
        .get_media_metadata(MetadataKind::Vod, "src1", "vod1", Some(stale_ts))
        .unwrap()
        .expect("entrada vencida segue disponivel offline");
    assert!(!stale.is_fresh(stale_ts));
    assert_eq!(stale.tmdb_id, Some(603));

    // Após 180 dias (6 meses), dados do TMDb expiram e não são mais retornados
    let expired_ts = 1_000 + TMDB_MAX_CACHE_SECS + 1;
    assert!(st
        .get_media_metadata(MetadataKind::Vod, "src1", "vod1", Some(expired_ts))
        .unwrap()
        .is_none());
    assert_eq!(st.purge_expired_tmdb_metadata(expired_ts).unwrap(), 1);

    // TV que liga com a data de fábrica (2020) não apaga o que foi gravado em 2026
    let saved_at = 1_797_000_000;
    let mut recent = meta.clone();
    recent.fetched_at = saved_at;
    recent.tmdb_fetched_at = saved_at;
    st.save_media_metadata(MetadataKind::Vod, "src1", "vod_2026", &recent, Some(saved_at)).unwrap();
    assert_eq!(st.purge_expired_tmdb_metadata(1_577_836_800).unwrap(), 0);
    assert!(st.get_media_metadata(MetadataKind::Vod, "src1", "vod_2026", Some(saved_at)).unwrap().is_some());

    // Cache negativo de busca (7 dias) persiste
    let mut missed = MediaMetadata::empty(MetadataKind::Vod, 2_000);
    missed.tmdb_search_missed_at = Some(2_000);
    st.save_media_metadata(MetadataKind::Vod, "src1", "vod_miss", &missed, Some(2_000))
        .unwrap();
    let loaded_miss = st
        .get_media_metadata(MetadataKind::Vod, "src1", "vod_miss", Some(2_000 + 86_400))
        .unwrap()
        .unwrap();
    assert!(loaded_miss.has_negative_search(2_000 + 6 * 86_400));
    assert!(!loaded_miss.has_negative_search(2_000 + 8 * 86_400));

    // Limpeza manual
    st.save_media_metadata(MetadataKind::Vod, "src1", "vod2", &meta, Some(2_000))
        .unwrap();
    st.clear_media_metadata().unwrap();
    assert!(st
        .get_media_metadata(MetadataKind::Vod, "src1", "vod2", Some(2_010))
        .unwrap()
        .is_none());
}

#[test]
fn abertura_do_banco_descarta_dados_do_tmdb_com_mais_de_180_dias() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.sqlite");
    {
        let mut st = Store::open(&path).unwrap();
        // gravados em 1970: bem mais velhos que 180 dias na abertura seguinte
        let mut tmdb = MediaMetadata::empty(MetadataKind::Vod, 1_000);
        tmdb.origin = MetadataOrigin::Merged;
        tmdb.tmdb_fetched_at = 1_000;
        tmdb.tmdb_id = Some(7);
        tmdb.genre_ids = vec![28];
        tmdb.directors = vec!["Direção".into()];
        st.save_media_metadata(MetadataKind::Vod, "src", "velho", &tmdb, Some(1_000)).unwrap();
        // só do provedor: não é dado do TMDb, permanece
        let provider = MediaMetadata::empty(MetadataKind::Vod, 1_000);
        st.save_media_metadata(MetadataKind::Vod, "src", "provedor", &provider, Some(1_000)).unwrap();
        assert!(st.item_taste(MetadataKind::Vod, "src", "velho").unwrap().is_some());
    }
    let st = Store::open(&path).unwrap();
    assert!(st.get_media_metadata(MetadataKind::Vod, "src", "velho", None).unwrap().is_none());
    assert!(st.item_taste(MetadataKind::Vod, "src", "velho").unwrap().is_none());
    assert!(st.get_media_metadata(MetadataKind::Vod, "src", "provedor", None).unwrap().is_some());
}
