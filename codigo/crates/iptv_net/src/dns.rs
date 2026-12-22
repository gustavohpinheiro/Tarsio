// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! DNS configurável para as requisições do núcleo (listas, EPG, API Xtream).
//!
//! O usuário pode escolher o resolvedor de nomes por privacidade (DNS sobre HTTPS, que não expõe as
//! consultas à rede local) e por confiabilidade (quando o resolvedor do sistema falha ou responde
//! "host não encontrado"). Aqui o usuário escolhe outro resolvedor:
//!
//! - `Sistema`: `getaddrinfo` (padrão);
//! - `Google (DoH)` e `Cloudflare (DoH)`: DNS sobre HTTPS (JSON), conectando ao resolvedor
//!   pelos IPs conhecidos (sem depender do DNS do sistema) com SNI/certificado do nome real;
//! - `Personalizado`: IPv4 de um resolvedor UDP (`1.1.1.1` ou `9.9.9.9:53`) **ou** uma URL
//!   DoH (`https://dns.exemplo/dns-query`).
//!
//! Respostas ficam em cache pelo TTL (limitado a 30 s–1 h). Qualquer falha cai para o DNS do
//! sistema, então um resolvedor fora do ar nunca piora a situação.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::Error as UreqError;

/// Modo de resolução escolhido pelo usuário.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DnsMode {
    #[default]
    System,
    Google,
    Cloudflare,
    /// IPv4 de resolvedor UDP (`ip[:porta]`) ou URL DoH.
    Custom(String),
}

impl DnsMode {
    /// Reconstrói o modo a partir do que está nos ajustes (`system|google|cloudflare|custom`).
    pub fn from_settings(mode: &str, custom: &str) -> DnsMode {
        match mode.trim().to_ascii_lowercase().as_str() {
            "google" => DnsMode::Google,
            "cloudflare" => DnsMode::Cloudflare,
            "custom" if !custom.trim().is_empty() => DnsMode::Custom(custom.trim().to_string()),
            _ => DnsMode::System,
        }
    }

    /// Identificador gravado nos ajustes.
    pub fn id(&self) -> &'static str {
        match self {
            DnsMode::System => "system",
            DnsMode::Google => "google",
            DnsMode::Cloudflare => "cloudflare",
            DnsMode::Custom(_) => "custom",
        }
    }

    /// Texto do resolvedor personalizado (vazio nos demais modos).
    pub fn custom_text(&self) -> &str {
        match self {
            DnsMode::Custom(s) => s,
            _ => "",
        }
    }
}

/// Como consultar: DoH (URL + IPs para alcançar o servidor) ou UDP direto.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Backend {
    Doh { url: String, bootstrap: Vec<IpAddr> },
    Udp(SocketAddr),
}

fn backend_for(mode: &DnsMode) -> Option<Backend> {
    let ips = |v: &[[u8; 4]]| v.iter().map(|o| IpAddr::V4(Ipv4Addr::from(*o))).collect();
    match mode {
        DnsMode::System => None,
        DnsMode::Google => Some(Backend::Doh {
            url: "https://dns.google/resolve".into(),
            bootstrap: ips(&[[8, 8, 8, 8], [8, 8, 4, 4]]),
        }),
        DnsMode::Cloudflare => Some(Backend::Doh {
            url: "https://cloudflare-dns.com/dns-query".into(),
            bootstrap: ips(&[[1, 1, 1, 1], [1, 0, 0, 1]]),
        }),
        DnsMode::Custom(text) => {
            let t = text.trim();
            if t.starts_with("https://") || t.starts_with("http://") {
                return Some(Backend::Doh {
                    url: t.to_string(),
                    bootstrap: Vec::new(),
                });
            }
            let addr = t.parse::<SocketAddr>().ok().or_else(|| {
                t.parse::<Ipv4Addr>()
                    .ok()
                    .map(|ip| SocketAddr::new(ip.into(), 53))
            })?;
            Some(Backend::Udp(addr))
        }
    }
}

const MIN_TTL: u32 = 30;
const MAX_TTL: u32 = 3600;
const MAX_CACHE: usize = 1024;
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

struct State {
    mode: DnsMode,
    backend: Option<Backend>,
    /// Agente HTTP do DoH (reaproveita a conexão TLS entre consultas).
    doh_agent: Option<ureq::Agent>,
}

struct Shared {
    state: RwLock<State>,
    cache: Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>,
}

/// Configuração de DNS compartilhada (barata de clonar; mudar o modo vale para todos os
/// clientes que a receberam).
#[derive(Clone)]
pub struct DnsHandle {
    inner: Arc<Shared>,
}

impl std::fmt::Debug for DnsHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DnsHandle")
            .field("mode", &self.mode())
            .finish()
    }
}

impl Default for DnsHandle {
    fn default() -> Self {
        Self::new(DnsMode::System)
    }
}

impl DnsHandle {
    pub fn new(mode: DnsMode) -> Self {
        let h = Self {
            inner: Arc::new(Shared {
                state: RwLock::new(State {
                    mode: DnsMode::System,
                    backend: None,
                    doh_agent: None,
                }),
                cache: Mutex::new(HashMap::new()),
            }),
        };
        h.set_mode(mode);
        h
    }

    pub fn mode(&self) -> DnsMode {
        self.inner
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .mode
            .clone()
    }

    /// Troca o modo e limpa o cache.
    pub fn set_mode(&self, mode: DnsMode) {
        let backend = backend_for(&mode);
        let doh_agent = match &backend {
            Some(Backend::Doh { bootstrap, .. }) => Some(doh_agent(bootstrap.clone())),
            _ => None,
        };
        {
            let mut st = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
            *st = State {
                mode,
                backend,
                doh_agent,
            };
        }
        self.inner
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Resolve `host` com o resolvedor configurado. `None` = modo Sistema, host já é um IP,
    /// ou o resolvedor falhou (o chamador usa o DNS do sistema).
    pub fn lookup(&self, host: &str) -> Option<Vec<IpAddr>> {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() || host.parse::<IpAddr>().is_ok() {
            return None;
        }
        let (backend, agent) = {
            let st = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            (st.backend.clone()?, st.doh_agent.clone())
        };
        let now = Instant::now();
        if let Some((ips, exp)) = self
            .inner
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&host)
        {
            if *exp > now {
                return Some(ips.clone());
            }
        }
        let found = match &backend {
            Backend::Doh { url, .. } => doh_lookup(agent.as_ref()?, url, &host),
            Backend::Udp(server) => udp_lookup(*server, &host),
        };
        let (ips, ttl) = found.ok().filter(|(ips, _)| !ips.is_empty())?;
        let ttl = ttl.clamp(MIN_TTL, MAX_TTL);
        let mut cache = self.inner.cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= MAX_CACHE {
            cache.retain(|_, (_, exp)| *exp > now);
            if cache.len() >= MAX_CACHE {
                cache.clear();
            }
        }
        cache.insert(
            host,
            (ips.clone(), now + Duration::from_secs(u64::from(ttl))),
        );
        Some(ips)
    }
}

// ------------------------------------------------------------------ resolvedor do ureq

/// Resolvedor do `ureq` que consulta o [`DnsHandle`] e, se necessário, o DNS do sistema.
#[derive(Debug, Clone)]
pub struct ConfigurableResolver {
    dns: DnsHandle,
}

impl ConfigurableResolver {
    pub fn new(dns: DnsHandle) -> Self {
        Self { dns }
    }
}

fn port_of(uri: &Uri) -> Option<u16> {
    uri.port_u16().or(match uri.scheme_str() {
        Some("https") => Some(443),
        Some("http") => Some(80),
        _ => None,
    })
}

impl Resolver for ConfigurableResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, UreqError> {
        if let (Some(host), Some(port)) = (uri.host(), port_of(uri)) {
            if let Some(ips) = self.dns.lookup(host) {
                let mut out = self.empty();
                for ip in ips.into_iter().take(16) {
                    out.push(SocketAddr::new(ip, port));
                }
                return Ok(out);
            }
        }
        DefaultResolver::default().resolve(uri, config, timeout)
    }
}

/// Resolve o próprio servidor DoH pelos IPs conhecidos (bootstrap) e o resto pelo sistema.
#[derive(Debug)]
struct BootstrapResolver {
    ips: Vec<IpAddr>,
}

impl Resolver for BootstrapResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, UreqError> {
        if let (false, Some(port)) = (self.ips.is_empty(), port_of(uri)) {
            let mut out = self.empty();
            for ip in &self.ips {
                out.push(SocketAddr::new(*ip, port));
            }
            return Ok(out);
        }
        DefaultResolver::default().resolve(uri, config, timeout)
    }
}

/// Configuração TLS compartilhada (rustls + ring, sem aws-lc-rs: compila para Android).
#[allow(deprecated)]
pub(crate) fn tls_config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build()
}

fn doh_agent(bootstrap: Vec<IpAddr>) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(LOOKUP_TIMEOUT))
        .proxy(None)
        .tls_config(tls_config())
        .build();
    ureq::Agent::with_parts(
        config,
        DefaultConnector::default(),
        BootstrapResolver { ips: bootstrap },
    )
}

// ------------------------------------------------------------------------------ DoH

/// Consulta DoH no formato JSON (`application/dns-json`, aceito por Google e Cloudflare).
fn doh_lookup(
    agent: &ureq::Agent,
    endpoint: &str,
    host: &str,
) -> Result<(Vec<IpAddr>, u32), String> {
    let mut url = url::Url::parse(endpoint).map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("name", host)
        .append_pair("type", "A");
    let mut resp = agent
        .get(url.as_str())
        .header("Accept", "application/dns-json")
        .call()
        .map_err(|e| e.to_string())?;
    if resp.status().as_u16() != 200 {
        return Err(format!("DoH HTTP {}", resp.status().as_u16()));
    }
    let body = resp
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    parse_doh_json(&body)
}

/// Extrai os registros A (IPv4) e o menor TTL de uma resposta DoH JSON.
pub(crate) fn parse_doh_json(body: &[u8]) -> Result<(Vec<IpAddr>, u32), String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let status = v.get("Status").and_then(|s| s.as_u64()).unwrap_or(0);
    if status != 0 {
        return Err(format!("DoH Status {status}"));
    }
    let mut ips = Vec::new();
    let mut ttl = u32::MAX;
    for a in v
        .get("Answer")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
    {
        // tipo 1 = A; o CNAME (5) da cadeia é ignorado, pois os A finais também vêm na lista
        if a.get("type").and_then(|t| t.as_u64()) != Some(1) {
            continue;
        }
        if let Some(ip) = a
            .get("data")
            .and_then(|d| d.as_str())
            .and_then(|d| d.parse::<Ipv4Addr>().ok())
        {
            ips.push(IpAddr::V4(ip));
            let t = a.get("TTL").and_then(|t| t.as_u64()).unwrap_or(300) as u32;
            ttl = ttl.min(t);
        }
    }
    if ttl == u32::MAX {
        ttl = 0;
    }
    Ok((ips, ttl))
}

// ------------------------------------------------------------------------------ UDP

fn query_id() -> u16 {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0x1234);
    (n ^ (n >> 16)) as u16
}

/// Monta uma consulta DNS (tipo A, classe IN, com recursão desejada).
pub(crate) fn build_query(id: u16, host: &str) -> Result<Vec<u8>, String> {
    let mut p = Vec::with_capacity(32 + host.len());
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&[0x01, 0x00]); // RD
    p.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // QDCOUNT=1
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return Err("nome inválido".into());
        }
        p.push(label.len() as u8);
        p.extend_from_slice(label.as_bytes());
    }
    p.push(0);
    p.extend_from_slice(&[0, 1, 0, 1]); // A, IN
    Ok(p)
}

/// Pula um nome DNS (com ponteiros de compressão) e devolve a posição seguinte.
fn skip_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = *buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if len & 0xC0 == 0xC0 {
            buf.get(pos + 1)?;
            return Some(pos + 2);
        }
        pos += 1 + len as usize;
    }
}

/// Lê uma resposta DNS: registros A e menor TTL. Valida o id e o código de resposta.
pub(crate) fn parse_response(buf: &[u8], id: u16) -> Result<(Vec<IpAddr>, u32), String> {
    if buf.len() < 12 || u16::from_be_bytes([buf[0], buf[1]]) != id {
        return Err("resposta DNS inválida".into());
    }
    let rcode = buf[3] & 0x0F;
    if rcode != 0 {
        return Err(format!("DNS rcode {rcode}"));
    }
    let qd = u16::from_be_bytes([buf[4], buf[5]]);
    let an = u16::from_be_bytes([buf[6], buf[7]]);
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_name(buf, pos).ok_or("pergunta truncada")? + 4;
    }
    let mut ips = Vec::new();
    let mut ttl = u32::MAX;
    for _ in 0..an {
        pos = skip_name(buf, pos).ok_or("resposta truncada")?;
        let fixed = buf.get(pos..pos + 10).ok_or("registro truncado")?;
        let rtype = u16::from_be_bytes([fixed[0], fixed[1]]);
        let rttl = u32::from_be_bytes([fixed[4], fixed[5], fixed[6], fixed[7]]);
        let rdlen = u16::from_be_bytes([fixed[8], fixed[9]]) as usize;
        pos += 10;
        let rdata = buf.get(pos..pos + rdlen).ok_or("rdata truncado")?;
        pos += rdlen;
        if rtype == 1 && rdlen == 4 {
            ips.push(IpAddr::V4(Ipv4Addr::new(
                rdata[0], rdata[1], rdata[2], rdata[3],
            )));
            ttl = ttl.min(rttl);
        }
    }
    if ttl == u32::MAX {
        ttl = 0;
    }
    Ok((ips, ttl))
}

fn udp_lookup(server: SocketAddr, host: &str) -> Result<(Vec<IpAddr>, u32), String> {
    let id = query_id();
    let query = build_query(id, host)?;
    let bind: SocketAddr = if server.is_ipv4() {
        "0.0.0.0:0".parse().map_err(|_| "bind")?
    } else {
        "[::]:0".parse().map_err(|_| "bind")?
    };
    let sock = UdpSocket::bind(bind).map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(2500)))
        .map_err(|e| e.to_string())?;
    sock.connect(server).map_err(|e| e.to_string())?;
    let mut last = String::from("sem resposta");
    // uma retransmissão: UDP perde pacotes em redes ruins
    for _ in 0..2 {
        sock.send(&query).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 1500];
        match sock.recv(&mut buf) {
            Ok(n) => return parse_response(&buf[..n], id),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modo_a_partir_dos_ajustes() {
        assert_eq!(DnsMode::from_settings("google", ""), DnsMode::Google);
        assert_eq!(
            DnsMode::from_settings("Cloudflare", "x"),
            DnsMode::Cloudflare
        );
        assert_eq!(
            DnsMode::from_settings("custom", " 9.9.9.9 "),
            DnsMode::Custom("9.9.9.9".into())
        );
        // personalizado sem valor, ou modo desconhecido, volta para o sistema
        assert_eq!(DnsMode::from_settings("custom", " "), DnsMode::System);
        assert_eq!(DnsMode::from_settings("???", ""), DnsMode::System);
        assert_eq!(DnsMode::Custom("1.1.1.1".into()).id(), "custom");
    }

    #[test]
    fn backends_por_modo() {
        assert_eq!(backend_for(&DnsMode::System), None);
        assert!(matches!(
            backend_for(&DnsMode::Google),
            Some(Backend::Doh { bootstrap, .. }) if bootstrap.len() == 2
        ));
        assert_eq!(
            backend_for(&DnsMode::Custom("9.9.9.9".into())),
            Some(Backend::Udp("9.9.9.9:53".parse().unwrap()))
        );
        assert_eq!(
            backend_for(&DnsMode::Custom("9.9.9.9:5353".into())),
            Some(Backend::Udp("9.9.9.9:5353".parse().unwrap()))
        );
        assert!(matches!(
            backend_for(&DnsMode::Custom("https://dns.exemplo/dns-query".into())),
            Some(Backend::Doh { bootstrap, .. }) if bootstrap.is_empty()
        ));
        assert_eq!(backend_for(&DnsMode::Custom("nao-e-ip".into())), None);
    }

    #[test]
    fn interpreta_resposta_doh_json() {
        let body = br#"{"Status":0,"Answer":[
            {"name":"x.example.","type":5,"TTL":600,"data":"y.example."},
            {"name":"y.example.","type":1,"TTL":120,"data":"203.0.113.7"},
            {"name":"y.example.","type":1,"TTL":300,"data":"203.0.113.8"}]}"#;
        let (ips, ttl) = parse_doh_json(body).unwrap();
        assert_eq!(
            ips,
            vec![
                "203.0.113.7".parse::<IpAddr>().unwrap(),
                "203.0.113.8".parse().unwrap()
            ]
        );
        assert_eq!(ttl, 120);
        // NXDOMAIN
        assert!(parse_doh_json(br#"{"Status":3}"#).is_err());
        // sem respostas
        assert!(parse_doh_json(br#"{"Status":0}"#).unwrap().0.is_empty());
        assert!(parse_doh_json(b"nao json").is_err());
    }

    #[test]
    fn consulta_udp_monta_e_lê_pacotes() {
        let q = build_query(0xBEEF, "tv.exemplo.com").unwrap();
        assert_eq!(&q[..2], &[0xBE, 0xEF]);
        assert_eq!(&q[12..], b"\x02tv\x07exemplo\x03com\x00\x00\x01\x00\x01");
        assert!(build_query(1, "a..b").is_err());
        // resposta com ponteiro de compressão para o nome da pergunta
        let mut r = q.clone();
        r[2] = 0x81;
        r[3] = 0x80;
        r[7] = 1; // ANCOUNT
        r.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 1, 0x2C, 0, 4, 192, 0, 2, 33]);
        let (ips, ttl) = parse_response(&r, 0xBEEF).unwrap();
        assert_eq!(ips, vec!["192.0.2.33".parse::<IpAddr>().unwrap()]);
        assert_eq!(ttl, 300);
        // id diferente e rcode de erro são recusados
        assert!(parse_response(&r, 1).is_err());
        r[3] = 0x83;
        assert!(parse_response(&r, 0xBEEF).is_err());
        assert!(parse_response(&r[..8], 0xBEEF).is_err());
    }

    /// Servidor UDP local que responde sempre 192.0.2.50 e conta as consultas.
    fn udp_mock() -> (SocketAddr, Arc<std::sync::atomic::AtomicUsize>) {
        udp_mock_ip([192, 0, 2, 50])
    }

    fn udp_mock_ip(ip: [u8; 4]) -> (SocketAddr, Arc<std::sync::atomic::AtomicUsize>) {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = sock.local_addr().unwrap();
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = Arc::clone(&hits);
        std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            while let Ok((n, from)) = sock.recv_from(&mut buf) {
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut r = buf[..n].to_vec();
                r[2] = 0x81;
                r[3] = 0x80;
                r[7] = 1;
                r.extend_from_slice(&[
                    0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, ip[0], ip[1], ip[2], ip[3],
                ]);
                let _ = sock.send_to(&r, from);
            }
        });
        (addr, hits)
    }

    #[test]
    fn resolvedor_udp_resolve_e_usa_cache() {
        let (addr, hits) = udp_mock();
        let dns = DnsHandle::new(DnsMode::Custom(addr.to_string()));
        let want: IpAddr = "192.0.2.50".parse().unwrap();
        assert_eq!(dns.lookup("Provedor.Exemplo."), Some(vec![want]));
        assert_eq!(dns.lookup("provedor.exemplo"), Some(vec![want]));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "cache");
        // IP literal e modo Sistema não consultam nada
        assert_eq!(dns.lookup("10.1.2.3"), None);
        dns.set_mode(DnsMode::System);
        assert_eq!(dns.lookup("provedor.exemplo"), None);
    }

    /// Servidor HTTP local que imita o endpoint DoH JSON.
    fn doh_mock(body: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/resolve", server.server_addr().to_ip().unwrap());
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            if let Ok(Some(mut req)) = server.recv_timeout(Duration::from_secs(5)) {
                let accept = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Accept"))
                    .map(|h| h.value.to_string())
                    .unwrap_or_default();
                seen.push(req.url().to_string());
                seen.push(accept);
                let mut sink = String::new();
                let _ = std::io::Read::read_to_string(req.as_reader(), &mut sink);
                let _ = req.respond(tiny_http::Response::from_string(body).with_header(
                    tiny_http::Header::from_bytes("Content-Type", "application/dns-json").unwrap(),
                ));
            }
            seen
        });
        (url, h)
    }

    #[test]
    fn resolvedor_doh_com_resposta_simulada() {
        let (url, handle) = doh_mock(
            r#"{"Status":0,"Answer":[{"name":"p.example.","type":1,"TTL":3,"data":"198.51.100.9"}]}"#,
        );
        let dns = DnsHandle::new(DnsMode::Custom(url));
        assert_eq!(
            dns.lookup("p.example"),
            Some(vec!["198.51.100.9".parse::<IpAddr>().unwrap()])
        );
        let seen = handle.join().unwrap();
        assert!(
            seen[0].starts_with("/resolve?name=p.example&type=A"),
            "{seen:?}"
        );
        assert_eq!(seen[1], "application/dns-json");
        // TTL 3 s foi elevado para o mínimo (30 s): a segunda consulta vem do cache
        // (o servidor de mentira já encerrou, então só o cache poderia responder)
        assert!(dns.lookup("p.example").is_some());
    }

    #[test]
    fn doh_com_erro_cai_para_o_sistema() {
        // nada escutando nesta porta: a consulta falha e o chamador usa o DNS do sistema
        let dns = DnsHandle::new(DnsMode::Custom("http://127.0.0.1:9/resolve".into()));
        assert_eq!(dns.lookup("qualquer.example"), None);
    }

    #[test]
    fn resolvedor_do_ureq_usa_o_dns_configurado() {
        let (addr, _hits) = udp_mock();
        let r = ConfigurableResolver::new(DnsHandle::new(DnsMode::Custom(addr.to_string())));
        let uri: Uri = "http://provedor.exemplo:8080/x".parse().unwrap();
        let out = r
            .resolve(
                &uri,
                &ureq::config::Config::default(),
                NextTimeout::default(),
            )
            .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], "192.0.2.50:8080".parse::<SocketAddr>().unwrap());
        let uri: Uri = "https://provedor.exemplo/x".parse().unwrap();
        let out = r
            .resolve(
                &uri,
                &ureq::config::Config::default(),
                NextTimeout::default(),
            )
            .unwrap();
        assert_eq!(out[0].port(), 443);
    }

    /// Ponta a ponta: um host que o "sistema" não conhece só é alcançável pelo resolvedor
    /// configurado (aqui um servidor UDP local que aponta para 127.0.0.1).
    #[test]
    fn cliente_http_baixa_lista_de_host_so_conhecido_pelo_dns_configurado() {
        use iptv_core::model::{Source, SourceKind};
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            if let Ok(req) = server.recv() {
                let _ = req.respond(tiny_http::Response::from_string(
                    "#EXTM3U
#EXTINF:-1,Canal Um
http://provedor.invalid/1.ts
",
                ));
            }
        });
        let (dns_addr, _) = udp_mock_ip([127, 0, 0, 1]);
        let source = Source {
            id: "s".into(),
            name: "t".into(),
            kind: SourceKind::M3uUrl,
            url: format!("http://so-no-dns-proprio.invalid:{port}/l.m3u"),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        };
        let cfg = crate::NetConfig {
            dns: DnsHandle::new(DnsMode::Custom(dns_addr.to_string())),
            ..crate::NetConfig::default()
        };
        let client = crate::HttpClient::new(std::slice::from_ref(&source), cfg.clone());
        let pl = client.fetch_m3u(&source).unwrap();
        assert_eq!(pl.channels("s").len(), 1);
        // sem o resolvedor próprio o host `.invalid` não existe: falha de DNS
        cfg.dns.set_mode(DnsMode::System);
        let client = crate::HttpClient::new(std::slice::from_ref(&source), cfg);
        assert!(client.fetch_m3u(&source).is_err());
    }
}
