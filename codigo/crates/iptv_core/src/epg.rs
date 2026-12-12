//! A4 — Normalização de nomes, casamento canal ↔ EPG e consultas de programação.

use std::collections::{HashMap, HashSet};

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::model::{Channel, Programme};

/// Limiar de similaridade (Jaccard de trigramas) para o casamento aproximado.
pub const FUZZY_THRESHOLD: f64 = 0.8;

const QUALITY_TOKENS: [&str; 10] = [
    "hd", "fhd", "4k", "uhd", "sd", "h265", "h264", "hevc", "+1", "+2",
];

/// Passo único: minúsculas, sem acentos, pontuação vira espaço, espaços colapsados.
fn fold_once(s: &str) -> String {
    let lowered: String = s.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    let lowered = lowered.to_lowercase();
    let mapped: String = lowered
        .chars()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fixpoint(s: &str, f: impl Fn(&str) -> String) -> String {
    let mut cur = f(s);
    for _ in 0..8 {
        let next = f(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

/// Dobra caixa e acentos e remove pontuação, preservando todas as palavras.
/// Usada na busca (onde "HD" é um termo legítimo).
pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return fold_ascii(s);
    }
    fixpoint(s, fold_once)
}

/// Caminho rápido para texto ASCII (equivale a `fold_once`, que já é idempotente nesse caso).
fn fold_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = false;
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push(' ');
            }
            pending = false;
            out.push(b.to_ascii_lowercase() as char);
        } else {
            pending = true;
        }
    }
    out
}

/// Remove prefixo de país (`BR:`, `|BR|`, `[BR]`) de um texto já em minúsculas.
fn strip_country_prefix(s: &str) -> &str {
    let s = s.trim_start();
    let cc = |t: &str| t.len() == 2 && t.bytes().all(|b| b.is_ascii_alphabetic());
    for (open, close) in [('|', '|'), ('[', ']'), ('(', ')')] {
        if let Some(rest) = s.strip_prefix(open) {
            if let Some(end) = rest.find(close) {
                if cc(rest[..end].trim()) {
                    return rest[end + 1..].trim_start();
                }
            }
        }
    }
    if let Some(i) = s.find(':') {
        if cc(s[..i].trim()) {
            return s[i + 1..].trim_start();
        }
    }
    s
}

fn normalize_once(s: &str) -> String {
    let lowered: String = s
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();
    let body = strip_country_prefix(&lowered);
    let spaced: String = body
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '+' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut out: Vec<String> = Vec::new();
    for tok in spaced.split_whitespace() {
        if QUALITY_TOKENS.contains(&tok) {
            continue;
        }
        out.extend(tok.split('+').filter(|t| !t.is_empty()).map(str::to_string));
    }
    out.join(" ")
}

/// Normalização de nome de canal (referência interna05 §5.2): minúsculas, sem acentos (NFKD),
/// sem prefixo de país, sem sufixos de qualidade (`HD`, `FHD`, `4K`, `UHD`, `SD`, `H265`,
/// `+1`), sem pontuação e com espaços colapsados. É idempotente: `N(N(x)) = N(x)`.
pub fn normalize(name: &str) -> String {
    fixpoint(name, normalize_once)
}

/// Conjunto de trigramas de caracteres (com um espaço de preenchimento em cada ponta).
fn trigrams(s: &str) -> HashSet<[char; 3]> {
    let padded: Vec<char> = std::iter::once(' ')
        .chain(s.chars())
        .chain(std::iter::once(' '))
        .collect();
    padded.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

/// Índice de Jaccard entre os trigramas de `a` e `b` (já normalizados).
pub fn jaccard(a: &str, b: &str) -> f64 {
    let (ta, tb) = (trigrams(a), trigrams(b));
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = (ta.len() + tb.len()) as f64 - inter;
    if union == 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// Canal declarado no EPG, reduzido ao necessário para o casamento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpgChannel {
    pub id: String,
    pub display_names: Vec<String>,
    /// Número de programas futuros (desempate).
    pub future_programs: usize,
}

impl From<&crate::xmltv::XmltvChannel> for EpgChannel {
    fn from(c: &crate::xmltv::XmltvChannel) -> Self {
        Self {
            id: c.id.clone(),
            display_names: c.display_names.clone(),
            future_programs: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    TvgId,
    Name,
    Fuzzy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMatch {
    pub channel_id: String,
    pub epg_id: String,
    pub kind: MatchKind,
}

/// Casa canais com canais de EPG: `tvg-id` > nome normalizado > Jaccard ≥ 0,8.
/// Empates são desfeitos pelo maior `future_programs` (depois pela ordem de entrada).
/// Só canais com casamento aparecem no resultado, na ordem de `channels`.
pub fn match_channels(channels: &[Channel], epg: &[EpgChannel]) -> Vec<ChannelMatch> {
    let better = |a: usize, b: usize| epg[a].future_programs > epg[b].future_programs;

    let mut by_id: HashMap<&str, usize> = HashMap::new();
    let mut by_id_lower: HashMap<String, usize> = HashMap::new();
    for (i, e) in epg.iter().enumerate() {
        by_id.entry(e.id.as_str()).or_insert(i);
        by_id_lower.entry(e.id.to_lowercase()).or_insert(i);
    }

    // nomes normalizados → melhor canal EPG; entradas para o índice de trigramas
    let mut by_name: HashMap<String, usize> = HashMap::new();
    struct NameEntry {
        epg_idx: usize,
        tri_len: usize,
    }
    let mut entries: Vec<NameEntry> = Vec::new();
    let mut postings: HashMap<[char; 3], Vec<usize>> = HashMap::new();
    for (i, e) in epg.iter().enumerate() {
        for n in e.display_names.iter().chain(std::iter::once(&e.id)) {
            let norm = normalize(n);
            if norm.is_empty() {
                continue;
            }
            match by_name.get(&norm) {
                Some(&cur) if !better(i, cur) => {}
                _ => {
                    by_name.insert(norm.clone(), i);
                }
            }
            let tri = trigrams(&norm);
            let eid = entries.len();
            entries.push(NameEntry {
                epg_idx: i,
                tri_len: tri.len(),
            });
            for t in tri {
                postings.entry(t).or_default().push(eid);
            }
        }
    }

    let mut out = Vec::new();
    for ch in channels {
        let mk = |idx: usize, kind: MatchKind| ChannelMatch {
            channel_id: ch.id.clone(),
            epg_id: epg[idx].id.clone(),
            kind,
        };
        // 1) tvg-id
        if let Some(tid) = ch.tvg_id.as_deref().filter(|t| !t.is_empty()) {
            if let Some(&i) = by_id
                .get(tid)
                .or_else(|| by_id_lower.get(&tid.to_lowercase()))
            {
                out.push(mk(i, MatchKind::TvgId));
                continue;
            }
        }
        // candidatos de nome
        let mut cands: Vec<String> = Vec::new();
        for n in [ch.tvg_name.as_deref(), Some(ch.name.as_str())]
            .into_iter()
            .flatten()
        {
            let norm = normalize(n);
            if !norm.is_empty() && !cands.contains(&norm) {
                cands.push(norm);
            }
        }
        // 2) nome normalizado
        if let Some(i) = cands.iter().find_map(|c| by_name.get(c).copied()) {
            out.push(mk(i, MatchKind::Name));
            continue;
        }
        // 3) similaridade
        let mut best: Option<(f64, usize)> = None;
        for c in &cands {
            let tri = trigrams(c);
            let mut shared: HashMap<usize, usize> = HashMap::new();
            for t in &tri {
                if let Some(list) = postings.get(t) {
                    for &eid in list {
                        *shared.entry(eid).or_default() += 1;
                    }
                }
            }
            for (eid, inter) in shared {
                let union = tri.len() + entries[eid].tri_len - inter;
                let score = inter as f64 / union as f64;
                if score < FUZZY_THRESHOLD {
                    continue;
                }
                let idx = entries[eid].epg_idx;
                let take = match best {
                    None => true,
                    Some((bs, bi)) => {
                        score > bs + 1e-12
                            || ((score - bs).abs() <= 1e-12
                                && (better(idx, bi) || (!better(bi, idx) && idx < bi)))
                    }
                };
                if take {
                    best = Some((score, idx));
                }
            }
        }
        if let Some((_, i)) = best {
            out.push(mk(i, MatchKind::Fuzzy));
        }
    }
    out
}

/// Ordena por início, corta sobreposições e remove programas de duração ≤ 0.
///
/// Opera sobre a grade de **um** canal. Se dois programas começam no mesmo instante,
/// prevalece o que aparece depois na entrada (ordenação estável).
pub fn normalize_schedule(list: &mut Vec<Programme>) {
    list.sort_by_key(|p| p.start);
    let mut out: Vec<Programme> = Vec::with_capacity(list.len());
    for p in list.drain(..) {
        if p.stop <= p.start {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.stop > p.start {
                last.stop = p.start;
            }
            if last.stop <= last.start {
                out.pop();
            }
        }
        out.push(p);
    }
    *list = out;
}

/// Programa em exibição em `now` (grade ordenada e normalizada), por busca binária.
pub fn current_program(list: &[Programme], now: i64) -> Option<&Programme> {
    let idx = list.partition_point(|p| p.start <= now);
    let p = list.get(idx.checked_sub(1)?)?;
    (now < p.stop).then_some(p)
}

/// Próximo programa após `now`.
pub fn next_program(list: &[Programme], now: i64) -> Option<&Programme> {
    list.get(list.partition_point(|p| p.start <= now))
}

/// Progresso ρ ∈ [0,1] do programa em `now`.
pub fn progress(p: &Programme, now: i64) -> f64 {
    let dur = (p.stop - p.start) as f64;
    if dur <= 0.0 {
        return 0.0;
    }
    (((now - p.start) as f64) / dur).clamp(0.0, 1.0)
}

/// Programas que intersectam a janela `[from, to)` (grade ordenada e normalizada).
pub fn window(list: &[Programme], from: i64, to: i64) -> &[Programme] {
    let lo = list.partition_point(|p| p.stop <= from);
    let hi = list.partition_point(|p| p.start < to);
    if lo >= hi {
        &[]
    } else {
        &list[lo..hi]
    }
}

/// Aplica ajuste em horas (`tvg-shift` do canal + ajuste global do usuário) aos instantes UTC.
pub fn apply_shift(list: &mut [Programme], channel_shift_h: f64, global_shift_h: f64) {
    let delta = ((channel_shift_h + global_shift_h) * 3600.0).round() as i64;
    for p in list {
        p.start += delta;
        p.stop += delta;
    }
}

/// Instante de exibição: `t_utc + (s + g)·3600 + Δfuso(t_utc)`, com `tz_offset_at`
/// devolvendo o deslocamento do fuso do aparelho **naquele instante** (respeita horário de verão).
pub fn display_instant(
    t_utc: i64,
    channel_shift_h: f64,
    global_shift_h: f64,
    tz_offset_at: impl Fn(i64) -> i64,
) -> i64 {
    t_utc + ((channel_shift_h + global_shift_h) * 3600.0).round() as i64 + tz_offset_at(t_utc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_a4_normalize_basico() {
        assert_eq!(normalize("BR: Canal Exemplo HD"), "Canal Exemplo");
        assert_eq!(normalize("|BR| São Paulo FHD +1"), "sao paulo");
    }
}
