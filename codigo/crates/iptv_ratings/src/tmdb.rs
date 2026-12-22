// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Confirmação de identidade pela capa (TMDb), sem E/S: lógica pura e testável que o nativo
//! (`iptv_net::tmdb`, ureq com o DNS do usuário) e o wasm (a casca web faz o `fetch`) usam do
//! mesmo jeito.
//!
//! As listas M3U trazem a capa em `image.tmdb.org/t/p/<tamanho>/<arquivo>`. O nome do arquivo não
//! é o id do TMDb e não há busca reversa, mas dá para identificar o título exato: busca-se pelo
//! título limpo (pt-BR) e vê-se se o arquivo da lista é o pôster de algum candidato (o principal,
//! de graça, ou qualquer um de `images`). Achado o candidato, `external_ids` entrega o `imdb_id`.
//! A nota continua vindo das bases locais do IMDb: o TMDb só resolve a **identidade**.
//!
//! [`Session`] é uma máquina de estados "sem E/S": [`Session::step`] diz a próxima requisição
//! (caminho + consulta, **sem** a chave) e [`Session::feed`] recebe o corpo da resposta.
//! [`run_item`] a conduz com um [`Fetcher`] síncrono (nativo e testes).
//!
//! Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::job::storage_key;
use crate::matcher::Kind;
use crate::text::clean_title;

/// Base da API v3.
pub const API_BASE: &str = "https://api.themoviedb.org/3";
/// Host da API (única exceção de rede liberada para este recurso).
pub const API_HOST: &str = "api.themoviedb.org";
/// Host das capas (as URLs da lista estão aqui).
pub const IMAGE_HOST: &str = "image.tmdb.org";
/// Texto de atribuição exigido pelos termos do TMDb.
pub const ATTRIBUTION: &str =
    "Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.";
/// Página do TMDb (o logotipo em texto aponta para cá).
pub const SITE_URL: &str = "https://www.themoviedb.org";
/// Candidatos aprofundados (detalhes + imagens) quando nenhum pôster principal bate.
pub const TOP_CANDIDATES: usize = 5;
/// Limite de requisições por segundo (gentil com a API; o limite deles é maior).
pub const MAX_REQUESTS_PER_SEC: u32 = 20;
/// Requisições médias por item na primeira passagem (estimativa de tempo).
pub const AVG_REQUESTS_PER_ITEM: f64 = 4.0;
/// Valor de `Confidence` gravado quando a capa confirmou o título (`capa`).
pub const CONFIDENCE_POSTER: u8 = 5;
/// `by` gravado em [`TmdbRecord`]: confirmado pela capa.
pub const BY_POSTER: u8 = 1;
/// Identidade escolhida por título e ano, sem confirmação pela capa.
pub const BY_TITLE: u8 = 2;

/// Item a conferir: um filme/série com capa do TMDb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmdbItem {
    pub kind: Kind,
    /// Chave de armazenamento (`título|ano`, ver [`storage_key`]).
    pub key: String,
    /// Texto da busca (título limpo, com acentos).
    pub title: String,
    pub year: Option<i32>,
    /// Arquivo da capa na lista, com a barra inicial (`/abc.jpg`).
    pub poster: String,
}

/// Arquivo (`/abc.jpg`) de uma URL de capa do TMDb; `None` se não for dele.
pub fn poster_path(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    if !host.eq_ignore_ascii_case(IMAGE_HOST) {
        return None;
    }
    let path = path.split(['?', '#']).next()?;
    // `t/p/<tamanho>/<arquivo>`
    let mut it = path.split('/');
    if it.next()? != "t" || it.next()? != "p" {
        return None;
    }
    let _size = it.next()?;
    let file = it.next()?;
    if file.is_empty() || it.next().is_some() {
        return None;
    }
    Some(format!("/{file}"))
}

/// Hash FNV-1a do arquivo da capa, truncado a 52 bits (cabe exato num número do JavaScript):
/// detecta "a capa mudou" sem guardar o texto.
pub fn poster_hash(path: &str) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (h & ((1u64 << 52) - 1)) as i64
}

/// Título para a busca: tira `[...]`, `(...)`, ano e rótulos de qualidade, **mantendo** acentos.
pub fn search_title(name: &str) -> String {
    let cleaned = clean_title(name);
    // palavras de `name` na ordem, só as que sobrevivem à limpeza normalizada
    let mut n = String::new();
    let mut depth_sq = 0u32;
    let mut depth_par = 0u32;
    for c in name.trim().chars() {
        match c {
            '[' => depth_sq += 1,
            ']' if depth_sq > 0 => depth_sq -= 1,
            '(' if depth_sq == 0 => depth_par += 1,
            ')' if depth_sq == 0 && depth_par > 0 => depth_par -= 1,
            _ if depth_sq == 0 && depth_par == 0 => n.push(c),
            _ => {}
        }
    }
    let words: Vec<&str> = n.split_whitespace().collect();
    let key_words: Vec<&str> = cleaned.key.split(' ').filter(|w| !w.is_empty()).collect();
    // junta de volta as palavras originais cujo normalizado faz parte da chave, em ordem
    let mut out: Vec<&str> = Vec::new();
    let mut ki = 0;
    for w in &words {
        let nw = crate::text::normalize(w);
        if nw.is_empty() {
            continue;
        }
        let parts: Vec<&str> = nw.split(' ').collect();
        if ki + parts.len() <= key_words.len() && key_words[ki..ki + parts.len()] == parts[..] {
            ki += parts.len();
            out.push(w);
        }
    }
    let t = out.join(" ");
    let t = t.trim_matches(|c: char| c == '-' || c == ':' || c.is_whitespace());
    if t.is_empty() {
        cleaned.key
    } else {
        t.to_string()
    }
}

/// Monta o item a conferir a partir do título bruto da lista e da URL da capa. `None` se o
/// título é vazio ou a capa não é do TMDb.
pub fn make_item(
    kind: Kind,
    raw_title: &str,
    explicit_year: Option<i32>,
    cover_url: &str,
) -> Option<TmdbItem> {
    let poster = poster_path(cover_url)?;
    let c = clean_title(raw_title);
    if c.key.is_empty() {
        return None;
    }
    let year = c.year.or(explicit_year);
    Some(TmdbItem {
        kind,
        key: storage_key(&c.key, year),
        title: search_title(raw_title),
        year,
        poster,
    })
}

/// Item para identificação por título quando não há uma capa reconhecível.
pub fn make_lookup_item(kind: Kind, raw_title: &str, explicit_year: Option<i32>, cover: Option<&str>) -> Option<TmdbItem> {
    if let Some(item) = cover.and_then(|url| make_item(kind, raw_title, explicit_year, url)) { return Some(item); }
    let cleaned = clean_title(raw_title);
    if cleaned.key.is_empty() { return None; }
    let year = cleaned.year.or(explicit_year);
    Some(TmdbItem { kind, key: storage_key(&cleaned.key, year), title: search_title(raw_title), year, poster: String::new() })
}

/// O item (com a confiança do casamento do IMDb, se houver) entra na fila da capa?
/// Sem casamento, `dica` e `popular` sempre; com `all`, qualquer um ainda não confirmado.
pub fn needs_check(imdb_confidence: Option<u8>, all: bool) -> bool {
    match imdb_confidence {
        None => true,
        Some(CONFIDENCE_POSTER) => false,
        Some(3) | Some(4) => true,
        Some(_) => all,
    }
}

// ------------------------------------------------------------------ dados guardados

/// Resultado guardado por item (cache positivo e negativo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TmdbRecord {
    /// `m` filme, `s` série.
    pub k: String,
    /// Chave `título|ano`.
    pub key: String,
    /// 0 = a capa não foi encontrada (cache negativo).
    #[serde(default)]
    pub tmdb_id: u64,
    /// Vazio quando o TMDb não conhece o IMDb do título.
    #[serde(default)]
    pub imdb_id: String,
    /// [`poster_hash`] da capa conferida (se mudar, confere de novo).
    pub ph: i64,
    /// Instante Unix da conferência.
    #[serde(default)]
    pub at: i64,
    /// Como foi confirmado ([`BY_POSTER`]).
    #[serde(default)]
    pub by: u8,
}

impl TmdbRecord {
    pub fn kind(&self) -> Option<Kind> {
        self.k.chars().next().and_then(Kind::from_char)
    }

    /// Confirmado com IMDb (serve para sobrepor o casamento por título).
    pub fn confirmed(&self) -> bool {
        self.tmdb_id != 0 && !self.imdb_id.is_empty()
    }

    pub fn from_outcome(item: &TmdbItem, outcome: &Outcome, at: i64) -> TmdbRecord {
        let (tmdb_id, imdb_id, by) = match outcome {
            Outcome::Confirmed(c) => (c.tmdb_id, c.imdb_id.clone().unwrap_or_default(), if item.poster.is_empty() { BY_TITLE } else { BY_POSTER }),
            Outcome::NotFound => (0, String::new(), 0),
        };
        TmdbRecord {
            k: item.kind.as_char().to_string(),
            key: item.key.clone(),
            tmdb_id,
            imdb_id,
            ph: poster_hash(&item.poster),
            at,
            by,
        }
    }
}

/// Prazo máximo de cache local de dados do TMDb: 180 dias (até 6 meses, termos do TMDb).
pub const TMDB_CACHE_MAX_SECS: i64 = 180 * 86_400;

/// Resultados sem identidade são renovados em 7/30 dias; identificações confirmadas expiram em 180 dias (termos do TMDb).
pub fn cache_current(at: i64, tmdb_id: u64, imdb_id: &str, now: i64) -> bool {
    let ttl = if tmdb_id != 0 && !imdb_id.is_empty() {
        TMDB_CACHE_MAX_SECS
    } else if tmdb_id == 0 {
        30 * 86400
    } else {
        7 * 86400
    };
    // Data no futuro (dado corrompido) vale como vencida, com folga de 1 dia; se o relógio do aparelho
    // está claramente atrasado (antes de 2026-12-01, a primeira versão pública), o dado continua valendo.
    const CLOCK_FLOOR_SECS: i64 = 1_796_083_200;
    let future = now >= CLOCK_FLOOR_SECS && at > now.saturating_add(86_400);
    at > 0 && !future && now.saturating_sub(at) < ttl
}

/// [`TmdbItem`] em JSON (`k` = `m`/`s`), para a casca web.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TmdbItemJson {
    pub k: String,
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub year: Option<i32>,
    pub poster: String,
}

impl From<&TmdbItem> for TmdbItemJson {
    fn from(i: &TmdbItem) -> Self {
        TmdbItemJson {
            k: i.kind.as_char().to_string(),
            key: i.key.clone(),
            title: i.title.clone(),
            year: i.year,
            poster: i.poster.clone(),
        }
    }
}

impl TmdbItemJson {
    pub fn to_item(&self) -> Option<TmdbItem> {
        Some(TmdbItem {
            kind: self.k.chars().next().and_then(Kind::from_char)?,
            key: self.key.clone(),
            title: self.title.clone(),
            year: self.year,
            poster: self.poster.clone(),
        })
    }
}

/// O que fazer com a nota de um item ao aplicar a confirmação pela capa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOp {
    /// Grava `imdb_id` com esta nota/votos e confiança `capa`.
    Put(u16, u32),
    /// Mesmo título e sem nota nova: só marca como confirmado pela capa.
    Mark,
    /// O título certo não tem nota: remove a nota do casamento errado.
    Delete,
    Nothing,
}

/// Efeito contado do [`ApplyOp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyEffect {
    Overridden,
    Added,
    Confirmed,
    Removed,
    Nothing,
}

/// Decide a aplicação: `current` = `imdb_id` hoje ligado ao item, `rating` = nota do `imdb_id`
/// confirmado (se conhecida). A capa sempre vence o casamento por título.
pub fn decide_apply(
    current: Option<&str>,
    imdb: &str,
    rating: Option<(u16, u32)>,
) -> (ApplyOp, ApplyEffect) {
    match (rating, current) {
        (Some((r, v)), Some(c)) if c == imdb => (ApplyOp::Put(r, v), ApplyEffect::Confirmed),
        (Some((r, v)), Some(_)) => (ApplyOp::Put(r, v), ApplyEffect::Overridden),
        (Some((r, v)), None) => (ApplyOp::Put(r, v), ApplyEffect::Added),
        (None, Some(c)) if c == imdb => (ApplyOp::Mark, ApplyEffect::Confirmed),
        (None, Some(_)) => (ApplyOp::Delete, ApplyEffect::Removed),
        (None, None) => (ApplyOp::Nothing, ApplyEffect::Nothing),
    }
}

/// Resultado da conferência de um item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Confirmed(Confirmed),
    NotFound,
}

/// Título confirmado pela capa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmed {
    pub tmdb_id: u64,
    pub imdb_id: Option<String>,
    /// Título no TMDb (para conferência humana).
    pub title: String,
    pub year: Option<i32>,
    /// Sinopse em pt-BR, se veio.
    pub overview: Option<String>,
}

// ------------------------------------------------------------------ JSON do TMDb

#[derive(Deserialize)]
struct SearchResp {
    #[serde(default)]
    results: Vec<Hit>,
}

#[derive(Deserialize, Clone, Debug)]
struct Hit {
    id: u64,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default, alias = "name")]
    title: Option<String>,
    #[serde(default, alias = "original_name")]
    original_title: Option<String>,
    #[serde(default, alias = "first_air_date")]
    release_date: Option<String>,
}

#[derive(Deserialize)]
struct Details {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    imdb_id: Option<String>,
    #[serde(default, alias = "name")]
    title: Option<String>,
    #[serde(default, alias = "first_air_date")]
    release_date: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    external_ids: Option<ExternalIds>,
    #[serde(default)]
    images: Option<Images>,
}

#[derive(Deserialize)]
struct ExternalIds {
    #[serde(default)]
    imdb_id: Option<String>,
}

#[derive(Deserialize)]
struct Images {
    #[serde(default)]
    posters: Vec<Image>,
}

#[derive(Deserialize)]
struct Image {
    #[serde(default)]
    file_path: String,
}

fn year_of(date: &Option<String>) -> Option<i32> {
    date.as_deref()?.get(..4)?.parse().ok()
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Details {
    fn imdb(&self) -> Option<String> {
        non_empty(self.imdb_id.clone())
            .or_else(|| non_empty(self.external_ids.as_ref().and_then(|e| e.imdb_id.clone())))
            .filter(|s| s.starts_with("tt"))
    }

    fn has_poster(&self, file: &str) -> bool {
        self.poster_path.as_deref() == Some(file)
            || self
                .images
                .as_ref()
                .is_some_and(|i| i.posters.iter().any(|p| p.file_path == file))
    }

    fn confirmed(self, id: u64) -> Confirmed {
        Confirmed {
            tmdb_id: if self.id != 0 { self.id } else { id },
            imdb_id: self.imdb(),
            year: year_of(&self.release_date),
            title: self.title.unwrap_or_default(),
            overview: non_empty(self.overview),
        }
    }
}

// ------------------------------------------------------------------ URLs

fn pct(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn media(kind: Kind) -> &'static str {
    match kind {
        Kind::Movie => "movie",
        Kind::Series => "tv",
    }
}

/// `/search/movie?...` (sem a chave). `lang` = `None` busca sem idioma.
pub fn search_path(kind: Kind, query: &str, year: Option<i32>, lang: Option<&str>) -> String {
    let mut p = format!(
        "/search/{}?query={}&include_adult=false&page=1",
        media(kind),
        pct(query)
    );
    if let Some(l) = lang {
        p.push_str(&format!("&language={l}"));
    }
    if let Some(y) = year {
        let f = if kind == Kind::Movie {
            "year"
        } else {
            "first_air_date_year"
        };
        p.push_str(&format!("&{f}={y}"));
    }
    p
}

/// Detalhes com `external_ids` (e, se `images`, os pôsteres de todos os idiomas úteis).
pub fn details_path(kind: Kind, id: u64, images: bool) -> String {
    if images {
        format!(
            "/{}/{id}?language=pt-BR&append_to_response=images,external_ids&include_image_language=pt,en,null",
            media(kind)
        )
    } else {
        format!(
            "/{}/{id}?language=pt-BR&append_to_response=external_ids",
            media(kind)
        )
    }
}

/// Teste da chave (barato).
pub const TEST_PATH: &str = "/configuration";

// ------------------------------------------------------------------ máquina de estados

#[derive(Debug, Clone)]
enum Stage {
    /// Esperando a busca da tentativa `attempt`.
    Search {
        attempt: usize,
    },
    /// Esperando os detalhes do candidato cujo pôster principal bateu.
    Verify {
        id: u64,
    },
    /// Aprofundando o candidato `idx` de `cands` (detalhes + imagens).
    Deep {
        attempt: usize,
        idx: usize,
        had_hits: bool,
    },
    Done,
}

/// Conferência de um item: pede requisições e consome as respostas.
pub struct Session {
    item: TmdbItem,
    attempts: Vec<(Option<&'static str>, Option<i32>)>,
    stage: Stage,
    cands: Vec<u64>,
    checked: HashSet<u64>,
    pending: String,
    outcome: Option<Outcome>,
    requests: u32,
}

/// Próximo passo da [`Session`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Faça este GET (caminho com consulta, sem a chave) e entregue o corpo a [`Session::feed`].
    Fetch(String),
    Done(Outcome),
}

impl Session {
    pub fn new(item: TmdbItem) -> Session {
        let mut attempts = Vec::new();
        if item.year.is_some() {
            attempts.push((Some("pt-BR"), item.year));
        }
        attempts.push((Some("pt-BR"), None));
        attempts.push((None, None));
        let mut s = Session {
            item,
            attempts,
            stage: Stage::Done,
            cands: Vec::new(),
            checked: HashSet::new(),
            pending: String::new(),
            outcome: None,
            requests: 0,
        };
        s.start_search(0);
        s
    }

    pub fn item(&self) -> &TmdbItem {
        &self.item
    }

    /// Requisições entregues até agora.
    pub fn requests(&self) -> u32 {
        self.requests
    }

    fn start_search(&mut self, attempt: usize) {
        let (lang, year) = self.attempts[attempt];
        self.pending = search_path(self.item.kind, &self.item.title, year, lang);
        self.stage = Stage::Search { attempt };
    }

    fn finish(&mut self, o: Outcome) {
        self.outcome = Some(o);
        self.stage = Stage::Done;
    }

    /// Passa para a próxima tentativa de busca (ou termina sem achar): sem resultado, alarga a
    /// busca; com resultados que não batem, só repete sem o ano (pode estar errado na lista).
    fn advance(&mut self, attempt: usize, had_hits: bool) {
        let stop_with_hits = !self.item.poster.is_empty() && had_hits && self.attempts[attempt].1.is_none();
        if attempt + 1 < self.attempts.len() && !stop_with_hits {
            self.start_search(attempt + 1);
        } else {
            self.finish(Outcome::NotFound);
        }
    }

    pub fn step(&self) -> Step {
        match (&self.stage, &self.outcome) {
            (Stage::Done, Some(o)) => Step::Done(o.clone()),
            (Stage::Done, None) => Step::Done(Outcome::NotFound),
            _ => Step::Fetch(self.pending.clone()),
        }
    }

    /// 404 do servidor (id sumiu): equivale a uma resposta vazia.
    pub fn feed_missing(&mut self) {
        self.feed("{}");
    }

    /// Entrega o corpo da resposta da última [`Step::Fetch`].
    pub fn feed(&mut self, body: &str) {
        self.requests += 1;
        match self.stage.clone() {
            Stage::Done => {}
            Stage::Search { attempt } => self.on_search(attempt, body),
            Stage::Verify { id } => {
                let d: Option<Details> = serde_json::from_str(body).ok();
                let c = match d {
                    Some(d) => d.confirmed(id),
                    None => Confirmed {
                        tmdb_id: id,
                        imdb_id: None,
                        title: String::new(),
                        year: None,
                        overview: None,
                    },
                };
                self.finish(Outcome::Confirmed(c));
            }
            Stage::Deep {
                attempt,
                idx,
                had_hits,
            } => {
                let id = self.cands[idx];
                if let Ok(d) = serde_json::from_str::<Details>(body) {
                    if d.has_poster(&self.item.poster) {
                        return self.finish(Outcome::Confirmed(d.confirmed(id)));
                    }
                }
                self.next_deep(attempt, idx + 1, had_hits);
            }
        }
    }

    fn next_deep(&mut self, attempt: usize, idx: usize, had_hits: bool) {
        if idx < self.cands.len() {
            self.pending = details_path(self.item.kind, self.cands[idx], true);
            self.stage = Stage::Deep {
                attempt,
                idx,
                had_hits,
            };
        } else {
            self.advance(attempt, had_hits);
        }
    }

    fn on_search(&mut self, attempt: usize, body: &str) {
        let hits = serde_json::from_str::<SearchResp>(body)
            .map(|r| r.results)
            .unwrap_or_default();
        if hits.is_empty() {
            return self.advance(attempt, false);
        }
        if self.item.poster.is_empty() {
            let title_key = clean_title(&self.item.title).key;
            let matches: Vec<_> = hits.iter().filter(|h| {
                h.id != 0 && [h.title.as_deref(), h.original_title.as_deref()].into_iter().flatten().any(|t| clean_title(t).key == title_key)
                    && (self.item.kind != Kind::Series || self.item.year.is_some() || h.original_title.as_deref().is_some_and(|t| clean_title(t).key == title_key))
                    && self.item.year.is_none_or(|year| year_of(&h.release_date) == Some(year))
            }).collect();
            if matches.len() == 1 {
                self.pending = details_path(self.item.kind, matches[0].id, false);
                self.stage = Stage::Verify { id: matches[0].id };
            } else if matches.len() > 1 {
                self.finish(Outcome::NotFound);
            } else {
                self.advance(attempt, true);
            }
            return;
        }
        // 1) de graça: o pôster principal de algum resultado é o da lista
        if let Some(h) = hits
            .iter()
            .find(|h| h.poster_path.as_deref() == Some(self.item.poster.as_str()))
        {
            // já temos título/ano da busca; os detalhes trazem o imdb_id
            self.pending = details_path(self.item.kind, h.id, false);
            self.stage = Stage::Verify { id: h.id };
            return;
        }
        // 2) aprofunda os primeiros candidatos ainda não vistos
        self.cands = hits
            .iter()
            .map(|h| h.id)
            .filter(|id| self.checked.insert(*id))
            .take(TOP_CANDIDATES)
            .collect();
        self.next_deep(attempt, 0, true);
    }
}

/// Quem faz o GET (síncrono; nativo e testes). `path` não leva a chave.
pub trait Fetcher {
    /// Corpo da resposta; `Ok(None)` = 404.
    fn get(&self, path: &str) -> Result<Option<String>, String>;
}

/// Conduz uma conferência até o fim. Erros de rede abortam (nada deve ser gravado).
pub fn run_item(f: &dyn Fetcher, item: TmdbItem) -> Result<(Outcome, u32), String> {
    let mut s = Session::new(item);
    loop {
        match s.step() {
            Step::Done(o) => return Ok((o, s.requests())),
            Step::Fetch(p) => match f.get(&p)? {
                Some(b) => s.feed(&b),
                None => s.feed_missing(),
            },
        }
    }
}

/// Segundos estimados para `items` itens (primeira passagem, no limite de requisições por
/// segundo).
pub fn estimate_secs(items: u32) -> u32 {
    (f64::from(items) * AVG_REQUESTS_PER_ITEM / f64::from(MAX_REQUESTS_PER_SEC)).ceil() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// Falso TMDb: caminho -> corpo, e o registro das chamadas.
    struct Mock {
        routes: HashMap<String, String>,
        calls: RefCell<Vec<String>>,
    }

    impl Mock {
        fn new(routes: &[(&str, &str)]) -> Mock {
            Mock {
                routes: routes
                    .iter()
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .collect(),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Fetcher for Mock {
        fn get(&self, path: &str) -> Result<Option<String>, String> {
            self.calls.borrow_mut().push(path.to_string());
            Ok(self.routes.get(path).cloned())
        }
    }

    fn item(title: &str, year: Option<i32>, poster: &str) -> TmdbItem {
        TmdbItem {
            kind: Kind::Movie,
            key: storage_key(&clean_title(title).key, year),
            title: title.to_string(),
            year,
            poster: poster.to_string(),
        }
    }

    const CHAO_SEARCH: &str = r#"{"page":1,"results":[
        {"id":1111,"title":"ChaO","release_date":"2025-04-02","poster_path":"/outra.jpg"},
        {"id":2222,"title":"Chão","release_date":"2019-08-01","poster_path":"/chao.jpg"}]}"#;

    #[test]
    fn serie_sem_ano_exige_titulo_original() {
        let item = make_lookup_item(Kind::Series, "Casa", None, None).unwrap();
        let mut s = Session::new(item.clone());
        let translated = r#"{"results":[{"id":7,"name":"Casa","original_name":"Home"}]}"#;
        s.feed(translated);
        s.feed(translated);
        assert!(matches!(s.step(), Step::Done(Outcome::NotFound)));
        let mut original = Session::new(item);
        original.feed(r#"{"results":[{"id":7,"name":"Casa","original_name":"Casa"}]}"#);
        assert!(matches!(original.step(), Step::Fetch(ref p) if p.contains("/tv/7?")));
        let item_with_year = make_lookup_item(Kind::Series, "Casa (2020)", None, None).unwrap();
        assert_eq!(item_with_year.year, Some(2020));
        let mut dated = Session::new(item_with_year);
        dated.feed(r#"{"results":[{"id":7,"name":"Casa","original_name":"Home","first_air_date":"2020-01-01"}]}"#);
        assert!(matches!(dated.step(), Step::Fetch(ref p) if p.contains("/tv/7?")));
    }

    #[test]
    fn identidade_sem_capa_exige_titulo_unico_e_ano() {
        let item = make_lookup_item(Kind::Movie, "Filme Bom (2020)", None, None).unwrap();
        assert!(item.poster.is_empty());
        let mut s = Session::new(item);
        s.feed(r#"{"results":[{"id":7,"title":"Filme Bom","release_date":"2020-01-01"}]}"#);
        assert!(matches!(s.step(), Step::Fetch(ref p) if p.contains("/movie/7?")));
        s.feed(r#"{"id":7,"external_ids":{"imdb_id":"tt0000007"}}"#);
        assert!(matches!(s.step(), Step::Done(Outcome::Confirmed(ref c)) if c.imdb_id.as_deref() == Some("tt0000007")));
        let mut ambiguous = Session::new(make_lookup_item(Kind::Movie, "Filme Bom (2020)", None, None).unwrap());
        let body = r#"{"results":[{"id":7,"title":"Filme Bom","release_date":"2020-01-01"},{"id":8,"title":"Filme Bom","release_date":"2020-02-01"}]}"#;
        ambiguous.feed(body);
        assert!(matches!(ambiguous.step(), Step::Done(Outcome::NotFound)));
    }

    #[test]
    fn consulta_titulo_original_e_renova_negativos() {
        let mut s = Session::new(make_lookup_item(Kind::Movie, "Original (2020)", None, None).unwrap());
        s.feed(r#"{"results":[{"id":7,"title":"Traduzido","original_title":"Original","release_date":"2020-01-01"}]}"#);
        assert!(matches!(s.step(), Step::Fetch(ref p) if p.contains("/movie/7?")));
        let mut s = Session::new(make_lookup_item(Kind::Movie, "Original (2020)", None, None).unwrap());
        let other = r#"{"results":[{"id":8,"title":"Outro","release_date":"2020-01-01"}]}"#;
        s.feed(other); s.feed(other);
        assert!(matches!(s.step(), Step::Fetch(ref p) if !p.contains("language=")));
        assert!(cache_current(1_797_000_000, 2, "tt123", 1_577_836_800), "relógio de fábrica não vence o dado");
        assert!(!cache_current(1_900_000_000, 2, "tt123", 1_797_000_000), "data no futuro vence");
        assert!(cache_current(100, 0, "", 100 + 29*86400));
        assert!(!cache_current(100, 0, "", 100 + 30*86400));
        assert!(!cache_current(100, 2, "", 100 + 7*86400));
        assert!(cache_current(100, 2, "tt123", 100 + 100*86400));
    }

    #[test]
    fn extrai_arquivo_da_capa() {
        assert_eq!(
            poster_path("https://image.tmdb.org/t/p/w500/abc123.jpg"),
            Some("/abc123.jpg".into())
        );
        assert_eq!(
            poster_path("http://IMAGE.TMDB.ORG/t/p/original/x.png?v=1"),
            Some("/x.png".into())
        );
        assert_eq!(poster_path("https://exemplo.com/t/p/w500/abc.jpg"), None);
        assert_eq!(poster_path("https://image.tmdb.org/t/p/w500/"), None);
        assert_eq!(poster_path("https://image.tmdb.org/outro/abc.jpg"), None);
        assert_eq!(poster_path("sem url"), None);
    }

    #[test]
    fn hash_cabe_em_numero_js() {
        for p in ["/a.jpg", "/abcDEF123456.jpg", "/x"] {
            assert!((0..(1i64 << 53)).contains(&poster_hash(p)));
        }
    }

    #[test]
    fn hash_estavel_e_distinto() {
        assert_eq!(poster_hash("/a.jpg"), poster_hash("/a.jpg"));
        assert_ne!(poster_hash("/a.jpg"), poster_hash("/b.jpg"));
    }

    #[test]
    fn titulo_de_busca_mantem_acentos_e_tira_rotulos() {
        assert_eq!(search_title("Chão (2019) [L] 4K"), "Chão");
        assert_eq!(search_title("O Espelho - 2015"), "O Espelho");
        assert_eq!(search_title("Amélie Dublado"), "Amélie");
        assert_eq!(search_title("Grid [HDR]"), "Grid");
    }

    #[test]
    fn monta_item_so_com_capa_do_tmdb() {
        let it = make_item(
            Kind::Movie,
            "Chão (2019)",
            None,
            "https://image.tmdb.org/t/p/w500/chao.jpg",
        )
        .unwrap();
        assert_eq!(it.key, "chao|2019");
        assert_eq!(it.poster, "/chao.jpg");
        assert_eq!(it.title, "Chão");
        assert!(make_item(Kind::Movie, "Chão", None, "https://x.com/a.jpg").is_none());
        assert!(make_item(
            Kind::Movie,
            "",
            None,
            "https://image.tmdb.org/t/p/w500/a.jpg"
        )
        .is_none());
    }

    #[test]
    fn regra_da_fila() {
        assert!(needs_check(None, false));
        assert!(needs_check(Some(3), false));
        assert!(needs_check(Some(4), false));
        assert!(!needs_check(Some(1), false));
        assert!(!needs_check(Some(2), false));
        assert!(needs_check(Some(1), true));
        assert!(needs_check(Some(2), true));
        assert!(!needs_check(Some(CONFIDENCE_POSTER), true));
    }

    #[test]
    fn caminhos_usam_idioma_ano_e_ids() {
        assert_eq!(
            search_path(Kind::Movie, "Chão", Some(2019), Some("pt-BR")),
            "/search/movie?query=Ch%C3%A3o&include_adult=false&page=1&language=pt-BR&year=2019"
        );
        assert_eq!(
            search_path(Kind::Series, "A B", Some(2020), None),
            "/search/tv?query=A%20B&include_adult=false&page=1&first_air_date_year=2020"
        );
        assert!(details_path(Kind::Series, 7, true)
            .starts_with("/tv/7?language=pt-BR&append_to_response=images,external_ids"));
        assert!(!details_path(Kind::Movie, 7, false).contains("images"));
    }

    #[test]
    fn poster_principal_bate_de_graca_e_pega_o_imdb() {
        let m = Mock::new(&[
            (
                "/search/movie?query=Ch%C3%A3o&include_adult=false&page=1&language=pt-BR&year=2019",
                CHAO_SEARCH,
            ),
            (
                "/movie/2222?language=pt-BR&append_to_response=external_ids",
                r#"{"id":2222,"title":"Chão","release_date":"2019-08-01","overview":"Sinopse.",
                    "imdb_id":"tt9843402","external_ids":{"imdb_id":"tt9843402"}}"#,
            ),
        ]);
        let (o, n) = run_item(&m, item("Chão", Some(2019), "/chao.jpg")).unwrap();
        assert_eq!(n, 2, "uma busca + uma consulta de detalhes");
        let Outcome::Confirmed(c) = o else {
            panic!("esperava confirmado")
        };
        assert_eq!(c.tmdb_id, 2222);
        assert_eq!(c.imdb_id.as_deref(), Some("tt9843402"));
        assert_eq!(c.year, Some(2019));
        assert_eq!(c.overview.as_deref(), Some("Sinopse."));
    }

    #[test]
    fn serie_pega_imdb_em_external_ids() {
        let m = Mock::new(&[
            (
                "/search/tv?query=Dark&include_adult=false&page=1&language=pt-BR",
                r#"{"results":[{"id":70523,"name":"Dark","first_air_date":"2017-12-01","poster_path":"/dark.jpg"}]}"#,
            ),
            (
                "/tv/70523?language=pt-BR&append_to_response=external_ids",
                r#"{"id":70523,"name":"Dark","external_ids":{"imdb_id":"tt5753856"}}"#,
            ),
        ]);
        let mut it = item("Dark", None, "/dark.jpg");
        it.kind = Kind::Series;
        let (o, _) = run_item(&m, it).unwrap();
        let Outcome::Confirmed(c) = o else { panic!() };
        assert_eq!(c.imdb_id.as_deref(), Some("tt5753856"));
    }

    #[test]
    fn aprofunda_por_imagens_quando_o_principal_nao_bate() {
        let m = Mock::new(&[
            (
                "/search/movie?query=O%20Espelho&include_adult=false&page=1&language=pt-BR",
                r#"{"results":[
                    {"id":1,"title":"O Espelho","release_date":"1975-01-01","poster_path":"/a.jpg"},
                    {"id":2,"title":"O Espelho","release_date":"2015-01-01","poster_path":"/b.jpg"}]}"#,
            ),
            (
                "/movie/1?language=pt-BR&append_to_response=images,external_ids&include_image_language=pt,en,null",
                r#"{"id":1,"poster_path":"/a.jpg","images":{"posters":[{"file_path":"/a.jpg"}]},"imdb_id":"tt0072443"}"#,
            ),
            (
                "/movie/2?language=pt-BR&append_to_response=images,external_ids&include_image_language=pt,en,null",
                r#"{"id":2,"poster_path":"/b.jpg","images":{"posters":[{"file_path":"/b.jpg"},{"file_path":"/da-lista.jpg"}]},
                    "external_ids":{"imdb_id":"tt5035240"}}"#,
            ),
        ]);
        let (o, n) = run_item(&m, item("O Espelho", None, "/da-lista.jpg")).unwrap();
        assert_eq!(n, 3);
        let Outcome::Confirmed(c) = o else { panic!() };
        assert_eq!((c.tmdb_id, c.imdb_id.as_deref()), (2, Some("tt5035240")));
    }

    #[test]
    fn sem_resultado_tenta_sem_ano_e_depois_sem_idioma() {
        let m = Mock::new(&[(
            "/search/movie?query=Raro&include_adult=false&page=1&language=pt-BR",
            r#"{"results":[]}"#,
        )]);
        let (o, n) = run_item(&m, item("Raro", Some(2001), "/x.jpg")).unwrap();
        assert_eq!(o, Outcome::NotFound);
        assert_eq!(n, 3, "com ano, sem ano, sem idioma");
        let calls = m.calls.borrow();
        assert!(calls[0].ends_with("&language=pt-BR&year=2001"));
        assert!(calls[1].ends_with("&language=pt-BR"));
        assert!(!calls[2].contains("language"));
    }

    #[test]
    fn ano_errado_tenta_de_novo_sem_ano() {
        // a busca com o ano retorna só um homônimo; sem o ano aparece o certo
        let m = Mock::new(&[
            (
                "/search/movie?query=Casa&include_adult=false&page=1&language=pt-BR&year=2010",
                r#"{"results":[{"id":9,"title":"Casa","release_date":"2010-01-01","poster_path":"/z.jpg"}]}"#,
            ),
            (
                "/movie/9?language=pt-BR&append_to_response=images,external_ids&include_image_language=pt,en,null",
                r#"{"id":9,"poster_path":"/z.jpg","images":{"posters":[]}}"#,
            ),
            (
                "/search/movie?query=Casa&include_adult=false&page=1&language=pt-BR",
                r#"{"results":[{"id":9,"poster_path":"/z.jpg"},{"id":10,"title":"Casa","release_date":"2011-01-01","poster_path":"/alvo.jpg"}]}"#,
            ),
            (
                "/movie/10?language=pt-BR&append_to_response=external_ids",
                r#"{"id":10,"title":"Casa","imdb_id":"tt0000010"}"#,
            ),
        ]);
        let (o, _) = run_item(&m, item("Casa", Some(2010), "/alvo.jpg")).unwrap();
        let Outcome::Confirmed(c) = o else { panic!() };
        assert_eq!(c.tmdb_id, 10);
        // o candidato 9 não é consultado de novo
        assert_eq!(
            m.calls
                .borrow()
                .iter()
                .filter(|c| c.starts_with("/movie/9"))
                .count(),
            1
        );
    }

    #[test]
    fn nao_acha_a_capa_vira_negativo() {
        let m = Mock::new(&[
            (
                "/search/movie?query=Chao&include_adult=false&page=1&language=pt-BR",
                CHAO_SEARCH,
            ),
            (
                "/movie/1111?language=pt-BR&append_to_response=images,external_ids&include_image_language=pt,en,null",
                r#"{"id":1111,"images":{"posters":[]}}"#,
            ),
            (
                "/movie/2222?language=pt-BR&append_to_response=images,external_ids&include_image_language=pt,en,null",
                r#"{"id":2222,"images":{"posters":[]}}"#,
            ),
        ]);
        let (o, _) = run_item(&m, item("Chao", None, "/inexistente.jpg")).unwrap();
        assert_eq!(o, Outcome::NotFound);
        let r = TmdbRecord::from_outcome(&item("Chao", None, "/inexistente.jpg"), &o, 5);
        assert_eq!(r.tmdb_id, 0);
        assert!(!r.confirmed());
    }

    #[test]
    fn limita_candidatos_aprofundados() {
        let results: Vec<String> = (1..=9)
            .map(|i| format!(r#"{{"id":{i},"poster_path":"/p{i}.jpg"}}"#))
            .collect();
        let search = format!(r#"{{"results":[{}]}}"#, results.join(","));
        let m = Mock::new(&[(
            "/search/movie?query=Muitos&include_adult=false&page=1&language=pt-BR",
            &search,
        )]);
        let (o, _) = run_item(&m, item("Muitos", None, "/nada.jpg")).unwrap();
        assert_eq!(o, Outcome::NotFound);
        let deep = m
            .calls
            .borrow()
            .iter()
            .filter(|c| c.starts_with("/movie/"))
            .count();
        assert_eq!(deep, TOP_CANDIDATES);
    }

    #[test]
    fn confirmado_sem_imdb_nao_sobrepoe() {
        let m = Mock::new(&[
            (
                "/search/movie?query=Chao&include_adult=false&page=1&language=pt-BR",
                CHAO_SEARCH,
            ),
            (
                "/movie/2222?language=pt-BR&append_to_response=external_ids",
                r#"{"id":2222,"imdb_id":"","external_ids":{"imdb_id":null}}"#,
            ),
        ]);
        let it = item("Chao", None, "/chao.jpg");
        let (o, _) = run_item(&m, it.clone()).unwrap();
        let r = TmdbRecord::from_outcome(&it, &o, 5);
        assert_eq!(r.tmdb_id, 2222);
        assert!(!r.confirmed());
    }

    #[test]
    fn erro_de_rede_aborta() {
        struct Falha;
        impl Fetcher for Falha {
            fn get(&self, _: &str) -> Result<Option<String>, String> {
                Err("sem rede".into())
            }
        }
        assert!(run_item(&Falha, item("X", None, "/x.jpg")).is_err());
    }

    #[test]
    fn decisao_de_aplicacao() {
        use ApplyEffect::{Added, Confirmed, Overridden, Removed};
        use ApplyOp::{Delete, Mark, Put};
        assert_eq!(
            decide_apply(Some("a"), "b", Some((7, 1))),
            (Put(7, 1), Overridden)
        );
        assert_eq!(decide_apply(None, "b", Some((7, 1))), (Put(7, 1), Added));
        assert_eq!(
            decide_apply(Some("b"), "b", Some((7, 1))),
            (Put(7, 1), Confirmed)
        );
        assert_eq!(decide_apply(Some("b"), "b", None), (Mark, Confirmed));
        assert_eq!(decide_apply(Some("a"), "b", None), (Delete, Removed));
        assert_eq!(
            decide_apply(None, "b", None),
            (ApplyOp::Nothing, ApplyEffect::Nothing)
        );
    }

    #[test]
    fn estimativa_de_tempo() {
        assert_eq!(estimate_secs(0), 0);
        assert_eq!(estimate_secs(1000), 200);
    }

    #[test]
    fn cache_positivo_expira_em_180_dias() {
        let t0 = 1_700_000_000;
        assert!(cache_current(t0, 42, "tt1234567", t0 + TMDB_CACHE_MAX_SECS - 1));
        assert!(!cache_current(t0, 42, "tt1234567", t0 + TMDB_CACHE_MAX_SECS));
        assert!(!cache_current(t0, 42, "tt1234567", t0 + TMDB_CACHE_MAX_SECS + 86_400));
    }
}
