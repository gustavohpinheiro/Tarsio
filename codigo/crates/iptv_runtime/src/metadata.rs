//! Busca sob demanda e cache de metadados ricos (Xtream + TMDb) no executor nativo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iptv_core::metadata::{
    apply_season_metadata, merge_metadata, parse_tmdb_details, parse_tmdb_season,
    pick_tmdb_search_hit, tmdb_details_path, tmdb_search_path, tmdb_season_path, MediaMetadata,
    MetadataKind, SeasonMeta,
};
use iptv_core::model::SourceKind;
use iptv_net::tmdb::TmdbError;

use crate::error::Result;
use crate::{lock, unix_now, Runtime};

impl Runtime {
    /// Metadados ricos sob demanda (1. cache local 30d; 2. Xtream `get_*_info`; 3. TMDb).
    /// Tolerante a falhas de rede: sem conexão ou sem chave, devolve o que houver localmente.
    pub fn fetch_media_metadata_blocking(
        &self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
        lang: &str,
    ) -> Result<Option<MediaMetadata>> {
        let now = unix_now();
        let mut current = lock(&self.inner.reader).get_media_metadata(kind, source_id, item_id, Some(now))?;
        if current
            .as_ref()
            .is_some_and(|m| m.has_rich_tmdb() && m.is_fresh(now) && (m.cast.is_empty() || m.cast.iter().any(|c| c.tmdb_id.is_some())))
        {
            return Ok(current);
        }
        let Some(seed) = self.catalog_item_seed(kind, source_id, item_id)? else {
            return Ok(current);
        };
        let source = lock(&self.inner.reader).source(source_id)?;
        let is_xtream = source.as_ref().is_some_and(|s| s.kind == SourceKind::Xtream);

        if current.is_none() && is_xtream {
            match kind {
                MetadataKind::Vod => {
                    let _ = self.load_vod_info_blocking(source_id, item_id);
                }
                MetadataKind::Series => {
                    let _ = self.load_series_info_blocking(source_id, item_id);
                }
            }
            current = lock(&self.inner.reader).get_media_metadata(kind, source_id, item_id, Some(now))?;
        }

        if current
            .as_ref()
            .is_some_and(|m| m.has_rich_tmdb() && m.is_fresh(now) && (m.cast.is_empty() || m.cast.iter().any(|c| c.tmdb_id.is_some())))
        {
            return Ok(current);
        }

        let (title, year, cover, base) = (seed.title, seed.year, seed.cover, seed.meta);

        let Some(_key) = self.effective_tmdb_key() else {
            return Ok(current.or(Some(base)));
        };

        let poster_file = cover
            .as_deref()
            .and_then(iptv_ratings::tmdb::poster_path);
        let mut tmdb_id = current
            .as_ref()
            .and_then(|m| m.tmdb_id)
            .or(base.tmdb_id)
            .or_else(|| {
                lock(&self.inner.reader)
                    .tmdb_id_for_item(kind, &title, year)
                    .ok()
                    .flatten()
            });

        if tmdb_id.is_none()
            && current
                .as_ref()
                .is_some_and(|m| m.has_negative_search(now))
        {
            return Ok(current.or(Some(base)));
        }

        if tmdb_id.is_none() {
            let search_title = iptv_ratings::tmdb::search_title(&title);
            let search_year = iptv_ratings::clean_title(&title).year.or(year);
            let path = tmdb_search_path(kind, &search_title, search_year, lang);
            if let Some(body) = self.tmdb_fetch_details(&path) {
                tmdb_id = pick_tmdb_search_hit(
                    &body,
                    &search_title,
                    search_year,
                    poster_file.as_deref(),
                );
                if tmdb_id.is_none() {
                    let mut missed = current.clone().unwrap_or_else(|| base.clone());
                    missed.tmdb_search_missed_at = Some(now);
                    let _ = lock(&self.inner.writer).save_media_metadata(
                        kind,
                        source_id,
                        item_id,
                        &missed,
                        Some(now),
                    );
                    return Ok(Some(missed));
                }
            }
        }

        if let Some(tid) = tmdb_id {
            let path = tmdb_details_path(kind, tid, lang);
            if let Some(body) = self.tmdb_fetch_details(&path) {
                if let Ok(incoming) = parse_tmdb_details(kind, &body, now) {
                    let merged = merge_metadata(current.or(Some(base)), incoming);
                    let _ = lock(&self.inner.writer)
                        .save_media_metadata(kind, source_id, item_id, &merged, Some(now));
                    return Ok(Some(merged));
                }
            }
        }

        Ok(current.or(Some(base)))
    }

    pub fn fetch_person_credits_blocking(&self, id: u64, lang: &str) -> Result<String> {
        if id == 0 { return Err(crate::error::RuntimeError::Invalid("ator sem identificação".into())); }
        if self.effective_tmdb_key().is_none() { return Err(crate::error::RuntimeError::MissingSecret); }
        let lang = if lang.starts_with("pt") { "pt-BR" } else if lang.starts_with("es") { "es-ES" } else { "en-US" };
        self.tmdb_fetch_details(&format!("/person/{id}/combined_credits?language={lang}"))
            .ok_or_else(|| crate::error::RuntimeError::Invalid("não foi possível consultar os créditos".into()))
    }

    /// Busca um endpoint TMDb para detalhes sob demanda: usa a chave do usuário e, se recusada (401),
    /// faz fallback transparente para a chave embutida.
    fn tmdb_fetch_details(&self, path: &str) -> Option<String> {
        let cancel = Arc::new(AtomicBool::new(false));
        if !self.inner.tmdb_user_key_rejected.load(Ordering::Relaxed) {
            if let Some(uk) = self.user_tmdb_key() {
                let client = self.tmdb_client_public(&uk, Arc::clone(&cancel));
                match client.fetch(path) {
                    Ok(v) => return v,
                    Err(TmdbError::InvalidKey) => {
                        self.inner
                            .tmdb_user_key_rejected
                            .store(true, Ordering::Relaxed);
                    }
                    Err(_) => return None,
                }
            }
        }
        if !self
            .inner
            .tmdb_embedded_key_rejected
            .load(Ordering::Relaxed)
        {
            if let Some(ek) = self.embedded_tmdb_key() {
                let client = self.tmdb_client_public(&ek, cancel);
                match client.fetch(path) {
                    Ok(v) => return v,
                    Err(TmdbError::InvalidKey) => {
                        self.inner
                            .tmdb_embedded_key_rejected
                            .store(true, Ordering::Relaxed);
                    }
                    Err(_) => {}
                }
            }
        }
        None
    }

    /// Metadados de uma temporada específica (`/tv/{id}/season/{n}`), sob demanda e em cache.
    pub fn fetch_season_metadata_blocking(
        &self,
        source_id: &str,
        series_id: &str,
        season: u32,
        lang: &str,
    ) -> Result<Option<MediaMetadata>> {
        let now = unix_now();
        let current = lock(&self.inner.reader).get_media_metadata(
            MetadataKind::Series,
            source_id,
            series_id,
            Some(now),
        )?;
        let Some(mut meta) = current else {
            return Ok(None);
        };
        if meta.is_fresh(now)
            && meta
                .seasons
                .iter()
                .any(|s| s.season == season && s.tmdb_loaded)
        {
            return Ok(Some(meta));
        }
        let Some(tid) = meta.tmdb_id else {
            return Ok(Some(meta));
        };
        let path = tmdb_season_path(tid, season, lang);
        if let Some(body) = self.tmdb_fetch_details(&path) {
            if let Ok(sm) = parse_tmdb_season(&body) {
                apply_season_metadata(&mut meta, sm, now);
                let _ = lock(&self.inner.writer).save_media_metadata(
                    MetadataKind::Series,
                    source_id,
                    series_id,
                    &meta,
                    Some(now),
                );
            }
        }
        Ok(Some(meta))
    }

    fn catalog_item_seed(
        &self,
        kind: MetadataKind,
        source_id: &str,
        item_id: &str,
    ) -> Result<Option<CatalogItemSeed>> {
        let now = unix_now();
        let st = lock(&self.inner.reader);
        match kind {
            MetadataKind::Vod => {
                let Some(v) = st.vod(source_id, item_id)? else {
                    return Ok(None);
                };
                let mut m = MediaMetadata::empty(MetadataKind::Vod, now);
                m.title = Some(v.title.clone());
                m.plot = v.plot.clone();
                m.year = v.year;
                m.duration_secs = v.duration_secs;
                m.provider_rating = v.rating;
                m.poster = v.cover.clone();
                m.tmdb_id = st.tmdb_id_for_item(kind, &v.title, v.year).ok().flatten();
                Ok(Some(CatalogItemSeed {
                    title: v.title,
                    year: v.year,
                    cover: v.cover,
                    meta: m,
                }))
            }
            MetadataKind::Series => {
                let Some(s) = st.series(source_id, item_id)? else {
                    return Ok(None);
                };
                let mut m = MediaMetadata::empty(MetadataKind::Series, now);
                m.title = Some(s.title.clone());
                m.plot = s.plot.clone();
                m.provider_rating = s.rating;
                m.poster = s.cover.clone();
                m.tmdb_id = st.tmdb_id_for_item(kind, &s.title, None).ok().flatten();
                let eps = st.episodes(source_id, item_id).unwrap_or_default();
                let mut seasons: Vec<SeasonMeta> = Vec::new();
                for e in eps {
                    let sm = match seasons.last_mut().filter(|x| x.season == e.season) {
                        Some(x) => x,
                        None => {
                            seasons.push(SeasonMeta {
                                season: e.season,
                                name: None,
                                overview: None,
                                air_date: None,
                                poster: None,
                                tmdb_loaded: false,
                                episodes: Vec::new(),
                            });
                            seasons.last_mut().expect("inserido acima")
                        }
                    };
                    sm.episodes.push(iptv_core::metadata::EpisodeMeta {
                        season: e.season,
                        number: e.number,
                        name: Some(e.title),
                        overview: None,
                        rating: None,
                        still: None,
                        duration_secs: e.duration_secs,
                        air_date: None,
                    });
                }
                m.seasons = seasons;
                Ok(Some(CatalogItemSeed {
                    title: s.title,
                    year: None,
                    cover: s.cover,
                    meta: m,
                }))
            }
        }
    }
}

struct CatalogItemSeed {
    title: String,
    year: Option<i32>,
    cover: Option<String>,
    meta: MediaMetadata,
}
