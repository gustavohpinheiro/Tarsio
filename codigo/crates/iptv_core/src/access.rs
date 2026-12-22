// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Política de acesso por perfil e categoria, independente da plataforma.

use crate::model::CategoryKind;
use serde::{Deserialize, Serialize};

/// Uma autorização identifica uma categoria dentro de uma fonte e de um tipo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryGrant {
    pub source_id: String,
    pub kind: CategoryKind,
    pub category_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChildPolicy {
    pub child: bool,
    pub allowed: Vec<CategoryGrant>,
}

impl ChildPolicy {
    pub fn allows(&self, source_id: &str, kind: CategoryKind, category_id: Option<&str>, parental_locked: bool) -> bool {
        category_allowed(self.child, &self.allowed, source_id, kind, category_id, parental_locked)
    }
}

/// Perfis infantis negam por padrão, inclusive itens sem categoria.
pub fn category_allowed(
    child: bool,
    grants: &[CategoryGrant],
    source_id: &str,
    kind: CategoryKind,
    category_id: Option<&str>,
    parental_locked: bool,
) -> bool {
    if child {
        category_id.is_some_and(|id| grants.iter().any(|g| {
            g.source_id == source_id && g.kind == kind && g.category_id == id
        }))
    } else {
        !parental_locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infantil_so_permite_categoria_exata_da_fonte_e_tipo() {
        let grants = vec![CategoryGrant { source_id: "a".into(), kind: CategoryKind::Vod, category_id: "kids".into() }];
        assert!(category_allowed(true, &grants, "a", CategoryKind::Vod, Some("kids"), true));
        assert!(!category_allowed(true, &grants, "b", CategoryKind::Vod, Some("kids"), false));
        assert!(!category_allowed(true, &grants, "a", CategoryKind::Live, Some("kids"), false));
        assert!(!category_allowed(true, &grants, "a", CategoryKind::Vod, Some("nova"), false));
        assert!(!category_allowed(true, &grants, "a", CategoryKind::Vod, None, false));
        assert!(!category_allowed(false, &[], "a", CategoryKind::Vod, Some("kids"), true));
    }
}
