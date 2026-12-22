// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A6 — Busca em memória com índice pré-computado.
//!
//! Ranking: correspondência exata > prefixo do primeiro token > prefixo de qualquer
//! token > subsequência (inclui substring). Desempate: número do canal e depois ordem
//! alfabética.
//!
//! Estrutura (pensada para 300 mil itens em WebView de TV): todos os nomes normalizados
//! ficam num único buffer contíguo; os tokens distintos ficam ordenados (busca binária por
//! prefixo) e suas listas de ocorrências em formato CSR (`u32` empacotado: posição << 1 |
//! "é o 1º token"). Consultas de um só termo não tocam em texto: o nível da correspondência
//! sai do bit do 1º token e do comprimento do nome. A varredura de subsequência (último
//! nível) só roda se faltam resultados e para ao atingir o limite.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::epg::fold;

/// Item indexável (canal, filme, série...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchItem {
    pub id: String,
    pub name: String,
    pub number: Option<u32>,
}

/// Qualidade da correspondência (maior é melhor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchTier {
    Subsequence = 1,
    PrefixAnyToken = 2,
    PrefixFirstToken = 3,
    Exact = 4,
}

impl MatchTier {
    fn from_u8(v: u8) -> MatchTier {
        match v {
            4 => MatchTier::Exact,
            3 => MatchTier::PrefixFirstToken,
            2 => MatchTier::PrefixAnyToken,
            _ => MatchTier::Subsequence,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchHit<'a> {
    pub item: &'a SearchItem,
    pub tier: MatchTier,
}

/// FNV-1a: hash barato para as chaves curtas do construtor do índice.
#[derive(Default)]
struct Fnv(u64);

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325
        } else {
            self.0
        };
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
    }
}

const NONE: u8 = 0;
const REJECTED: u8 = 255;

/// Índice de busca.
#[derive(Default)]
pub struct SearchIndex {
    items: Vec<SearchItem>,
    /// nomes normalizados, cada um terminado em `\n`.
    buf: String,
    /// início de cada nome em `buf` (`len + 1` entradas; a última é `buf.len()`).
    offs: Vec<u32>,
    /// tokens distintos (intervalos em `buf`), em ordem lexicográfica.
    uniq: Vec<(u32, u32)>,
    /// CSR: ocorrências do token `i` em `post[post_start[i]..post_start[i + 1]]`.
    post_start: Vec<u32>,
    post: Vec<u32>,
}

impl SearchIndex {
    /// Libera os itens em lotes, preservando os buffers contíguos até o último passo.
    pub fn clear_step(&mut self, budget: usize) -> bool {
        for _ in 0..budget.max(1) {
            if self.items.pop().is_none() { return true; }
        }
        self.items.is_empty()
    }
}

/// Construtor incremental de índice. O chamador intercala `push` e `step` com a UI.
/// Cada chamada de `step` limita também a cópia das listas de ocorrências.
pub struct SearchIndexBuilder {
    index: SearchIndex,
    tokens: std::collections::BTreeMap<String, (u32, u32, Vec<u32>)>,
    active: Option<(Vec<u32>, usize)>,
    sealing: bool,
}

impl Default for SearchIndexBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchIndexBuilder {
    pub fn new() -> Self {
        let mut index = SearchIndex::default();
        index.offs.push(0);
        index.post_start.push(0);
        Self {
            index,
            tokens: std::collections::BTreeMap::new(),
            active: None,
            sealing: false,
        }
    }

    /// Reserva uma estrutura por chamada para evitar realocação em uma fatia posterior.
    pub fn reserve_step(&mut self, phase: u8, items: usize) {
        match phase {
            0 => self.index.items.reserve_exact(items),
            1 => self.index.offs.reserve_exact(items),
            2 => self.index.buf.reserve(items.saturating_mul(32).min(64 * 1024 * 1024)),
            3 => self.index.post.reserve_exact(items.saturating_mul(4)),
            4 => self.index.uniq.reserve_exact(items),
            5 => self.index.post_start.reserve_exact(items),
            _ => {}
        }
    }

    /// Adiciona um item enquanto o catálogo temporário é percorrido em lotes.
    pub fn push(&mut self, item: SearchItem) {
        assert!(!self.sealing, "índice já em finalização");
        let name = fold(&item.name);
        let base = self.index.buf.len() as u32;
        let pos = self.index.items.len() as u32;
        let mut seen: [&str; 16] = [""; 16];
        let mut n_seen = 0usize;
        for (k, token) in name.split(' ').enumerate() {
            if token.is_empty() || seen[..n_seen].contains(&token) {
                continue;
            }
            if n_seen < 16 {
                seen[n_seen] = token;
                n_seen += 1;
            }
            let offset = (token.as_ptr() as usize - name.as_ptr() as usize) as u32;
            let entry = self
                .tokens
                .entry(token.to_owned())
                .or_insert_with(|| (base + offset, token.len() as u32, Vec::new()));
            entry.2.push((pos << 1) | u32::from(k == 0));
        }
        self.index.buf.push_str(&name);
        self.index.buf.push('\n');
        self.index.offs.push(self.index.buf.len() as u32);
        self.index.items.push(item);
    }

    /// Avança a compactação ordenada até `budget` ocorrências/tokens. Retorna se terminou.
    pub fn step(&mut self, budget: usize) -> bool {
        self.sealing = true;
        let mut left = budget.max(1);
        while left > 0 {
            if let Some((values, offset)) = self.active.as_mut() {
                let count = left.min(values.len() - *offset);
                self.index
                    .post
                    .extend_from_slice(&values[*offset..*offset + count]);
                *offset += count;
                left -= count;
                if *offset == values.len() {
                    self.index.post_start.push(self.index.post.len() as u32);
                    self.active = None;
                }
                continue;
            }
            let Some((_, (start, len, values))) = self.tokens.pop_first() else {
                return true;
            };
            self.index.uniq.push((start, len));
            self.active = Some((values, 0));
            left -= 1;
        }
        self.tokens.is_empty() && self.active.is_none()
    }

    /// Entrega o índice somente após a compactação terminar.
    pub fn finish(self) -> Option<SearchIndex> {
        (self.sealing && self.tokens.is_empty() && self.active.is_none()).then_some(self.index)
    }
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    if needle.is_ascii() {
        let mut it = hay.bytes();
        return needle
            .bytes()
            .filter(|b| *b != b' ')
            .all(|n| it.any(|h| h == n));
    }
    let mut it = hay.chars();
    needle
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|n| it.any(|h| h == n))
}

impl SearchIndex {
    pub fn build(items: impl IntoIterator<Item = SearchItem>) -> Self {
        let mut idx = Self::default();
        idx.offs.push(0);
        for item in items {
            idx.buf.push_str(&fold(&item.name));
            idx.buf.push('\n');
            idx.offs.push(idx.buf.len() as u32);
            idx.items.push(item);
        }
        idx.build_tokens();
        idx
    }

    fn build_tokens(&mut self) {
        let buf = self.buf.as_str();
        let mut ids: HashMap<&str, u32, BuildHasherDefault<Fnv>> = HashMap::default();
        let mut toks: Vec<(u32, u32)> = Vec::new();
        // (id do token, posição << 1 | primeiro)
        let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(self.items.len() * 4);
        for i in 0..self.items.len() {
            let (a, b) = (self.offs[i] as usize, self.offs[i + 1] as usize - 1);
            let name = &buf[a..b];
            let mut seen: [&str; 16] = [""; 16];
            let mut n_seen = 0usize;
            for (k, t) in name.split(' ').enumerate() {
                if t.is_empty() || seen[..n_seen].contains(&t) {
                    continue;
                }
                if n_seen < 16 {
                    seen[n_seen] = t;
                    n_seen += 1;
                }
                let next = toks.len() as u32;
                let id = *ids.entry(t).or_insert_with(|| {
                    let start = (t.as_ptr() as usize - buf.as_ptr() as usize) as u32;
                    toks.push((start, t.len() as u32));
                    next
                });
                pairs.push((id, ((i as u32) << 1) | u32::from(k == 0)));
            }
        }
        let text = |r: (u32, u32)| &buf[r.0 as usize..(r.0 + r.1) as usize];
        let mut order: Vec<u32> = (0..toks.len() as u32).collect();
        order.sort_unstable_by(|a, b| text(toks[*a as usize]).cmp(text(toks[*b as usize])));
        let mut rank = vec![0u32; toks.len()];
        for (r, id) in order.iter().enumerate() {
            rank[*id as usize] = r as u32;
        }
        let mut counts = vec![0u32; toks.len() + 1];
        for (id, _) in &pairs {
            counts[rank[*id as usize] as usize + 1] += 1;
        }
        for i in 0..toks.len() {
            counts[i + 1] += counts[i];
        }
        let mut cursor = counts.clone();
        let mut post = vec![0u32; pairs.len()];
        for (id, packed) in &pairs {
            let r = rank[*id as usize] as usize;
            post[cursor[r] as usize] = *packed;
            cursor[r] += 1;
        }
        let uniq: Vec<(u32, u32)> = order.iter().map(|i| toks[*i as usize]).collect();
        drop(ids);
        self.uniq = uniq;
        self.post_start = counts;
        self.post = post;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn folded(&self, pos: usize) -> &str {
        &self.buf[self.offs[pos] as usize..self.offs[pos + 1] as usize - 1]
    }

    fn token(&self, i: usize) -> &str {
        let (s, l) = self.uniq[i];
        &self.buf[s as usize..(s + l) as usize]
    }

    fn tier_of(&self, pos: usize, q: &str, qtokens: &[&str]) -> Option<MatchTier> {
        let name = self.folded(pos);
        if name == q {
            return Some(MatchTier::Exact);
        }
        let all_prefix = qtokens
            .iter()
            .all(|qt| name.split(' ').any(|t| t.starts_with(qt)));
        if all_prefix {
            let first = name
                .split(' ')
                .next()
                .is_some_and(|t| t.starts_with(qtokens[0]));
            return Some(if first {
                MatchTier::PrefixFirstToken
            } else {
                MatchTier::PrefixAnyToken
            });
        }
        None
    }

    /// Intervalo `[lo, hi)` dos tokens distintos que começam por `prefix`.
    fn prefix_range(&self, prefix: &str) -> (usize, usize) {
        let (mut a, mut b) = (0, self.uniq.len());
        while a < b {
            let m = (a + b) / 2;
            if self.token(m) < prefix {
                a = m + 1;
            } else {
                b = m;
            }
        }
        let lo = a;
        let (mut a, mut b) = (lo, self.uniq.len());
        while a < b {
            let m = (a + b) / 2;
            if self.token(m).starts_with(prefix) {
                a = m + 1;
            } else {
                b = m;
            }
        }
        (lo, a)
    }

    /// Busca até `limit` itens, já ordenados por relevância.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit<'_>> {
        let q = fold(query);
        if q.is_empty() || limit == 0 || self.items.is_empty() {
            return Vec::new();
        }
        let qtokens: Vec<&str> = q.split(' ').collect();
        let single = qtokens.len() == 1;

        // candidatos pelo token de consulta mais seletivo (menos ocorrências), por busca binária
        let (lo, hi) = qtokens
            .iter()
            .map(|t| self.prefix_range(t))
            .min_by_key(|(lo, hi)| self.post_start[*hi] - self.post_start[*lo])
            .unwrap_or((0, 0));
        let mut tier = vec![NONE; self.items.len()];
        let mut cands: Vec<u32> = Vec::new();
        let slice = &self.post[self.post_start[lo] as usize..self.post_start[hi] as usize];
        for &p in slice {
            let pos = (p >> 1) as usize;
            if single {
                let t = if p & 1 == 1 {
                    if (self.offs[pos + 1] - self.offs[pos] - 1) as usize == q.len() {
                        MatchTier::Exact
                    } else {
                        MatchTier::PrefixFirstToken
                    }
                } else {
                    MatchTier::PrefixAnyToken
                } as u8;
                if t > tier[pos] {
                    if tier[pos] == NONE {
                        cands.push(pos as u32);
                    }
                    tier[pos] = t;
                }
            } else if tier[pos] == NONE {
                match self.tier_of(pos, &q, &qtokens) {
                    Some(t) => {
                        tier[pos] = t as u8;
                        cands.push(pos as u32);
                    }
                    None => tier[pos] = REJECTED,
                }
            }
        }
        // subsequência: só se ainda há espaço; para ao atingir o limite
        if cands.len() < limit {
            for (pos, t) in tier.iter_mut().enumerate() {
                if (*t == NONE || *t == REJECTED) && is_subsequence(&q, self.folded(pos)) {
                    *t = MatchTier::Subsequence as u8;
                    cands.push(pos as u32);
                    if cands.len() >= limit {
                        break;
                    }
                }
            }
        }

        let cmp = |a: &u32, b: &u32| {
            let (a, b) = (*a as usize, *b as usize);
            tier[b]
                .cmp(&tier[a])
                .then_with(|| {
                    self.items[a]
                        .number
                        .unwrap_or(u32::MAX)
                        .cmp(&self.items[b].number.unwrap_or(u32::MAX))
                })
                .then_with(|| self.folded(a).cmp(self.folded(b)))
                .then_with(|| self.items[a].id.cmp(&self.items[b].id))
        };
        if cands.len() > limit {
            cands.select_nth_unstable_by(limit - 1, cmp);
            cands.truncate(limit);
        }
        cands.sort_by(cmp);
        cands
            .into_iter()
            .map(|p| SearchHit {
                item: &self.items[p as usize],
                tier: MatchTier::from_u8(tier[p as usize]),
            })
            .collect()
    }
}
