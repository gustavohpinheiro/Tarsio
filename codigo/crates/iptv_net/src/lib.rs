//! Camada de rede (bloqueante) do player IPTV.
//!
//! Toda requisição passa antes por [`iptv_core::netpolicy`] (HTTP simples só para hosts das
//! fontes) e por uma lista de hosts permitidos (só fontes cadastradas e hosts liberados
//! explicitamente). Violações são recusadas **antes** de abrir qualquer socket.

pub mod client;
pub mod dns;
pub mod error;
pub mod xtream_client;

pub use client::{CancelReader, HttpClient, NetConfig, RequestOpts};
pub use dns::{ConfigurableResolver, DnsHandle, DnsMode};
pub use error::NetError;
pub use xtream_client::XtreamClient;
