// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `GET /__proxy?url=...&ua=...`: network without CORS for the page (covers and logos in this
//! shell), the same route the Android shell and the development server offer.

use std::io::Read;
use std::time::Duration;

const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub struct Proxy {
    agent: ureq::Agent,
}

pub struct Answer {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

fn failure(status: u16) -> Answer {
    Answer { status, content_type: "text/plain".into(), body: Vec::new() }
}

/// What the page reads through the proxy: pictures, playlists, guides, subtitles and JSON.
const ALLOWED_TYPES: &[&str] = &[
    "image/png", "image/jpeg", "image/webp", "image/gif", "image/avif", "image/bmp", "image/x-icon",
    "image/vnd.microsoft.icon", "application/json", "text/plain", "text/xml", "application/xml", "text/vtt",
    "application/x-subrip", "audio/x-mpegurl", "application/x-mpegurl", "application/vnd.apple.mpegurl",
    "application/gzip", "application/x-gzip", "application/octet-stream",
];

/// The type announced to the page: one of the list, otherwise opaque bytes, so that remote content
/// (HTML, scripts, SVG) can never run on the app origin.
pub fn safe_type(remote: &str) -> &'static str {
    let essence = remote.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    ALLOWED_TYPES.iter().find(|t| **t == essence).copied().unwrap_or("application/octet-stream")
}

/// The `url` and `ua` parameters of the request; only http and https are fetched.
pub fn parameters(query: &str) -> Option<(String, Option<String>)> {
    let mut target = None;
    let mut agent = None;
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            "url" => target = Some(value.into_owned()),
            "ua" => agent = Some(value.into_owned()),
            _ => {}
        }
    }
    let target = target?;
    let parsed = url::Url::parse(&target).ok()?;
    matches!(parsed.scheme(), "http" | "https").then_some((target, agent))
}

impl Proxy {
    pub fn new() -> Self {
        // same provider as iptv_net (ring, no C toolchain); rustls marks it deprecated for lacking PQ
        #[allow(deprecated)]
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(60)))
            .proxy(None)
            .tls_config(tls)
            .build();
        Self { agent: config.into() }
    }

    pub fn fetch(&self, query: &str) -> Answer {
        let Some((target, agent)) = parameters(query) else { return failure(400) };
        let mut request = self.agent.get(&target);
        if let Some(agent) = agent.filter(|a| !a.is_empty()) {
            request = request.header("User-Agent", agent);
        }
        let Ok(mut response) = request.call() else { return failure(502) };
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let mut body = Vec::new();
        let read = response.body_mut().as_reader().take(MAX_BYTES + 1).read_to_end(&mut body);
        if read.is_err() || body.len() as u64 > MAX_BYTES {
            return failure(502);
        }
        let content_type = safe_type(&content_type).to_string();
        Answer { status, content_type, body }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_types_keep_their_name() {
        assert_eq!(safe_type("IMAGE/PNG"), "image/png");
        assert_eq!(safe_type("application/json; charset=utf-8"), "application/json");
        for other in ["text/html", "image/svg+xml", "application/javascript", "application/wasm", "text/css", ""] {
            assert_eq!(safe_type(other), "application/octet-stream", "{other}");
        }
    }

    #[test]
    fn only_web_addresses_are_fetched() {
        assert_eq!(
            parameters("url=http%3A%2F%2Fa%2Fb.png&ua=x+y&w=200"),
            Some(("http://a/b.png".into(), Some("x y".into())))
        );
        assert_eq!(parameters("url=file%3A%2F%2F%2Fetc%2Fpasswd"), None);
        assert_eq!(parameters("w=200"), None);
    }
}
