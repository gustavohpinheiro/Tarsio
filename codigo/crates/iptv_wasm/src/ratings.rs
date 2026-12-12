//! Notas do IMDb no catálogo em memória: tabela `(tipo, título|ano) -> nota` instalada pela
//! casca (resultado do trabalho em fluxo) e ordens por nota calculadas sob demanda (cache
//! invalidado quando o catálogo ou as notas mudam).

use std::cell::{Ref, RefCell};
use std::collections::{HashMap, HashSet};

use iptv_ratings::{item_key, RatingRecord, RatingUpdate, RatingsResult};

use crate::store::{Kind, Store};

/// Nota de um item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rated {
    pub rating10: u16,
    pub votes: u32,
    pub id: String,
    pub confidence: u8,
    pub matched_at: i64,
}

type Cache = RefCell<Option<(u64, u64, Vec<(u16, u32)>)>>;

#[derive(Default)]
pub struct Ratings {
    map: HashMap<(char, String), Rated>,
    /// Chaves já processadas (com nota ou no cache negativo).
    seen: HashSet<(char, String)>,
    version: u64,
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
        #[derive(serde::Deserialize)]
        struct State {
            records: Vec<RatingRecord>,
            #[serde(default)]
            seen: Vec<(String, String)>,
        }
        let st: State = match serde_json::from_str::<State>(json) {
            Ok(w) => w,
            Err(_) => State {
                records: serde_json::from_str(json).map_err(|e| format!("notas inválidas: {e}"))?,
                seen: Vec::new(),
            },
        };
        self.map.clear();
        self.seen.clear();
        for r in st.records {
            self.put(r);
        }
        for (k, key) in st.seen {
            if let Some(c) = k.chars().next() {
                self.seen.insert((c, key));
            }
        }
        self.version += 1;
        Ok(self.map.len())
    }

    fn put(&mut self, r: RatingRecord) {
        let Some(c) = r.k.chars().next() else { return };
        self.seen.insert((c, r.key.clone()));
        self.map.insert(
            (c, r.key),
            Rated {
                rating10: r.rating10,
                votes: r.votes,
                id: r.imdb_id,
                confidence: r.confidence,
                matched_at: r.matched_at,
            },
        );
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
        let mut seen: Vec<(String, String)> = self
            .seen
            .iter()
            .filter(|k| !self.map.contains_key(*k))
            .map(|(c, k)| (c.to_string(), k.clone()))
            .collect();
        seen.sort();
        serde_json::json!({"records": records, "seen": seen}).to_string()
    }

    /// Funde o resultado de um casamento (notas novas + chaves processadas).
    pub fn merge(&mut self, res: RatingsResult) -> usize {
        let n = res.records.len();
        for r in res.records {
            self.put(r);
        }
        for (k, key) in res.processed {
            if let Some(c) = k.chars().next() {
                self.seen.insert((c, key));
            }
        }
        self.version += 1;
        n
    }

    pub fn is_seen(&self, kind: char, key: &str) -> bool {
        self.seen.contains(&(kind, key.to_string()))
    }

    /// `imdb_id` de todos os itens casados (para a atualização diferencial).
    pub fn known_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.map.values().map(|r| r.id.clone()).collect();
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
