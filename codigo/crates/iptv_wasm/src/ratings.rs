// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Notas do IMDb no catálogo em memória: tabela `(tipo, título|ano) -> nota` instalada pela
//! casca (resultado do trabalho em fluxo) e ordens por nota calculadas sob demanda (cache
//! invalidado quando o catálogo ou as notas mudam).

use std::cell::{Ref, RefCell};
use std::collections::{HashMap, HashSet};

use iptv_ratings::tmdb::{decide_apply, ApplyEffect, ApplyOp, CONFIDENCE_POSTER};
use iptv_ratings::{item_key, RatingRecord, RatingUpdate, RatingsResult, TmdbRecord};

use crate::store::{Kind, Store};

/// Conferência pela capa guardada (`ap` = já aplicada às notas).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct TmdbState {
    #[serde(flatten)]
    rec: TmdbRecord,
    #[serde(default)]
    ap: bool,
}

#[derive(serde::Deserialize)]
struct PersistState {
    records: Vec<RatingRecord>,
    #[serde(default)] seen: Vec<SeenState>,
    #[serde(default)] tmdb: Vec<TmdbState>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum SeenState { Timed((String, String, i64)), Legacy((String, String)) }

impl SeenState {
    fn parts(self) -> (String, String, i64) {
        match self { Self::Timed(v) => v, Self::Legacy((k, key)) => (k, key, 0) }
    }
}

/// Nota de um item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rated {
    pub rating10: u16,
    pub votes: u32,
    pub id: String,
    pub confidence: u8,
    pub matched_at: i64,
}

/// Conjuntos pequenos evitam reindexar todo o cache negativo ao crescer.
struct SeenShards([HashSet<(char, String)>; 128]);

impl Default for SeenShards {
    fn default() -> Self { Self(std::array::from_fn(|_| HashSet::new())) }
}

impl SeenShards {
    fn shard(key: &(char, String)) -> usize {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hash);
        (hash.finish() as usize) % 128
    }
    fn insert(&mut self, key: (char, String)) -> bool { self.0[Self::shard(&key)].insert(key) }
    fn contains(&self, key: &(char, String)) -> bool { self.0[Self::shard(key)].contains(key) }
    fn remove(&mut self, key: &(char, String)) -> bool { self.0[Self::shard(key)].remove(key) }
    fn clear(&mut self) { for shard in &mut self.0 { shard.clear(); } }
    fn iter(&self) -> impl Iterator<Item = &(char, String)> { self.0.iter().flat_map(|shard| shard.iter()) }
}

struct SeenDates([HashMap<(char, String), i64>; 128]);
impl Default for SeenDates {
    fn default() -> Self { Self(std::array::from_fn(|_| HashMap::new())) }
}
impl SeenDates {
    fn insert(&mut self, key: (char, String), value: i64) { self.0[SeenShards::shard(&key)].insert(key, value); }
    fn get(&self, key: &(char, String)) -> Option<&i64> { self.0[SeenShards::shard(key)].get(key) }
    fn remove(&mut self, key: &(char, String)) { self.0[SeenShards::shard(key)].remove(key); }
    fn clear(&mut self) { for shard in &mut self.0 { shard.clear(); } }
}
type Cache = RefCell<Option<(u64, u64, Vec<(u16, u32)>)>>;

#[derive(Default)]
pub struct Ratings {
    map: HashMap<(char, String), Rated>,
    /// Chaves já processadas (com nota ou no cache negativo).
    seen: SeenShards,
    seen_order: Vec<(char, String)>,
    seen_at: SeenDates,
    version: u64,
    /// Conferências pela capa (TMDb): registro e se já foi aplicado às notas.
    tmdb: HashMap<(char, String), (TmdbRecord, bool)>,
    tmdb_order: Vec<(char, String)>,
    tmdb_pending: usize,
    tmdb_confirmed_count: usize,
    /// Por tipo (filmes, séries): (época do catálogo, versão das notas, nota por posição).
    cache: [Cache; 2],
}

impl Ratings {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Instala o estado guardado pela casca: `{"records":[..],"seen":[["m","chave|ano"],..]}`
    /// (também aceita só a lista de notas). Substitui o anterior.
    pub fn set_json(&mut self, json: &str) -> Result<usize, String> {
        let st: PersistState = match serde_json::from_str::<PersistState>(json) {
            Ok(w) => w,
            Err(_) => PersistState {
                records: serde_json::from_str(json).map_err(|e| format!("notas inválidas: {e}"))?,
                seen: Vec::new(),
                tmdb: Vec::new(),
            },
        };
        self.clear_all();
        self.append_state(st);
        self.version += 1;
        Ok(self.map.len())
    }

    fn clear_all(&mut self) {
        self.map.clear(); self.seen.clear(); self.seen_order.clear(); self.seen_at.clear();
        self.tmdb.clear(); self.tmdb_order.clear(); self.tmdb_pending = 0; self.tmdb_confirmed_count = 0;
    }

    fn mark_seen(&mut self, key: (char, String)) {
        if self.seen.insert(key.clone()) { self.seen_order.push(key); }
    }

    fn mark_seen_at(&mut self, key: (char, String), at: i64) {
        self.mark_seen(key.clone());
        if at > 0 && !self.map.contains_key(&key) { self.seen_at.insert(key, at); }
    }

    fn put_tmdb(&mut self, c: char, record: TmdbRecord, applied: bool) {
        let key = (c, record.key.clone());
        if let Some((old, old_applied)) = self.tmdb.get(&key) {
            if !old_applied && !old.imdb_id.is_empty() { self.tmdb_pending -= 1; }
            if old.confirmed() { self.tmdb_confirmed_count -= 1; }
        } else { self.tmdb_order.push(key.clone()); }
        if !applied && !record.imdb_id.is_empty() { self.tmdb_pending += 1; }
        if record.confirmed() { self.tmdb_confirmed_count += 1; }
        self.tmdb.insert(key, (record, applied));
    }

    fn append_state(&mut self, st: PersistState) {
        for t in st.tmdb {
            if let Some(c) = t.rec.k.chars().next() { self.put_tmdb(c, t.rec, t.ap); }
        }
        for r in st.records { self.put(r); }
        for seen in st.seen {
            let (k, key, at) = seen.parts();
            if let Some(c) = k.chars().next() { self.mark_seen_at((c, key), at); }
        }
    }

    fn put(&mut self, r: RatingRecord) {
        let Some(c) = r.k.chars().next() else { return };
        self.mark_seen((c, r.key.clone()));
        self.seen_at.remove(&(c, r.key.clone()));
        self.map.insert((c, r.key), Rated { rating10: r.rating10, votes: r.votes, id: r.imdb_id,
            confidence: r.confidence, matched_at: r.matched_at });
    }

    pub fn state_counts(&self) -> (usize, usize) { (self.seen_order.len(), self.tmdb_order.len()) }

    pub fn state_page(&self, offset: usize, limit: usize) -> String {
        let total = self.seen_order.len() + self.tmdb_order.len();
        let end = offset.saturating_add(limit.max(1)).min(total);
        let mut records = Vec::new(); let mut seen = Vec::new(); let mut tmdb = Vec::new();
        for pos in offset..end {
            if pos < self.seen_order.len() {
                let key = &self.seen_order[pos];
                if let Some(r) = self.map.get(key) {
                    records.push(RatingRecord { k: key.0.to_string(), key: key.1.clone(), imdb_id: r.id.clone(),
                        rating10: r.rating10, votes: r.votes, confidence: r.confidence, matched_at: r.matched_at });
                } else if self.seen.contains(key) { seen.push((key.0.to_string(), key.1.clone(), self.seen_at.get(key).copied().unwrap_or(0))); }
            } else {
                let key = &self.tmdb_order[pos - self.seen_order.len()];
                if let Some((r, ap)) = self.tmdb.get(key) { tmdb.push(TmdbState { rec: r.clone(), ap: *ap }); }
            }
        }
        serde_json::json!({"records":records,"seen":seen,"tmdb":tmdb,"next":end,"more":end < total}).to_string()
    }

    /// Libera registros antigos em lotes antes de restaurar outro estado.
    pub fn import_clear_step(&mut self, limit: usize) -> bool {
        for _ in 0..limit.max(1) {
            if let Some(key) = self.seen_order.pop() {
                self.map.remove(&key);
                self.seen.remove(&key);
                self.seen_at.remove(&key);
            } else if let Some(key) = self.tmdb_order.pop() {
                self.tmdb.remove(&key);
            } else {
                self.tmdb_pending = 0;
                self.tmdb_confirmed_count = 0;
                self.version += 1;
                return false;
            }
        }
        true
    }
    pub fn import_begin(&mut self, seen: usize, tmdb: usize) {
        self.clear_all(); self.seen_order.reserve(seen);
        self.tmdb.reserve(tmdb); self.tmdb_order.reserve(tmdb);
        self.version += 1;
    }

    pub fn import_page(&mut self, json: &str) -> Result<(), String> {
        let st: PersistState = serde_json::from_str(json).map_err(|e| format!("notas inválidas: {e}"))?;
        self.append_state(st); self.version += 1; Ok(())
    }

    /// Estado para persistir (JSON).
    pub fn state_json(&self) -> String {
        let mut records: Vec<RatingRecord> = self
            .map
            .iter()
            .map(|((c, key), r)| RatingRecord {
                k: c.to_string(),
                key: key.clone(),
                imdb_id: r.id.clone(),
                rating10: r.rating10,
                votes: r.votes,
                confidence: r.confidence,
                matched_at: r.matched_at,
            })
            .collect();
        records.sort_by(|a, b| (&a.k, &a.key).cmp(&(&b.k, &b.key)));
        let mut seen: Vec<(String, String, i64)> = self
            .seen
            .iter()
            .filter(|k| !self.map.contains_key(*k))
            .map(|(c, k)| (c.to_string(), k.clone(), self.seen_at.get(&(*c, k.clone())).copied().unwrap_or(0)))
            .collect();
        seen.sort();
        let mut tmdb: Vec<TmdbState> = self
            .tmdb
            .values()
            .map(|(r, ap)| TmdbState {
                rec: r.clone(),
                ap: *ap,
            })
            .collect();
        tmdb.sort_by(|a, b| (&a.rec.k, &a.rec.key).cmp(&(&b.rec.k, &b.rec.key)));
        serde_json::json!({"records": records, "seen": seen, "tmdb": tmdb}).to_string()
    }

    pub fn reserve_seen(&mut self, additional: usize) { self.seen_order.reserve(additional); }

    /// Aplica apenas alterações diferenciais do mesmo IMDb, preservando estado TMDb.
    pub fn apply_records(&mut self, records: Vec<RatingRecord>, seen: Vec<SeenState>) -> usize {
        let mut changed = 0;
        for record in records {
            let Some(kind) = record.k.chars().next() else { continue };
            let key = (kind, record.key.clone());
            if let Some(old) = self.map.get_mut(&key) {
                if old.id == record.imdb_id && (old.rating10 != record.rating10 || old.votes != record.votes) {
                    old.rating10 = record.rating10; old.votes = record.votes; changed += 1;
                }
            } else { self.put(record); changed += 1; }
        }
        for item in seen {
            let (kind, key, at) = item.parts();
            if let Some(kind) = kind.chars().next() {
                let item = (kind, key);
                if !self.seen.contains(&item) || self.seen_at.get(&item).copied().unwrap_or(0) < at {
                    self.mark_seen_at(item, at); changed += 1;
                }
            }
        }
        if changed > 0 { self.version += 1; }
        changed
    }

    /// Funde o resultado de um casamento (notas novas + chaves processadas).
    pub fn merge(&mut self, res: RatingsResult, now: i64) -> usize {
        let n = res.records.len();
        for r in res.records {
            // a nota veio do casamento por título: a capa (se houver) é aplicada de novo por cima
            if let Some(c) = r.k.chars().next() {
                if let Some(t) = self.tmdb.get_mut(&(c, r.key.clone())) {
                    if t.1 && !t.0.imdb_id.is_empty() { self.tmdb_pending += 1; }
                    t.1 = false;
                }
            }
            self.put(r);
        }
        for (k, key) in res.processed {
            if let Some(c) = k.chars().next() {
                self.mark_seen_at((c, key), now);
            }
        }
        self.version += 1;
        n
    }

    /// "Refazer casamento": esquece notas e cache negativo; a identidade confirmada pela capa
    /// continua e volta a ser aplicada.
    pub fn clear_matches(&mut self) {
        self.map.clear();
        self.seen.clear();
        self.seen_order.clear();
        self.seen_at.clear();
        self.tmdb_pending = 0;
        for t in self.tmdb.values_mut() {
            t.1 = false;
            if !t.0.imdb_id.is_empty() { self.tmdb_pending += 1; }
        }
        self.version += 1;
    }

    /// A conferência guardada (se houver) foi feita com esta capa (`ph` igual)?
    pub fn tmdb_done(&self, kind: char, key: &str, ph: i64) -> Option<bool> {
        self.tmdb
            .get(&(kind, key.to_string()))
            .map(|(r, _)| r.ph == ph)
    }

    pub fn tmdb_done_at(&self, kind: char, key: &str, ph: i64, now: i64) -> Option<bool> {
        self.tmdb.get(&(kind, key.to_string())).map(|(r, _)| {
            r.ph == ph && iptv_ratings::tmdb::cache_current(r.at, r.tmdb_id, &r.imdb_id, now)
        })
    }

    /// `tmdb_id` já confirmado pela capa para este item, se houver.
    pub fn version(&self) -> u64 { self.version }

    pub fn tmdb_id_for(&self, kind: Kind, store: &Store, pos: u32) -> Option<u64> {
        let k = Self::key_of(kind, store, pos as usize)?;
        self.tmdb
            .get(&k)
            .map(|(r, _)| r.tmdb_id)
            .filter(|&id| id > 0)
    }

    pub fn tmdb_id_for_at(&self, kind: Kind, store: &Store, pos: u32, now: i64) -> Option<u64> {
        let k = Self::key_of(kind, store, pos as usize)?;
        self.tmdb
            .get(&k)
            .filter(|(r, _)| r.tmdb_id > 0 && (now <= 0 || iptv_ratings::tmdb::cache_current(r.at, r.tmdb_id, &r.imdb_id, now)))
            .map(|(r, _)| r.tmdb_id)
    }

    /// `imdb_id` do casamento atual.
    pub fn lookup_id(&self, kind: char, key: &str) -> Option<String> {
        self.map.get(&(kind, key.to_string())).map(|r| r.id.clone())
    }

    /// Confiança do casamento atual (None = sem nota).
    pub fn confidence(&self, kind: char, key: &str) -> Option<u8> {
        self.map.get(&(kind, key.to_string())).map(|r| r.confidence)
    }

    /// Guarda conferências novas (substituem as antigas e voltam a precisar de aplicação).
    pub fn tmdb_merge(&mut self, recs: Vec<TmdbRecord>) -> usize {
        let n = recs.len();
        for r in recs {
            if let Some(c) = r.k.chars().next() {
                self.put_tmdb(c, r, false);
            }
        }
        n
    }

    /// `imdb_id` confirmados ainda sem aplicar cuja nota não é conhecida.
    pub fn tmdb_ids_without_rating(&self) -> Vec<String> {
        if self.tmdb_pending == 0 { return Vec::new(); }
        let have: HashSet<&str> = self.map.values().map(|r| r.id.as_str()).collect();
        let mut v: Vec<String> = self
            .tmdb
            .values()
            .filter(|(r, ap)| !*ap && !r.imdb_id.is_empty() && !have.contains(r.imdb_id.as_str()))
            .map(|(r, _)| r.imdb_id.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn tmdb_unapplied(&self) -> usize { self.tmdb_pending }

    pub fn tmdb_confirmed(&self) -> usize { self.tmdb_confirmed_count }

    pub fn tmdb_checked(&self) -> usize {
        self.tmdb.len()
    }

    /// Esquece as conferências ("conferir de novo").
    pub fn tmdb_clear(&mut self) {
        self.tmdb.clear();
        self.tmdb_order.clear();
        self.tmdb_pending = 0;
        self.tmdb_confirmed_count = 0;
    }

    /// Aplica somente identidades cuja nota já está em memória; as demais ficam pendentes.
    pub fn tmdb_apply_known(&mut self, now: i64) -> usize {
        let known: HashMap<String, (u16, u32)> = self.map.values().map(|r| (r.id.clone(), (r.rating10, r.votes))).collect();
        let pending: Vec<_> = self.tmdb.iter().filter_map(|(key, (rec, applied))| {
            if *applied || rec.imdb_id.is_empty() { return None; }
            let &(rating, votes) = known.get(&rec.imdb_id)?;
            Some((key.clone(), rec.imdb_id.clone(), rec.by, rating, votes))
        }).collect();
        let count = pending.len();
        for (key, id, by, rating10, votes) in pending {
            self.mark_seen(key.clone());
            self.map.insert(key.clone(), Rated { id, rating10, votes, confidence: if by == iptv_ratings::tmdb::BY_TITLE { 2 } else { CONFIDENCE_POSTER }, matched_at: now });
            if let Some((_, applied)) = self.tmdb.get_mut(&key) { *applied = true; self.tmdb_pending -= 1; }
        }
        if count > 0 { self.version += 1; }
        count
    }

    /// Aplica as confirmações pendentes (a capa vence o casamento por título). `ratings` traz a
    /// nota dos ids novos. Devolve (trocadas, acrescentadas, removidas, confirmadas).
    pub fn tmdb_apply(&mut self, ratings: &[RatingUpdate], now: i64) -> (u32, u32, u32, u32) {
        if self.tmdb_pending == 0 { return (0, 0, 0, 0); }
        let fresh: HashMap<&str, (u16, u32)> = ratings
            .iter()
            .map(|u| (u.imdb_id.as_str(), (u.rating10, u.votes)))
            .collect();
        let known: HashMap<String, (u16, u32)> = self
            .map
            .values()
            .map(|r| (r.id.clone(), (r.rating10, r.votes)))
            .collect();
        let pending: Vec<(char, String, String, u8)> = self
            .tmdb
            .iter()
            .filter(|(_, (r, ap))| !*ap && !r.imdb_id.is_empty())
            .map(|((c, k), (r, _))| (*c, k.clone(), r.imdb_id.clone(), r.by))
            .collect();
        let (mut over, mut added, mut removed, mut conf) = (0, 0, 0, 0);
        for (c, key, imdb, by) in pending {
            let confidence = if by == iptv_ratings::tmdb::BY_TITLE { 2 } else { CONFIDENCE_POSTER };
            let rating = fresh
                .get(imdb.as_str())
                .copied()
                .or_else(|| known.get(&imdb).copied());
            let current = self.map.get(&(c, key.clone())).map(|r| r.id.clone());
            let (op, effect) = decide_apply(current.as_deref(), &imdb, rating);
            match op {
                ApplyOp::Put(r, v) => {
                    self.mark_seen((c, key.clone()));
                    self.map.insert(
                        (c, key.clone()),
                        Rated {
                            rating10: r,
                            votes: v,
                            id: imdb.clone(),
                            confidence,
                            matched_at: now,
                        },
                    );
                }
                ApplyOp::Mark => {
                    if let Some(r) = self.map.get_mut(&(c, key.clone())) {
                        r.confidence = confidence;
                    }
                }
                ApplyOp::Delete => {
                    self.map.remove(&(c, key.clone()));
                }
                ApplyOp::Nothing => { self.mark_seen_at((c, key.clone()), now); }
            }
            match effect {
                ApplyEffect::Overridden => over += 1,
                ApplyEffect::Added => added += 1,
                ApplyEffect::Removed => removed += 1,
                ApplyEffect::Confirmed => conf += 1,
                ApplyEffect::Nothing => {}
            }
            if let Some(t) = self.tmdb.get_mut(&(c, key)) {
                if !t.1 && !t.0.imdb_id.is_empty() { self.tmdb_pending -= 1; }
                t.1 = true;
            }
        }
        self.version += 1;
        (over, added, removed, conf)
    }

    pub fn is_rated(&self, kind: char, key: &str) -> bool { self.map.contains_key(&(kind, key.to_string())) }

    pub fn is_seen(&self, kind: char, key: &str) -> bool {
        self.seen.contains(&(kind, key.to_string()))
    }

    pub fn needs_dataset(&self, kind: char, key: &str, dataset: i64) -> bool {
        let item = (kind, key.to_string());
        !self.map.contains_key(&item) && (!self.seen.contains(&item) || self.seen_at.get(&item).copied().unwrap_or(0) < dataset)
    }

    /// `imdb_id` de todos os itens casados (para a atualização diferencial).
    pub fn known_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.map.values().map(|r| r.id.clone()).collect();
        v.extend(self.tmdb.values().filter(|(r, _)| !r.imdb_id.is_empty()).map(|(r, _)| r.imdb_id.clone()));
        v.sort();
        v.dedup();
        v
    }

    /// Aplica nota/votos novos aos itens já casados; devolve quantos mudaram.
    pub fn apply_updates(&mut self, ups: &[RatingUpdate]) -> usize {
        let by_id: HashMap<&str, &RatingUpdate> =
            ups.iter().map(|u| (u.imdb_id.as_str(), u)).collect();
        let mut n = 0;
        for r in self.map.values_mut() {
            if let Some(u) = by_id.get(r.id.as_str()) {
                if r.rating10 != u.rating10 || r.votes != u.votes {
                    r.rating10 = u.rating10;
                    r.votes = u.votes;
                    n += 1;
                }
            }
        }
        let missing: Vec<_> = self.tmdb.iter().filter_map(|(key, (rec, _))| {
            if self.map.contains_key(key) { return None; }
            let update = by_id.get(rec.imdb_id.as_str())?;
            Some((key.clone(), rec.imdb_id.clone(), rec.by, rec.at, update.rating10, update.votes))
        }).collect();
        for (key, id, by, at, rating10, votes) in missing {
            self.mark_seen(key.clone());
            self.map.insert(key, Rated { rating10, votes, id, confidence: if by == iptv_ratings::tmdb::BY_TITLE { 2 } else { CONFIDENCE_POSTER }, matched_at: at });
            n += 1;
        }
        if n > 0 {
            self.version += 1;
        }
        n
    }

    fn key_of(kind: Kind, store: &Store, pos: usize) -> Option<(char, String)> {
        match kind {
            Kind::Vod => {
                let v = store.vod.get(pos)?;
                Some(('m', item_key(&v.title, v.year)?))
            }
            Kind::Series => {
                let s = store.series.get(pos)?;
                Some(('s', item_key(&s.title, None)?))
            }
            Kind::Live => None,
        }
    }

    /// Nota de um item pela posição no catálogo.
    pub fn lookup(&self, kind: Kind, store: &Store, pos: u32) -> Option<Rated> {
        if self.map.is_empty() {
            return None;
        }
        let k = Self::key_of(kind, store, pos as usize)?;
        self.map.get(&k).cloned()
    }

    /// O item está na fila (ainda não casado, fora do cache negativo)?
    pub fn pending(&self, kind: Kind, store: &Store, pos: u32) -> bool {
        Self::key_of(kind, store, pos as usize).is_some_and(|(c, k)| !self.seen.contains(&(c, k)))
    }

    /// Nota x10 e votos de cada posição (0, 0 = sem nota).
    pub fn ranks(&self, kind: Kind, store: &Store) -> Ref<'_, Vec<(u16, u32)>> {
        let idx = usize::from(kind == Kind::Series);
        let stale = !matches!(
            &*self.cache[idx].borrow(),
            Some((e, v, _)) if *e == store.epoch && *v == self.version
        );
        if stale {
            let n = store.len(kind);
            let mut out = Vec::with_capacity(n);
            for p in 0..n {
                let r = Self::key_of(kind, store, p).and_then(|k| self.map.get(&k));
                out.push(r.map_or((0, 0), |r| (r.rating10, r.votes)));
            }
            *self.cache[idx].borrow_mut() = Some((store.epoch, self.version, out));
        }
        Ref::map(self.cache[idx].borrow(), |c| {
            &c.as_ref().expect("cache preenchido acima").2
        })
    }
}

#[cfg(test)]
mod tmdb_tests {
    use super::*;

    fn rec(key: &str, imdb: &str) -> TmdbRecord {
        TmdbRecord {
            k: "m".into(),
            key: key.into(),
            tmdb_id: 7,
            imdb_id: imdb.into(),
            ph: 1,
            at: 1,
            by: 1,
        }
    }

    #[test]
    fn negativos_expiram_e_lote_preserva_nota_desconhecida() {
        let mut r = Ratings::default();
        r.set_json(r#"{"records":[{"k":"m","key":"outro|0","imdb_id":"ttvelho","rating10":50,"votes":10,"confidence":2},{"k":"m","key":"origem|0","imdb_id":"tt1","rating10":71,"votes":9,"confidence":2}],"seen":[]}"#).unwrap();
        let mut negative = rec("negativo|0", ""); negative.tmdb_id = 0; negative.at = 100;
        let mut without_id = rec("outro|0", ""); without_id.at = 100;
        r.tmdb_merge(vec![negative, without_id, rec("novo|0", "tt1"), rec("outro|0", "ttdesconhecido")]);
        assert_eq!(r.tmdb_done_at('m', "negativo|0", 1, 100 + 30 * 86400), Some(false));
        assert_eq!(r.tmdb_apply_known(200), 1);
        assert_eq!(r.lookup_id('m', "novo|0").as_deref(), Some("tt1"));
        assert_eq!(r.lookup_id('m', "outro|0").as_deref(), Some("ttvelho"));
    }

    #[test]
    fn capa_sobrepoe_guarda_no_estado_e_reaplica_depois_de_refazer() {
        let mut r = Ratings::default();
        r.set_json(
            r#"{"records":[{"k":"m","key":"chao|0","imdb_id":"tt1","rating10":50,"votes":10,"confidence":4}],"seen":[]}"#,
        )
        .unwrap();
        assert_eq!(
            r.tmdb_merge(vec![rec("chao|0", "tt2"), rec("novo|0", "tt3")]),
            2
        );
        assert_eq!(r.tmdb_ids_without_rating(), ["tt2", "tt3"]);
        let ups = [
            RatingUpdate {
                imdb_id: "tt2".into(),
                rating10: 71,
                votes: 9,
            },
            RatingUpdate {
                imdb_id: "tt3".into(),
                rating10: 64,
                votes: 8,
            },
        ];
        assert_eq!(r.tmdb_apply(&ups, 5), (1, 1, 0, 0));
        assert_eq!(r.confidence('m', "chao|0"), Some(CONFIDENCE_POSTER));
        assert_eq!(
            (r.tmdb_confirmed(), r.tmdb_checked(), r.tmdb_unapplied()),
            (2, 2, 0)
        );
        // o estado persistido leva a conferência junto
        let json = r.state_json();
        let mut r2 = Ratings::default();
        r2.set_json(&json).unwrap();
        assert_eq!((r2.tmdb_confirmed(), r2.tmdb_unapplied()), (2, 0));
        assert_eq!(r2.lookup_id('m', "chao|0").as_deref(), Some("tt2"));
        // "refazer casamento" apaga as notas mas a capa volta a ser aplicada
        r2.clear_matches();
        assert!(r2.is_empty());
        assert_eq!(r2.tmdb_unapplied(), 2);
        assert_eq!(r2.tmdb_apply(&ups, 6), (0, 2, 0, 0));
        assert_eq!(r2.tmdb_done('m', "chao|0", 1), Some(true));
        assert_eq!(r2.tmdb_done('m', "chao|0", 2), Some(false));
    }
}

#[cfg(test)]
mod seen_shard_tests {
    use super::SeenShards;

    #[test]
    fn particiona_o_cache_sem_perder_nem_repetir_chaves() {
        let mut set = SeenShards::default();
        for n in 0..20_000 {
            let key = ('m', format!("titulo|{n}"));
            assert!(set.insert(key.clone()));
            assert!(!set.insert(key.clone()));
            assert!(set.contains(&key));
        }
        assert_eq!(set.iter().count(), 20_000);
        assert!(set.0.iter().map(|s| s.len()).max().unwrap() < 256);
        for n in 0..20_000 { assert!(set.remove(&('m', format!("titulo|{n}")))); }
        assert_eq!(set.iter().count(), 0);
    }
}
