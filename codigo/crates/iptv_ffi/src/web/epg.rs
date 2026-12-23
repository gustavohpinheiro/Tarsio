// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Guia de programação no casco fino: a página pede pelas mesmas chamadas do motor wasm; quem guarda as fontes,
//! baixa o XMLTV e casa os canais é o núcleo nativo.

use iptv_core::epg_topics::{SportModality, Topic};

use super::*;

impl Engine {
    /// `None` quando o método não é do guia.
    pub(super) fn web_epg(&self, method: &str, a: &[Value]) -> Option<Result<String, String>> {
        Some(match method {
            "epg_sources_json" => self.web_epg_sources(),
            "epg_add_source" => self.add_epg_source(arg_str(a, 0), arg_str(a, 1)).map_err(web_err).and_then(|created| {
                self.refresh_epg_source(created.id);
                self.web_epg_sources()
            }),
            "epg_set_source_enabled" => {
                let (id, enabled) = (arg_str(a, 0), arg_bool(a, 1));
                self.set_epg_source_enabled(id.clone(), enabled).map_err(web_err).and_then(|()| {
                    if enabled {
                        self.refresh_epg_source(id);
                    }
                    self.web_epg_sources()
                })
            }
            "epg_move_source" => self.move_epg_source(arg_str(a, 0), arg_f64(a, 1) as i32).map_err(web_err).and_then(|()| self.web_epg_sources()),
            "epg_set_source_offset" => self.set_epg_source_offset(arg_str(a, 0), arg_f64(a, 1) as i32).map_err(web_err).and_then(|_| self.web_epg_sources()),
            "epg_remove_source" => self.remove_epg_source(arg_str(a, 0)).map_err(web_err).and_then(|()| self.web_epg_sources()),
            "epg_clear_source_cache" => self.clear_epg_source_cache(arg_str(a, 0)).map_err(web_err).and_then(|()| self.web_epg_sources()),
            "epg_refresh_source" => {
                self.refresh_epg_source(arg_str(a, 0));
                Ok(undef())
            }
            "epg_refresh_all" => {
                self.refresh_epg();
                Ok(undef())
            }
            // a página só chama quando nada toca nem grava
            "epg_refresh_if_stale" => {
                self.rt.release_playback_hold();
                self.refresh_epg_if_stale();
                Ok(undef())
            }
            // antes e durante a reprodução ou gravação: derruba os downloads de fundo e adia os próximos
            "epg_hold" => {
                self.rt.hold_for_playback(5);
                Ok(undef())
            }
            "epg_channel_binding" => self.web_epg_binding(&arg_str(a, 0)),
            "epg_channel_candidates" => self.web_epg_candidates(&arg_str(a, 0), &arg_str(a, 1), arg_f64(a, 2) as usize),
            "set_channel_epg_override" => {
                let source = a.get(2).and_then(Value::as_str).map(str::to_string);
                self.set_channel_epg_override(arg_str(a, 0), source, arg_str(a, 1)).map_err(web_err).map(|()| undef())
            }
            "clear_channel_epg_override" => self.clear_channel_epg_override(arg_str(a, 0)).map_err(web_err).map(|()| undef()),
            // o nativo consulta direto no banco: não há índice a montar
            "epg_is_topic_index_ready" => Ok(b(true)),
            "epg_topic_now" => self.web_epg_topic(a),
            "epg_wishlist_json" => self.epg_wishlist().map_err(web_err).map(|list| s(json!(list).to_string())),
            "epg_add_wishlist" => self.add_epg_wishlist(arg_str(a, 0)).map_err(web_err).map(|list| s(json!(list).to_string())),
            "epg_remove_wishlist" => self.remove_epg_wishlist(arg_str(a, 0)).map_err(web_err).map(|list| s(json!(list).to_string())),
            "epg_mark_wishlist_seen" => self.mark_epg_wishlist_seen(arg_str(a, 0)).map_err(web_err).map(|()| undef()),
            "epg_wishlist_matches" => self.web_epg_wishlist_matches(),
            _ => return None,
        })
    }

    fn web_epg_sources(&self) -> Result<String, String> {
        let list = self.rt.read(|st| st.epg_sources()).map_err(store_err)?;
        serde_json::to_string(&list).map(s).map_err(|e| e.to_string())
    }

    /// Canais do guia nas fontes ligadas e canais da lista ativa casados com eles.
    pub(super) fn web_epg_counts(&self) -> (u64, u64) {
        let Ok(source_id) = self.active_source() else { return (0, 0) };
        self.rt.read(|st| {
            let channels = st.epg_sources().unwrap_or_default().iter().filter(|source| source.enabled).map(|source| source.channel_count).sum();
            // chamado a cada retrato: conta no banco; só compara aqui o que nunca foi comparado
            let matched = if st.epg_match_pending(&source_id).unwrap_or(false) {
                self.cached_bindings_for(st, &source_id, unix_now()).map_or(0, |bindings| bindings.len() as u64)
            } else {
                st.epg_binding_count(&source_id).unwrap_or(0)
            };
            (channels, matched)
        })
    }

    fn web_epg_binding(&self, channel_id: &str) -> Result<String, String> {
        let source_id = self.active_source().map_err(web_err)?;
        let now = unix_now();
        self.rt.read(|st| {
            let bindings = self.cached_bindings_for(st, &source_id, now).map_err(web_err)?;
            let Some(binding) = bindings.get(channel_id) else { return Ok(s("null")) };
            let manual = st.channel_epg_overrides(&source_id).map_err(store_err)?.contains_key(channel_id);
            let source_name = st.epg_sources().map_err(store_err)?.into_iter().find(|source| source.id == binding.epg_source_id).map(|source| source.name);
            let display_name = st
                .epg_candidates(&source_id, channel_id, Some(&binding.epg_channel_id), 50, now)
                .map_err(store_err)?
                .into_iter()
                .find(|candidate| candidate.epg_id == binding.epg_channel_id)
                .map(|candidate| candidate.display_name);
            Ok(s(json!({
                "source_id": binding.epg_source_id,
                "source_name": source_name,
                "epg_id": binding.epg_channel_id,
                "epg_display_name": display_name,
                "method": binding.rule,
                "rule": binding.rule,
                "timeshift_secs": binding.timeshift_secs,
                "is_manual": manual,
                "manual": manual,
            })
            .to_string()))
        })
    }

    fn web_epg_candidates(&self, channel_id: &str, query: &str, limit: usize) -> Result<String, String> {
        let source_id = self.active_source().map_err(web_err)?;
        let query = query.trim();
        let list = self
            .rt
            .read(|st| st.epg_candidates(&source_id, channel_id, (!query.is_empty()).then_some(query), limit.clamp(1, 200), unix_now()))
            .map_err(store_err)?;
        serde_json::to_string(&list).map(s).map_err(|e| e.to_string())
    }

    fn web_epg_topic(&self, a: &[Value]) -> Result<String, String> {
        let _profile_guard = self.rt.profile_guard();
        let source_id = self.active_source().map_err(web_err)?;
        let topic = Topic::parse(&arg_str(a, 0)).ok_or("tema desconhecido")?;
        let modality = a.get(1).and_then(Value::as_str).and_then(SportModality::parse);
        let shift = self.rt.snapshot().settings.epg_shift_hours;
        let page = self
            .rt
            .read(|st| {
                st.topic_guide_now_for_profile(
                    Some(self.profile_id()),
                    &source_id,
                    topic,
                    modality,
                    unix_now(),
                    shift,
                    arg_f64(a, 3) as usize,
                    (arg_f64(a, 4) as usize).clamp(1, 200),
                )
            })
            .map_err(store_err)?;
        let items: Vec<Value> = page
            .items
            .into_iter()
            .map(|row| {
                json!({
                    "channel_id": row.channel_id, "channel_name": row.channel_name, "channel_number": row.channel_number,
                    "channel_logo": row.channel_logo, "title": row.title, "desc": row.desc, "category": row.category,
                    "start": row.start, "stop": row.stop, "progress": row.progress, "sport_modality": row.sport_modality,
                })
            })
            .collect();
        Ok(s(json!({
            "total": page.total, "ready": true, "index_ready": true, "topic_counts": {},
            "sport_modalities": page.sport_modalities, "items": items,
        })
        .to_string()))
    }

    fn web_epg_wishlist_matches(&self) -> Result<String, String> {
        let _profile_guard = self.rt.profile_guard();
        let source_id = self.active_source().map_err(web_err)?;
        let shift = self.rt.snapshot().settings.epg_shift_hours;
        let list = self
            .rt
            .read(|st| st.epg_wishlist_matches(self.profile_id(), &source_id, unix_now(), shift))
            .map_err(store_err)?;
        serde_json::to_string(&list).map(s).map_err(|e| e.to_string())
    }
}
