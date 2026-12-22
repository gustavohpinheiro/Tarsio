// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Identidade estável e operações de organização de favoritos.

use crate::model::CategoryKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteFolder {
    pub id: String,
    pub name: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FavoriteFolders {
    folders: Vec<FavoriteFolder>,
}

impl FavoriteFolders {
    pub fn list(&self) -> &[FavoriteFolder] { &self.folders }

    pub fn create(&mut self, id: &str, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if id.is_empty() || name.is_empty() || self.folders.iter().any(|f| f.id == id || f.name.eq_ignore_ascii_case(name)) {
            return Err("pasta inválida ou duplicada");
        }
        self.folders.push(FavoriteFolder { id: id.into(), name: name.into(), items: Vec::new() });
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if name.is_empty() || self.folders.iter().any(|f| f.id != id && f.name.eq_ignore_ascii_case(name)) {
            return Err("nome inválido ou duplicado");
        }
        self.folders.iter_mut().find(|f| f.id == id).ok_or("pasta inexistente")?.name = name.into();
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), &'static str> {
        let index = self.folders.iter().position(|f| f.id == id).ok_or("pasta inexistente")?;
        self.folders.remove(index);
        Ok(())
    }

    /// Copia ou move um lote; a origem é opcional para copiar da lista geral.
    pub fn transfer(&mut self, origin: Option<&str>, destination: &str, ids: &[String], move_items: bool) -> Result<(), &'static str> {
        if !self.folders.iter().any(|f| f.id == destination) { return Err("pasta inexistente"); }
        if let Some(origin) = origin {
            let source = self.folders.iter().find(|f| f.id == origin).ok_or("pasta inexistente")?;
            if ids.iter().any(|id| !source.items.contains(id)) { return Err("item ausente na origem"); }
            if move_items && origin == destination { return Ok(()); }
        } else if move_items { return Err("origem obrigatória para mover"); }
        let unique: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        if move_items {
            if let Some(from) = self.folders.iter_mut().find(|f| Some(f.id.as_str()) == origin) {
                from.items.retain(|item| !unique.contains(item.as_str()));
            }
        }
        let to = self.folders.iter_mut().find(|f| f.id == destination).expect("destino verificado");
        for id in ids {
            if !id.is_empty() && !to.items.contains(id) { to.items.push(id.clone()); }
        }
        Ok(())
    }

    pub fn remove(&mut self, folder: &str, ids: &[String]) -> Result<(), &'static str> {
        let f = self.folders.iter_mut().find(|f| f.id == folder).ok_or("pasta inexistente")?;
        let ids: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        f.items.retain(|item| !ids.contains(item.as_str()));
        Ok(())
    }

    pub fn remove_everywhere(&mut self, id: &str) {
        for f in &mut self.folders { f.items.retain(|item| item != id); }
    }

    pub fn rebind(&mut self, old: &str, new: &str) {
        for folder in &mut self.folders {
            for id in &mut folder.items { if id == old { *id = new.to_string(); } }
            let mut seen = std::collections::HashSet::new();
            folder.items.retain(|id| seen.insert(id.clone()));
        }
    }
}

/// Chave por fonte. Um identificador fornecido pelo provedor prevalece; sem ele,
/// usa nome e grupo normalizados e o tipo. Campos são serializados sem concatenação ambígua.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FavoriteKey {
    pub source_id: String,
    pub kind: CategoryKind,
    pub identity: FavoriteIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FavoriteIdentity {
    Provider(String),
    NameGroup { name: String, group: String },
}

pub fn favorite_key(source_id: &str, kind: CategoryKind, provider_id: Option<&str>, name: &str, group: Option<&str>) -> Option<FavoriteKey> {
    if source_id.is_empty() { return None; }
    let identity = match provider_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => FavoriteIdentity::Provider(id.to_string()),
        None => {
            let name = crate::epg::fold(name);
            if name.is_empty() { return None; }
            FavoriteIdentity::NameGroup { name, group: crate::epg::fold(group.unwrap_or("")) }
        }
    };
    Some(FavoriteKey { source_id: source_id.into(), kind, identity })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferencia_por_id_e_fallback_por_nome_tipo_grupo_e_fonte() {
        let key = favorite_key("s", CategoryKind::Live, Some(" 123 "), "Nome", Some("Grupo")).unwrap();
        assert_eq!(key, favorite_key("s", CategoryKind::Live, Some("123"), "Outro", None).unwrap());
        let a = favorite_key("s", CategoryKind::Vod, None, " AÇÃO ", Some("FÍLMES")).unwrap();
        assert_eq!(a, favorite_key("s", CategoryKind::Vod, None, "acao", Some("filmes")).unwrap());
        assert_ne!(a, favorite_key("s2", CategoryKind::Vod, None, "acao", Some("filmes")).unwrap());
        assert_ne!(a, favorite_key("s", CategoryKind::Series, None, "acao", Some("filmes")).unwrap());
        assert_ne!(a, favorite_key("s", CategoryKind::Vod, None, "acao", Some("outro")).unwrap());
        assert!(favorite_key("s", CategoryKind::Vod, None, " ", None).is_none());
    }

    #[test]
    fn pastas_copiam_movem_e_removem_lotes_sem_duplicar() {
        let mut f = FavoriteFolders::default();
        f.create("a", "Casa").unwrap();
        f.create("b", "Viagem").unwrap();
        let ids = vec!["1".into(), "2".into(), "1".into()];
        f.transfer(None, "a", &ids, false).unwrap();
        f.transfer(Some("a"), "b", &ids, false).unwrap();
        assert_eq!(f.list()[0].items, ["1", "2"]);
        assert_eq!(f.list()[1].items, ["1", "2"]);
        f.transfer(Some("a"), "b", &["1".into()], true).unwrap();
        assert_eq!(f.list()[0].items, ["2"]);
        assert_eq!(f.list()[1].items, ["1", "2"]);
        assert!(f.transfer(Some("a"), "x", &ids, true).is_err());
        assert_eq!(f.list()[0].items, ["2"]);
        f.remove_everywhere("2");
        assert!(f.list()[0].items.is_empty());
        f.rename("a", "Novo").unwrap();
        f.delete("a").unwrap();
        assert_eq!(f.list().len(), 1);
    }
}
