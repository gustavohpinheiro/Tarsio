// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Trabalhos de notas em fluxo. O aparelho nunca guarda a base completa do IMDb:
//!
//! * [`RatingsJob`] (passagem completa): akas -> basics -> ratings (~760 MB), só retém os
//!   candidatos das chaves pedidas. Em modo índice (`with_index`) a ordem é ratings -> basics ->
//!   akas e, além das notas, grava um **índice local compacto** (filmes/séries com >= 100 votos).
//! * [`RatingsOnlyJob`] (diferencial): só `title.ratings` (~9 MB); atualiza nota/votos dos
//!   `imdb_id` já conhecidos, sem rever o casamento.
//! * [`match_index`]: casa chaves novas contra o índice local, sem rede.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use crate::genres::{genre_mask, hints_for, is_skipped_category, Hints};
use crate::gz::GzLines;
use crate::matcher::{pick, Candidate, Confidence, Kind};
use crate::text::{clean_title, index_key};

/// Endereço oficial das bases públicas.
pub const DEFAULT_BASE: &str = "https://datasets.imdbws.com";

/// Votos mínimos para um título entrar no índice local.
pub const INDEX_MIN_VOTES: u32 = 100;
/// Marca da primeira linha do índice local.
pub const INDEX_MAGIC: &str = "TNIDX1";

/// Arquivos das bases públicas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DataFile {
    Akas,
    Basics,
    Ratings,
}

impl DataFile {
    /// Ordem da passagem enxuta.
    pub const ALL: [DataFile; 3] = [DataFile::Akas, DataFile::Basics, DataFile::Ratings];
    /// Ordem da passagem que gera o índice local.
    pub const INDEX_ORDER: [DataFile; 3] = [DataFile::Ratings, DataFile::Basics, DataFile::Akas];

    pub fn file_name(self) -> &'static str {
        match self {
            DataFile::Akas => "title.akas.tsv.gz",
            DataFile::Basics => "title.basics.tsv.gz",
            DataFile::Ratings => "title.ratings.tsv.gz",
        }
    }

    pub fn url(self) -> String {
        self.url_in(DEFAULT_BASE)
    }

    /// URL do arquivo em outra base (testes, espelho local).
    pub fn url_in(self, base: &str) -> String {
        format!("{}/{}", base.trim_end_matches('/'), self.file_name())
    }

    /// Tamanho aproximado (bytes comprimidos) para estimar o progresso sem `Content-Length`.
    pub fn approx_size(self) -> u64 {
        match self {
            DataFile::Akas => 530_000_000,
            DataFile::Basics => 232_000_000,
            DataFile::Ratings => 9_000_000,
        }
    }

    /// 0 = akas, 1 = basics, 2 = ratings.
    pub fn from_index(i: u8) -> Option<DataFile> {
        DataFile::ALL.get(i as usize).copied()
    }
}

/// Chave de armazenamento de uma nota: `chave|ano` (ano 0 = sem ano). O tipo vai à parte.
pub fn storage_key(key: &str, year: Option<i32>) -> String {
    format!("{key}|{}", year.unwrap_or(0))
}

/// Chave de um item do catálogo (título bruto + ano opcional vindo do provedor).
pub fn item_key(title: &str, explicit_year: Option<i32>) -> Option<String> {
    let c = clean_title(title);
    if c.key.is_empty() {
        return None;
    }
    Some(storage_key(&c.key, c.year.or(explicit_year)))
}

/// Item do catálogo a casar.
#[derive(Debug, Clone)]
pub struct NeededItem {
    pub kind: Kind,
    pub key: String,
    pub year: Option<i32>,
    pub hints: Hints,
}

/// Conjunto de itens necessários (unificados por tipo + chave + ano).
#[derive(Debug, Default)]
pub struct NeededSet {
    items: HashMap<(Kind, String), NeededItem>,
    skipped: HashSet<(Kind, String)>,
    active_count: usize,
}

impl NeededSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self { items: HashMap::with_capacity(capacity), skipped: HashSet::new(), active_count: 0 }
    }

    /// Registra um item. `group` é o nome da categoria na playlist (dicas e ignorados).
    /// Devolve `false` se o título é vazio ou a categoria é ignorada.
    pub fn add(
        &mut self,
        kind: Kind,
        title: &str,
        explicit_year: Option<i32>,
        group: &str,
    ) -> bool {
        self.add_if(kind, title, explicit_year, group, |_, _| true)
    }

    /// Filtra chaves antes da inserção, conservando a regra de categorias ignoradas.
    pub fn add_if(
        &mut self, kind: Kind, title: &str, explicit_year: Option<i32>, group: &str,
        keep: impl FnOnce(Kind, &str) -> bool,
    ) -> bool {
        let c = clean_title(title);
        if c.key.is_empty() { return false; }
        let year = c.year.or(explicit_year);
        let sk = (kind, storage_key(&c.key, year));
        if !keep(kind, &sk.1) { return false; }
        if is_skipped_category(group) {
            if self.skipped.insert(sk.clone()) && self.items.contains_key(&sk) {
                self.active_count -= 1;
            }
            return false;
        }
        let h = hints_for(group);
        if !self.items.contains_key(&sk) && !self.skipped.contains(&sk) {
            self.active_count += 1;
        }
        self.items.entry(sk).and_modify(|i| i.hints.merge(h)).or_insert(NeededItem {
            kind, key: c.key, year, hints: h,
        });
        true
    }

    fn finalize(&mut self) {
        for s in &self.skipped {
            self.items.remove(s);
        }
        self.skipped.clear();
    }

    pub fn len(&self) -> usize {
        self.active_count
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Chaves (tipo, `título|ano`) dos itens considerados.
    pub fn keys(&self) -> impl Iterator<Item = (Kind, String)> + '_ {
        self.items
            .iter()
            .filter(|(k, _)| !self.skipped.contains(*k))
            .map(|(k, i)| (i.kind, k.1.clone()))
    }

    /// Mantém só os itens para os quais `keep(tipo, título|ano)` é verdadeiro (a fila de novos).
    pub fn retain(&mut self, mut keep: impl FnMut(Kind, &str) -> bool) {
        self.finalize();
        self.items.retain(|k, i| keep(i.kind, &k.1));
        self.active_count = self.items.len();
    }
}

/// Uma nota casada (cache persistente por chave de item).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingRecord {
    /// `m` filme, `s` série.
    pub k: String,
    /// Chave `título|ano` (ver [`storage_key`]).
    pub key: String,
    pub imdb_id: String,
    /// Nota x10 (7.8 -> 78).
    pub rating10: u16,
    pub votes: u32,
    pub confidence: u8,
    /// Instante Unix do casamento (0 = desconhecido).
    #[serde(default)]
    pub matched_at: i64,
}

impl RatingRecord {
    pub fn kind(&self) -> Option<Kind> {
        self.k.chars().next().and_then(Kind::from_char)
    }

    pub fn confidence(&self) -> Option<Confidence> {
        Confidence::from_u8(self.confidence)
    }
}

/// Estatísticas do resultado.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingStats {
    pub movies_needed: u32,
    pub movies_matched: u32,
    pub series_needed: u32,
    pub series_matched: u32,
    pub by_confidence: [u32; 4],
    pub no_candidate: u32,
    pub year_rejected: u32,
    pub ambiguous: u32,
}

/// Resultado de um casamento.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RatingsResult {
    pub records: Vec<RatingRecord>,
    pub stats: RatingStats,
    /// Todas as chaves consideradas (tipo `m`/`s`, `título|ano`): as sem nota viram cache
    /// negativo e não são tentadas de novo até o próximo "Refazer casamento".
    #[serde(default)]
    pub processed: Vec<(String, String)>,
}

/// Atualização diferencial: nova nota/votos de um título já conhecido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingUpdate {
    pub imdb_id: String,
    pub rating10: u16,
    pub votes: u32,
}

/// Informações do índice local gravado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexStats {
    pub titles: u32,
    pub bytes: u64,
}

/// Número de um `tconst` (`tt0111161` -> 111161).
fn tnum(b: &[u8]) -> Option<u32> {
    let d = b.strip_prefix(b"tt")?;
    if d.is_empty() || d.len() > 9 {
        return None;
    }
    let mut n = 0u64;
    for c in d {
        if !c.is_ascii_digit() {
            return None;
        }
        n = n * 10 + u64::from(c - b'0');
    }
    u32::try_from(n).ok()
}

fn tstr(n: u32) -> String {
    format!("tt{n:07}")
}

fn parse_rating10(s: &str) -> Option<u16> {
    let (a, b) = s.split_once('.').unwrap_or((s, "0"));
    let a: u16 = a.parse().ok()?;
    let d: u16 = b.chars().next()?.to_digit(10)? as u16;
    Some(a * 10 + d)
}

fn field<'a>(it: &mut std::slice::Split<'a, u8, impl FnMut(&u8) -> bool>) -> &'a [u8] {
    it.next().unwrap_or(&[])
}

#[derive(Serialize, Deserialize)]
struct TitleInfo {
    kind: Kind,
    year: Option<i32>,
    genres: u32,
    /// Chaves pelas quais este título é encontrado (principal, original, akas BR/PT).
    keys: Vec<String>,
    /// Título original normalizado.
    orig_key: Option<String>,
}

/// Progresso (bytes comprimidos lidos do arquivo atual).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobProgress {
    pub file: Option<DataFile>,
    pub bytes_in: u64,
    pub lines: u64,
}

/// Candidato a uma chave durante a resolução.
struct Cand {
    kind: Kind,
    c: Candidate,
}

/// Escolhe, para cada item, o melhor candidato (lógica comum à passagem completa e ao índice).
fn resolve(
    needed: &NeededSet,
    cands: &HashMap<String, Vec<Cand>>,
    current_year: i32,
    now: i64,
) -> RatingsResult {
    let mut stats = RatingStats::default();
    let mut records = Vec::new();
    let mut processed = Vec::new();
    let mut items: Vec<&NeededItem> = needed.items.values().collect();
    items.sort_by(|a, b| (a.kind, &a.key, a.year).cmp(&(b.kind, &b.key, b.year)));
    for it in items {
        processed.push((it.kind.as_char().to_string(), storage_key(&it.key, it.year)));
        match it.kind {
            Kind::Movie => stats.movies_needed += 1,
            Kind::Series => stats.series_needed += 1,
        }
        let mut list: Vec<Candidate> = cands
            .get(&it.key)
            .into_iter()
            .flatten()
            .filter(|c| c.kind == it.kind)
            .map(|c| c.c.clone())
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list.dedup_by(|a, b| a.id == b.id);
        if list.is_empty() {
            stats.no_candidate += 1;
            continue;
        }
        match pick(&list, it.year, &it.hints, current_year) {
            Some((i, conf)) => {
                let c = &list[i];
                match it.kind {
                    Kind::Movie => stats.movies_matched += 1,
                    Kind::Series => stats.series_matched += 1,
                }
                stats.by_confidence[conf as usize - 1] += 1;
                records.push(RatingRecord {
                    k: it.kind.as_char().to_string(),
                    key: storage_key(&it.key, it.year),
                    imdb_id: c.id.clone(),
                    rating10: c.rating10,
                    votes: c.votes,
                    confidence: conf as u8,
                    matched_at: now,
                });
            }
            None if it.year.is_some() => stats.year_rejected += 1,
            None => stats.ambiguous += 1,
        }
    }
    RatingsResult {
        records,
        stats,
        processed,
    }
}

/// Passagem completa em fluxo. Uso: `begin(f)`, `push(..)*`, `end()` para cada um dos três
/// arquivos (na ordem de [`RatingsJob::order`]) e `finish()`.
pub struct RatingsJob {
    needed: NeededSet,
    keys: HashSet<String>,
    targets: Vec<(Kind, Option<i32>)>,
    key_targets: HashMap<String, Vec<usize>>,
    matched_flags: Vec<bool>,
    matched_count: usize,
    current_year: i32,
    index_mode: bool,
    file: Option<DataFile>,
    done: Vec<DataFile>,
    gz: GzLines,
    lines_in_file: u64,
    header_valid: bool,
    lines_total: u64,
    akas: HashMap<u32, Vec<String>>,
    titles: HashMap<u32, TitleInfo>,
    rated: HashMap<u32, (u16, u32)>,
}

/// Estado compacto entre arquivos concluídos; nunca contém os arquivos gzip originais.
#[derive(Serialize, Deserialize)]
struct RatingsCheckpoint {
    version: u8,
    fingerprint: u64,
    done: Vec<DataFile>,
    lines_total: u64,
    akas: HashMap<u32, Vec<String>>,
    titles: HashMap<u32, TitleInfo>,
    rated: HashMap<u32, (u16, u32)>,
}

struct LimitedWriter { bytes: Vec<u8>, limit: usize }
impl std::io::Write for LimitedWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("checkpoint excede o limite"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// Prepara as estruturas de casamento sem percorrer toda a fila de uma só vez.
pub struct RatingsJobBuilder {
    pending: std::collections::hash_map::IntoIter<(Kind, String), NeededItem>,
    skipped: Option<HashSet<(Kind, String)>>,
    skipped_rest: Option<std::collections::hash_set::IntoIter<(Kind, String)>>,
    needed: NeededSet,
    keys: HashSet<String>,
    targets: Vec<(Kind, Option<i32>)>,
    key_targets: HashMap<String, Vec<usize>>,
    matched_flags: Vec<bool>,
    current_year: i32,
    expected: usize,
    reserve_phase: u8,
}

impl RatingsJobBuilder {
    pub fn new(needed: NeededSet, current_year: i32) -> Self {
        let expected = needed.len();
        Self { pending: needed.items.into_iter(), skipped: Some(needed.skipped), skipped_rest: None,
            needed: NeededSet::new(), keys: HashSet::new(), targets: Vec::new(),
            key_targets: HashMap::new(), matched_flags: Vec::new(), current_year, expected, reserve_phase: 0 }
    }

    /// Devolve verdadeiro enquanto há mais trabalho.
    pub fn step(&mut self, limit: usize) -> bool {
        // Cada reserva é uma etapa distinta, antes de inserir itens e provocar realocações grandes.
        match self.reserve_phase {
            0 => self.needed = NeededSet::with_capacity(self.expected),
            1 => self.keys = HashSet::with_capacity(self.expected),
            2 => self.key_targets = HashMap::with_capacity(self.expected),
            3 => self.targets = Vec::with_capacity(self.expected),
            4 => self.matched_flags = Vec::with_capacity(self.expected),
            _ => {}
        }
        if self.reserve_phase < 5 { self.reserve_phase += 1; return true; }
        for _ in 0..limit.max(1) {
            if let Some((key, item)) = self.pending.next() {
                if self.skipped.as_ref().is_some_and(|s| s.contains(&key)) { continue; }
                let idx = self.targets.len();
                self.keys.insert(item.key.clone());
                self.targets.push((item.kind, item.year));
                self.key_targets.entry(item.key.clone()).or_default().push(idx);
                self.matched_flags.push(false);
                self.needed.items.insert(key, item);
                self.needed.active_count += 1;
            } else {
                if let Some(skipped) = self.skipped.take() { self.skipped_rest = Some(skipped.into_iter()); }
                if self.skipped_rest.as_mut().is_some_and(|s| s.next().is_some()) { continue; }
                return false;
            }
        }
        true
    }

    pub fn finish(self) -> RatingsJob {
        RatingsJob { needed: self.needed, keys: self.keys, targets: self.targets,
            key_targets: self.key_targets, matched_flags: self.matched_flags, matched_count: 0,
            current_year: self.current_year, index_mode: false, file: None, done: Vec::new(),
            gz: GzLines::new(), lines_in_file: 0, header_valid: false, lines_total: 0, akas: HashMap::new(),
            titles: HashMap::new(), rated: HashMap::new() }
    }
}

/// Resolve candidatos e itens em lotes, produzindo resultados independentes para mesclagem.
pub struct RatingsFinishJob {
    job: RatingsJob,
    titles: std::collections::hash_map::IntoIter<u32, TitleInfo>,
    items: std::collections::hash_map::IntoIter<(Kind, String), NeededItem>,
    candidates: HashMap<String, Vec<Cand>>,
    now: i64,
    phase: u8,
    candidates_reserved: bool,
    cleanup_keys: Option<std::collections::hash_set::IntoIter<String>>,
    cleanup_targets: Option<std::collections::hash_map::IntoIter<String, Vec<usize>>>,
    cleanup_akas: Option<std::collections::hash_map::IntoIter<u32, Vec<String>>>,
    cleanup_rated: Option<std::collections::hash_map::IntoIter<u32, (u16, u32)>>,
    cleanup_candidates: Option<std::collections::hash_map::IntoIter<String, Vec<Cand>>>,
}

impl RatingsFinishJob {
    pub fn new(mut job: RatingsJob, now: i64) -> Result<Self, String> {
        if job.done.len() != 3 { return Err("faltam arquivos do IMDb".into()); }
        let titles = std::mem::take(&mut job.titles).into_iter();
        let items = std::mem::take(&mut job.needed.items).into_iter();
        Ok(Self { job, titles, items, candidates: HashMap::new(), now, phase: 0, candidates_reserved: false, cleanup_keys: None,
            cleanup_targets: None, cleanup_akas: None, cleanup_rated: None, cleanup_candidates: None })
    }

    pub fn step(&mut self, limit: usize) -> (bool, RatingsResult) {
        let mut result = RatingsResult::default();
        if !self.candidates_reserved {
            // Só títulos encontrados podem produzir candidatos; não reserve pelo catálogo inteiro.
            self.candidates.reserve(self.titles.len().min(self.job.keys.len()));
            self.candidates_reserved = true;
            return (true, result);
        }
        for _ in 0..limit.max(1) {
            match self.phase {
                0 => {
                    if let Some((id, t)) = self.titles.next() {
                        if let Some(&(rating10, votes)) = self.job.rated.get(&id) {
                            for key in &t.keys {
                                if self.job.keys.contains(key) {
                                    self.candidates.entry(key.clone()).or_default().push(Cand { kind: t.kind, c: Candidate {
                                        id: tstr(id), year: t.year, votes, rating10, genres: t.genres,
                                        orig_is_key: t.orig_key.as_deref() == Some(key.as_str()),
                                    }});
                                }
                            }
                        }
                    } else { self.phase = 1; }
                }
                1 => {
                    if let Some((key, item)) = self.items.next() {
                        let mut one = NeededSet::new();
                        one.items.insert(key, item); one.active_count = 1;
                        let partial = resolve(&one, &self.candidates, self.job.current_year, self.now);
                        result.records.extend(partial.records);
                        result.processed.extend(partial.processed);
                    } else {
                        self.cleanup_keys = Some(std::mem::take(&mut self.job.keys).into_iter());
                        self.cleanup_targets = Some(std::mem::take(&mut self.job.key_targets).into_iter());
                        self.cleanup_akas = Some(std::mem::take(&mut self.job.akas).into_iter());
                        self.cleanup_rated = Some(std::mem::take(&mut self.job.rated).into_iter());
                        self.cleanup_candidates = Some(std::mem::take(&mut self.candidates).into_iter());
                        self.phase = 2;
                    }
                }
                _ => {
                    if self.cleanup_keys.as_mut().is_some_and(|x| x.next().is_some())
                        || self.cleanup_targets.as_mut().is_some_and(|x| x.next().is_some())
                        || self.cleanup_akas.as_mut().is_some_and(|x| x.next().is_some())
                        || self.cleanup_rated.as_mut().is_some_and(|x| x.next().is_some())
                        || self.cleanup_candidates.as_mut().is_some_and(|x| x.next().is_some()) { continue; }
                    return (false, result);
                }
            }
        }
        (true, result)
    }
}

impl RatingsJob {
    /// Passagem enxuta (akas, basics, ratings). `current_year` entra no critério de
    /// "lançamentos" (sem relógio aqui: wasm).
    pub fn new(needed: NeededSet, current_year: i32) -> Self {
        Self::build(needed, current_year, false)
    }

    /// Passagem que também prepara o índice local (ratings, basics, akas).
    pub fn with_index(needed: NeededSet, current_year: i32) -> Self {
        Self::build(needed, current_year, true)
    }

    fn build(mut needed: NeededSet, current_year: i32, index_mode: bool) -> Self {
        needed.finalize();
        let keys = needed.items.values().map(|i| i.key.clone()).collect();
        let mut targets = Vec::with_capacity(needed.items.len());
        let mut key_targets: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, it) in needed.items.values().enumerate() {
            targets.push((it.kind, it.year));
            key_targets.entry(it.key.clone()).or_default().push(idx);
        }
        let matched_flags = vec![false; targets.len()];
        Self {
            needed,
            keys,
            targets,
            key_targets,
            matched_flags,
            matched_count: 0,
            current_year,
            index_mode,
            file: None,
            done: Vec::new(),
            gz: GzLines::new(),
            lines_in_file: 0,
            header_valid: false,
            lines_total: 0,
            akas: HashMap::new(),
            titles: HashMap::new(),
            rated: HashMap::new(),
        }
    }

    fn checkpoint_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut entries: Vec<_> = self.needed.items.values().collect();
        entries.sort_by(|a, b| (a.kind, &a.key, a.year).cmp(&(b.kind, &b.key, b.year)));
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.current_year.hash(&mut hash);
        for item in entries {
            item.kind.hash(&mut hash); item.key.hash(&mut hash); item.year.hash(&mut hash);
            item.hints.genres.hash(&mut hash); item.hints.nacional.hash(&mut hash); item.hints.recente.hash(&mut hash);
        }
        hash.finish()
    }

    /// Serializa apenas os candidatos, com limite rígido e somente entre arquivos.
    pub fn checkpoint(&self, limit: usize) -> Result<String, String> {
        if self.index_mode || self.file.is_some() || self.done.is_empty() || self.done.len() >= 3 {
            return Err("checkpoint indisponível".into());
        }
        #[derive(Serialize)]
        struct Snapshot<'a> {
            version: u8, fingerprint: u64, done: &'a [DataFile], lines_total: u64,
            akas: &'a HashMap<u32, Vec<String>>, titles: &'a HashMap<u32, TitleInfo>, rated: &'a HashMap<u32, (u16, u32)>,
        }
        let snapshot = Snapshot { version: 1, fingerprint: self.checkpoint_fingerprint(), done: &self.done,
            lines_total: self.lines_total, akas: &self.akas, titles: &self.titles, rated: &self.rated };
        let mut out = LimitedWriter { bytes: Vec::new(), limit };
        serde_json::to_writer(&mut out, &snapshot).map_err(|e| e.to_string())?;
        String::from_utf8(out.bytes).map_err(|e| e.to_string())
    }

    /// Restaura um checkpoint apenas se a fila e a ordem ainda forem idênticas.
    pub fn restore_checkpoint(&mut self, json: &str, limit: usize) -> Result<usize, String> {
        if json.len() > limit || self.index_mode || self.file.is_some() || !self.done.is_empty() {
            return Err("checkpoint inválido".into());
        }
        let cp: RatingsCheckpoint = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if cp.version != 1 || cp.fingerprint != self.checkpoint_fingerprint() || cp.done.is_empty() ||
            cp.done.len() >= 3 || cp.done.as_slice() != &DataFile::ALL[..cp.done.len()] {
            return Err("checkpoint incompatível".into());
        }
        self.done = cp.done; self.lines_total = cp.lines_total;
        self.akas = cp.akas; self.titles = cp.titles; self.rated = cp.rated;
        Ok(self.done.len())
    }

    /// Ordem em que os arquivos devem ser entregues.
    pub fn order(&self) -> [DataFile; 3] {
        if self.index_mode {
            DataFile::INDEX_ORDER
        } else {
            DataFile::ALL
        }
    }

    pub fn progress(&self) -> JobProgress {
        JobProgress {
            file: self.file,
            bytes_in: self.gz.bytes_in,
            lines: self.lines_total + self.lines_in_file,
        }
    }

    /// Itens a casar (já sem categorias ignoradas).
    pub fn needed_len(&self) -> usize {
        self.needed.items.len()
    }

    /// Prévia barata (O(1)) dos itens da fila que já encontraram ao menos um título compatível
    /// (tipo e janela de ano ±1) durante `title.basics`, antes da confirmação de nota e desempate
    /// por votos em `finish()`.
    pub fn matched_len(&self) -> usize {
        self.matched_count
    }

    /// Tamanhos das tabelas internas (akas, títulos, notas).
    pub fn table_sizes(&self) -> (usize, usize, usize) {
        (self.akas.len(), self.titles.len(), self.rated.len())
    }

    /// Começa um arquivo, na ordem de [`RatingsJob::order`].
    pub fn begin(&mut self, file: DataFile) -> Result<(), String> {
        if self.file.is_some() {
            return Err("arquivo anterior ainda aberto".into());
        }
        let order = self.order();
        let expected = order[self.done.len().min(2)];
        if self.done.len() >= 3 || file != expected {
            return Err(format!(
                "ordem inválida: esperado {}, recebido {}",
                expected.file_name(),
                file.file_name()
            ));
        }
        self.file = Some(file);
        self.gz = GzLines::new();
        self.lines_in_file = 0;
        self.header_valid = false;
        Ok(())
    }

    fn sink(&mut self, file: DataFile) -> (Sink<'_>, &mut GzLines) {
        (
            Sink {
                file,
                index: self.index_mode,
                keys: &self.keys,
                key_targets: &self.key_targets,
                targets: &self.targets,
                matched_flags: &mut self.matched_flags,
                matched_count: &mut self.matched_count,
                akas: &mut self.akas,
                titles: &mut self.titles,
                rated: &mut self.rated,
                lines: &mut self.lines_in_file,
                header_valid: &mut self.header_valid,
            },
            &mut self.gz,
        )
    }

    /// Entrega bytes (comprimidos) do arquivo aberto.
    pub fn push(&mut self, chunk: &[u8]) -> Result<(), String> {
        let file = self.file.ok_or("nenhum arquivo aberto")?;
        let (mut sink, gz) = self.sink(file);
        gz.push(chunk, &mut |l| sink.line(l))
    }

    /// Fecha o arquivo aberto (falha se o gzip veio truncado).
    pub fn end(&mut self) -> Result<(), String> {
        let file = self.file.ok_or("nenhum arquivo aberto")?;
        let (mut sink, gz) = self.sink(file);
        gz.finish(&mut |l| sink.line(l))?;
        if !gz.complete() {
            return Err("arquivo vazio ou incompleto".into());
        }
        if !self.header_valid { return Err("cabeçalho TSV inválido".into()); }
        self.lines_total += self.lines_in_file;
        self.lines_in_file = 0;
        self.done.push(file);
        self.file = None;
        Ok(())
    }

    /// Lê um arquivo inteiro de um `Read`. `on_chunk(bytes_lidos)` devolve `false` para cancelar.
    pub fn feed_reader<R: Read>(
        &mut self,
        file: DataFile,
        r: R,
        on_chunk: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), String> {
        self.begin(file)?;
        feed(r, on_chunk, &mut |b| self.push(b))?;
        self.end()
    }

    fn candidates(&self) -> HashMap<String, Vec<Cand>> {
        let mut by_key: HashMap<String, Vec<Cand>> = HashMap::new();
        for (id, t) in &self.titles {
            let Some(&(r, v)) = self.rated.get(id) else {
                continue;
            };
            for k in &t.keys {
                if !self.keys.contains(k) {
                    continue;
                }
                by_key.entry(k.clone()).or_default().push(Cand {
                    kind: t.kind,
                    c: Candidate {
                        id: tstr(*id),
                        year: t.year,
                        votes: v,
                        rating10: r,
                        genres: t.genres,
                        orig_is_key: t.orig_key.as_deref() == Some(k.as_str()),
                    },
                });
            }
        }
        by_key
    }

    /// Casa tudo. Exige os três arquivos lidos. `now` = instante Unix do casamento.
    pub fn finish(self, now: i64) -> Result<RatingsResult, String> {
        if self.done.len() != 3 {
            return Err("faltam arquivos do IMDb".into());
        }
        Ok(resolve(
            &self.needed,
            &self.candidates(),
            self.current_year,
            now,
        ))
    }

    /// Como [`RatingsJob::finish`] e grava o índice local (gzip) em `out`. Só em modo índice.
    pub fn finish_with_index(
        self,
        now: i64,
        out: &mut dyn Write,
    ) -> Result<(RatingsResult, IndexStats), String> {
        if !self.index_mode {
            return Err("o trabalho não foi criado com índice".into());
        }
        if self.done.len() != 3 {
            return Err("faltam arquivos do IMDb".into());
        }
        let result = resolve(&self.needed, &self.candidates(), self.current_year, now);
        let mut enc =
            flate2::write::GzEncoder::new(CountW { w: out, n: 0 }, flate2::Compression::new(6));
        let io = |e: std::io::Error| e.to_string();
        writeln!(enc, "{INDEX_MAGIC}").map_err(io)?;
        let mut ids: Vec<u32> = self.titles.keys().copied().collect();
        ids.sort_unstable();
        let mut titles = 0u32;
        for id in ids {
            let t = &self.titles[&id];
            let Some(&(r, v)) = self.rated.get(&id) else {
                continue;
            };
            if v < INDEX_MIN_VOTES || t.keys.is_empty() {
                continue;
            }
            writeln!(
                enc,
                "{}\t{}\t{}\t{:x}\t{}\t{}\t{}\t{}",
                id,
                t.kind.as_char(),
                t.year.unwrap_or(0),
                t.genres,
                v,
                r,
                t.orig_key.as_deref().unwrap_or(""),
                t.keys.join(",")
            )
            .map_err(io)?;
            titles += 1;
        }
        let w = enc.finish().map_err(io)?;
        Ok((result, IndexStats { titles, bytes: w.n }))
    }
}

struct CountW<'a> {
    w: &'a mut dyn Write,
    n: u64,
}

impl Write for CountW<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let k = self.w.write(b)?;
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.w.flush()
    }
}

fn feed<R: Read>(
    mut r: R,
    on_chunk: &mut dyn FnMut(u64) -> bool,
    push: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        total += n as u64;
        push(&buf[..n])?;
        if !on_chunk(total) {
            return Err("cancelado".into());
        }
    }
}

/// Lógica por linha de cada arquivo (separada de `RatingsJob` para dividir empréstimos).
struct Sink<'a> {
    file: DataFile,
    index: bool,
    keys: &'a HashSet<String>,
    key_targets: &'a HashMap<String, Vec<usize>>,
    targets: &'a [(Kind, Option<i32>)],
    matched_flags: &'a mut [bool],
    matched_count: &'a mut usize,
    akas: &'a mut HashMap<u32, Vec<String>>,
    titles: &'a mut HashMap<u32, TitleInfo>,
    rated: &'a mut HashMap<u32, (u16, u32)>,
    lines: &'a mut u64,
    header_valid: &'a mut bool,
}

fn valid_header(file: DataFile, line: &[u8]) -> bool {
    let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
    let expected: &[&[u8]] = match file {
        DataFile::Akas => &[b"titleId", b"ordering", b"title", b"region", b"language"],
        DataFile::Basics => &[b"tconst", b"titleType", b"primaryTitle", b"originalTitle", b"isAdult", b"startYear"],
        DataFile::Ratings => &[b"tconst", b"averageRating", b"numVotes"],
    };
    let mut fields = line.split(|b| *b == b'\t');
    expected.iter().all(|column| fields.next() == Some(*column))
}

type Fields<'x, F> = std::slice::Split<'x, u8, F>;

impl Sink<'_> {
    fn line(&mut self, l: &[u8]) {
        *self.lines += 1;
        if *self.lines == 1 {
            *self.header_valid = valid_header(self.file, l);
            return;
        }
        let mut it = l.split(|b| *b == b'\t');
        match self.file {
            DataFile::Akas => self.akas_line(&mut it),
            DataFile::Basics => self.basics_line(&mut it),
            DataFile::Ratings => self.ratings_line(&mut it),
        }
    }

    fn akas_line(&mut self, it: &mut Fields<'_, impl FnMut(&u8) -> bool>) {
        // titleId ordering title region language ...
        let id = field(it);
        let _ = field(it);
        let title = field(it);
        let region = field(it);
        let lang = field(it);
        if !(region == b"BR" || region == b"PT" || lang == b"pt") {
            return;
        }
        let Some(id) = tnum(id) else { return };
        if self.index && !self.titles.contains_key(&id) {
            return;
        }
        let Ok(title) = std::str::from_utf8(title) else {
            return;
        };
        let k = index_key(title);
        if k.is_empty() {
            return;
        }
        if self.index {
            let mut hit = None;
            if let Some(t) = self.titles.get_mut(&id) {
                if !t.keys.contains(&k) {
                    t.keys.push(k.clone());
                    if self.keys.contains(&k) {
                        hit = Some((t.kind, t.year));
                    }
                }
            }
            if let Some((kind, year)) = hit {
                self.mark_matched(std::slice::from_ref(&k), kind, year);
            }
        } else if self.keys.contains(&k) {
            let v = self.akas.entry(id).or_default();
            if !v.contains(&k) {
                v.push(k);
            }
        }
    }

    fn basics_line(&mut self, it: &mut Fields<'_, impl FnMut(&u8) -> bool>) {
        // tconst titleType primaryTitle originalTitle isAdult startYear endYear runtime genres
        let id = field(it);
        let ty = field(it);
        let kind = match ty {
            b"movie" | b"tvMovie" | b"video" | b"tvSpecial" => Kind::Movie,
            b"tvSeries" | b"tvMiniSeries" => Kind::Series,
            _ => return,
        };
        let primary = field(it);
        let original = field(it);
        let _adult = field(it);
        let start = field(it);
        let _end = field(it);
        let _rt = field(it);
        let genres = field(it);
        let Some(id) = tnum(id) else { return };
        let votes = if self.index {
            match self.rated.get(&id) {
                Some(&(_, v)) => v,
                None => return, // sem nota: nunca é candidato
            }
        } else {
            0
        };
        let mut keys: Vec<String> = self.akas.get(&id).cloned().unwrap_or_default();
        let pk = std::str::from_utf8(primary)
            .map(index_key)
            .unwrap_or_default();
        let ok = if original == primary {
            pk.clone()
        } else {
            std::str::from_utf8(original)
                .map(index_key)
                .unwrap_or_default()
        };
        let wanted = !keys.is_empty()
            || (!pk.is_empty() && self.keys.contains(&pk))
            || (!ok.is_empty() && self.keys.contains(&ok));
        let indexed = self.index && votes >= INDEX_MIN_VOTES;
        if !(wanted || indexed) {
            return;
        }
        for k in [&pk, &ok] {
            if !k.is_empty() && !keys.contains(k) {
                keys.push(k.clone());
            }
        }
        if keys.is_empty() {
            return;
        }
        let year = std::str::from_utf8(start).ok().and_then(|s| s.parse().ok());
        let genres = std::str::from_utf8(genres).map(genre_mask).unwrap_or(0);
        if wanted {
            self.mark_matched(&keys, kind, year);
        }
        self.titles.insert(
            id,
            TitleInfo {
                kind,
                year,
                genres,
                keys,
                orig_key: (!ok.is_empty()).then_some(ok),
            },
        );
    }

    fn ratings_line(&mut self, it: &mut Fields<'_, impl FnMut(&u8) -> bool>) {
        let id = field(it);
        let r = field(it);
        let v = field(it);
        let Some(id) = tnum(id) else { return };
        if !self.index && !self.titles.contains_key(&id) {
            return;
        }
        let rating = std::str::from_utf8(r).ok().and_then(parse_rating10);
        let votes = std::str::from_utf8(v).ok().and_then(|s| s.parse().ok());
        if let (Some(r), Some(v)) = (rating, votes) {
            self.rated.insert(id, (r, v));
        }
    }

    fn mark_matched(&mut self, keys: &[String], kind: Kind, year: Option<i32>) {
        for k in keys {
            let Some(idxs) = self.key_targets.get(k) else {
                continue;
            };
            for &idx in idxs {
                if self.matched_flags[idx] {
                    continue;
                }
                let (tk, ty) = self.targets[idx];
                if tk != kind {
                    continue;
                }
                if let Some(y) = ty {
                    if !year.is_some_and(|cy| (cy - y).abs() <= 1) {
                        continue;
                    }
                }
                self.matched_flags[idx] = true;
                *self.matched_count += 1;
            }
        }
    }
}

/// Atualização diferencial: lê só `title.ratings` e devolve a nota atual dos ids conhecidos.
pub struct RatingsOnlyJob {
    ids: HashSet<u32>,
    found: Vec<RatingUpdate>,
    gz: GzLines,
    lines: u64,
    header_valid: bool,
    open: bool,
    ended: bool,
}

impl RatingsOnlyJob {
    /// `ids`: `imdb_id` (`tt0111161`) dos itens já casados.
    pub fn new<'a>(ids: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            ids: ids.into_iter().filter_map(|s| tnum(s.as_bytes())).collect(),
            found: Vec::new(),
            gz: GzLines::new(),
            lines: 0,
            header_valid: false,
            open: false,
            ended: false,
        }
    }

    pub fn known_len(&self) -> usize {
        self.ids.len()
    }

    pub fn begin(&mut self) -> Result<(), String> {
        if self.open || self.ended {
            return Err("arquivo já aberto ou concluído".into());
        }
        self.open = true;
        Ok(())
    }

    fn on_line(ids: &HashSet<u32>, found: &mut Vec<RatingUpdate>, lines: &mut u64, header_valid: &mut bool, l: &[u8]) {
        *lines += 1;
        if *lines == 1 {
            *header_valid = valid_header(DataFile::Ratings, l);
            return;
        }
        let mut it = l.split(|b| *b == b'\t');
        let Some(id) = tnum(field(&mut it)) else {
            return;
        };
        if !ids.contains(&id) {
            return;
        }
        let r = std::str::from_utf8(field(&mut it))
            .ok()
            .and_then(parse_rating10);
        let v = std::str::from_utf8(field(&mut it))
            .ok()
            .and_then(|s| s.parse().ok());
        if let (Some(r), Some(v)) = (r, v) {
            found.push(RatingUpdate {
                imdb_id: tstr(id),
                rating10: r,
                votes: v,
            });
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), String> {
        if !self.open {
            return Err("nenhum arquivo aberto".into());
        }
        let (ids, found, lines, header_valid) = (&self.ids, &mut self.found, &mut self.lines, &mut self.header_valid);
        self.gz
            .push(chunk, &mut |l| Self::on_line(ids, found, lines, header_valid, l))
    }

    pub fn end(&mut self) -> Result<(), String> {
        if !self.open {
            return Err("nenhum arquivo aberto".into());
        }
        let (ids, found, lines, header_valid) = (&self.ids, &mut self.found, &mut self.lines, &mut self.header_valid);
        self.gz
            .finish(&mut |l| Self::on_line(ids, found, lines, header_valid, l))?;
        if !self.gz.complete() {
            return Err("arquivo vazio ou incompleto".into());
        }
        if !self.header_valid { return Err("cabeçalho TSV inválido".into()); }
        self.open = false;
        self.ended = true;
        Ok(())
    }

    pub fn feed_reader<R: Read>(
        &mut self,
        r: R,
        on_chunk: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), String> {
        self.begin()?;
        feed(r, on_chunk, &mut |b| self.push(b))?;
        self.end()
    }

    pub fn bytes_in(&self) -> u64 {
        self.gz.bytes_in
    }

    pub fn finish(self) -> Result<Vec<RatingUpdate>, String> {
        if !self.ended {
            return Err("arquivo de notas incompleto".into());
        }
        Ok(self.found)
    }
}

/// Casa `needed` contra o índice local (gzip gravado por [`RatingsJob::finish_with_index`]),
/// sem rede. Só guarda os candidatos das chaves pedidas.
pub fn match_index<R: Read>(
    r: R,
    mut needed: NeededSet,
    current_year: i32,
    now: i64,
) -> Result<RatingsResult, String> {
    needed.finalize();
    let keys: HashSet<String> = needed.items.values().map(|i| i.key.clone()).collect();
    let mut cands: HashMap<String, Vec<Cand>> = HashMap::new();
    let mut gz = GzLines::new();
    let mut first = true;
    let mut bad = false;
    let mut on_line = |l: &[u8]| {
        if first {
            first = false;
            bad = l != INDEX_MAGIC.as_bytes();
            return;
        }
        let mut it = l.split(|b| *b == b'\t');
        let id = field(&mut it);
        let kind = field(&mut it);
        let year = field(&mut it);
        let genres = field(&mut it);
        let votes = field(&mut it);
        let rating = field(&mut it);
        let orig = field(&mut it);
        let ks = field(&mut it);
        let (Some(id), Some(kind)) = (
            std::str::from_utf8(id)
                .ok()
                .and_then(|s| s.parse::<u32>().ok()),
            kind.first().and_then(|c| Kind::from_char(*c as char)),
        ) else {
            return;
        };
        fn p(b: &[u8]) -> Option<&str> {
            std::str::from_utf8(b).ok()
        }
        let year: i32 = p(year).and_then(|s| s.parse().ok()).unwrap_or(0);
        let genres = p(genres)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .unwrap_or(0);
        let votes: u32 = p(votes).and_then(|s| s.parse().ok()).unwrap_or(0);
        let rating: u16 = p(rating).and_then(|s| s.parse().ok()).unwrap_or(0);
        let Some(ks) = p(ks) else { return };
        let orig = p(orig).unwrap_or("");
        for k in ks.split(',') {
            if keys.contains(k) {
                cands.entry(k.to_string()).or_default().push(Cand {
                    kind,
                    c: Candidate {
                        id: tstr(id),
                        year: (year != 0).then_some(year),
                        votes,
                        rating10: rating,
                        genres,
                        orig_is_key: orig == k,
                    },
                });
            }
        }
    };
    feed(r, &mut |_| true, &mut |b| gz.push(b, &mut on_line))?;
    gz.finish(&mut on_line)?;
    if !gz.complete() {
        return Err("índice local incompleto".into());
    }
    if bad {
        return Err("índice local de versão desconhecida".into());
    }
    Ok(resolve(&needed, &cands, current_year, now))
}
