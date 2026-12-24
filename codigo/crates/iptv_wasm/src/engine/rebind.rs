// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! O que a pessoa assistiu e favoritou acompanha os itens quando a lista muda os ids (M3U: o id é o hash do
//! endereço). Só percorre o que ela já tocou. Filme, série e canal são reconhecidos como os favoritos (tvg-id
//! ou nome, grupo e tipo); episódio, por série, temporada e número. Só há troca quando a identidade era única
//! no catálogo antigo, é única no novo e o id de destino não existia; o resto fica guardado como está.

use super::*;
use iptv_core::favorites::{FavoriteIdentity, FavoriteKey};

/// `(série, temporada, número)` de um episódio.
pub type EpisodeCoords = (String, u32, u32);

/// `(id antigo, onde procurar)`, na ordem em que foi anotado.
pub type PendingEpisode = (String, String, u32, u32);

/// Episódios anotados à espera de a série carregar, o mesmo teto do histórico de episódios (uns 90 bytes cada,
/// até 180 KB, 360 KB em UTF-16). Passando disso saem os vistos há mais tempo.
const MAX_PENDING: usize = 2000;
/// Trocas recusadas que continuam recusadas depois de reabrir; passando disso saem as mais antigas.
const MAX_REFUSED: usize = 200;
/// Identidades anotadas: cada uma ocupa uns 200 bytes, então são uns 200 KB (400 KB em UTF-16) dos poucos MB
/// que a TV dá à página. Saem primeiro as de quem não é favorito e foi visto há mais tempo.
const MAX_HISTORY_KEYS: usize = 1000;

/// Quem é um item com histórico, anotado sem endereço nenhum antes de a lista ser atualizada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HistoryKey {
    Item(FavoriteKey),
    Episode { source: String, series: String, season: u32, number: u32 },
    /// Havia outro igual no catálogo: nunca é religado.
    Ambiguous { source: String },
}

impl HistoryKey {
    fn source(&self) -> &str {
        match self {
            HistoryKey::Item(key) => &key.source_id,
            HistoryKey::Episode { source, .. } | HistoryKey::Ambiguous { source } => source,
        }
    }
}

/// `(lista, id antigo, id recusado)`.
pub type RefusedMove = (String, String, String);

/// Quando cada item foi visto pela última vez, em qualquer perfil.
fn last_seen(user: &UserData) -> HashMap<&String, i64> {
    let mut seen: HashMap<&String, i64> = HashMap::new();
    let profiles = std::iter::once([&user.progress, &user.recommendation_history, &user.episode_history])
        .chain(user.profile_data.values().map(|d| [&d.progress, &d.recommendation_history, &d.episode_history]));
    for (id, entry) in profiles.flatten().flatten() {
        let at = seen.entry(id).or_default();
        *at = (*at).max(entry.at);
    }
    seen
}

fn series_of_episode(id: &str) -> Option<&str> {
    id.strip_prefix("ep:")?.rsplit_once(':').map(|(series, _)| series)
}

/// Junta em cada id novo o que estava no antigo, sem passar por cima de um progresso mais recente. Tira
/// tudo antes de pôr, para cadeias e trocas cruzadas não perderem nada.
fn move_entries(map: &mut HashMap<String, Progress>, moves: &HashMap<String, String>) {
    let taken: Vec<(&String, Progress)> = moves.iter().filter_map(|(old, new)| map.remove(old).map(|entry| (new, entry))).collect();
    for (new, entry) in taken {
        if map.get(new).is_none_or(|kept| kept.at < entry.at) {
            map.insert(new.clone(), entry);
        }
    }
}

fn move_favorites(favorites: &mut Vec<String>, keys: &mut HashMap<String, FavoriteKey>, folders: &mut iptv_core::favorites::FavoriteFolders, moves: &HashMap<String, String>) {
    let taken: Vec<(&String, FavoriteKey)> = moves.iter().filter_map(|(old, new)| keys.remove(old).map(|key| (new, key))).collect();
    keys.extend(taken.into_iter().map(|(new, key)| (new.clone(), key)));
    for id in favorites.iter_mut() {
        if let Some(new) = moves.get(id) {
            folders.rebind(id, new);
            id.clone_from(new);
        }
    }
    let mut seen = HashSet::new();
    favorites.retain(|id| seen.insert(id.clone()));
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

    fn unloaded_series<'a>(&self, series: impl Iterator<Item = &'a str>) -> String {
        let series: std::collections::BTreeSet<&str> =
            series.filter(|id| self.store.by_id.contains_key(*id) && self.store.episode_total(id).is_none()).collect();
        serde_json::to_string(&series).unwrap_or_else(|_| "[]".into())
    }

    /// Séries com episódio esperando religação cujos episódios ainda não foram carregados.
    pub fn pending_episode_series(&self) -> String {
        self.unloaded_series(self.user.pending_episodes.iter().map(|c| c.1.as_str()))
    }

    /// Séries M3U com histórico cujos episódios faltam carregar antes de anotar as identidades.
    pub fn history_series(&self) -> String {
        let providers = self.provider_sources();
        let ids = self.referenced_ids();
        self.unloaded_series(ids.iter().filter_map(|id| series_of_episode(id))
            .filter(|series| series.split(':').next().is_some_and(|source| !providers.contains(source))))
    }

    /// Anota quem é cada item com histórico do catálogo que está aqui; `true` se mudou algo a gravar.
    pub fn remember_identities(&mut self) -> bool {
        let providers = self.provider_sources();
        let ids = self.referenced_ids();
        let before = self.user.history_keys.clone();
        for source in self.source_ids().iter().filter(|source| !providers.contains(*source)) {
            let found = self.identify(&self.store, source, ids.iter(), &providers);
            self.note_identities(found);
        }
        self.user.history_keys.retain(|id, _| ids.contains(id));
        self.trim_history_keys();
        before != self.user.history_keys
    }

    /// Quem já teve um igual continua marcado: numa lista parcial o outro some e ele pareceria único.
    fn note_identities(&mut self, found: Vec<(String, HistoryKey)>) {
        for (id, key) in found {
            if !matches!(self.user.history_keys.get(&id), Some(HistoryKey::Ambiguous { .. })) {
                self.user.history_keys.insert(id, key);
            }
        }
    }

    fn trim_history_keys(&mut self) {
        let excess = self.user.history_keys.len().saturating_sub(MAX_HISTORY_KEYS);
        if excess == 0 {
            return;
        }
        let user = &self.user;
        let mut seen = last_seen(user);
        for id in user.favorites.iter().chain(user.profile_data.values().flat_map(|d| d.favorites.iter())) {
            seen.insert(id, i64::MAX);
        }
        let mut ranked: Vec<(i64, String)> = user.history_keys.keys().map(|id| (seen.get(id).copied().unwrap_or(0), id.clone())).collect();
        ranked.sort();
        for (_, id) in ranked.into_iter().take(excess) {
            self.user.history_keys.remove(&id);
        }
    }

    fn trim_pending(&mut self) {
        let excess = self.user.pending_episodes.len().saturating_sub(MAX_PENDING);
        if excess == 0 {
            return;
        }
        let mut pending = std::mem::take(&mut self.user.pending_episodes);
        let seen = last_seen(&self.user);
        pending.sort_by_cached_key(|entry| (seen.get(&entry.0).copied().unwrap_or(0), entry.0.clone()));
        pending.drain(..excess);
        self.user.pending_episodes = pending;
    }

    fn refused(&self, old: &str, new: &str) -> bool {
        self.user.refused_moves.iter().any(|(_, from, to)| from == old && to == new)
    }

    fn refuse(&mut self, source: &str, old: &str, new: &str) {
        if !self.refused(old, new) {
            self.user.refused_moves.push((source.into(), old.into(), new.into()));
            let excess = self.user.refused_moves.len().saturating_sub(MAX_REFUSED);
            self.user.refused_moves.drain(..excess);
        }
    }

    /// Sem espaço para gravar: o que só serve para religar ids é o primeiro a sair. As marcas de dúvida ficam,
    /// porque sem elas um favorito pode passar para um item de mesmo nome.
    pub fn drop_rebinding_aids(&mut self) {
        self.user.history_keys.retain(|_, key| matches!(key, HistoryKey::Ambiguous { .. }));
        self.user.id_aliases = Default::default();
    }

    fn provider_sources(&self) -> HashSet<String> {
        self.core.snapshot().sources.iter().filter(|s| s.kind == iptv_core::model::SourceKind::Xtream).map(|s| s.id.clone()).collect()
    }

    /// Todo id de item que os dados do usuário, de qualquer perfil, ou a casca guardam.
    fn referenced_ids(&self) -> HashSet<String> {
        let mut ids: HashSet<String> = self.tracked.keys().cloned().collect();
        let user = &self.user;
        let mut add = |favorites: &[String], progress: [&HashMap<String, Progress>; 3], uses: &[CacheUse], recommended: &[String], versions: &HashMap<String, String>| {
            ids.extend(favorites.iter().cloned());
            for map in progress {
                ids.extend(map.keys().cloned());
            }
            ids.extend(uses.iter().map(|u| u.id.clone()));
            ids.extend(recommended.iter().cloned());
            ids.extend(versions.values().cloned());
        };
        add(&user.favorites, [&user.progress, &user.recommendation_history, &user.episode_history], &user.cache_uses, &user.cache_recommendations, &user.version_choices);
        for data in user.profile_data.values() {
            add(&data.favorites, [&data.progress, &data.recommendation_history, &data.episode_history], &data.cache_uses, &data.cache_recommendations, &data.version_choices);
        }
        ids
    }

    /// Itens de `source` em `store` com cada uma das chaves procuradas; `None` = mais de um.
    fn matching(&self, store: &Store, source: &str, wanted: &HashSet<FavoriteKey>, providers: &HashSet<String>) -> HashMap<FavoriteKey, Option<String>> {
        let mut found: HashMap<FavoriteKey, Option<String>> = HashMap::new();
        if wanted.is_empty() {
            return found;
        }
        // nome e id do provedor primeiro: montar a chave inteira de cada um dos itens travaria a TV
        let (mut names, mut externals) = (HashSet::new(), HashSet::new());
        for key in wanted {
            match &key.identity {
                FavoriteIdentity::Provider(id) => externals.insert(id.as_str()),
                FavoriteIdentity::NameGroup { name, .. } => names.insert(name.as_str()),
            };
        }
        let provider = providers.contains(source) || store.accounts.contains_key(source);
        let mut folded = String::new();
        // direto nas listas (sem passar pelo índice), que é bem mais rápido com centenas de milhares de itens
        let live = store.live.iter().map(|c| (&c.id, &c.source_id, c.name.as_str(), c.tvg_id.as_deref()));
        let vod = store.vod.iter().map(|v| (&v.id, &v.source_id, v.title.as_str(), None));
        let series = store.series.iter().map(|s| (&s.id, &s.source_id, s.title.as_str(), None));
        for (id, from, name, tvg) in live.chain(vod).chain(series) {
            if from != source { continue; }
            let external = if provider { Some(id.as_str()) } else { tvg };
            match external.map(str::trim).filter(|e| !e.is_empty()) {
                Some(external) => if !externals.contains(external) { continue },
                None => {
                    iptv_core::epg::fold_into(name, &mut folded);
                    if !names.contains(folded.as_str()) { continue; }
                }
            }
            if let Some(key) = Self::favorite_key_for(store, id, providers) {
                if wanted.contains(&key) {
                    found.entry(key).and_modify(|value| if value.as_ref() != Some(id) { *value = None }).or_insert_with(|| Some(id.clone()));
                }
            }
        }
        found
    }

    /// Identidade dos ids que `store` conhece nesta fonte. Episódio de série não carregada fica de fora:
    /// sem a lista deles não dá para saber se é único.
    fn identify<'a>(&self, store: &Store, source: &str, ids: impl Iterator<Item = &'a String>, providers: &HashSet<String>) -> Vec<(String, HistoryKey)> {
        let prefix = format!("ep:{source}:");
        let mut out = Vec::new();
        let mut items: Vec<(&String, FavoriteKey)> = Vec::new();
        let mut episodes: HashMap<&str, Vec<&String>> = HashMap::new();
        for id in ids {
            if id.starts_with(&prefix) {
                if let Some(series) = series_of_episode(id) { episodes.entry(series).or_default().push(id); }
            } else if let Some(key) = Self::favorite_key_for(store, id, providers).filter(|key| key.source_id == source) {
                items.push((id, key));
            }
        }
        let wanted: HashSet<FavoriteKey> = items.iter().map(|(_, key)| key.clone()).collect();
        let found = self.matching(store, source, &wanted, providers);
        out.extend(items.into_iter().map(|(id, key)| {
            let unique = found.get(&key).is_some_and(Option::is_some);
            (id.clone(), if unique { HistoryKey::Item(key) } else { HistoryKey::Ambiguous { source: source.into() } })
        }));
        for (series, ids) in episodes {
            let Some(all) = store.episodes_of(series) else { continue };
            for id in ids {
                let Some(episode) = all.iter().find(|e| &e.id == id) else { continue };
                let same = all.iter().filter(|e| e.season == episode.season && e.number == episode.number).count();
                out.push((id.clone(), if same == 1 {
                    HistoryKey::Episode { source: source.into(), series: series.into(), season: episode.season, number: episode.number }
                } else {
                    HistoryKey::Ambiguous { source: source.into() }
                }));
            }
        }
        out
    }

    /// Favoritos, progresso e históricos seguem os itens para os ids do catálogo novo. O antigo é o que ainda
    /// está aqui; na abertura, sem ele, valem as identidades anotadas antes da atualização.
    pub(super) fn rebind_user_ids(&mut self, source: &str, new: &mut Store) {
        let referenced = self.referenced_ids();
        if referenced.is_empty() { return; }
        let providers = self.provider_sources();
        if new.by_id.is_empty() { new.prepare_favorite_identity_index(); }
        // favoritos sem chave (de versões anteriores) ganham a sua enquanto o item é conhecido
        let old = &self.store;
        let migrate = |favorites: &[String], keys: &mut HashMap<String, FavoriteKey>| {
            for id in favorites {
                if !keys.contains_key(id) {
                    if let Some(key) = Self::favorite_key_for(old, id, &providers).or_else(|| Self::favorite_key_for(new, id, &providers)) {
                        keys.insert(id.clone(), key);
                    }
                }
            }
        };
        migrate(&self.user.favorites, &mut self.user.favorite_keys);
        for data in self.user.profile_data.values_mut() { migrate(&data.favorites, &mut data.favorite_keys); }
        // ids do provedor não mudam com o endereço
        if providers.contains(source) || new.accounts.contains_key(source) { return; }

        let prefix = format!("ep:{source}:");
        let (episodes, items): (Vec<&String>, Vec<&String>) = referenced.iter().partition(|id| id.starts_with("ep:"));
        let missing: Vec<&String> = items.iter().copied().filter(|id| !new.by_id.contains_key(*id)).collect();
        let episodes: Vec<&String> = episodes.into_iter().filter(|id| id.starts_with(&prefix)).collect();
        if missing.is_empty() && episodes.is_empty() { return; }
        // o que foi anotado antes de baixar dispensa percorrer o catálogo antigo de novo na publicação
        self.identify_unknown(source, &missing, &providers);

        let identity = |user: &UserData, id: &str| {
            user.history_keys.get(id).cloned()
                .or_else(|| user.favorite_keys.get(id).or_else(|| user.profile_data.values().find_map(|d| d.favorite_keys.get(id))).cloned().map(HistoryKey::Item))
                .filter(|key| key.source() == source)
        };
        // só o que é desta lista conta: o das outras não está no catálogo novo e continua onde está
        let wanted: HashMap<&String, FavoriteKey> = missing.iter()
            .filter_map(|id| match identity(&self.user, id)? { HistoryKey::Item(key) => Some((*id, key)), _ => None })
            .collect();
        let candidates = self.matching(new, source, &wanted.values().cloned().collect(), &providers);
        let mut map: HashMap<String, String> = HashMap::new();
        for (id, key) in wanted {
            let Some(next) = candidates.get(&key).cloned().flatten() else { continue };
            // o destino já era outro item no catálogo antigo: recusado, também depois de reabrir
            if self.store.by_id.contains_key(&next) {
                self.refuse(source, id, &next);
            } else if !self.refused(id, &next) && !matches!(self.user.history_keys.get(&next), Some(HistoryKey::Ambiguous { .. })) {
                map.insert(id.clone(), next);
            }
        }

        if !episodes.is_empty() && (!map.is_empty() || self.addresses_changed(source, new, &items, &providers)) {
            self.identify_unknown(source, &episodes, &providers);
            let mut noted = Vec::new();
            for id in episodes {
                if let Some(HistoryKey::Episode { series, season, number, .. }) = identity(&self.user, id) {
                    noted.push((id.clone(), series, season, number));
                }
            }
            // uma vez por série: copiar os episódios a cada item anotado travaria a TV numa série longa
            let series: HashSet<&str> = noted.iter().map(|entry| entry.1.as_str()).collect();
            let old_ids = series.into_iter().filter_map(|sid| self.store.episodes_of(sid)).flat_map(|all| all.into_iter().map(|e| e.id)).collect();
            self.old_episode_ids.insert(source.to_string(), old_ids);
            let again: HashSet<&str> = noted.iter().map(|entry| entry.0.as_str()).collect();
            self.user.pending_episodes.retain(|pending| !again.contains(pending.0.as_str()));
            self.user.pending_episodes.append(&mut noted);
        }
        self.apply_rebound(source, map);
        self.trim_history_keys();
    }

    fn identify_unknown(&mut self, source: &str, ids: &[&String], providers: &HashSet<String>) {
        let unknown: Vec<&String> = ids.iter().copied().filter(|id| !self.user.history_keys.contains_key(*id)).collect();
        if !unknown.is_empty() {
            let found = self.identify(&self.store, source, unknown.into_iter(), providers);
            self.note_identities(found);
        }
    }

    /// Se os endereços desta lista mudaram (senha nova, por exemplo) sem que filme ou canal com histórico o
    /// mostre: só então os episódios, que podem não estar carregados, ficam anotados para conferir.
    fn addresses_changed(&self, source: &str, new: &Store, items: &[&String], providers: &HashSet<String>) -> bool {
        let old: Vec<&String> = self.store.vod.iter().filter(|v| v.source_id == source).map(|v| &v.id)
            .chain(self.store.live.iter().filter(|c| c.source_id == source).map(|c| &c.id))
            .take(200).collect();
        if !old.is_empty() {
            // itens saem de uma lista todo dia; endereço novo muda quase todos
            return old.iter().filter(|id| !new.by_id.contains_key(**id)).count() * 2 > old.len();
        }
        // sem o catálogo antigo: um filme ou canal desta lista com histórico continuar é o sinal de que nada mudou
        !items.iter().any(|id| new.by_id.get(*id).is_some_and(|(kind, _)| *kind != Kind::Series)
            && Self::favorite_key_for(new, id, providers).is_some_and(|key| key.source_id == source))
    }

    /// Aplica as trocas em todos os perfis e as anota para a casca e para o que chegar da conta.
    fn apply_rebound(&mut self, source: &str, mut map: HashMap<String, String>) {
        map.retain(|old, new| old != new);
        if map.is_empty() {
            return;
        }
        let apply = |progress: [&mut HashMap<String, Progress>; 3], uses: &mut [CacheUse], recommended: &mut [String], versions: &mut HashMap<String, String>| {
            for entries in progress {
                move_entries(entries, &map);
            }
            for id in uses.iter_mut().map(|u| &mut u.id).chain(recommended.iter_mut()).chain(versions.values_mut()) {
                if let Some(new) = map.get(id) {
                    id.clone_from(new);
                }
            }
        };
        let user = &mut self.user;
        apply([&mut user.progress, &mut user.recommendation_history, &mut user.episode_history], &mut user.cache_uses, &mut user.cache_recommendations, &mut user.version_choices);
        move_favorites(&mut user.favorites, &mut user.favorite_keys, &mut user.favorite_folders, &map);
        for data in user.profile_data.values_mut() {
            apply([&mut data.progress, &mut data.recommendation_history, &mut data.episode_history], &mut data.cache_uses, &mut data.cache_recommendations, &mut data.version_choices);
            move_favorites(&mut data.favorites, &mut data.favorite_keys, &mut data.favorite_folders, &map);
        }
        let taken: Vec<(&String, HistoryKey)> = map.iter().filter_map(|(old, new)| user.history_keys.remove(old).map(|key| (new, key))).collect();
        user.history_keys.extend(taken.into_iter().map(|(new, key)| (new.clone(), key)));
        let favorites: HashSet<&String> = user.favorites.iter().chain(user.profile_data.values().flat_map(|d| d.favorites.iter())).collect();
        user.id_aliases.record(source, &map, |id| favorites.iter().any(|f| f.as_str() == id));
        for new in self.rebound.values_mut() {
            if let Some(next) = map.get(new) {
                new.clone_from(next);
            }
        }
        self.rebound.extend(map);
        self.rebound.retain(|old, new| old != new);
        self.recommendation_revision += 1;
    }

    /// Religa os episódios anotados cujas séries já têm episódios carregados (todas, ou só `series`).
    pub(super) fn resolve_episodes(&mut self, series: Option<&str>) {
        let mut waiting: HashMap<String, Vec<(String, u32, u32)>> = HashMap::new();
        for (id, sid, season, number) in &self.user.pending_episodes {
            if series.is_none_or(|only| only == sid) {
                waiting.entry(sid.clone()).or_default().push((id.clone(), *season, *number));
            }
        }
        let mut done: HashSet<String> = HashSet::new();
        let mut maps: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut refusals = Vec::new();
        for (sid, pending) in waiting {
            let Some(episodes) = self.store.episodes_of(&sid) else { continue };
            let present: HashSet<&str> = episodes.iter().map(|e| e.id.as_str()).collect();
            let source = sid.split(':').next().unwrap_or_default().to_string();
            for (old, season, number) in pending {
                if present.contains(old.as_str()) {
                    done.insert(old);
                    continue;
                }
                let mut matches = episodes.iter().filter(|e| e.season == season && e.number == number);
                if let (Some(only), None) = (matches.next(), matches.next()) {
                    if self.old_episode_ids.get(&source).is_some_and(|ids| ids.contains(&only.id)) {
                        refusals.push((source.clone(), old, only.id.clone()));
                        continue;
                    }
                    if self.refused(&old, &only.id) { continue; }
                    done.insert(old.clone());
                    maps.entry(source.clone()).or_default().insert(old, only.id.clone());
                }
            }
        }
        self.user.pending_episodes.retain(|pending| !done.contains(&pending.0));
        for (source, map) in maps {
            self.apply_rebound(&source, map);
        }
        for (source, old, new) in refusals {
            self.refuse(&source, &old, &new);
        }
        // o teto vale para o que continua esperando, não para o que já pôde ser religado
        self.trim_pending();
    }

    /// A lista foi excluída: nada dela fica anotado.
    pub(super) fn forget_rebinding(&mut self, source: &str) {
        let prefix = format!("ep:{source}:");
        self.user.pending_episodes.retain(|pending| !pending.0.starts_with(&prefix));
        self.user.history_keys.retain(|_, key| key.source() != source);
        self.user.refused_moves.retain(|refused| refused.0 != source);
        self.user.id_aliases.remove_source(source);
    }
}
