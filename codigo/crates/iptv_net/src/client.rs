// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Cliente HTTP bloqueante com política de rede aplicada antes de cada requisição.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iptv_core::m3u::{self, Playlist};
use iptv_core::limits::{DecodedLimits, LimitReader, ResourceKind};
use iptv_core::model::{Source, SourceKind};
use iptv_core::netpolicy::NetPolicy;
use url::Url;

use crate::dns::{tls_config, ConfigurableResolver, DnsHandle};
use crate::diag::{self, CountingReader, TransferProbe};
use crate::error::{map_io, map_ureq, NetError};

/// Teto de apoio do corpo de listas/JSON lido pelo `ureq` (que já descomprime o `Content-Encoding: gzip`): 512 MiB.
/// Os tetos por tipo de recurso sobre o fluxo DESCOMPRIMIDO (guia, lista, JSON) ficam em [`NetConfig::max_decoded`].
const MAX_BODY: u64 = 512 * 1024 * 1024;
const MAX_REDIRECTS: u32 = 5;

/// Grupo de conexões que podem ser derrubadas de fora, mesmo com o pedido parado à espera de cabeçalhos ou de corpo:
/// fecha os soquetes na hora, e clientes criados depois já nascem encerrados.
#[derive(Default)]
pub struct AbortGroup {
    state: std::sync::Mutex<(bool, Vec<ureq::Agent>)>,
}

impl AbortGroup {
    pub fn abort(&self) {
        let agents = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.0 = true;
            std::mem::take(&mut state.1)
        };
        for agent in agents {
            agent.shutdown();
        }
    }

    fn register(&self, agent: &ureq::Agent) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.0 {
            agent.clone().shutdown();
        } else {
            state.1.push(agent.clone());
        }
    }
}

impl std::fmt::Debug for AbortGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AbortGroup")
    }
}

/// Configuração do cliente.
#[derive(Debug, Clone)]
pub struct NetConfig {
    /// Tempo-limite total de uma requisição pequena (API) e de espera pelos cabeçalhos da resposta.
    pub timeout: Duration,
    pub connect_timeout: Duration,
    /// Tempo-limite do download do corpo de listas, EPG e catálogos grandes. Fica à parte de
    /// `timeout`: uma lista de dezenas de MB em rede lenta não cabe em 30 s.
    pub body_timeout: Duration,
    /// Espera máxima por dados novos num download grande (cada leitura): um corpo parado solta a
    /// conexão em segundos, sem esperar `body_timeout`.
    pub idle_timeout: Duration,
    /// Tetos do fluxo DESCOMPRIMIDO por tipo de recurso (gzip/deflate do `Content-Encoding` e `.gz`): bomba de
    /// descompressão vira `NetError::DecodedTooLarge`, nunca truncamento em silêncio.
    pub max_decoded: DecodedLimits,
    /// User-agent padrão (cada fonte pode sobrescrever).
    pub user_agent: String,
    /// DNS usado em todas as conexões (compartilhado: trocar o modo vale para todos os clientes).
    pub dns: DnsHandle,
    /// Trabalho de fundo que a reprodução pode interromper: os clientes criados com o grupo entram nele.
    pub abort: Option<Arc<AbortGroup>>,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            body_timeout: Duration::from_secs(15 * 60),
            idle_timeout: Duration::from_secs(30),
            max_decoded: DecodedLimits::default(),
            user_agent: "iptv-player/0.1".to_string(),
            dns: DnsHandle::default(),
            abort: None,
        }
    }
}

/// Cabeçalhos opcionais por requisição (normalmente vindos da fonte).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestOpts {
    pub user_agent: Option<String>,
    pub referer: Option<String>,
    /// Cabeçalho `Range` (ex.: `bytes=0-1023`) para sondagens leves.
    pub range: Option<String>,
    /// Cabeçalho `If-Range` (validador da primeira resposta): com `range`, o servidor só responde 206
    /// se o arquivo continua o mesmo; senão manda o documento inteiro (200).
    pub if_range: Option<String>,
    /// Pede `Accept-Encoding: identity`: o corpo chega como o arquivo é (os offsets de `Range` valem para ele) em vez
    /// de ser comprimido e descomprimido de forma transparente pelo cliente.
    pub identity_encoding: bool,
}

impl RequestOpts {
    /// Usa o user-agent configurado na fonte.
    pub fn for_source(source: &Source) -> Self {
        Self {
            user_agent: source.user_agent.clone(),
            referer: None,
            range: None,
            if_range: None,
            identity_encoding: false,
        }
    }

    pub fn with_referer(mut self, referer: impl Into<String>) -> Self {
        self.referer = Some(referer.into());
        self
    }
}

/// Metadados de um recurso remoto (para decidir se mudou desde a última vez).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteMeta {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub length: Option<u64>,
}

/// Resposta de uma API JSON (pequena): o status vira dado, não erro.
#[derive(Debug, Clone)]
pub struct ApiReply {
    pub status: u16,
    /// `Retry-After` (segundos), quando o servidor manda.
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

/// Resposta de uma requisição condicional.
pub enum Fetched {
    NotModified,
    Body {
        reader: Box<dyn Read + Send>,
        meta: RemoteMeta,
    },
}

/// Resposta com o que a retomada precisa saber (status e `Content-Range`).
struct Sent {
    status: u16,
    content_range: Option<String>,
    /// O corpo lido pode não ser o arquivo cru (descomprimido pelo cliente ou de tamanho desconhecido).
    encoded: bool,
    /// `Content-Encoding` que sobrou na resposta (o ureq remove o do gzip que ele mesmo descomprime): br, deflate...
    content_encoding: Option<String>,
    reader: Box<dyn Read + Send>,
    meta: RemoteMeta,
}

/// Corpo cru de um XMLTV (ainda sem descompressão gzip), para quem precisa guardar os bytes como chegaram.
pub enum RawXmltv {
    NotModified,
    /// Documento inteiro (200). `encoded`: veio com `Content-Encoding`, então os bytes lidos não são os do arquivo
    /// e não servem para retomada.
    Full { reader: Box<dyn Read + Send>, meta: RemoteMeta, encoded: bool },
    /// `206` completo e coerente: começa no byte pedido, termina no último e `total` é o tamanho do arquivo.
    Resumed { reader: Box<dyn Read + Send>, meta: RemoteMeta, total: u64 },
    /// `206` coerente cujo corpo não é o arquivo cru (sem `Content-Length`, em pedaços, ou com `Content-Encoding`): não
    /// dá para guardar nem continuar de forma confiável. O corpo NÃO foi lido e a conexão foi solta; o chamador marca a
    /// fonte como "sem faixa" (sem contar falha) e a próxima atualização baixa o guia inteiro.
    RangeUnusable,
}

/// Ponto de retomada de um download interrompido.
#[derive(Debug, Clone, Copy)]
pub struct ResumePoint<'a> {
    /// ETag ou Last-Modified da primeira resposta (vai em `If-Range`).
    pub validator: &'a str,
    pub offset: u64,
    /// Tamanho total do arquivo na primeira resposta, quando conhecido.
    pub total: Option<u64>,
}

/// Resultado condicional de uma lista, com resumo dos bytes descomprimidos.
pub enum ConditionalM3u {
    NotModified,
    Body { bytes: Vec<u8>, meta: RemoteMeta, fingerprint: String },
}

/// Resultado condicional de uma lista analisada em fluxo direto para catálogo.
pub enum ConditionalM3uCatalog {
    NotModified,
    Body { parsed: Box<m3u::ParsedCatalog>, meta: RemoteMeta, fingerprint: String },
}

type M3uReader = (Box<dyn BufRead + Send>, RemoteMeta, TransferProbe);

pub struct HttpClient {
    /// Agente único (um só pool de conexões: provedores com limite de 1 conexão não contam duas).
    /// Os prazos são por requisição: curto para APIs, por fase para downloads grandes.
    agent: ureq::Agent,
    policy: NetPolicy,
    /// Únicos hosts (qualquer esquema) com os quais o cliente conversa.
    hosts: BTreeSet<String>,
    cfg: NetConfig,
}

fn host_of(u: &Url) -> Option<String> {
    u.host_str()
        .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
}

impl HttpClient {
    /// Cliente restrito aos hosts das `sources` (HTTP simples só para eles).
    pub fn new(sources: &[Source], cfg: NetConfig) -> Self {
        let mut hosts = BTreeSet::new();
        for s in sources {
            if matches!(s.kind, SourceKind::M3uUrl | SourceKind::Xtream) {
                if let Some(h) = Url::parse(&s.url).ok().as_ref().and_then(host_of) {
                    hosts.insert(h);
                }
            }
        }
        let base = || {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                // Redirecionamentos são tratados à mão para reaplicar a política a cada salto.
                .max_redirects(0)
                .timeout_connect(Some(cfg.connect_timeout))
                .user_agent(cfg.user_agent.clone())
                // Sem proxy implícito do ambiente: o destino é sempre o host da fonte.
                .proxy(None)
                // TLS: rustls com provedor `ring` (sem aws-lc-rs), para compilar para Android.
                .tls_config(tls_config())
        };
        // Sem limite global no agente: cada requisição define o seu (`short`/`bulk_timeouts`).
        let config = base().build();
        // Resolvedor próprio: DNS do sistema ou DoH/UDP escolhido pelo usuário.
        let agent = ureq::Agent::with_parts(
            config,
            ureq::unversioned::transport::DefaultConnector::default(),
            ConfigurableResolver::new(cfg.dns.clone()),
        );
        if let Some(group) = &cfg.abort {
            group.register(&agent);
        }
        Self {
            agent,
            policy: NetPolicy::from_sources(sources),
            hosts,
            cfg,
        }
    }

    /// Libera um host adicional (ex.: servidor de EPG), inclusive HTTP simples.
    pub fn allow_host(&mut self, host: &str) {
        let h = host.trim().to_ascii_lowercase();
        self.policy.allow_host(&h);
        self.hosts.insert(h);
    }

    pub fn config(&self) -> &NetConfig {
        &self.cfg
    }

    /// Verifica política e escopo de hosts, sem tocar a rede.
    pub fn check_url(&self, url: &str) -> Result<Url, NetError> {
        self.policy.check(url)?;
        let u = Url::parse(url).map_err(|e| NetError::Parse(e.to_string()))?;
        let host = host_of(&u).ok_or_else(|| NetError::Parse("URL sem host".into()))?;
        if !self.hosts.contains(&host) {
            return Err(NetError::HostNotAllowed { host });
        }
        Ok(u)
    }

    /// GET com política, redirecionamentos validados e mapeamento de erros.
    /// Devolve um leitor do corpo (já decodificado se `Content-Encoding: gzip`).
    pub fn get(&self, url: &str, opts: &RequestOpts) -> Result<Box<dyn Read + Send>, NetError> {
        match self.send(url, opts, false, None, MAX_BODY, false, Some(ResourceKind::Json))? {
            Fetched::Body { reader, .. } => Ok(reader),
            Fetched::NotModified => Err(NetError::Http(304)),
        }
    }

    /// Como [`get`](Self::get), para downloads grandes (prazo longo para o corpo, com limite de
    /// espera por dados parados).
    pub fn get_bulk(&self, url: &str, opts: &RequestOpts) -> Result<Box<dyn Read + Send>, NetError> {
        self.get_bulk_kind(url, opts, ResourceKind::Json)
    }

    /// Como [`get_bulk`](Self::get_bulk), com o teto descomprimido do tipo de recurso (`max_decoded`).
    pub fn get_bulk_kind(&self, url: &str, opts: &RequestOpts, kind: ResourceKind) -> Result<Box<dyn Read + Send>, NetError> {
        match self.send(url, opts, false, None, MAX_BODY, true, Some(kind))? {
            Fetched::Body { reader, .. } => Ok(reader),
            Fetched::NotModified => Err(NetError::Http(304)),
        }
    }

    /// Só os cabeçalhos (`HEAD`): tamanho, `ETag` e `Last-Modified`.
    pub fn head_meta(&self, url: &str, opts: &RequestOpts) -> Result<RemoteMeta, NetError> {
        match self.send(url, opts, true, None, MAX_BODY, false, None)? {
            Fetched::Body { meta, .. } => Ok(meta),
            Fetched::NotModified => Err(NetError::Http(304)),
        }
    }

    /// Sondagem leve: GET com `Range: bytes=0-1023` (aceita 200 ou 206) e corpo limitado a 1 KiB.
    pub fn probe_range(&self, url: &str, opts: &RequestOpts) -> Result<RemoteMeta, NetError> {
        let mut opts = opts.clone();
        opts.range = Some("bytes=0-1023".into());
        match self.send(url, &opts, false, None, 1024, false, None)? {
            Fetched::Body { meta, .. } => Ok(meta),
            Fetched::NotModified => Err(NetError::Http(304)),
        }
    }

    /// GET de arquivo grande (sem o limite de 512 MiB das listas), com requisição condicional:
    /// se `prior` tem `ETag`/`Last-Modified`, o servidor pode responder "não modificado".
    pub fn get_large(
        &self,
        url: &str,
        opts: &RequestOpts,
        prior: Option<&RemoteMeta>,
    ) -> Result<Fetched, NetError> {
        // Arquivos de dados públicos grandes (IMDb): sem teto descomprimido aqui (o chamador lê em fluxo).
        self.send(url, opts, false, prior, u64::MAX / 2, true, None)
    }

    /// Prazos da requisição. Curto: limite total de `timeout`. `bulk` (listas, EPG, catálogos):
    /// `timeout` para enviar e receber cabeçalhos, `body_timeout` para o corpo e `idle_timeout`
    /// por espera sem dados.
    fn with_timeouts(&self, req: ureq::RequestBuilder<ureq::typestate::WithoutBody>, bulk: bool) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        if bulk {
            req.config()
                .timeout_send_request(Some(self.cfg.timeout))
                .timeout_recv_response(Some(self.cfg.timeout))
                .timeout_recv_body(Some(self.cfg.body_timeout))
                .timeout_per_read(Some(self.cfg.idle_timeout))
                .build()
        } else {
            req.config().timeout_global(Some(self.cfg.timeout)).build()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send(
        &self,
        url: &str,
        opts: &RequestOpts,
        head: bool,
        prior: Option<&RemoteMeta>,
        max_body: u64,
        bulk: bool,
        kind: Option<ResourceKind>,
    ) -> Result<Fetched, NetError> {
        let sent = self.send_detailed(url, opts, head, prior, max_body, bulk, kind)?;
        if sent.status == 304 {
            return Ok(Fetched::NotModified);
        }
        Ok(Fetched::Body { reader: sent.reader, meta: sent.meta })
    }

    /// Como `send`, mas devolve também o status e o `Content-Range` (a retomada precisa saber se veio 206).
    #[allow(clippy::too_many_arguments)]
    fn send_detailed(
        &self,
        url: &str,
        opts: &RequestOpts,
        head: bool,
        prior: Option<&RemoteMeta>,
        max_body: u64,
        bulk: bool,
        kind: Option<ResourceKind>,
    ) -> Result<Sent, NetError> {
        let mut current = self.check_url(url)?;
        for _ in 0..=MAX_REDIRECTS {
            let mut req = if head {
                self.with_timeouts(self.agent.head(current.as_str()), bulk)
            } else {
                self.with_timeouts(self.agent.get(current.as_str()), bulk)
            };
            if let Some(ua) = &opts.user_agent {
                req = req.header("User-Agent", ua);
            }
            if let Some(r) = &opts.referer {
                req = req.header("Referer", r);
            }
            // Só pedimos o que sabemos decodificar: gzip (o ureq descomprime) ou, na retomada, o arquivo cru.
            req = req.header("Accept-Encoding", if opts.identity_encoding { "identity" } else { "gzip" });
            if let Some(r) = &opts.range {
                req = req.header("Range", r);
                if let Some(validator) = &opts.if_range {
                    req = req.header("If-Range", validator);
                }
            }
            if let Some(p) = prior {
                if let Some(e) = &p.etag {
                    req = req.header("If-None-Match", e);
                }
                if let Some(m) = &p.last_modified {
                    req = req.header("If-Modified-Since", m);
                }
            }
            let resp = req.call().map_err(map_ureq)?;
            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| NetError::Parse("redirecionamento sem Location".into()))?;
                let next = current
                    .join(loc)
                    .map_err(|e| NetError::Parse(e.to_string()))?;
                current = self.check_url(next.as_str())?;
                continue;
            }
            if status == 304 {
                return Ok(Sent { status, content_range: None, encoded: false, content_encoding: None, reader: Box::new(std::io::empty()), meta: RemoteMeta::default() });
            }
            if !(200..300).contains(&status) {
                return Err(NetError::Http(status));
            }
            let h = |name: &str| {
                resp.headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            };
            let meta = RemoteMeta {
                etag: h("etag"),
                last_modified: h("last-modified"),
                length: h("content-length").and_then(|v| v.parse().ok()),
            };
            let content_range = h("content-range");
            // O ureq descomprime sozinho e, quando o faz, REMOVE `Content-Encoding` e `Content-Length` da resposta; então
            // a falta de `Content-Length` (ou um `Content-Encoding` que sobrou) indica corpo cujos bytes não são os do
            // arquivo. Retomada só com tamanho conhecido e corpo cru.
            let content_encoding = h("content-encoding")
                .map(|value| value.trim().to_ascii_lowercase())
                .filter(|value| !value.is_empty() && value != "identity");
            let encoded = content_encoding.is_some() || h("content-length").is_none();
            let raw_uncompressed = content_encoding.is_none() && meta.length.is_some();
            let reader: Box<dyn Read + Send> = if head {
                Box::new(std::io::empty())
            } else {
                let body = resp
                .into_body()
                .into_with_config()
                .limit(match kind {
                    Some(k) if !raw_uncompressed => self.cfg.max_decoded.for_kind(k).saturating_add(64),
                    _ => max_body,
                })
                .reader();
                // Teto por tipo sobre o que sai do descompressor do `Content-Encoding` (erro claro, sem truncar).
                match kind {
                    Some(kind) => Box::new(LimitReader::new(body, self.cfg.max_decoded.for_kind(kind))),
                    None => Box::new(body),
                }
            };
            return Ok(Sent { status, content_range, encoded, content_encoding, reader, meta });
        }
        Err(NetError::TooManyRedirects)
    }

    /// Baixa uma playlist de reprodução inteira (até `limit` bytes) e devolve também o endereço final.
    ///
    /// Os hosts dos redirecionamentos são liberados: o player vai segui-los para o mesmo pedido do
    /// usuário (servidores Xtream mandam o fluxo para outro endereço). O restante da política vale a
    /// cada salto. O pedido vai com `Connection: close`: nada fica aberto quando a função retorna.
    ///
    /// `deadline` vale para tudo, saltos e corpo; um corpo parado desiste antes (2 s). Com `cancel`
    /// ligado, desiste no próximo pedaço e fecha a conexão.
    pub fn fetch_playlist(
        &mut self,
        url: &str,
        opts: &RequestOpts,
        limit: u64,
        deadline: Duration,
        cancel: &AtomicBool,
    ) -> Result<(String, Vec<u8>), NetError> {
        const STALL: Duration = Duration::from_secs(2);
        let started = std::time::Instant::now();
        let give_up = || {
            let left = deadline.saturating_sub(started.elapsed());
            if cancel.load(Ordering::SeqCst) || left.is_zero() { Err(NetError::Timeout) } else { Ok(left) }
        };
        let mut current = self.check_url(url)?;
        for _ in 0..=MAX_REDIRECTS {
            let mut req = self
                .agent
                .get(current.as_str())
                .config()
                .timeout_global(Some(give_up()?))
                .timeout_per_read(Some(STALL))
                .build()
                .header("Connection", "close");
            if let Some(ua) = &opts.user_agent {
                req = req.header("User-Agent", ua);
            }
            if let Some(referer) = &opts.referer {
                req = req.header("Referer", referer);
            }
            let resp = req.call().map_err(map_ureq)?;
            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let next = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|location| current.join(location).ok())
                    .filter(|next| matches!(next.scheme(), "http" | "https"))
                    .ok_or_else(|| NetError::Parse("redirecionamento sem Location".into()))?;
                if let Some(host) = host_of(&next) {
                    // HTTP simples só continua liberado se o destino também não perder a criptografia
                    if next.scheme() == "http" && current.scheme() == "https" {
                        return Err(NetError::HostNotAllowed { host });
                    }
                    self.allow_host(&host);
                }
                current = self.check_url(next.as_str())?;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(NetError::Http(status));
            }
            let mut reader = resp.into_body().into_with_config().limit(limit.saturating_add(1)).reader();
            let (mut body, mut piece) = (Vec::new(), [0u8; 8 * 1024]);
            loop {
                give_up()?;
                let read = reader.read(&mut piece).map_err(|e| map_io(&e))?;
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&piece[..read]);
                if body.len() as u64 > limit {
                    return Err(NetError::Parse("playlist maior que o limite".into()));
                }
            }
            return Ok((current.to_string(), body));
        }
        Err(NetError::TooManyRedirects)
    }

    /// GET de uma API JSON (sem seguir redirecionamentos). Qualquer status HTTP volta em
    /// [`ApiReply`] (o chamador decide: 404, 429 com `Retry-After`...). `headers` são extras
    /// (ex.: `Authorization`); nada deles aparece em mensagens de erro. Corpo limitado a 8 MiB.
    pub fn get_api(&self, url: &str, headers: &[(&str, &str)]) -> Result<ApiReply, NetError> {
        let u = self.check_url(url)?;
        let mut req = self.with_timeouts(self.agent.get(u.as_str()), false);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call().map_err(map_ureq)?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok());
        let mut body = Vec::new();
        let api_limit = self.cfg.max_decoded.json.min(8 * 1024 * 1024);
        let reader = resp
            .into_body()
            .into_with_config()
            .limit(api_limit.saturating_add(64))
            .reader();
        LimitReader::new(reader, api_limit)
            .read_to_end(&mut body)
            .map_err(|e| map_io(&e))?;
        Ok(ApiReply {
            status,
            retry_after,
            body,
        })
    }

    /// Baixa o corpo inteiro (para respostas pequenas, como JSON Xtream).
    pub fn get_bytes(&self, url: &str, opts: &RequestOpts) -> Result<Vec<u8>, NetError> {
        let mut r = self.get(url, opts)?;
        let mut buf = Vec::new();
        r.read_to_end(&mut buf).map_err(|e| map_io(&e))?;
        Ok(buf)
    }

    /// Leitor em fluxo para catálogos grandes (sem acumular `Vec<u8>` inteiro na memória).
    /// Com `cancel`, cancelar solta a conexão na próxima leitura.
    pub fn get_bulk_reader(
        &self,
        url: &str,
        opts: &RequestOpts,
        kind: ResourceKind,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Box<dyn Read + Send>, NetError> {
        let r = self.get_bulk_kind(url, opts, kind)?;
        Ok(match cancel {
            Some(flag) => Box::new(CancelReader::new(r, Arc::clone(flag))),
            None => r,
        })
    }

    /// Como [`get_bytes`](Self::get_bytes), para catálogos grandes. Com `cancel`, cancelar solta a
    /// conexão na próxima leitura.
    pub fn get_bytes_bulk(&self, url: &str, opts: &RequestOpts, cancel: Option<&Arc<AtomicBool>>) -> Result<Vec<u8>, NetError> {
        let mut r = self.get_bulk_reader(url, opts, ResourceKind::Json, cancel)?;
        let mut buf = Vec::new();
        r.read_to_end(&mut buf).map_err(|e| map_io(&e))?;
        Ok(buf)
    }

    /// Baixa e interpreta uma lista M3U (descompacta se vier em gzip).
    pub fn fetch_m3u(&self, source: &Source) -> Result<Playlist, NetError> {
        self.fetch_m3u_with(source, &RequestOpts::for_source(source))
    }

    pub fn fetch_m3u_with(
        &self,
        source: &Source,
        opts: &RequestOpts,
    ) -> Result<Playlist, NetError> {
        self.fetch_m3u_inner(source, opts, None)
    }

    /// Como [`HttpClient::fetch_m3u`], mas interrompe o download quando `cancel` vira `true`
    /// (o erro devolvido é `NetError::Io("cancelado")`).
    pub fn fetch_m3u_cancel(
        &self,
        source: &Source,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Playlist, NetError> {
        self.fetch_m3u_inner(source, &RequestOpts::for_source(source), Some(cancel))
    }

    /// Baixa os bytes da lista (descompacta gzip) sem interpretar.
    pub fn fetch_m3u_bytes_cancel(
        &self,
        source: &Source,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Vec<u8>, NetError> {
        self.fetch_m3u_raw(source, &RequestOpts::for_source(source), Some(cancel))
    }

    /// Baixa e classifica uma lista M3U em fluxo (sem acumular o texto inteiro na memória).
    pub fn fetch_m3u_catalog_cancel(
        &self,
        source: &Source,
        cancel: &Arc<AtomicBool>,
    ) -> Result<m3u::ParsedCatalog, NetError> {
        match self.open_m3u_reader(source, &RequestOpts::for_source(source), None, Some(cancel))? {
            None => Err(NetError::Http(304)),
            Some((mut reader, _meta, probe)) => {
                let base = Url::parse(&source.url).ok();
                let res = m3u::parse_catalog_reader(&mut reader, base.as_ref(), &source.id)
                    .map_err(|e| map_io(&e));
                match &res {
                    Ok(_) => diag::log(&probe.report("download da lista", "ok")),
                    Err(e) => diag::log(&probe.report("download da lista", e.label())),
                }
                res
            }
        }
    }

    /// Obtém lista com validadores e classifica em fluxo enquanto calcula o resumo dos bytes.
    pub fn fetch_m3u_catalog_conditional(
        &self,
        source: &Source,
        prior: Option<&RemoteMeta>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<ConditionalM3uCatalog, NetError> {
        match self.open_m3u_reader(source, &RequestOpts::for_source(source), prior, Some(cancel))? {
            None => Ok(ConditionalM3uCatalog::NotModified),
            Some((reader, meta, probe)) => {
                let base = Url::parse(&source.url).ok();
                let mut fp = FingerprintReader::new(reader);
                let res = m3u::parse_catalog_reader(&mut fp, base.as_ref(), &source.id)
                    .map_err(|e| map_io(&e));
                match res {
                    Ok(parsed) => {
                        diag::log(&probe.report("download da lista", "ok"));
                        Ok(ConditionalM3uCatalog::Body {
                            parsed: Box::new(parsed),
                            meta,
                            fingerprint: fp.finish(),
                        })
                    }
                    Err(e) => {
                        diag::log(&probe.report("download da lista", e.label()));
                        Err(e)
                    }
                }
            }
        }
    }

    /// Obtém lista com validadores e calcula o resumo durante a leitura.
    pub fn fetch_m3u_conditional(&self, source: &Source, prior: Option<&RemoteMeta>, cancel: &Arc<AtomicBool>) -> Result<ConditionalM3u, NetError> {
        match self.open_m3u_reader(source, &RequestOpts::for_source(source), prior, Some(cancel))? {
            None => Ok(ConditionalM3u::NotModified),
            Some((reader, meta, probe)) => {
                let mut fp = FingerprintReader::new(reader);
                let mut bytes = Vec::new();
                match fp.read_to_end(&mut bytes).map_err(|e| map_io(&e)) {
                    Ok(_) => {
                        diag::log(&probe.report("download da lista", "ok"));
                        Ok(ConditionalM3u::Body { bytes, meta, fingerprint: fp.finish() })
                    }
                    Err(e) => {
                        diag::log(&probe.report("download da lista", e.label()));
                        Err(e)
                    }
                }
            }
        }
    }

    fn open_m3u_reader(
        &self,
        source: &Source,
        opts: &RequestOpts,
        prior: Option<&RemoteMeta>,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Option<M3uReader>, NetError> {
        if source.kind != SourceKind::M3uUrl {
            return Err(NetError::Unsupported(
                "fetch_m3u exige uma fonte M3U por URL".into(),
            ));
        }
        let (body, meta) = match self.send(&source.url, opts, false, prior, MAX_BODY, true, Some(ResourceKind::M3u))? {
            Fetched::NotModified => return Ok(None),
            Fetched::Body { reader, meta } => (reader, meta),
        };
        let probe = TransferProbe::new(meta.length);
        let body: Box<dyn Read + Send> = Box::new(CountingReader::new(body, probe.clone()));
        let body: Box<dyn Read + Send> = match cancel {
            Some(flag) => Box::new(CancelReader::new(body, Arc::clone(flag))),
            None => body,
        };
        let reader = match maybe_gzip_send(BufReader::new(body), self.cfg.max_decoded.m3u).map_err(|e| map_io(&e)) {
            Ok(r) => r,
            Err(e) => {
                diag::log(&probe.report("download da lista", e.label()));
                return Err(e);
            }
        };
        Ok(Some((reader, meta, probe)))
    }

    fn fetch_m3u_inner(
        &self,
        source: &Source,
        opts: &RequestOpts,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Playlist, NetError> {
        let Some((mut reader, _meta, probe)) = self.open_m3u_reader(source, opts, None, cancel)? else {
            return Err(NetError::Http(304));
        };
        let base = Url::parse(&source.url).ok();
        let res = m3u::parse_reader(&mut reader, base.as_ref()).map_err(|e| map_io(&e));
        match &res {
            Ok(_) => diag::log(&probe.report("download da lista", "ok")),
            Err(e) => diag::log(&probe.report("download da lista", e.label())),
        }
        res
    }

    fn fetch_m3u_raw(
        &self,
        source: &Source,
        opts: &RequestOpts,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Vec<u8>, NetError> {
        let Some((mut reader, _meta, probe)) = self.open_m3u_reader(source, opts, None, cancel)? else {
            return Err(NetError::Http(304));
        };
        let mut bytes = Vec::new();
        match reader.read_to_end(&mut bytes).map_err(|e| map_io(&e)) {
            Ok(_) => {
                diag::log(&probe.report("download da lista", "ok"));
                Ok(bytes)
            }
            Err(e) => {
                diag::log(&probe.report("download da lista", e.label()));
                Err(e)
            }
        }
    }

    /// Abre um XMLTV em fluxo; `.gz` é detectado pelos bytes mágicos.
    pub fn fetch_xmltv(&self, url: &str) -> Result<Box<dyn BufRead + Send>, NetError> {
        self.fetch_xmltv_with(url, &RequestOpts::default())
    }

    pub fn fetch_xmltv_with(
        &self,
        url: &str,
        opts: &RequestOpts,
    ) -> Result<Box<dyn BufRead + Send>, NetError> {
        let body = self.get_bulk_kind(url, opts, ResourceKind::Xmltv)?;
        maybe_gzip_send(BufReader::new(body), self.cfg.max_decoded.xmltv).map_err(|e| map_io(&e))
    }

    pub fn fetch_xmltv_conditional(&self, url: &str, opts: &RequestOpts, prior: Option<&RemoteMeta>) -> Result<Fetched, NetError> {
        match self.fetch_xmltv_raw(url, opts, prior, None)? {
            RawXmltv::NotModified => Ok(Fetched::NotModified),
            RawXmltv::Full { reader, meta, .. } | RawXmltv::Resumed { reader, meta, .. } => {
                Ok(Fetched::Body { reader: decode_xmltv_with(reader, self.cfg.max_decoded.xmltv)?, meta })
            }
            // Só existe com `resume`, que aqui é sempre `None`.
            RawXmltv::RangeUnusable => Err(NetError::Parse("faixa inesperada".into())),
        }
    }

    /// GET do XMLTV sem descompressão. Com `resume` pede `Range: bytes=offset-` com `If-Range`: um 206 com
    /// `Content-Range` completo e coerente (início = offset, fim = total - 1, total igual ao conhecido) vira
    /// `Resumed`; um 200 (servidor ignorou a faixa ou o arquivo mudou) vira `Full`, para o chamador recomeçar do
    /// zero; um 206 incoerente é ERRO (nunca vira documento). É sempre UMA conexão por chamada. Só a
    /// retomada pede `Accept-Encoding: identity` (os offsets têm de ser os do arquivo).
    pub fn fetch_xmltv_raw(&self, url: &str, opts: &RequestOpts, prior: Option<&RemoteMeta>, resume: Option<ResumePoint<'_>>) -> Result<RawXmltv, NetError> {
        let mut opts = opts.clone();
        if let Some(point) = resume {
            // Só na retomada: a primeira resposta veio crua (com `Content-Length`, sem codificação), então o
            // `identity` garante a mesma representação para os offsets. No download completo o servidor pode
            // comprimir na hora (guias 5-10x menores); o cliente descomprime sozinho e, sem tamanho, não há parcial.
            opts.identity_encoding = true;
            opts.range = Some(format!("bytes={}-", point.offset));
            opts.if_range = Some(point.validator.to_string());
        }
        let sent = self.send_detailed(url, &opts, false, if resume.is_some() { None } else { prior }, u64::MAX / 2, true, Some(ResourceKind::Xmltv))?;
        if sent.status == 304 {
            return Ok(RawXmltv::NotModified);
        }
        if let Some(point) = resume {
            if sent.status == 206 {
                let range = sent.content_range.as_deref().and_then(parse_content_range);
                return match range {
                    // Faixa coerente, mas o corpo pode não ser o arquivo cru (em pedaços, sem tamanho, ou codificado): não retomável.
                    Some((first, last, total)) if first == point.offset && last + 1 == total && sent.encoded
                        && point.total.is_none_or(|known| known == total) => Ok(RawXmltv::RangeUnusable),
                    Some((first, last, total)) if first == point.offset && last + 1 == total
                        && point.total.is_none_or(|known| known == total) => Ok(RawXmltv::Resumed { reader: sent.reader, meta: sent.meta, total }),
                    _ => Err(NetError::Parse("Content-Range incoerente".into())),
                };
            }
        }
        let meta = sent.meta;
        // Mesmo guia que o já importado (inclusive depois de um 200 em resposta a uma retomada): nada a reprocessar.
        if prior.is_some_and(|old| (old.etag.is_some() && old.etag == meta.etag)
            || (old.last_modified.is_some() && old.last_modified == meta.last_modified
                && old.length.is_some() && old.length == meta.length)) {
            return Ok(RawXmltv::NotModified);
        }
        // br/deflate: decodifica o que sabemos (deflate) ou recusa com mensagem clara; nunca entrega bytes comprimidos ao parser.
        let reader = decode_content_encoding(sent.reader, sent.content_encoding.as_deref())?;
        // O `deflate` expande depois do teto aplicado em `send_detailed`: teto de novo sobre o texto descomprimido.
        let reader: Box<dyn Read + Send> = Box::new(LimitReader::new(reader, self.cfg.max_decoded.xmltv));
        Ok(RawXmltv::Full { reader, meta, encoded: sent.encoded })
    }
}

/// Primeiros bytes indicam texto puro (BOM UTF-8, espaço ASCII, `#`, `<`, `{`, `[`): o servidor declarou
/// `Content-Encoding` em cima de texto sem comprimir; entrega cru em vez de quebrar ou recusar.
fn looks_like_plain_text(head: &[u8]) -> bool {
    head.starts_with(&[0xef, 0xbb, 0xbf])
        || matches!(head.first(), Some(b' ' | b'\t' | b'\r' | b'\n' | b'#' | b'<' | b'{' | b'['))
}

fn is_unsupported_encoding(encoding: &str) -> bool {
    encoding
        .split(',')
        .map(str::trim)
        .any(|part| matches!(part, "br" | "zstd" | "compress" | "x-compress"))
}

/// Decodifica o `Content-Encoding` do guia que o cliente HTTP deixou passar. gzip já vem descomprimido (e sem o
/// cabeçalho); `deflate` é descomprimido aqui (exceto quando os bytes já são texto puro); codificações conhecidas
/// sem suporte (`br`, `zstd`, `compress`, `x-compress`) são recusadas com mensagem clara (exceto se o corpo vier em
/// texto puro); valores estranhos (`UTF-8`, `none`, `binary`, `text/html`) passam crus.
fn decode_content_encoding(reader: Box<dyn Read + Send>, encoding: Option<&str>) -> Result<Box<dyn Read + Send>, NetError> {
    match encoding {
        None | Some("gzip" | "x-gzip") => Ok(reader),
        Some("deflate") => Ok(Box::new(DeflateAuto { raw: Some(BufReader::new(reader)), decoder: None })),
        Some(other) if is_unsupported_encoding(other) => {
            let mut raw = BufReader::new(reader);
            let head = raw.fill_buf().map_err(|e| map_io(&e))?;
            if looks_like_plain_text(head) {
                return Ok(Box::new(raw));
            }
            let name: String = other.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ',' | ' ')).take(24).collect();
            Err(NetError::Unsupported(format!("o servidor comprimiu a resposta com `{name}` (só gzip e deflate são aceitos)")))
        }
        Some(_) => Ok(reader),
    }
}

/// `Content-Encoding: deflate`: o padrão manda zlib, mas parte dos servidores manda deflate puro; se o primeiro
/// byte parecer texto puro, entrega cru; senão o primeiro byte decide entre zlib e deflate puro.
struct DeflateAuto {
    raw: Option<BufReader<Box<dyn Read + Send>>>,
    decoder: Option<Box<dyn Read + Send>>,
}

impl Read for DeflateAuto {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.decoder.is_none() {
            let Some(mut raw) = self.raw.take() else { return Ok(0) };
            let head = raw.fill_buf()?;
            if looks_like_plain_text(head) {
                self.decoder = Some(Box::new(raw));
            } else {
                let zlib = head.len() >= 2 && head[0] & 0x0f == 8 && ((u16::from(head[0]) << 8) | u16::from(head[1])) % 31 == 0;
                self.decoder = Some(if zlib { Box::new(flate2::bufread::ZlibDecoder::new(raw)) } else { Box::new(flate2::bufread::DeflateDecoder::new(raw)) });
            }
        }
        match self.decoder.as_mut() {
            Some(decoder) => decoder.read(buf),
            None => Ok(0),
        }
    }
}

/// `Content-Range: bytes A-B/T` completo (total numérico) como `(A, B, T)`.
fn parse_content_range(value: &str) -> Option<(u64, u64, u64)> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let (first, last) = range.split_once('-')?;
    let (first, last, total) = (first.trim().parse().ok()?, last.trim().parse().ok()?, total.trim().parse().ok()?);
    (first <= last && last < total).then_some((first, last, total))
}

/// Detecta gzip pelos bytes mágicos e devolve o texto XML (teto descomprimido padrão do guia).
pub fn decode_xmltv(reader: Box<dyn Read + Send>) -> Result<Box<dyn BufRead + Send>, NetError> {
    decode_xmltv_with(reader, DecodedLimits::default().xmltv)
}

/// Como [`decode_xmltv`], com teto próprio para o texto descomprimido (`NetConfig::max_decoded.xmltv`): passar dele
/// é `NetError::DecodedTooLarge` na leitura, nunca truncamento.
pub fn decode_xmltv_with(reader: Box<dyn Read + Send>, max_decoded: u64) -> Result<Box<dyn BufRead + Send>, NetError> {
    maybe_gzip_send(BufReader::new(reader), max_decoded).map_err(|e| map_io(&e))
}

/// Leitor que calcula o resumo FNV/comprimento durante a leitura em fluxo sem guardar os bytes.
struct FingerprintReader<R> {
    inner: R,
    len: usize,
    first: u32,
    second: u32,
}

impl<R> FingerprintReader<R> {
    fn new(inner: R) -> Self {
        Self { inner, len: 0, first: 2166136261u32, second: 0x9e3779b9u32 }
    }

    fn finish(self) -> String {
        format!("{}:{:x}:{:x}", self.len, self.first, self.second)
    }
}

impl<R: Read> Read for FingerprintReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.len = self.len.saturating_add(n);
        for &b in &buf[..n] {
            self.first = (self.first ^ u32::from(b)).wrapping_mul(16777619);
            self.second = (self.second ^ (u32::from(b) + 1)).wrapping_mul(2246822519);
        }
        Ok(n)
    }
}

/// Leitor que falha assim que o sinalizador de cancelamento é acionado.
pub struct CancelReader<R> {
    inner: R,
    cancel: Arc<AtomicBool>,
}

impl<R> CancelReader<R> {
    pub fn new(inner: R, cancel: Arc<AtomicBool>) -> Self {
        Self { inner, cancel }
    }
}

impl<R: Read> Read for CancelReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            // `Other` (e não `Interrupted`, que `read_to_end` repetiria).
            return Err(std::io::Error::other("cancelado"));
        }
        self.inner.read(buf)
    }
}

/// Versão `Send` de `iptv_core::xmltv::maybe_gzip` (a do núcleo não exige `Send`).
fn maybe_gzip_send<R: BufRead + Send + 'static>(
    mut r: R,
    max_decoded: u64,
) -> std::io::Result<Box<dyn BufRead + Send>> {
    let is_gz = {
        let head = r.fill_buf()?;
        head.len() >= 2 && head[0] == 0x1f && head[1] == 0x8b
    };
    if is_gz {
        Ok(Box::new(BufReader::new(iptv_core::gzip_tolerante::TolerantGzReader::with_limit(r, max_decoded))))
    } else {
        Ok(Box::new(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn deflate_zlib(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn deflate_puro(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn ler(reader: Box<dyn Read + Send>) -> Result<String, NetError> {
        let mut text = String::new();
        let mut reader = reader;
        reader.read_to_string(&mut text).map_err(|e| map_io(&e))?;
        Ok(text)
    }

    #[test]
    fn content_encoding_deflate_zlib_ou_puro_e_decodificado() {
        for body in [deflate_zlib(b"<tv></tv>"), deflate_puro(b"<tv></tv>")] {
            let reader = decode_content_encoding(Box::new(std::io::Cursor::new(body)), Some("deflate")).unwrap();
            assert_eq!(ler(reader).unwrap(), "<tv></tv>");
        }
    }

    #[test]
    fn content_encoding_desconhecido_e_recusado_com_mensagem_clara_e_texto_puro_passa_cru() {
        for encoding in ["br", "zstd", "compress", "x-compress"] {
            let error = decode_content_encoding(Box::new(std::io::Cursor::new(b"\x8b\x01".to_vec())), Some(encoding)).err().expect("recusa");
            let NetError::Unsupported(message) = &error else { panic!("{error:?}") };
            assert!(message.contains(encoding) && message.contains("gzip e deflate"), "{message}");
        }
        // Valores sem sentido (UTF-8, none, binary, text/html) passam crus.
        for nonsense in ["utf-8", "none", "binary", "text/html"] {
            assert_eq!(ler(decode_content_encoding(Box::new(std::io::Cursor::new(b"<tv/>".to_vec())), Some(nonsense)).unwrap()).unwrap(), "<tv/>");
        }
        // Texto puro rotulado como deflate ou br (BOM, espaço, #, <, {, [) é entregue cru.
        for plain in [&b"<tv/>"[..], b"\xef\xbb\xbf<tv/>", b"  <tv/>", b"#EXTM3U", b"{}", b"[]"] {
            for enc in ["deflate", "br"] {
                let reader = decode_content_encoding(Box::new(std::io::Cursor::new(plain.to_vec())), Some(enc)).unwrap();
                let mut got = Vec::new();
                let mut reader = reader;
                reader.read_to_end(&mut got).unwrap();
                assert_eq!(got, plain, "enc={enc}");
            }
        }
        // Sem codificação: o corpo passa intacto.
        assert_eq!(ler(decode_content_encoding(Box::new(std::io::Cursor::new(b"<tv/>".to_vec())), None).unwrap()).unwrap(), "<tv/>");
        // O nome vindo do servidor não injeta caracteres estranhos na mensagem.
        let error = decode_content_encoding(Box::new(std::io::Cursor::new(b"\x8b\x01".to_vec())), Some("br, foo\r\nx: y")).err().unwrap();
        assert!(!error.to_string().contains('\r') && !error.to_string().contains('\n'));
    }
}