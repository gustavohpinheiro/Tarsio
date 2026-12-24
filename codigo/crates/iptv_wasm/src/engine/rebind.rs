// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! O que a pessoa assistiu acompanha os itens quando a lista muda os ids (M3U: o id é o hash do endereço).
//!
//! Só percorre o que ela já tocou. Filme, série e canal são reconhecidos como os favoritos (tvg-id ou nome,
//! grupo e tipo); episódio, por série, temporada e número. Com mais de um candidato, nada muda, e o que não
//! foi religado continua guardado para quando a lista voltar.

use super::*;

/// `(série, temporada, número)` de um episódio.
pub type EpisodeCoords = (String, u32, u32);

/// Junta `old` em `new` sem passar por cima de um progresso mais recente.
fn move_entry(map: &mut HashMap<String, Progress>, old: &str, new: &str) {
    let Some(entry) = map.remove(old) else { return };
    if map.get(new).is_none_or(|kept| kept.at < entry.at) {
        map.insert(new.to_string(), entry);
    }
}

impl Engine {
    /// Ids que só a casca conhece (recentes, "assistido" marcado nela): `[[id, série, temporada, número]]`.
    pub fn set_tracked_ids(&mut self, json: &str) {
        let rows: Vec<(String, String, u32, u32)> = serde_json::from_str(json).unwrap_or_default();
        self.tracked = rows.into_iter().map(|(id, series, season, number)| (id, (!series.is_empty()).then_some((series, season, number)))).collect();
    }

    /// Trocas de id feitas desde a última chamada (`{"antigo": "novo"}`), para a casca repetir no que ela guarda.
    pub fn take_rebound_ids(&mut self) -> String {
        serde_json::to_string(&std::mem::take(&mut self.rebound)).unwrap_or_else(|_| "{}".into())
    }

    /// Séries com episódio esperando religação cujos episódios ainda não foram carregados.
    pub fn pending_episode_series(&self) -> String {
        let series: std::collections::BTreeSet<&str> = self.user.pending_episodes.values().map(|c| c.0.as_str())
            .filter(|id| self.store.by_id.contains_key(*id) && self.store.episode_total(id).is_none()).collect();
        serde_json::to_string(&series).unwrap_or_else(|_| "[]".into())
    }

    /// Todo id de item que os dados do usuário, de qualquer perfil, ou a casca guardam.
    pub(super) fn user_item_ids(&self) -> HashSet<String> {
        let mut ids: HashSet<String> = self.tracked.keys().cloned().collect();
        let user = &self.user;
        let mut add = |progress: [&HashMap<String, Progress>; 3], uses: &[CacheUse], recommended: &[String], versions: &HashMap<String, String>| {
            for map in progress {
                ids.extend(map.keys().cloned());
            }
            ids.extend(uses.iter().map(|u| u.id.clone()));
            ids.extend(recommended.iter().cloned());
            ids.extend(versions.values().cloned());
        };
        add([&user.progress, &user.recommendation_history, &user.episode_history], &user.cache_uses, &user.cache_recommendations, &user.version_choices);
        for data in user.profile_data.values() {
            add([&data.progress, &data.recommendation_history, &data.episode_history], &data.cache_uses, &data.cache_recommendations, &data.version_choices);
        }
        ids
    }

    /// Aplica as trocas em todos os perfis e as anota para a casca.
    pub(super) fn apply_rebound(&mut self, map: HashMap<String, String>) {
        if map.is_empty() {
            return;
        }
        let apply = |progress: [&mut HashMap<String, Progress>; 3], uses: &mut [CacheUse], recommended: &mut [String], versions: &mut HashMap<String, String>| {
            for entries in progress {
                for (old, new) in &map {
                    move_entry(entries, old, new);
                }
            }
            for id in uses.iter_mut().map(|u| &mut u.id).chain(recommended.iter_mut()).chain(versions.values_mut()) {
                if let Some(new) = map.get(id) {
                    id.clone_from(new);
                }
            }
        };
        let user = &mut self.user;
        apply([&mut user.progress, &mut user.recommendation_history, &mut user.episode_history], &mut user.cache_uses, &mut user.cache_recommendations, &mut user.version_choices);
        for data in user.profile_data.values_mut() {
            apply([&mut data.progress, &mut data.recommendation_history, &mut data.episode_history], &mut data.cache_uses, &mut data.cache_recommendations, &mut data.version_choices);
        }
        for new in self.rebound.values_mut() {
            if let Some(next) = map.get(new) {
                new.clone_from(next);
            }
        }
        self.rebound.extend(map);
        self.recommendation_revision += 1;
    }

    /// Anota série, temporada e número dos episódios de `source` que a pessoa tocou, enquanto ainda são conhecidos.
    pub(super) fn remember_episodes(&mut self, source: &str, ids: &HashSet<String>) {
        let prefix = format!("ep:{source}:");
        for id in ids.iter().filter(|id| id.starts_with(&prefix)) {
            let coords = self.tracked.get(id).cloned().flatten()
                .or_else(|| self.store.find_episode(id).map(|e| (e.series_id, e.season, e.number)));
            if let Some(coords) = coords {
                self.user.pending_episodes.insert(id.clone(), coords);
            }
        }
    }

    /// Religa os episódios anotados cujas séries já têm episódios carregados (todas, ou só `series`).
    pub(super) fn resolve_episodes(&mut self, series: Option<&str>) {
        let mut waiting: HashMap<String, Vec<(String, u32, u32)>> = HashMap::new();
        for (id, (sid, season, number)) in &self.user.pending_episodes {
            if series.is_none_or(|only| only == sid) {
                waiting.entry(sid.clone()).or_default().push((id.clone(), *season, *number));
            }
        }
        let mut map = HashMap::new();
        for (sid, pending) in waiting {
            let Some(episodes) = self.store.episodes_of(&sid) else { continue };
            let present: HashSet<&str> = episodes.iter().map(|e| e.id.as_str()).collect();
            for (old, season, number) in pending {
                if present.contains(old.as_str()) {
                    self.user.pending_episodes.remove(&old);
                    continue;
                }
                let mut matches = episodes.iter().filter(|e| e.season == season && e.number == number);
                if let (Some(only), None) = (matches.next(), matches.next()) {
                    self.user.pending_episodes.remove(&old);
                    map.insert(old, only.id.clone());
                }
            }
        }
        self.apply_rebound(map);
    }
}
