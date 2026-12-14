//! Motor da ponte: lógica pura em Rust (sem tipos `wasm_bindgen`), testável nativamente.
//! A casca TypeScript só chama estes métodos (via `lib.rs`) e desenha o resultado.

use std::collections::{BTreeMap, HashMap, HashSet};

use iptv_app::action::Action;
use iptv_app::effect::Effect;
use iptv_app::i18n::{t, Lang};
use iptv_app::keys::Key;
use iptv_app::selectors;
use iptv_app::sessions::SessionId;
use iptv_app::settings::Settings;
use iptv_app::state::{Notice, Screen};
use iptv_app::Core;
use iptv_core::catchup::build_catchup_url;
use iptv_core::config_export::{export_json, import_json, redact_url, ConfigExport};
use iptv_core::epg::{epg_err, EpgSourceConfig, EpgSourceOrigin, ManualEpgBinding};
use iptv_core::epg_topics::{self, SportModality, Topic};
use iptv_core::m3u::{self, stable_id};
use iptv_core::model::{Category, Channel, Episode, Programme, Series, Source, StreamOptions, Vod};
use iptv_core::playback::PlaybackRequest;
use iptv_core::xtream::{XtCategory, XtLiveStream, XtSeries, XtSeriesInfo, XtVod, XtreamAccount};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

use crate::episode::{classify, EntryClass};
use crate::eps::EpBlock;
use crate::guide::{Guide, GuideJob, GuideSourceJob, RematchJob};
use crate::ratings::Ratings;
use crate::store::{Account, Kind, Store};

/// Tamanho dos blocos em que uma playlist grande é analisada: o pico transitório do parser é
/// ~30x o bloco; 32 KB reduz a duração indivisível da análise em TVs.
pub(crate) const M3U_CHUNK: usize = 32 * 1024;
const PIN_NAMESPACE: &str = "tarsio-pin";
/// Pseudo-categoria de favoritos.
pub const FAVORITES: &str = "__fav";

/// Progresso de um item. Persistido como `[pos, dur, at]` (3 números, sem repetir os nomes dos
/// campos para cada item do `localStorage`); o formato antigo `{"pos":..,"dur":..,"at":..}`
/// continua aceito na leitura.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(from = "ProgressWire", into = "ProgressWire")]
pub struct Progress {
    pub pos: i64,
    pub dur: i64,
    pub at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ProgressWire {
    Compact([i64; 3]),
    Legacy { pos: i64, dur: i64, at: i64 },
}

impl From<ProgressWire> for Progress {
    fn from(w: ProgressWire) -> Self {
        match w {
            ProgressWire::Compact([pos, dur, at]) | ProgressWire::Legacy { pos, dur, at } => {
                Progress { pos, dur, at }
            }
        }
    }
}

impl From<Progress> for ProgressWire {
    fn from(p: Progress) -> Self {
        ProgressWire::Compact([p.pos, p.dur, p.at])
    }
}

/// Dados do usuário que a casca persiste (`localStorage`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UserData {
    pub version: u32,
    pub favorites: Vec<String>,
    pub progress: HashMap<String, Progress>,
    pub recommendation_history: HashMap<String, Progress>,
    pub votes: HashMap<String, i8>,
    pub recommendation_cleared_at: i64,
    pub pin_salt: String,
    pub pin_hash: String,
    pub locked_categories: Vec<String>,
    pub epg_sources: Vec<EpgSourceConfig>,
    pub epg_overrides: HashMap<String, ManualEpgBinding>,
    pub epg_wishlist: Vec<String>,
    pub epg_dismissed_auto: Vec<String>,
    pub epg_wishlist_seen: HashMap<String, i64>,
}

pub struct Engine {
    core: Core,
    store: Store,
    guide: Guide,
    guide_job: Option<GuideJob>,
    guide_source_job: Option<GuideSourceJob>,
    guide_rematch_job: Option<RematchJob>,
    guide_job_epoch: u64,
    user: UserData,
    unlocked: bool,
    live_context: Option<String>,
    /// Notas do IMDb (resultado do trabalho em fluxo) e ordens por nota em cache.
    ratings: Ratings,
    /// Carga M3U em fluxo em andamento (`load_m3u_begin` .. `load_m3u_end`).
    loading: Option<M3uLoad>,
    xtream_staging: Option<(String, Box<Engine>, u8, bool)>,
    xtream_bypass_shrink: bool,
    xtream_partial: Option<String>,
    source_diff: Option<SourceDiffJob>,
    recommendation_ranker: Option<iptv_core::recommendations::Ranker>,
    recommendation_revision: u64,
    recommendation_candidates: Vec<(Kind, u32)>,
}

/// Comparação em passos limitados entre a geração visível e a temporária.
struct SourceDiffJob {
    source_id: String,
    phase: u8,
    kind: usize,
    pos: usize,
    old: [Vec<HashSet<String>>; 3],
    new: [Vec<HashSet<String>>; 3],
    added: [Vec<String>; 3],
    removed: [usize; 3],
    previous: usize,
}

fn diff_shard(id: &str) -> usize {
    let mut hash = 0xcbf29ce484222325u64;
    for b in id.bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    (hash & 255) as usize
}

fn indexed_source_item(store: &Store, kind: usize, pos: usize) -> Option<(&str, &str)> {
    match kind {
        0 => store
            .live
            .get(pos)
            .map(|x| (x.source_id.as_str(), x.id.as_str())),
        1 => store
            .vod
            .get(pos)
            .map(|x| (x.source_id.as_str(), x.id.as_str())),
        _ => store
            .series
            .get(pos)
            .map(|x| (x.source_id.as_str(), x.id.as_str())),
    }
}

/// Estado de uma carga M3U em fluxo.
struct M3uLoad {
    source_id: String,
    staging: Store,
    fatal: bool,
    trusted: bool,
    shrink_pending: bool,
    trailing_orphan: bool,
    invalid_entries: usize,
    prepared: bool,
    incremental_ready: bool,
    incremental_index_done: bool,
    cache_sorted: bool,
    base: Option<Url>,
    /// Tamanho do bloco analisado de cada vez.
    chunk: usize,
    /// Texto recebido e ainda não analisado (sempre começa numa fronteira de entrada).
    carry: Vec<u8>,
    first: bool,
    seen: HashSet<String>,
    n_live: usize,
    n_vod: usize,
    n_eps: usize,
    warnings: usize,
    /// nome dobrado da série -> posição no bloco de episódios.
    series_slots: HashMap<String, u32>,
    header: BTreeMap<String, String>,
    epg_urls: Vec<String>,
    eps: EpBlock,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn extension_of(url: &str) -> Option<String> {
    iptv_core::episode::extension_of(url)
}

impl Engine {
    pub fn new() -> Self {
        Self {
            core: Core::default(),
            store: Store::default(),
            guide: Guide::default(),
            guide_job: None,
            guide_source_job: None,
            guide_rematch_job: None,
            guide_job_epoch: 0,
            user: UserData {
                version: 1,
                ..UserData::default()
            },
            unlocked: false,
            live_context: None,
            ratings: Ratings::default(),
            loading: None,
            xtream_staging: None,
            xtream_bypass_shrink: false,
            xtream_partial: None,
            source_diff: None,
            recommendation_ranker: None,
            recommendation_revision: 0,
            recommendation_candidates: Vec::new(),
        }
    }

    // ------------------------------------------------------------------ carga

    fn add_category(&mut self, seen: &mut HashSet<String>, kind: Kind, id: &str, name: &str) {
        if seen.insert(id.to_string()) {
            let order = self.store.cats[kind as usize].len() as u32;
            let locked = self.user.locked_categories.iter().any(|l| l == id);
            self.store.cats[kind as usize].push(Category {
                id: id.to_string(),
                name: name.to_string(),
                kind: kind.category_kind(),
                order,
                hidden: false,
                locked,
            });
        }
    }

    /// Carrega uma playlist M3U (substitui os itens anteriores da fonte).
    pub fn load_m3u(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.load_m3u_chunked(source_id, bytes, base, M3U_CHUNK)
    }

    pub fn load_m3u_chunked(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        base: Option<&str>,
        chunk: usize,
    ) -> Result<Value, String> {
        self.load_m3u_begin(source_id, base, chunk)?;
        self.load_m3u_push(bytes)?;
        self.load_m3u_end()
    }

    /// Carrega uma playlist guardada no formato dos blobs (`blob.rs`: gzip com cabeçalho, gzip
    /// puro ou texto antigo), descomprimindo em fluxo: o texto inteiro nunca existe na memória.
    pub fn load_m3u_packed(
        &mut self,
        source_id: &str,
        packed: &[u8],
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.load_m3u_begin(source_id, base, M3U_CHUNK)?;
        let r = crate::blob::unpack_stream(packed, |c| self.load_m3u_push(c));
        match r {
            Ok(()) => self.load_m3u_end(),
            Err(e) => {
                self.loading = None;
                Err(e)
            }
        }
    }

    /// Descarta uma geração temporária após falha de rede ou armazenamento.
    pub fn abort_source_staging(&mut self) {
        self.loading = None;
        self.xtream_staging = None;
        self.source_diff = None;
    }

    /// Começa uma carga em fluxo: `load_m3u_push` com os pedaços do texto e `load_m3u_end`.
    pub fn load_m3u_begin(
        &mut self,
        source_id: &str,
        base: Option<&str>,
        chunk: usize,
    ) -> Result<(), String> {
        let base_url = match base.filter(|b| !b.is_empty()) {
            Some(b) => Some(Url::parse(b).map_err(|e| format!("base_url inválida: {e}"))?),
            None => None,
        };
        let seen = HashSet::new();
        self.loading = Some(M3uLoad {
            source_id: source_id.to_string(),
            staging: Store::default(),
            fatal: false,
            trusted: false,
            shrink_pending: false,
            trailing_orphan: false,
            invalid_entries: 0,
            prepared: false,
            incremental_ready: false,
            incremental_index_done: false,
            cache_sorted: false,
            base: base_url,
            chunk: chunk.max(64),
            carry: Vec::new(),
            first: true,
            seen,
            n_live: 0,
            n_vod: 0,
            n_eps: 0,
            warnings: 0,
            series_slots: HashMap::new(),
            header: Default::default(),
            epg_urls: Vec::new(),
            eps: EpBlock::new(),
        });
        Ok(())
    }

    /// O cache já foi aceito anteriormente; ignora política de qualidade e encolhimento.
    pub fn trust_current_m3u(&mut self) -> Result<(), String> {
        let st = self.loading.as_mut().ok_or("carga M3U não iniciada")?;
        st.trusted = true;
        Ok(())
    }

    pub fn load_m3u_packed_cache(
        &mut self,
        id: &str,
        packed: &[u8],
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.load_m3u_begin(id, base, M3U_CHUNK)?;
        self.trust_current_m3u()?;
        match crate::blob::unpack_stream(packed, |c| self.load_m3u_push(c)) {
            Ok(()) => self.load_m3u_end(),
            Err(e) => {
                self.loading = None;
                Err(e)
            }
        }
    }

    /// Páginas pequenas do catálogo já analisado; o chamador valida o epoch entre páginas.
    pub fn parsed_cache_epoch(&self) -> u64 {
        self.store.epoch
    }

    pub fn parsed_cache_page(
        &self,
        source: &str,
        kind: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let limit = limit.clamp(1, 256);
        match kind {
            "live" => {
                let end = offset.saturating_add(limit).min(self.store.live.len());
                let rows: Vec<_> = self
                    .store
                    .live
                    .get(offset..end)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|x| x.source_id == source)
                    .map(|x| {
                        let mut x = x.clone();
                        if self.store.is_auto_numbered(&x.id) {
                            x.number = None;
                        }
                        x
                    })
                    .collect();
                Ok(json!({"next": end, "done": end >= self.store.live.len(), "rows": rows}))
            }
            "vod" => {
                let end = offset.saturating_add(limit).min(self.store.vod.len());
                let rows: Vec<_> = self
                    .store
                    .vod
                    .get(offset..end)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|x| x.source_id == source)
                    .collect();
                Ok(json!({"next": end, "done": end >= self.store.vod.len(), "rows": rows}))
            }
            "series" => {
                let end = offset.saturating_add(limit).min(self.store.series.len());
                let rows: Vec<_> = self
                    .store
                    .series
                    .get(offset..end)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|x| x.source_id == source)
                    .collect();
                Ok(json!({"next": end, "done": end >= self.store.series.len(), "rows": rows}))
            }
            "episodes" => {
                let eps = self.store.m3u_eps.get(source);
                let len = eps.map_or(0, EpBlock::len);
                let end = offset.saturating_add(limit).min(len);
                let rows = eps.map_or_else(Vec::new, |e| e.cache_page(offset, limit));
                Ok(json!({"next": end, "done": end >= len, "rows": rows}))
            }
            "metadata" => Ok(json!({"cats": self.store.cats})),
            "meta_live" | "meta_vod" | "meta_series" => {
                let kind = match kind { "meta_live" => 0, "meta_vod" => 1, _ => 2 };
                let cats = &self.store.cats[kind];
                let end = offset.saturating_add(limit).min(cats.len());
                Ok(json!({"next": end, "done": end >= cats.len(), "rows": cats.get(offset..end).unwrap_or(&[])}))
            }
            _ => Err("tipo de cache inválido".into()),
        }
    }

    /// Restaura páginas já analisadas na mesma área temporária usada pelo parser.
    pub fn parsed_cache_begin(&mut self, source: &str) -> Result<(), String> {
        self.load_m3u_begin(source, None, M3U_CHUNK)?;
        self.trust_current_m3u()?;
        self.loading.as_mut().ok_or("cache não iniciado")?.cache_sorted = true;
        Ok(())
    }
    pub fn parsed_cache_push(&mut self, kind: &str, json: &str) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct Rows<T> {
            rows: Vec<T>,
        }
        #[derive(Deserialize)]
        struct Metadata {
            cats: [Vec<Category>; 3],
        }
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        let count = match kind {
            "live" => {
                let rows: Vec<Channel> = serde_json::from_str::<Rows<Channel>>(json)
                    .map_err(|e| e.to_string())?
                    .rows;
                if rows.iter().any(|x| x.source_id != st.source_id) {
                    return Err("fonte inválida".into());
                }
                let n = rows.len();
                st.n_live += n;
                st.staging.live.extend(rows);
                n
            }
            "vod" => {
                let rows: Vec<Vod> = serde_json::from_str::<Rows<Vod>>(json)
                    .map_err(|e| e.to_string())?
                    .rows;
                if rows.iter().any(|x| x.source_id != st.source_id) {
                    return Err("fonte inválida".into());
                }
                let n = rows.len();
                st.n_vod += n;
                st.staging.vod.extend(rows);
                n
            }
            "series" => {
                let rows: Vec<Series> = serde_json::from_str::<Rows<Series>>(json)
                    .map_err(|e| e.to_string())?
                    .rows;
                if rows.iter().any(|x| x.source_id != st.source_id) {
                    return Err("fonte inválida".into());
                }
                let n = rows.len();
                st.staging.series.extend(rows);
                n
            }
            "episodes" => {
                let rows: Vec<Episode> = serde_json::from_str::<Rows<Episode>>(json)
                    .map_err(|e| e.to_string())?
                    .rows;
                let prefix = format!("{}:", st.source_id);
                if rows.iter().any(|x| !x.series_id.starts_with(&prefix)) {
                    return Err("fonte inválida".into());
                }
                let n = rows.len();
                for ep in rows {
                    let slot = st.eps.series_slot(&ep.series_id);
                    st.eps.push(slot, ep.season, ep.number, &ep.title, &ep.url);
                    st.n_eps += 1;
                }
                n
            }
            "metadata" => {
                st.staging.cats = serde_json::from_str::<Metadata>(json)
                    .map_err(|e| e.to_string())?
                    .cats;
                0
            }
            "meta_live" | "meta_vod" | "meta_series" => {
                let kind = match kind { "meta_live" => 0, "meta_vod" => 1, _ => 2 };
                let rows = serde_json::from_str::<Rows<Category>>(json).map_err(|e| e.to_string())?.rows;
                if rows.iter().any(|c| c.kind != [iptv_core::model::CategoryKind::Live, iptv_core::model::CategoryKind::Vod, iptv_core::model::CategoryKind::Series][kind]) {
                    return Err("categoria inválida".into());
                }
                let count = rows.len();
                st.staging.cats[kind].extend(rows);
                count
            }
            _ => return Err("tipo de cache inválido".into()),
        };
        Ok(count)
    }
    /// Só troca o armazenamento inteiro quando não há outra fonte publicada.
    pub fn parsed_cache_index_begin(&mut self) -> Result<bool, String> {
        if !self.store.live.is_empty()
            || !self.store.vod.is_empty()
            || !self.store.series.is_empty()
            || !self.store.accounts.is_empty()
            || !self.store.episodes.is_empty()
            || !self.store.m3u_eps.is_empty()
        {
            return Ok(false);
        }
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        st.staging.epoch = self.store.epoch;
        st.staging.begin_incremental_index();
        Ok(true)
    }

    pub fn parsed_cache_index_step(&mut self, budget: usize) -> Result<bool, String> {
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        if !st.incremental_index_done {
            if !st.staging.incremental_index_step(budget)? {
                return Ok(false);
            }
            st.incremental_index_done = true;
        }
        if st.cache_sorted {
            st.eps.finish_cached();
        } else if !st.eps.finish_step(budget) {
            return Ok(false);
        }
        let eps = std::mem::take(&mut st.eps);
        if !eps.is_empty() {
            st.staging.m3u_eps.insert(st.source_id.clone(), eps);
        }
        st.incremental_ready = true;
        Ok(true)
    }

    pub fn parsed_cache_commit_indexed(&mut self) -> Result<Value, String> {
        let st = self.loading.take().ok_or("cache não iniciado")?;
        if !st.incremental_ready {
            self.loading = Some(st);
            return Err("índice incompleto".into());
        }
        if !self.store.live.is_empty()
            || !self.store.vod.is_empty()
            || !self.store.series.is_empty()
            || !self.store.accounts.is_empty()
            || !self.store.episodes.is_empty()
            || !self.store.m3u_eps.is_empty()
            || st.staging.epoch != self.store.epoch.saturating_add(1)
        {
            self.loading = Some(st);
            return Err("catálogo alterado durante restauração".into());
        }
        let result = json!({"live": st.n_live, "vod": st.n_vod, "series": st.series_slots.len(), "episodes": st.n_eps, "warnings": st.warnings, "epg_urls": st.epg_urls});
        self.store = st.staging;
        Ok(result)
    }

    pub fn parsed_cache_commit(&mut self) -> Result<Value, String> {
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        st.prepared = true;
        self.load_m3u_commit()
    }

    /// Confirma uma redução já detectada, sem desativar validação de conteúdo.
    pub fn accept_m3u_shrink(&mut self) -> Result<(), String> {
        let st = self.loading.as_mut().ok_or("carga M3U não iniciada")?;
        if !st.shrink_pending {
            return Err("nenhuma redução pendente".into());
        }
        st.shrink_pending = false;
        st.prepared = true;
        Ok(())
    }

    /// Entrega mais texto da playlist. Só os blocos completos (cortados antes de um `#EXTINF`)
    /// são analisados; o resto espera o próximo pedaço, então o pico de memória é um bloco.
    pub fn load_m3u_push(&mut self, data: &[u8]) -> Result<(), String> {
        let mut st = self.loading.take().ok_or("carga M3U não iniciada")?;
        if st.prepared {
            self.loading = Some(st);
            return Err("carga já preparada".into());
        }
        for piece in data.chunks(st.chunk) {
            st.carry.extend_from_slice(piece);
            if st.carry.len() >= st.chunk {
                self.m3u_flush(&mut st, false);
            }
        }
        self.loading = Some(st);
        Ok(())
    }

    /// Termina a carga: ordena os episódios, reconstrói os índices e devolve o resumo.
    pub fn load_m3u_end(&mut self) -> Result<Value, String> {
        self.load_m3u_prepare()?;
        self.load_m3u_commit()
    }

    /// Finaliza e valida, mantendo a geração antiga visível até o commit.
    pub fn load_m3u_prepare(&mut self) -> Result<(), String> {
        let mut st = self.loading.take().ok_or("carga M3U não iniciada")?;
        self.m3u_flush(&mut st, true);
        let n_new = st.n_live + st.n_vod + st.series_slots.len();
        let n_old = self
            .store
            .live
            .iter()
            .filter(|v| v.source_id == st.source_id)
            .count()
            + self
                .store
                .vod
                .iter()
                .filter(|v| v.source_id == st.source_id)
                .count()
            + self
                .store
                .series
                .iter()
                .filter(|v| v.source_id == st.source_id)
                .count();
        let valid = st.n_live + st.n_vod + st.n_eps;
        let too_many_invalid =
            st.invalid_entries.saturating_mul(5) > valid.saturating_add(st.invalid_entries);
        if !st.trusted {
            if st.fatal {
                return Err("source_invalid".into());
            }
            if st.trailing_orphan {
                return Err("source_truncated".into());
            }
            if too_many_invalid {
                return Err("source_invalid_ratio".into());
            }
            if n_new == 0 {
                return Err("source_empty".into());
            }
        }
        if !st.trusted && n_new.saturating_mul(2) < n_old {
            st.shrink_pending = true;
            self.loading = Some(st);
            return Err(format!("source_shrunk:{n_old}:{n_new}"));
        }
        st.prepared = true;
        self.loading = Some(st);
        Ok(())
    }

    /// Publica uma geração previamente validada.
    pub fn load_m3u_commit(&mut self) -> Result<Value, String> {
        let mut st = self.loading.take().ok_or("carga M3U não preparada")?;
        if !st.prepared {
            self.loading = Some(st);
            return Err("carga M3U não preparada".into());
        }
        self.store.drop_items(&st.source_id);
        self.store.live.append(&mut st.staging.live);
        self.store.vod.append(&mut st.staging.vod);
        self.store.series.append(&mut st.staging.series);
        for kind in 0..3 {
            let known: HashSet<_> = self.store.cats[kind].iter().map(|c| c.id.clone()).collect();
            self.store.cats[kind].extend(
                st.staging.cats[kind]
                    .drain(..)
                    .filter(|c| !known.contains(&c.id)),
            );
        }
        let mut eps = std::mem::take(&mut st.eps);
        eps.finish();
        let n_series = st.series_slots.len();
        if !eps.is_empty() {
            self.store.m3u_eps.insert(st.source_id.clone(), eps);
        }
        self.store.reindex();
        self.store.prepare_search();
        Ok(json!({
            "live": st.n_live, "vod": st.n_vod, "series": n_series, "episodes": st.n_eps,
            "warnings": st.warnings, "epg_urls": st.epg_urls
        }))
    }

    /// Analisa o que está no `carry` (tudo, se `last`; senão até o último `\n#EXTINF`).
    fn m3u_flush(&mut self, st: &mut M3uLoad, last: bool) {
        const MARK: &[u8] = b"\n#EXTINF";
        let cut = if last {
            st.carry.len()
        } else {
            match st.carry.windows(MARK.len()).rposition(|w| w == MARK) {
                Some(p) if p > 0 => p + 1,
                // sem `#EXTINF` (lista só de URLs): corta na última linha quando já passou do dobro
                _ if st.carry.len() >= st.chunk * 2 => st
                    .carry
                    .iter()
                    .rposition(|b| *b == b'\n')
                    .map_or(0, |p| p + 1),
                _ => 0,
            }
        };
        if cut == 0 {
            return;
        }
        let pl = {
            let part = &st.carry[..cut];
            if st.first && m3u::invalid_payload_prefix(part) {
                st.fatal = true;
            }
            if st.first {
                m3u::parse(part, st.base.as_ref())
            } else {
                let mut buf = Vec::with_capacity(part.len() + 8);
                buf.extend_from_slice(b"#EXTM3U\n");
                buf.extend_from_slice(part);
                m3u::parse(&buf, st.base.as_ref())
            }
        };
        st.carry.drain(..cut);
        if st.first {
            st.first = false;
            st.header = pl.header_attrs.clone();
            st.epg_urls = pl.epg_urls();
        }
        st.trailing_orphan = pl.trailing_orphan;
        st.invalid_entries += pl
            .warnings
            .iter()
            .filter(|w| matches!(w, m3u::Warning::OrphanExtinf(_)))
            .count();
        st.warnings += pl.warnings.len();
        let source_id = st.source_id.clone();
        for e in &pl.entries {
            self.ingest_entry(st, &source_id, e);
        }
    }

    fn ingest_entry(&mut self, st: &mut M3uLoad, source_id: &str, e: &m3u::M3uEntry) {
        let (class, parsed) = classify(&e.url, &e.title);
        let kind = match class {
            EntryClass::Live => Kind::Live,
            EntryClass::Movie => Kind::Vod,
            EntryClass::Episode => Kind::Series,
        };
        let cat_id = e.group.as_deref().filter(|g| !g.is_empty()).map(|g| {
            let id = stable_id(&format!("grp|{}|{g}", kind.name()));
            if st.seen.insert(id.clone()) {
                st.staging.cats[kind as usize].push(Category {
                    id: id.clone(),
                    name: g.to_string(),
                    kind: kind.category_kind(),
                    order: st.staging.cats[kind as usize].len() as u32,
                    hidden: false,
                    locked: self.user.locked_categories.iter().any(|l| l == &id),
                });
            }
            id
        });
        let logo = e.attrs.get("tvg-logo").filter(|s| !s.is_empty()).cloned();
        match class {
            EntryClass::Live => {
                let mut ch = m3u::entry_to_channel(e, source_id, &st.header);
                ch.category_id = cat_id;
                st.staging.live.push(ch);
                st.n_live += 1;
            }
            EntryClass::Movie => {
                st.staging.vod.push(Vod {
                    id: stable_id(&e.url),
                    source_id: source_id.to_string(),
                    title: e.title.clone(),
                    cover: logo,
                    plot: None,
                    year: None,
                    rating: None,
                    duration_secs: None,
                    container: extension_of(&e.url),
                    category_id: cat_id,
                    url: e.url.clone(),
                });
                st.n_vod += 1;
            }
            EntryClass::Episode => {
                let (name, season, number, ep_title) = match parsed {
                    Some(p) => (p.series, p.season, p.number, p.title),
                    None => (e.title.clone(), 1, 0, String::new()),
                };
                let key = iptv_core::episode::series_key(&name);
                let slot = match st.series_slots.get(&key) {
                    Some(s) => *s,
                    None => {
                        let id =
                            format!("{source_id}:m3u-{}", iptv_core::episode::series_hash(&key));
                        st.staging.series.push(Series {
                            id: id.clone(),
                            source_id: source_id.to_string(),
                            title: name.clone(),
                            cover: logo,
                            plot: None,
                            rating: None,
                            category_id: cat_id,
                        });
                        let slot = st.eps.series_slot(&id);
                        st.series_slots.insert(key, slot);
                        slot
                    }
                };
                let number = if number == 0 {
                    st.eps.count_of(slot) + 1
                } else {
                    number
                };
                let title = if ep_title.is_empty() {
                    e.title.as_str()
                } else {
                    ep_title.as_str()
                };
                st.eps.push(slot, season, number, title, &e.url);
                st.n_eps += 1;
            }
        }
    }

    /// Carrega categorias + itens Xtream já baixados pelo JS (`kind`: live|vod|series).
    #[allow(clippy::too_many_arguments)]
    pub fn load_xtream(
        &mut self,
        source_id: &str,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories_json: &str,
        items_json: &str,
    ) -> Result<Value, String> {
        self.load_xtream_fragment(
            source_id,
            base,
            username,
            password,
            kind,
            categories_json,
            items_json,
            false,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn load_xtream_fragment(
        &mut self,
        source_id: &str,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories_json: &str,
        items_json: &str,
        append: bool,
        reindex: bool,
    ) -> Result<Value, String> {
        let kind = Kind::parse(kind).ok_or_else(|| format!("tipo desconhecido: {kind}"))?;
        let cats: Vec<XtCategory> = serde_json::from_str(categories_json)
            .map_err(|e| format!("categorias inválidas: {e}"))?;
        self.store.accounts.insert(
            source_id.to_string(),
            Account {
                base: base.to_string(),
                username: username.to_string(),
                password: password.to_string(),
            },
        );
        if !append {
            match kind {
                Kind::Live => self.store.live.retain(|c| c.source_id != source_id),
                Kind::Vod => self.store.vod.retain(|c| c.source_id != source_id),
                Kind::Series => {
                    self.store.series.retain(|c| c.source_id != source_id);
                    let prefix = format!("{source_id}:");
                    self.store.episodes.retain(|k, _| !k.starts_with(&prefix));
                }
            }
        }
        let mut seen: HashSet<String> = self.store.cats[kind as usize]
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let prefixed = |raw: &str| format!("{source_id}:{raw}");
        for c in &cats {
            if let (Some(id), Some(name)) = (&c.category_id, &c.category_name) {
                self.add_category(&mut seen, kind, &prefixed(id), name);
            }
        }
        let acc = XtreamAccount {
            base,
            username,
            password,
        };
        let remap = |c: Option<String>| c.map(|raw| prefixed(&raw));
        let count = match kind {
            Kind::Live => {
                let items: Vec<XtLiveStream> = serde_json::from_str(items_json)
                    .map_err(|e| format!("streams inválidos: {e}"))?;
                for it in &items {
                    if let Some(mut ch) = it.to_channel(source_id, &acc) {
                        ch.category_id = remap(ch.category_id.take());
                        self.store.live.push(ch);
                    }
                }
                items.len()
            }
            Kind::Vod => {
                let items: Vec<XtVod> = serde_json::from_str(items_json)
                    .map_err(|e| format!("filmes inválidos: {e}"))?;
                for it in &items {
                    if let Some(mut v) = it.to_vod(source_id, &acc) {
                        v.category_id = remap(v.category_id.take());
                        self.store.vod.push(v);
                    }
                }
                items.len()
            }
            Kind::Series => {
                let items: Vec<XtSeries> = serde_json::from_str(items_json)
                    .map_err(|e| format!("séries inválidas: {e}"))?;
                for it in &items {
                    let Some(id) = it.series_id else { continue };
                    self.store.series.push(Series {
                        id: format!("{source_id}:{id}"),
                        source_id: source_id.to_string(),
                        title: it.name.clone().unwrap_or_default(),
                        cover: it.cover.clone(),
                        plot: it.plot.clone(),
                        rating: it.rating,
                        category_id: remap(it.category_id.clone()),
                    });
                }
                items.len()
            }
        };
        if reindex {
            self.store.reindex();
        }
        Ok(json!({ "kind": kind.name(), "items": count }))
    }

    /// Inicia a comparação depois que o staging da fonte foi validado.
    pub fn source_diff_begin(&mut self) -> Result<(), String> {
        let source_id = if let Some(st) = &self.loading {
            if !st.prepared {
                return Err("carga M3U não preparada".into());
            }
            st.source_id.clone()
        } else if let Some((id, _, _, _)) = &self.xtream_staging {
            self.xtream_stage_validate()?;
            id.clone()
        } else {
            return Err("fonte sem staging".into());
        };
        self.source_diff = Some(SourceDiffJob {
            source_id,
            phase: 0,
            kind: 0,
            pos: 0,
            old: std::array::from_fn(|_| (0..256).map(|_| HashSet::new()).collect()),
            new: std::array::from_fn(|_| (0..256).map(|_| HashSet::new()).collect()),
            added: std::array::from_fn(|_| Vec::new()),
            removed: [0; 3],
            previous: 0,
        });
        Ok(())
    }

    /// Limita o número de itens processados por chamada.
    pub fn source_diff_step(&mut self, budget: usize) -> Result<bool, String> {
        let stage = if let Some(st) = &self.loading {
            &st.staging
        } else if let Some((_, engine, _, _)) = &self.xtream_staging {
            &engine.store
        } else {
            return Err("fonte sem staging".into());
        };
        let job = self.source_diff.as_mut().ok_or("comparação não iniciada")?;
        for _ in 0..budget.max(1) {
            if job.phase == 4 {
                return Ok(true);
            }
            let store = if job.phase == 1 || job.phase == 3 {
                stage
            } else {
                &self.store
            };
            if let Some((source_id, id)) = indexed_source_item(store, job.kind, job.pos) {
                job.pos += 1;
                if source_id != job.source_id {
                    continue;
                }
                let k = job.kind;
                let shard = diff_shard(id);
                match job.phase {
                    0 => {
                        if job.old[k][shard].insert(id.to_owned()) {
                            job.previous += 1;
                        }
                    }
                    1 => {
                        if job.new[k][shard].insert(id.to_owned())
                            && !job.old[k][shard].contains(id)
                        {
                            job.added[k].push(id.to_owned());
                        }
                    }
                    2 => {
                        if job.old[k][shard].remove(id) && !job.new[k][shard].contains(id) {
                            job.removed[k] += 1;
                        }
                    }
                    _ => {
                        job.new[k][shard].remove(id);
                    }
                }
            } else {
                job.pos = 0;
                job.kind += 1;
                if job.kind == 3 {
                    job.kind = 0;
                    job.phase += 1;
                }
            }
        }
        Ok(job.phase == 4)
    }

    pub fn source_diff_counts(&self) -> Result<Value, String> {
        let job = self
            .source_diff
            .as_ref()
            .filter(|job| job.phase == 4)
            .ok_or("comparação incompleta")?;
        Ok(
            json!({ "added": job.added.each_ref().map(Vec::len), "removed": job.removed, "previous": job.previous }),
        )
    }

    pub fn source_diff_added_page(
        &self,
        kind: usize,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let job = self
            .source_diff
            .as_ref()
            .filter(|job| job.phase == 4)
            .ok_or("comparação incompleta")?;
        let ids = job.added.get(kind).ok_or("tipo desconhecido")?;
        let start = offset.min(ids.len());
        let end = start.saturating_add(limit).min(ids.len());
        Ok(json!(&ids[start..end]))
    }

    pub fn source_diff_clear_step(&mut self, budget: usize) -> bool {
        let Some(job) = self.source_diff.as_mut() else {
            return true;
        };
        for _ in 0..budget.max(1) {
            if let Some(ids) = job.added.iter_mut().find(|ids| !ids.is_empty()) {
                ids.pop();
            } else {
                self.source_diff = None;
                return true;
            }
        }
        false
    }

    pub fn source_diff_clear(&mut self) {
        self.source_diff = None;
    }

    pub fn source_diff_result(&mut self) -> Result<Value, String> {
        if self.source_diff.as_ref().is_none_or(|job| job.phase != 4) {
            return Err("comparação incompleta".into());
        }
        let job = self.source_diff.take().ok_or("comparação não iniciada")?;
        Ok(json!({ "added": job.added, "removed": job.removed }))
    }

    /// Prepara as três partes Xtream sem tocar no catálogo visível.
    pub fn xtream_stage_begin(&mut self, source_id: &str) {
        self.xtream_bypass_shrink = false;
        self.xtream_partial = None;
        self.xtream_staging = Some((source_id.to_owned(), Box::new(Engine::new()), 0, false));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xtream_stage_part(
        &mut self,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories: &str,
        items: &str,
    ) -> Result<Value, String> {
        let (id, stage, parts, failed) = self
            .xtream_staging
            .as_mut()
            .ok_or("staging Xtream não iniciado")?;
        let bit = match kind {
            "live" => 1,
            "vod" => 2,
            "series" => 4,
            _ => 0,
        };
        if bit == 0 || (*parts & bit) != 0 || *failed {
            *failed = true;
            return Err("parte Xtream inválida ou duplicada".into());
        }
        let result = stage.load_xtream(id, base, username, password, kind, categories, items);
        if result.is_ok() {
            *parts |= bit;
        } else {
            *failed = true;
        }
        result
    }

    /// Recebe um trecho JSON de uma parte Xtream; apenas a última página conclui a parte.
    #[allow(clippy::too_many_arguments)]
    pub fn xtream_stage_chunk(
        &mut self,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories: &str,
        items: &str,
        last: bool,
    ) -> Result<Value, String> {
        let bit = match kind {
            "live" => 1,
            "vod" => 2,
            "series" => 4,
            _ => 0,
        };
        let first = self.xtream_partial.is_none();
        let (id, stage, parts, failed) = self
            .xtream_staging
            .as_mut()
            .ok_or("staging Xtream não iniciado")?;
        if bit == 0
            || *failed
            || (*parts & bit) != 0
            || self.xtream_partial.as_deref().is_some_and(|x| x != kind)
        {
            *failed = true;
            return Err("parte Xtream inválida ou duplicada".into());
        }
        let result = stage.load_xtream_fragment(
            id, base, username, password, kind, categories, items, !first, false,
        );
        if result.is_err() {
            *failed = true;
            return result;
        }
        if last {
            *parts |= bit;
            self.xtream_partial = None;
        } else {
            self.xtream_partial = Some(kind.to_owned());
        }
        result
    }

    pub fn xtream_stage_validate(&self) -> Result<(), String> {
        let (id, stage, parts, failed) = self
            .xtream_staging
            .as_ref()
            .ok_or("staging Xtream não iniciado")?;
        if *failed || *parts != 7 {
            return Err("staging Xtream incompleto".into());
        }
        let n = stage.store.live.len() + stage.store.vod.len() + stage.store.series.len();
        let old = self
            .store
            .live
            .iter()
            .filter(|x| x.source_id == *id)
            .count()
            + self.store.vod.iter().filter(|x| x.source_id == *id).count()
            + self
                .store
                .series
                .iter()
                .filter(|x| x.source_id == *id)
                .count();
        if !self.xtream_bypass_shrink && n == 0 {
            return Err("source_empty".into());
        }
        if !self.xtream_bypass_shrink && n.saturating_mul(2) < old {
            return Err(format!("source_shrunk:{old}:{n}"));
        }
        Ok(())
    }

    pub fn xtream_trust_cache(&mut self) {
        self.xtream_bypass_shrink = true;
    }

    pub fn xtream_accept_shrink(&mut self) -> Result<(), String> {
        let err = self
            .xtream_stage_validate()
            .err()
            .ok_or("nenhuma redução pendente")?;
        if !err.starts_with("source_shrunk:") {
            return Err(err);
        }
        self.xtream_bypass_shrink = true;
        Ok(())
    }

    pub fn xtream_stage_commit(&mut self) -> Result<(), String> {
        self.xtream_stage_validate()?;
        let (id, mut stage, _, _) = self
            .xtream_staging
            .take()
            .ok_or("staging Xtream não iniciado")?;
        self.store.drop_items(&id);
        self.store.live.append(&mut stage.store.live);
        self.store.vod.append(&mut stage.store.vod);
        self.store.series.append(&mut stage.store.series);
        for k in 0..3 {
            let known: HashSet<_> = self.store.cats[k].iter().map(|c| c.id.clone()).collect();
            self.store.cats[k].extend(
                stage.store.cats[k]
                    .drain(..)
                    .filter(|c| !known.contains(&c.id)),
            );
        }
        if let Some(acc) = stage.store.accounts.remove(&id) {
            self.store.accounts.insert(id, acc);
        }
        self.store.reindex();
        self.store.prepare_search();
        Ok(())
    }

    /// Episódios de uma série (resposta de `get_series_info`).
    pub fn load_series_info(&mut self, series_id: &str, info_json: &str) -> Result<usize, String> {
        let (_, pos) = *self
            .store
            .by_id
            .get(series_id)
            .filter(|(k, _)| *k == Kind::Series)
            .ok_or("série desconhecida")?;
        let source_id = self.store.series[pos as usize].source_id.clone();
        let a = self
            .store
            .accounts
            .get(&source_id)
            .ok_or("fonte sem conta Xtream")?
            .clone();
        let info: XtSeriesInfo =
            serde_json::from_str(info_json).map_err(|e| format!("info inválida: {e}"))?;
        let acc = XtreamAccount {
            base: &a.base,
            username: &a.username,
            password: &a.password,
        };
        let mut eps = info.to_episodes(series_id, &acc);
        for e in &mut eps {
            e.id = format!("ep:{series_id}:{}", e.id);
        }
        let n = eps.len();
        if let Some(i) = info.info.as_ref() {
            let s = &mut self.store.series[pos as usize];
            if s.plot.is_none() {
                s.plot = i.plot.clone();
            }
        }
        self.store.episodes.insert(series_id.to_string(), eps);
        Ok(n)
    }

    /// URL da API `player_api.php` (a casca só faz o GET e devolve o JSON).
    pub fn xtream_api_url(
        base: &str,
        username: &str,
        password: &str,
        action: Option<&str>,
        extra: &[(String, String)],
    ) -> Result<String, String> {
        let mut u = Url::parse(base.trim()).map_err(|e| format!("base inválida: {e}"))?;
        u.path_segments_mut()
            .map_err(|_| "base inválida".to_string())?
            .pop_if_empty()
            .push("player_api.php");
        {
            let mut q = u.query_pairs_mut();
            q.clear().append_pair("username", username);
            q.append_pair("password", password);
            if let Some(a) = action.filter(|a| !a.is_empty()) {
                q.append_pair("action", a);
            }
            for (k, v) in extra {
                q.append_pair(k, v);
            }
        }
        Ok(u.to_string())
    }

    pub fn remove_source_items(&mut self, source_id: &str) {
        self.store.remove_source(source_id);
        self.guide.bindings.retain(|k, _| !k.starts_with(source_id));
    }

    // ---------------------------------------------------------------- catálogo

    fn locked(&self, kind: Kind, pos: u32) -> bool {
        if self.unlocked || self.user.locked_categories.is_empty() {
            return false;
        }
        self.store
            .category_of(kind, pos)
            .is_some_and(|c| self.user.locked_categories.iter().any(|l| l == c))
    }

    fn is_fav(&self, id: &str) -> bool {
        self.user.favorites.iter().any(|f| f == id)
    }

    /// Prévia limitada da primeira página enquanto a fonte ainda é validada.
    fn preview_store(&self) -> Option<&Store> {
        if !self.store.live.is_empty() || !self.store.vod.is_empty() || !self.store.series.is_empty() {
            return None;
        }
        let load = self.loading.as_ref()?;
        load.cache_sorted.then_some(&load.staging)
    }

    fn preview_pos(&self, id: &str) -> Option<(Kind, u32)> {
        let store = self.preview_store()?;
        if let Some(pos) = store.live.iter().take(64).position(|item| item.id == id) {
            return Some((Kind::Live, pos as u32));
        }
        if let Some(pos) = store.vod.iter().take(64).position(|item| item.id == id) {
            return Some((Kind::Vod, pos as u32));
        }
        store.series.iter().take(64).position(|item| item.id == id).map(|pos| (Kind::Series, pos as u32))
    }

    fn preview_vod_pos(&self, id: &str) -> Option<u32> {
        self.preview_store()?.vod.iter().take(64).position(|item| item.id == id).map(|p| p as u32)
    }

    /// Resumo compacto de um item (usado em páginas, busca, favoritos e "continuar").
    fn summary(&self, kind: Kind, pos: u32) -> Value {
        self.summary_from(&self.store, kind, pos)
    }

    fn summary_from(&self, store: &Store, kind: Kind, pos: u32) -> Value {
        let p = pos as usize;
        let (id, mut v) = match kind {
            Kind::Live => {
                let c = &store.live[p];
                (
                    c.id.clone(),
                    json!({
                        "id": c.id, "kind": "live", "name": c.name, "n": c.number,
                        "logo": c.logo, "cat": c.category_id, "tvg": c.tvg_id,
                        "catchup": c.catchup.as_ref().map_or(0, |x| x.days),
                    }),
                )
            }
            Kind::Vod => {
                let c = &store.vod[p];
                (
                    c.id.clone(),
                    json!({
                        "id": c.id, "kind": "vod", "name": c.title, "cover": c.cover,
                        "year": c.year, "rating": c.rating, "cat": c.category_id,
                        "plot": c.plot, "dur": c.duration_secs,
                    }),
                )
            }
            Kind::Series => {
                let c = &store.series[p];
                (
                    c.id.clone(),
                    json!({
                        "id": c.id, "kind": "series", "name": c.title, "cover": c.cover,
                        "rating": c.rating, "cat": c.category_id, "plot": c.plot,
                    }),
                )
            }
        };
        v["fav"] = json!(self.is_fav(&id));
        if kind != Kind::Live {
            if let Some(r) = self.ratings.lookup(kind, store, pos) {
                v["imdb"] = json!({"r": f64::from(r.rating10) / 10.0, "v": r.votes, "id": r.id});
            } else if self.ratings.pending(kind, store, pos) {
                v["imdb_pending"] = json!(true);
            }
        }
        if let Some(pr) = self.user.progress.get(&id) {
            v["pos"] = json!(pr.pos);
            if kind != Kind::Live && pr.dur > 0 {
                v["dur"] = json!(pr.dur);
            }
        }
        v
    }

    pub fn counts(&self) -> Value {
        json!({
            "live": self.preview_store().map_or(self.store.live.len(), |store| store.live.len().min(64)),
            "vod": self.preview_store().map_or(self.store.vod.len(), |store| store.vod.len().min(64)),
            "series": self.preview_store().map_or(self.store.series.len(), |store| store.series.len().min(64)),
            "epg_channels": self.guide.total_epg_channels(),
            "epg_matched": self.guide.bindings.len(),
        })
    }

    pub fn categories(&self, kind: &str) -> Result<Value, String> {
        let k = Kind::parse(kind).ok_or("tipo desconhecido")?;
        if let Some(store) = self.preview_store() {
                let mut counts = HashMap::<&str, usize>::new();
                for pos in 0..store.len(k).min(64) {
                    if let Some(id) = store.category_of(k, pos as u32) { *counts.entry(id).or_default() += 1; }
                }
                let out: Vec<Value> = store.cats[k as usize].iter().filter(|c| !c.hidden).map(|c| {
                    json!({"id": c.id, "name": c.name, "count": counts.get(c.id.as_str()).copied().unwrap_or(0),
                        "locked": self.user.locked_categories.iter().any(|id| id == &c.id)})
                }).collect();
                return Ok(Value::Array(out));
        }
        let out: Vec<Value> = self.store.cats[k as usize]
            .iter()
            .filter(|c| !c.hidden)
            .map(|c| {
                let count = self.store.by_cat[k as usize].get(&c.id).map_or(0, Vec::len);
                json!({
                    "id": c.id, "name": c.name, "count": count,
                    "locked": self.user.locked_categories.iter().any(|l| l == &c.id),
                })
            })
            .collect();
        Ok(Value::Array(out))
    }

    /// Página de itens. `category`: "" = todos, `__fav` = favoritos, ou id da categoria.
    pub fn items_page(
        &self,
        kind: &str,
        category: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        self.items_page_sorted(kind, category, offset, limit, "", 0)
    }

    /// Como `items_page`, com ordem (`""` = do provedor, `"rating"` = maior nota do IMDb
    /// primeiro, sem nota por último) e nota mínima x10 (0 = sem filtro).
    pub fn items_page_sorted(
        &self,
        kind: &str,
        category: &str,
        offset: usize,
        limit: usize,
        sort: &str,
        min_rating10: u32,
    ) -> Result<Value, String> {
        let k = Kind::parse(kind).ok_or("tipo desconhecido")?;
        if let Some(store) = self.preview_store() {
                if !self.unlocked && !category.is_empty() && self.user.locked_categories.iter().any(|id| id == category) {
                    return Ok(json!({"total": 0, "items": [], "locked": true}));
                }
                let mut positions: Vec<u32> = (0..store.len(k).min(64) as u32)
                    .filter(|p| {
                        let id = match k { Kind::Live => &store.live[*p as usize].id, Kind::Vod => &store.vod[*p as usize].id, Kind::Series => &store.series[*p as usize].id };
                        let cat = store.category_of(k, *p);
                        let visible = self.unlocked || !cat.is_some_and(|id| self.user.locked_categories.iter().any(|locked| locked == id));
                        let matches = category.is_empty() || (category == FAVORITES && self.is_fav(id)) || cat == Some(category);
                        visible && matches && (k == Kind::Live || min_rating10 == 0 || self.ratings.lookup(k, store, *p).is_some_and(|r| u32::from(r.rating10) >= min_rating10.min(100)))
                    }).collect();
                if sort == "rating" && k != Kind::Live {
                    positions.sort_by_key(|p| std::cmp::Reverse(self.ratings.lookup(k, store, *p).map_or((0, 0), |r| (r.rating10, r.votes))));
                }
                let total = positions.len();
                let items: Vec<_> = positions.into_iter().skip(offset).take(limit.min(500)).map(|p| self.summary_from(store, k, p)).collect();
                return Ok(json!({"total": total, "items": items}));
        }
        let by_rating = sort == "rating" && k != Kind::Live;
        let min10 = if k == Kind::Live {
            0
        } else {
            min_rating10.min(100) as u16
        };
        let limit = limit.min(500);
        let locked_cat = !self.unlocked
            && !category.is_empty()
            && self.user.locked_categories.iter().any(|l| l == category);
        if locked_cat {
            return Ok(json!({"total": 0, "items": [], "locked": true}));
        }
        let fav_positions: Vec<u32>;
        let slice: Option<&[u32]> = if category == FAVORITES {
            fav_positions = self
                .user
                .favorites
                .iter()
                .filter_map(|id| self.store.by_id.get(id))
                .filter(|(kk, _)| *kk == k)
                .map(|(_, p)| *p)
                .collect();
            Some(&fav_positions)
        } else if category.is_empty() {
            None
        } else {
            Some(
                self.store.by_cat[k as usize]
                    .get(category)
                    .map_or(&[][..], Vec::as_slice),
            )
        };
        let all_len = self.store.len(k) as u32;
        let it: Box<dyn Iterator<Item = u32> + '_> = match slice {
            None => Box::new(0..all_len),
            Some(l) => Box::new(l.iter().copied()),
        };
        let check_locks =
            category.is_empty() && !self.unlocked && !self.user.locked_categories.is_empty();
        let ordered: Vec<u32>;
        let it: Box<dyn Iterator<Item = u32> + '_> = if by_rating || min10 > 0 {
            let ranks = self.ratings.ranks(k, &self.store);
            let mut v: Vec<u32> = it
                .filter(|p| min10 == 0 || ranks.get(*p as usize).is_some_and(|r| r.0 >= min10))
                .collect();
            if by_rating {
                // maior nota primeiro, depois mais votos, sem nota por último; estável na ordem original
                v.sort_by(|a, b| {
                    let (ra, rb) = (ranks[*a as usize], ranks[*b as usize]);
                    rb.0.cmp(&ra.0).then(rb.1.cmp(&ra.1))
                });
            }
            ordered = v;
            Box::new(ordered.iter().copied())
        } else {
            it
        };
        let mut total = 0usize;
        let mut items = Vec::new();
        for p in it.filter(|p| !check_locks || !self.locked(k, *p)) {
            if total >= offset && items.len() < limit {
                items.push(self.summary(k, p));
            }
            total += 1;
        }
        Ok(json!({"total": total, "items": items}))
    }

    // ------------------------------------------------------------ notas do IMDb

    /// Trabalho de notas (passagem completa) só para a **fila**: itens do catálogo que ainda não
    /// foram casados nem estão no cache negativo.
    pub fn imdb_job(&self, current_year: i32) -> iptv_ratings::RatingsJob {
        iptv_ratings::RatingsJob::new(self.imdb_queue(), current_year)
    }

    /// Trabalho diferencial: só `title.ratings` para os ids já casados.
    pub fn imdb_ratings_job(&self) -> iptv_ratings::RatingsOnlyJob {
        let ids = self.ratings.known_ids();
        iptv_ratings::RatingsOnlyJob::new(ids.iter().map(String::as_str))
    }

    fn imdb_needed(&self) -> iptv_ratings::NeededSet {
        use iptv_ratings::Kind as RK;
        let mut set = iptv_ratings::NeededSet::new();
        for (kind, rk) in [(Kind::Vod, RK::Movie), (Kind::Series, RK::Series)] {
            let names: HashMap<&str, &str> = self.store.cats[kind as usize]
                .iter()
                .map(|c| (c.id.as_str(), c.name.as_str()))
                .collect();
            let group_of =
                |cat: Option<&str>| cat.and_then(|c| names.get(c).copied()).unwrap_or("");
            match kind {
                Kind::Vod => {
                    for v in &self.store.vod {
                        set.add(rk, &v.title, v.year, group_of(v.category_id.as_deref()));
                    }
                }
                _ => {
                    for s in &self.store.series {
                        set.add(rk, &s.title, None, group_of(s.category_id.as_deref()));
                    }
                }
            }
        }
        set
    }

    fn imdb_queue(&self) -> iptv_ratings::NeededSet {
        let mut n = self.imdb_needed();
        n.retain(|k, key| !self.ratings.is_seen(k.as_char(), key));
        n
    }

    /// Itens à espera de casamento ("sem nota ainda").
    pub fn imdb_queue_count(&self) -> usize {
        self.imdb_queue().len()
    }

    /// Instala o estado guardado (notas + cache negativo).
    pub fn imdb_set_state(&mut self, json: &str) -> Result<usize, String> {
        self.recommendation_revision += 1;
        self.ratings.set_json(json)
    }

    pub fn imdb_state_json(&self) -> String {
        self.ratings.state_json()
    }

    /// Funde o resultado (JSON de `ImdbJob.finish`) no cache; devolve quantas notas novas.
    pub fn imdb_merge(&mut self, result_json: &str) -> Result<usize, String> {
        let res: iptv_ratings::RatingsResult =
            serde_json::from_str(result_json).map_err(|e| format!("resultado inválido: {e}"))?;
        self.recommendation_revision += 1;
        Ok(self.ratings.merge(res))
    }

    /// Aplica a atualização diferencial (JSON `[{imdb_id,rating10,votes}]`); devolve os mudados.
    pub fn imdb_apply_updates(&mut self, json: &str) -> Result<usize, String> {
        let ups: Vec<iptv_ratings::RatingUpdate> =
            serde_json::from_str(json).map_err(|e| format!("atualização inválida: {e}"))?;
        self.recommendation_revision += 1;
        Ok(self.ratings.apply_updates(&ups))
    }

    /// "Refazer casamento": esquece notas e cache negativo.
    pub fn imdb_clear(&mut self) {
        self.recommendation_revision += 1;
        self.ratings.clear_matches();
    }

    // ------------------------------------------------- confirmação pela capa (TMDb)

    /// Itens com capa do TMDb a conferir (JSON `[{k,key,title,year,poster}]`): sem nota, `dica` e
    /// `popular` (com `all`, também `ano`/`único`), ainda não conferidos com esta capa.
    pub fn tmdb_queue_json(&self, all: bool) -> String {
        use iptv_ratings::tmdb::{make_item, needs_check, poster_hash, CONFIDENCE_POSTER};
        use iptv_ratings::{is_skipped_category, Kind as RK, TmdbItem};
        let mut seen: HashSet<(char, String)> = HashSet::new();
        let mut out: Vec<iptv_ratings::tmdb::TmdbItemJson> = Vec::new();
        let mut consider = |rk: RK, item: Option<TmdbItem>, ratings: &Ratings| {
            let Some(it) = item else { return };
            let c = rk.as_char();
            let ph = poster_hash(&it.poster);
            let done = ratings.tmdb_done(c, &it.key, ph);
            if done == Some(true) {
                return;
            }
            let conf = ratings.confidence(c, &it.key);
            let orphan = conf == Some(CONFIDENCE_POSTER);
            if done.is_none() && !orphan && !needs_check(conf, all) {
                return;
            }
            if seen.insert((c, it.key.clone())) {
                out.push((&it).into());
            }
        };
        for (kind, rk) in [(Kind::Vod, RK::Movie), (Kind::Series, RK::Series)] {
            let names: HashMap<&str, &str> = self.store.cats[kind as usize]
                .iter()
                .map(|c| (c.id.as_str(), c.name.as_str()))
                .collect();
            let group_of =
                |cat: Option<&str>| cat.and_then(|c| names.get(c).copied()).unwrap_or("");
            match kind {
                Kind::Vod => {
                    for v in &self.store.vod {
                        if is_skipped_category(group_of(v.category_id.as_deref())) {
                            continue;
                        }
                        let it = v
                            .cover
                            .as_deref()
                            .and_then(|c| make_item(rk, &v.title, v.year, c));
                        consider(rk, it, &self.ratings);
                    }
                }
                _ => {
                    for s in &self.store.series {
                        if is_skipped_category(group_of(s.category_id.as_deref())) {
                            continue;
                        }
                        let it = s
                            .cover
                            .as_deref()
                            .and_then(|c| make_item(rk, &s.title, None, c));
                        consider(rk, it, &self.ratings);
                    }
                }
            }
        }
        serde_json::to_string(&out).unwrap_or_else(|_| "[]".into())
    }

    /// Guarda conferências (JSON `[TmdbRecord]`); devolve quantas.
    pub fn tmdb_merge(&mut self, json: &str) -> Result<usize, String> {
        let recs: Vec<iptv_ratings::TmdbRecord> =
            serde_json::from_str(json).map_err(|e| format!("conferências inválidas: {e}"))?;
        self.recommendation_revision += 1;
        Ok(self.ratings.tmdb_merge(recs))
    }

    /// `imdb_id` confirmados cuja nota é preciso buscar (JSON `["tt..."]`).
    pub fn tmdb_ids_without_rating_json(&self) -> String {
        serde_json::to_string(&self.ratings.tmdb_ids_without_rating())
            .unwrap_or_else(|_| "[]".into())
    }

    /// Aplica as confirmações (`updates` = JSON `[{imdb_id,rating10,votes}]`); devolve o resumo
    /// JSON `{overridden,added,removed,confirmed}`.
    pub fn tmdb_apply(&mut self, updates_json: &str, now: i64) -> Result<String, String> {
        let ups: Vec<iptv_ratings::RatingUpdate> =
            serde_json::from_str(updates_json).map_err(|e| format!("atualização inválida: {e}"))?;
        self.recommendation_revision += 1;
        let (o, a, r, c) = self.ratings.tmdb_apply(&ups, now);
        Ok(json!({"overridden": o, "added": a, "removed": r, "confirmed": c}).to_string())
    }

    /// `{confirmed, checked, unapplied}`.
    pub fn tmdb_counts_json(&self) -> String {
        json!({
            "confirmed": self.ratings.tmdb_confirmed(),
            "checked": self.ratings.tmdb_checked(),
            "unapplied": self.ratings.tmdb_unapplied(),
        })
        .to_string()
    }

    pub fn tmdb_clear(&mut self) {
        self.recommendation_revision += 1;
        self.ratings.tmdb_clear();
    }

    pub fn imdb_rating_count(&self) -> usize {
        self.ratings.len()
    }

    /// Resumo de um item pelo id (qualquer tipo, inclusive episódio).
    pub fn item(&self, id: &str) -> Option<Value> {
        if let (Some(store), Some((kind, pos))) = (self.preview_store(), self.preview_pos(id)) {
            return Some(self.summary_from(store, kind, pos));
        }
        if let Some((k, p)) = self.store.by_id.get(id) {
            return Some(self.summary(*k, *p));
        }
        self.find_episode(id).map(|e| {
            json!({"id": e.id, "kind": "episode", "name": e.title, "season": e.season,
                   "number": e.number, "dur": e.duration_secs, "series": e.series_id})
        })
    }

    fn find_episode(&self, id: &str) -> Option<iptv_core::model::Episode> {
        self.store.find_episode(id)
    }

    /// Constrói o índice de busca agora (a casca chama ao fim das cargas de cache/Xtream).
    pub fn prepare_search(&mut self) {
        self.store.prepare_search();
    }

    pub fn search(&mut self, q: &str, limit: usize) -> Value {
        if let Some(store) = self.preview_store() {
            use iptv_core::search::{SearchIndex, SearchItem};
            let live = store.live.iter().take(64).map(|item| SearchItem {
                id: item.id.clone(), name: item.name.clone(), number: item.number,
            });
            let vod = store.vod.iter().take(64).map(|item| SearchItem {
                id: item.id.clone(), name: item.title.clone(), number: None,
            });
            let series = store.series.iter().take(64).map(|item| SearchItem {
                id: item.id.clone(), name: item.title.clone(), number: None,
            });
            let index = SearchIndex::build(live.chain(vod).chain(series));
            let items: Vec<Value> = index.search(q, limit.min(200) * 2).into_iter().filter_map(|hit| {
                let (kind, pos) = self.preview_pos(&hit.item.id)?;
                if !self.unlocked && store.category_of(kind, pos).is_some_and(|id| self.user.locked_categories.iter().any(|locked| locked == id)) { return None; }
                Some(self.summary_from(store, kind, pos))
            }).take(limit).collect();
            return Value::Array(items);
        }
        let hits: Vec<String> = self
            .store
            .search_index()
            .search(q, limit.min(200) * 2)
            .into_iter()
            .map(|h| h.item.id.clone())
            .collect();
        let mut out = Vec::new();
        for id in hits {
            if let Some((k, p)) = self.store.by_id.get(&id).copied() {
                if self.locked(k, p) {
                    continue;
                }
                out.push(self.summary(k, p));
                if out.len() >= limit {
                    break;
                }
            }
        }
        Value::Array(out)
    }

    pub fn channel_by_number(&self, n: u32) -> Option<Value> {
        if let Some(store) = self.preview_store() {
            let pos = store.live.iter().take(64).position(|item| item.number == Some(n))?;
            return Some(self.summary_from(store, Kind::Live, pos as u32));
        }
        let p = *self.store.by_number.get(&n)?;
        Some(self.summary(Kind::Live, p))
    }

    pub fn vod_info(&self, id: &str) -> Option<Value> {
        if let (Some(store), Some(pos)) = (self.preview_store(), self.preview_vod_pos(id)) {
            let mut result = self.summary_from(store, Kind::Vod, pos);
            result["container"] = json!(store.vod[pos as usize].container);
            return Some(result);
        }
        let (k, p) = *self.store.by_id.get(id)?;
        (k == Kind::Vod).then(|| {
            let v = &self.store.vod[p as usize];
            let mut s = self.summary(Kind::Vod, p);
            s["container"] = json!(v.container);
            s
        })
    }

    pub fn series_info(&self, id: &str) -> Option<Value> {
        if let (Some(store), Some((Kind::Series, pos))) = (self.preview_store(), self.preview_pos(id)) {
            let mut out = self.summary_from(store, Kind::Series, pos);
            out["loaded"] = json!(false);
            return Some(out);
        }
        let (k, p) = *self.store.by_id.get(id)?;
        if k != Kind::Series {
            return None;
        }
        let mut out = self.summary(Kind::Series, p);
        match self.store.episodes_of(id) {
            None => out["loaded"] = json!(false),
            Some(eps) => {
                out["loaded"] = json!(true);
                let mut seasons: Vec<(u32, Vec<Value>)> = Vec::new();
                for e in &eps {
                    let ev = json!({
                        "id": e.id, "kind": "episode", "name": e.title, "number": e.number,
                        "season": e.season, "dur": e.duration_secs,
                        "pos": self.user.progress.get(&e.id).map(|p| p.pos),
                    });
                    match seasons.last_mut().filter(|(s, _)| *s == e.season) {
                        Some((_, l)) => l.push(ev),
                        None => seasons.push((e.season, vec![ev])),
                    }
                }
                out["seasons"] = Value::Array(
                    seasons
                        .into_iter()
                        .map(|(s, l)| json!({"season": s, "episodes": l}))
                        .collect(),
                );
            }
        }
        Some(out)
    }

    // --------------------------------------------------------------------- EPG

    pub fn import_xmltv(
        &mut self,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
    ) -> Result<Value, String> {
        // aceita o blob como guardado (`TNZ` + gzip): o importador detecta o gzip sozinho
        let bytes = if crate::blob::is_packed(bytes) {
            &bytes[4..]
        } else {
            bytes
        };
        let st = self
            .guide
            .import(bytes, &self.store.live, keep_from, keep_to)?;
        Ok(json!({
            "epg_channels": st.epg_channels, "programmes": st.programmes, "kept": st.kept,
            "matched": st.matched, "skipped_invalid": st.skipped_invalid,
        }))
    }

    pub fn epg_import_begin(&mut self, bytes: &[u8], from: i64, to: i64) -> Result<(), String> {
        self.guide_job = Some(GuideJob::new(bytes, from, to)?);
        self.guide_job_epoch = self.store.epoch;
        Ok(())
    }
    pub fn epg_import_step(&mut self, limit: usize) -> Result<bool, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        self.guide_job
            .as_mut()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?
            .step(limit, &self.store.live)
    }
    pub fn epg_import_finish(&mut self) -> Result<Value, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let job = self
            .guide_job
            .take()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?;
        let (guide, st) = job.finish()?;
        self.guide = guide;
        Ok(
            json!({"epg_channels": st.epg_channels, "programmes": st.programmes, "kept": st.kept, "matched": st.matched, "skipped_invalid": st.skipped_invalid}),
        )
    }

    pub fn epg_sources_json(&self) -> String {
        serde_json::to_string(&self.user.epg_sources).unwrap_or_else(|_| "[]".into())
    }

    pub fn epg_pruned_sources_json(&self) -> String {
        serde_json::to_string(&self.guide.pruned_source_ids()).unwrap_or_else(|_| "[]".into())
    }

    pub fn epg_register_auto_sources(&mut self, urls: &[String]) -> String {
        for raw in urls {
            let url = raw.trim();
            if url.is_empty()
                || self.user.epg_dismissed_auto.iter().any(|u| u == url)
                || self.user.epg_sources.iter().any(|s| s.url == url)
            {
                continue;
            }
            let host = Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| "EPG".to_string());
            self.user.epg_sources.push(EpgSourceConfig {
                id: format!("epg:{}", stable_id(url)),
                name: format!("Auto ({host})"),
                url: url.to_string(),
                origin: EpgSourceOrigin::AutoPlaylist,
                enabled: true,
                offset_minutes: 0,
                last_loaded_at: None,
                channel_count: 0,
                programme_count: 0,
                last_error: None,
            });
        }
        self.epg_sources_json()
    }

    pub fn epg_add_source(&mut self, name: &str, url: &str) -> Result<String, String> {
        let url = url.trim();
        let parsed = Url::parse(url).map_err(|_| epg_err::INVALID_URL.to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(epg_err::INVALID_URL.into());
        }
        self.user.epg_dismissed_auto.retain(|u| u != url);
        let id = format!("epg:{}", stable_id(url));
        let display = if name.trim().is_empty() {
            parsed.host_str().unwrap_or("EPG").to_string()
        } else {
            name.trim().to_string()
        };
        if let Some(existing) = self
            .user
            .epg_sources
            .iter_mut()
            .find(|s| s.id == id || s.url == url)
        {
            existing.name = display;
            existing.enabled = true;
            existing.origin = EpgSourceOrigin::Manual;
            existing.last_error = None;
        } else {
            self.user.epg_sources.push(EpgSourceConfig {
                id,
                name: display,
                url: url.to_string(),
                origin: EpgSourceOrigin::Manual,
                enabled: true,
                offset_minutes: 0,
                last_loaded_at: None,
                channel_count: 0,
                programme_count: 0,
                last_error: None,
            });
        }
        Ok(self.epg_sources_json())
    }

    pub fn epg_set_source_enabled(&mut self, id: &str, enabled: bool) -> Result<String, String> {
        let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        src.enabled = enabled;
        Ok(self.epg_sources_json())
    }

    pub fn epg_move_source(&mut self, id: &str, delta: i32) -> Result<String, String> {
        let Some(idx) = self.user.epg_sources.iter().position(|s| s.id == id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        let target = if delta < 0 {
            idx.saturating_sub((-delta) as usize)
        } else {
            (idx + delta as usize).min(self.user.epg_sources.len().saturating_sub(1))
        };
        if target != idx {
            let item = self.user.epg_sources.remove(idx);
            self.user.epg_sources.insert(target, item);
        }
        Ok(self.epg_sources_json())
    }

    pub fn epg_set_source_offset(
        &mut self,
        id: &str,
        offset_minutes: i32,
    ) -> Result<String, String> {
        let clamped = offset_minutes.clamp(-24 * 60, 24 * 60);
        let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        src.offset_minutes = clamped;
        Ok(self.epg_sources_json())
    }

    pub fn epg_remove_source(&mut self, id: &str) -> String {
        if let Some(pos) = self.user.epg_sources.iter().position(|s| s.id == id) {
            let removed = self.user.epg_sources.remove(pos);
            if removed.origin == EpgSourceOrigin::AutoPlaylist
                && !self.user.epg_dismissed_auto.iter().any(|u| u == &removed.url)
            {
                self.user.epg_dismissed_auto.push(removed.url);
            }
        }
        self.guide.clear_source(id);
        self.epg_sources_json()
    }

    pub fn epg_clear_source_cache(&mut self, id: &str) -> String {
        if let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) {
            src.last_loaded_at = None;
            src.channel_count = 0;
            src.programme_count = 0;
            src.last_error = None;
        }
        self.guide.clear_source(id);
        self.epg_sources_json()
    }

    pub fn epg_set_source_error(&mut self, id: &str, error: Option<&str>) -> String {
        if let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) {
            src.last_error = error
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        self.epg_sources_json()
    }

    pub fn epg_import_source_begin(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
        now: i64,
    ) -> Result<(), String> {
        let Some(src) = self.user.epg_sources.iter().find(|s| s.id == source_id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        let job = GuideSourceJob::new(
            source_id.to_string(),
            bytes,
            keep_from,
            keep_to,
            src.offset_minutes,
            now,
        )?;
        self.guide_source_job = Some(job);
        self.guide_job_epoch = self.store.epoch;
        Ok(())
    }

    pub fn epg_import_source_step(&mut self, limit: usize) -> Result<bool, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_source_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        self.guide_source_job
            .as_mut()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?
            .step(limit)
    }

    pub fn epg_import_source_finish(&mut self, now: i64) -> Result<Value, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_source_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let job = self
            .guide_source_job
            .take()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?;
        let (sid, sg, stats) = job.finish();
        if let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == sid) {
            src.last_loaded_at = Some(now);
            src.channel_count = stats.epg_channels as u64;
            src.programme_count = stats.kept;
            src.last_error = None;
        }
        self.guide.set_source_data(sid, sg);
        Ok(json!({
            "epg_channels": stats.epg_channels,
            "programmes": stats.programmes,
            "kept": stats.kept,
            "matched": self.guide.bindings.len(),
            "skipped_invalid": stats.skipped_invalid,
        }))
    }

    pub fn epg_rematch_begin(&mut self, prune_shadowed: bool) -> bool {
        let job = RematchJob::new(
            &self.guide,
            &self.user.epg_sources,
            &self.user.epg_overrides,
            prune_shadowed,
        );
        self.guide_rematch_job = Some(job);
        self.guide_job_epoch = self.store.epoch;
        !self.store.live.is_empty()
    }

    pub fn epg_rematch_step(&mut self, limit: usize) -> Result<bool, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_rematch_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let Some(job) = self.guide_rematch_job.as_mut() else {
            return Ok(false);
        };
        Ok(job.step(limit, &self.guide, &self.store.live))
    }

    pub fn epg_rematch_finish(&mut self) -> Result<Value, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_rematch_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let matched = if let Some(job) = self.guide_rematch_job.take() {
            job.finish(&mut self.guide, &self.user.epg_sources)
        } else {
            self.guide.bindings.len()
        };
        Ok(json!({
            "matched": matched,
            "pruned_sources": self.guide.pruned_source_ids(),
        }))
    }

    pub fn epg_rematch(&mut self) -> usize {
        self.epg_rematch_begin(true);
        while matches!(self.epg_rematch_step(512), Ok(true)) {}
        if let Some(job) = self.guide_rematch_job.take() {
            job.finish(&mut self.guide, &self.user.epg_sources)
        } else {
            0
        }
    }

    pub fn import_xmltv_source(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
        now: i64,
    ) -> Result<Value, String> {
        self.epg_import_source_begin(source_id, bytes, keep_from, keep_to, now)?;
        while self.epg_import_source_step(10_000)? {}
        let mut v = self.epg_import_source_finish(now)?;
        let matched = self.epg_rematch();
        v["matched"] = json!(matched);
        Ok(v)
    }

    pub fn epg_channel_binding(&self, channel_id: &str) -> Value {
        let manual = self.user.epg_overrides.get(channel_id);
        match self.guide.bindings.get(channel_id) {
            Some(b) => json!({
                "source_id": b.source_id,
                "source_name": b.source_name,
                "epg_id": b.epg_id,
                "epg_display_name": b.epg_display_name,
                "method": b.method,
                "rule": b.method,
                "timeshift_secs": b.timeshift_secs,
                "is_manual": manual.is_some(),
                "manual": manual.is_some(),
            }),
            None => json!(null),
        }
    }

    pub fn epg_channel_candidates(
        &self,
        channel_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Value, String> {
        let Some((Kind::Live, pos)) = self.store.by_id.get(channel_id) else {
            return Err(epg_err::UNKNOWN_CHANNEL.into());
        };
        let ch = &self.store.live[*pos as usize];
        let cands = self
            .guide
            .channel_candidates(ch, &self.user.epg_sources, query, limit.clamp(1, 200));
        serde_json::to_value(cands).map_err(|e| e.to_string())
    }

    pub fn set_channel_epg_override(
        &mut self,
        channel_id: &str,
        epg_id: &str,
        epg_source_id: Option<&str>,
    ) -> Result<(), String> {
        let Some((Kind::Live, pos)) = self.store.by_id.get(channel_id).copied() else {
            return Err(epg_err::UNKNOWN_CHANNEL.into());
        };
        let eid = epg_id.trim();
        if eid.is_empty() {
            return Err(epg_err::EMPTY_CHANNEL_ID.into());
        }
        self.user.epg_overrides.insert(
            channel_id.to_string(),
            ManualEpgBinding {
                epg_id: eid.to_string(),
                source_id: epg_source_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            },
        );
        let ch = &self.store.live[pos as usize];
        self.guide
            .rebind_single_channel(ch, &self.user.epg_sources, &self.user.epg_overrides);
        Ok(())
    }

    pub fn clear_channel_epg_override(&mut self, channel_id: &str) {
        self.user.epg_overrides.remove(channel_id);
        if let Some((Kind::Live, pos)) = self.store.by_id.get(channel_id).copied() {
            let ch = &self.store.live[pos as usize];
            self.guide
                .rebind_single_channel(ch, &self.user.epg_sources, &self.user.epg_overrides);
        }
    }

    pub fn epg_topic_index_begin(&mut self, now: i64) -> usize {
        self.guide.topic_index_begin(&self.store.live, now)
    }

    pub fn epg_topic_index_step(&mut self, budget: usize) -> bool {
        let g = self.core.snapshot().settings.epg_shift_hours;
        self.guide.topic_index_step(
            budget,
            &self.store.live,
            &self.store.by_id,
            &self.user.epg_sources,
            g,
        )
    }

    pub fn epg_is_topic_index_ready(&self) -> bool {
        self.guide.is_topic_ready()
    }

    pub fn epg_topic_now(
        &self,
        topic: &str,
        modality: Option<&str>,
        now: i64,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let top = Topic::parse(topic).ok_or_else(|| epg_err::UNKNOWN_TOPIC.to_string())?;
        let mod_parsed = match modality.map(str::trim).filter(|s| !s.is_empty()) {
            Some(m) => Some(
                SportModality::parse(m).ok_or_else(|| epg_err::UNKNOWN_MODALITY.to_string())?,
            ),
            None => None,
        };
        let res = self
            .guide
            .topic_now(top, mod_parsed, now, offset, limit.clamp(1, 200));
        serde_json::to_value(res).map_err(|e| e.to_string())
    }

    pub fn epg_wishlist_json(&self) -> String {
        serde_json::to_string(&self.user.epg_wishlist).unwrap_or_else(|_| "[]".into())
    }

    pub fn epg_add_wishlist(&mut self, keyword: &str) -> Result<String, String> {
        let trimmed = keyword.trim();
        let kf = epg_topics::normalize_wishlist_keyword(trimmed);
        if kf.is_empty() {
            return Err(epg_err::EMPTY_KEYWORD.into());
        }
        if !self
            .user
            .epg_wishlist
            .iter()
            .any(|k| epg_topics::normalize_wishlist_keyword(k) == kf)
        {
            self.user.epg_wishlist.push(trimmed.to_string());
        }
        Ok(self.epg_wishlist_json())
    }

    pub fn epg_remove_wishlist(&mut self, keyword: &str) -> String {
        let kf = epg_topics::normalize_wishlist_keyword(keyword);
        self.user
            .epg_wishlist
            .retain(|k| epg_topics::normalize_wishlist_keyword(k) != kf);
        self.epg_wishlist_json()
    }

    pub fn epg_mark_wishlist_seen(&mut self, alert_key: &str, seen_at: i64) {
        let cutoff = seen_at.saturating_sub(14 * 86_400);
        self.user.epg_wishlist_seen.retain(|_, ts| *ts >= cutoff);
        if !alert_key.trim().is_empty() {
            self.user
                .epg_wishlist_seen
                .insert(alert_key.to_string(), seen_at);
        }
    }

    pub fn epg_wishlist_matches(&self, now: i64) -> Value {
        let cutoff = now.saturating_sub(14 * 86_400);
        let seen: HashSet<String> = self
            .user
            .epg_wishlist_seen
            .iter()
            .filter(|(_, ts)| **ts >= cutoff)
            .map(|(k, _)| k.clone())
            .collect();
        let g = self.core.snapshot().settings.epg_shift_hours;
        let matches = self.guide.wishlist_matches(
            &self.store.live,
            &self.user.epg_sources,
            &self.user.epg_wishlist,
            &seen,
            now,
            g,
        );
        serde_json::to_value(matches).unwrap_or_else(|_| json!([]))
    }

    pub fn clear_epg(&mut self) {
        self.guide.clear();
        self.guide_job = None;
        self.guide_source_job = None;
        self.guide_rematch_job = None;
    }

    fn shift_secs(&self, ch: &Channel) -> i64 {
        let g = self.core.snapshot().settings.epg_shift_hours;
        ((ch.tvg_shift.unwrap_or(0.0) + g) * 3600.0).round() as i64
    }

    fn prog_json(p: &Programme, now: i64) -> Value {
        json!({"t": p.title, "s": p.start, "e": p.stop, "d": p.desc, "cat": p.category,
               "p": iptv_core::epg::progress(p, now)})
    }

    pub fn now_next(&self, ids: &[String], now: i64) -> Value {
        let mut out = serde_json::Map::new();
        for id in ids {
            let Some((Kind::Live, pos)) = self.store.by_id.get(id) else {
                continue;
            };
            let ch = &self.store.live[*pos as usize];
            let (cur, next) =
                self.guide
                    .now_next(id, now, self.shift_secs(ch), &self.user.epg_sources);
            if cur.is_none() && next.is_none() {
                continue;
            }
            out.insert(
                id.clone(),
                json!({
                    "now": cur.as_ref().map(|p| Self::prog_json(p, now)),
                    "next": next.as_ref().map(|p| Self::prog_json(p, now)),
                }),
            );
        }
        Value::Object(out)
    }

    pub fn epg_window(&self, ids: &[String], from: i64, to: i64) -> Value {
        let mut out = serde_json::Map::new();
        for id in ids {
            let Some((Kind::Live, pos)) = self.store.by_id.get(id) else {
                continue;
            };
            let ch = &self.store.live[*pos as usize];
            let list = self
                .guide
                .window(id, from, to, self.shift_secs(ch), &self.user.epg_sources);
            out.insert(
                id.clone(),
                Value::Array(
                    list.iter()
                        .map(|p| json!({"t": p.title, "s": p.start, "e": p.stop, "d": p.desc, "cat": p.category}))
                        .collect(),
                ),
            );
        }
        Value::Object(out)
    }

    // -------------------------------------------------------------- reprodução

    /// Converte qualquer item reproduzível em `Channel` (formato que o núcleo de estado entende).
    fn as_channel(&self, id: &str) -> Option<Channel> {
        let plain = |id: &str, source: &str, name: &str, url: &str, logo: Option<String>| Channel {
            id: id.to_string(),
            source_id: source.to_string(),
            name: name.to_string(),
            number: None,
            logo,
            group: None,
            category_id: None,
            tvg_id: None,
            tvg_name: None,
            tvg_shift: None,
            url: url.to_string(),
            catchup: None,
            options: StreamOptions::default(),
        };
        if let (Some(store), Some((kind, pos))) = (self.preview_store(), self.preview_pos(id)) {
            match kind {
                Kind::Live => return Some(store.live[pos as usize].clone()),
                Kind::Vod => {
                    let v = &store.vod[pos as usize];
                    return Some(plain(&v.id, &v.source_id, &v.title, &v.url, v.cover.clone()));
                }
                Kind::Series => return None,
            }
        }
        match self.store.by_id.get(id) {
            Some((Kind::Live, p)) => Some(self.store.live[*p as usize].clone()),
            Some((Kind::Vod, p)) => {
                let v = &self.store.vod[*p as usize];
                Some(plain(
                    &v.id,
                    &v.source_id,
                    &v.title,
                    &v.url,
                    v.cover.clone(),
                ))
            }
            Some((Kind::Series, _)) => None,
            None => {
                let e = self.find_episode(id)?;
                let source = self
                    .store
                    .by_id
                    .get(&e.series_id)
                    .map(|(_, p)| self.store.series[*p as usize].source_id.clone())
                    .unwrap_or_default();
                Some(plain(&e.id, &source, &e.title, &e.url, None))
            }
        }
    }

    fn request_for(&self, ch: &Channel) -> PlaybackRequest {
        let mut req = PlaybackRequest::for_channel(ch);
        if !req.headers.contains_key("User-Agent") {
            let snap = self.core.snapshot();
            if let Some(ua) = snap
                .sources
                .iter()
                .find(|s| s.id == ch.source_id)
                .and_then(|s| s.user_agent.clone())
            {
                req.headers.insert("User-Agent".into(), ua);
            }
        }
        req
    }

    pub fn playback_request(&self, id: &str) -> Result<Value, String> {
        let ch = self.as_channel(id).ok_or("item não reproduzível")?;
        let req = self.request_for(&ch);
        Ok(
            json!({"url": req.url, "headers": req.headers, "name": ch.name,
                  "live": matches!(self.store.by_id.get(id), Some((Kind::Live, _))) || matches!(self.preview_pos(id), Some((Kind::Live, _)))}),
        )
    }

    pub fn catchup_url(
        &self,
        channel_id: &str,
        start: i64,
        stop: i64,
        now: i64,
    ) -> Result<String, String> {
        let Some((Kind::Live, p)) = self.store.by_id.get(channel_id) else {
            return Err("canal desconhecido".into());
        };
        let ch = &self.store.live[*p as usize];
        let cfg = ch.catchup.as_ref().ok_or("canal sem catch-up")?;
        let prog = Programme {
            channel_id: String::new(),
            start,
            stop,
            title: String::new(),
            desc: None,
            category: None,
        };
        build_catchup_url(ch, &prog, now, cfg)
            .map(|u| u.to_string())
            .map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ dados do usuário

    pub fn vote(&self, id: &str) -> i8 {
        self.user.votes.get(id).copied().unwrap_or(0)
    }

    pub fn toggle_vote(&mut self, id: &str, vote: i8) -> i8 {
        if !matches!(vote, -1 | 1)
            || (self.preview_pos(id).is_none() && !self
                .store
                .by_id
                .get(id)
                .is_some_and(|(k, _)| *k != Kind::Live))
        {
            return 0;
        }
        self.recommendation_revision += 1;
        if self.vote(id) == vote {
            self.user.votes.remove(id);
            0
        } else {
            self.user.votes.insert(id.to_string(), vote);
            vote
        }
    }

    pub fn clear_recommendation_history(&mut self, now: i64) {
        self.user.votes.clear();
        self.recommendation_revision += 1;
        self.user.recommendation_cleared_at = now;
        self.recommendation_ranker = None;
    }

    fn recommendation_attributes(
        &self,
        kind: Kind,
        pos: u32,
    ) -> Option<iptv_core::recommendations::Attributes> {
        use iptv_core::recommendations::Attributes;
        let rating = self
            .ratings
            .lookup(kind, &self.store, pos)
            .map(|r| f64::from(r.rating10) / 10.0);
        match kind {
            Kind::Vod => {
                let v = self.store.vod.get(pos as usize)?;
                Some(Attributes {
                    category: v.category_id.clone().unwrap_or_default(),
                    year: v.year,
                    series: false,
                    rating,
                    genres: vec![],
                })
            }
            Kind::Series => {
                let v = self.store.series.get(pos as usize)?;
                Some(Attributes {
                    category: v.category_id.clone().unwrap_or_default(),
                    year: None,
                    series: true,
                    rating,
                    genres: vec![],
                })
            }
            Kind::Live => None,
        }
    }

    pub fn recommendations_begin(&mut self, now: i64, watched: &[String]) -> bool {
        use iptv_core::recommendations::{Ranker, Signal};
        let watched_set: HashSet<&String> = if self.user.recommendation_cleared_at == 0 {
            watched.iter().collect()
        } else {
            HashSet::new()
        };
        let ids: HashSet<&String> = self
            .user
            .recommendation_history
            .keys()
            .chain(self.user.progress.keys())
            .chain(self.user.votes.keys())
            .chain(self.user.favorites.iter())
            .chain(watched_set.iter().copied())
            .collect();
        let signals = ids
            .into_iter()
            .filter_map(|id| {
                let &(kind, pos) = self.store.by_id.get(id)?;
                if self.locked(kind, pos) {
                    return None;
                }
                // O perfil não usa nota do item sinalizado; evite serializar o resumo e consultar IMDb.
                let (title, attrs) = match kind {
                    Kind::Vod => {
                        let item = self.store.vod.get(pos as usize)?;
                        (
                            item.title.clone(),
                            iptv_core::recommendations::Attributes {
                                category: item.category_id.clone().unwrap_or_default(),
                                year: item.year,
                                series: false,
                                rating: None,
                                genres: Vec::new(),
                            },
                        )
                    }
                    Kind::Series => {
                        let item = self.store.series.get(pos as usize)?;
                        (
                            item.title.clone(),
                            iptv_core::recommendations::Attributes {
                                category: item.category_id.clone().unwrap_or_default(),
                                year: None,
                                series: true,
                                rating: None,
                                genres: Vec::new(),
                            },
                        )
                    }
                    Kind::Live => return None,
                };
                let p = self
                    .user
                    .recommendation_history
                    .get(id)
                    .filter(|p| p.at > self.user.recommendation_cleared_at)
                    .or_else(|| {
                        self.user
                            .progress
                            .get(id)
                            .filter(|p| p.at > self.user.recommendation_cleared_at)
                    });
                let fraction = if watched_set.contains(id) {
                    1.0
                } else {
                    p.filter(|p| p.dur > 0)
                        .map_or(0.0, |p| p.pos as f64 / p.dur as f64)
                };
                Some(Signal {
                    id: id.clone(),
                    title,
                    attributes: attrs,
                    fraction,
                    at: p.map_or(now, |p| p.at),
                    favorite: self.is_fav(id),
                    vote: self.vote(id),
                })
            })
            .collect();
        let mut ranker = Ranker::new(signals, now, 240);
        for id in watched
            .iter()
            .chain(self.user.recommendation_history.keys())
        {
            ranker.exclude(id.clone());
        }
        for (id, p) in &self.user.progress {
            if p.dur > 0 && p.pos as f64 / p.dur as f64 >= 0.9 {
                ranker.exclude(id.clone());
            }
        }
        let categories = ranker.top_categories(5);
        let weight_sum: f64 = categories.iter().map(|(_, w)| w).sum();
        let mut candidates = Vec::new();
        for (category, weight) in categories {
            let groups: Vec<(Kind, &Vec<u32>)> = self
                .store
                .recommendation_categories
                .get(&category)
                .into_iter()
                .flatten()
                .filter_map(|(kind, id)| {
                    self.store.by_cat[*kind as usize]
                        .get(id)
                        .map(|positions| (*kind, positions))
                })
                .collect();
            let count: usize = groups.iter().map(|(_, positions)| positions.len()).sum();
            if count == 0 {
                continue;
            }
            let budget = ((3000.0 * weight / weight_sum).ceil() as usize)
                .min(count)
                .min(3000 - candidates.len());
            // Amostragem uniforme de cada conjunto concatenado, sem materializar seus itens.
            let mut group_idx = 0;
            let mut group_start = 0;
            for sample in 0..budget {
                let index = sample * count / budget;
                while index >= group_start + groups[group_idx].1.len() {
                    group_start += groups[group_idx].1.len();
                    group_idx += 1;
                }
                candidates.push((
                    groups[group_idx].0,
                    groups[group_idx].1[index - group_start],
                ));
            }
            if candidates.len() == 3000 {
                break;
            }
        }
        self.recommendation_candidates = candidates;
        let has_signals = ranker.has_signals() && !self.recommendation_candidates.is_empty();
        self.recommendation_ranker = Some(ranker);
        has_signals
    }

    /// Processa uma janela limitada do catálogo; retorna o próximo deslocamento.
    pub fn recommendations_total(&self) -> usize {
        self.recommendation_candidates.len()
    }

    pub fn recommendations_step(&mut self, offset: usize, limit: usize) -> usize {
        let end = offset
            .saturating_add(limit.min(2000))
            .min(self.recommendation_candidates.len());
        for i in offset..end {
            let (kind, pos) = self.recommendation_candidates[i];
            if self.locked(kind, pos) {
                continue;
            }
            let Some(attributes) = self.recommendation_attributes(kind, pos) else {
                continue;
            };
            let id = match kind {
                Kind::Vod => &self.store.vod[pos as usize].id,
                Kind::Series => &self.store.series[pos as usize].id,
                Kind::Live => unreachable!(),
            };
            if let Some(ranker) = &mut self.recommendation_ranker {
                ranker.push(iptv_core::recommendations::Candidate {
                    id: id.clone(),
                    attributes,
                });
            }
        }
        end
    }

    pub fn recommendations_finish(&mut self) -> Value {
        let Some(ranker) = self.recommendation_ranker.take() else {
            return json!([]);
        };
        Value::Array(
            ranker
                .finish(4)
                .into_iter()
                .filter_map(|r| {
                    let mut item = self.item(&r.id)?;
                    item["because"] = json!(r.because);
                    Some(item)
                })
                .collect(),
        )
    }
    pub fn recommendation_revision(&self) -> String {
        format!("{}:{}", self.store.epoch, self.recommendation_revision)
    }

    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        self.recommendation_revision += 1;
        if let Some(i) = self.user.favorites.iter().position(|f| f == id) {
            self.user.favorites.remove(i);
            false
        } else {
            self.user.favorites.push(id.to_string());
            true
        }
    }

    pub fn set_recommendation_watched(&mut self, id: &str, on: bool, now: i64) {
        if self.preview_pos(id).is_none() && !self
            .store
            .by_id
            .get(id)
            .is_some_and(|(kind, _)| *kind != Kind::Live)
        {
            return;
        }
        self.recommendation_revision += 1;
        if on {
            self.user.recommendation_history.insert(
                id.to_string(),
                Progress {
                    pos: 100,
                    dur: 100,
                    at: now.max(self.user.recommendation_cleared_at.saturating_add(1)),
                },
            );
            self.trim_recommendation_history();
        } else {
            self.user.recommendation_history.remove(id);
        }
    }

    pub fn set_progress(&mut self, id: &str, pos: i64, dur: i64, now: i64) {
        self.recommendation_revision += 1;
        // concluído (>95%): limpa para não ficar em "continuar assistindo"
        if dur > 0 && pos * 100 >= dur * 95 {
            self.user.progress.remove(id);
            if self
                .store
                .by_id
                .get(id)
                .is_some_and(|(kind, _)| *kind != Kind::Live)
            {
                self.user
                    .recommendation_history
                    .insert(id.to_string(), Progress { pos, dur, at: now });
                self.trim_recommendation_history();
            }
        } else if pos > 0 {
            self.user
                .progress
                .insert(id.to_string(), Progress { pos, dur, at: now });
        }
    }

    pub fn continue_watching(&self, limit: usize) -> Value {
        let mut list: Vec<(&String, &Progress)> = self.user.progress.iter().collect();
        list.sort_by(|a, b| b.1.at.cmp(&a.1.at).then_with(|| a.0.cmp(b.0)));
        Value::Array(
            list.into_iter()
                .filter_map(|(id, _)| self.item(id))
                .filter(|v| v["kind"] != "live")
                .take(limit)
                .collect(),
        )
    }

    pub fn favorites(&self, limit: usize) -> Value {
        Value::Array(
            self.user
                .favorites
                .iter()
                .filter_map(|id| self.item(id))
                .take(limit)
                .collect(),
        )
    }

    fn trim_recommendation_history(&mut self) {
        if self.user.recommendation_history.len() > 500 {
            let mut entries: Vec<_> = self
                .user
                .recommendation_history
                .iter()
                .map(|(id, p)| (id.clone(), p.at))
                .collect();
            entries.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (id, _) in entries.into_iter().skip(500) {
                self.user.recommendation_history.remove(&id);
            }
        }
    }

    pub fn user_json(&self) -> String {
        serde_json::to_string(&self.user).expect("UserData serializável")
    }

    pub fn load_user_json(&mut self, json: &str) -> Result<(), String> {
        let mut u: UserData = serde_json::from_str(json).map_err(|e| e.to_string())?;
        u.version = 1;
        self.user = u;
        self.trim_recommendation_history();
        self.recommendation_revision += 1;
        Ok(())
    }

    pub fn has_pin(&self) -> bool {
        !self.user.pin_hash.is_empty()
    }

    fn pin_hash(salt: &str, pin: &str) -> String {
        stable_id(&format!("{PIN_NAMESPACE}|{salt}|{pin}"))
    }

    /// Define (ou remove, com PIN vazio) o PIN parental. `salt` vem da casca (aleatório).
    pub fn set_pin(&mut self, pin: &str, salt: &str) -> Result<(), String> {
        self.recommendation_revision += 1;
        if pin.is_empty() {
            self.user.pin_hash.clear();
            self.user.pin_salt.clear();
            self.user.locked_categories.clear();
            self.unlocked = false;
            return Ok(());
        }
        if !(4..=8).contains(&pin.len()) || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return Err("o PIN deve ter de 4 a 8 dígitos".into());
        }
        self.user.pin_salt = salt.to_string();
        self.user.pin_hash = Self::pin_hash(salt, pin);
        Ok(())
    }

    /// Libera o conteúdo bloqueado até `lock_now`.
    pub fn unlock(&mut self, pin: &str) -> bool {
        self.recommendation_revision += 1;
        let ok = self.has_pin() && Self::pin_hash(&self.user.pin_salt, pin) == self.user.pin_hash;
        if ok {
            self.unlocked = true;
        }
        ok
    }

    pub fn lock_now(&mut self) {
        self.recommendation_revision += 1;
        self.unlocked = false;
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlocked || !self.has_pin()
    }

    pub fn set_category_locked(&mut self, id: &str, locked: bool) {
        self.recommendation_revision += 1;
        self.user.locked_categories.retain(|c| c != id);
        if locked {
            self.user.locked_categories.push(id.to_string());
        }
        for cats in &mut self.store.cats {
            for c in cats.iter_mut().filter(|c| c.id == id) {
                c.locked = locked;
            }
        }
    }

    pub fn set_live_context(&mut self, category: &str) {
        self.live_context = (!category.is_empty()).then(|| category.to_string());
    }

    // --------------------------------------------------------------- estado/ações

    pub fn translate(&self, key: &str) -> String {
        t(self.core.snapshot().settings.language, key).to_string()
    }

    pub fn settings_json(&self) -> String {
        serde_json::to_string(&self.core.snapshot().settings).expect("Settings serializável")
    }

    pub fn sources_json(&self) -> String {
        serde_json::to_string(&self.core.snapshot().sources).expect("Source serializável")
    }

    pub fn export_config(&self) -> String {
        let snap = self.core.snapshot();
        export_json(&ConfigExport::new(
            &snap.sources,
            snap.settings.to_preferences(),
        ))
    }

    pub fn snapshot(&self) -> Value {
        let s = self.core.snapshot();
        let screen = |sc: Screen| match sc {
            Screen::Onboarding => "onboarding",
            Screen::Home => "home",
            Screen::Live => "live",
            Screen::Guide => "guide",
            Screen::Movies => "movies",
            Screen::Series => "series",
            Screen::Search => "search",
            Screen::Player => "player",
            Screen::Settings => "settings",
        };
        let step = format!("{:?}", s.onboarding.step).to_lowercase();
        let (tk, bk) = s.onboarding.step.text_keys();
        let lang = s.settings.language;
        let sources: Vec<Value> = s
            .sources
            .iter()
            .map(|x| {
                json!({
                    "id": x.id, "name": x.name, "kind": x.kind, "url": redact_url(&x.url).0,
                    "username": x.username, "user_agent": x.user_agent,
                    "refresh_hours": x.refresh_hours,
                })
            })
            .collect();
        let session = selectors::active_session(&s).map(|se| {
            json!({"id": se.id.0, "channel": {
                "id": se.channel.id, "name": se.channel.name, "logo": se.channel.logo,
                "number": se.channel.number,
                "live": matches!(self.store.by_id.get(&se.channel.id), Some((Kind::Live, _))),
                "catchup_days": se.channel.catchup.as_ref().map_or(0, |c| c.days),
            }})
        });
        let notice = s.notice.as_ref().map(|n| {
            let mut v = json!({"key": n.key(), "text": t(lang, n.key())});
            match n {
                Notice::FetchFailed { source_id } => v["source_id"] = json!(source_id),
                Notice::ChannelNotFound { number } => v["number"] = json!(number),
                Notice::ConfigImported { sources } => v["sources"] = json!(sources),
                _ => {}
            }
            v
        });
        let st = &s.settings;
        json!({
            "screen": screen(s.screen),
            "return_screen": screen(s.return_screen),
            "onboarding": {"step": step, "title": t(lang, tk), "body": t(lang, bk),
                           "last": s.onboarding.is_last()},
            "sources": sources,
            "settings": {
                "language": lang.tag(), "light_mode": st.light_mode,
                "show_logos": st.show_logos, "show_preview": st.show_preview,
                "epg_shift_hours": st.epg_shift_hours,
                "buffer_ms": st.playback.effective_buffer_ms(),
                "audio_passthrough": st.playback.audio_passthrough,
                "onboarding_completed": st.onboarding_completed,
                "logos": st.logos_enabled(), "preview": st.preview_enabled(),
                "animations": st.animations_enabled(),
                "allowed_cleartext_hosts": st.allowed_cleartext_hosts,
            },
            "notice": notice,
            "entry": selectors::channel_entry_text(&s),
            "session": session,
            "sessions": s.sessions.len(),
            "last_channel": s.last_channel.as_ref().map(|c| c.id.clone()),
            "now_ms": s.now_ms,
            "counts": self.counts(),
            "has_pin": self.has_pin(),
            "unlocked": self.is_unlocked(),
        })
    }

    fn effect_json(e: &Effect) -> Option<Value> {
        Some(match e {
            Effect::FetchSource { source } => json!({"type": "fetch_source", "source": source}),
            Effect::PersistSettings(s) => json!({"type": "persist_settings", "settings": s}),
            Effect::PersistSources(s) => json!({"type": "persist_sources", "sources": s}),
            Effect::PersistActiveProfile { profile_id } => {
                json!({"type": "persist_profile", "profile_id": profile_id})
            }
            Effect::Play { session, request } => json!({
                "type": "play", "session": session.0,
                "url": request.url, "headers": request.headers,
            }),
            Effect::Stop { session } => json!({"type": "stop", "session": session.0}),
            // sem equivalente na web: pareamento por servidor local e parse já tratados aqui
            _ => return None,
        })
    }

    fn page_for_query(&self, query: &str, page: usize, size: usize) -> (usize, Vec<Channel>) {
        if query.trim().is_empty() {
            let total = self.store.live.len();
            let a = (page * size).min(total);
            let b = (a + size).min(total);
            return (total, self.store.live[a..b].to_vec());
        }
        let q = iptv_core::epg::fold(query);
        let all: Vec<&Channel> = self
            .store
            .live
            .iter()
            .filter(|c| iptv_core::epg::fold(&c.name).contains(&q))
            .collect();
        let a = (page * size).min(all.len());
        let b = (a + size).min(all.len());
        (all.len(), all[a..b].iter().map(|c| (*c).clone()).collect())
    }

    /// Aplica a ação ao núcleo e resolve internamente os efeitos que dependem do catálogo.
    fn run(&mut self, action: Action) -> Vec<Value> {
        let mut queue = vec![action];
        let mut out = Vec::new();
        let mut guard = 0;
        while let Some(a) = queue.pop() {
            guard += 1;
            if guard > 64 {
                break;
            }
            for e in self.core.dispatch(a) {
                match &e {
                    Effect::LoadPage {
                        seq,
                        query,
                        page,
                        page_size,
                        ..
                    } => {
                        let (total, channels) = self.page_for_query(query, *page, *page_size);
                        queue.push(Action::PageLoaded {
                            seq: *seq,
                            page: *page,
                            total,
                            channels,
                        });
                    }
                    Effect::ResolveChannel { number } => {
                        let channel = self
                            .store
                            .by_number
                            .get(number)
                            .map(|p| self.store.live[*p as usize].clone());
                        queue.push(Action::ChannelResolved {
                            number: *number,
                            channel,
                        });
                    }
                    other => {
                        if let Some(v) = Self::effect_json(other) {
                            out.push(v);
                        }
                    }
                }
            }
        }
        out
    }

    fn step_channel(&mut self, delta: i64) -> Vec<Value> {
        let snap = self.core.snapshot();
        let Some(cur) = snap.sessions.active().map(|s| s.channel.id.clone()) else {
            return Vec::new();
        };
        let list: Vec<u32> = match &self.live_context {
            Some(c) => self.store.by_cat[0].get(c).cloned().unwrap_or_default(),
            None => (0..self.store.live.len() as u32).collect(),
        };
        let pos = list
            .iter()
            .position(|p| self.store.live[*p as usize].id == cur);
        let Some(i) = pos else { return Vec::new() };
        let n = list.len() as i64;
        let next = list[(i as i64 + delta).rem_euclid(n) as usize];
        let ch = self.store.live[next as usize].clone();
        self.run(Action::PlayChannel(ch))
    }

    fn parse_key(s: &str) -> Option<Key> {
        Some(match s {
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "ok" => Key::Ok,
            "back" => Key::Back,
            "ch_up" => Key::ChUp,
            "ch_down" => Key::ChDown,
            "last" => Key::LastChannel,
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                Key::Digit(d.as_bytes()[0] - b'0')
            }
            _ => return None,
        })
    }

    fn parse_screen(s: &str) -> Option<Screen> {
        Some(match s {
            "home" => Screen::Home,
            "live" => Screen::Live,
            "guide" => Screen::Guide,
            "movies" => Screen::Movies,
            "series" => Screen::Series,
            "search" => Screen::Search,
            "player" => Screen::Player,
            "settings" => Screen::Settings,
            _ => return None,
        })
    }

    /// Ponto de entrada de `dispatch(action_json) -> effects_json`.
    pub fn dispatch(&mut self, action_json: &str) -> Result<String, String> {
        let v: Value = serde_json::from_str(action_json).map_err(|e| format!("JSON: {e}"))?;
        let ty = v["type"].as_str().ok_or("ação sem `type`")?.to_string();
        let need = |k: &str| {
            v[k].as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("campo `{k}` ausente em `{ty}`"))
        };
        let session_id = || -> Result<SessionId, String> {
            Ok(SessionId(
                v["session"].as_u64().ok_or("session ausente")? as u32
            ))
        };
        let mut extra: Vec<Value> = Vec::new();

        let action: Option<Action> = match ty.as_str() {
            "key" => {
                let name = need("key")?;
                let key = Self::parse_key(&name).ok_or("tecla desconhecida")?;
                let on_player = self.core.snapshot().screen == Screen::Player;
                if on_player && matches!(key, Key::ChUp | Key::ChDown) {
                    let d = if key == Key::ChUp { 1 } else { -1 };
                    extra = self.step_channel(d);
                    None
                } else {
                    Some(Action::Key(key))
                }
            }
            "navigate" => Some(Action::Navigate(
                Self::parse_screen(&need("screen")?).ok_or("tela desconhecida")?,
            )),
            "add_source" => {
                let src: Source = serde_json::from_value(v["source"].clone())
                    .map_err(|e| format!("fonte inválida: {e}"))?;
                Some(Action::AddSource(src))
            }
            "remove_source" => {
                let id = need("id")?;
                self.remove_source_items(&id);
                Some(Action::RemoveSource(id))
            }
            "refresh_source" => Some(Action::RefreshSource(need("id")?)),
            "set_search_query" => Some(Action::SetSearchQuery(need("query")?)),
            "next_page" => Some(Action::NextPage),
            "prev_page" => Some(Action::PrevPage),
            "play" | "play_item" => {
                let id = need("id")?;
                let ch = self.as_channel(&id).ok_or("item não reproduzível")?;
                Some(Action::PlayChannel(ch))
            }
            "close_session" => Some(Action::CloseSession(session_id()?)),
            "playback_failed" => Some(Action::PlaybackFailed {
                session: session_id()?,
            }),
            "set_light_mode" => Some(Action::SetLightMode(v["on"].as_bool().unwrap_or(false))),
            "set_language" => {
                let l = Lang::parse(&need("lang")?).ok_or("idioma desconhecido")?;
                Some(Action::SetLanguage(l))
            }
            "onboarding_next" => Some(Action::OnboardingNext),
            "onboarding_back" => Some(Action::OnboardingBack),
            "onboarding_skip" => Some(Action::OnboardingSkip),
            "tick" => Some(Action::Tick {
                now_ms: v["now_ms"].as_i64().unwrap_or(0),
            }),
            "settings_loaded" => {
                let s: Settings = serde_json::from_value(v["settings"].clone())
                    .map_err(|e| format!("configurações inválidas: {e}"))?;
                Some(Action::SettingsLoaded(Box::new(s)))
            }
            "sources_loaded" => {
                let s: Vec<Source> = serde_json::from_value(v["sources"].clone())
                    .map_err(|e| format!("fontes inválidas: {e}"))?;
                Some(Action::SourcesLoaded(s))
            }
            "source_fetch_failed" => Some(Action::SourceFetchFailed {
                source_id: need("source_id")?,
            }),
            "playlist_parsed" => Some(Action::PlaylistParsed {
                source_id: need("source_id")?,
                channels: v["channels"].as_u64().unwrap_or(0) as usize,
                warnings: v["warnings"].as_u64().unwrap_or(0) as usize,
            }),
            "set_settings" => {
                let mut cur = serde_json::to_value(&self.core.snapshot().settings)
                    .map_err(|e| e.to_string())?;
                if let Some(patch) = v["patch"].as_object() {
                    for (k, val) in patch {
                        match (k.as_str(), val.as_object()) {
                            ("playback", Some(p)) => {
                                for (pk, pv) in p {
                                    cur["playback"][pk] = pv.clone();
                                }
                            }
                            _ => cur[k] = val.clone(),
                        }
                    }
                }
                let s: Settings = serde_json::from_value(cur)
                    .map_err(|e| format!("configurações inválidas: {e}"))?;
                extra.push(json!({"type": "persist_settings", "settings": s}));
                Some(Action::SettingsLoaded(Box::new(s)))
            }
            "import_config" => {
                let cfg = import_json(&need("json")?).map_err(|e| e.to_string())?;
                let snap = self.core.snapshot();
                let mut sources = snap.sources.clone();
                let mut ids = Vec::new();
                for ex in cfg.sources {
                    let secret_required = ex.secret_required;
                    let src = ex.into_source();
                    ids.push(json!({"id": src.id, "secret_required": secret_required}));
                    match sources.iter_mut().find(|s| s.id == src.id) {
                        Some(slot) => *slot = src,
                        None => sources.push(src),
                    }
                }
                let mut settings = snap.settings.clone();
                settings.apply_preferences(&cfg.preferences);
                extra.extend(self.run(Action::SettingsLoaded(Box::new(settings.clone()))));
                extra.push(json!({"type": "persist_settings", "settings": settings}));
                extra.extend(self.run(Action::SourcesLoaded(sources.clone())));
                extra.push(json!({"type": "persist_sources", "sources": sources}));
                extra.push(json!({"type": "config_imported", "sources": ids}));
                None
            }
            other => return Err(format!("ação desconhecida: {other}")),
        };
        let mut effects = match action {
            Some(a) => self.run(a),
            None => Vec::new(),
        };
        effects.extend(extra);
        serde_json::to_string(&effects).map_err(|e| e.to_string())
    }
}
