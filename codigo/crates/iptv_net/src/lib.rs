//! Copyright (C) 2026 gustavohpinheiro
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Camada de rede (bloqueante) do player IPTV.
//!
//! Toda requisição passa antes por [`iptv_core::netpolicy`] (HTTP simples só para hosts das
//! fontes) e por uma lista de hosts permitidos (só fontes cadastradas e hosts liberados
//! explicitamente). Violações são recusadas **antes** de abrir qualquer socket.

pub mod client;
pub mod diag;
pub mod dns;
pub mod error;
pub mod imdb;
pub mod tmdb;
pub mod xtream_client;

pub use client::{decode_xmltv, decode_xmltv_with, AbortGroup, ConditionalM3u, ConditionalM3uCatalog, ApiReply, CancelReader, Fetched, RawXmltv, ResumePoint, HttpClient, NetConfig, RemoteMeta, RequestOpts};
pub use diag::{set_log_hook, CountingReader, TransferProbe};
pub use dns::{ConfigurableResolver, DnsHandle, DnsMode};
pub use error::NetError;
pub use xtream_client::XtreamClient;
