// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Operações puras de organização de categorias.

use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryMove { Up, Down, Top }

/// Move blocos de categorias selecionadas preservando sua ordem relativa.
pub fn reorder(order: &mut [String], selected: &[String], movement: CategoryMove) {
    let selected: HashSet<&str> = selected.iter().map(String::as_str).collect();
    match movement {
        CategoryMove::Up => {
            for i in 1..order.len() {
                if selected.contains(order[i].as_str()) && !selected.contains(order[i - 1].as_str()) { order.swap(i - 1, i); }
            }
        }
        CategoryMove::Down => {
            for i in (0..order.len().saturating_sub(1)).rev() {
                if selected.contains(order[i].as_str()) && !selected.contains(order[i + 1].as_str()) { order.swap(i, i + 1); }
            }
        }
        CategoryMove::Top => {
            let mut sorted = Vec::with_capacity(order.len());
            sorted.extend(order.iter().filter(|id| selected.contains(id.as_str())).cloned());
            sorted.extend(order.iter().filter(|id| !selected.contains(id.as_str())).cloned());
            order.clone_from_slice(&sorted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ids(values: &[&str]) -> Vec<String> { values.iter().map(|v| (*v).into()).collect() }

    #[test]
    fn move_lotes_sem_inverter_ordem() {
        let mut items = ids(&["a", "b", "c", "d", "e"]);
        reorder(&mut items, &ids(&["b", "c", "e"]), CategoryMove::Up);
        assert_eq!(items, ids(&["b", "c", "a", "e", "d"]));
        reorder(&mut items, &ids(&["b", "c", "e"]), CategoryMove::Down);
        assert_eq!(items, ids(&["a", "b", "c", "d", "e"]));
        reorder(&mut items, &ids(&["b", "e"]), CategoryMove::Top);
        assert_eq!(items, ids(&["b", "e", "a", "c", "d"]));
    }
}
