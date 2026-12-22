// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Cliente da API `player_api.php` (Xtream Codes) sobre [`HttpClient`].

use std::io::{BufReader, Read};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use iptv_core::limits::ResourceKind;
use iptv_core::model::{Source, SourceKind};
use iptv_core::xtream::{
    AuthResponse, ShortEpg, XtCategory, XtLiveStream, XtSeries, XtSeriesInfo, XtVod,
};
use serde::de::{self, DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use url::Url;

use crate::client::{HttpClient, RequestOpts};
use crate::error::{map_io, NetError};

/// Cliente de um painel Xtream. A senha vem do cofre de segredos e fica só em memória.
pub struct XtreamClient<'a> {
    http: &'a HttpClient,
    base: Url,
    username: String,
    password: String,
    opts: RequestOpts,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl<'a> XtreamClient<'a> {
    pub fn new(http: &'a HttpClient, source: &Source, password: &str) -> Result<Self, NetError> {
        if source.kind != SourceKind::Xtream {
            return Err(NetError::Unsupported("a fonte não é Xtream".into()));
        }
        let base = Url::parse(source.url.trim().trim_end_matches('/'))
            .map_err(|e| NetError::Parse(e.to_string()))?;
        Ok(Self {
            http,
            base,
            username: source.username.clone().unwrap_or_default(),
            password: password.to_string(),
            opts: RequestOpts::for_source(source),
            cancel: None,
        })
    }

    /// Com este sinalizador, cancelar interrompe os downloads de catálogo em andamento.
    pub fn with_cancel(mut self, cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.cancel = Some(std::sync::Arc::clone(cancel));
        self
    }

    /// Define o `Referer` enviado ao painel.
    pub fn with_referer(mut self, referer: &str) -> Self {
        self.opts.referer = Some(referer.to_string());
        self
    }

    /// Monta `{base}/player_api.php?username=..&password=..[&action=..][&k=v...]`.
    fn api_url(&self, action: Option<&str>, extra: &[(&str, &str)]) -> String {
        let mut u = self.base.clone();
        {
            let mut segs = u
                .path_segments_mut()
                .expect("URL http(s) sempre tem segmentos");
            segs.pop_if_empty().push("player_api.php");
        }
        {
            let mut q = u.query_pairs_mut();
            q.append_pair("username", &self.username);
            q.append_pair("password", &self.password);
            if let Some(a) = action {
                q.append_pair("action", a);
            }
            for (k, v) in extra {
                q.append_pair(k, v);
            }
        }
        u.to_string()
    }

    fn fetch_value(
        &self,
        action: Option<&str>,
        extra: &[(&str, &str)],
    ) -> Result<serde_json::Value, NetError> {
        self.fetch_value_with(action, extra, false)
    }

    fn fetch_value_with(
        &self,
        action: Option<&str>,
        extra: &[(&str, &str)],
        bulk: bool,
    ) -> Result<serde_json::Value, NetError> {
        let url = self.api_url(action, extra);
        let bytes = if bulk {
            self.http.get_bytes_bulk(&url, &self.opts, self.cancel.as_ref())?
        } else {
            self.http.get_bytes(&url, &self.opts)?
        };
        serde_json::from_slice(&bytes).map_err(|e| NetError::Parse(e.to_string()))
    }

    /// Listas vazias aparecem como `[]`, `{}`, `false` ou `null`, conforme o painel.
    /// Catálogos grandes são desserializados em fluxo direto do leitor HTTP, sem acumular o JSON
    /// inteiro nem montar `serde_json::Value` na memória.
    fn fetch_list<T: DeserializeOwned>(
        &self,
        action: &str,
        extra: &[(&str, &str)],
    ) -> Result<Vec<T>, NetError> {
        let bulk = matches!(action, "get_live_streams" | "get_vod_streams" | "get_series");
        let url = self.api_url(Some(action), extra);
        let reader = if bulk {
            self.http
                .get_bulk_reader(&url, &self.opts, ResourceKind::Json, self.cancel.as_ref())?
        } else {
            self.http.get(&url, &self.opts)?
        };
        stream_json_list(reader)
    }

    /// `player_api.php` sem `action`: dados da conta e do servidor.
    pub fn authenticate(&self) -> Result<AuthResponse, NetError> {
        let v = self.fetch_value(None, &[])?;
        serde_json::from_value(v).map_err(|e| NetError::Parse(e.to_string()))
    }

    pub fn live_categories(&self) -> Result<Vec<XtCategory>, NetError> {
        self.fetch_list("get_live_categories", &[])
    }

    pub fn live_streams(&self, category_id: Option<&str>) -> Result<Vec<XtLiveStream>, NetError> {
        match category_id {
            Some(c) => self.fetch_list("get_live_streams", &[("category_id", c)]),
            None => self.fetch_list("get_live_streams", &[]),
        }
    }

    pub fn vod_categories(&self) -> Result<Vec<XtCategory>, NetError> {
        self.fetch_list("get_vod_categories", &[])
    }

    pub fn vod_streams(&self, category_id: Option<&str>) -> Result<Vec<XtVod>, NetError> {
        match category_id {
            Some(c) => self.fetch_list("get_vod_streams", &[("category_id", c)]),
            None => self.fetch_list("get_vod_streams", &[]),
        }
    }

    pub fn series_categories(&self) -> Result<Vec<XtCategory>, NetError> {
        self.fetch_list("get_series_categories", &[])
    }

    pub fn series(&self, category_id: Option<&str>) -> Result<Vec<XtSeries>, NetError> {
        match category_id {
            Some(c) => self.fetch_list("get_series", &[("category_id", c)]),
            None => self.fetch_list("get_series", &[]),
        }
    }

    pub fn series_info(&self, series_id: i64) -> Result<XtSeriesInfo, NetError> {
        let v = self.series_info_raw(series_id)?;
        serde_json::from_value(v).map_err(|e| NetError::Parse(e.to_string()))
    }

    /// `get_series_info`: JSON bruto para extrair metadados ricos além dos episódios.
    pub fn series_info_raw(&self, series_id: i64) -> Result<serde_json::Value, NetError> {
        let id = series_id.to_string();
        self.fetch_value(Some("get_series_info"), &[("series_id", &id)])
    }

    /// `get_vod_info`: JSON bruto (o formato varia muito entre painéis); o chamador extrai
    /// `info.plot`, `info.releasedate`, `info.duration_secs`, `info.movie_image`.
    pub fn vod_info_raw(&self, vod_id: i64) -> Result<serde_json::Value, NetError> {
        let id = vod_id.to_string();
        self.fetch_value(Some("get_vod_info"), &[("vod_id", &id)])
    }

    pub fn short_epg(&self, stream_id: i64, limit: Option<u32>) -> Result<ShortEpg, NetError> {
        let id = stream_id.to_string();
        let lim = limit.map(|l| l.to_string());
        let mut extra: Vec<(&str, &str)> = vec![("stream_id", &id)];
        if let Some(l) = lim.as_deref() {
            extra.push(("limit", l));
        }
        let v = self.fetch_value(Some("get_short_epg"), &extra)?;
        serde_json::from_value(v).map_err(|e| NetError::Parse(e.to_string()))
    }
}

struct CaptureReader<R> {
    inner: R,
    err: Arc<Mutex<Option<NetError>>>,
}

impl<R: Read> Read for CaptureReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.inner.read(buf) {
            Ok(n) => Ok(n),
            Err(e) => {
                *self.err.lock().unwrap_or_else(|p| p.into_inner()) = Some(map_io(&e));
                Err(e)
            }
        }
    }
}

struct StreamListVisitor<T>(PhantomData<T>);

impl<'de, T: DeserializeOwned> Visitor<'de> for StreamListVisitor<T> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("array JSON (ou {}, false, null para lista vazia)")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
        let mut out = Vec::new();
        while let Some(elem) = seq.next_element::<T>()? {
            out.push(elem);
        }
        Ok(out)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Vec<T>, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Vec::new())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_unit<E: de::Error>(self) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_none<E: de::Error>(self) -> Result<Vec<T>, E> {
        Ok(Vec::new())
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Vec<T>, D::Error> {
        d.deserialize_any(self)
    }
}

/// Desserializa um array JSON em fluxo diretamente de `reader`, item a item, preservando erros de rede/teto.
pub(crate) fn stream_json_list<T: DeserializeOwned>(reader: Box<dyn Read + Send>) -> Result<Vec<T>, NetError> {
    let err_slot = Arc::new(Mutex::new(None));
    let cap = CaptureReader { inner: reader, err: Arc::clone(&err_slot) };
    let mut de = serde_json::Deserializer::from_reader(BufReader::new(cap));
    let parsed = de
        .deserialize_any(StreamListVisitor::<T>(PhantomData))
        .and_then(|list| de.end().map(|()| list));
    match parsed {
        Ok(list) => Ok(list),
        Err(e) => {
            if let Some(net_err) = err_slot.lock().unwrap_or_else(|p| p.into_inner()).take() {
                return Err(net_err);
            }
            Err(NetError::Parse(e.to_string()))
        }
    }
}
