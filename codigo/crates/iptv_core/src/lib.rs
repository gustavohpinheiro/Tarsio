//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Núcleo puro do player IPTV (sem I/O de rede ou de disco).
//!
//! Todos os módulos recebem dados já lidos (bytes, `&str`, `BufRead`) e devolvem
//! estruturas de domínio. Efeitos colaterais ficam a cargo das camadas superiores.

pub mod aliases;
pub mod account;
pub mod altserver;
pub mod access;
pub mod audio;
pub mod avatar;
pub mod catchup;
pub mod categories;
pub mod cloud_backup;
pub mod source_selection;
pub mod source_status;
pub mod versions;
pub mod votes;
pub mod pin_throttle;
pub mod config_export;
pub mod convenience;
pub mod diagnostics;
pub mod epg;
pub mod epg_topics;
pub mod episode;
pub mod favorites;
pub mod gzip_tolerante;
pub mod hls;
pub mod limits;
pub mod m3u;
pub mod m3u_catalog;
pub mod metadata;
pub mod model;
pub mod netpolicy;
pub mod playback;
pub mod quality;
pub mod recommendations;
pub mod recording;
pub mod resume;
pub mod retry;
pub mod search;
pub mod secrets;
pub mod timeutil;
pub mod tracks;
pub mod xmltv;
pub mod xmltv_stream;
pub mod xtream;
