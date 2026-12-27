// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Ações da biblioteca do usuário no casco fino: pastas de favoritos, catch-up, desfazer do histórico,
//! sugestões da tela inicial e diagnóstico das listas, com o formato JSON do motor wasm.

use super::*;

/// Sugestões pedidas ao banco para a fileira da tela inicial.
const HOME_RECOMMENDATIONS: u32 = 30;

impl Engine {
    /// `None` quando o método não é da biblioteca.
    pub(super) fn web_library(&self, method: &str, a: &[Value]) -> Option<Result<String, String>> {
        Some(match method {
            "favorite_folders" => self.web_favorite_folders(),
            "favorite_folder_items" => self.web_favorite_folder_items(arg_str(a, 0)),
            "favorite_folder_create" => self
                .require_web_profile_unlocked()
                .and_then(|()| self.favorite_folder_create(arg_str(a, 0), arg_str(a, 1)).map(|()| undef()).map_err(web_err)),
            "favorite_folder_rename" => self
                .require_web_profile_unlocked()
                .and_then(|()| self.favorite_folder_rename(arg_str(a, 0), arg_str(a, 1)).map(|()| undef()).map_err(web_err)),
            "favorite_folder_delete" => self
                .require_web_profile_unlocked()
                .and_then(|()| self.favorite_folder_delete(arg_str(a, 0)).map(|()| undef()).map_err(web_err)),
            "favorite_folder_transfer" => self.require_web_profile_unlocked().and_then(|()| {
                self.web_favorite_refs(&arg_str(a, 2)).and_then(|items| {
                    let origin = Some(arg_str(a, 0)).filter(|id| !id.is_empty());
                    self.favorite_folder_transfer(origin, arg_str(a, 1), items, arg_bool(a, 3))
                        .map(|()| undef())
                        .map_err(web_err)
                })
            }),
            "favorite_folder_remove" => self.require_web_profile_unlocked().and_then(|()| {
                self.web_favorite_refs(&arg_str(a, 1)).and_then(|items| {
                    self.favorite_folder_remove(arg_str(a, 0), items).map(|()| undef()).map_err(web_err)
                })
            }),
            "clear_epg" => self.web_clear_epg(),
            "catchup_url" => self.web_catchup_url(&arg_str(a, 0), arg_f64(a, 1) as i64, arg_f64(a, 2) as i64),
            "take_last_channel" => Ok(s(self.web_take_last_channel(&arg_str(a, 0)))),
            "restore_last_channel" => {
                self.web_restore_last_channel(&arg_str(a, 0));
                Ok(undef())
            }
            // O banco nativo guarda só o instante da marca; posição e duração não entram nas sugestões.
            "restore_recommendation_history" => {
                self.web_dispatch("set_recommendation_watched", &[json!(arg_str(a, 0)), json!(true), json!(arg_f64(a, 3))])
            }
            // O nativo calcula tudo de uma vez: não há lotes para a página percorrer.
            "recommendations_begin" => Ok(b(!self.anonymous() && self.rt.pending_profile_id().is_none())),
            "recommendations_total" | "recommendations_step" => Ok(n(0.0)),
            "recommendations_finish" => self.web_recommendations(),
            "source_health" => Ok(s(iptv_core::source_status::health(
                arg_bool(a, 0),
                arg_opt_f64(a, 1).map(|secs| secs as i64),
                arg_bool(a, 2),
                arg_opt_f64(a, 3).map(|hours| hours.max(0.0) as u32),
                arg_f64(a, 4) as i64,
            )
            .as_str())),
            "sanitize_source_error" => Ok(s(iptv_core::source_status::sanitize_error(&arg_str(a, 0)))),
            "avatar_search_results" => serde_json::to_string(&iptv_core::avatar::search_results(&arg_str(a, 0)))
                .map(s)
                .map_err(|e| e.to_string()),
            _ => return None,
        })
    }

    /// "Limpar cache" das configurações: apaga o guia guardado de cada fonte.
    fn web_clear_epg(&self) -> Result<String, String> {
        if !self.web_sensitive_allowed() {
            return Ok(undef());
        }
        for source in self.epg_sources().map_err(web_err)? {
            self.clear_epg_source_cache(source.id).map_err(web_err)?;
        }
        Ok(undef())
    }

    fn require_web_profile_unlocked(&self) -> Result<(), String> {
        if self.rt.pending_profile_id().is_some() {
            return Err("PIN necessário".into());
        }
        Ok(())
    }

    fn web_favorite_folders(&self) -> Result<String, String> {
        if self.rt.pending_profile_id().is_some() {
            return Ok(s("[]"));
        }
        let folders = self.favorite_folders().map_err(web_err)?;
        let list: Vec<Value> =
            folders.iter().map(|f| json!({"id": f.id, "name": f.name, "count": f.count})).collect();
        Ok(s(Value::Array(list).to_string()))
    }

    fn web_favorite_folder_items(&self, folder: String) -> Result<String, String> {
        if self.rt.pending_profile_id().is_some() {
            return Err("PIN necessário".into());
        }
        let mut items = self.favorite_folder_items(folder).map_err(web_err)?;
        items.retain(|m| self.web_item_visible(m));
        let kinds = self.web_source_kinds();
        Ok(s(Value::Array(items.iter().map(|m| item_json_for(m, &kinds, None)).collect()).to_string()))
    }

    fn web_favorite_refs(&self, ids_json: &str) -> Result<Vec<FavoriteRef>, String> {
        let ids: Vec<String> = serde_json::from_str(ids_json).map_err(|e| format!("ids inválidos: {e}"))?;
        ids.iter()
            .map(|id| {
                self.web_lookup(id)
                    .filter(|m| self.web_item_visible(m))
                    .map(|m| FavoriteRef { source_id: m.source_id, kind: m.kind, item_id: m.id })
                    .ok_or_else(|| "item indisponível".to_string())
            })
            .collect()
    }

    fn web_catchup_url(&self, id: &str, start: i64, stop: i64) -> Result<String, String> {
        let channel = self
            .web_lookup(id)
            .filter(|m| m.kind == MediaKind::Live && self.web_item_visible(m))
            .ok_or("canal indisponível")?;
        self.catchup_url(channel.source_id, channel.id, start, stop).map(|info| s(info.url)).map_err(web_err)
    }

    /// Devolve o que foi tirado, para o desfazer: texto vazio quando o canal não era o último.
    fn web_take_last_channel(&self, id: &str) -> String {
        if self.rt.pending_profile_id().is_some() {
            return String::new();
        }
        let (source, raw_id) = decode_source_id(id);
        self.rt
            .take_last_channel(source.unwrap_or(""), raw_id)
            .and_then(|channel| serde_json::to_string(&(self.profile_id(), channel)).ok())
            .unwrap_or_default()
    }

    fn web_restore_last_channel(&self, data: &str) {
        if self.rt.pending_profile_id().is_some() {
            return;
        }
        if let Ok((profile, channel)) = serde_json::from_str::<(i64, iptv_core::model::Channel)>(data) {
            if profile == self.profile_id() {
                self.rt.restore_last_channel(channel);
            }
        }
    }

    fn web_recommendations(&self) -> Result<String, String> {
        if self.anonymous() || self.rt.pending_profile_id().is_some() {
            return Ok(s("[]"));
        }
        let rows = self.recommendations(unix_now(), HOME_RECOMMENDATIONS).map_err(web_err)?;
        let kinds = self.web_source_kinds();
        let list = rows
            .iter()
            .filter(|row| self.web_item_visible(&row.item))
            .map(|row| item_json_for(&row.item, &kinds, None))
            .collect();
        Ok(s(Value::Array(list).to_string()))
    }
}
