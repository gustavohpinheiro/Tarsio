// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Versões do mesmo título no casco web fino (espelha o `Engine` wasm).
//!
//! O catálogo nativo fica no SQLite com a coluna `tkey` (hash FNV-1a 64 bits do título+ano) persistida
//! por geração na importação e indexada em `(source_id, generation, tkey, position)`:
//!
//! * **Não bloqueia a UI.** Em uma conexão WAL somente-leitura (`open_read_only`), `ensure_versions_bg`
//!   lê só `tkey` pelo índice parcial (cacheado por fonte/geração/`last_refresh`), resolve as linhas
//!   repetidas, grava as marcas indexadas em `web_dups` e aquece o total bruto da grade atual **antes**
//!   de marcar `versions_ready = true`. Enquanto não termina, a grade sai na hora sem agrupar.
//! * **Total e página em SQL sem `NOT EXISTS` por `tkey`.** Com `versions_ready`, o total da grade é
//!   `total_bruto - repetidos_visiveis` (O(1) sem varredura) e `*_page_multi` filtra `NOT EXISTS` na
//!   chave primária de `web_dups` (`WITHOUT ROWID`), paginando por cursor com tag da consulta.
//! * **Versão escolhida.** A versão escolhida (`version_choice`) toma o lugar da primeira dentro dos `<= 500`
//!   itens da página retornada, desde que passe no filtro da consulta e no bloqueio por PIN.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use iptv_core::model::SourceKind;
use iptv_core::versions::{title_key, title_key_norm_into};
use iptv_runtime::Runtime;
use iptv_store::{Cursor, MultiSourceScope, PageOpts, Store, WebDupInsert};

use super::*;

type ExactKey = (CategoryKind, String, i32);

static DUP_SCOPE_SEQ: AtomicU64 = AtomicU64::new(1);
static ENGINE_SCOPE_SEQ: AtomicU64 = AtomicU64::new(1);
const NO_CAT: u32 = u32::MAX;
const NO_NODE: u32 = u32::MAX;
const WRITE_BATCH: usize = 200;

fn next_scope_prefix() -> String {
    let seq = ENGINE_SCOPE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!("s{}_{nanos:x}_{seq}_", std::process::id())
}

fn set_bg_thread_low_priority() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        }
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), -1);
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        unsafe {
            let _ = setpriority(0, 0, 10);
        }
    }
}

/// Executor dedicado em prioridade normal (herda a prioridade do chamador) para lotes de escrita SQLite,
/// evitando inversão de prioridade com a thread de leitura/cálculo em segundo plano (especialmente no Android/Linux).
struct NormalWriter {
    tx: Mutex<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>>,
}

impl NormalWriter {
    fn spawn_worker() -> std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>> {
        let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new().name("web-versions-wr".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    eprintln!("[web_versions] aviso: pânico em tarefa de escrita");
                }
            }
        });
        tx
    }

    fn spawn() -> Arc<Self> {
        Arc::new(Self { tx: Mutex::new(Self::spawn_worker()) })
    }

    fn post(&self, job: impl FnOnce() + Send + 'static) -> bool {
        let mut guard = lock(&self.tx);
        match guard.send(Box::new(job)) {
            Ok(()) => true,
            Err(std::sync::mpsc::SendError(job)) => {
                *guard = Self::spawn_worker();
                guard.send(job).is_ok()
            }
        }
    }

    fn run<R: Send + 'static>(&self, job: impl FnOnce() -> R + Send + 'static) -> Option<R> {
        let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
        if !self.post(move || {
            let _ = rtx.send(job());
        }) {
            return None;
        }
        rrx.recv().ok()
    }
}

/// Quantos checkpoints de cursor de paginação sequencial ficam em cache.
const CURSOR_CACHE: usize = 64;
/// Limite de entradas guardadas no cache de irmãs (`version_siblings`).
const SIBLINGS_CACHE: usize = 512;

pub(super) fn kix(kind: CategoryKind) -> usize {
    match kind {
        CategoryKind::Live => 0,
        CategoryKind::Vod => 1,
        CategoryKind::Series => 2,
    }
}

/// Linha candidata compacta (sem `String`s): usa índices de fonte, categoria internada e `group_id` numérico.
#[derive(Clone, Copy)]
struct DupCandidate {
    group_id: u32,
    position: i64,
    source_idx: u16,
    raw_cat: u32,
    web_cat: u32,
    rating10: i16,
}

#[derive(Default)]
pub(super) struct CandidatePool {
    sources: Vec<String>,
    source_kinds: Vec<SourceKind>,
    cats: Vec<String>,
    items: [Vec<DupCandidate>; 3],
}

impl CandidatePool {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.sources.iter().map(|s| std::mem::size_of::<String>() + s.capacity()).sum::<usize>()
            + self.source_kinds.capacity() * std::mem::size_of::<SourceKind>()
            + self.cats.iter().map(|s| std::mem::size_of::<String>() + s.capacity()).sum::<usize>()
            + self.items.iter().map(|v| v.capacity() * std::mem::size_of::<DupCandidate>()).sum::<usize>()
    }

    fn total_len(&self) -> usize {
        self.items.iter().map(Vec::len).sum()
    }
}

/// Tempos e memória medidos na última execução em segundo plano (para diagnóstico e benchmark).
#[derive(Clone, Copy, Default)]
pub struct VersionBgStats {
    pub backfill_ms: f64,
    pub distinct_ms: f64,
    pub candidates_ms: f64,
    pub eval_counts_ms: f64,
    pub write_ms: f64,
    pub max_write_lock_ms: f64,
    pub total_ms: f64,
    pub candidate_count: usize,
    pub candidate_bytes: usize,
    pub dup_row_count: usize,
}

impl VersionBgStats {
    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "backfill_ms": self.backfill_ms,
            "distinct_ms": self.distinct_ms,
            "candidates_ms": self.candidates_ms,
            "eval_counts_ms": self.eval_counts_ms,
            "write_ms": self.write_ms,
            "max_write_lock_ms": self.max_write_lock_ms,
            "total_ms": self.total_ms,
            "candidate_count": self.candidate_count,
            "candidate_bytes": self.candidate_bytes,
            "dup_row_count": self.dup_row_count,
        })
    }
}

#[derive(Clone)]
pub(super) struct ReadyVersions {
    pub signature: String,
    pub pid: i64,
    pub unlocked: bool,
    pub ratings_rev: u64,
    pub dups_depend_on_access: bool,
    pub dup_cats: [HashSet<(String, String)>; 3],
    pub dup_scope: Option<String>,
    pub has_dups: [bool; 3],
    pub dup_sources: [HashSet<String>; 3],
    pub dup_counts: [HashMap<String, usize>; 3],
    pub dup_counts_cat: [HashMap<(String, String), usize>; 3],
    pub dup_rated_counts: [HashMap<String, usize>; 3],
    pub dup_rated_hist: [HashMap<String, [usize; 101]>; 3],
    /// Pares `(self_r10, prev_max_r10)` de cada duplicata com nota, para filtrar `dup_rated_hist`
    /// exatamente com qualquer `min_rating10` (evita desalinhar saltos por faixa quando `prev_max_r10 < min10`).
    pub dup_rated_pairs: [HashMap<String, Vec<(u8, i8)>>; 3],
}

impl ReadyVersions {
    /// Histograma cumulativo (`self_r10 >= r`) das duplicatas que permanecem ocultas quando `min10`
    /// está ativo (com `min10 > 0`, exige também `prev_max_r10 >= min10`, igual a `scope_filter_sql`).
    pub fn dup_rated_hist_for(&self, ck: CategoryKind, source: &str, min10: u16) -> [usize; 101] {
        let ki = kix(ck);
        if min10 == 0 {
            return self.dup_rated_hist[ki].get(source).copied().unwrap_or([0usize; 101]);
        }
        let mut h = [0usize; 101];
        let Some(pairs) = self.dup_rated_pairs[ki].get(source) else {
            return h;
        };
        let min_i = min10.min(100) as i16;
        for &(self_r10, prev_max_r10) in pairs {
            if i16::from(prev_max_r10) >= min_i && i16::from(self_r10) >= min_i {
                h[usize::from(self_r10)] += 1;
            }
        }
        for i in (usize::from(min10.min(100))..100).rev() {
            h[i] += h[i + 1];
        }
        h
    }
    pub fn scope_for<'a>(
        &'a self,
        ck: CategoryKind,
        source: &str,
        cat: Option<&str>,
        extra_locked: &'a [String],
        min_rating10: u16,
    ) -> MultiSourceScope<'a> {
        let i = kix(ck);
        let dup_scope = if ck != CategoryKind::Live && self.has_dups[i] && self.dup_sources[i].contains(source) {
            self.dup_scope.as_deref()
        } else {
            None
        };
        MultiSourceScope {
            dup_scope,
            dup_same_cat_only: cat.is_some(),
            dup_min_rating10: min_rating10,
            extra_locked_categories: extra_locked,
            rated_count_hint: None,
            rated_max_r10: None,
            rated_only: false,
        }
    }

    pub fn dup_count(&self, ck: CategoryKind, source: &str, cat: Option<&str>) -> usize {
        let i = kix(ck);
        if ck == CategoryKind::Live || !self.has_dups[i] {
            return 0;
        }
        match cat {
            None => self.dup_counts[i].get(source).copied().unwrap_or(0),
            Some(c) => self.dup_counts_cat[i].get(&(source.to_string(), c.to_string())).copied().unwrap_or(0),
        }
    }
}

type ProgressMap = HashMap<ExactKey, (i64, Option<i64>, i64)>;
type SourceTkeyKey = (String, usize);
/// `(generation, last_refresh, tkey_rev, tkey_local_rev, unique_tkeys, internal_dup_tkeys)`.
type SourceTkeyVal = (i64, Option<i64>, i64, i64, Vec<i64>, Vec<i64>);

fn record_build_failure(web_versions: &Arc<Mutex<VersionCache>>, build_key: &str) {
    let mut cache = lock(web_versions);
    let failures = match &cache.failed_build {
        Some((bk, count, _)) if bk == build_key => count.saturating_add(1),
        _ => 1,
    };
    let delay_secs = (1u64 << failures.min(6)).min(60);
    cache.failed_build = Some((
        build_key.to_string(),
        failures,
        std::time::Instant::now() + std::time::Duration::from_secs(delay_secs),
    ));
}

/// Estado guardado entre chamadas (campo `web_versions` do motor).
pub(crate) struct VersionCache {
    /// Prefixo único desta instância do motor (garante que escopos de execução anterior sejam identificados como obsoletos).
    scope_prefix: String,
    /// Já listamos escopos antigos herdados do banco na inicialização?
    boot_scopes_queued: bool,
    /// Por `(source_id, kix(kind))`: chaves `tkey` ordenadas e repetidas internas daquela geração.
    source_tkeys: HashMap<SourceTkeyKey, SourceTkeyVal>,
    /// Candidatas compactas agrupadas por `(signature, ratings_rev, local_revs)`, compartilhadas via `Arc` sem clonar em rebuilds.
    candidates_key: (String, u64, Vec<i64>),
    candidates: Option<Arc<CandidatePool>>,
    /// Estado de repetidos pronto (só é preenchido após gravar `web_dups` e aquecer o total bruto).
    ready: Option<ReadyVersions>,
    /// `(build_key, dup_scope)` da montagem atualmente em segundo plano.
    building: Option<(String, String)>,
    /// Última falha de leitura/escrita por `build_key` com espera progressiva (evita uma tentativa por tecla).
    failed_build: Option<(String, u32, std::time::Instant)>,
    /// Escopos de `web_dups` em gravação no momento (nunca podem ser removidos pela limpeza).
    building_scopes: HashSet<String>,
    /// Fila explícita de escopos obsoletos a apagar em lotes (evita `NOT IN` com corrida).
    stale_scopes: Vec<String>,
    /// Thread de escrita em prioridade normal criada a partir do chamador.
    normal_writer: Option<Arc<NormalWriter>>,
    /// Hook opcional para testes reproduzirem corrida entre publicação e limpeza de escopos.
    before_cleanup_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Hooks apenas de diagnóstico/teste para determinismo na publicação e varredura de versões.
    before_publish_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    after_scan_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Checkpoints recentes de cursor `(query_key, next_offset, source_idx, cursor)`.
    cursors: Vec<(String, usize, usize, Cursor)>,
    /// Cache de `version_siblings` por `(pid, signature, access_revision)`.
    siblings_key: (i64, String, u64),
    siblings: HashMap<String, Vec<String>>,
    /// Progresso de filmes por `ExactKey`, válido enquanto `(pid, progress_revision, signature, access_revision)` não muda.
    progress_key: (i64, u64, String, u64),
    progress_by_key: ProgressMap,
    /// Totais por tipo da fonte para o snapshot (evita contar 300k linhas a cada tecla).
    pub(super) counts: Option<(String, (usize, usize, usize))>,
    /// Totais por listagem (tipo, categoria, nota, assinatura).
    pub(super) totals: HashMap<String, usize>,
    /// Histogramas acumulados de notas (`[usize; 101]` por fonte/tipo/acesso) pré-aquecidos em 2º plano.
    pub(super) rating_hists: HashMap<String, [usize; 101]>,
    /// Ordem dos canais da categoria aberta para o CH+/CH−, com a chave do que a define.
    pub(super) zap: Option<(String, Arc<Vec<String>>)>,
    /// Quantas verificações por fonte/geração rodaram (`distinct_tkeys`; para teste e medição).
    pub scans: u64,
    /// Quantas montagens em segundo plano foram disparadas (para teste de espera progressiva).
    pub bg_attempts: u64,
    /// Medições da última execução em segundo plano.
    pub stats: VersionBgStats,
}

impl Default for VersionCache {
    fn default() -> Self {
        Self {
            scope_prefix: next_scope_prefix(),
            boot_scopes_queued: false,
            source_tkeys: HashMap::new(),
            candidates_key: Default::default(),
            candidates: None,
            ready: None,
            building: None,
            failed_build: None,
            building_scopes: HashSet::new(),
            stale_scopes: Vec::new(),
            normal_writer: None,
            before_cleanup_hook: None,
            before_publish_hook: None,
            after_scan_hook: None,
            cursors: Vec::new(),
            zap: None,
            siblings_key: Default::default(),
            siblings: HashMap::new(),
            progress_key: Default::default(),
            progress_by_key: HashMap::new(),
            counts: None,
            totals: HashMap::new(),
            rating_hists: HashMap::new(),
            scans: 0,
            bg_attempts: 0,
            stats: VersionBgStats::default(),
        }
    }
}

fn exact_key(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<ExactKey> {
    title_key(kind, title, year)
}

/// Id de categoria exposto à página: Xtream usa `{source}:{raw}` (como o wasm, evita colisão entre provedores);
/// M3U mantém o nome cru para juntar grupos iguais entre listas.
pub(super) fn web_cat_id(source: &str, kind: SourceKind, raw: &str) -> String {
    if kind == SourceKind::Xtream {
        format!("{source}:{raw}")
    } else {
        raw.to_string()
    }
}

/// Id cru da categoria para uma fonte específica a partir do id exposto à página (`None` se não pertence à fonte).
pub(super) fn raw_cat_for_source<'a>(
    sources: &[(String, SourceKind)],
    src: &str,
    kind: SourceKind,
    web_cat: &'a str,
) -> Option<&'a str> {
    if kind == SourceKind::Xtream {
        web_cat.strip_prefix(src).and_then(|rest| rest.strip_prefix(':'))
    } else if sources.iter().any(|(sid, sk)| {
        *sk == SourceKind::Xtream && web_cat.starts_with(sid.as_str()) && web_cat.as_bytes().get(sid.len()) == Some(&b':')
    }) {
        None
    } else {
        Some(web_cat)
    }
}

/// Codifica o id qualificado pela fonte quando o mesmo id bruto de série aparece em mais de uma lista.
pub(super) fn encode_source_id(source: &str, raw_id: &str) -> String {
    format!("vsrc:{}:{source}:{raw_id}", source.len())
}

/// Decodifica `(Some(source_id), raw_id)` de um id qualificado, ou `(None, id)` se for id comum.
pub(super) fn decode_source_id(id: &str) -> (Option<&str>, &str) {
    let Some(rest) = id.strip_prefix("vsrc:") else {
        return (None, id);
    };
    let Some((len_s, tail)) = rest.split_once(':') else {
        return (None, id);
    };
    let Ok(len) = len_s.parse::<usize>() else {
        return (None, id);
    };
    if !tail.is_char_boundary(len) || tail.as_bytes().get(len) != Some(&b':') {
        return (None, id);
    }
    (Some(&tail[..len]), &tail[len + 1..])
}

struct BgGuard {
    cond: Arc<(Mutex<usize>, Condvar)>,
    web_versions: Arc<Mutex<VersionCache>>,
    dup_scope: String,
    settled: Arc<AtomicBool>,
}
impl Drop for BgGuard {
    fn drop(&mut self) {
        {
            let mut cache = lock(&self.web_versions);
            cache.building_scopes.remove(&self.dup_scope);
            if !self.settled.load(Ordering::Relaxed) && !cache.stale_scopes.contains(&self.dup_scope) {
                cache.stale_scopes.push(self.dup_scope.clone());
            }
            if cache.building.as_ref().is_some_and(|(_, ds)| ds == &self.dup_scope) {
                cache.building = None;
            }
        }
        let (mtx, cv) = &*self.cond;
        let mut g = mtx.lock().unwrap_or_else(|e| e.into_inner());
        *g = g.saturating_sub(1);
        if *g == 0 {
            cv.notify_all();
        }
    }
}

/// Junta chaves repetidas dentro de uma fonte (`internal_dups`) e entre 2+ fontes (`unique` por fonte).
fn merge_dup_tkeys(per_source: &[(&Vec<i64>, &Vec<i64>)]) -> Vec<i64> {
    let mut dups: Vec<i64> = Vec::new();
    let mut all_unique_total = 0usize;
    for (u, i) in per_source {
        dups.extend_from_slice(i);
        all_unique_total += u.len();
    }
    if per_source.len() > 1 {
        let mut all_unique = Vec::with_capacity(all_unique_total);
        for (u, _) in per_source {
            all_unique.extend_from_slice(u);
        }
        all_unique.sort_unstable();
        let mut prev: Option<i64> = None;
        for tk in all_unique {
            if prev == Some(tk) {
                dups.push(tk);
            }
            prev = Some(tk);
        }
    }
    dups.sort_unstable();
    dups.dedup();
    dups
}

impl Engine {
    fn retire_ready_scope(cache: &mut VersionCache) {
        if let Some(old) = cache.ready.take().and_then(|r| r.dup_scope) {
            if !cache.stale_scopes.contains(&old) {
                cache.stale_scopes.push(old);
            }
        }
    }

    /// Hook apenas de diagnóstico/teste disparado entre publicar `ready` e limpar escopos obsoletos.
    #[doc(hidden)]
    pub fn set_web_before_cleanup_hook(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        lock(&self.web_versions).before_cleanup_hook = hook;
    }

    #[doc(hidden)]
    pub fn set_web_before_publish_hook(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        lock(&self.web_versions).before_publish_hook = hook;
    }

    #[doc(hidden)]
    pub fn set_web_after_scan_hook(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        lock(&self.web_versions).after_scan_hook = hook;
    }

    /// Limpa caches derivados de contagens/categorias/acesso (`hide_category`, perfil infantil, `invalidate`).
    /// Preserva `candidates` enquanto a assinatura das fontes e `ratings_rev` não mudarem.
    pub(crate) fn forget_web_caches(&self) {
        self.bump_recommendation_revision();
        let mut cache = lock(&self.web_versions);
        cache.counts = None;
        cache.totals.clear();
        cache.rating_hists.clear();
        cache.building = None;
        cache.failed_build = None;
        Self::retire_ready_scope(&mut cache);
        cache.cursors.clear();
        cache.zap = None;
        cache.siblings.clear();
        cache.progress_key = Default::default();
        cache.progress_by_key.clear();
    }

    /// Limpa caches derivados quando `set_category_locked` muda categorias, evitando revarrer e só
    /// invalidando `ready` se alguma categoria alterada participar de algum grupo de duplicatas.
    pub(crate) fn on_web_category_lock_changed(&self, targets: &[(String, CategoryKind, String)]) {
        self.bump_recommendation_revision();
        let need_rebuild = {
            let mut cache = lock(&self.web_versions);
            cache.counts = None;
            cache.totals.clear();
            cache.rating_hists.clear();
            cache.cursors.clear();
            cache.zap = None;
            cache.siblings.clear();
            cache.progress_key = Default::default();
            cache.progress_by_key.clear();
            let touches_dup = cache.ready.as_ref().is_some_and(|r| {
                targets.iter().any(|(src, ck, raw)| r.dup_cats[kix(*ck)].contains(&(src.clone(), raw.clone())))
            });
            if touches_dup {
                cache.building = None;
                Self::retire_ready_scope(&mut cache);
                true
            } else {
                false
            }
        };
        if need_rebuild {
            self.ensure_versions_bg();
        }
    }

    /// Chamado em `unlock` / `lock_now` / `change_pin`: não limpa `source_tkeys`, `totals` nem `cursors`,
    /// e só recalcula `ready` se algum grupo repetido misturar visibilidade por PIN.
    pub(crate) fn on_web_access_flipped(&self) {
        let pid = self.profile_id();
        let unlocked = self.web_session_unlocked();
        let need_rebuild = {
            let mut cache = lock(&self.web_versions);
            let touches = cache.ready.as_ref().is_some_and(|r| r.dups_depend_on_access && (r.pid != pid || r.unlocked != unlocked));
            if touches {
                cache.building = None;
                Self::retire_ready_scope(&mut cache);
                true
            } else {
                false
            }
        };
        if need_rebuild {
            self.ensure_versions_bg();
        }
    }

    /// Limpa também o estado guardado de uma fonte removida/enriquecida (evita reuso se voltar na geração 1).
    pub(crate) fn forget_web_source(&self, source_id: &str) {
        let mut cache = lock(&self.web_versions);
        cache.counts = None;
        cache.totals.clear();
        cache.rating_hists.clear();
        cache.source_tkeys.retain(|(s, _), _| s != source_id);
        cache.candidates_key = Default::default();
        cache.candidates = None;
        cache.building = None;
        cache.failed_build = None;
        Self::retire_ready_scope(&mut cache);
        cache.cursors.clear();
        cache.zap = None;
        cache.siblings.clear();
        cache.progress_key = Default::default();
        cache.progress_by_key.clear();
    }

    pub(super) fn web_counts_get(&self, key: &str) -> Option<(usize, usize, usize)> {
        let cache = lock(&self.web_versions);
        cache.counts.as_ref().and_then(|(k, v)| (k == key).then_some(*v))
    }

    pub(super) fn web_counts_set(&self, key: String, val: (usize, usize, usize)) {
        lock(&self.web_versions).counts = Some((key, val));
    }

    pub(super) fn web_cached_total(
        &self,
        key: String,
        count: impl FnOnce() -> Result<usize, iptv_store::StoreError>,
    ) -> Result<usize, iptv_store::StoreError> {
        if let Some(n) = lock(&self.web_versions).totals.get(&key).copied() {
            return Ok(n);
        }
        let n = count()?;
        let mut cache = lock(&self.web_versions);
        if cache.totals.len() >= 256 {
            cache.totals.clear();
        }
        cache.totals.insert(key, n);
        Ok(n)
    }

    /// Todas as fontes cadastradas com seus tipos, em ordem fixa por id.
    pub(super) fn web_all_sources_with_kind(&self) -> Vec<(String, SourceKind)> {
        self.rt.snapshot().sources.iter().map(|s| (s.id.clone(), s.kind)).collect()
    }

    /// Fontes ligadas com seus tipos, a ativa primeiro (a ordem do núcleo no resto).
    pub(super) fn web_sources_with_kind(&self) -> Vec<(String, SourceKind)> {
        let selection = self.rt.read(|st| st.source_selection()).ok();
        let mut sources: Vec<(String, SourceKind)> = self
            .rt
            .snapshot()
            .sources
            .iter()
            .filter(|s| selection.as_ref().is_none_or(|sel| sel.enabled(&s.id)))
            .map(|s| (s.id.clone(), s.kind))
            .collect();
        if let Ok(active) = self.active_source() {
            if let Some(i) = sources.iter().position(|(s, _)| *s == active) {
                let a = sources.remove(i);
                sources.insert(0, a);
            }
        }
        sources
    }

    /// Fontes ligadas, a ativa primeiro.
    pub(super) fn web_sources(&self) -> Vec<String> {
        self.web_sources_with_kind().into_iter().map(|(s, _)| s).collect()
    }

    /// Mapa `source_id -> SourceKind` das fontes cadastradas.
    pub(super) fn web_source_kinds(&self) -> HashMap<String, SourceKind> {
        self.rt.snapshot().sources.iter().map(|s| (s.id.clone(), s.kind)).collect()
    }

    /// Conjunto de `web_cat_id` bloqueados por PIN em QUALQUER fonte cadastrada (inclusive desligada; B1).
    pub(super) fn web_locked_set(&self, ck: CategoryKind) -> HashSet<String> {
        let kinds = self.web_source_kinds();
        self.rt
            .read(|st| st.locked_categories_of_kind(ck))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(src, raw)| kinds.get(&src).map(|sk| web_cat_id(&src, *sk, &raw)))
            .collect()
    }

    /// Ids crus de categorias bloqueadas compartilháveis entre listas M3U (para filtrar a grade no SQL; B1).
    pub(super) fn web_extra_locked_raw(&self, ck: CategoryKind) -> Vec<String> {
        let kinds = self.web_source_kinds();
        let mut raw: Vec<String> = self
            .rt
            .read(|st| st.locked_categories_of_kind(ck))
            .unwrap_or_default()
            .into_iter()
            .filter(|(src, _)| kinds.get(src).is_some_and(|sk| *sk != SourceKind::Xtream))
            .map(|(_, id)| id)
            .collect();
        raw.sort();
        raw.dedup();
        raw
    }

    /// Fontes, gerações e revisões de `tkey` atuais: muda quando uma lista é atualizada, ligada, desligada, removida ou tem `tkey` alterado em detalhes.
    pub(super) fn web_signature(&self, sources: &[String]) -> String {
        self.rt.read(|st| {
            sources
                .iter()
                .map(|s| {
                    format!(
                        "{s}:{}:{}:{}",
                        st.generation(s).unwrap_or(0),
                        st.last_refresh(s).ok().flatten().unwrap_or(0),
                        st.tkey_revision(s)
                    )
                })
                .collect::<Vec<_>>()
                .join(";")
        })
    }

    /// Desambiguação estável independente de qual fonte está ativa ou ligada:
    /// * Filmes/canais M3U têm id gerado da URL -> cópias com o mesmo id são o mesmo stream (sem `vsrc:`, preserva progresso).
    /// * Séries M3U têm id do título+ano e servidores diferentes -> se o mesmo id existir em outra fonte, ambas recebem `vsrc:`
    ///   (assim `web_lookup` sempre resolve a lista certa, mesmo quando `b < a` na ordem de `source_id`).
    pub(super) fn web_disambiguated_id(&self, st: &Store, m: &MediaItem) -> String {
        if m.kind != MediaKind::Series {
            return m.id.clone();
        }
        let all_ids: Vec<String> = self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        if all_ids.len() <= 1 {
            return m.id.clone();
        }
        if all_ids.iter().any(|other| *other != m.source_id && st.series(other, &m.id).ok().flatten().is_some()) {
            encode_source_id(&m.source_id, &m.id)
        } else {
            m.id.clone()
        }
    }

    /// Consulta rápida ao checkpoint de cursor para `offset` na mesma consulta.
    pub(super) fn web_cursor_get(&self, qkey: &str, offset: usize) -> Option<(usize, Cursor)> {
        if offset == 0 {
            return None;
        }
        let cache = lock(&self.web_versions);
        cache.cursors.iter().rev().find(|(k, off, _, _)| k == qkey && *off == offset).map(|(_, _, si, c)| (*si, *c))
    }

    /// Guarda o cursor de saída de uma página para que a próxima (`offset + len`) use `Start::After` sem `OFFSET`.
    pub(super) fn web_cursor_put(&self, qkey: String, next_offset: usize, source_idx: usize, cur: Cursor) {
        let mut cache = lock(&self.web_versions);
        if let Some(i) = cache.cursors.iter().position(|(k, off, _, _)| *k == qkey && *off == next_offset) {
            cache.cursors.remove(i);
        }
        cache.cursors.push((qkey, next_offset, source_idx, cur));
        if cache.cursors.len() > CURSOR_CACHE {
            cache.cursors.remove(0);
        }
    }

    /// Estado pronto para `(signature, pid, unlocked, ratings_rev)`, se o índice em segundo plano já terminou para ele.
    pub(super) fn web_ready_for(&self, signature: &str, ratings_rev: u64) -> Option<ReadyVersions> {
        let pid = self.profile_id();
        let unlocked = self.web_session_unlocked();
        let cache = lock(&self.web_versions);
        cache
            .ready
            .as_ref()
            .filter(|r| {
                r.signature == signature
                    && r.pid == pid
                    && r.ratings_rev == ratings_rev
                    && (!r.dups_depend_on_access || r.unlocked == unlocked)
            })
            .cloned()
    }

    /// O agrupamento das fontes atuais está pronto?
    pub(crate) fn web_versions_ready(&self) -> bool {
        let sources = self.web_sources();
        if sources.is_empty() {
            return true;
        }
        let sig = self.web_signature(&sources);
        let ratings_rev = self.rt.read(|st| st.ratings_revision());
        self.web_ready_for(&sig, ratings_rev).is_some()
    }

    /// Inicia (em segundo plano, sem bloquear a UI) o cálculo de `tkey` pendentes, das marcas `web_dups`
    /// em lotes curtos e do pré-aquecimento do total bruto da grade atual antes de ligar `versions_ready`.
    pub(crate) fn ensure_versions_bg(&self) {
        let sources_kind = self.web_sources_with_kind();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let signature = self.web_signature(&sources);
        let pid = self.profile_id();
        let unlocked = self.web_session_unlocked();
        let ratings_rev = self.rt.read(|st| st.ratings_revision());
        if sources.is_empty() {
            let mut cache = lock(&self.web_versions);
            cache.ready = Some(ReadyVersions {
                signature,
                pid,
                unlocked,
                ratings_rev,
                dups_depend_on_access: false,
                dup_cats: Default::default(),
                dup_scope: None,
                has_dups: [false; 3],
                dup_sources: Default::default(),
                dup_counts: Default::default(),
                dup_counts_cat: Default::default(),
                dup_rated_counts: Default::default(),
                dup_rated_hist: Default::default(),
                dup_rated_pairs: Default::default(),
            });
            return;
        }
        let rev = self.access_revision();
        let build_key = format!("{signature}|{pid}|{}|{rev}|{ratings_rev}", u8::from(unlocked));
        let (dup_scope, scope_prefix, check_boot, writer) = {
            let mut cache = lock(&self.web_versions);
            if cache
                .ready
                .as_ref()
                .is_some_and(|r| {
                    r.signature == signature
                        && r.pid == pid
                        && r.ratings_rev == ratings_rev
                        && (!r.dups_depend_on_access || r.unlocked == unlocked)
                })
                || cache.building.as_ref().is_some_and(|(bk, _)| bk == &build_key)
                || cache.failed_build.as_ref().is_some_and(|(bk, _, until)| bk == &build_key && std::time::Instant::now() < *until)
            {
                return;
            }
            cache.bg_attempts += 1;
            let ds = format!("{}{}", cache.scope_prefix, DUP_SCOPE_SEQ.fetch_add(1, Ordering::Relaxed));
            cache.building = Some((build_key.clone(), ds.clone()));
            cache.building_scopes.insert(ds.clone());
            let writer = Arc::clone(cache.normal_writer.get_or_insert_with(NormalWriter::spawn));
            (ds, cache.scope_prefix.clone(), !cache.boot_scopes_queued, writer)
        };
        {
            let (mtx, _) = &*self.versions_cond;
            let mut g = mtx.lock().unwrap_or_else(|e| e.into_inner());
            *g += 1;
        }
        let rt = self.rt.clone();
        let data_dir = self.data_dir.clone();
        let web_versions = Arc::clone(&self.web_versions);
        let cond = Arc::clone(&self.versions_cond);
        let existing: HashSet<String> = self.rt.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        let locked_vod = self.web_locked_set(CategoryKind::Vod);
        let locked_series = self.web_locked_set(CategoryKind::Series);
        let extra_live = self.web_extra_locked_raw(CategoryKind::Live);
        let extra_vod = self.web_extra_locked_raw(CategoryKind::Vod);
        let extra_series = self.web_extra_locked_raw(CategoryKind::Series);
        let settled = Arc::new(AtomicBool::new(false));
        let _ = std::thread::Builder::new().name("web-versions-bg".into()).spawn(move || {
            set_bg_thread_low_priority();
            let t_all = std::time::Instant::now();
            let _bg = BgGuard {
                cond,
                web_versions: Arc::clone(&web_versions),
                dup_scope: dup_scope.clone(),
                settled: Arc::clone(&settled),
            };
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            let mut max_write_lock_ms = 0.0f64;
            let still_current = || -> bool {
                lock(&web_versions)
                    .building
                    .as_ref()
                    .is_some_and(|(_, ds)| ds == &dup_scope)
            };

            let ro = match Store::open_read_only(Runtime::db_path_in(&data_dir)) {
                Ok(st) => Some(st),
                Err(e) => {
                    eprintln!("[web_versions] aviso: falha ao abrir leitura WAL ({e}); usando leitor compartilhado");
                    None
                }
            };
            let with_store = |f: &mut dyn FnMut(&Store)| {
                if let Some(st) = &ro {
                    f(st);
                } else {
                    rt.read(f);
                }
            };

            if check_boot {
                let mut disk_scopes = Vec::new();
                with_store(&mut |st| {
                    disk_scopes = st.distinct_web_dups_scopes().unwrap_or_default();
                });
                let mut cache = web_versions.lock().unwrap_or_else(|e| e.into_inner());
                if !cache.boot_scopes_queued {
                    cache.boot_scopes_queued = true;
                    for s in disk_scopes {
                        if !s.starts_with(&scope_prefix) && !cache.stale_scopes.contains(&s) {
                            cache.stale_scopes.push(s);
                        }
                    }
                }
            }
            if !still_current() {
                settled.store(true, Ordering::Relaxed);
                return;
            }

            let t_bf = std::time::Instant::now();
            let mut needs_tkey = false;
            with_store(&mut |st| {
                needs_tkey = st.get_setting("needs_tkey").ok().flatten().as_deref() == Some("1");
            });
            if needs_tkey {
                loop {
                    if !still_current() {
                        settled.store(true, Ordering::Relaxed);
                        return;
                    }
                    let rt_w = rt.clone();
                    let Some((lock_ms, step)) = writer.run(move || {
                        let t = std::time::Instant::now();
                        let r = rt_w.write(|st| st.backfill_tkey_step(200));
                        (ms(t.elapsed()), r)
                    }) else {
                        record_build_failure(&web_versions, &build_key);
                        settled.store(true, Ordering::Relaxed);
                        return;
                    };
                    max_write_lock_ms = max_write_lock_ms.max(lock_ms);
                    match step {
                        Ok(false) => {}
                        Ok(true) => break,
                        Err(e) => {
                            eprintln!("[web_versions] aviso: backfill_tkey_step: {e}");
                            record_build_failure(&web_versions, &build_key);
                            settled.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            }
            let backfill_ms = ms(t_bf.elapsed());
            if !still_current() {
                settled.store(true, Ordering::Relaxed);
                return;
            }

            let mut gens: Vec<(String, SourceKind, i64, Option<i64>, i64, i64)> = Vec::with_capacity(sources_kind.len());
            let mut read_err: Option<String> = None;
            let mut cur_ratings_rev = ratings_rev;
            with_store(&mut |st| {
                cur_ratings_rev = st.ratings_revision();
                for (src, sk) in &sources_kind {
                    let gen = match st.generation(src) {
                        Ok(g) => g,
                        Err(e) => {
                            read_err = Some(format!("generation({src}): {e}"));
                            return;
                        }
                    };
                    let lr = match st.last_refresh(src) {
                        Ok(l) => l,
                        Err(e) => {
                            read_err = Some(format!("last_refresh({src}): {e}"));
                            return;
                        }
                    };
                    let trev = st.tkey_revision(src);
                    let lrev = st.tkey_local_revision(src);
                    gens.push((src.clone(), *sk, gen, lr, trev, lrev));
                }
            });
            if let Some(e) = read_err {
                eprintln!("[web_versions] aviso: {e}");
                record_build_failure(&web_versions, &build_key);
                settled.store(true, Ordering::Relaxed);
                return;
            }

            let local_revs: Vec<i64> = gens.iter().map(|g| g.5).collect();
            let mut new_scans = 0u64;
            let mut fresh_tkeys: Vec<(SourceTkeyKey, SourceTkeyVal)> = Vec::new();
            let (cached_tkeys, cached_pool) = {
                let c = web_versions.lock().unwrap_or_else(|e| e.into_inner());
                let pool = (c.candidates_key == (signature.clone(), cur_ratings_rev, local_revs.clone()))
                    .then(|| c.candidates.clone())
                    .flatten();
                (c.source_tkeys.clone(), pool)
            };

            let mut distinct_ms = 0.0f64;
            let mut candidates_ms = 0.0f64;
            let pool: Arc<CandidatePool> = if let Some(p) = cached_pool {
                p
            } else {
                let mut pool = CandidatePool {
                    sources: gens.iter().map(|g| g.0.clone()).collect(),
                    source_kinds: gens.iter().map(|g| g.1).collect(),
                    cats: Vec::new(),
                    items: Default::default(),
                };
                let mut cat_map: HashMap<String, u32> = HashMap::new();
                let mut web_cat_map: HashMap<(u16, u32), u32> = HashMap::new();
                let intern_cat = |cats: &mut Vec<String>, cat_map: &mut HashMap<String, u32>, s: &str| -> u32 {
                    if let Some(&id) = cat_map.get(s) {
                        return id;
                    }
                    let id = cats.len() as u32;
                    let owned = s.to_string();
                    cats.push(owned.clone());
                    cat_map.insert(owned, id);
                    id
                };

                struct TitleNode {
                    start: u32,
                    end: u32,
                    year: i32,
                    next: u32,
                }

                for ck in [CategoryKind::Vod, CategoryKind::Series] {
                    if !still_current() {
                        settled.store(true, Ordering::Relaxed);
                        return;
                    }
                    let ki = kix(ck);
                    let t_dist = std::time::Instant::now();
                    let mut per_source_refs: Vec<(Vec<i64>, Vec<i64>)> = Vec::with_capacity(gens.len());
                    for (src, _, gen, lr, trev, lrev) in &gens {
                        if !still_current() {
                            settled.store(true, Ordering::Relaxed);
                            return;
                        }
                        if *gen == 0 {
                            per_source_refs.push((Vec::new(), Vec::new()));
                            continue;
                        }
                        if let Some((cg, clr, ctrev, clrev, u, i)) = cached_tkeys
                            .get(&(src.clone(), ki))
                            .filter(|(cg, clr, ctrev, clrev, _, _)| *cg == *gen && *clr == *lr && *ctrev == *trev && *clrev == *lrev)
                        {
                            let _ = (cg, clr, ctrev, clrev);
                            per_source_refs.push((u.clone(), i.clone()));
                        } else {
                            let mut res = Ok((Vec::new(), Vec::new()));
                            with_store(&mut |st| {
                                res = st.distinct_tkeys(src, *gen, ck);
                            });
                            match res {
                                Ok((u, i)) => {
                                    new_scans += 1;
                                    fresh_tkeys.push(((src.clone(), ki), (*gen, *lr, *trev, *lrev, u.clone(), i.clone())));
                                    per_source_refs.push((u, i));
                                }
                                Err(e) => {
                                    eprintln!("[web_versions] aviso: distinct_tkeys({src}, {ck:?}): {e}");
                                    record_build_failure(&web_versions, &build_key);
                                    settled.store(true, Ordering::Relaxed);
                                    return;
                                }
                            }
                        }
                    }
                    let slice_refs: Vec<(&Vec<i64>, &Vec<i64>)> = per_source_refs.iter().map(|(u, i)| (u, i)).collect();
                    let dup_tkeys = merge_dup_tkeys(&slice_refs);
                    distinct_ms += ms(t_dist.elapsed());
                    if dup_tkeys.is_empty() {
                        continue;
                    }

                    let t_cand = std::time::Instant::now();
                    let mut arena = String::new();
                    let mut nodes: Vec<TitleNode> = Vec::new();
                    let mut heads: HashMap<i64, u32> = HashMap::new();
                    let mut norm_buf = String::new();
                    let mut items: Vec<DupCandidate> = Vec::new();

                    for (si_usize, (src, sk, gen, _, _, _)) in gens.iter().enumerate() {
                        if !still_current() {
                            settled.store(true, Ordering::Relaxed);
                            return;
                        }
                        if *gen == 0 {
                            continue;
                        }
                        let si = si_usize as u16;
                        let mut cand_err: Option<String> = None;
                        let mut aborted_scan = false;
                        let mut scanned = 0usize;
                        with_store(&mut |st| {
                            if let Err(e) = st.visit_dup_candidates(src, *gen, ck, &dup_tkeys, |tk, pos, title, year, raw_cat_opt, r10| {
                                scanned += 1;
                                if (scanned & 4095) == 0 && !still_current() {
                                    aborted_scan = true;
                                    return false;
                                }
                                let Some(y) = title_key_norm_into(title, year, &mut norm_buf) else { return true };
                                let mut cur = heads.get(&tk).copied().unwrap_or(NO_NODE);
                                let mut group_id = NO_NODE;
                                while cur != NO_NODE {
                                    let node = &nodes[cur as usize];
                                    if node.year == y && &arena[node.start as usize..node.end as usize] == norm_buf.as_str() {
                                        group_id = cur;
                                        break;
                                    }
                                    cur = node.next;
                                }
                                if group_id == NO_NODE {
                                    let start = arena.len() as u32;
                                    arena.push_str(&norm_buf);
                                    let end = arena.len() as u32;
                                    let head = heads.get(&tk).copied().unwrap_or(NO_NODE);
                                    group_id = nodes.len() as u32;
                                    nodes.push(TitleNode { start, end, year: y, next: head });
                                    heads.insert(tk, group_id);
                                }
                                let (raw_cat, web_cat) = match raw_cat_opt {
                                    Some(c) => {
                                        let rc = intern_cat(&mut pool.cats, &mut cat_map, c);
                                        let wc = if *sk == SourceKind::Xtream {
                                            if let Some(&id) = web_cat_map.get(&(si, rc)) {
                                                id
                                            } else {
                                                let w_str = web_cat_id(src, *sk, c);
                                                let id = intern_cat(&mut pool.cats, &mut cat_map, &w_str);
                                                web_cat_map.insert((si, rc), id);
                                                id
                                            }
                                        } else {
                                            rc
                                        };
                                        (rc, wc)
                                    }
                                    None => (NO_CAT, NO_CAT),
                                };
                                items.push(DupCandidate {
                                    group_id,
                                    position: pos,
                                    source_idx: si,
                                    raw_cat,
                                    web_cat,
                                    rating10: r10,
                                });
                                true
                            }) {
                                cand_err = Some(format!("visit_dup_candidates({src}, {ck:?}): {e}"));
                            }
                        });
                        if aborted_scan {
                            settled.store(true, Ordering::Relaxed);
                            return;
                        }
                        if let Some(e) = cand_err {
                            eprintln!("[web_versions] aviso: {e}");
                            record_build_failure(&web_versions, &build_key);
                            settled.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                    if !still_current() {
                        settled.store(true, Ordering::Relaxed);
                        return;
                    }
                    items.sort_unstable_by_key(|c| (c.group_id, c.source_idx, c.position));
                    pool.items[ki] = items;
                    candidates_ms += ms(t_cand.elapsed());
                }
                Arc::new(pool)
            };
            let after_scan = lock(&web_versions).after_scan_hook.clone();
            if let Some(hook) = after_scan {
                hook();
            }
            if !still_current() {
                settled.store(true, Ordering::Relaxed);
                return;
            }

            let t_eval = std::time::Instant::now();
            // Avalia visibilidade atual (perfil infantil + ocultas + PIN/extra_locked) sobre `pool` compacto em memória.
            let n_src = pool.sources.len();
            let mut hidden_cats: Vec<[HashSet<u32>; 3]> = (0..n_src).map(|_| Default::default()).collect();
            let mut locked_cats: Vec<[HashSet<u32>; 3]> = (0..n_src).map(|_| Default::default()).collect();
            let mut child_allowed: Vec<[Option<HashSet<u32>>; 3]> = (0..n_src).map(|_| Default::default()).collect();
            let mut prewarmed_totals: Vec<(String, usize)> = Vec::new();
            let mut prewarmed_hists: Vec<(String, [usize; 101])> = Vec::new();
            let mut snap_counts = (0usize, 0usize, 0usize);
            let mut meta_err: Option<String> = None;
            let cat_lookup: HashMap<&str, u32> = pool.cats.iter().enumerate().map(|(i, s)| (s.as_str(), i as u32)).collect();

            with_store(&mut |st| {
                let policy = match st.child_policy(pid) {
                    Ok(p) => p,
                    Err(e) => {
                        meta_err = Some(format!("child_policy({pid}): {e}"));
                        return;
                    }
                };
                for ck in [CategoryKind::Live, CategoryKind::Vod, CategoryKind::Series] {
                    let ki = kix(ck);
                    for (si, src) in pool.sources.iter().enumerate() {
                        let sk = pool.source_kinds[si];
                        if policy.child {
                            let allowed: HashSet<u32> = policy
                                .allowed
                                .iter()
                                .filter(|g| g.kind == ck && g.source_id == *src)
                                .filter_map(|g| cat_lookup.get(g.category_id.as_str()).copied())
                                .collect();
                            child_allowed[si][ki] = Some(allowed);
                        }
                        match st.categories(src, ck, true) {
                            Ok(cats) => {
                                for c in cats {
                                    if let Some(&cid) = cat_lookup.get(c.id.as_str()) {
                                        if c.hidden {
                                            hidden_cats[si][ki].insert(cid);
                                        }
                                        if c.locked {
                                            locked_cats[si][ki].insert(cid);
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                meta_err = Some(format!("categories({src}, {ck:?}): {e}"));
                                return;
                            }
                        }
                        let extra: &[String] = if unlocked {
                            &[]
                        } else {
                            match (sk, ck) {
                                (SourceKind::Xtream, _) => &[],
                                (_, CategoryKind::Live) => &extra_live,
                                (_, CategoryKind::Vod) => &extra_vod,
                                (_, CategoryKind::Series) => &extra_series,
                            }
                        };
                        let kc = match ck { CategoryKind::Live => 'l', CategoryKind::Vod => 'v', CategoryKind::Series => 's' };
                        let scope_raw = MultiSourceScope { extra_locked_categories: extra, ..Default::default() };
                        match st.count_items_multi(Some(pid), ck, src, None, PageOpts::default(), unlocked, &scope_raw) {
                            Ok(cnt) => {
                                let extra_key = extra.join(",");
                                prewarmed_totals.push((
                                    format!("raw|{signature}|{src}|{pid}|{rev}|{unlocked}|{kc}||0|false|0|{extra_key}"),
                                    cnt,
                                ));
                                match ck {
                                    CategoryKind::Live => snap_counts.0 += cnt,
                                    CategoryKind::Vod => snap_counts.1 += cnt,
                                    CategoryKind::Series => snap_counts.2 += cnt,
                                }
                                if ck != CategoryKind::Live && st.has_ratings_of(ck).unwrap_or(false) {
                                    if let Ok(hist) = st.count_ratings_histogram(Some(pid), ck, src, unlocked, &scope_raw) {
                                        prewarmed_hists.push((
                                            format!("hist|{signature}|{src}|{pid}|{rev}|{unlocked}|{kc}|{cur_ratings_rev}|{extra_key}"),
                                            hist,
                                        ));
                                    }
                                }
                            }
                            Err(e) => {
                                meta_err = Some(format!("count_items_multi({src}, {ck:?}): {e}"));
                                return;
                            }
                        }
                    }
                }
            });
            if let Some(e) = meta_err {
                eprintln!("[web_versions] aviso: {e}");
                record_build_failure(&web_versions, &build_key);
                settled.store(true, Ordering::Relaxed);
                return;
            }
            if !still_current() {
                settled.store(true, Ordering::Relaxed);
                return;
            }

            #[derive(Clone, Copy)]
            struct DupWrite {
                kind: CategoryKind,
                source_idx: u16,
                position: i64,
                same_cat: bool,
                raw_cat: u32,
                self_r10: i16,
                prev_max_r10: i16,
                cat_prev_max_r10: i16,
            }
            let mut dup_writes: Vec<DupWrite> = Vec::new();
            let mut ready = ReadyVersions {
                signature: signature.clone(),
                pid,
                unlocked,
                ratings_rev: cur_ratings_rev,
                dups_depend_on_access: false,
                dup_cats: Default::default(),
                dup_scope: None,
                has_dups: [false; 3],
                dup_sources: Default::default(),
                dup_counts: Default::default(),
                dup_counts_cat: Default::default(),
                dup_rated_counts: Default::default(),
                dup_rated_hist: Default::default(),
                dup_rated_pairs: Default::default(),
            };

            let mut cat_max: Vec<(u32, i16)> = Vec::new();
            let mut group_ticks = 0usize;
            for ck in [CategoryKind::Vod, CategoryKind::Series] {
                if !still_current() {
                    settled.store(true, Ordering::Relaxed);
                    return;
                }
                let ki = kix(ck);
                let locked_web = if ck == CategoryKind::Vod { &locked_vod } else { &locked_series };
                let extra_m3u = if ck == CategoryKind::Vod { &extra_vod } else { &extra_series };
                let locked_web_ids: HashSet<u32> = locked_web.iter().filter_map(|s| cat_lookup.get(s.as_str()).copied()).collect();
                let extra_m3u_ids: HashSet<u32> = extra_m3u.iter().filter_map(|s| cat_lookup.get(s.as_str()).copied()).collect();
                let mut seen_dup_cats: HashSet<(u16, u32)> = HashSet::new();

                let slice = &pool.items[ki];
                let mut idx = 0usize;
                while idx < slice.len() {
                    group_ticks += 1;
                    if (group_ticks & 4095) == 0 && !still_current() {
                        settled.store(true, Ordering::Relaxed);
                        return;
                    }
                    let gid = slice[idx].group_id;
                    let mut end = idx + 1;
                    while end < slice.len() && slice[end].group_id == gid {
                        end += 1;
                    }
                    let group = &slice[idx..end];
                    idx = end;
                    if group.len() < 2 {
                        continue;
                    }
                    for m in group {
                        if m.raw_cat != NO_CAT && seen_dup_cats.insert((m.source_idx, m.raw_cat)) {
                            ready.dup_cats[ki].insert((pool.sources[m.source_idx as usize].clone(), pool.cats[m.raw_cat as usize].clone()));
                        }
                    }
                    let mut group_has_locked = false;
                    let mut seen_first = false;
                    let mut prev_max_r10: i16 = -1;
                    cat_max.clear();
                    for &m in group {
                        let si = m.source_idx as usize;
                        if m.raw_cat != NO_CAT && hidden_cats[si][ki].contains(&m.raw_cat) {
                            continue;
                        }
                        if let Some(allowed) = &child_allowed[si][ki] {
                            if m.raw_cat == NO_CAT || !allowed.contains(&m.raw_cat) {
                                continue;
                            }
                        }
                        let is_locked = (m.raw_cat != NO_CAT && locked_cats[si][ki].contains(&m.raw_cat))
                            || (m.web_cat != NO_CAT && locked_web_ids.contains(&m.web_cat))
                            || (pool.source_kinds[si] != SourceKind::Xtream && m.raw_cat != NO_CAT && extra_m3u_ids.contains(&m.raw_cat));
                        if is_locked {
                            group_has_locked = true;
                            if !unlocked {
                                continue;
                            }
                        }
                        if !seen_first {
                            seen_first = true;
                            prev_max_r10 = m.rating10;
                            cat_max.push((m.web_cat, m.rating10));
                        } else {
                            let (same_cat, cat_prev_max_r10) = if let Some((_, cur)) = cat_max.iter_mut().find(|(wc, _)| *wc == m.web_cat) {
                                let prev = *cur;
                                *cur = (*cur).max(m.rating10);
                                (true, prev)
                            } else {
                                cat_max.push((m.web_cat, m.rating10));
                                (false, -1)
                            };
                            ready.has_dups[ki] = true;
                            let src_name = &pool.sources[si];
                            ready.dup_sources[ki].insert(src_name.clone());
                            *ready.dup_counts[ki].entry(src_name.clone()).or_default() += 1;
                            if m.rating10 >= 0 {
                                *ready.dup_rated_counts[ki].entry(src_name.clone()).or_default() += 1;
                                let r_idx = (m.rating10 as usize).clamp(0, 100);
                                let h = ready.dup_rated_hist[ki].entry(src_name.clone()).or_insert([0usize; 101]);
                                h[r_idx] += 1;
                                ready.dup_rated_pairs[ki]
                                    .entry(src_name.clone())
                                    .or_default()
                                    .push((r_idx as u8, prev_max_r10.clamp(-1, 100) as i8));
                            }
                            if same_cat && m.web_cat != NO_CAT {
                                *ready.dup_counts_cat[ki]
                                    .entry((src_name.clone(), pool.cats[m.web_cat as usize].clone()))
                                    .or_default() += 1;
                            }
                            dup_writes.push(DupWrite {
                                kind: ck,
                                source_idx: m.source_idx,
                                position: m.position,
                                same_cat,
                                raw_cat: m.raw_cat,
                                self_r10: m.rating10,
                                prev_max_r10,
                                cat_prev_max_r10,
                            });
                            prev_max_r10 = prev_max_r10.max(m.rating10);
                        }
                    }
                    if group_has_locked {
                        ready.dups_depend_on_access = true;
                    }
                }
                for h in ready.dup_rated_hist[ki].values_mut() {
                    for i in (0..100).rev() {
                        h[i] += h[i + 1];
                    }
                }
            }
            let eval_counts_ms = ms(t_eval.elapsed());
            if !still_current() {
                settled.store(true, Ordering::Relaxed);
                return;
            }

            let dup_writes_nonempty = !dup_writes.is_empty();
            if ready.has_dups.iter().any(|&b| b) {
                ready.dup_scope = Some(dup_scope.clone());
            }
            let dup_row_count = dup_writes.len();

            // Despacha gravação em lotes + publicação + limpeza para a thread de prioridade normal,
            // mantendo `_bg` vivo até concluir para que `wait_idle` aguarde todo o ciclo sem inversão de prioridade.
            let _ = writer.post(move || {
                let _bg = _bg;
                let t_wr = std::time::Instant::now();
                dup_writes.sort_unstable_by_key(|d| (kix(d.kind), d.source_idx, d.position));
                let mut batch_buf: Vec<WebDupInsert<'_>> = Vec::with_capacity(WRITE_BATCH);
                let mut aborted = false;
                for chunk in dup_writes.chunks(WRITE_BATCH) {
                    if web_versions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .building
                        .as_ref()
                        .is_none_or(|(_, ds)| ds != &dup_scope)
                    {
                        aborted = true;
                        break;
                    }
                    batch_buf.clear();
                    for d in chunk {
                        batch_buf.push(WebDupInsert {
                            kind: d.kind,
                            source_id: &pool.sources[d.source_idx as usize],
                            position: d.position,
                            same_cat: d.same_cat,
                            category_id: (d.raw_cat != NO_CAT).then(|| pool.cats[d.raw_cat as usize].as_str()),
                            self_r10: d.self_r10,
                            prev_max_r10: d.prev_max_r10,
                            cat_prev_max_r10: d.cat_prev_max_r10,
                        });
                    }
                    let mut lock_ms = 0.0f64;
                    let res = rt.write(|st| {
                        let t = std::time::Instant::now();
                        let r = st.insert_web_dups_batch(&dup_scope, &batch_buf);
                        lock_ms = ms(t.elapsed());
                        r
                    });
                    max_write_lock_ms = max_write_lock_ms.max(lock_ms);
                    if let Err(e) = res {
                        eprintln!("[web_versions] aviso: insert_web_dups_batch: {e}");
                        record_build_failure(&web_versions, &build_key);
                        aborted = true;
                        break;
                    }
                }
                if aborted {
                    loop {
                        let mut lock_ms = 0.0f64;
                        let step = rt.write(|st| {
                            let t = std::time::Instant::now();
                            let r = st.delete_web_dups_scope_step(&dup_scope, WRITE_BATCH);
                            lock_ms = ms(t.elapsed());
                            r
                        });
                        max_write_lock_ms = max_write_lock_ms.max(lock_ms);
                        if !matches!(step, Ok(false)) {
                            if matches!(step, Ok(true)) {
                                settled.store(true, Ordering::Relaxed);
                            }
                            break;
                        }
                    }
                    return;
                }

                let before_publish = lock(&web_versions).before_publish_hook.clone();
                if let Some(hook) = before_publish {
                    hook();
                }
                let cand_count = pool.total_len();
                let cand_bytes = pool.approx_bytes();
                let (published, cleanup_hook) = {
                    let mut cache = web_versions.lock().unwrap_or_else(|e| e.into_inner());
                    cache.building_scopes.remove(&dup_scope);
                    let ok = if cache.building.as_ref().is_some_and(|(_, ds)| ds == &dup_scope) {
                        cache.scans += new_scans;
                        cache.source_tkeys.retain(|(s, _), _| existing.contains(s));
                        for (k, v) in fresh_tkeys {
                            cache.source_tkeys.insert(k, v);
                        }
                        cache.candidates_key = (signature.clone(), cur_ratings_rev, local_revs);
                        cache.candidates = Some(pool);
                        for (tk, tv) in prewarmed_totals {
                            if cache.totals.len() >= 256 {
                                cache.totals.clear();
                            }
                            cache.totals.insert(tk, tv);
                        }
                        for (hk, hv) in prewarmed_hists {
                            if cache.rating_hists.len() >= 64 {
                                cache.rating_hists.clear();
                            }
                            cache.rating_hists.insert(hk, hv);
                        }
                        if !unlocked && snap_counts != (0, 0, 0) {
                            cache.counts = Some((format!("{signature}|{pid}|{rev}"), snap_counts));
                        }
                        Self::retire_ready_scope(&mut cache);
                        cache.ready = Some(ready.clone());
                        cache.building = None;
                        cache.failed_build = None;
                        settled.store(true, Ordering::Relaxed);
                        true
                    } else {
                        if dup_writes_nonempty && !cache.stale_scopes.contains(&dup_scope) {
                            cache.stale_scopes.push(dup_scope.clone());
                        }
                        settled.store(true, Ordering::Relaxed);
                        false
                    };
                    (ok, cache.before_cleanup_hook.clone())
                };

                if published {
                    if let Some(hook) = cleanup_hook {
                        hook();
                    }
                }
                // Limpa somente escopos explícitos em `stale_scopes` (nunca `WHERE scope NOT IN (...)`):
                // mesmo se `forget_web_caches` rodar e outra montagem iniciar no meio, `building_scopes` e escopos novos nunca são tocados.
                loop {
                    let next_stale = {
                        let mut c = web_versions.lock().unwrap_or_else(|e| e.into_inner());
                        let active = c.ready.as_ref().and_then(|r| r.dup_scope.as_ref()).cloned();
                        let pos = c.stale_scopes.iter().position(|s| {
                            !c.building_scopes.contains(s) && active.as_deref() != Some(s.as_str())
                        });
                        pos.map(|i| c.stale_scopes.remove(i))
                    };
                    let Some(stale) = next_stale else {
                        break;
                    };
                    loop {
                        let mut lock_ms = 0.0f64;
                        let step = rt.write(|st| {
                            let t = std::time::Instant::now();
                            let r = st.delete_web_dups_scope_step(&stale, WRITE_BATCH);
                            lock_ms = ms(t.elapsed());
                            r
                        });
                        max_write_lock_ms = max_write_lock_ms.max(lock_ms);
                        match step {
                            Ok(true) => break,
                            Ok(false) => {}
                            Err(e) => {
                                eprintln!("[web_versions] aviso: delete_web_dups_scope_step({stale}): {e}");
                                let mut c = web_versions.lock().unwrap_or_else(|e| e.into_inner());
                                if !c.stale_scopes.contains(&stale) {
                                    c.stale_scopes.push(stale);
                                }
                                break;
                            }
                        }
                    }
                }

                let write_ms = ms(t_wr.elapsed());
                let total_ms = ms(t_all.elapsed());
                let mut cache = web_versions.lock().unwrap_or_else(|e| e.into_inner());
                cache.stats = VersionBgStats {
                    backfill_ms,
                    distinct_ms,
                    candidates_ms,
                    eval_counts_ms,
                    write_ms,
                    max_write_lock_ms,
                    total_ms,
                    candidate_count: cand_count,
                    candidate_bytes: cand_bytes,
                    dup_row_count,
                };
            });
        });
    }

    /// Um item pelo id, na fonte indicada, com favorito e nota (sem progresso).
    pub(super) fn web_media(st: &Store, pid: i64, kind: MediaKind, source: &str, id: &str) -> Option<MediaItem> {
        let fav = |k| st.is_favorite(pid, source, k, id).unwrap_or(false);
        match kind {
            MediaKind::Live => st.channel(source, id).ok().flatten().map(|c| MediaItem::from_channel(c, fav(CategoryKind::Live))),
            MediaKind::Movie => st.vod(source, id).ok().flatten().map(|v| with_imdb(st, MediaItem::from_vod(v, fav(CategoryKind::Vod), 0))),
            MediaKind::Series => st.series(source, id).ok().flatten().map(|s| with_imdb(st, MediaItem::from_series(s, fav(CategoryKind::Series)))),
            MediaKind::Episode => None,
        }
    }

    /// Troca cada item pela versão escolhida do título, se houver e se ela passar no filtro da consulta
    /// (mesma regra do wasm: mesmo tipo, mesma chave, visível e, com categoria, na mesma categoria).
    pub(super) fn web_prefer(
        &self,
        items: Vec<MediaItem>,
        kind: MediaKind,
        category: Option<&str>,
        sources_kind: &[(String, SourceKind)],
        has_dups: bool,
    ) -> Vec<MediaItem> {
        let ck = kind.store_kind();
        if items.is_empty() || kind == MediaKind::Episode || !has_dups {
            return items;
        }
        let pid = self.profile_id();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let locked_set = if self.web_session_unlocked() { HashSet::new() } else { self.web_locked_set(ck) };
        items
            .into_iter()
            .map(|m| {
                let Some(key) = exact_key(ck, &m.title, m.year) else { return m };
                match self.web_chosen(pid, kind, &key, category, &sources, sources_kind, &locked_set) {
                    Some(chosen) if !(chosen.source_id == m.source_id && chosen.id == m.id) => chosen,
                    _ => m,
                }
            })
            .collect()
    }

    /// A versão escolhida do título, se ainda existir, estiver visível e passar no filtro.
    #[allow(clippy::too_many_arguments)]
    fn web_chosen(
        &self,
        pid: i64,
        kind: MediaKind,
        key: &ExactKey,
        category: Option<&str>,
        sources: &[String],
        sources_kind: &[(String, SourceKind)],
        locked_set: &HashSet<String>,
    ) -> Option<MediaItem> {
        let ck = kind.store_kind();
        let setting = format!("version_choice:{pid}:{}", serde_json::to_string(key).ok()?);
        let (source, id): (String, String) = serde_json::from_str(&self.rt.read(|st| st.get_setting(&setting).ok().flatten())?).ok()?;
        if !sources.contains(&source) {
            return None;
        }
        let chosen = self.rt.read(|st| {
            let m = Self::web_media(st, pid, kind, &source, &id)?;
            if !Self::category_allowed(st, pid, &source, ck, m.category_id.as_deref()) {
                return None;
            }
            Some(m)
        })?;
        let sk = sources_kind.iter().find(|(s, _)| *s == source).map(|(_, k)| *k).unwrap_or(SourceKind::M3uUrl);
        let chosen_web_cat = chosen.category_id.as_deref().map(|c| web_cat_id(&source, sk, c));
        if !self.web_session_unlocked()
            && (!self.web_category_open(&chosen) || chosen_web_cat.as_deref().is_some_and(|wc| locked_set.contains(wc)))
        {
            return None;
        }
        if exact_key(ck, &chosen.title, chosen.year).as_ref() != Some(key) {
            return None;
        }
        if category.is_some_and(|wc| chosen_web_cat.as_deref() != Some(wc)) {
            return None;
        }
        Some(chosen)
    }

    /// Busca nas fontes ligadas: uma lista por fonte (a mais relevante primeiro), intercaladas, sem repetir título e
    /// com a versão escolhida no lugar (como a busca do wasm). Canais, filmes e séries, nessa ordem.
    pub(super) fn web_search(&self, query: &str, limit: u32) -> Result<Vec<(String, MediaItem)>, String> {
        let sources_kind = self.web_sources_with_kind();
        if sources_kind.is_empty() {
            return Err("nenhuma fonte cadastrada".into());
        }
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let lim = (limit as usize).clamp(1, 200);
        let signature = self.web_signature(&sources);
        let ratings_rev = self.rt.read(|st| st.ratings_revision());
        let ready = self.web_ready_for(&signature, ratings_rev);
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let unlocked = self.web_session_unlocked();
        let mut out = Vec::new();
        for kind in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
            let ck = kind.store_kind();
            let locked_set = if unlocked { HashSet::new() } else { self.web_locked_set(ck) };
            let lists: Vec<Vec<MediaItem>> = sources_kind
                .iter()
                .map(|(src, sk)| {
                    self.rt
                        .read(|st| -> Result<Vec<MediaItem>, iptv_store::StoreError> {
                            let fav = self.fav_set(st, src, ck);
                            let mut items: Vec<MediaItem> = match kind {
                                MediaKind::Live => st
                                    .search_channels_for_profile_ex(pid, src, None, query, lim, unlocked)?
                                    .into_iter()
                                    .map(|c| {
                                        let f = fav.contains(&c.id);
                                        MediaItem::from_channel(c, f)
                                    })
                                    .collect(),
                                MediaKind::Movie => st
                                    .search_vod_for_profile_ex(pid, src, None, query, lim, unlocked)?
                                    .into_iter()
                                    .map(|v| {
                                        let f = fav.contains(&v.id);
                                        with_imdb(st, MediaItem::from_vod(v, f, 0))
                                    })
                                    .collect(),
                                _ => st
                                    .search_series_for_profile_ex(pid, src, None, query, lim, unlocked)?
                                    .into_iter()
                                    .map(|s| {
                                        let f = fav.contains(&s.id);
                                        with_imdb(st, MediaItem::from_series(s, f))
                                    })
                                    .collect(),
                            };
                            if !unlocked && !locked_set.is_empty() {
                                items.retain(|m| m.category_id.as_deref().is_none_or(|c| !locked_set.contains(&web_cat_id(src, *sk, c))));
                            }
                            Ok(items)
                        })
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<_, _>>()?;
            let mut seen: HashSet<ExactKey> = HashSet::new();
            let mut merged = Vec::new();
            'rounds: for round in 0..lim {
                for list in &lists {
                    let Some(m) = list.get(round) else { continue };
                    if kind != MediaKind::Live {
                        if let Some(key) = exact_key(ck, &m.title, m.year) {
                            if !seen.insert(key) {
                                continue;
                            }
                        }
                    }
                    merged.push(m.clone());
                    if merged.len() >= lim {
                        break 'rounds;
                    }
                }
            }
            let has_dups = ready.as_ref().is_some_and(|r| r.has_dups[kix(ck)]);
            let preferred = self.web_prefer(merged, kind, None, &sources_kind, has_dups);
            self.rt.read(|st| {
                for m in preferred {
                    let web_id = self.web_disambiguated_id(st, &m);
                    out.push((web_id, m));
                }
            });
        }
        Ok(out)
    }

    /// Todas as versões visíveis do mesmo título `(web_id, MediaItem)`, incluindo o próprio item.
    pub(super) fn web_versions_of(&self, id: &str) -> Result<Vec<(String, MediaItem)>, String> {
        let Some(m) = self.web_lookup(id).filter(|m| self.web_item_visible(m)) else {
            return Err("item inexistente".into());
        };
        if m.kind == MediaKind::Episode {
            return Ok(vec![(id.to_string(), m)]);
        }
        let allow_locked = self.web_session_unlocked();
        let reference = FavoriteRef { source_id: m.source_id.clone(), kind: m.kind, item_id: m.id.clone() };
        let mut list: Vec<MediaItem> = self
            .versions_ex(reference, allow_locked)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|v| self.web_item_visible(v))
            .collect();
        if !list.iter().any(|v| v.source_id == m.source_id && v.id == m.id) {
            list.insert(0, m);
        }
        let pid = self.profile_id();
        let sources = self.web_sources();
        list.sort_by_key(|v| sources.iter().position(|s| *s == v.source_id).unwrap_or(usize::MAX));
        let mut out = Vec::with_capacity(list.len());
        self.rt.read(|st| {
            for v in &mut list {
                if let Some(full) = Self::web_media(st, pid, v.kind, &v.source_id, &v.id) {
                    *v = full;
                }
                let wid = self.web_disambiguated_id(st, v);
                out.push((wid, v.clone()));
            }
        });
        Ok(out)
    }

    /// Ids das outras versões visíveis do título (sem o próprio), guardados em cache por `(pid, signature, access_revision)`.
    /// Item desconhecido, bloqueado ou com troca de perfil pendente devolve `[]` (como o wasm).
    pub(super) fn web_version_siblings(&self, id: &str) -> Vec<String> {
        if self.rt.pending_profile_id().is_some() {
            return Vec::new();
        }
        let pid = self.profile_id();
        let sources = self.web_sources();
        let signature = self.web_signature(&sources);
        let rev = self.access_revision();
        {
            let cache = lock(&self.web_versions);
            if cache.siblings_key == (pid, signature.clone(), rev) {
                if let Some(hit) = cache.siblings.get(id) {
                    return hit.clone();
                }
            }
        }
        let result: Vec<String> = self
            .web_versions_of(id)
            .map(|list| list.into_iter().map(|(wid, _)| wid).filter(|wid| wid != id).collect())
            .unwrap_or_default();
        let mut cache = lock(&self.web_versions);
        if cache.siblings_key != (pid, signature.clone(), rev) {
            cache.siblings_key = (pid, signature, rev);
            cache.siblings.clear();
        }
        if cache.siblings.len() >= SIBLINGS_CACHE {
            cache.siblings.clear();
        }
        cache.siblings.insert(id.to_string(), result.clone());
        result
    }

    /// Torna a versão a preferida do título (a que abre primeiro).
    pub(super) fn web_choose_version(&self, id: &str) -> Result<(), String> {
        let m = self.web_lookup(id).filter(|m| self.web_item_visible(m)).ok_or("item inexistente")?;
        self.choose_version(FavoriteRef { source_id: m.source_id, kind: m.kind, item_id: m.id }).map_err(|e| e.to_string())
    }

    /// Mapa `ExactKey -> (position_secs, duration_secs, updated_at)` só para os filmes com progresso no perfil.
    fn web_vod_progress_map(&self) -> HashMap<ExactKey, (i64, Option<i64>, i64)> {
        let pid = self.profile_id();
        let prev = self.progress_revision.load(Ordering::SeqCst);
        let sources_kind = self.web_sources_with_kind();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let signature = self.web_signature(&sources);
        let rev = self.access_revision();
        let key = (pid, prev, signature, rev);
        {
            let cache = lock(&self.web_versions);
            if cache.progress_key == key {
                return cache.progress_by_key.clone();
            }
        }
        let unlocked = self.web_session_unlocked();
        let enabled: HashSet<&str> = sources.iter().map(String::as_str).collect();
        let kinds = self.web_source_kinds();
        let locked_set = if unlocked { HashSet::new() } else { self.web_locked_set(CategoryKind::Vod) };
        let mut by_key: HashMap<ExactKey, (i64, Option<i64>, i64)> = HashMap::new();
        let rows = self.rt.read(|st| {
            let rows = st.vod_progress_all(pid).unwrap_or_default();
            let mut visible = Vec::new();
            for r in rows {
                if !enabled.contains(r.source_id.as_str()) {
                    continue;
                }
                if !Self::category_allowed(st, pid, &r.source_id, CategoryKind::Vod, r.category_id.as_deref()) {
                    continue;
                }
                if !unlocked {
                    let sk = kinds.get(&r.source_id).copied().unwrap_or(SourceKind::M3uUrl);
                    if r.category_id.as_deref().is_some_and(|c| st.is_locked(&r.source_id, CategoryKind::Vod, c).unwrap_or(false) || locked_set.contains(&web_cat_id(&r.source_id, sk, c))) {
                        continue;
                    }
                }
                visible.push(r);
            }
            visible
        });
        for r in rows {
            let Some(k) = exact_key(CategoryKind::Vod, &r.title, r.year) else { continue };
            match by_key.get(&k) {
                Some((_, _, at)) if *at >= r.updated_at => {}
                _ => {
                    by_key.insert(k, (r.position_secs, r.duration_secs, r.updated_at));
                }
            }
        }
        let mut cache = lock(&self.web_versions);
        cache.progress_key = key;
        cache.progress_by_key = by_key.clone();
        by_key
    }

    /// Progresso de retomada do objeto (M5/M6): vale o de qualquer versão, sem consultar o FTS.
    /// Se a versão mais recente já concluiu (>95 %), devolve 0.
    pub(super) fn web_object_progress(&self, m: &MediaItem) -> i64 {
        if m.kind != MediaKind::Movie {
            return m.progress_secs;
        }
        if let Some(k) = exact_key(CategoryKind::Vod, &m.title, m.year) {
            let map = self.web_vod_progress_map();
            if let Some(&(pos, dur, _)) = map.get(&k) {
                return if dur.is_some_and(|d| iptv_core::resume::finished(pos, d)) { 0 } else { pos };
            }
            return 0;
        }
        let pid = self.profile_id();
        let own = self.rt.read(|st| st.get_progress(pid, &m.source_id, CategoryKind::Vod, &m.id).ok().flatten());
        match own {
            Some(p) if !p.duration_secs.is_some_and(|d| iptv_core::resume::finished(p.position_secs, d)) => p.position_secs,
            _ => 0,
        }
    }

    /// "Continuar assistindo" por objeto: um título só, com o progresso da versão mais recente (só fontes ligadas).
    /// Percorre `recent_progress_page` até preencher `limit` (ou acabar a tabela), respeitando PIN/oculta/infantil.
    pub(super) fn web_continue(&self, limit: u32, include_locked: bool) -> Result<Vec<(String, MediaItem)>, String> {
        let limit = limit as usize;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let sources_kind = self.web_sources_with_kind();
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let enabled: HashSet<&str> = sources.iter().map(String::as_str).collect();
        let kinds = self.web_source_kinds();
        let locked_vod = if include_locked { HashSet::new() } else { self.web_locked_set(CategoryKind::Vod) };
        let locked_series = if include_locked { HashSet::new() } else { self.web_locked_set(CategoryKind::Series) };

        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let batch = limit.saturating_mul(2).max(32);
        let mut offset = 0usize;
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<(String, MediaItem)> = Vec::new();
        let mut vod_progress: Option<ProgressMap> = None;

        while out.len() < limit {
            let rows = self
                .rt
                .read(|st| st.recent_progress_page(pid, offset, batch))
                .map_err(|e| e.to_string())?;
            let read_len = rows.len();
            if read_len == 0 {
                break;
            }
            offset += read_len;

            let candidates: Vec<(iptv_store::RecentItem, String, MediaItem)> = self
                .rt
                .read(|st| -> Result<_, iptv_store::StoreError> {
                    let mut list = Vec::new();
                    for r in rows {
                        if !enabled.contains(r.source_id.as_str()) || !iptv_core::resume::show_continue(r.position_secs, r.duration_secs) {
                            continue;
                        }
                        let Some(item) = Self::continue_item(st, pid, &r, include_locked)? else { continue };
                        if !include_locked {
                            let sk = kinds.get(&r.source_id).copied().unwrap_or(SourceKind::M3uUrl);
                            let locked = match item.kind {
                                MediaKind::Movie => item.category_id.as_deref().is_some_and(|c| locked_vod.contains(&web_cat_id(&r.source_id, sk, c))),
                                MediaKind::Episode => {
                                    let cat = st.series(&r.source_id, item.parent_id.as_deref().unwrap_or_default())?.and_then(|s| s.category_id);
                                    cat.as_deref().is_some_and(|c| locked_series.contains(&web_cat_id(&r.source_id, sk, c)))
                                }
                                _ => false,
                            };
                            if locked {
                                continue;
                            }
                        }
                        let web_id = self.web_disambiguated_id(st, &item);
                        list.push((r, web_id, item));
                    }
                    Ok(list)
                })
                .map_err(|e| e.to_string())?;

            for (r, web_id, item) in candidates {
                if out.len() >= limit {
                    break;
                }
                let group = match item.kind {
                    MediaKind::Movie => exact_key(CategoryKind::Vod, &item.title, item.year).map(|k| format!("v{k:?}")),
                    _ => match (item.subtitle.as_deref().and_then(|t| exact_key(CategoryKind::Series, t, None)), item.season, item.episode) {
                        (Some(k), Some(s), Some(ep)) => Some(format!("e{k:?}|{s}|{ep}")),
                        _ => None,
                    },
                };
                if let Some(g) = group {
                    if !seen.insert(g) {
                        continue;
                    }
                    if item.kind == MediaKind::Movie {
                        if let Some(k) = exact_key(CategoryKind::Vod, &item.title, item.year) {
                            let map = vod_progress.get_or_insert_with(|| self.web_vod_progress_map());
                            if let Some(&(pos, dur, at)) = map.get(&k) {
                                if at > r.updated_at && dur.is_some_and(|d| iptv_core::resume::finished(pos, d)) {
                                    continue;
                                }
                            }
                        }
                    }
                }
                out.push((web_id, item));
            }

            if read_len < batch {
                break;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current_thread_is_normal_priority() -> bool {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentThread() -> isize;
                fn GetThreadPriority(h_thread: isize) -> i32;
            }
            unsafe { GetThreadPriority(GetCurrentThread()) == 0 }
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            unsafe extern "C" {
                fn getpriority(which: i32, who: u32) -> i32;
            }
            unsafe { getpriority(0, 0) == 0 }
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
        {
            true
        }
    }

    #[test]
    fn normal_writer_mantem_prioridade_normal_mesmo_chamado_de_thread_baixa() {
        let writer = NormalWriter::spawn();
        let (wr_name, wr_normal) = std::thread::Builder::new()
            .name("web-versions-bg-test".into())
            .spawn(move || {
                set_bg_thread_low_priority();
                writer
                    .run(|| {
                        let name = std::thread::current().name().unwrap_or_default().to_string();
                        let normal = current_thread_is_normal_priority();
                        (name, normal)
                    })
                    .unwrap()
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(wr_name, "web-versions-wr");
        assert!(wr_normal, "escritas precisam rodar em thread com prioridade normal");
    }

    #[test]
    fn normal_writer_sobrevive_a_panico_e_mantem_thread_ativa() {
        let writer = NormalWriter::spawn();
        let _ = writer.post(|| panic!("falha simulada na escrita"));
        let res = writer.run(|| 42u32);
        assert_eq!(res, Some(42), "thread de escrita deve sobreviver a pânico em tarefa anterior");
    }

    #[test]
    fn erro_persistente_na_montagem_aplica_espera_progressiva_por_assinatura() {
        let cache = Arc::new(Mutex::new(VersionCache::default()));
        let key = "sig|0|rev|false|0";
        record_build_failure(&cache, key);
        {
            let c = lock(&cache);
            let (bk, count, until) = c.failed_build.as_ref().unwrap();
            assert_eq!(bk, key);
            assert_eq!(*count, 1);
            assert!(*until > std::time::Instant::now());
        }
        record_build_failure(&cache, key);
        {
            let c = lock(&cache);
            let (_, count, until) = c.failed_build.as_ref().unwrap();
            assert_eq!(*count, 2);
            let wait = until.saturating_duration_since(std::time::Instant::now());
            assert!(wait.as_secs() >= 2 && wait.as_secs() <= 4);
        }
        for _ in 0..10 {
            record_build_failure(&cache, key);
        }
        {
            let c = lock(&cache);
            let (_, count, until) = c.failed_build.as_ref().unwrap();
            assert_eq!(*count, 12);
            let capped = until.saturating_duration_since(std::time::Instant::now());
            assert!(capped.as_secs() <= 60 && capped.as_secs() >= 58);
        }
        // Outra assinatura reinicia contagem
        record_build_failure(&cache, "sig2|0|rev|false|0");
        {
            let c = lock(&cache);
            let (bk, count, _) = c.failed_build.as_ref().unwrap();
            assert_eq!(bk, "sig2|0|rev|false|0");
            assert_eq!(*count, 1);
        }
    }
}
