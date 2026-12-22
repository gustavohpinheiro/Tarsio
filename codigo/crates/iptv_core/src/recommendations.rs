// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Recomendação local, independente de plataforma e de rede.
//!
//! O chamador alimenta candidatos em blocos para poder ceder a thread de interface entre eles.
use std::collections::{HashMap, HashSet};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

use crate::metadata::MediaMetadata;

#[derive(Debug, Clone, Default)]
pub struct Attributes {
    pub category: String,
    pub year: Option<i32>,
    pub series: bool,
    pub rating: Option<f64>,
    pub genres: Vec<u32>,
}

/// Elenco e direção de um título, já reduzidos a identificadores estáveis de pessoa.
///
/// Vem do TMDb (ou do provedor) que já foi recebido nos detalhes; nunca exige consulta extra.
/// Ficam ao lado de [`Attributes`] para os chamadores atuais continuarem compilando; os
/// pontos de entrada são [`Ranker::attach_credits`] (sinais) e [`Ranker::push_with_credits`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credits {
    /// Atores de maior destaque, ordenados e sem repetição.
    pub cast: Vec<u32>,
    /// Direção, ordenada e sem repetição.
    pub directors: Vec<u32>,
}

/// Quantos nomes do elenco entram no perfil (os primeiros créditos são os que definem o gosto).
pub const CREDITS_CAST_LIMIT: usize = 6;
/// Quantas pessoas da direção entram no perfil.
pub const CREDITS_DIRECTOR_LIMIT: usize = 3;
const DIRECTOR_AFFINITY: f64 = 1.0;
const CAST_AFFINITY: f64 = 0.4;
const CAST_AFFINITY_MAX_MATCHES: usize = 3;

/// Identificador estável (FNV-1a de 32 bits) do nome sem acentos, caixa ou pontuação.
pub fn person_id(name: &str) -> Option<u32> {
    let folded = name
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>();
    let mut words = folded.split_whitespace().peekable();
    words.peek()?;
    let mut hash = 0x811c_9dc5u32;
    for (i, word) in words.enumerate() {
        if i > 0 {
            hash ^= u32::from(b' ');
            hash = hash.wrapping_mul(0x0100_0193);
        }
        for byte in word.bytes() {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
    }
    Some(hash)
}

fn people_ids<'a>(names: impl IntoIterator<Item = &'a str>, limit: usize) -> Vec<u32> {
    let mut ids: Vec<u32> = Vec::new();
    for name in names {
        if ids.len() >= limit {
            break;
        }
        if let Some(id) = person_id(name) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids.sort_unstable();
    ids
}

impl Credits {
    /// Cada lista já deve estar na ordem de destaque; só os primeiros nomes são mantidos.
    pub fn from_names<'a>(
        cast: impl IntoIterator<Item = &'a str>,
        directors: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        Self {
            cast: people_ids(cast, CREDITS_CAST_LIMIT),
            directors: people_ids(directors, CREDITS_DIRECTOR_LIMIT),
        }
    }

    /// Reaproveita o que o TMDb ou o provedor já entregaram nos detalhes do título.
    pub fn from_metadata(meta: &MediaMetadata) -> Self {
        Self::from_names(
            meta.cast.iter().map(|c| c.name.as_str()),
            meta.directors.iter().map(String::as_str),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.cast.is_empty() && self.directors.is_empty()
    }

    /// Soma moderada: um diretor em comum vale 1,0 e cada ator em comum vale 0,4 (no máximo três).
    pub fn affinity(&self, other: &Self) -> f64 {
        let director = if shared(&self.directors, &other.directors) > 0 {
            DIRECTOR_AFFINITY
        } else {
            0.0
        };
        let cast = shared(&self.cast, &other.cast).min(CAST_AFFINITY_MAX_MATCHES);
        director + cast as f64 * CAST_AFFINITY
    }
}

/// Interseção de duas listas ordenadas.
fn shared(a: &[u32], b: &[u32]) -> usize {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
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

fn fold_name(name: &str) -> String {
    name.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Remove acentos e caixa; prefixos de tipo antes de separadores são ignorados.
///
/// Versão sem contexto, mantida para quem não conhece a lista de categorias; ela corta o
/// prefixo sempre. Prefira [`CategoryNormalizer`], que segue a regra da interface.
pub fn normalize_category(category: &str) -> String {
    let s = category.trim();
    let rest = s
        .split_once('|')
        .or_else(|| s.split_once(':'))
        .or_else(|| s.split_once(" - "))
        .map_or(s, |(_, r)| r.trim());
    fold_name(rest)
}

/// Separa `PREFIXO | resto`, como `ui/catnames.ts` e `CategoryNames.kt` (separadores `|`, `:` e
/// ` - `/` – `). Devolve `None` sem separador, com prefixo vazio ou com resto vazio.
fn split_prefix(name: &str) -> Option<(&str, &str)> {
    let skip_space = |from: usize| {
        name[from..]
            .char_indices()
            .find(|(_, c)| !c.is_whitespace())
            .map_or(name.len(), |(i, _)| from + i)
    };
    for (start, _) in name.char_indices() {
        // Primeira alternativa: espaços opcionais, `|` ou `:`, espaços opcionais.
        let at = skip_space(start);
        let end = match name[at..].chars().next() {
            Some(c @ ('|' | ':')) => Some(skip_space(at + c.len_utf8())),
            // Segunda: espaço obrigatório, travessão e espaço obrigatório.
            Some(c @ ('-' | '–')) if at > start => {
                let after = at + c.len_utf8();
                let next = skip_space(after);
                (next > after).then_some(next)
            }
            _ => None,
        };
        if let Some(end) = end {
            if start == 0 {
                return None;
            }
            let rest = name[end..].trim();
            return (!rest.is_empty()).then_some((&name[..start], rest));
        }
    }
    None
}

/// Prefixos de categoria que a interface esconde: repetidos em pelo menos três categorias e em
/// 40% da lista (`displayCategoryNames`).
fn common_prefixes<'a>(names: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    let mut total = 0usize;
    let mut freq: HashMap<String, usize> = HashMap::new();
    for name in names {
        total += 1;
        if let Some((prefix, _)) = split_prefix(name) {
            *freq.entry(fold_name(prefix)).or_default() += 1;
        }
    }
    freq.into_iter()
        .filter(|(_, n)| *n >= 3 && *n as f64 >= total as f64 * 0.4)
        .map(|(prefix, _)| prefix)
        .collect()
}

/// Normalização de categoria idêntica à da interface: o prefixo só some quando ele é comum na
/// lista de filmes ou de séries; caso contrário "Esportes: Futebol" continua inteiro.
#[derive(Debug, Clone, Default)]
pub struct CategoryNormalizer {
    movies: HashSet<String>,
    series: HashSet<String>,
}

impl CategoryNormalizer {
    /// Recebe os nomes que a interface exibiria em cada lista (filmes e séries separadamente).
    pub fn new<'a>(
        movies: impl IntoIterator<Item = &'a str>,
        series: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        Self {
            movies: common_prefixes(movies),
            series: common_prefixes(series),
        }
    }

    pub fn normalize(&self, category: &str, series: bool) -> String {
        let common = if series { &self.series } else { &self.movies };
        let name = category.trim();
        let chosen = match split_prefix(name) {
            Some((prefix, rest)) if common.contains(&fold_name(prefix)) => rest,
            _ => name,
        };
        fold_name(chosen)
    }
}

/// Uma reprodução completa vale 3; parcial vale até 1,5; favorito e voto positivo somam 1 e 3.
/// O voto negativo subtrai 4. A contribuição decai pela metade a cada 30 dias.
pub fn signal_weight(signal: &Signal, now: i64) -> f64 {
    weight_of(signal.fraction, signal.favorite, signal.vote, signal.at, now)
}

/// Mesma conta de [`signal_weight`] a partir dos dados soltos, para estimar o peso de um sinal
/// antes de montar seus atributos (perfis grandes só precisam resolver os mais fortes).
pub fn weight_of(fraction: f64, favorite: bool, vote: i8, at: i64, now: i64) -> f64 {
    let fraction = fraction.clamp(0.0, 1.0);
    let watched = if fraction >= 0.9 { 3.0 } else { 1.5 * fraction };
    let raw = watched
        + if favorite { 1.0 } else { 0.0 }
        + f64::from(vote.clamp(-1, 1)) * if vote < 0 { 4.0 } else { 3.0 };
    raw * 2f64.powf(-((now.saturating_sub(at).max(0) as f64) / (30.0 * 86400.0)))
}

fn similarity(a: &Attributes, ac: &Credits, b: &Attributes, bc: &Credits) -> f64 {
    let same_genre = a.genres.iter().any(|g| b.genres.contains(g));
    let same_category = !a.category.is_empty() && a.category == b.category;
    let credits = if ac.is_empty() || bc.is_empty() {
        0.0
    } else {
        ac.affinity(bc)
    };
    if !same_genre && !same_category && credits <= 0.0 {
        return 0.0;
    }
    let mut s = credits;
    if same_category {
        s += 3.0;
    }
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
    /// Elenco e direção de cada sinal retido, na mesma ordem de `signals`.
    credits: Vec<Credits>,
    excluded: std::collections::HashSet<String>,
    best: Vec<Recommendation>,
    capacity: usize,
    normalizer: Option<CategoryNormalizer>,
}

impl Ranker {
    pub fn new(signals: Vec<Signal>, now: i64, capacity: usize) -> Self {
        Self::with_normalizer(signals, now, capacity, None)
    }

    /// Com `normalizer`, as categorias seguem a regra da interface; sem ele vale a versão legada.
    pub fn with_normalizer(
        signals: Vec<Signal>,
        now: i64,
        capacity: usize,
        normalizer: Option<CategoryNormalizer>,
    ) -> Self {
        let excluded = signals
            .iter()
            .filter(|s| s.vote < 0 || s.fraction >= 0.9)
            .map(|s| s.id.clone())
            .collect();
        let mut signals: Vec<_> = signals
            .into_iter()
            .map(|mut s| {
                let w = signal_weight(&s, now);
                s.attributes.category = normalize_with(&normalizer, &s.attributes);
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
            credits: vec![Credits::default(); signals.len()],
            signals,
            excluded,
            best: Vec::new(),
            capacity,
            normalizer,
        }
    }

    /// Associa elenco e direção aos sinais retidos; `lookup` só é chamado para os até 64 sinais
    /// que sobraram, então consultas ao armazenamento ficam limitadas.
    pub fn attach_credits(&mut self, mut lookup: impl FnMut(&str) -> Option<Credits>) {
        for ((signal, _), credits) in self.signals.iter().zip(self.credits.iter_mut()) {
            *credits = lookup(&signal.id).unwrap_or_default();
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

    /// Pessoas (elenco e direção) presentes nos sinais positivos retidos no perfil.
    pub fn positive_people(&self) -> Vec<u32> {
        let mut people: Vec<_> = self
            .signals
            .iter()
            .zip(&self.credits)
            .filter(|((_, weight), _)| *weight > 0.0)
            .flat_map(|(_, c)| c.cast.iter().chain(&c.directors).copied())
            .collect();
        people.sort_unstable();
        people.dedup();
        people
    }

    pub fn exclude(&mut self, id: String) {
        self.excluded.insert(id);
    }

    pub fn has_signals(&self) -> bool {
        !self.signals.is_empty()
    }

    pub fn push(&mut self, candidate: Candidate) {
        self.push_with_credits(candidate, &Credits::default());
    }

    pub fn push_with_credits(&mut self, mut candidate: Candidate, credits: &Credits) {
        if self.capacity == 0 || self.signals.is_empty() || self.excluded.contains(&candidate.id) {
            return;
        }
        candidate.attributes.category = normalize_with(&self.normalizer, &candidate.attributes);
        let mut score = 0.0;
        let mut explanation: Option<(&str, f64)> = None;
        for ((signal, weight), signal_credits) in self.signals.iter().zip(&self.credits) {
            if signal.id == candidate.id {
                continue;
            }
            let contribution =
                similarity(&candidate.attributes, credits, &signal.attributes, signal_credits)
                    * weight;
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

fn normalize_with(normalizer: &Option<CategoryNormalizer>, attributes: &Attributes) -> String {
    match normalizer {
        Some(n) => n.normalize(&attributes.category, attributes.series),
        None => normalize_category(&attributes.category),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{CastMember, MetadataKind};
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

    fn credits(cast: &[&str], directors: &[&str]) -> Credits {
        Credits::from_names(cast.iter().copied(), directors.iter().copied())
    }

    #[test]
    fn pessoa_ignora_acento_caixa_e_pontuacao() {
        assert_eq!(person_id("Fernanda Montenegro"), person_id("  FERNANDA  montenegro "));
        assert_eq!(person_id("Zoë Saldaña"), person_id("zoe saldana"));
        assert_eq!(person_id("Samuel L. Jackson"), person_id("samuel l jackson"));
        assert_ne!(person_id("Ana Silva"), person_id("Ana Souza"));
        assert_eq!(person_id("  .. "), None);
        assert_eq!(person_id(""), None);
    }

    #[test]
    fn creditos_vem_dos_detalhes_ja_recebidos() {
        let mut meta = MediaMetadata::empty(MetadataKind::Vod, 0);
        meta.cast = (0..10)
            .map(|i| CastMember {
                tmdb_id: None,
                name: format!("Ator {i}"),
                character: None,
                photo: None,
            })
            .collect();
        meta.directors = vec!["Dir Um".into(), "dir um".into(), "Dir Dois".into()];
        let c = Credits::from_metadata(&meta);
        assert_eq!(c.cast.len(), CREDITS_CAST_LIMIT);
        assert_eq!(c.directors.len(), 2);
        assert!(c.cast.windows(2).all(|w| w[0] < w[1]));
        assert!(Credits::from_metadata(&MediaMetadata::empty(MetadataKind::Vod, 0)).is_empty());
    }

    #[test]
    fn afinidade_de_elenco_e_direcao_e_moderada() {
        let a = credits(&["A", "B", "C", "D"], &["Diretor"]);
        assert_eq!(a.affinity(&credits(&["Z"], &["Outro"])), 0.0);
        assert!((a.affinity(&credits(&["A"], &[])) - 0.4).abs() < 1e-9);
        // diretor igual vale uma vez só e o elenco conta no máximo três nomes
        let both = credits(&["A", "B", "C", "D"], &["diretor", "Outro"]);
        assert!((a.affinity(&both) - (1.0 + 3.0 * 0.4)).abs() < 1e-9);
    }

    fn with_credits(c: Credits, id: &str) -> (Candidate, Credits) {
        (
            Candidate {
                id: id.into(),
                attributes: attrs("Outra"),
            },
            c,
        )
    }

    #[test]
    fn elenco_e_direcao_aproximam_titulos_de_categorias_diferentes() {
        let mut r = Ranker::new(vec![signal()], 0, 10);
        r.attach_credits(|id| (id == "a").then(|| credits(&["Atriz Um", "Ator Dois"], &["Diretora"])));
        for (cand, c) in [
            with_credits(credits(&["atriz um"], &[]), "so_elenco"),
            with_credits(credits(&[], &["DIRETORA"]), "so_direcao"),
            with_credits(credits(&["Estranho"], &["Outro"]), "sem_relacao"),
        ] {
            r.push_with_credits(cand, &c);
        }
        let result = r.finish(10);
        let ids: Vec<_> = result.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["so_direcao", "so_elenco"]);
        // Peso 3 do sinal: tipo igual (0,5) + década igual (1,0) + pessoa em comum.
        assert!((result[0].score - 3.0 * (0.5 + 1.0 + 1.0)).abs() < 1e-9);
        assert!((result[1].score - 3.0 * (0.5 + 1.0 + 0.4)).abs() < 1e-9);
        assert_eq!(result[0].because.as_deref(), Some("Filme A"));
    }

    #[test]
    fn pessoas_do_perfil_so_vem_de_sinais_positivos() {
        let mut negative = signal();
        negative.id = "n".into();
        negative.vote = -1;
        negative.fraction = 0.0;
        let mut r = Ranker::new(vec![signal(), negative], 0, 10);
        r.attach_credits(|id| {
            Some(if id == "a" { credits(&["Bom"], &["Dir"]) } else { credits(&["Ruim"], &[]) })
        });
        let mut expected = vec![person_id("Bom").unwrap(), person_id("Dir").unwrap()];
        expected.sort_unstable();
        assert_eq!(r.positive_people(), expected);
        // Quem divide elenco com um título rejeitado perde pontos.
        r.push_with_credits(
            Candidate { id: "x".into(), attributes: attrs("Outra") },
            &credits(&["ruim"], &[]),
        );
        assert!(r.finish(10).is_empty());
    }

    #[test]
    fn prefixo_so_some_quando_e_comum_como_na_interface() {
        let movies = [
            "FILMES | DRAMA E ROMANCE",
            "FILMES | AÇÃO",
            "FILMES | 4K",
            "FILMES | NACIONAIS",
            "LANÇAMENTOS",
        ];
        let n = CategoryNormalizer::new(movies, ["Esportes: Futebol", "Notícias", "Filmes HD"]);
        assert_eq!(n.normalize("FILMES | AÇÃO", false), "acao");
        assert_eq!(n.normalize("Ação", false), "acao");
        assert_eq!(n.normalize("  filmes |  drama   e romance ", false), "drama e romance");
        assert_eq!(n.normalize("LANÇAMENTOS", false), "lancamentos");
        // Nas séries o prefixo é raro; a interface mostra o nome completo e o recomendador também.
        assert_eq!(n.normalize("Esportes: Futebol", true), "esportes: futebol");
        // A versão legada continua cortando sempre.
        assert_eq!(normalize_category("Esportes: Futebol"), "futebol");
    }

    #[test]
    fn separadores_seguem_a_regex_da_interface() {
        assert_eq!(split_prefix("A | B"), Some(("A", "B")));
        assert_eq!(split_prefix("A: B"), Some(("A", "B")));
        assert_eq!(split_prefix("A - B"), Some(("A", "B")));
        assert_eq!(split_prefix("A – B"), Some(("A", "B")));
        assert_eq!(split_prefix("A-B"), None);
        assert_eq!(split_prefix("| B"), None);
        assert_eq!(split_prefix("A |"), None);
        assert_eq!(split_prefix("A | B | C"), Some(("A", "B | C")));
        assert_eq!(split_prefix("Sem separador"), None);
    }

    #[test]
    fn ranker_usa_o_normalizador_de_categorias_informado() {
        let names = ["FILMES | A", "FILMES | B", "FILMES | C", "FILMES | Ação"];
        let normalizer = CategoryNormalizer::new(names, []);
        let mut s = signal();
        s.attributes.category = "FILMES | Ação".into();
        let mut r = Ranker::with_normalizer(vec![s], 0, 10, Some(normalizer));
        assert_eq!(r.top_categories(5)[0].0, "acao");
        r.push(Candidate { id: "b".into(), attributes: attrs("Ação") });
        assert_eq!(r.finish(1)[0].category, "acao");
    }
}
