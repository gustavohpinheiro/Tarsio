//! Leitura em fluxo das bases públicas do IMDb (`https://datasets.imdbws.com/`) para o
//! [`RatingsJob`]: da rede (com o DNS escolhido pelo usuário) ou de uma pasta local.
//! Os downloads retomáveis usam arquivos comprimidos temporários, apagados após a importação.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iptv_ratings::{DataFile, RatingsJob};

use crate::client::{Fetched, HttpClient, NetConfig, RemoteMeta, RequestOpts};
use crate::error::NetError;

/// Host das bases públicas.
pub const IMDB_HOST: &str = "datasets.imdbws.com";

/// Falha do trabalho de notas.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImdbError {
    #[error("rede: {0}")]
    Net(#[from] NetError),
    #[error("dados do IMDb: {0}")]
    Data(String),
    #[error("cancelado")]
    Cancelled,
}

/// Cliente para as bases (permite só o host do IMDb; sem limite de tempo por requisição curto,
/// porque os arquivos têm centenas de MB). Compartilha o DNS de `cfg`.
pub fn dataset_client(cfg: &NetConfig) -> HttpClient {
    let mut cfg = cfg.clone();
    cfg.timeout = Duration::from_secs(6 * 3600);
    cfg.connect_timeout = Duration::from_secs(20);
    let mut c = HttpClient::new(&[], cfg);
    c.allow_host(IMDB_HOST);
    c
}

/// `ETag`/`Last-Modified` de `title.ratings.tsv.gz` (o menor; as bases mudam juntas).
pub fn remote_signature(client: &HttpClient, base: &str) -> Result<RemoteMeta, NetError> {
    client.head_meta(&DataFile::Ratings.url_in(base), &RequestOpts::default())
}

/// Assinatura textual estável (`etag|last-modified|tamanho`) para comparar entre execuções.
pub fn signature_text(m: &RemoteMeta) -> String {
    format!(
        "{}|{}|{}",
        m.etag.as_deref().unwrap_or(""),
        m.last_modified.as_deref().unwrap_or(""),
        m.length.unwrap_or(0)
    )
}

/// Inverso de [`signature_text`].
pub fn parse_signature(s: &str) -> RemoteMeta {
    let mut it = s.splitn(3, '|');
    let nz = |x: Option<&str>| x.filter(|v| !v.is_empty()).map(str::to_string);
    RemoteMeta {
        etag: nz(it.next()),
        last_modified: nz(it.next()),
        length: it.next().and_then(|v| v.parse().ok()).filter(|n| *n > 0),
    }
}

/// Progresso global do trabalho.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImdbProgress {
    /// 0 = akas, 1 = basics, 2 = ratings.
    pub file: u8,
    pub file_bytes: u64,
    pub file_total: u64,
    /// 0.0 ..= 1.0 sobre os três arquivos (por bytes comprimidos).
    pub fraction: f64,
}

/// De onde ler os arquivos.
pub enum Origin<'a> {
    /// Cliente + base das URLs (`DEFAULT_BASE` em produção).
    Network(&'a HttpClient, &'a str),
    Dir(&'a Path),
}

fn fraction(totals: &[u64; 3], idx: usize, done: u64) -> f64 {
    let sum: u64 = totals.iter().sum::<u64>().max(1);
    let before: u64 = totals[..idx].iter().sum();
    ((before + done.min(totals[idx])) as f64 / sum as f64).min(1.0)
}

/// Executa as três passagens. `on_progress` roda a cada bloco lido; `cancel` interrompe.
pub fn run_job(
    job: &mut RatingsJob,
    origin: Origin<'_>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(ImdbProgress),
) -> Result<(), ImdbError> {
    let mut totals = [
        DataFile::Akas.approx_size(),
        DataFile::Basics.approx_size(),
        DataFile::Ratings.approx_size(),
    ];
    for (idx, file) in job.order().into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(ImdbError::Cancelled);
        }
        let reader: Box<dyn std::io::Read + Send> = match &origin {
            Origin::Network(c, base) => {
                match c.get_large(&file.url_in(base), &RequestOpts::default(), None)? {
                    Fetched::Body { reader, meta } => {
                        if let Some(l) = meta.length {
                            totals[idx] = l;
                        }
                        reader
                    }
                    Fetched::NotModified => return Err(NetError::Http(304).into()),
                }
            }
            Origin::Dir(d) => {
                let p = d.join(file.file_name());
                let f = File::open(&p)
                    .map_err(|e| ImdbError::Data(format!("{}: {e}", file.file_name())))?;
                totals[idx] = f.metadata().map(|m| m.len()).unwrap_or(totals[idx]);
                Box::new(f)
            }
        };
        let total = totals[idx];
        let mut report = |bytes: u64| {
            on_progress(ImdbProgress {
                file: idx as u8,
                file_bytes: bytes,
                file_total: total,
                fraction: fraction(&totals, idx, bytes),
            });
            !cancel.load(Ordering::Relaxed)
        };
        job.feed_reader(file, reader, &mut report).map_err(|e| {
            if e == "cancelado" || cancel.load(Ordering::Relaxed) {
                ImdbError::Cancelled
            } else {
                ImdbError::Data(e)
            }
        })?;
    }
    on_progress(ImdbProgress {
        file: 2,
        file_bytes: totals[2],
        file_total: totals[2],
        fraction: 1.0,
    });
    Ok(())
}

/// Baixa em arquivo temporário, conservando os bytes sincronizados após cancelamento ou queda.
/// Só anexa se o servidor confirmar a mesma versão e o início exato da faixa.
pub fn download_resumable(
    client: &HttpClient, url: &str, path: &Path, cancel: &AtomicBool, prior_remote: Option<&RemoteMeta>,
    on_bytes: &mut dyn FnMut(u64, u64),
) -> Result<bool, ImdbError> {
    let meta_path = path.with_extension("resume.json");
    let prior = std::fs::read(&meta_path).ok().and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok());
    let version = prior.as_ref().and_then(|v| v["validator"].as_str()).map(str::to_owned);
    let prior_url = prior.as_ref().and_then(|v| v["url"].as_str());
    let prior_total = prior.as_ref().and_then(|v| v["total"].as_u64());
    let mut offset = if version.is_some() && prior_url == Some(url) { std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) } else { 0 };
    if prior_total.is_some_and(|n| offset > n) { offset = 0; }
    if cancel.load(Ordering::Relaxed) { return Err(ImdbError::Cancelled); }
    // Um arquivo já completo também precisa validar a versão antes de ser reutilizado.
    if offset > 0 && prior_total == Some(offset) {
        let probe = client.get_range(url, 0, Some(0), version.as_deref(), None)?;
        if probe.status == 206 && probe.start == Some(0) && probe.total == prior_total && probe.validator == version {
            on_bytes(offset, offset);
            return Ok(false);
        }
        offset = 0;
    }
    let mut response = client.get_range(url, offset, None, if offset > 0 { version.as_deref() } else { None }, if offset == 0 { prior_remote } else { None })?;
    if response.status == 304 { return Ok(true); }
    if offset > 0 && (response.status != 206 || response.start != Some(offset) || response.validator != version || response.total != prior_total) {
        offset = 0;
        response = client.get_range(url, 0, None, None, None)?;
    }
    if response.status == 206 && response.start != Some(offset) { return Err(ImdbError::Data("faixa incorreta".into())); }
    let total = response.total.unwrap_or(0);
    // Primeiro trunca e sincroniza o arquivo anterior; só depois publica a nova versão.
    let mut output = OpenOptions::new().create(true).write(true).truncate(offset == 0).append(offset > 0).open(path)
        .map_err(|e| ImdbError::Data(e.to_string()))?;
    if offset == 0 { output.sync_data().map_err(|e| ImdbError::Data(e.to_string()))?; }
    if let (Some(v), Some(n)) = (&response.validator, response.total) {
        let encoded = serde_json::to_vec(&serde_json::json!({"url":url,"validator":v,"total":n})).map_err(|e| ImdbError::Data(e.to_string()))?;
        std::fs::write(&meta_path, encoded).map_err(|e| ImdbError::Data(e.to_string()))?;
    } else { let _ = std::fs::remove_file(&meta_path); }
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(ImdbError::Cancelled); }
        let mut n = 0;
        while n < buf.len() {
            if cancel.load(Ordering::Relaxed) { return Err(ImdbError::Cancelled); }
            let read = response.reader.read(&mut buf[n..]).map_err(|e| ImdbError::Data(e.to_string()))?;
            if read == 0 { break; }
            n += read;
        }
        if n == 0 { break; }
        if total > 0 && offset + n as u64 > total { return Err(ImdbError::Data("faixa excede o tamanho".into())); }
        output.write_all(&buf[..n]).map_err(|e| ImdbError::Data(e.to_string()))?;
        output.sync_data().map_err(|e| ImdbError::Data(e.to_string()))?;
        offset += n as u64;
        on_bytes(offset, total);
    }
    if total > 0 && offset != total { return Err(ImdbError::Data("download truncado".into())); }
    Ok(false)
}

/// Resultado do download diferencial das notas.
pub enum RatingsFetch {
    /// O servidor respondeu "não modificado" (nada baixado além do cabeçalho).
    NotModified,
    /// Notas atuais dos ids conhecidos e a nova assinatura do arquivo.
    Updated {
        updates: Vec<iptv_ratings::RatingUpdate>,
        signature: String,
        downloaded: u64,
    },
}

/// Atualização diferencial: baixa só `title.ratings.tsv.gz` (~9 MB; `If-None-Match` /
/// `If-Modified-Since` com a assinatura anterior) e devolve as notas dos `ids` conhecidos.
pub fn fetch_ratings_only(
    client: &HttpClient,
    base: &str,
    ids: &[String],
    prior: Option<&RemoteMeta>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(ImdbProgress),
) -> Result<RatingsFetch, ImdbError> {
    let url = DataFile::Ratings.url_in(base);
    let (reader, meta) = match client.get_large(&url, &RequestOpts::default(), prior)? {
        Fetched::NotModified => return Ok(RatingsFetch::NotModified),
        Fetched::Body { reader, meta } => (reader, meta),
    };
    let total = meta.length.unwrap_or(DataFile::Ratings.approx_size());
    let mut job = iptv_ratings::RatingsOnlyJob::new(ids.iter().map(String::as_str));
    let mut bytes = 0u64;
    job.feed_reader(reader, &mut |b| {
        bytes = b;
        on_progress(ImdbProgress {
            file: 2,
            file_bytes: b,
            file_total: total,
            fraction: (b as f64 / total.max(1) as f64).min(1.0),
        });
        !cancel.load(Ordering::Relaxed)
    })
    .map_err(|e| {
        if e == "cancelado" || cancel.load(Ordering::Relaxed) {
            ImdbError::Cancelled
        } else {
            ImdbError::Data(e)
        }
    })?;
    let updates = job.finish().map_err(ImdbError::Data)?;
    Ok(RatingsFetch::Updated {
        updates,
        signature: signature_text(&meta),
        downloaded: bytes,
    })
}
