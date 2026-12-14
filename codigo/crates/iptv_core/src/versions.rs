//! Identidade conservadora para versões de um título.
use crate::model::CategoryKind;

/// Retorna None quando falta ano ou quando o título e os metadados discordam.
pub fn title_key(kind: CategoryKind, title: &str, year: Option<i32>) -> Option<(CategoryKind, String, i32)> {
    let mut words: Vec<&str> = title.split_whitespace().collect();
    while words.last().is_some_and(|word| matches!(word.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_lowercase().as_str(), "sd" | "hd" | "fhd" | "uhd" | "4k" | "leg" | "dub")) { words.pop(); }
    let embedded = words.last().and_then(|word| {
        if !(word.starts_with('(') && word.ends_with(')') || word.starts_with('[') && word.ends_with(']')) { return None; }
        let trimmed = word.trim_matches(|c: char| !c.is_ascii_digit());
        (trimmed.len() == 4).then(|| trimmed.parse::<i32>().ok()).flatten().filter(|y| (1888..=2100).contains(y))
    });
    if embedded.is_some() { words.pop(); }
    if year.zip(embedded).is_some_and(|(a, b)| a != b) { return None; }
    let year = year.or(embedded)?;
    let normalized = crate::epg::fold(&words.join(" "));
    (!normalized.is_empty()).then_some((kind, normalized, year))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agrupa_so_titulo_ano_e_tipo_iguais() {
        let a = title_key(CategoryKind::Vod, "Árvore (2020) HD", None);
        assert_eq!(a, title_key(CategoryKind::Vod, "Arvore (2020) DUB", None));
        assert_ne!(a, title_key(CategoryKind::Vod, "Árvore (2021) HD", None));
        assert_ne!(a, title_key(CategoryKind::Series, "Árvore (2020) HD", None));
        assert_ne!(a, title_key(CategoryKind::Vod, "Outra árvore (2020) HD", None));
        assert_eq!(title_key(CategoryKind::Vod, "Árvore HD", None), None);
        assert_eq!(title_key(CategoryKind::Vod, "Árvore (2020) HD", Some(2021)), None);
        assert_ne!(title_key(CategoryKind::Vod, "Blade Runner 2049", Some(2017)), title_key(CategoryKind::Vod, "Blade Runner", Some(2049)));
    }
}
