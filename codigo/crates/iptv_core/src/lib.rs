//! Núcleo puro do player IPTV (sem I/O de rede ou de disco).
//!
//! Todos os módulos recebem dados já lidos (bytes, `&str`, `BufRead`) e devolvem
//! estruturas de domínio. Efeitos colaterais ficam a cargo das camadas superiores.

pub mod altserver;
pub mod catchup;
pub mod config_export;
pub mod convenience;
pub mod diagnostics;
pub mod epg;
pub mod epg_topics;
pub mod episode;
pub mod m3u;
pub mod m3u_catalog;
pub mod model;
pub mod netpolicy;
pub mod playback;
pub mod quality;
pub mod recommendations;
pub mod retry;
pub mod search;
pub mod secrets;
pub mod timeutil;
pub mod tracks;
pub mod xmltv;
pub mod xtream;
