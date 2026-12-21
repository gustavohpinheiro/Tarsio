//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Notas do IMDb para o catálogo do Tarsio (Rust puro; nativo e wasm32).
//!
//! Fonte única: as bases públicas não comerciais em <https://datasets.imdbws.com/>
//! (`title.akas`, `title.basics`, `title.ratings`). O aparelho nunca guarda a base inteira: o
//! catálogo diz quais chaves interessam e as três bases passam em fluxo (gzip) por
//! [`RatingsJob`], que só retém os candidatos.
//!
//! Informações cortesia do IMDb (<https://www.imdb.com>). Usado com permissão.

pub mod genres;
pub mod gz;
pub mod job;
pub mod matcher;
pub mod text;
pub mod tmdb;

pub use genres::{hints_for, is_skipped_category, Hints};
pub use job::{
    item_key, match_index, storage_key, DataFile, IndexStats, JobProgress, NeededItem, NeededSet, RatingsJobBuilder, RatingsFinishJob,
    RatingRecord, RatingStats, RatingUpdate, RatingsJob, RatingsOnlyJob, RatingsResult,
    DEFAULT_BASE, INDEX_MAGIC, INDEX_MIN_VOTES,
};
pub use matcher::{pick, Candidate, Confidence, Kind};
pub use text::{clean_title, index_key, normalize, series_name, Cleaned};
pub use tmdb::{TmdbItem, TmdbRecord};

/// Texto de atribuição exigido pelo IMDb onde as notas aparecem.
pub const ATTRIBUTION: &str =
    "Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.";
/// Aviso de uso (as bases são só para uso pessoal e não comercial).
pub const NON_COMMERCIAL: &str = "Dados do IMDb usados apenas para fins pessoais e não comerciais.";
/// Aviso do tamanho do download (os três arquivos juntos).
pub const DOWNLOAD_ESTIMATE_MB: u32 = 770;

/// Tamanho-alvo do índice local, em MB.
pub const INDEX_TARGET_MB: u32 = 25;
