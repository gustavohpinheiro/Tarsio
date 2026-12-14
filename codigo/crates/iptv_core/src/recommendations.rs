//! Recomendação local, independente de plataforma e de rede.
//!
//! O chamador alimenta candidatos em blocos para poder ceder a thread de interface entre eles.
use std::collections::HashMap;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Debug, Clone, Default)]
pub struct Attributes {
    pub category: String,
    pub year: Option<i32>,
    pub series: bool,
    pub rating: Option<f64>,
    pub genres: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct Signal {
    pub id: String,
    pub title: String,
    pub attributes: Attributes,
    /// Fração assistida entre zero e um; 0,9 ou mais conta como concluído.
    pub fraction: f64,
    pub at: i64,
    pub favorite: bool,
    /// -1, 0 ou 1.
    pub vote: i8,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: String,
    pub attributes: Attributes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    pub id: String,
    pub score: f64,
    pub because: Option<String>,
    pub category: String,
}

/// Remove acentos e caixa; prefixos de tipo antes de separadores são ignorados.
pub fn normalize_category(category: &str) -> String {
    let s = category.trim();
    let rest = s
        .split_once('|')
        .or_else(|| s.split_once(':'))
        .or_else(|| s.split_once(" - "))
        .map_or(s, |(_, r)| r.trim());
    rest.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Uma reprodução completa vale 3; parcial vale até 1,5; favorito e voto positivo somam 1 e 3.
/// O voto negativo subtrai 4. A contribuição decai pela metade a cada 30 dias.
pub fn signal_weight(signal: &Signal, now: i64) -> f64 {
    let fraction = signal.fraction.clamp(0.0, 1.0);
    let watched = if fraction >= 0.9 { 3.0 } else { 1.5 * fraction };
    let raw = watched
        + if signal.favorite { 1.0 } else { 0.0 }
        + f64::from(signal.vote.clamp(-1, 1)) * if signal.vote < 0 { 4.0 } else { 3.0 };
    raw * 2f64.powf(-((now.saturating_sub(signal.at).max(0) as f64) / (30.0 * 86400.0)))
}

fn similarity(a: &Attributes, b: &Attributes) -> f64 {
    let same_genre = a.genres.iter().any(|g| b.genres.contains(g));
    let same_category = !a.category.is_empty() && a.category == b.category;
    if !same_genre && !same_category {
        return 0.0;
    }
    let mut s = if same_category { 3.0 } else { 0.0 };
    if a.series == b.series {
        s += 0.5;
    }
    if let (Some(x), Some(y)) = (a.year, b.year) {
        if x / 10 == y / 10 {
            s += 1.0;
        }
    }
    if same_genre {
        s += 2.0;
    }
    s
}

/// Perfil pequeno; processar candidatos não retém o catálogo inteiro.
/// A seleção conserva no máximo quatro candidatos por categoria, inclusive se `finish` pedir mais.
pub struct Ranker {
    signals: Vec<(Signal, f64)>,
    excluded: std::collections::HashSet<String>,
    best: Vec<Recommendation>,
    capacity: usize,
}

impl Ranker {
    pub fn new(signals: Vec<Signal>, now: i64, capacity: usize) -> Self {
        let excluded = signals
            .iter()
            .filter(|s| s.vote < 0 || s.fraction >= 0.9)
            .map(|s| s.id.clone())
            .collect();
        let mut signals: Vec<_> = signals
            .into_iter()
            .map(|mut s| {
                let w = signal_weight(&s, now);
                s.attributes.category = normalize_category(&s.attributes.category);
                (s, w)
            })
            .filter(|(_, w)| w.abs() > 0.0001)
            .collect();
        signals.sort_by(|a, b| {
            b.1.abs()
                .total_cmp(&a.1.abs())
                .then_with(|| a.0.id.cmp(&b.0.id))
        });
        signals.truncate(64);
        Self {
            signals,
            excluded,
            best: Vec::new(),
            capacity,
        }
    }
    /// Categorias com contribuição positiva, ordenadas pela força do perfil.
    pub fn top_categories(&self, limit: usize) -> Vec<(String, f64)> {
        let mut sums = HashMap::<String, f64>::new();
        for (signal, weight) in &self.signals {
            if !signal.attributes.category.is_empty() {
                *sums.entry(signal.attributes.category.clone()).or_default() += weight;
            }
        }
        let mut result: Vec<_> = sums
            .into_iter()
            .filter(|(_, weight)| *weight > 0.0)
            .collect();
        result.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        result.truncate(limit);
        result
    }

    /// Gêneros presentes nos sinais positivos efetivamente retidos no perfil.
    pub fn positive_genres(&self) -> Vec<u32> {
        let mut genres: Vec<_> = self.signals.iter().filter(|(_, weight)| *weight > 0.0)
            .flat_map(|(signal, _)| signal.attributes.genres.iter().copied()).collect();
        genres.sort_unstable();
        genres.dedup();
        genres
    }

    pub fn exclude(&mut self, id: String) {
        self.excluded.insert(id);
    }

    pub fn has_signals(&self) -> bool {
        !self.signals.is_empty()
    }

    pub fn push(&mut self, mut candidate: Candidate) {
        if self.capacity == 0 || self.signals.is_empty() || self.excluded.contains(&candidate.id) {
            return;
        }
        candidate.attributes.category = normalize_category(&candidate.attributes.category);
        let mut score = 0.0;
        let mut explanation: Option<(&str, f64)> = None;
        for (signal, weight) in &self.signals {
            if signal.id == candidate.id {
                continue;
            }
            let contribution = similarity(&candidate.attributes, &signal.attributes) * weight;
            score += contribution;
            if signal.fraction > 0.0
                && contribution > 0.0
                && explanation.as_ref().is_none_or(|(_, x)| contribution > *x)
            {
                explanation = Some((&signal.title, contribution));
            }
        }
        if score <= 0.0 {
            return;
        }
        // Nota é apenas desempate de qualidade e não cria afinidade sozinha.
        score += candidate
            .attributes
            .rating
            .filter(|r| r.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 10.0)
            * 0.001;
        let row = Recommendation {
            id: candidate.id,
            score,
            because: explanation.map(|(title, _)| title.to_string()),
            category: candidate.attributes.category,
        };
        // Limitar já durante a seleção impede uma categoria numerosa de ocupar todo o buffer.
        let same: Vec<usize> = self
            .best
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (r.category == row.category).then_some(i))
            .collect();
        if same.len() >= 4 {
            let last = *same.last().expect("categoria não vazia");
            let previous = &self.best[last];
            if previous.score > row.score || (previous.score == row.score && previous.id <= row.id)
            {
                return;
            }
            self.best.remove(last);
        }
        let at = self
            .best
            .partition_point(|r| r.score > row.score || (r.score == row.score && r.id <= row.id));
        self.best.insert(at, row);
        if self.best.len() > self.capacity {
            self.best.pop();
        }
    }
    pub fn finish(self, max_per_category: usize) -> Vec<Recommendation> {
        let mut counts = HashMap::new();
        self.best
            .into_iter()
            .filter(|r| {
                let n = counts.entry(r.category.clone()).or_insert(0usize);
                if *n >= max_per_category {
                    false
                } else {
                    *n += 1;
                    true
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn attrs(category: &str) -> Attributes {
        Attributes {
            category: category.into(),
            year: Some(2021),
            ..Attributes::default()
        }
    }
    fn signal() -> Signal {
        Signal {
            id: "a".into(),
            title: "Filme A".into(),
            attributes: attrs("FILMES | Ação"),
            fraction: 1.0,
            at: 0,
            favorite: false,
            vote: 0,
        }
    }
    #[test]
    fn decay_and_profile() {
        let s = signal();
        assert_eq!(signal_weight(&s, 0), 3.0);
        assert_eq!(signal_weight(&s, 30 * 86400), 1.5);
        let mut r = Ranker::new(vec![s], 0, 10);
        r.push(Candidate {
            id: "b".into(),
            attributes: attrs("ação"),
        });
        let result = r.finish(2);
        assert_eq!(result[0].score, 13.5);
        assert_eq!(result[0].because.as_deref(), Some("Filme A"));
    }
    #[test]
    fn exclusions_and_diversity() {
        let s = signal();
        let mut negative = s.clone();
        negative.id = "c".into();
        negative.vote = -1;
        let mut r = Ranker::new(vec![s, negative], 0, 10);
        for id in ["a", "b", "c", "d"] {
            r.push(Candidate {
                id: id.into(),
                attributes: attrs("Ação"),
            });
        }
        let result = r.finish(1);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "b");
    }
    #[test]
    fn generos_positivos_respeitam_os_sinais_retidos() {
        let mut positive = signal();
        positive.attributes.genres = vec![28, 12, 28];
        let mut negative = signal();
        negative.id = "negativo".into();
        negative.fraction = 0.0;
        negative.vote = -1;
        negative.attributes.genres = vec![99];
        let ranker = Ranker::new(vec![positive, negative], 0, 10);
        assert_eq!(ranker.positive_genres(), vec![12, 28]);
    }
    #[test]
    fn exige_categoria_ou_genero_e_nao_recomenda_comedias() {
        let mut r = Ranker::new(vec![signal()], 0, 100);
        for i in 0..3 {
            r.push(Candidate {
                id: format!("action{i}"),
                attributes: attrs("Ação"),
            });
        }
        for i in 0..5000 {
            r.push(Candidate {
                id: format!("comedy{i}"),
                attributes: attrs("Comédia"),
            });
        }
        let result = r.finish(10);
        assert_eq!(result.len(), 3);
        assert!(result
            .iter()
            .all(|x| x.id.starts_with("action") && x.because.as_deref() == Some("Filme A")));
    }
    #[test]
    fn vazio_sem_categoria_nota_nan_e_limite_quatro() {
        let mut empty = Ranker::new(vec![], 0, 20);
        empty.push(Candidate {
            id: "x".into(),
            attributes: attrs("Ação"),
        });
        assert!(empty.finish(10).is_empty());
        assert!(Ranker::new(vec![signal()], 0, 20).finish(10).is_empty());
        let mut r = Ranker::new(vec![signal()], 0, 20);
        r.push(Candidate {
            id: "sem".into(),
            attributes: Attributes::default(),
        });
        for i in 0..5 {
            let mut a = attrs("Ação");
            a.year = None;
            a.rating = if i == 0 { Some(f64::NAN) } else { Some(8.0) };
            r.push(Candidate {
                id: format!("{i}"),
                attributes: a,
            });
        }
        let result = r.finish(20);
        assert_eq!(result.len(), 4);
        assert!(result.iter().all(|r| r.score.is_finite() && r.id != "sem"));
        assert!(!result.iter().any(|r| r.id == "0"));
    }
}
