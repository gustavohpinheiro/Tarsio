// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Cliente nativo do TMDb para a confirmação pela capa (`iptv_ratings::tmdb`): HTTPS pelo mesmo
//! DNS/política de rede do app, no máximo 20 requisições por segundo (balde de fichas), nova
//! tentativa em 429 respeitando `Retry-After` e vários trabalhadores para esconder a latência.
//!
//! A chave (v3, 32 hex, ou token v4 `eyJ...`) nunca aparece em mensagens de erro nem em logs.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use iptv_ratings::tmdb::{self, Fetcher, Outcome, TmdbItem, MAX_REQUESTS_PER_SEC};

use crate::client::{HttpClient, NetConfig};
use crate::error::NetError;

/// Mensagem de [`Fetcher::get`] quando o usuário cancelou.
pub const ERR_CANCELLED: &str = "cancelado";
/// Mensagem de [`Fetcher::get`] quando a chave foi recusada (401).
pub const ERR_KEY: &str = "chave_invalida";
const ERR_REJECTED: &str = "consulta_recusada";

/// Tentativas por requisição (429 e erros transitórios).
const MAX_TRIES: u32 = 6;
/// Teto da espera honrando `Retry-After`.
const MAX_RETRY_WAIT: Duration = Duration::from_secs(60);
/// Falhas seguidas (de itens diferentes) que encerram o trabalho.
const MAX_CONSECUTIVE_FAILURES: u32 = 25;

/// Falha do trabalho.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TmdbError {
    #[error("chave do TMDb recusada")]
    InvalidKey,
    #[error("consulta TMDb recusada")]
    Rejected,
    #[error("cancelado")]
    Cancelled,
    #[error("rede: {0}")]
    Net(String),
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Balde de fichas: no máximo `rate` requisições por segundo, rajada de até `burst`.
struct Limiter {
    rate: f64,
    burst: f64,
    tokens: f64,
    at: Instant,
}

impl Limiter {
    fn new(rate: f64) -> Limiter {
        let rate = rate.max(0.01);
        Limiter {
            rate,
            burst: (rate / 4.0).max(1.0),
            tokens: 1.0,
            at: Instant::now(),
        }
    }

    /// Quanto esperar para pegar uma ficha (já a consome).
    fn take(&mut self) -> Duration {
        let now = Instant::now();
        self.tokens = (self.tokens + (now - self.at).as_secs_f64() * self.rate).min(self.burst);
        self.at = now;
        self.tokens -= 1.0;
        if self.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.tokens / self.rate)
        }
    }
}

/// Cliente do TMDb. Pode ser compartilhado entre threads.
pub struct TmdbClient {
    http: HttpClient,
    base: String,
    key: String,
    bearer: bool,
    relay: bool,
    scan: bool,
    limiter: Mutex<Limiter>,
    requests: AtomicU64,
    retries: AtomicU64,
    cancel: std::sync::Arc<AtomicBool>,
}

fn is_bearer(key: &str) -> bool {
    key.starts_with("eyJ")
}

impl TmdbClient {
    /// `cfg` compartilha o DNS escolhido pelo usuário. `cancel` interrompe esperas e requisições.
    pub fn new(cfg: &NetConfig, key: &str, cancel: std::sync::Arc<AtomicBool>) -> TmdbClient {
        Self::with_base(cfg, key, cancel, tmdb::API_BASE, MAX_REQUESTS_PER_SEC)
    }

    /// Como [`TmdbClient::new`], com outra base (testes) e outro limite por segundo.
    pub fn with_base(
        cfg: &NetConfig,
        key: &str,
        cancel: std::sync::Arc<AtomicBool>,
        base: &str,
        rate: u32,
    ) -> TmdbClient {
        let mut cfg = cfg.clone();
        cfg.timeout = Duration::from_secs(30);
        let mut http = HttpClient::new(&[], cfg);
        if let Some(h) = url::Url::parse(base)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
        {
            http.allow_host(&h);
        }
        let key = key.trim().to_string();
        TmdbClient {
            http,
            base: base.trim_end_matches('/').to_string(),
            bearer: is_bearer(&key),
            relay: false,
            scan: false,
            key,
            limiter: Mutex::new(Limiter::new(f64::from(rate))),
            requests: AtomicU64::new(0),
            retries: AtomicU64::new(0),
            cancel,
        }
    }

    /// Cliente sem chave: a autenticação fica no proxy do aplicativo.
    pub fn with_relay(cfg: &NetConfig, cancel: std::sync::Arc<AtomicBool>, base: &str) -> TmdbClient {
        let mut client = Self::with_base(cfg, "", cancel, base, 1);
        client.relay = true;
        client.limiter = Mutex::new(Limiter::new(0.4));
        client
    }

    /// Consulta de segundo plano sujeita ao orçamento separado do servidor.
    pub fn with_relay_scan(cfg: &NetConfig, cancel: std::sync::Arc<AtomicBool>, base: &str) -> TmdbClient {
        let mut client = Self::with_relay(cfg, cancel, base);
        client.scan = true;
        client
    }

    /// Requisições feitas (inclui as repetidas).
    pub fn requests(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    /// Repetições por 429/erro transitório.
    pub fn retries(&self) -> u64 {
        self.retries.load(Ordering::Relaxed)
    }

    fn sleep(&self, d: Duration) -> Result<(), TmdbError> {
        let end = Instant::now() + d;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(TmdbError::Cancelled);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }

    fn url(&self, path: &str) -> String {
        if self.scan {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{}{path}{sep}tarsio_class=scan", self.base)
        } else if self.bearer || self.relay {
            format!("{}{path}", self.base)
        } else {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{}{path}{sep}api_key={}", self.base, self.key)
        }
    }

    /// GET de `path` (com consulta, sem a chave). `Ok(None)` = 404.
    pub fn fetch(&self, path: &str) -> Result<Option<String>, TmdbError> {
        self.fetch_attempts(path, MAX_TRIES)
    }

    /// Confirma se o serviço responde sem depender do cache de configuração do proxy.
    pub fn probe(&self) -> bool {
        let path = if self.relay { "/configuration?tarsio_probe=1" } else { "/configuration" };
        matches!(self.fetch_attempts(path, 1), Ok(Some(_)))
    }

    fn fetch_attempts(&self, path: &str, max_tries: u32) -> Result<Option<String>, TmdbError> {
        let url = self.url(path);
        let auth = format!("Bearer {}", self.key);
        let headers: Vec<(&str, &str)> = if self.bearer {
            vec![
                ("Authorization", auth.as_str()),
                ("Accept", "application/json"),
            ]
        } else {
            vec![("Accept", "application/json")]
        };
        let mut last = NetError::Http(0);
        for attempt in 0..max_tries {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(TmdbError::Cancelled);
            }
            let wait = lock(&self.limiter).take();
            self.sleep(wait)?;
            self.requests.fetch_add(1, Ordering::Relaxed);
            match self.http.get_api(&url, &headers) {
                Ok(r) => match r.status {
                    200..=299 => {
                        return Ok(Some(String::from_utf8_lossy(&r.body).into_owned()));
                    }
                    404 => return Ok(None),
                    400 | 422 if self.relay => return Ok(None),
                    401 => return Err(TmdbError::InvalidKey),
                    429 => {
                        if attempt + 1 == max_tries { last = NetError::Http(429); break; }
                        self.retries.fetch_add(1, Ordering::Relaxed);
                        let secs = r.retry_after.unwrap_or(2u64 << attempt.min(4)).max(1);
                        self.sleep(Duration::from_secs(secs).min(MAX_RETRY_WAIT))?;
                        last = NetError::Http(429);
                    }
                    500..=599 => {
                        if attempt + 1 == max_tries { last = NetError::Http(r.status); break; }
                        self.retries.fetch_add(1, Ordering::Relaxed);
                        self.sleep(Duration::from_secs(1u64 << attempt.min(4)))?;
                        last = NetError::Http(r.status);
                    }
                    400..=499 => return Err(TmdbError::Rejected),
                    s => return Err(TmdbError::Net(NetError::Http(s).to_string())),
                },
                Err(e) => {
                    if attempt + 1 == max_tries { last = e; break; }
                    self.retries.fetch_add(1, Ordering::Relaxed);
                    self.sleep(Duration::from_secs(1u64 << attempt.min(3)))?;
                    last = e;
                }
            }
        }
        Err(TmdbError::Net(last.to_string()))
    }

    /// Confere se a chave funciona (`/configuration`).
    pub fn test_key(&self) -> Result<(), TmdbError> {
        self.fetch(tmdb::TEST_PATH)?
            .map(|_| ())
            .ok_or_else(|| TmdbError::Net("resposta inesperada".into()))
    }
}

impl Fetcher for TmdbClient {
    fn get(&self, path: &str) -> Result<Option<String>, String> {
        self.fetch(path).map_err(|e| match e {
            TmdbError::Cancelled => ERR_CANCELLED.to_string(),
            TmdbError::InvalidKey => ERR_KEY.to_string(),
            TmdbError::Rejected => ERR_REJECTED.to_string(),
            TmdbError::Net(m) => m,
        })
    }
}

/// Totais de [`check_items`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckSummary {
    pub done: u32,
    pub confirmed: u32,
    pub not_found: u32,
    /// Itens que falharam (rede) e não foram gravados: voltam à fila na próxima vez.
    pub failed: u32,
}

/// Confere `items` com `workers` threads (o limite por segundo vale para todas juntas).
/// `on_result(item, resultado, requisições)` roda na thread que chamou, em ordem de conclusão.
/// Chave recusada ou muitas falhas seguidas encerram com erro; o que já foi entregue vale.
pub fn check_items(
    client: &TmdbClient,
    items: Vec<TmdbItem>,
    workers: usize,
    on_result: &mut dyn FnMut(&TmdbItem, &Outcome, u32),
) -> Result<CheckSummary, TmdbError> {
    let workers = workers.clamp(1, 16);
    let next = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let (tx, rx) = channel::<(usize, Result<(Outcome, u32), String>)>();
    let mut summary = CheckSummary::default();
    let mut fatal: Option<TmdbError> = None;
    let mut streak = 0u32;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let (items, next, stop) = (&items, &next, &stop);
            scope.spawn(move || loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                let Some(item) = items.get(i) else { return };
                let r = tmdb::run_item(client, item.clone());
                if tx.send((i, r)).is_err() {
                    return;
                }
            });
        }
        drop(tx);
        for (i, r) in rx {
            match r {
                Ok((o, reqs)) => {
                    streak = 0;
                    summary.done += 1;
                    match &o {
                        Outcome::Confirmed(_) => summary.confirmed += 1,
                        Outcome::NotFound => summary.not_found += 1,
                    }
                    on_result(&items[i], &o, reqs);
                }
                Err(m) => {
                    if fatal.is_some() {
                        continue;
                    }
                    if m == ERR_CANCELLED {
                        fatal = Some(TmdbError::Cancelled);
                    } else if m == ERR_KEY {
                        fatal = Some(TmdbError::InvalidKey);
                    } else if m == ERR_REJECTED {
                        fatal = Some(TmdbError::Rejected);
                    } else {
                        summary.failed += 1;
                        streak += 1;
                        if streak >= MAX_CONSECUTIVE_FAILURES {
                            fatal = Some(TmdbError::Net(m));
                        }
                    }
                    if fatal.is_some() {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
    });
    match fatal {
        Some(e) => Err(e),
        None => Ok(summary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_ratings::Kind;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    /// Servidor falso: responde por caminho (sem a chave) e conta chamadas.
    struct Fake {
        base: String,
        hits: Arc<AtomicUsize>,
        keys_seen: Arc<Mutex<Vec<String>>>,
    }

    fn serve(
        route: impl Fn(&str, usize) -> (u16, Option<String>, String) + Send + 'static,
    ) -> Fake {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let keys_seen = Arc::new(Mutex::new(Vec::new()));
        let (h, k) = (hits.clone(), keys_seen.clone());
        std::thread::spawn(move || {
            for req in server.incoming_requests() {
                let n = h.fetch_add(1, Ordering::SeqCst);
                let url = req.url().to_string();
                let (path, key) = match url.split_once("api_key=") {
                    Some((p, k)) => (p.trim_end_matches(['&', '?']).to_string(), k.to_string()),
                    None => (url.clone(), String::new()),
                };
                k.lock().unwrap().push(key);
                let (status, retry, body) = route(&path, n);
                let mut resp = tiny_http::Response::from_string(body).with_status_code(status);
                if let Some(r) = retry {
                    resp = resp.with_header(
                        tiny_http::Header::from_bytes(&b"Retry-After"[..], r.as_bytes()).unwrap(),
                    );
                }
                let _ = req.respond(resp);
            }
        });
        Fake {
            base: format!("http://127.0.0.1:{port}/3"),
            hits,
            keys_seen,
        }
    }

    fn client(f: &Fake, key: &str, rate: u32) -> TmdbClient {
        TmdbClient::with_base(
            &NetConfig::default(),
            key,
            Arc::new(AtomicBool::new(false)),
            &f.base,
            rate,
        )
    }

    #[test]
    fn proxy_rejeicoes_permanentes_sao_negativas_e_sonda_nao_usa_cache() {
        let f = serve(|p, _| {
            if p.contains("configuration?tarsio_probe=1") { (200, None, "{}".into()) }
            else if p.contains("movie/1") { (400, None, "{}".into()) }
            else { (422, None, "{}".into()) }
        });
        let c = TmdbClient::with_relay(&NetConfig::default(), Arc::new(AtomicBool::new(false)), &f.base);
        assert!(c.fetch("/movie/1").unwrap().is_none());
        assert!(c.fetch("/movie/2").unwrap().is_none());
        assert!(c.probe());
    }

    #[test]
    fn proxy_nao_envia_chave() {
        let f = serve(|_, _| (200, None, "{}".into()));
        let c = TmdbClient::with_relay(&NetConfig::default(), Arc::new(AtomicBool::new(false)), &f.base);
        assert_eq!(c.fetch("/configuration").unwrap().as_deref(), Some("{}"));
        assert_eq!(f.keys_seen.lock().unwrap().as_slice(), &[String::new()]);
    }

    #[test]
    fn envia_a_chave_e_trata_404() {
        let f = serve(|p, _| {
            if p.ends_with("/movie/1") {
                (200, None, r#"{"id":1}"#.into())
            } else {
                (404, None, "{}".into())
            }
        });
        let c = client(&f, "abc123", 100);
        assert_eq!(c.fetch("/movie/1").unwrap().unwrap(), r#"{"id":1}"#);
        assert!(c.fetch("/movie/2").unwrap().is_none());
        assert!(f.keys_seen.lock().unwrap().iter().all(|k| k == "abc123"));
    }

    #[test]
    fn chave_recusada_e_erro_proprio() {
        let f = serve(|_, _| (401, None, "{}".into()));
        let c = client(&f, "ruim", 100);
        assert_eq!(c.test_key().unwrap_err(), TmdbError::InvalidKey);
        assert_eq!(f.hits.load(Ordering::SeqCst), 1, "401 não repete");
    }

    #[test]
    fn repete_em_429_respeitando_retry_after() {
        let f = serve(|_, n| {
            if n == 0 {
                (429, Some("1".into()), "{}".into())
            } else {
                (200, None, r#"{"ok":true}"#.into())
            }
        });
        let c = client(&f, "k", 100);
        let t = Instant::now();
        assert!(c.fetch("/x").unwrap().is_some());
        assert!(
            t.elapsed() >= Duration::from_millis(900),
            "esperou o Retry-After"
        );
        assert_eq!(f.hits.load(Ordering::SeqCst), 2);
        assert_eq!(c.retries(), 1);
    }

    #[test]
    fn limita_a_taxa() {
        let f = serve(|_, _| (200, None, "{}".into()));
        let c = client(&f, "k", 20);
        let t = Instant::now();
        for _ in 0..21 {
            c.fetch("/x").unwrap();
        }
        // 20/s com rajada de 5: 21 requisições levam >= ~0,75 s
        assert!(
            t.elapsed() >= Duration::from_millis(700),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn token_v4_vai_no_cabecalho() {
        let f = serve(|_, _| (200, None, "{}".into()));
        let c = client(&f, "eyJhbGciOi.token", 100);
        c.fetch("/x").unwrap();
        assert!(f.keys_seen.lock().unwrap().iter().all(|k| k.is_empty()));
    }

    #[test]
    fn confere_itens_em_paralelo() {
        let f = serve(|p, _| {
            if p.starts_with("/3/search/movie") {
                let n: u64 = p
                    .split("query=")
                    .nth(1)
                    .and_then(|r| r.split('&').next())
                    .and_then(|q| q.trim_start_matches('T').parse().ok())
                    .unwrap_or(0);
                (
                    200,
                    None,
                    format!(r#"{{"results":[{{"id":{n},"poster_path":"/p{n}.jpg"}}]}}"#),
                )
            } else if p.starts_with("/3/movie/") {
                let id: u64 = p
                    .trim_start_matches("/3/movie/")
                    .split('?')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                (200, None, format!(r#"{{"id":{id},"imdb_id":"tt{id:07}"}}"#))
            } else {
                (404, None, "{}".into())
            }
        });
        let c = client(&f, "k", 200);
        let items: Vec<TmdbItem> = (1..=12)
            .map(|i| TmdbItem {
                kind: Kind::Movie,
                key: format!("t{i}|0"),
                title: format!("T{i}"),
                year: None,
                poster: format!("/p{i}.jpg"),
            })
            .collect();
        let mut got = Vec::new();
        let s = check_items(&c, items, 4, &mut |it, o, _| {
            if let Outcome::Confirmed(c) = o {
                got.push((it.key.clone(), c.imdb_id.clone().unwrap()));
            }
        })
        .unwrap();
        assert_eq!((s.done, s.confirmed, s.failed), (12, 12, 0));
        got.sort();
        assert_eq!(got.len(), 12);
        assert_eq!(got[0].1.len(), 9);
    }

    #[test]
    fn chave_ruim_encerra_o_trabalho() {
        let f = serve(|_, _| (401, None, "{}".into()));
        let c = client(&f, "k", 200);
        let items: Vec<TmdbItem> = (0..30)
            .map(|i| TmdbItem {
                kind: Kind::Movie,
                key: format!("t{i}|0"),
                title: format!("T{i}"),
                year: None,
                poster: "/p.jpg".into(),
            })
            .collect();
        let e = check_items(&c, items, 4, &mut |_, _, _| {}).unwrap_err();
        assert_eq!(e, TmdbError::InvalidKey);
    }
}
