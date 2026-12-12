//! A6 — Busca em memória com índice invertido de tokens (referência interna05 §5.4).
//!
//! Ranking: correspondência exata > prefixo do primeiro token > prefixo de qualquer
//! token > subsequência. Desempate: número do canal e depois ordem alfabética.

use std::collections::{BTreeMap, HashSet};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchHit<'a> {
    pub item: &'a SearchItem,
    pub tier: MatchTier,
}

struct Entry {
    item: SearchItem,
    folded: String,
    tokens: Vec<String>,
}

/// Índice de busca.
#[derive(Default)]
pub struct SearchIndex {
    entries: Vec<Entry>,
    /// token → posições em `entries` (ordenado, permite varredura por prefixo).
    postings: BTreeMap<String, Vec<u32>>,
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut it = hay.chars();
    needle
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|n| it.any(|h| h == n))
}

impl SearchIndex {
    pub fn build(items: impl IntoIterator<Item = SearchItem>) -> Self {
        let mut idx = Self::default();
        for item in items {
            let folded = fold(&item.name);
            let tokens: Vec<String> = folded.split(' ').map(str::to_string).collect();
            let pos = idx.entries.len() as u32;
            let mut seen: HashSet<&str> = HashSet::new();
            for t in tokens.iter().filter(|t| !t.is_empty()) {
                if seen.insert(t.as_str()) {
                    idx.postings.entry(t.clone()).or_default().push(pos);
                }
            }
            idx.entries.push(Entry {
                item,
                folded,
                tokens,
            });
        }
        idx
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn tier_of(e: &Entry, q: &str, qtokens: &[&str]) -> Option<MatchTier> {
        if e.folded == q {
            return Some(MatchTier::Exact);
        }
        let all_prefix = qtokens
            .iter()
            .all(|qt| e.tokens.iter().any(|t| t.starts_with(qt)));
        if all_prefix {
            let first = e.tokens.first().is_some_and(|t| t.starts_with(qtokens[0]));
            return Some(if first {
                MatchTier::PrefixFirstToken
            } else {
                MatchTier::PrefixAnyToken
            });
        }
        None
    }

    /// Busca até `limit` itens, já ordenados por relevância.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit<'_>> {
        let q = fold(query);
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let qtokens: Vec<&str> = q.split(' ').collect();

        // candidatos por prefixo do token mais longo (mais seletivo) via índice
        let probe = qtokens
            .iter()
            .max_by_key(|t| t.len())
            .copied()
            .unwrap_or("");
        let mut seen: HashSet<u32> = HashSet::new();
        let mut hits: Vec<(MatchTier, &Entry)> = Vec::new();
        for (_, list) in self
            .postings
            .range(probe.to_string()..)
            .take_while(|(k, _)| k.starts_with(probe))
        {
            for &pos in list {
                if !seen.insert(pos) {
                    continue;
                }
                let e = &self.entries[pos as usize];
                if let Some(tier) = Self::tier_of(e, &q, &qtokens) {
                    hits.push((tier, e));
                }
            }
        }
        // subsequência: só se ainda há espaço
        if hits.len() < limit {
            for (i, e) in self.entries.iter().enumerate() {
                if seen.contains(&(i as u32)) {
                    continue;
                }
                if Self::tier_of(e, &q, &qtokens).is_none() && is_subsequence(&q, &e.folded) {
                    hits.push((MatchTier::Subsequence, e));
                }
            }
        }
        hits.sort_by(|(ta, a), (tb, b)| {
            tb.cmp(ta)
                .then_with(|| {
                    a.item
                        .number
                        .unwrap_or(u32::MAX)
                        .cmp(&b.item.number.unwrap_or(u32::MAX))
                })
                .then_with(|| a.folded.cmp(&b.folded))
                .then_with(|| a.item.id.cmp(&b.item.id))
        });
        hits.truncate(limit);
        hits.into_iter()
            .map(|(tier, e)| SearchHit {
                item: &e.item,
                tier,
            })
            .collect()
    }
}
