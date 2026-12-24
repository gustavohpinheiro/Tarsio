// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Motor da ponte: lógica pura em Rust (sem tipos `wasm_bindgen`), testável nativamente.
//! A casca TypeScript só chama estes métodos (via `lib.rs`) e desenha o resultado.

mod rebind;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use iptv_app::action::Action;
use iptv_app::effect::Effect;
use iptv_app::i18n::{t, Lang};
use iptv_app::keys::Key;
use iptv_app::selectors;
use iptv_app::sessions::SessionId;
use iptv_app::settings::Settings;
use iptv_app::state::{Notice, Screen};
use iptv_app::Core;
use iptv_core::account;
use iptv_core::catchup::build_catchup_url;
use iptv_core::cloud_backup;
use iptv_core::config_export::{export_json, import_json, redact_url, ConfigExport};
use iptv_core::epg::{epg_err, EpgSourceConfig, EpgSourceOrigin, ManualEpgBinding};
use iptv_core::epg_topics::{self, SportModality, Topic};
use iptv_core::m3u::{self, stable_id};
use iptv_core::metadata::{
    apply_season_metadata, merge_metadata, parse_tmdb_details, parse_tmdb_season,
    parse_xtream_series_info, parse_xtream_vod_info, pick_tmdb_search_hit, tmdb_details_path,
    tmdb_search_path, tmdb_season_path, MediaMetadata, MetadataCache, MetadataKind, SeasonMeta,
};
use iptv_core::model::{Category, Channel, Episode, Programme, Series, Source, SourceKind, StreamOptions, Vod};
use iptv_core::playback::PlaybackRequest;
use iptv_core::xtream::{XtCategory, XtLiveStream, XtSeries, XtSeriesInfo, XtVod, XtreamAccount};
use serde::{Deserialize, Serialize};
use rand::Rng;
use serde_json::{json, Value};
use url::Url;

use crate::episode::{classify, EntryClass};
use crate::eps::EpBlock;
use crate::guide::{Guide, GuideJob, GuideSourceJob, RematchJob};
use crate::ratings::Ratings;
use crate::store::{Account, Kind, Store};

/// Tamanho dos blocos em que uma playlist grande é analisada: o pico transitório do parser é
/// ~30x o bloco; 32 KB reduz a duração indivisível da análise em TVs.
pub(crate) const M3U_CHUNK: usize = 32 * 1024;
const PIN_NAMESPACE: &str = "tarsio-pin";

struct ImportedConfigResult {
    effects: Vec<Value>,
    secrets: HashMap<String, String>,
    player_prefs: Option<Value>,
}
/// Pseudo-categoria de favoritos.
pub const FAVORITES: &str = "__fav";

/// Progresso de um item. Persistido como `[pos, dur, at]` (3 números, sem repetir os nomes dos
/// campos para cada item do `localStorage`); o formato antigo `{"pos":..,"dur":..,"at":..}`
/// continua aceito na leitura.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(from = "ProgressWire", into = "ProgressWire")]
pub struct Progress {
    pub pos: i64,
    pub dur: i64,
    pub at: i64,
}

/// Uso recente por perfil, limitado para manter o estado pessoal pequeno.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheUse {
    kind: String,
    at: i64,
    #[serde(default)]
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

#[cfg(test)]
mod access_cache_tests {
    use super::*;

    #[test]
    fn poda_lru_do_cache_de_metadados_limpa_os_creditos_do_titulo_expulso() {
        let mut e = Engine::new();
        let with_director = || {
            let mut meta = MediaMetadata::empty(iptv_core::metadata::MetadataKind::Vod, 1);
            meta.directors = vec!["Diretora Exemplo".into()];
            meta
        };
        e.put_metadata("primeiro".into(), with_director(), 1);
        assert!(!e.credits_of("primeiro", false).is_empty());
        assert!(e.taste_credits.borrow().contains_key("primeiro"));
        // o mais antigo (acesso em 1) sai quando o cache passa do limite
        for n in 0..iptv_core::metadata::METADATA_MAX_ENTRIES {
            e.put_metadata(format!("outro{n}"), with_director(), 10 + n as i64);
        }
        assert!(e.metadata_cache.peek("primeiro", None).is_none(), "expulso pela poda LRU");
        assert!(!e.taste_credits.borrow().contains_key("primeiro"), "créditos do expulso saem junto");
    }

    #[test]
    fn avatar_perfil_antigo_e_serializacao() {
        let old: Profile = serde_json::from_str(r#"{"id":"old","name":"Antigo"}"#).unwrap();
        assert!(old.avatar.is_none());
        let mut engine = Engine::new();
        engine.profiles();
        engine.add_profile("a", "A").unwrap();
        engine.add_profile("b", "B").unwrap();
        assert_ne!(engine.user.profiles[1].avatar, engine.user.profiles[2].avatar);
        let avatar = iptv_core::avatar::Avatar { gallery: 7, tmdb_path: Some("/foto.jpg".into()) };
        engine.set_profile_avatar("a", avatar.clone()).unwrap();
        let mut restored = Engine::new();
        restored.load_user_json(&engine.user_json()).unwrap();
        assert_eq!(restored.user.profiles[1].avatar, Some(avatar));
    }

    #[test]
    fn avatar_invalido_nao_impede_recuperacao_e_pin_protege_edicao() {
        for invalid in [json!({"gallery": 24}), json!({"gallery": -1}), json!("x"), json!({"gallery": 0, "tmdb_path": "https://invalid"})] {
            let mut e = Engine::new();
            e.profiles();
            let mut user: Value = serde_json::from_str(&e.user_json()).unwrap();
            user["profiles"][0]["avatar"] = invalid;
            e.load_user_json(&user.to_string()).unwrap();
            assert_eq!(e.user.profiles[0].avatar, Some(iptv_core::avatar::Avatar::default_profile()));
        }
        let mut e = Engine::new();
        e.profiles();
        e.set_pin("1234", "salt").unwrap();
        e.add_profile("ana", "Ana").unwrap();
        e.set_profile_pin("ana", "1234", "4321", true).unwrap();
        assert!(e.set_profile_avatar("ana", iptv_core::avatar::Avatar::default_profile()).is_err());
        e.select_profile_with_pin("ana", "4321").unwrap();
        assert!(e.set_profile_avatar("ana", iptv_core::avatar::Avatar::default_profile()).is_ok());
    }

    #[test]
    fn ordem_de_cache_pondera_frequencia_recencia_e_isola_perfis() {
        let mut e = Engine::new();
        let now = 100 * 86400;
        e.user.cache_uses = vec![
            CacheUse { kind: "vod".into(), at: now - 86400, id: String::new(), source: None },
            CacheUse { kind: "vod".into(), at: now - 2 * 86400, id: String::new(), source: None },
            CacheUse { kind: "live".into(), at: now - 3600, id: String::new(), source: None },
            CacheUse { kind: "series".into(), at: now - 100 * 86400, id: String::new(), source: None },
        ];
        assert_eq!(e.cache_kind_order(now), json!(["vod", "live", "series"]));
        e.profiles();
        let original = e.user.active_profile.clone();
        e.add_profile("outro", "Outro").unwrap();
        e.select_profile("outro").unwrap();
        assert_eq!(e.cache_kind_order(now), json!(["live", "vod", "series"]));
        e.user.cache_uses.push(CacheUse { kind: "series".into(), at: now, id: String::new(), source: None });
        assert_eq!(e.cache_kind_order(now), json!(["series", "live", "vod"]));
        e.select_profile(&original).unwrap();
        assert_eq!(e.cache_kind_order(now), json!(["vod", "live", "series"]));
        let saved = e.user_json();
        let mut restored = Engine::new();
        restored.load_user_json(&saved).unwrap();
        assert_eq!(restored.cache_kind_order(now), json!(["vod", "live", "series"]));
        restored.select_profile("outro").unwrap();
        assert_eq!(restored.cache_kind_order(now), json!(["series", "live", "vod"]));
    }

    #[test]
    fn ordem_de_fontes_usa_historico_do_perfil_e_sobrevive_ao_boot() {
        let mut e = Engine::new();
        for source in ["a", "b", "c"] {
            let text = format!("#EXTM3U\n#EXTINF:-1,Filme {source}\nhttp://x/movie/{source}.mp4\n");
            e.load_m3u(source, text.as_bytes(), None).unwrap();
        }
        let id_b = e.store.vod.iter().find(|item| item.source_id == "b").unwrap().id.clone();
        let id_c = e.store.vod.iter().find(|item| item.source_id == "c").unwrap().id.clone();
        assert!(e.cache_record_use(&id_b, 100));
        assert!(e.cache_record_use(&id_b, 101));
        assert!(e.cache_record_use(&id_c, 102));
        let sources = vec!["a".into(), "c".into(), "b".into()];
        assert_eq!(e.cache_source_order(&sources, 103), json!(["b", "c", "a"]));
        e.profiles();
        let original = e.user.active_profile.clone();
        e.add_profile("outro", "Outro").unwrap();
        e.select_profile("outro").unwrap();
        assert_eq!(e.cache_source_order(&sources, 103), json!(["a", "c", "b"]));
        assert!(e.cache_record_use(&id_c, 103));
        assert_eq!(e.cache_source_order(&sources, 104), json!(["c", "a", "b"]));
        e.select_profile(&original).unwrap();
        let saved = e.user_json();
        let mut restored = Engine::new();
        restored.load_user_json(&saved).unwrap();
        assert_eq!(restored.cache_source_order(&sources, 103), json!(["b", "c", "a"]));
    }

    #[test]
    fn ordem_de_fontes_resolve_historico_antigo_pela_previa() {
        let mut e = Engine::new();
        e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1,Filme\nhttp://x/movie/b.mp4\n", None).unwrap();
        let item = e.store.vod[0].clone();
        let mut restored = Engine::new();
        restored.cache_import_history(&json!([{"id": item.id, "kind": "vod", "at": 100}]).to_string()).unwrap();
        let home = json!({"source":"b", "live":[], "vod":[item], "series":[]});
        restored.cache_home_load("b", &home.to_string()).unwrap();
        assert_eq!(restored.cache_source_order(&["a".into(), "b".into()], 101), json!(["b", "a"]));
    }

    #[test]
    fn ordem_migra_historico_anterior_quando_catalogo_fica_disponivel() {
        let mut e = Engine::new();
        e.load_m3u("s", b"#EXTM3U\n#EXTINF:-1,Filme\nhttp://x/movie/a.mp4\n", None).unwrap();
        let id = e.store.vod[0].id.clone();
        e.user.progress.insert(id, Progress { pos: 10, dur: 100, at: 100 });
        e.cache_seed_history();
        assert_eq!(e.cache_kind_order(101), json!(["vod", "live", "series"]));
        assert_eq!(e.user.cache_uses.len(), 1);
        e.cache_seed_history();
        assert_eq!(e.user.cache_uses.len(), 1);
    }

    #[test]
    fn historico_e_migrado_uma_vez_por_perfil_e_geracao() {
        let mut e = Engine::new();
        e.load_m3u("s", b"#EXTM3U\n#EXTINF:-1,A\nhttp://x/movie/a.mp4\n#EXTINF:-1,B\nhttp://x/movie/b.mp4\n", None).unwrap();
        let a = e.store.vod[0].id.clone();
        let b = e.store.vod[1].id.clone();
        e.user.progress.insert(a, Progress { pos: 1, dur: 10, at: 100 });
        e.cache_seed_history();
        e.user.progress.insert(b, Progress { pos: 1, dur: 10, at: 101 });
        e.cache_seed_history();
        assert_eq!(e.user.cache_uses.len(), 1);
        e.store.epoch += 1;
        e.cache_seed_history();
        assert_eq!(e.user.cache_uses.len(), 2);
    }

    #[test]
    fn importa_historico_tipado_sem_catalogo_e_nao_substitui_uso_atual() {
        let mut e = Engine::new();
        let data = json!([
            {"id":"ep:s:1", "kind":"episode", "at":98},
            {"id":"canal", "kind":"live", "at":99},
            {"id":"ep:s:1", "kind":"episode", "at":100},
            {"id":"invalido", "kind":"desconhecido", "at":101}
        ]).to_string();
        assert!(e.cache_import_history(&data).unwrap());
        assert_eq!(e.cache_kind_order(101), json!(["series", "live", "vod"]));
        assert_eq!(e.user.cache_uses.len(), 2);
        assert!(!e.cache_import_history(&data).unwrap());
    }

    #[test]
    fn importacao_mescla_historico_legado_sem_duplicar_uso_existente() {
        let mut e = Engine::new();
        e.user.cache_uses.push(CacheUse { kind: "vod".into(), at: 100, id: "filme".into(), source: None });
        let data = json!([
            {"id":"filme", "kind":"vod", "at":90},
            {"id":"canal", "kind":"live", "at":99}
        ]).to_string();
        assert!(e.cache_import_history(&data).unwrap());
        assert_eq!(e.user.cache_uses.len(), 2);
        assert_eq!(e.cache_kind_order(101), json!(["vod", "live", "series"]));
    }

    #[test]
    fn episodios_compactos_de_uma_serie_sao_publicados_atomicamente() {
        let mut original = Engine::new();
        original.load_m3u("s", b"#EXTM3U\n#EXTINF:-1,Serie A S01E01\nhttp://x/series/a.mp4\n#EXTINF:-1,Serie A S01E02\nhttp://x/series/b.mp4\n#EXTINF:-1,Serie B S01E01\nhttp://x/series/c.mp4\n", None).unwrap();
        let template = original.parsed_cache_template("s");
        let page = original.parsed_cache_page_light("s", "episodes", 0, 128, &template).unwrap().to_string();
        let id = original.store.series[0].id.clone();
        let other = original.store.series[1].id.clone();
        let expected = original.store.episodes_of(&id).unwrap();
        original.store.m3u_eps.clear();
        assert!(original.store.episodes_of(&id).is_none());
        assert_eq!(original.load_cached_series_episodes(&id, &json!([page]).to_string(), &template).unwrap(), expected.len());
        assert_eq!(original.store.episodes_of(&id).unwrap(), expected);
        assert!(original.store.episodes_of(&other).is_none());
        assert!(original.load_cached_series_episodes(&id, "[\"invalid\"]", &template).is_err());
        assert_eq!(original.store.episodes_of(&id).unwrap(), expected);
    }

    #[test]
    fn cache_de_episodios_permite_blocos_maiores_sem_alterar_outros_tipos() {
        let mut e = Engine::new();
        let mut playlist = String::from("#EXTM3U\n");
        for i in 1..=600 {
            playlist.push_str(&format!("#EXTINF:-1,Serie S01E{i}\nhttp://x/series/{i}.mp4\n"));
        }
        e.load_m3u("s", playlist.as_bytes(), None).unwrap();
        let page = e.parsed_cache_page("s", "episodes", 0, 2048).unwrap();
        assert_eq!(page["rows"].as_array().unwrap().len(), 600);
        assert_eq!(page["done"], true);
        assert_eq!(e.parsed_cache_page("s", "episodes", 0, 10000).unwrap()["rows"].as_array().unwrap().len(), 600);
    }

    #[test]
    fn detalhes_antecipados_reconstroem_sinopses_sem_alterar_o_catalogo() {
        let mut original = Engine::new();
        original.load_m3u("s", b"#EXTM3U\n#EXTINF:-1,Filme\nhttp://x/movie/a.mp4\n#EXTINF:-1,Serie S01E01\nhttp://x/series/a.mp4\n", None).unwrap();
        original.store.vod[0].plot = Some("Sinopse do filme".into());
        original.store.series[0].plot = Some("Sinopse da série".into());
        let template = original.parsed_cache_template("s");
        let mut restored = Engine::new();
        restored.parsed_cache_begin("s").unwrap();
        for kind in ["detail_vod", "detail_series"] {
            let page = original.parsed_cache_plot_page("s", kind, 0, 64).unwrap();
            restored.parsed_cache_push_plots(kind, &page.to_string()).unwrap();
        }
        for kind in ["meta_live", "meta_vod", "meta_series", "live", "vod", "series", "episodes"] {
            let page = original.parsed_cache_page_light("s", kind, 0, 64, &template).unwrap();
            restored.parsed_cache_push_compact(kind, &page.to_string(), &template).unwrap();
        }
        restored.parsed_cache_index_begin().unwrap();
        while !restored.parsed_cache_index_step(16).unwrap() {}
        restored.parsed_cache_commit_indexed().unwrap();
        for kind in ["vod", "series"] {
            assert_eq!(original.parsed_cache_page("s", kind, 0, 64).unwrap(), restored.parsed_cache_page("s", kind, 0, 64).unwrap());
        }
    }

    #[test]
    fn previa_restrita_atualiza_indice_e_exibe_categoria_bloqueada() {
        let mut original = Engine::new();
        original.load_m3u("s", b"#EXTM3U\n#EXTINF:-1 group-title=\"Adulto\",Filme A\nhttp://x/movie/a.mp4\n#EXTINF:-1 group-title=\"Livre\",Filme B\nhttp://x/movie/b.mp4\n", None).unwrap();
        let cat = original.store.vod[0].category_id.clone().unwrap();
        let mut e = Engine::new();
        e.parsed_cache_begin("s").unwrap();
        for kind in ["meta_vod", "vod"] {
            let page = original.parsed_cache_page("s", kind, 0, 64).unwrap();
            e.parsed_cache_push(kind, &page.to_string()).unwrap();
        }
        e.set_category_locked(&cat, true);
        assert_eq!(e.counts()["vod"], 1);
        assert_eq!(e.loading.as_ref().unwrap().preview_access.borrow().scanned[1], 2);
        assert_eq!(e.items_page("vod", "", 0, 20).unwrap()["total"], 1);
        let cats = e.categories("vod").unwrap();
        assert!(cats.as_array().unwrap().iter().any(|c| c["id"] == cat && c["locked"] == true));
        e.set_category_locked(&cat, false);
        assert_eq!(e.counts()["vod"], 2);
        assert_eq!(e.items_page("vod", "", 0, 20).unwrap()["total"], 2);
        e.user.profile_auth_pending = true;
        assert_eq!(e.counts()["vod"], 0);
        assert_eq!(e.items_page("vod", "", 0, 20).unwrap()["total"], 0);
    }

    #[test]
    fn colisao_da_previa_confere_o_id_original() {
        let mut e = Engine::new();
        e.parsed_cache_begin("s").unwrap();
        let mut original = Engine::new();
        original.load_m3u("s", b"#EXTM3U\n#EXTINF:-1,Filme A\nhttp://x/movie/a.mp4\n#EXTINF:-1,Filme B\nhttp://x/movie/b.mp4\n", None).unwrap();
        let page = original.parsed_cache_page("s", "vod", 0, 64).unwrap();
        e.parsed_cache_push("vod", &page.to_string()).unwrap();
        let st = e.loading.as_mut().unwrap();
        let id = st.staging.vod[0].id.clone();
        st.preview_ids.insert(preview_hash(&id), (Kind::Vod, 1));
        assert_eq!(preview_lookup(st, &id), Some((Kind::Vod, 0)));
    }

    #[test]
    fn indice_de_creditos_reutiliza_geracao_e_atualiza_apos_recarga() {
        let mut e = Engine::new();
        e.load_m3u("a", b"#EXTM3U\n#EXTINF:-1,Filme A (2020)\nhttp://x/movie/a.mp4\n", None).unwrap();
        let credits = r#"{"cast":[{"media_type":"movie","id":5,"title":"Filme A","release_date":"2020-01-01"}]}"#;
        e.actor_credits_match(credits, 1).unwrap();
        e.actor_credits_match(credits, 1).unwrap();
        assert_eq!(e.actor_index_builds.get(), 1);
        e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1,Filme B (2020)\nhttp://x/movie/b.mp4\n", None).unwrap();
        e.actor_credits_match(credits, 1).unwrap();
        assert_eq!(e.actor_index_builds.get(), 2);
    }

    #[test]
    fn pin_do_perfil_bloqueia_troca_e_reabertura_e_parental_recupera() {
        let mut e = Engine::new();
        e.ensure_profiles();
        e.set_pin("123456", "sal-parental").unwrap();
        e.add_profile("ana", "Ana").unwrap();
        e.set_profile_pin("ana", "123456", "4321", true).unwrap();
        assert!(e.select_profile("ana").is_err());
        assert!(e.select_profile_with_pin("ana", "0000").is_err());
        e.select_profile_with_pin("ana", "4321").unwrap();
        let json = e.user_json();
        let mut reopened = Engine::new();
        reopened.load_user_json(&json).unwrap();
        assert!(reopened.user.profile_auth_pending);
        assert!(!reopened.sensitive_allowed());
        assert!(reopened.select_profile("ana").is_err());
        reopened.select_profile_with_pin("ana", "123456").unwrap();
        assert!(!reopened.user.profile_auth_pending);
    }

    #[test]
    fn remover_ativo_exige_pin_do_proximo() {
        let mut e = Engine::new(); e.ensure_profiles(); e.set_pin("1234", "").unwrap();
        e.add_profile("a", "Ana").unwrap(); e.set_profile_pin("a", "1234", "4321", true).unwrap();
        e.remove_profile("default").unwrap();
        assert!(e.user.profile_auth_pending);
        assert!(e.select_profile("a").is_err());
        e.select_profile_with_pin("a", "4321").unwrap();
    }

    #[test]
    fn protege_dados_pendentes_e_migra_parental_legado() {
        let old = UserData { pin_salt: "legado".into(), pin_hash: Engine::pin_hash("legado", "1234"), ..Default::default() };
        let mut e = Engine::new(); e.load_user_json(&serde_json::to_string(&old).unwrap()).unwrap();
        assert!(e.unlock("1234"));
        assert!(e.user.parental_credential.is_some()); assert!(e.user.pin_hash.is_empty());
        e.favorite_folder_create("p", "Privada").unwrap();
        e.set_progress("episodio", 42, 100, 5);
        e.set_profile_pin("default", "1234", "4321", true).unwrap();
        let saved = e.user_json(); let mut restored = Engine::new(); restored.load_user_json(&saved).unwrap();
        assert_eq!(restored.favorite_folders(), json!([]));
        assert!(restored.favorite_folder_create("x", "Outro").is_err());
        restored.set_progress("episodio", 90, 100, 7);
        assert!(restored.configure_child("default", true, "1234").is_err());
        restored.select_profile_with_pin("default", "4321").unwrap();
        assert_eq!(restored.user.progress["episodio"].pos, 42);
        assert_eq!(restored.favorite_folders().as_array().unwrap().len(), 1);
    }

    #[test]
    fn exige_parental_antes_e_provas_de_todos_os_perfis() {
        let mut e = Engine::new(); e.ensure_profiles();
        assert!(e.set_profile_pin("default", "", "1111", true).is_err());
        e.set_pin("1234", "").unwrap(); e.add_profile("a", "Ana").unwrap();
        e.set_profile_pin("default", "1234", "1111", true).unwrap();
        e.set_profile_pin("a", "1234", "2222", true).unwrap();
        e.change_pin("1234", "", "").unwrap();
        assert!(e.set_pin("9999", "").is_err());
        let mut proofs = HashMap::new(); proofs.insert("default".into(), "1111".into());
        assert!(e.set_pin_with_profiles("9999", &proofs).is_err());
        proofs.insert("a".into(), "2222".into());
        let saved = e.user_json();
        let mut pending = Engine::new(); pending.load_user_json(&saved).unwrap();
        assert!(pending.user.profile_auth_pending);
        pending.set_pin_with_profiles("9999", &proofs).unwrap();
        assert!(pending.user.profile_auth_pending);
        e.set_pin_with_profiles("9999", &proofs).unwrap();
        for _ in 0..5 { assert!(!e.verify_parental_for_profile("a", "0000")); }
        assert!(e.verify_pin("9999"));
        e.set_profile_pin("default", "1111", "", true).unwrap();
        assert!(!e.user.profile_pins.contains_key("default"));
    }

    #[test]
    fn consultas_usam_cache_e_revisao_de_permissoes_o_invalida() {
        let mut e = Engine::new();
        e.load_m3u("a", b"#EXTM3U\n#EXTINF:-1,Canal A\nhttp://x/a.ts\n", None).unwrap();
        e.load_m3u("b", b"#EXTM3U\n#EXTINF:-1,Canal B\nhttp://x/b.ts\n", None).unwrap();
        e.set_source_enabled("b", false).unwrap();
        while !e.prepare_access_step(1) {}
        assert!(!locked_in_store(&e.store, &e.user, e.unlocked, Kind::Live, 0));
        e.access_index.borrow_mut().as_mut().unwrap().allowed[0][0] = false;
        assert!(e.locked(Kind::Live, 0), "a consulta deve ler o conjunto pronto");
        e.access_index.borrow_mut().as_mut().unwrap().allowed[0][0] = true;
        e.set_source_enabled("a", false).unwrap();
        assert!(e.locked(Kind::Live, 0), "a mudança de permissão não pode usar o conjunto antigo");
    }

    #[test]
    fn mesclagem_de_uma_fonte_reaproveita_o_vetor_temporario() {
        let mut e = Engine::new();
        let playlist = b"#EXTM3U\n#EXTINF:-1,Filme A\nhttp://x/movie/1.mp4\n#EXTINF:-1,Filme B\nhttp://x/movie/2.mp4\n";
        e.load_m3u("a", playlist, None).unwrap();
        e.load_m3u_begin("a", None, 4096).unwrap();
        e.load_m3u_push(playlist).unwrap();
        e.load_m3u_prepare().unwrap();
        let original = e.loading.as_ref().unwrap().staging.vod.as_ptr();
        e.parsed_cache_index_begin().unwrap();
        while e.loading.as_ref().unwrap().merge_job.is_some() {
            e.parsed_cache_index_step(1).unwrap();
        }
        assert_eq!(e.loading.as_ref().unwrap().staging.vod.as_ptr(), original);
        while !e.parsed_cache_index_step(1).unwrap() {}
        e.parsed_cache_commit_indexed().unwrap();
        assert_eq!(e.counts()["vod"], 2);
    }

    #[test]
    fn reserva_evita_realocacao_ao_recarregar_filmes() {
        let mut playlist = String::from("#EXTM3U\n");
        for i in 0..2500 {
            playlist.push_str(&format!("#EXTINF:-1,Filme {i}\nhttp://x/movie/{i}.mp4\n"));
        }
        let mut e = Engine::new();
        e.load_m3u("a", playlist.as_bytes(), None).unwrap();
        e.load_m3u_begin("a", None, 4096).unwrap();
        e.load_m3u_reserve_begin().unwrap();
        while !e.load_m3u_reserve_step(17).unwrap() {}
        let initial_capacity = e.loading.as_ref().unwrap().staging.vod.capacity();
        for part in playlist.as_bytes().chunks(4096) {
            e.load_m3u_push(part).unwrap();
            assert_eq!(e.loading.as_ref().unwrap().staging.vod.capacity(), initial_capacity);
        }
        e.load_m3u_prepare().unwrap();
        assert_eq!(e.loading.as_ref().unwrap().staging.vod.len(), 2500);
    }

    #[test]
    fn mesclagem_de_duas_fontes_reserva_antes_de_copiar() {
        let mut e = Engine::new();
        let a = b"#EXTM3U\n#EXTINF:-1,A1\nhttp://x/movie/a1.mp4\n#EXTINF:-1,A2\nhttp://x/movie/a2.mp4\n";
        let b = b"#EXTM3U\n#EXTINF:-1,B1\nhttp://x/movie/b1.mp4\n#EXTINF:-1,B2\nhttp://x/movie/b2.mp4\n";
        e.load_m3u("a", a, None).unwrap();
        e.load_m3u("b", b, None).unwrap();
        e.load_m3u_begin("a", None, 4096).unwrap();
        e.load_m3u_push(a).unwrap();
        e.load_m3u_prepare().unwrap();
        e.parsed_cache_index_begin().unwrap();
        let mut ptr = None;
        while e.loading.as_ref().unwrap().merge_job.is_some() {
            e.parsed_cache_index_step(1).unwrap();
            if let Some(job) = e.loading.as_ref().unwrap().merge_job.as_ref() {
                if job.reserved[1] && job.next.vod.capacity() > 0 {
                    let current = job.next.vod.as_ptr();
                    if let Some(first) = ptr { assert_eq!(current, first); } else { ptr = Some(current); }
                }
            }
        }
        assert_eq!(Some(e.loading.as_ref().unwrap().staging.vod.as_ptr()), ptr);
        while !e.parsed_cache_index_step(1).unwrap() {}
        e.parsed_cache_commit_indexed().unwrap();
        assert_eq!(e.counts()["vod"], 4);
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ProgressWire {
    Compact([i64; 3]),
    Legacy { pos: i64, dur: i64, at: i64 },
}

impl From<ProgressWire> for Progress {
    fn from(w: ProgressWire) -> Self {
        match w {
            ProgressWire::Compact([pos, dur, at]) | ProgressWire::Legacy { pos, dur, at } => {
                Progress { pos, dur, at }
            }
        }
    }
}

impl From<Progress> for ProgressWire {
    fn from(p: Progress) -> Self {
        ProgressWire::Compact([p.pos, p.dur, p.at])
    }
}

/// Dados do usuário que a casca persiste (`localStorage`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UserData {
    pub version: u32,
    pub favorites: Vec<String>,
    pub progress: HashMap<String, Progress>,
    pub recommendation_history: HashMap<String, Progress>,
    pub episode_history: HashMap<String, Progress>,
    pub cache_uses: Vec<CacheUse>,
    pub cache_history_migrated: bool,
    pub cache_recommendations: Vec<String>,
    pub votes: iptv_core::votes::VoteBook,
    pub recommendation_cleared_at: i64,
    pub pin_salt: String,
    pub pin_hash: String,
    pub parental_credential: Option<ParentCredential>,
    pub pin_throttle: iptv_core::pin_throttle::PinThrottle,
    pub locked_categories: Vec<String>,
    pub profiles: Vec<Profile>,
    pub active_profile: String,
    pub audio_migrated: bool,
    pub profile_data: HashMap<String, PersonalData>,
    pub profile_pins: HashMap<String, ProfilePin>,
    #[serde(skip)]
    pub profile_auth_pending: bool,
    pub favorite_folders: iptv_core::favorites::FavoriteFolders,
    pub favorite_keys: HashMap<String, iptv_core::favorites::FavoriteKey>,
    pub hidden_categories: Vec<iptv_core::access::CategoryGrant>,
    pub category_order: HashMap<String, Vec<String>>,
    pub source_selection: iptv_core::source_selection::SourceSelection,
    pub version_choices: HashMap<String, String>,
    pub recordings: Vec<iptv_core::recording::RecordingEntry>,
    pub epg_sources: Vec<EpgSourceConfig>,
    pub epg_overrides: HashMap<String, ManualEpgBinding>,
    pub epg_wishlist: Vec<String>,
    pub epg_dismissed_auto: Vec<String>,
    pub epg_wishlist_seen: HashMap<String, i64>,
    /// Episódios que mudaram de endereço e esperam a série carregar para serem religados.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub pending_episodes: HashMap<String, rebind::EpisodeCoords>,
    /// Exclusões de listas e perfis feitas aqui ou pedidas pela conta.
    #[serde(skip_serializing_if = "account::DeletionLedger::is_empty")]
    pub account_deletions: account::DeletionLedger,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentCredential { salt: [u8; 16], hash: [u8; 32] }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilePin {
    salt: [u8; 16],
    hash: [u8; 32],
    #[serde(default = "default_true")]
    ask_on_open: bool,
    #[serde(default)]
    throttle: iptv_core::pin_throttle::PinThrottle,
    #[serde(default)]
    parental_throttle: iptv_core::pin_throttle::PinThrottle,
}
fn default_true() -> bool { true }
fn derive_profile_pin(pin: &str, salt: &[u8; 16]) -> [u8; 32] {
    let mut out = [0; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pin.as_bytes(), salt, 120_000, &mut out);
    out
}
fn same_profile_pin(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    /// Identidade estável que acompanha o perfil entre aparelhos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    pub name: String,
    #[serde(default)]
    pub child: bool,
    #[serde(default)]
    pub allowed: Vec<iptv_core::access::CategoryGrant>,
    #[serde(default, deserialize_with = "deserialize_profile_avatar", skip_serializing_if = "Option::is_none")]
    pub avatar: Option<iptv_core::avatar::Avatar>,
    /// Áudio do perfil; sem registro = padrão desligado, que não é gravado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<iptv_core::audio::AudioPrefs>,
    /// Gravação do perfil; sem registro = padrão desligado e sem aceite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<iptv_core::recording::RecordingPrefs>,
}

fn deserialize_profile_avatar<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<iptv_core::avatar::Avatar>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|v| serde_json::from_value::<iptv_core::avatar::Avatar>(v).ok()).filter(|a| a.valid()))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PersonalData {
    favorites: Vec<String>,
    progress: HashMap<String, Progress>,
    recommendation_history: HashMap<String, Progress>,
    episode_history: HashMap<String, Progress>,
    cache_uses: Vec<CacheUse>,
    cache_history_migrated: bool,
    cache_recommendations: Vec<String>,
    votes: iptv_core::votes::VoteBook,
    recommendation_cleared_at: i64,
    favorite_folders: iptv_core::favorites::FavoriteFolders,
    favorite_keys: HashMap<String, iptv_core::favorites::FavoriteKey>,
    version_choices: HashMap<String, String>,
    recordings: Vec<iptv_core::recording::RecordingEntry>,
}

pub struct Engine {
    anonymous: bool,
    core: Core,
    store: Store,
    home_preview: Store,
    guide: Guide,
    guide_job: Option<GuideJob>,
    guide_source_job: Option<GuideSourceJob>,
    guide_rematch_job: Option<RematchJob>,
    guide_job_epoch: u64,
    user: UserData,
    unlocked: bool,
    live_context: Option<String>,
    /// Notas do IMDb (resultado do trabalho em fluxo) e ordens por nota em cache.
    ratings: Ratings,
    imdb_queue_job: Option<ImdbQueueJob>,
    imdb_job_builder: Option<(u64, u64, iptv_ratings::RatingsJobBuilder, bool)>,
    tmdb_queue_job: Option<TmdbQueueJob>,
    /// Metadados ricos (elenco, direção, gêneros, trailer, temporadas/episódios) em cache LRU.
    metadata_cache: MetadataCache,
    metadata_last_now: i64,
    actor_revision: u64,
    actor_index: RefCell<Option<ActorIndex>>,
    #[cfg(test)]
    actor_index_builds: std::cell::Cell<u32>,
    /// Carga M3U em fluxo em andamento (`load_m3u_begin` .. `load_m3u_end`).
    loading: Option<M3uLoad>,
    xtream_staging: Option<(String, Box<Engine>, u8, bool)>,
    xtream_bypass_shrink: bool,
    /// Ids que só a casca guarda (`set_tracked_ids`).
    tracked: HashMap<String, Option<rebind::EpisodeCoords>>,
    /// Trocas de id ainda não entregues à casca (`take_rebound_ids`).
    rebound: HashMap<String, String>,
    xtream_partial: Option<String>,
    source_diff: Option<SourceDiffJob>,
    recommendation_ranker: Option<iptv_core::recommendations::Ranker>,
    recommendation_revision: u64,
    access_revision: u64,
    recommendation_candidates: Vec<(Kind, u32)>,
    /// Elenco e direção reduzidos a ids, só dos títulos já avaliados; nasce do cache de metadados
    /// e perde a entrada quando ela muda (nada é recalculado sem mudança).
    taste_credits: RefCell<HashMap<String, iptv_core::recommendations::Credits>>,
    /// Detalhes abertos no modo anônimo: não viram gosto nem candidatos.
    anonymous_metadata: HashSet<String>,
    child_counts_cache: RefCell<Option<(u64, u64, Value)>>,
    history_seeded: HashMap<String, u64>,
    version_indexes: RefCell<[Option<VersionIndex>; 3]>,
    version_build: Option<(u64, VersionJob)>,
    access_index: RefCell<Option<AccessIndex>>,
    access_build: Option<AccessJob>,
    retired: Vec<RetiredGeneration>,
}

struct ImdbQueueJob {
    epoch: u64, revision: u64, pos: usize, series: bool, dataset_at: Option<i64>, all: bool,
    names: [HashMap<String, String>; 2],
    needed: iptv_ratings::NeededSet,
}

struct TmdbQueueJob {
    epoch: u64, revision: u64, pos: usize, series: bool, all: bool,
    names: [HashMap<String, String>; 2],
    seen: HashSet<(char, String)>,
    cleanup: Option<std::collections::hash_set::IntoIter<(char, String)>>,
}

struct ActorIndex {
    epoch: u64,
    revision: u64,
    ratings_version: u64,
    titles: HashMap<(u8, String, i32), Vec<(Kind, u32)>>,
    tmdb: HashMap<(u8, u64), Vec<(Kind, u32)>>,
    imdb: HashMap<(u8, String), Vec<(Kind, u32)>>,
}
struct VersionIndex { epoch: u64, groups: Vec<u32>, keys: Vec<String>, members: Vec<Vec<u32>> }
struct RetiredGeneration { store: crate::store::RetiredStore, versions: [Option<VersionIndex>; 3] }
struct AccessIndex { epoch: u64, revision: u64, allowed: [Vec<bool>; 3] }
struct AccessJob { index: AccessIndex, kind: usize, pos: usize }

impl AccessJob {
    fn new(epoch: u64, revision: u64) -> Self {
        Self { index: AccessIndex { epoch, revision, allowed: [Vec::new(), Vec::new(), Vec::new()] }, kind: 0, pos: 0 }
    }
    fn step(&mut self, store: &Store, user: &UserData, unlocked: bool, budget: usize) -> bool {
        let mut left = budget.max(1);
        while self.kind < 3 && left > 0 {
            let kind = [Kind::Live, Kind::Vod, Kind::Series][self.kind];
            if self.pos >= store.len(kind) { self.kind += 1; self.pos = 0; continue; }
            self.index.allowed[self.kind].push(!locked_in_store(store, user, unlocked, kind, self.pos as u32));
            self.pos += 1;
            left -= 1;
        }
        self.kind == 3
    }
}

fn locked_in_store(store: &Store, user: &UserData, unlocked: bool, kind: Kind, pos: u32) -> bool {
    if user.profile_auth_pending { return true; }
    let source = match kind {
        Kind::Live => store.live.get(pos as usize).map(|x| x.source_id.as_str()),
        Kind::Vod => store.vod.get(pos as usize).map(|x| x.source_id.as_str()),
        Kind::Series => store.series.get(pos as usize).map(|x| x.source_id.as_str()),
    };
    let category = store.category_of(kind, pos);
    if source.is_some_and(|s| !user.source_selection.enabled(s)) || source.zip(category).is_some_and(|(s, c)| user.hidden_categories.iter().any(|g| g.source_id == s && g.kind == kind.category_kind() && g.category_id == c)) { return true; }
    let parental_locked = !unlocked && category.is_some_and(|c| user.locked_categories.iter().any(|l| l == c));
    let profile = user.profiles.iter().find(|p| p.id == user.active_profile);
    !iptv_core::access::category_allowed(profile.is_some_and(|p| p.child), profile.map_or(&[][..], |p| p.allowed.as_slice()), source.unwrap_or(""), kind.category_kind(), category, parental_locked)
}

type VersionKey = (iptv_core::model::CategoryKind, String, i32);
struct VersionJob {
    kind: usize,
    pos: usize,
    /// Só o hash compacto (8 bytes por título); a chave exata é conferida ao formar o grupo.
    /// (hash, posição): ~16 bytes por título, ordenado ao fim da leitura (sem alocação por título).
    candidates: Vec<(u64, u32)>,
    /// Cursor da fase de agrupamento (`None` enquanto ainda lê itens).
    pending: Option<usize>,
    exact: Vec<(VersionKey, Vec<u32>)>,
    index: Option<VersionIndex>,
    active: Option<(u32, Vec<u32>, usize)>,
    ready: [Option<VersionIndex>; 3],
}

impl VersionJob {
    fn new() -> Self {
        Self { kind: 0, pos: 0, candidates: Vec::new(), pending: None, exact: Vec::new(), index: None,
            active: None, ready: [None, None, None] }
    }

    fn new_media() -> Self {
        Self { kind: 1, ..Self::new() }
    }

    fn exact_key(store: &Store, kind: Kind, pos: u32) -> Option<VersionKey> {
        let (title, year) = match kind {
            Kind::Live => (store.live.get(pos as usize)?.name.as_str(), None),
            Kind::Vod => { let x = store.vod.get(pos as usize)?; (x.title.as_str(), x.year) },
            Kind::Series => (store.series.get(pos as usize)?.title.as_str(), None),
        };
        iptv_core::versions::title_key(kind.category_kind(), title, year)
    }

    fn step(&mut self, store: &Store, budget: usize) -> bool {
        let mut left = budget.max(1);
        while self.kind < 3 && left > 0 {
            let kind = [Kind::Live, Kind::Vod, Kind::Series][self.kind];
            if self.pending.is_none() {
                if self.pos < store.len(kind) {
                    let (title, year) = match kind {
                        Kind::Live => (store.live[self.pos].name.as_str(), None),
                        Kind::Vod => { let item = &store.vod[self.pos]; (item.title.as_str(), item.year) },
                        Kind::Series => (store.series[self.pos].title.as_str(), None),
                    };
                    if let Some(hash) = iptv_core::versions::key_hash(kind.category_kind(), title, year) {
                        self.candidates.push((hash, self.pos as u32));
                    }
                    self.pos += 1;
                    left -= 1;
                    continue;
                }
                self.candidates.sort_unstable();
                self.pending = Some(0);
                self.index = Some(VersionIndex { epoch: store.epoch, groups: vec![u32::MAX; store.len(kind)], keys: Vec::new(), members: Vec::new() });
            }
            if let Some((group, positions, at)) = self.active.as_mut() {
                let index = self.index.as_mut().expect("índice em construção");
                index.groups[positions[*at] as usize] = *group;
                *at += 1;
                left -= 1;
                if *at == positions.len() {
                    let (_, positions, _) = self.active.take().expect("grupo em construção");
                    index.members.push(positions);
                }
                continue;
            }
            if let Some((key, positions)) = self.exact.pop() {
                left -= 1;
                let Ok(key) = serde_json::to_string(&key) else { continue; };
                let index = self.index.as_mut().expect("índice em construção");
                let group = index.keys.len() as u32;
                index.keys.push(key);
                self.active = Some((group, positions, 0));
                continue;
            }
            let cursor = self.pending.expect("grupos em construção");
            match self.candidates.get(cursor).map(|c| c.0) {
                Some(hash) => {
                    let end = cursor + self.candidates[cursor..].iter().take_while(|c| c.0 == hash).count();
                    left = left.saturating_sub(end - cursor);
                    self.pending = Some(end);
                    if end - cursor < 2 { continue; }
                    let positions: Vec<u32> = self.candidates[cursor..end].iter().map(|c| c.1).collect();
                    self.exact = iptv_core::versions::split_exact(&positions, |p| Self::exact_key(store, kind, p));
                }
                None => {
                    self.candidates = Vec::new();
                    self.ready[self.kind] = self.index.take();
                    self.pending = None;
                    self.kind += 1;
                    self.pos = 0;
                }
            }
        }
        self.kind == 3
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = Date, js_name = now)]
    fn js_date_now() -> f64;
}

#[cfg(target_arch = "wasm32")]
fn pin_time() -> i64 { (js_date_now() / 1000.0) as i64 }
#[cfg(not(target_arch = "wasm32"))]
fn pin_time() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

/// Comparação em passos limitados entre a geração visível e a temporária.
struct SourceDiffJob {
    source_id: String,
    phase: u8,
    kind: usize,
    pos: usize,
    old: [Vec<HashSet<String>>; 3],
    new: [Vec<HashSet<String>>; 3],
    added: [Vec<String>; 3],
    removed: [usize; 3],
    previous: usize,
}

fn diff_shard(id: &str) -> usize {
    let mut hash = 0xcbf29ce484222325u64;
    for b in id.bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    (hash & 255) as usize
}

fn indexed_source_item(store: &Store, kind: usize, pos: usize) -> Option<(&str, &str)> {
    match kind {
        0 => store
            .live
            .get(pos)
            .map(|x| (x.source_id.as_str(), x.id.as_str())),
        1 => store
            .vod
            .get(pos)
            .map(|x| (x.source_id.as_str(), x.id.as_str())),
        _ => store
            .series
            .get(pos)
            .map(|x| (x.source_id.as_str(), x.id.as_str())),
    }
}

/// Estado de uma carga M3U em fluxo.
struct M3uLoad {
    source_id: String,
    staging: Store,
    fatal: bool,
    trusted: bool,
    shrink_pending: bool,
    trailing_orphan: bool,
    invalid_entries: usize,
    prepared: bool,
    incremental_ready: bool,
    incremental_index_done: bool,
    incremental_eps_done: bool,
    version_job: Option<VersionJob>,
    access_job: Option<AccessJob>,
    merge_job: Option<MergeJob>,
    base_epoch: u64,
    cache_sorted: bool,
    preview_ids: HashMap<u64, (Kind, u32)>,
    preview_access: RefCell<PreviewAccess>,
    pending_plots: HashMap<String, (Kind, String)>,
    base: Option<Url>,
    /// Tamanho do bloco analisado de cada vez.
    chunk: usize,
    /// Texto recebido e ainda não analisado (sempre começa numa fronteira de entrada).
    carry: Vec<u8>,
    first: bool,
    seen: HashSet<String>,
    n_live: usize,
    n_vod: usize,
    n_eps: usize,
    warnings: usize,
    /// nome dobrado da série -> posição no bloco de episódios.
    series_slots: HashMap<String, u32>,
    header: BTreeMap<String, String>,
    epg_urls: Vec<String>,
    provider_epg_url: Option<String>,
    eps: EpBlock,
    reserve_job: Option<M3uReserveJob>,
    reserved_old_count: Option<(u64, usize)>,
}

#[derive(Default)]
struct M3uReserveJob { kind: usize, pos: usize, counts: [usize; 3], phase: u8, epoch: u64 }

#[derive(Default)]
struct PreviewAccess {
    revision: u64,
    scanned: [usize; 3],
    allowed: [Vec<u32>; 3],
    categories: [HashMap<String, Vec<u32>>; 3],
    category_counts: [HashMap<String, usize>; 3],
}

fn preview_hash(id: &str) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hash);
    hash.finish()
}

fn preview_lookup(st: &M3uLoad, id: &str) -> Option<(Kind, u32)> {
    let &(kind, pos) = st.preview_ids.get(&preview_hash(id))?;
    let matches = |kind, pos: u32| match kind {
        Kind::Live => st.staging.live.get(pos as usize).is_some_and(|x| x.id == id),
        Kind::Vod => st.staging.vod.get(pos as usize).is_some_and(|x| x.id == id),
        Kind::Series => st.staging.series.get(pos as usize).is_some_and(|x| x.id == id),
    };
    if matches(kind, pos) { return Some((kind, pos)); }
    // Uma colisão de hash não deve ocultar outro item nem conceder acesso incorreto.
    for kind in [Kind::Live, Kind::Vod, Kind::Series] {
        if let Some(pos) = (0..st.staging.len(kind) as u32).find(|pos| matches(kind, *pos)) { return Some((kind, pos)); }
    }
    None
}

fn push_cached_episodes(st: &mut M3uLoad, rows: Vec<Episode>) -> Result<usize, String> {
    if st.incremental_eps_done { return Err("episódios já finalizados".into()); }
    let prefix = format!("{}:", st.source_id);
    if rows.iter().any(|x| !x.series_id.starts_with(&prefix)) { return Err("fonte inválida".into()); }
    let n = rows.len();
    for ep in rows {
        let slot = st.eps.series_slot(&ep.series_id);
        st.eps.push(slot, ep.season, ep.number, &ep.title, &ep.url);
        st.n_eps += 1;
    }
    Ok(n)
}

fn push_cached_vod(st: &mut M3uLoad, mut rows: Vec<Vod>) -> Result<usize, String> {
    if rows.iter().any(|x| x.source_id != st.source_id) { return Err("fonte inválida".into()); }
    let n = rows.len();
    for (i, row) in rows.iter_mut().enumerate() {
        if let Some((kind, plot)) = st.pending_plots.remove(&row.id) {
            if kind != Kind::Vod { return Err("tipo de detalhe inválido".into()); }
            row.plot = Some(plot);
        }
        let pos = (st.staging.vod.len() + i) as u32;
        st.preview_ids.insert(preview_hash(&row.id), (Kind::Vod, pos));
    }
    st.n_vod += n;
    st.staging.vod.extend(rows);
    Ok(n)
}


struct MergeJob {
    next: Store,
    source: String,
    kind: usize,
    pos: usize,
    incoming_live: Option<Vec<iptv_core::model::Channel>>,
    incoming_vod: Option<Vec<iptv_core::model::Vod>>,
    incoming_series: Option<Vec<iptv_core::model::Series>>,
    live_iter: Option<std::vec::IntoIter<iptv_core::model::Channel>>,
    vod_iter: Option<std::vec::IntoIter<iptv_core::model::Vod>>,
    series_iter: Option<std::vec::IntoIter<iptv_core::model::Series>>,
    scan_kind: usize,
    scan_pos: usize,
    others: [usize; 3],
    reserved: [bool; 3],
}

impl MergeJob {
    fn step(&mut self, old: &Store, budget: usize) -> bool {
        let mut left = budget.max(1);
        while self.scan_kind < 3 && left > 0 {
            if let Some((source, _)) = indexed_source_item(old, self.scan_kind, self.scan_pos) {
                if source != self.source { self.others[self.scan_kind] += 1; }
                self.scan_pos += 1;
                left -= 1;
            } else { self.scan_kind += 1; self.scan_pos = 0; }
        }
        if self.scan_kind < 3 { return false; }
        while self.kind < 3 && left > 0 {
            if !self.reserved[self.kind] {
                self.reserved[self.kind] = true;
                if self.others[self.kind] > 0 {
                    match self.kind {
                        0 => self.next.live.reserve_exact(self.others[0] + self.incoming_live.as_ref().map_or(0, Vec::len)),
                        1 => self.next.vod.reserve_exact(self.others[1] + self.incoming_vod.as_ref().map_or(0, Vec::len)),
                        _ => self.next.series.reserve_exact(self.others[2] + self.incoming_series.as_ref().map_or(0, Vec::len)),
                    }
                    return false;
                }
            }
            let size = old.len([Kind::Live, Kind::Vod, Kind::Series][self.kind]);
            if self.pos < size {
                if indexed_source_item(old, self.kind, self.pos).is_some_and(|(source, _)| source != self.source) {
                    self.next.merge_item(old, self.kind, self.pos);
                }
                self.pos += 1;
                left -= 1;
                continue;
            }
            // Se não sobrou outra fonte deste tipo, transfere o vetor sem recopiá-lo.
            let moved = match self.kind {
                0 if self.next.live.is_empty() && self.incoming_live.is_some() => { self.next.live = self.incoming_live.take().unwrap_or_default(); true }
                1 if self.next.vod.is_empty() && self.incoming_vod.is_some() => { self.next.vod = self.incoming_vod.take().unwrap_or_default(); true }
                2 if self.next.series.is_empty() && self.incoming_series.is_some() => { self.next.series = self.incoming_series.take().unwrap_or_default(); true }
                _ => false,
            };
            if moved { self.kind += 1; self.pos = 0; left -= 1; continue; }
            let added = match self.kind {
                0 => self.live_iter.get_or_insert_with(|| self.incoming_live.take().unwrap_or_default().into_iter()).next().map(|item| self.next.live.push(item)),
                1 => self.vod_iter.get_or_insert_with(|| self.incoming_vod.take().unwrap_or_default().into_iter()).next().map(|item| self.next.vod.push(item)),
                _ => self.series_iter.get_or_insert_with(|| self.incoming_series.take().unwrap_or_default().into_iter()).next().map(|item| self.next.series.push(item)),
            };
            if added.is_some() { left -= 1; } else { self.kind += 1; self.pos = 0; }
        }
        self.kind == 3
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn extension_of(url: &str) -> Option<String> {
    iptv_core::episode::extension_of(url)
}

impl Engine {
    /// Modo de sessão, nunca serializado junto aos dados do usuário.
    pub fn set_anonymous(&mut self, enabled: bool) { self.anonymous = enabled; self.core.set_anonymous(enabled); }
    pub fn anonymous(&self) -> bool { self.anonymous }

    pub fn new() -> Self {
        Self {
            anonymous: false,
            core: Core::default(),
            store: Store::default(),
            home_preview: Store::default(),
            guide: Guide::default(),
            guide_job: None,
            guide_source_job: None,
            guide_rematch_job: None,
            guide_job_epoch: 0,
            user: UserData {
                version: 1,
                ..UserData::default()
            },
            unlocked: false,
            live_context: None,
            ratings: Ratings::default(),
            imdb_queue_job: None,
            imdb_job_builder: None,
            tmdb_queue_job: None,
            metadata_cache: MetadataCache::default(),
            metadata_last_now: 0,
            actor_revision: 0,
            actor_index: RefCell::new(None),
            #[cfg(test)]
            actor_index_builds: std::cell::Cell::new(0),
            loading: None,
            xtream_staging: None,
            xtream_bypass_shrink: false,
            tracked: HashMap::new(),
            rebound: HashMap::new(),
            xtream_partial: None,
            source_diff: None,
            recommendation_ranker: None,
            recommendation_revision: 0,
            access_revision: 0,
            recommendation_candidates: Vec::new(),
            taste_credits: RefCell::new(HashMap::new()),
            anonymous_metadata: HashSet::new(),
            child_counts_cache: RefCell::new(None),
            history_seeded: HashMap::new(),
            version_indexes: RefCell::new([None, None, None]),
            version_build: None,
            access_index: RefCell::new(None),
            access_build: None,
            retired: Vec::new(),
        }
    }

    // ------------------------------------------------------------------ carga

    fn add_category(&mut self, seen: &mut HashSet<String>, kind: Kind, id: &str, name: &str) {
        if seen.insert(id.to_string()) {
            let order = self.store.cats[kind as usize].len() as u32;
            let locked = self.user.locked_categories.iter().any(|l| l == id);
            self.store.cats[kind as usize].push(Category {
                id: id.to_string(),
                name: name.to_string(),
                kind: kind.category_kind(),
                order,
                hidden: false,
                locked,
            });
        }
    }

    /// Carrega uma playlist M3U (substitui os itens anteriores da fonte).
    pub fn load_m3u(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.load_m3u_chunked(source_id, bytes, base, M3U_CHUNK)
    }

    pub fn load_m3u_chunked(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        base: Option<&str>,
        chunk: usize,
    ) -> Result<Value, String> {
        self.load_m3u_begin(source_id, base, chunk)?;
        self.load_m3u_push(bytes)?;
        self.load_m3u_end()
    }

    /// Carrega uma playlist guardada no formato dos blobs (`blob.rs`: gzip com cabeçalho, gzip
    /// puro ou texto antigo), descomprimindo em fluxo: o texto inteiro nunca existe na memória.
    pub fn load_m3u_packed(
        &mut self,
        source_id: &str,
        packed: &[u8],
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.load_m3u_begin(source_id, base, M3U_CHUNK)?;
        let r = crate::blob::unpack_stream_limited(packed, iptv_core::limits::MAX_DECODED_M3U, |c| self.load_m3u_push(c));
        match r {
            Ok(()) => self.load_m3u_end(),
            Err(e) => {
                self.loading = None;
                Err(e)
            }
        }
    }

    /// Descarta uma geração temporária após falha de rede ou armazenamento.
    pub fn abort_source_staging(&mut self) {
        self.loading = None;
        self.xtream_staging = None;
        self.source_diff = None;
    }

    /// Começa uma carga em fluxo: `load_m3u_push` com os pedaços do texto e `load_m3u_end`.
    pub fn load_m3u_begin(
        &mut self,
        source_id: &str,
        base: Option<&str>,
        chunk: usize,
    ) -> Result<(), String> {
        let base_url = match base.filter(|b| !b.is_empty()) {
            Some(b) => Some(Url::parse(b).map_err(|e| format!("base_url inválida: {e}"))?),
            None => None,
        };
        let seen = HashSet::new();
        self.loading = Some(M3uLoad {
            source_id: source_id.to_string(),
            staging: Store::default(),
            fatal: false,
            trusted: false,
            shrink_pending: false,
            trailing_orphan: false,
            invalid_entries: 0,
            prepared: false,
            incremental_ready: false,
            incremental_index_done: false,
            incremental_eps_done: false,
            version_job: None,
            access_job: None,
            merge_job: None,
            base_epoch: 0,
            cache_sorted: false,
            preview_ids: HashMap::new(),
            preview_access: RefCell::new(PreviewAccess::default()),
            pending_plots: HashMap::new(),
            base: base_url.clone(),
            chunk: chunk.max(64),
            carry: Vec::new(),
            first: true,
            seen,
            n_live: 0,
            n_vod: 0,
            n_eps: 0,
            warnings: 0,
            series_slots: HashMap::new(),
            header: Default::default(),
            epg_urls: Vec::new(),
            provider_epg_url: base_url.as_ref().and_then(|u| m3u::provider_epg_url(u.as_str())),
            eps: EpBlock::new(),
            reserve_job: None,
            reserved_old_count: None,
        });
        Ok(())
    }

    /// O cache já foi aceito anteriormente; ignora política de qualidade e encolhimento.
    pub fn trust_current_m3u(&mut self) -> Result<(), String> {
        let st = self.loading.as_mut().ok_or("carga M3U não iniciada")?;
        st.trusted = true;
        Ok(())
    }

    pub fn load_m3u_packed_cache(
        &mut self,
        id: &str,
        packed: &[u8],
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.load_m3u_begin(id, base, M3U_CHUNK)?;
        self.trust_current_m3u()?;
        match crate::blob::unpack_stream(packed, |c| self.load_m3u_push(c)) {
            Ok(()) => self.load_m3u_end(),
            Err(e) => {
                self.loading = None;
                Err(e)
            }
        }
    }

    /// Páginas pequenas do catálogo já analisado; o chamador valida o epoch entre páginas.
    pub fn parsed_cache_epoch(&self) -> u64 {
        self.store.epoch
    }

    /// Modelo comum da fonte; URLs de outras origens são preservadas integralmente.
    pub fn parsed_cache_template(&self, source: &str) -> String {
        let url = self.store.live.iter().find(|x| x.source_id == source).map(|x| x.url.clone())
            .or_else(|| self.store.vod.iter().find(|x| x.source_id == source).map(|x| x.url.clone()))
            .or_else(|| self.store.m3u_eps.get(source).and_then(|eps| eps.cache_page(0, 1).into_iter().next()).map(|ep| ep.url));
        let Some(url) = url else { return String::new(); };
        let Some(scheme) = url.find("://") else { return String::new(); };
        let start = scheme + 3;
        url[start..].find('/').map_or_else(String::new, |end| url[..start + end + 1].to_string())
    }

    pub fn parsed_cache_page_compact(&self, source: &str, kind: &str, offset: usize, limit: usize, template: &str) -> Result<Value, String> {
        let page = self.parsed_cache_page(source, kind, offset, limit)?;
        if kind == "episodes" { crate::cache_compact::compact_episodes(page, template) }
        else if kind == "vod" { crate::cache_compact::compact_vod(page, template) }
        else { crate::cache_compact::compact(page, template) }
    }

    /// O formato v6 usava o dicionário genérico para filmes.
    pub fn parsed_cache_page_legacy_compact(&self, source: &str, kind: &str, offset: usize, limit: usize, template: &str) -> Result<Value, String> {
        if kind == "vod" { crate::cache_compact::compact(self.parsed_cache_page(source, kind, offset, limit)?, template) }
        else { self.parsed_cache_page_compact(source, kind, offset, limit, template) }
    }

    pub fn parsed_cache_push_legacy_compact(&mut self, kind: &str, data: &str, template: &str) -> Result<usize, String> {
        if kind != "vod" { return self.parsed_cache_push_compact(kind, data, template); }
        let page = serde_json::from_str(data).map_err(|e| format!("página compacta inválida: {e}"))?;
        let expanded = crate::cache_compact::expand(page, template)?;
        self.parsed_cache_push_impl(kind, "", Some(expanded))
    }

    /// Índice de navegação sem sinopses, carregadas no bloco de detalhes.
    pub fn parsed_cache_page_light(&self, source: &str, kind: &str, offset: usize, limit: usize, template: &str) -> Result<Value, String> {
        let mut page = self.parsed_cache_page(source, kind, offset, limit)?;
        if matches!(kind, "vod" | "series") {
            for row in page["rows"].as_array_mut().ok_or("página inválida")? { row["plot"] = Value::Null; }
        }
        if kind == "episodes" { crate::cache_compact::compact_episodes(page, template) }
        else if kind == "vod" { crate::cache_compact::compact_vod(page, template) }
        else { crate::cache_compact::compact(page, template) }
    }

    pub fn parsed_cache_plot_page(&self, source: &str, kind: &str, offset: usize, limit: usize) -> Result<Value, String> {
        let limit = limit.clamp(1, 256);
        match kind {
            "detail_vod" => {
                let end = offset.saturating_add(limit).min(self.store.vod.len());
                let rows: Vec<_> = self.store.vod.get(offset..end).unwrap_or(&[]).iter().filter(|x| x.source_id == source).filter_map(|x| x.plot.as_ref().map(|plot| json!({"id": x.id, "plot": plot}))).collect();
                Ok(json!({"next": end, "done": end >= self.store.vod.len(), "rows": rows}))
            }
            "detail_series" => {
                let end = offset.saturating_add(limit).min(self.store.series.len());
                let rows: Vec<_> = self.store.series.get(offset..end).unwrap_or(&[]).iter().filter(|x| x.source_id == source).filter_map(|x| x.plot.as_ref().map(|plot| json!({"id": x.id, "plot": plot}))).collect();
                Ok(json!({"next": end, "done": end >= self.store.series.len(), "rows": rows}))
            }
            _ => Err("tipo de detalhe inválido".into()),
        }
    }

    pub fn parsed_cache_push_plots(&mut self, kind: &str, data: &str) -> Result<usize, String> {
        #[derive(Deserialize)] struct Plot { id: String, plot: String }
        #[derive(Deserialize)] struct Rows { rows: Vec<Plot> }
        let kind = match kind { "detail_vod" => Kind::Vod, "detail_series" => Kind::Series, _ => return Err("tipo de detalhe inválido".into()) };
        let rows: Rows = serde_json::from_str(data).map_err(|e| e.to_string())?;
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        let n = rows.rows.len();
        for row in rows.rows {
            match preview_lookup(st, &row.id) {
                Some((Kind::Vod, pos)) if kind == Kind::Vod => st.staging.vod[pos as usize].plot = Some(row.plot),
                Some((Kind::Series, pos)) if kind == Kind::Series => st.staging.series[pos as usize].plot = Some(row.plot),
                Some(_) => return Err("tipo de detalhe inválido".into()),
                None => { st.pending_plots.insert(row.id, (kind, row.plot)); }
            }
        }
        Ok(n)
    }

    /// Finaliza o bloco de episódios em fatias, permitindo abrir uma série antes dos outros tipos.
    pub fn parsed_cache_finish_episodes_step(&mut self, budget: usize) -> Result<bool, String> {
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        if st.incremental_eps_done { return Ok(true); }
        if !st.eps.finish_cached_step(budget) { return Ok(false); }
        let eps = std::mem::take(&mut st.eps);
        if !eps.is_empty() { st.staging.m3u_eps.insert(st.source_id.clone(), eps.into()); }
        st.incremental_eps_done = true;
        Ok(true)
    }

    pub fn parsed_cache_push_compact(&mut self, kind: &str, data: &str, template: &str) -> Result<usize, String> {
        if kind == "episodes" {
            let rows = crate::cache_compact::expand_episodes(data, template)?;
            return push_cached_episodes(self.loading.as_mut().ok_or("cache não iniciado")?, rows);
        }
        if kind == "vod" {
            let st = self.loading.as_mut().ok_or("cache não iniciado")?;
            let rows = crate::cache_compact::expand_vod(data, template, &st.source_id)?;
            return push_cached_vod(st, rows);
        }
        let page = serde_json::from_str(data).map_err(|e| format!("página compacta inválida: {e}"))?;
        let expanded = crate::cache_compact::expand(page, template)?;
        self.parsed_cache_push_impl(kind, "", Some(expanded))
    }

    /// Registra reproduções reais, sem incluir prévias nem tentativas de abertura.
    pub fn cache_record_use(&mut self, id: &str, now: i64) -> bool {
        if self.anonymous { return false; }
        let kind = self.store.by_id.get(id).map(|(kind, _)| *kind)
            .or_else(|| self.preview_pos(id).map(|(kind, _)| kind))
            .or_else(|| self.home_pos(id).map(|(kind, _)| kind))
            .or_else(|| self.find_episode(id).map(|_| Kind::Series));
        let Some(kind) = kind else { return false; };
        let source = self.cache_item_source(id);
        self.user.cache_uses.push(CacheUse { kind: kind.name().into(), at: now, id: id.into(), source });
        if self.user.cache_uses.len() > 128 {
            self.user.cache_uses.drain(..self.user.cache_uses.len() - 128);
        }
        true
    }

    /// Frequência recente ponderada, com o último uso como desempate.
    pub fn cache_kind_order(&self, now: i64) -> Value {
        let mut scores = [(0u32, i64::MIN, Kind::Live), (0, i64::MIN, Kind::Vod), (0, i64::MIN, Kind::Series)];
        for usage in self.user.cache_uses.iter().rev().take(128) {
            let Some(kind) = Kind::parse(&usage.kind) else { continue; };
            let age = now.saturating_sub(usage.at).max(0);
            let weight = if age <= 7 * 86400 { 4 } else if age <= 30 * 86400 { 2 } else if age <= 90 * 86400 { 1 } else { 0 };
            let score = &mut scores[kind as usize];
            score.0 += weight;
            if weight != 0 { score.1 = score.1.max(usage.at); }
        }
        scores.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| (a.2 as u8).cmp(&(b.2 as u8))));
        json!(scores.map(|(_, _, kind)| kind.name()))
    }

    fn cache_item_source(&self, id: &str) -> Option<String> {
        let id = id.strip_prefix("ep:").and_then(|s| s.rsplit_once(':').map(|(series, _)| series)).unwrap_or(id);
        let source = |store: &Store, kind: Kind, pos: u32| match kind {
            Kind::Live => store.live.get(pos as usize).map(|x| x.source_id.clone()),
            Kind::Vod => store.vod.get(pos as usize).map(|x| x.source_id.clone()),
            Kind::Series => store.series.get(pos as usize).map(|x| x.source_id.clone()),
        };
        self.preview_pos(id).and_then(|(kind, pos)| source(self.preview_store()?, kind, pos))
            .or_else(|| self.store.by_id.get(id).and_then(|&(kind, pos)| source(&self.store, kind, pos)))
            .or_else(|| self.home_pos(id).and_then(|(kind, pos)| source(&self.home_preview, kind, pos)))
    }

    /// Ordena apenas as fontes fornecidas; empates preservam a ordem original.
    pub fn cache_source_order(&self, sources: &[String], now: i64) -> Value {
        let mut scores: Vec<_> = sources.iter().enumerate().map(|(i, source)| (0u32, i64::MIN, i, source)).collect();
        for usage in self.user.cache_uses.iter().rev().take(128) {
            let source = usage.source.clone().or_else(|| self.cache_item_source(&usage.id));
            let Some(score) = scores.iter_mut().find(|score| Some(score.3.as_str()) == source.as_deref()) else { continue; };
            let age = now.saturating_sub(usage.at).max(0);
            let weight = if age <= 7 * 86400 { 4 } else if age <= 30 * 86400 { 2 } else if age <= 90 * 86400 { 1 } else { 0 };
            score.0 += weight;
            if weight != 0 { score.1 = score.1.max(usage.at); }
        }
        scores.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
        json!(scores.into_iter().map(|score| score.3).collect::<Vec<_>>())
    }

    pub fn cache_requested_kind(&self) -> &'static str {
        match self.core.snapshot().screen {
            Screen::Live => "live",
            Screen::Movies => "vod",
            Screen::Series => "series",
            _ => "",
        }
    }

    /// Converte o histórico anterior a esta versão quando o catálogo já está disponível.
    pub fn cache_seed_history(&mut self) {
        if self.anonymous { return; }
        if self.history_seeded.get(&self.user.active_profile) == Some(&self.store.epoch) { return; }
        self.history_seeded.insert(self.user.active_profile.clone(), self.store.epoch);
        let known: HashSet<_> = self.user.cache_uses.iter().map(|event| event.id.clone()).collect();
        let mut events: Vec<CacheUse> = self
            .user
            .progress
            .iter()
            .chain(self.user.recommendation_history.iter())
            .chain(self.user.episode_history.iter())
            .filter_map(|(id, progress)| {
                if known.contains(id) { return None; }
                let kind = self.store.by_id.get(id).map(|(kind, _)| *kind)
                    .or_else(|| self.find_episode(id).map(|_| Kind::Series))?;
                Some(CacheUse { kind: kind.name().into(), at: progress.at, id: id.clone(), source: self.cache_item_source(id) })
            }).collect();
        events.sort_by_key(|event| std::cmp::Reverse(event.at));
        let mut seen = HashSet::new();
        events.retain(|event| seen.insert(event.id.clone()));
        events.append(&mut self.user.cache_uses);
        events.sort_by_key(|item| item.at);
        if events.len() > 128 { events.drain(..events.len() - 128); }
        self.user.cache_uses = events;
    }

    /// Importa tipos e datas já conhecidos pela retomada anterior, sem precisar do catálogo.
    pub fn cache_import_history(&mut self, data: &str) -> Result<bool, String> {
        if self.anonymous { return Ok(false); }
        if self.user.cache_history_migrated { return Ok(false); }
        let input: Vec<CacheUse> = serde_json::from_str(data).map_err(|e| e.to_string())?;
        let known: HashSet<_> = self.user.cache_uses.iter().map(|event| event.id.clone()).collect();
        let mut events: Vec<_> = input.into_iter().filter_map(|mut event| {
            event.kind = match event.kind.as_str() { "episode" | "series" => "series", "vod" => "vod", "live" => "live", _ => return None }.into();
            (!event.id.is_empty() && event.at > 0 && !known.contains(&event.id)).then_some(event)
        }).collect();
        events.sort_by_key(|event| event.at);
        let mut seen = HashSet::new();
        events.reverse();
        events.retain(|event| seen.insert(event.id.clone()));
        events.truncate(128);
        events.reverse();
        events.append(&mut self.user.cache_uses);
        events.sort_by_key(|event| event.at);
        if events.len() > 128 { events.drain(..events.len() - 128); }
        self.user.cache_uses = events;
        self.user.cache_history_migrated = true;
        Ok(true)
    }

    /// Itens pessoais de todas as contas, resolvidos por ID na geração publicada.
    pub fn cache_home_page(&self, source: &str, extra: &[String]) -> Value {
        fn recent(map: &HashMap<String, Progress>, limit: usize, add: &mut impl FnMut(&str)) {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| b.1.at.cmp(&a.1.at).then_with(|| a.0.cmp(b.0)));
            for (id, _) in entries.into_iter().take(limit) { add(id); }
        }
        let mut seen = HashSet::<String>::new();
        let mut ids = Vec::<String>::new();
        let mut add = |id: &str| {
            if !id.is_empty() && seen.insert(id.to_owned()) { ids.push(id.to_owned()); }
            if let Some((series, _)) = id.strip_prefix("ep:").and_then(|s| s.rsplit_once(':')) {
                if seen.insert(series.to_owned()) { ids.push(series.to_owned()); }
            }
        };
        for id in self.user.favorites.iter().take(12) { add(id); }
        recent(&self.user.progress, 60, &mut add);
        recent(&self.user.recommendation_history, 20, &mut add);
        recent(&self.user.episode_history, 20, &mut add);
        for id in self.user.cache_recommendations.iter().take(40) { add(id); }
        for usage in self.user.cache_uses.iter().rev().take(20) { add(&usage.id); }
        for data in self.user.profile_data.values() {
            for id in data.favorites.iter().take(12) { add(id); }
            recent(&data.progress, 60, &mut add);
            recent(&data.recommendation_history, 20, &mut add);
            recent(&data.episode_history, 20, &mut add);
            for id in data.cache_recommendations.iter().take(40) { add(id); }
            for usage in data.cache_uses.iter().rev().take(20) { add(&usage.id); }
        }
        for id in extra.iter().take(512) { add(id); }
        let mut live = Vec::new(); let mut vod = Vec::new(); let mut series = Vec::new();
        for id in ids.into_iter().take(4096) {
            let Some((kind, pos)) = self.store.by_id.get(&id).copied() else { continue; };
            match kind {
                Kind::Live => { let x = &self.store.live[pos as usize]; if x.source_id == source { live.push(x.clone()); } }
                Kind::Vod => { let x = &self.store.vod[pos as usize]; if x.source_id == source { let mut item = x.clone(); item.plot = None; vod.push(item); } }
                Kind::Series => { let x = &self.store.series[pos as usize]; if x.source_id == source { let mut item = x.clone(); item.plot = None; series.push(item); } }
            }
        }
        json!({"source": source, "live": live, "vod": vod, "series": series})
    }

    pub fn cache_home_load(&mut self, source: &str, data: &str) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct Home { source: String, live: Vec<Channel>, vod: Vec<Vod>, series: Vec<Series> }
        let data: Home = serde_json::from_str(data).map_err(|e| e.to_string())?;
        let total = data.live.len() + data.vod.len() + data.series.len();
        if data.source != source || total > 4096 || data.live.iter().any(|x| x.source_id != source)
            || data.vod.iter().any(|x| x.source_id != source) || data.series.iter().any(|x| x.source_id != source) { return Err("prévia inválida".into()); }
        for item in data.live { let pos = self.home_preview.live.len() as u32; self.home_preview.by_id.insert(item.id.clone(), (Kind::Live, pos)); self.home_preview.live.push(item); }
        for item in data.vod { let pos = self.home_preview.vod.len() as u32; self.home_preview.by_id.insert(item.id.clone(), (Kind::Vod, pos)); self.home_preview.vod.push(item); }
        for item in data.series { let pos = self.home_preview.series.len() as u32; self.home_preview.by_id.insert(item.id.clone(), (Kind::Series, pos)); self.home_preview.series.push(item); }
        Ok(total)
    }

    pub fn cache_home_clear(&mut self) { self.home_preview = Store::default(); }
    pub fn cache_home_count(&self) -> usize { self.home_preview.by_id.len() }
    pub fn cache_recommendations(&self) -> Value {
        Value::Array(self.user.cache_recommendations.iter().filter_map(|id| self.item(id)).collect())
    }

    pub fn cache_recommendations_set(&mut self, ids: Vec<String>) -> bool {
        let mut seen = HashSet::new();
        let ids: Vec<_> = ids.into_iter().filter(|id| self.store.by_id.get(id).is_some_and(|(kind, _)| *kind != Kind::Live) && self.allowed_id(id) && seen.insert(id.clone())).take(40).collect();
        if self.user.cache_recommendations == ids { return false; }
        self.user.cache_recommendations = ids;
        true
    }

    fn home_pos(&self, id: &str) -> Option<(Kind, u32)> {
        let (kind, pos) = *self.home_preview.by_id.get(id)?;
        (!locked_in_store(&self.home_preview, &self.user, self.unlocked, kind, pos)).then_some((kind, pos))
    }

    pub fn parsed_cache_page(
        &self,
        source: &str,
        kind: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let limit = limit.clamp(1, if kind == "episodes" { 2048 } else { 256 });
        match kind {
            "live" => {
                let end = offset.saturating_add(limit).min(self.store.live.len());
                let rows: Vec<_> = self
                    .store
                    .live
                    .get(offset..end)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|x| x.source_id == source)
                    .map(|x| {
                        let mut x = x.clone();
                        if self.store.is_auto_numbered(&x.id) {
                            x.number = None;
                        }
                        x
                    })
                    .collect();
                Ok(json!({"next": end, "done": end >= self.store.live.len(), "rows": rows}))
            }
            "vod" => {
                let end = offset.saturating_add(limit).min(self.store.vod.len());
                let rows: Vec<_> = self
                    .store
                    .vod
                    .get(offset..end)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|x| x.source_id == source)
                    .collect();
                Ok(json!({"next": end, "done": end >= self.store.vod.len(), "rows": rows}))
            }
            "series" => {
                let end = offset.saturating_add(limit).min(self.store.series.len());
                let rows: Vec<_> = self
                    .store
                    .series
                    .get(offset..end)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|x| x.source_id == source)
                    .collect();
                Ok(json!({"next": end, "done": end >= self.store.series.len(), "rows": rows}))
            }
            "episodes" => {
                let eps = self.store.m3u_eps.get(source);
                let len = eps.map_or(0, |e| e.len());
                let end = offset.saturating_add(limit).min(len);
                let rows = eps.map_or_else(Vec::new, |e| e.cache_page(offset, limit));
                Ok(json!({"next": end, "done": end >= len, "rows": rows}))
            }
            "metadata" => Ok(json!({"cats": self.store.cats})),
            "meta_live" | "meta_vod" | "meta_series" => {
                let kind = match kind { "meta_live" => 0, "meta_vod" => 1, _ => 2 };
                let cats = &self.store.cats[kind];
                let end = offset.saturating_add(limit).min(cats.len());
                Ok(json!({"next": end, "done": end >= cats.len(), "rows": cats.get(offset..end).unwrap_or(&[])}))
            }
            _ => Err("tipo de cache inválido".into()),
        }
    }

    /// Restaura páginas já analisadas na mesma área temporária usada pelo parser.
    pub fn parsed_cache_begin(&mut self, source: &str) -> Result<(), String> {
        self.load_m3u_begin(source, None, M3U_CHUNK)?;
        self.trust_current_m3u()?;
        self.loading.as_mut().ok_or("cache não iniciado")?.cache_sorted = true;
        Ok(())
    }
    /// Reserva uma estrutura por chamada conforme as contagens validadas do manifesto.
    pub fn parsed_cache_reserve(&mut self, kind: &str, count: usize) -> Result<(), String> {
        if count > 5_000_000 { return Err("contagem de cache excessiva".into()); }
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        match kind {
            "live" => st.staging.live.reserve_exact(count),
            "vod" => st.staging.vod.reserve_exact(count),
            "series" => st.staging.series.reserve_exact(count),
            "episodes" => st.eps.reserve_records(count),
            "episode_series" => st.eps.reserve_series(count),
            "episode_arena" => st.eps.reserve_arena(count.saturating_mul(128).min(64 * 1024 * 1024)),
            _ => return Err("tipo de reserva inválido".into()),
        }
        Ok(())
    }

    pub fn parsed_cache_push(&mut self, kind: &str, json: &str) -> Result<usize, String> {
        self.parsed_cache_push_impl(kind, json, None)
    }
    fn parsed_cache_push_impl(&mut self, kind: &str, json: &str, value: Option<Value>) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct Rows<T> {
            rows: Vec<T>,
        }
        #[derive(Deserialize)]
        struct Metadata {
            cats: [Vec<Category>; 3],
        }
        fn decode<T: serde::de::DeserializeOwned>(json: &str, value: Option<Value>) -> Result<T, String> {
            match value {
                Some(value) => serde_json::from_value(value).map_err(|e| e.to_string()),
                None => serde_json::from_str(json).map_err(|e| e.to_string()),
            }
        }
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        let count = match kind {
            "live" => {
                let rows: Vec<Channel> = decode::<Rows<Channel>>(json, value)?.rows;
                if rows.iter().any(|x| x.source_id != st.source_id) {
                    return Err("fonte inválida".into());
                }
                let n = rows.len();
                for (i, row) in rows.iter().enumerate() {
                    let pos = (st.staging.live.len() + i) as u32;
                    st.preview_ids.insert(preview_hash(&row.id), (Kind::Live, pos));
                }
                st.n_live += n;
                st.staging.live.extend(rows);
                n
            }
            "vod" => {
                let rows: Vec<Vod> = decode::<Rows<Vod>>(json, value)?.rows;
                push_cached_vod(st, rows)?
            }
            "series" => {
                let mut rows: Vec<Series> = decode::<Rows<Series>>(json, value)?.rows;
                if rows.iter().any(|x| x.source_id != st.source_id) {
                    return Err("fonte inválida".into());
                }
                let n = rows.len();
                for (i, row) in rows.iter_mut().enumerate() {
                    if let Some((kind, plot)) = st.pending_plots.remove(&row.id) {
                        if kind != Kind::Series { return Err("tipo de detalhe inválido".into()); }
                        row.plot = Some(plot);
                    }
                    let pos = (st.staging.series.len() + i) as u32;
                    st.preview_ids.insert(preview_hash(&row.id), (Kind::Series, pos));
                }
                st.staging.series.extend(rows);
                n
            }
            "episodes" => {
                let rows: Vec<Episode> = decode::<Rows<Episode>>(json, value)?.rows;
                push_cached_episodes(st, rows)?
            }
            "metadata" => {
                st.staging.cats = decode::<Metadata>(json, value)?.cats;
                0
            }
            "meta_live" | "meta_vod" | "meta_series" => {
                let kind = match kind { "meta_live" => 0, "meta_vod" => 1, _ => 2 };
                let rows = decode::<Rows<Category>>(json, value)?.rows;
                if rows.iter().any(|c| c.kind != [iptv_core::model::CategoryKind::Live, iptv_core::model::CategoryKind::Vod, iptv_core::model::CategoryKind::Series][kind]) {
                    return Err("categoria inválida".into());
                }
                let count = rows.len();
                st.staging.cats[kind].extend(rows);
                count
            }
            _ => return Err("tipo de cache inválido".into()),
        };
        Ok(count)
    }
    /// Prepara a geração temporária sem alterar o catálogo publicado.
    pub fn parsed_cache_index_begin(&mut self) -> Result<bool, String> {
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        if !st.pending_plots.is_empty() { return Err("detalhes sem item correspondente".into()); }
        st.base_epoch = self.store.epoch;
        if !self.store.live.is_empty() || !self.store.vod.is_empty() || !self.store.series.is_empty()
            || !self.store.accounts.is_empty() || !self.store.episodes.is_empty() || !self.store.m3u_eps.is_empty() {
            let next = self.store.merge_shell(&st.staging, &st.source_id);
            let incoming = std::mem::take(&mut st.staging);
            st.merge_job = Some(MergeJob { next, source: st.source_id.clone(), kind: 0, pos: 0,
                incoming_live: Some(incoming.live), incoming_vod: Some(incoming.vod),
                incoming_series: Some(incoming.series), live_iter: None, vod_iter: None, series_iter: None,
                scan_kind: 0, scan_pos: 0, others: [0; 3], reserved: [false; 3] });
            return Ok(true);
        }
        st.staging.epoch = self.store.epoch;
        st.staging.begin_incremental_index();
        Ok(true)
    }

    pub fn parsed_cache_index_step(&mut self, budget: usize) -> Result<bool, String> {
        let restricted = self.active_child() || !self.user.source_selection.disabled.is_empty()
            || !self.user.hidden_categories.is_empty() || (!self.unlocked && !self.user.locked_categories.is_empty());
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        if st.base_epoch != self.store.epoch { return Err("catálogo alterado durante restauração".into()); }
        if let Some(job) = st.merge_job.as_mut() {
            if !job.step(&self.store, budget) { return Ok(false); }
            st.staging = st.merge_job.take().expect("geração em construção").next;
            st.staging.begin_incremental_index();
            return Ok(false);
        }
        if !st.incremental_index_done {
            if !st.staging.incremental_index_step(budget)? {
                return Ok(false);
            }
            st.incremental_index_done = true;
        }
        if !st.incremental_eps_done {
            if st.cache_sorted {
                if !st.eps.finish_cached_step(budget) { return Ok(false); }
            } else if !st.eps.finish_step(budget) {
                return Ok(false);
            }
            let eps = std::mem::take(&mut st.eps);
            if !eps.is_empty() {
                st.staging.m3u_eps.insert(st.source_id.clone(), eps.into());
            }
            st.incremental_eps_done = true;
        }
        let job = st.version_job.get_or_insert_with(VersionJob::new);
        if !job.step(&st.staging, budget) { return Ok(false); }
        if restricted {
            if st.access_job.as_ref().is_some_and(|job| job.index.revision != self.access_revision) { st.access_job = None; }
            let job = st.access_job.get_or_insert_with(|| AccessJob::new(st.staging.epoch, self.access_revision));
            if !job.step(&st.staging, &self.user, self.unlocked, budget) { return Ok(false); }
        } else { st.access_job = None; }
        st.incremental_ready = true;
        Ok(true)
    }

    pub fn parsed_cache_commit_indexed(&mut self) -> Result<Value, String> {
        let mut st = self.loading.take().ok_or("cache não iniciado")?;
        if !st.incremental_ready {
            self.loading = Some(st);
            return Err("índice incompleto".into());
        }
        if st.base_epoch != self.store.epoch || st.staging.epoch != self.store.epoch.saturating_add(1)
        {
            self.loading = Some(st);
            return Err("catálogo alterado durante restauração".into());
        }
        let result = json!({"live": st.n_live, "vod": st.n_vod, "series": st.series_slots.len(), "episodes": st.n_eps, "warnings": st.warnings, "epg_urls": st.epg_urls, "provider_epg_url": if st.epg_urls.is_empty() { st.provider_epg_url.as_deref() } else { None }});
        st.staging.refresh_merge_aux(&self.store, &st.source_id);
        self.rebind_user_ids(&st.source_id, &mut st.staging);
        let versions = st.version_job.take().map_or([None, None, None], |job| job.ready);
        let old_versions = std::mem::replace(&mut *self.version_indexes.borrow_mut(), versions);
        *self.access_index.borrow_mut() = st.access_job.take().map(|job| job.index)
            .filter(|index| index.revision == self.access_revision);
        let old = std::mem::replace(&mut self.store, st.staging);
        self.retired.push(RetiredGeneration { store: old.retire(), versions: old_versions });
        self.resolve_episodes(None);
        Ok(result)
    }

    /// Libera gradualmente as gerações que já não estão visíveis.
    pub fn retired_cleanup_step(&mut self, budget: usize) -> bool {
        let Some(retired) = self.retired.last_mut() else { return true };
        let mut left = budget.max(1);
        for index in retired.versions.iter_mut().flatten() {
            while left > 0 {
                if index.keys.pop().is_some() || index.members.pop().is_some() { left -= 1; } else { break; }
            }
            if left == 0 { return false; }
        }
        if !retired.store.step(left) { return false; }
        self.retired.pop();
        self.retired.is_empty()
    }

    pub fn parsed_cache_commit(&mut self) -> Result<Value, String> {
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        st.prepared = true;
        self.load_m3u_commit()
    }

    /// Confirma uma redução já detectada, sem desativar validação de conteúdo.
    pub fn accept_m3u_shrink(&mut self) -> Result<(), String> {
        let st = self.loading.as_mut().ok_or("carga M3U não iniciada")?;
        if !st.shrink_pending {
            return Err("nenhuma redução pendente".into());
        }
        st.shrink_pending = false;
        st.prepared = true;
        Ok(())
    }

    /// Entrega mais texto da playlist. Só os blocos completos (cortados antes de um `#EXTINF`)
    /// são analisados; o resto espera o próximo pedaço, então o pico de memória é um bloco.
    pub fn load_m3u_push(&mut self, data: &[u8]) -> Result<(), String> {
        let mut st = self.loading.take().ok_or("carga M3U não iniciada")?;
        if st.prepared {
            self.loading = Some(st);
            return Err("carga já preparada".into());
        }
        for piece in data.chunks(st.chunk) {
            st.carry.extend_from_slice(piece);
            if st.carry.len() >= st.chunk {
                self.m3u_flush(&mut st, false);
            }
        }
        self.loading = Some(st);
        Ok(())
    }

    /// Conta a geração antiga e prepara um buffer por chamada, antes de receber texto.
    pub fn load_m3u_reserve_begin(&mut self) -> Result<(), String> {
        let st = self.loading.as_mut().ok_or("carga M3U não iniciada")?;
        st.reserve_job = Some(M3uReserveJob { epoch: self.store.epoch, ..M3uReserveJob::default() });
        Ok(())
    }

    pub fn load_m3u_reserve_step(&mut self, budget: usize) -> Result<bool, String> {
        let st = self.loading.as_mut().ok_or("carga M3U não iniciada")?;
        let job = st.reserve_job.as_mut().ok_or("reserva não iniciada")?;
        if job.epoch != self.store.epoch { return Err("catálogo alterado durante carga".into()); }
        let mut left = budget.max(1);
        while job.phase == 0 && left > 0 {
            if let Some((source, _)) = indexed_source_item(&self.store, job.kind, job.pos) {
                if source == st.source_id { job.counts[job.kind] += 1; }
                job.pos += 1;
                left -= 1;
            } else {
                job.kind += 1;
                job.pos = 0;
                if job.kind == 3 { job.phase = 1; }
            }
        }
        if job.phase == 0 { return Ok(false); }
        let extra = |n: usize| n.saturating_add(n / 4).saturating_add(16);
        let old_eps = self.store.m3u_eps.get(&st.source_id);
        match job.phase {
            1 => st.staging.live.reserve_exact(extra(job.counts[0])),
            2 => st.staging.vod.reserve_exact(extra(job.counts[1])),
            3 => st.staging.series.reserve_exact(extra(job.counts[2])),
            4 => st.series_slots.reserve(extra(job.counts[2])),
            5 => st.eps.reserve_records(extra(old_eps.map_or(0, |eps| eps.len()))),
            6 => st.eps.reserve_arena(extra(old_eps.map_or(0, |eps| eps.arena_bytes()))),
            7 => st.eps.reserve_series(extra(job.counts[2])),
            _ => {
                st.reserved_old_count = Some((job.epoch, job.counts.iter().sum()));
                st.reserve_job = None;
                return Ok(true);
            }
        }
        job.phase += 1;
        Ok(false)
    }

    /// Termina a carga: ordena os episódios, reconstrói os índices e devolve o resumo.
    pub fn load_m3u_end(&mut self) -> Result<Value, String> {
        self.load_m3u_prepare()?;
        self.load_m3u_commit()
    }

    /// Finaliza e valida, mantendo a geração antiga visível até o commit.
    pub fn load_m3u_prepare(&mut self) -> Result<(), String> {
        let mut st = self.loading.take().ok_or("carga M3U não iniciada")?;
        self.m3u_flush(&mut st, true);
        let n_new = st.n_live + st.n_vod + st.series_slots.len();
        let n_old = if let Some((epoch, count)) = st.reserved_old_count {
            if epoch != self.store.epoch {
                self.loading = Some(st);
                return Err("catálogo alterado durante carga".into());
            }
            count
        } else { self
            .store
            .live
            .iter()
            .filter(|v| v.source_id == st.source_id)
            .count()
            + self
                .store
                .vod
                .iter()
                .filter(|v| v.source_id == st.source_id)
                .count()
            + self
                .store
                .series
                .iter()
                .filter(|v| v.source_id == st.source_id)
                .count() };
        let valid = st.n_live + st.n_vod + st.n_eps;
        let too_many_invalid =
            st.invalid_entries.saturating_mul(5) > valid.saturating_add(st.invalid_entries);
        if !st.trusted {
            if st.fatal {
                return Err("source_invalid".into());
            }
            if st.trailing_orphan {
                return Err("source_truncated".into());
            }
            if too_many_invalid {
                return Err("source_invalid_ratio".into());
            }
            if n_new == 0 {
                return Err("source_empty".into());
            }
        }
        if !st.trusted && n_new.saturating_mul(2) < n_old {
            st.shrink_pending = true;
            self.loading = Some(st);
            return Err(format!("source_shrunk:{n_old}:{n_new}"));
        }
        st.prepared = true;
        self.loading = Some(st);
        Ok(())
    }

    /// Publica uma geração previamente validada.
    pub fn load_m3u_commit(&mut self) -> Result<Value, String> {
        let mut st = self.loading.take().ok_or("carga M3U não preparada")?;
        if !st.prepared {
            self.loading = Some(st);
            return Err("carga M3U não preparada".into());
        }
        self.rebind_user_ids(&st.source_id, &mut st.staging);
        self.store.drop_items(&st.source_id);
        self.store.live.append(&mut st.staging.live);
        self.store.vod.append(&mut st.staging.vod);
        self.store.series.append(&mut st.staging.series);
        for kind in 0..3 {
            let known: HashSet<_> = self.store.cats[kind].iter().map(|c| c.id.clone()).collect();
            self.store.cats[kind].extend(
                st.staging.cats[kind]
                    .drain(..)
                    .filter(|c| !known.contains(&c.id)),
            );
        }
        let mut eps = std::mem::take(&mut st.eps);
        eps.finish();
        let n_series = st.series_slots.len();
        if !eps.is_empty() {
            self.store.m3u_eps.insert(st.source_id.clone(), eps.into());
        }
        self.store.reindex();
        self.store.prepare_search();
        self.resolve_episodes(None);
        Ok(json!({
            "live": st.n_live, "vod": st.n_vod, "series": n_series, "episodes": st.n_eps,
            "warnings": st.warnings, "epg_urls": st.epg_urls,
            "provider_epg_url": if st.epg_urls.is_empty() { st.provider_epg_url.as_deref() } else { None }
        }))
    }

    /// Analisa o que está no `carry` (tudo, se `last`; senão até o último `\n#EXTINF`).
    fn m3u_flush(&mut self, st: &mut M3uLoad, last: bool) {
        const MARK: &[u8] = b"\n#EXTINF";
        // HLS é um canal só: espera o arquivo todo (as `#EXTINF` de um stream HLS são segmentos)
        if !last && st.first && m3u::hls_detect(&st.carry) {
            return;
        }
        let cut = if last {
            st.carry.len()
        } else {
            match st.carry.windows(MARK.len()).rposition(|w| w == MARK) {
                Some(p) if p > 0 => p + 1,
                // sem `#EXTINF` (lista só de URLs): corta na última linha quando já passou do dobro
                _ if st.carry.len() >= st.chunk * 2 => st
                    .carry
                    .iter()
                    .rposition(|b| *b == b'\n')
                    .map_or(0, |p| p + 1),
                _ => 0,
            }
        };
        if cut == 0 {
            return;
        }
        let pl = {
            let part = &st.carry[..cut];
            if st.first && m3u::invalid_payload_prefix(part) {
                st.fatal = true;
            }
            if st.first && last {
                // arquivo inteiro: único caso em que vale detectar HLS
                m3u::parse(part, st.base.as_ref())
            } else if st.first {
                m3u::parse_plain(part, st.base.as_ref())
            } else {
                let mut buf = Vec::with_capacity(part.len() + 8);
                buf.extend_from_slice(b"#EXTM3U\n");
                buf.extend_from_slice(part);
                m3u::parse_plain(&buf, st.base.as_ref())
            }
        };
        st.carry.drain(..cut);
        if st.first {
            st.first = false;
            st.header = pl.header_attrs.clone();
            st.epg_urls = pl.epg_urls();
        }
        st.trailing_orphan = pl.trailing_orphan;
        st.invalid_entries += pl
            .warnings
            .iter()
            .filter(|w| matches!(w, m3u::Warning::OrphanExtinf(_)))
            .count();
        st.warnings += pl.warnings.len();
        let source_id = st.source_id.clone();
        for e in &pl.entries {
            self.ingest_entry(st, &source_id, e);
        }
    }

    fn ingest_entry(&mut self, st: &mut M3uLoad, source_id: &str, e: &m3u::M3uEntry) {
        if st.epg_urls.is_empty() && st.provider_epg_url.is_none() {
            st.provider_epg_url = m3u::provider_epg_url(&e.url);
        }
        let (class, parsed) = classify(&e.url, &e.title);
        let kind = match class {
            EntryClass::Live => Kind::Live,
            EntryClass::Movie => Kind::Vod,
            EntryClass::Episode => Kind::Series,
        };
        let cat_id = e.group.as_deref().filter(|g| !g.is_empty()).map(|g| {
            let id = stable_id(&format!("grp|{}|{g}", kind.name()));
            if st.seen.insert(id.clone()) {
                st.staging.cats[kind as usize].push(Category {
                    id: id.clone(),
                    name: g.to_string(),
                    kind: kind.category_kind(),
                    order: st.staging.cats[kind as usize].len() as u32,
                    hidden: false,
                    locked: self.user.locked_categories.iter().any(|l| l == &id),
                });
            }
            id
        });
        let logo = e.attrs.get("tvg-logo").filter(|s| !s.is_empty()).cloned();
        match class {
            EntryClass::Live => {
                let mut ch = m3u::entry_to_channel(e, source_id, &st.header);
                ch.category_id = cat_id;
                st.staging.live.push(ch);
                st.n_live += 1;
            }
            EntryClass::Movie => {
                st.staging.vod.push(Vod {
                    id: stable_id(&e.url),
                    source_id: source_id.to_string(),
                    title: e.title.clone(),
                    cover: logo,
                    plot: None,
                    year: None,
                    rating: None,
                    duration_secs: None,
                    container: extension_of(&e.url),
                    category_id: cat_id,
                    url: e.url.clone(),
                });
                st.n_vod += 1;
            }
            EntryClass::Episode => {
                let (name, season, number, ep_title) = match parsed {
                    Some(p) => (p.series, p.season, p.number, p.title),
                    None => (e.title.clone(), 1, 0, String::new()),
                };
                let key = iptv_core::episode::series_key(&name);
                let slot = match st.series_slots.get(&key) {
                    Some(s) => *s,
                    None => {
                        let id =
                            format!("{source_id}:m3u-{}", iptv_core::episode::series_hash(&key));
                        st.staging.series.push(Series {
                            id: id.clone(),
                            source_id: source_id.to_string(),
                            title: name.clone(),
                            cover: logo,
                            plot: None,
                            rating: None,
                            category_id: cat_id,
                        });
                        let slot = st.eps.series_slot(&id);
                        st.series_slots.insert(key, slot);
                        slot
                    }
                };
                let number = if number == 0 {
                    st.eps.count_of(slot) + 1
                } else {
                    number
                };
                let title = if ep_title.is_empty() {
                    e.title.as_str()
                } else {
                    ep_title.as_str()
                };
                st.eps.push(slot, season, number, title, &e.url);
                st.n_eps += 1;
            }
        }
    }

    /// Carrega categorias + itens Xtream já baixados pelo JS (`kind`: live|vod|series).
    #[allow(clippy::too_many_arguments)]
    pub fn load_xtream(
        &mut self,
        source_id: &str,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories_json: &str,
        items_json: &str,
    ) -> Result<Value, String> {
        self.load_xtream_fragment(
            source_id,
            base,
            username,
            password,
            kind,
            categories_json,
            items_json,
            false,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn load_xtream_fragment(
        &mut self,
        source_id: &str,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories_json: &str,
        items_json: &str,
        append: bool,
        reindex: bool,
    ) -> Result<Value, String> {
        let kind = Kind::parse(kind).ok_or_else(|| format!("tipo desconhecido: {kind}"))?;
        let cats: Vec<XtCategory> = serde_json::from_str(categories_json)
            .map_err(|e| format!("categorias inválidas: {e}"))?;
        self.store.accounts.insert(
            source_id.to_string(),
            Account {
                base: base.to_string(),
                username: username.to_string(),
                password: password.to_string(),
            },
        );
        if !append {
            match kind {
                Kind::Live => self.store.live.retain(|c| c.source_id != source_id),
                Kind::Vod => self.store.vod.retain(|c| c.source_id != source_id),
                Kind::Series => {
                    self.store.series.retain(|c| c.source_id != source_id);
                    let prefix = format!("{source_id}:");
                    self.store.episodes.retain(|k, _| !k.starts_with(&prefix));
                }
            }
        }
        let mut seen: HashSet<String> = self.store.cats[kind as usize]
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let prefixed = |raw: &str| format!("{source_id}:{raw}");
        for c in &cats {
            if let (Some(id), Some(name)) = (&c.category_id, &c.category_name) {
                self.add_category(&mut seen, kind, &prefixed(id), name);
            }
        }
        let acc = XtreamAccount {
            base,
            username,
            password,
        };
        let remap = |c: Option<String>| c.map(|raw| prefixed(&raw));
        let count = match kind {
            Kind::Live => {
                let items: Vec<XtLiveStream> = serde_json::from_str(items_json)
                    .map_err(|e| format!("streams inválidos: {e}"))?;
                for it in &items {
                    if let Some(mut ch) = it.to_channel(source_id, &acc) {
                        ch.category_id = remap(ch.category_id.take());
                        self.store.live.push(ch);
                    }
                }
                items.len()
            }
            Kind::Vod => {
                let items: Vec<XtVod> = serde_json::from_str(items_json)
                    .map_err(|e| format!("filmes inválidos: {e}"))?;
                for it in &items {
                    if let Some(mut v) = it.to_vod(source_id, &acc) {
                        v.category_id = remap(v.category_id.take());
                        self.store.vod.push(v);
                    }
                }
                items.len()
            }
            Kind::Series => {
                let items: Vec<XtSeries> = serde_json::from_str(items_json)
                    .map_err(|e| format!("séries inválidas: {e}"))?;
                for it in &items {
                    let Some(id) = it.series_id else { continue };
                    self.store.series.push(Series {
                        id: format!("{source_id}:{id}"),
                        source_id: source_id.to_string(),
                        title: it.name.clone().unwrap_or_default(),
                        cover: it.cover.clone(),
                        plot: it.plot.clone(),
                        rating: it.rating,
                        category_id: remap(it.category_id.clone()),
                    });
                }
                items.len()
            }
        };
        if reindex {
            self.store.reindex();
        }
        Ok(json!({ "kind": kind.name(), "items": count }))
    }

    /// Inicia a comparação depois que o staging da fonte foi validado.
    pub fn source_diff_begin(&mut self) -> Result<(), String> {
        let source_id = if let Some(st) = &self.loading {
            if !st.prepared {
                return Err("carga M3U não preparada".into());
            }
            st.source_id.clone()
        } else if let Some((id, _, _, _)) = &self.xtream_staging {
            self.xtream_stage_validate()?;
            id.clone()
        } else {
            return Err("fonte sem staging".into());
        };
        self.source_diff = Some(SourceDiffJob {
            source_id,
            phase: 0,
            kind: 0,
            pos: 0,
            old: std::array::from_fn(|_| (0..256).map(|_| HashSet::new()).collect()),
            new: std::array::from_fn(|_| (0..256).map(|_| HashSet::new()).collect()),
            added: std::array::from_fn(|_| Vec::new()),
            removed: [0; 3],
            previous: 0,
        });
        Ok(())
    }

    /// Limita o número de itens processados por chamada.
    pub fn source_diff_step(&mut self, budget: usize) -> Result<bool, String> {
        let stage = if let Some(st) = &self.loading {
            &st.staging
        } else if let Some((_, engine, _, _)) = &self.xtream_staging {
            &engine.store
        } else {
            return Err("fonte sem staging".into());
        };
        let job = self.source_diff.as_mut().ok_or("comparação não iniciada")?;
        for _ in 0..budget.max(1) {
            if job.phase == 4 {
                return Ok(true);
            }
            let store = if job.phase == 1 || job.phase == 3 {
                stage
            } else {
                &self.store
            };
            if let Some((source_id, id)) = indexed_source_item(store, job.kind, job.pos) {
                job.pos += 1;
                if source_id != job.source_id {
                    continue;
                }
                let k = job.kind;
                let shard = diff_shard(id);
                match job.phase {
                    0 => {
                        if job.old[k][shard].insert(id.to_owned()) {
                            job.previous += 1;
                        }
                    }
                    1 => {
                        if job.new[k][shard].insert(id.to_owned())
                            && !job.old[k][shard].contains(id)
                        {
                            job.added[k].push(id.to_owned());
                        }
                    }
                    2 => {
                        if job.old[k][shard].remove(id) && !job.new[k][shard].contains(id) {
                            job.removed[k] += 1;
                        }
                    }
                    _ => {
                        job.new[k][shard].remove(id);
                    }
                }
            } else {
                job.pos = 0;
                job.kind += 1;
                if job.kind == 3 {
                    job.kind = 0;
                    job.phase += 1;
                }
            }
        }
        Ok(job.phase == 4)
    }

    pub fn source_diff_counts(&self) -> Result<Value, String> {
        let job = self
            .source_diff
            .as_ref()
            .filter(|job| job.phase == 4)
            .ok_or("comparação incompleta")?;
        Ok(
            json!({ "added": job.added.each_ref().map(Vec::len), "removed": job.removed, "previous": job.previous }),
        )
    }

    pub fn source_diff_added_page(
        &self,
        kind: usize,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let job = self
            .source_diff
            .as_ref()
            .filter(|job| job.phase == 4)
            .ok_or("comparação incompleta")?;
        let ids = job.added.get(kind).ok_or("tipo desconhecido")?;
        let start = offset.min(ids.len());
        let end = start.saturating_add(limit).min(ids.len());
        Ok(json!(&ids[start..end]))
    }

    pub fn source_diff_clear_step(&mut self, budget: usize) -> bool {
        let Some(job) = self.source_diff.as_mut() else {
            return true;
        };
        for _ in 0..budget.max(1) {
            if let Some(ids) = job.added.iter_mut().find(|ids| !ids.is_empty()) {
                ids.pop();
            } else {
                self.source_diff = None;
                return true;
            }
        }
        false
    }

    pub fn source_diff_clear(&mut self) {
        self.source_diff = None;
    }

    pub fn source_diff_result(&mut self) -> Result<Value, String> {
        if self.source_diff.as_ref().is_none_or(|job| job.phase != 4) {
            return Err("comparação incompleta".into());
        }
        let job = self.source_diff.take().ok_or("comparação não iniciada")?;
        Ok(json!({ "added": job.added, "removed": job.removed }))
    }

    /// Prepara as três partes Xtream sem tocar no catálogo visível.
    pub fn xtream_stage_begin(&mut self, source_id: &str) {
        self.xtream_bypass_shrink = false;
        self.xtream_partial = None;
        self.xtream_staging = Some((source_id.to_owned(), Box::new(Engine::new()), 0, false));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xtream_stage_part(
        &mut self,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories: &str,
        items: &str,
    ) -> Result<Value, String> {
        let (id, stage, parts, failed) = self
            .xtream_staging
            .as_mut()
            .ok_or("staging Xtream não iniciado")?;
        let bit = match kind {
            "live" => 1,
            "vod" => 2,
            "series" => 4,
            _ => 0,
        };
        if bit == 0 || (*parts & bit) != 0 || *failed {
            *failed = true;
            return Err("parte Xtream inválida ou duplicada".into());
        }
        let result = stage.load_xtream(id, base, username, password, kind, categories, items);
        if result.is_ok() {
            *parts |= bit;
        } else {
            *failed = true;
        }
        result
    }

    /// Recebe um trecho JSON de uma parte Xtream; apenas a última página conclui a parte.
    #[allow(clippy::too_many_arguments)]
    pub fn xtream_stage_chunk(
        &mut self,
        base: &str,
        username: &str,
        password: &str,
        kind: &str,
        categories: &str,
        items: &str,
        last: bool,
    ) -> Result<Value, String> {
        let bit = match kind {
            "live" => 1,
            "vod" => 2,
            "series" => 4,
            _ => 0,
        };
        let first = self.xtream_partial.is_none();
        let (id, stage, parts, failed) = self
            .xtream_staging
            .as_mut()
            .ok_or("staging Xtream não iniciado")?;
        if bit == 0
            || *failed
            || (*parts & bit) != 0
            || self.xtream_partial.as_deref().is_some_and(|x| x != kind)
        {
            *failed = true;
            return Err("parte Xtream inválida ou duplicada".into());
        }
        let result = stage.load_xtream_fragment(
            id, base, username, password, kind, categories, items, !first, false,
        );
        if result.is_err() {
            *failed = true;
            return result;
        }
        if last {
            *parts |= bit;
            self.xtream_partial = None;
        } else {
            self.xtream_partial = Some(kind.to_owned());
        }
        result
    }

    pub fn xtream_stage_validate(&self) -> Result<(), String> {
        let (id, stage, parts, failed) = self
            .xtream_staging
            .as_ref()
            .ok_or("staging Xtream não iniciado")?;
        if *failed || *parts != 7 {
            return Err("staging Xtream incompleto".into());
        }
        let n = stage.store.live.len() + stage.store.vod.len() + stage.store.series.len();
        let old = self
            .store
            .live
            .iter()
            .filter(|x| x.source_id == *id)
            .count()
            + self.store.vod.iter().filter(|x| x.source_id == *id).count()
            + self
                .store
                .series
                .iter()
                .filter(|x| x.source_id == *id)
                .count();
        if !self.xtream_bypass_shrink && n == 0 {
            return Err("source_empty".into());
        }
        if !self.xtream_bypass_shrink && n.saturating_mul(2) < old {
            return Err(format!("source_shrunk:{old}:{n}"));
        }
        Ok(())
    }

    pub fn xtream_trust_cache(&mut self) {
        self.xtream_bypass_shrink = true;
    }

    pub fn xtream_accept_shrink(&mut self) -> Result<(), String> {
        let err = self
            .xtream_stage_validate()
            .err()
            .ok_or("nenhuma redução pendente")?;
        if !err.starts_with("source_shrunk:") {
            return Err(err);
        }
        self.xtream_bypass_shrink = true;
        Ok(())
    }

    pub fn xtream_stage_commit(&mut self) -> Result<(), String> {
        self.xtream_stage_validate()?;
        let (id, mut stage, _, _) = self
            .xtream_staging
            .take()
            .ok_or("staging Xtream não iniciado")?;
        self.rebind_user_ids(&id, &mut stage.store);
        self.store.drop_items(&id);
        self.store.live.append(&mut stage.store.live);
        self.store.vod.append(&mut stage.store.vod);
        self.store.series.append(&mut stage.store.series);
        for k in 0..3 {
            let known: HashSet<_> = self.store.cats[k].iter().map(|c| c.id.clone()).collect();
            self.store.cats[k].extend(
                stage.store.cats[k]
                    .drain(..)
                    .filter(|c| !known.contains(&c.id)),
            );
        }
        if let Some(acc) = stage.store.accounts.remove(&id) {
            self.store.accounts.insert(id, acc);
        }
        self.store.reindex();
        self.store.prepare_search();
        Ok(())
    }

    /// Séries cujos episódios já foram materializados na geração publicada.
    pub fn cached_loaded_series(&self, source: &str) -> String {
        let prefix = format!("{source}:");
        let ids: Vec<&str> = self.store.episodes.keys().filter(|id| id.starts_with(&prefix)).map(String::as_str).collect();
        json!(ids).to_string()
    }

    /// Insere as páginas da nova geração antes do merge, sem usar dados antigos.
    pub fn parsed_cache_stage_series(&mut self, series_id: &str, pages_json: &str, template: &str) -> Result<(), String> {
        let st = self.loading.as_mut().ok_or("cache não iniciado")?;
        if !series_id.starts_with(&format!("{}:", st.source_id)) { return Err("fonte inválida".into()); }
        let pages: Vec<String> = serde_json::from_str(pages_json).map_err(|e| e.to_string())?;
        let mut episodes = Vec::new();
        for page in pages {
            episodes.extend(crate::cache_compact::expand_episodes(&page, template)?.into_iter().filter(|ep| ep.series_id == series_id));
        }
        episodes.sort_by(|a, b| (a.season, a.number, &a.title).cmp(&(b.season, b.number, &b.title)));
        st.staging.episodes.insert(series_id.to_string(), episodes.into());
        Ok(())
    }

    /// Publica, atomicamente, as páginas compactas de uma única série M3U.
    pub fn load_cached_series_episodes(&mut self, series_id: &str, pages_json: &str, template: &str) -> Result<usize, String> {
        if !self.allowed_id(series_id) { return Err("série desconhecida".into()); }
        let (_, pos) = *self.store.by_id.get(series_id).filter(|(kind, _)| *kind == Kind::Series).ok_or("série desconhecida")?;
        let source = &self.store.series[pos as usize].source_id;
        if !series_id.starts_with(&format!("{source}:")) { return Err("fonte inválida".into()); }
        let pages: Vec<String> = serde_json::from_str(pages_json).map_err(|e| e.to_string())?;
        let mut episodes = Vec::new();
        for page in pages {
            for ep in crate::cache_compact::expand_episodes(&page, template)? {
                if ep.series_id == series_id { episodes.push(ep); }
            }
        }
        episodes.sort_by(|a, b| (a.season, a.number, &a.title).cmp(&(b.season, b.number, &b.title)));
        let count = episodes.len();
        self.store.episodes.insert(series_id.to_string(), episodes.into());
        self.store.epoch += 1;
        self.resolve_episodes(Some(series_id));
        Ok(count)
    }

    /// Episódios de uma série (resposta de `get_series_info`).
    pub fn load_series_info(&mut self, series_id: &str, info_json: &str) -> Result<usize, String> {
        if !self.allowed_id(series_id) {
            return Err("série desconhecida".into());
        }
        let (_, pos) = *self
            .store
            .by_id
            .get(series_id)
            .filter(|(k, _)| *k == Kind::Series)
            .ok_or("série desconhecida")?;
        let source_id = self.store.series[pos as usize].source_id.clone();
        let a = self
            .store
            .accounts
            .get(&source_id)
            .ok_or("fonte sem conta Xtream")?
            .clone();
        let info: XtSeriesInfo =
            serde_json::from_str(info_json).map_err(|e| format!("info inválida: {e}"))?;
        let acc = XtreamAccount {
            base: &a.base,
            username: &a.username,
            password: &a.password,
        };
        let mut eps = info.to_episodes(series_id, &acc);
        for e in &mut eps {
            e.id = format!("ep:{series_id}:{}", e.id);
        }
        let n = eps.len();
        if let Some(i) = info.info.as_ref() {
            let s = &mut self.store.series[pos as usize];
            if s.plot.is_none() {
                s.plot = i.plot.clone();
            }
            if s.rating.is_none() {
                s.rating = i.rating;
            }
        }
        if let Ok(mut meta) = parse_xtream_series_info(info_json, self.metadata_last_now) {
            if let Some(tid) = self.ratings.tmdb_id_for_at(Kind::Series, &self.store, pos, self.metadata_last_now) {
                if meta.tmdb_id.is_none() {
                    meta.tmdb_id = Some(tid);
                }
            }
            let prev = self.metadata_cache.peek(series_id, None).cloned();
            let merged = merge_metadata(prev, meta);
            self.put_metadata(series_id.to_string(), merged, self.metadata_last_now);
            self.recommendation_revision += 1;
        }
        self.store.episodes.insert(series_id.to_string(), eps.into());
        self.store.epoch += 1;
        Ok(n)
    }

    /// Detalhes de um filme Xtream (resposta de `get_vod_info`).
    pub fn load_vod_info(
        &mut self,
        vod_id: &str,
        info_json: &str,
        now: i64,
    ) -> Result<Value, String> {
        if !self.allowed_id(vod_id) {
            return Err("filme desconhecido".into());
        }
        self.metadata_last_now = self.metadata_last_now.max(now);
        let (_, pos) = *self
            .store
            .by_id
            .get(vod_id)
            .filter(|(k, _)| *k == Kind::Vod)
            .ok_or("filme desconhecido")?;
        let mut meta = parse_xtream_vod_info(info_json, now)?;
        {
            let v = &mut self.store.vod[pos as usize];
            if v.plot.is_none() {
                v.plot = meta.plot.clone();
            }
            if v.year.is_none() {
                v.year = meta.year;
            }
            if v.duration_secs.is_none() {
                v.duration_secs = meta.duration_secs;
            }
            if v.rating.is_none() {
                v.rating = meta.provider_rating;
            }
            if v.cover.is_none() {
                v.cover = meta.poster.clone();
            }
        }
        if let Some(tid) = self.ratings.tmdb_id_for_at(Kind::Vod, &self.store, pos, self.metadata_last_now) {
            if meta.tmdb_id.is_none() {
                meta.tmdb_id = Some(tid);
            }
        }
        let prev = self.metadata_cache.get(vod_id, now).cloned();
        let merged = merge_metadata(prev, meta);
        self.put_metadata(vod_id.to_string(), merged.clone(), now);
        self.store.epoch += 1;
        self.recommendation_revision += 1;
        serde_json::to_value(merged).map_err(|e| e.to_string())
    }

    /// URL da API `player_api.php` (a casca só faz o GET e devolve o JSON).
    pub fn xtream_api_url(
        base: &str,
        username: &str,
        password: &str,
        action: Option<&str>,
        extra: &[(String, String)],
    ) -> Result<String, String> {
        let mut u = Url::parse(base.trim()).map_err(|e| format!("base inválida: {e}"))?;
        u.path_segments_mut()
            .map_err(|_| "base inválida".to_string())?
            .pop_if_empty()
            .push("player_api.php");
        {
            let mut q = u.query_pairs_mut();
            q.clear().append_pair("username", username);
            q.append_pair("password", password);
            if let Some(a) = action.filter(|a| !a.is_empty()) {
                q.append_pair("action", a);
            }
            for (k, v) in extra {
                q.append_pair(k, v);
            }
        }
        Ok(u.to_string())
    }

    pub fn remove_source_items(&mut self, source_id: &str) {
        if !self.sensitive_allowed() { return; }
        self.store.remove_source(source_id);
        self.guide.bindings.retain(|k, _| !k.starts_with(source_id));
        self.metadata_cache
            .remove_prefix(&format!("{source_id}:"));
        self.taste_credits.get_mut().clear();
    }

    fn source_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.core.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        for id in self.store.live.iter().map(|x| &x.source_id).chain(self.store.vod.iter().map(|x| &x.source_id)).chain(self.store.series.iter().map(|x| &x.source_id)) {
            if !ids.contains(id) { ids.push(id.clone()); }
        }
        ids
    }

    pub fn source_enabled(&self, source: &str) -> bool { self.user.source_selection.enabled(source) }

    pub fn source_counts(&self, source: &str) -> Value {
        json!({"live": self.store.live.iter().filter(|x| x.source_id == source).count(),
            "vod": self.store.vod.iter().filter(|x| x.source_id == source).count(),
            "series": self.store.series.iter().filter(|x| x.source_id == source).count()})
    }

    pub fn set_source_enabled(&mut self, source: &str, enabled: bool) -> Result<(), String> {
        if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
        if !self.source_ids().iter().any(|id| id == source) { return Err("fonte desconhecida".into()); }
        self.user.source_selection.set(source, enabled);
        self.access_revision += 1;
        self.recommendation_revision += 1;
        Ok(())
    }

    pub fn use_only_source(&mut self, source: &str) -> Result<(), String> {
        if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
        let ids = self.source_ids();
        if !self.user.source_selection.only(&ids, source) { return Err("fonte desconhecida".into()); }
        self.access_revision += 1;
        self.recommendation_revision += 1;
        Ok(())
    }

    pub fn enable_all_sources(&mut self) -> Result<(), String> {
        if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
        self.user.source_selection.all();
        self.access_revision += 1;
        self.recommendation_revision += 1;
        Ok(())
    }

    // ---------------------------------------------------------------- catálogo

    fn hidden(&self, kind: Kind, pos: u32) -> bool {
        let source = match kind {
            Kind::Live => self.store.live.get(pos as usize).map(|x| x.source_id.as_str()),
            Kind::Vod => self.store.vod.get(pos as usize).map(|x| x.source_id.as_str()),
            Kind::Series => self.store.series.get(pos as usize).map(|x| x.source_id.as_str()),
        };
        source.is_some_and(|s| !self.user.source_selection.enabled(s)) || source.zip(self.store.category_of(kind, pos)).is_some_and(|(s, c)| self.user.hidden_categories.iter().any(|g| g.source_id == s && g.kind == kind.category_kind() && g.category_id == c))
    }

    fn locked(&self, kind: Kind, pos: u32) -> bool {
        if self.user.source_selection.disabled.is_empty() && self.user.hidden_categories.is_empty()
            && (self.unlocked || self.user.locked_categories.is_empty()) && !self.active_child() {
            return false;
        }
        if let Some(index) = self.access_index.borrow().as_ref() {
            if index.epoch == self.store.epoch && index.revision == self.access_revision {
                if let Some(allowed) = index.allowed[kind as usize].get(pos as usize) { return !allowed; }
            }
        }
        locked_in_store(&self.store, &self.user, self.unlocked, kind, pos)
    }

    fn version_index_ready(&self, kind: Kind) -> bool {
        if kind == Kind::Live || self.store.len(kind) == 0 {
            return true;
        }
        self.version_indexes.borrow()[kind as usize]
            .as_ref()
            .is_some_and(|idx| idx.epoch == self.store.epoch)
    }

    pub fn versions_ready(&self) -> bool {
        self.version_index_ready(Kind::Vod) && self.version_index_ready(Kind::Series)
    }

    /// Prepara permissões e índice de versões da geração atual em fatias pequenas, sem travar a UI.
    pub fn prepare_access_step(&mut self, budget: usize) -> bool {
        let restricted = self.active_child() || !self.user.source_selection.disabled.is_empty()
            || !self.user.hidden_categories.is_empty() || (!self.unlocked && !self.user.locked_categories.is_empty());
        if !restricted {
            self.access_build = None;
        } else if !self.access_index.borrow().as_ref().is_some_and(|index| index.epoch == self.store.epoch && index.revision == self.access_revision) {
            if self.access_build.as_ref().is_none_or(|job| job.index.epoch != self.store.epoch || job.index.revision != self.access_revision) {
                self.access_build = Some(AccessJob::new(self.store.epoch, self.access_revision));
            }
            let job = self.access_build.as_mut().expect("permissões em construção");
            if !job.step(&self.store, &self.user, self.unlocked, budget) { return false; }
            *self.access_index.borrow_mut() = self.access_build.take().map(|job| job.index);
        }
        if self.versions_ready() {
            self.version_build = None;
            return true;
        }
        if self.version_build.as_ref().is_none_or(|(ep, _)| *ep != self.store.epoch) {
            self.version_build = Some((self.store.epoch, VersionJob::new_media()));
        }
        let (_, job) = self.version_build.as_mut().expect("versões em construção");
        if !job.step(&self.store, budget.max(64)) {
            return false;
        }
        let ready = self.version_build.take().expect("versões prontas").1.ready;
        *self.version_indexes.borrow_mut() = ready;
        true
    }

    /// Alguma outra fonte do mesmo título satisfaz `f`? Enquanto o índice de versões ainda não estiver
    /// pronto (`version_index_ready`), não bloqueia montando o catálogo inteiro: considera só o próprio id.
    fn any_sibling(&self, id: &str, f: impl Fn(&str) -> bool) -> bool {
        let Some(&(kind, pos)) = self.store.by_id.get(id) else { return false; };
        if !self.version_index_ready(kind) { return false; }
        let indexes = self.version_indexes.borrow();
        let Some(index) = indexes[kind as usize].as_ref() else { return false; };
        let Some(&group) = index.groups.get(pos as usize).filter(|g| **g != u32::MAX) else { return false; };
        index.members[group as usize].iter().filter(|p| **p != pos).any(|p| match kind {
            Kind::Live => self.store.live.get(*p as usize).is_some_and(|x| f(&x.id)),
            Kind::Vod => self.store.vod.get(*p as usize).is_some_and(|x| f(&x.id)),
            Kind::Series => self.store.series.get(*p as usize).is_some_and(|x| f(&x.id)),
        })
    }

    /// Ids das outras fontes do mesmo título (só quando o índice já está pronto; não trava UI).
    fn version_siblings(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some(&(kind, pos)) = self.store.by_id.get(id) else { return out; };
        if !self.version_index_ready(kind) { return out; }
        let indexes = self.version_indexes.borrow();
        let Some(index) = indexes[kind as usize].as_ref() else { return out; };
        let Some(&group) = index.groups.get(pos as usize).filter(|g| **g != u32::MAX) else { return out; };
        for p in index.members[group as usize].iter().filter(|p| **p != pos) {
            match kind {
                Kind::Live => out.extend(self.store.live.get(*p as usize).map(|x| x.id.clone())),
                Kind::Vod => out.extend(self.store.vod.get(*p as usize).map(|x| x.id.clone())),
                Kind::Series => out.extend(self.store.series.get(*p as usize).map(|x| x.id.clone())),
            }
        }
        out
    }

    fn is_fav(&self, id: &str) -> bool {
        if self.user.profile_auth_pending { return false; }
        self.user.favorites.iter().any(|f| f == id)
            || (!self.user.favorites.is_empty() && self.any_sibling(id, |s| self.user.favorites.iter().any(|f| f == s)))
    }

    /// Índice leve da geração em restauração, enquanto a fonte ainda é validada.
    fn preview_store(&self) -> Option<&Store> {
        if self.user.profile_auth_pending || !self.store.live.is_empty() || !self.store.vod.is_empty() || !self.store.series.is_empty() {
            return None;
        }
        let load = self.loading.as_ref()?;
        load.cache_sorted.then_some(&load.staging)
    }

    fn preview_access<'a>(&self, st: &'a M3uLoad) -> std::cell::RefMut<'a, PreviewAccess> {
        let mut access = st.preview_access.borrow_mut();
        if access.revision != self.access_revision {
            *access = PreviewAccess { revision: self.access_revision, ..PreviewAccess::default() };
        }
        for kind in [Kind::Live, Kind::Vod, Kind::Series] {
            let i = kind as usize;
            while access.scanned[i] < st.staging.len(kind) {
                let pos = access.scanned[i] as u32;
                access.scanned[i] += 1;
                let category = st.staging.category_of(kind, pos);
                if !locked_in_store(&st.staging, &self.user, self.unlocked, kind, pos) {
                    access.allowed[i].push(pos);
                    if let Some(cat) = category { access.categories[i].entry(cat.to_owned()).or_default().push(pos); }
                }
                let category_visible = if self.active_child() { !locked_in_store(&st.staging, &self.user, self.unlocked, kind, pos) }
                    else { !locked_in_store(&st.staging, &self.user, true, kind, pos) };
                if category_visible { if let Some(cat) = category { *access.category_counts[i].entry(cat.to_owned()).or_default() += 1; } }
            }
        }
        access
    }

    fn preview_pos(&self, id: &str) -> Option<(Kind, u32)> {
        let store = self.preview_store()?;
        let (kind, pos) = preview_lookup(self.loading.as_ref()?, id)?;
        (!locked_in_store(store, &self.user, self.unlocked, kind, pos)).then_some((kind, pos))
    }

    fn preview_vod_pos(&self, id: &str) -> Option<u32> {
        match self.preview_pos(id)? { (Kind::Vod, pos) => Some(pos), _ => None }
    }

    fn version_key(&self, kind: Kind, pos: u32) -> Option<String> {
        let (title, year) = match kind {
            Kind::Live => (self.store.live.get(pos as usize)?.name.as_str(), None),
            Kind::Vod => { let x = self.store.vod.get(pos as usize)?; (x.title.as_str(), x.year) },
            Kind::Series => (self.store.series.get(pos as usize)?.title.as_str(), None),
        };
        let key = iptv_core::versions::title_key(kind.category_kind(), title, year)?;
        serde_json::to_string(&key).ok()
    }

    pub fn versions(&self, id: &str) -> Result<Value, String> {
        let (kind, pos) = *self.store.by_id.get(id).ok_or("item inexistente")?;
        if self.locked(kind, pos) { return Err("item indisponível".into()); }
        if !self.version_index_ready(kind) {
            let mut item = self.summary(kind, pos);
            item["source"] = json!(self.source_of(kind, pos));
            return Ok(json!([item]));
        }
        let indexes = self.version_indexes.borrow();
        let index = indexes[kind as usize].as_ref().expect("índice preparado");
        let group = index.groups[pos as usize];
        if group == u32::MAX {
            let mut item = self.summary(kind, pos);
            item["source"] = json!(self.source_of(kind, pos));
            return Ok(json!([item]));
        }
        let mut out = Vec::new();
        for &p in &index.members[group as usize] {
            if self.locked(kind, p) { continue; }
            let mut item = self.summary(kind, p);
            item["source"] = json!(self.source_of(kind, p));
            out.push(item);
        }
        Ok(Value::Array(out))
    }

    fn user_version_siblings(&self, id: &str, candidates: impl Iterator<Item = String>) -> Vec<String> {
        let Some(&(kind, pos)) = self.store.by_id.get(id) else { return Vec::new(); };
        if self.version_index_ready(kind) {
            return self.version_siblings(id);
        }
        let Some(target) = VersionJob::exact_key(&self.store, kind, pos) else { return Vec::new(); };
        candidates
            .filter(|other| {
                other != id
                    && self
                        .store
                        .by_id
                        .get(other)
                        .is_some_and(|&(ok, op)| ok == kind && VersionJob::exact_key(&self.store, ok, op).as_ref() == Some(&target))
            })
            .collect()
    }

    pub fn choose_version(&mut self, id: &str) -> Result<(), String> {
        let (kind, pos) = *self.store.by_id.get(id).ok_or("item inexistente")?;
        if self.locked(kind, pos) { return Err("item indisponível".into()); }
        let key = self.version_key(kind, pos).ok_or("título sem ano")?;
        self.user.version_choices.insert(key, id.into());
        Ok(())
    }

    fn favorite_key_for(store: &Store, id: &str, provider_sources: &HashSet<String>) -> Option<iptv_core::favorites::FavoriteKey> {
        use iptv_core::favorites::favorite_key;
        let (kind, pos) = *store.by_id.get(id)?;
        let (source, name, category, provider) = match kind {
            Kind::Live => {
                let c = store.live.get(pos as usize)?;
                let provider = if store.accounts.contains_key(&c.source_id) || provider_sources.contains(&c.source_id) { Some(c.id.as_str()) } else { c.tvg_id.as_deref() };
                let group = c.group.as_deref().or_else(|| c.category_id.as_deref().and_then(|id| store.category_name(kind, id)));
                (c.source_id.as_str(), c.name.as_str(), group, provider)
            }
            Kind::Vod => {
                let v = store.vod.get(pos as usize)?;
                (v.source_id.as_str(), v.title.as_str(), v.category_id.as_deref().and_then(|id| store.category_name(kind, id)), (store.accounts.contains_key(&v.source_id) || provider_sources.contains(&v.source_id)).then_some(v.id.as_str()))
            }
            Kind::Series => {
                let s = store.series.get(pos as usize)?;
                (s.source_id.as_str(), s.title.as_str(), s.category_id.as_deref().and_then(|id| store.category_name(kind, id)), (store.accounts.contains_key(&s.source_id) || provider_sources.contains(&s.source_id)).then_some(s.id.as_str()))
            }
        };
        favorite_key(source, kind.category_kind(), provider, name, category)
    }

    /// Favoritos, progresso e históricos seguem os itens para os ids do catálogo novo (ver `engine/rebind.rs`).
    fn rebind_user_ids(&mut self, source: &str, new: &mut Store) {
        use iptv_core::favorites::FavoriteKey;
        let referenced = self.user_item_ids();
        if referenced.is_empty() && self.user.favorites.is_empty() && self.user.profile_data.values().all(|p| p.favorites.is_empty()) { return; }
        let provider_sources: HashSet<String> = self.core.snapshot().sources.iter().filter(|s| s.kind == iptv_core::model::SourceKind::Xtream).map(|s| s.id.clone()).collect();
        if new.by_id.is_empty() { new.prepare_favorite_identity_index(); }
        let old = &self.store;
        let migrate = |favorites: &[String], keys: &mut HashMap<String, FavoriteKey>| {
            for id in favorites {
                if !keys.contains_key(id) {
                    if let Some(key) = Self::favorite_key_for(old, id, &provider_sources).or_else(|| Self::favorite_key_for(new, id, &provider_sources)) {
                        keys.insert(id.clone(), key);
                    }
                }
            }
        };
        migrate(&self.user.favorites, &mut self.user.favorite_keys);
        for data in self.user.profile_data.values_mut() { migrate(&data.favorites, &mut data.favorite_keys); }
        // itens do histórico que sumiram desta lista, identificados pelo catálogo que ainda está aqui
        let gone: Vec<(String, FavoriteKey)> = referenced.iter()
            .filter(|id| !new.by_id.contains_key(*id))
            .filter_map(|id| Self::favorite_key_for(old, id, &provider_sources).filter(|k| k.source_id == source).map(|k| (id.clone(), k)))
            .collect();
        let provider = provider_sources.contains(source) || new.accounts.contains_key(source);
        if !provider { self.remember_episodes(source, &referenced); }
        let missing_favorite = self.user.favorite_keys.iter().chain(self.user.profile_data.values().flat_map(|p| p.favorite_keys.iter()))
            .any(|(id, key)| key.source_id == source && !new.by_id.contains_key(id));
        if !missing_favorite && gone.is_empty() { return; }
        let wanted: HashSet<FavoriteKey> = self.user.favorite_keys.values().chain(self.user.profile_data.values().flat_map(|p| p.favorite_keys.values())).filter(|k| k.source_id == source).cloned()
            .chain(gone.iter().map(|(_, k)| k.clone())).collect();
        if wanted.is_empty() { return; }
        let mut candidates: HashMap<FavoriteKey, Option<String>> = HashMap::new();
        // nome e id do provedor primeiro: montar a chave inteira de cada um dos itens travaria a TV
        let (mut names, mut ids) = (HashSet::new(), HashSet::new());
        for key in &wanted {
            match &key.identity {
                iptv_core::favorites::FavoriteIdentity::Provider(id) => ids.insert(id.as_str()),
                iptv_core::favorites::FavoriteIdentity::NameGroup { name, .. } => names.insert(name.as_str()),
            };
        }
        let mut folded = String::new();
        // direto nas listas (sem passar pelo índice), que é bem mais rápido com centenas de milhares de itens
        let live = new.live.iter().map(|c| (&c.id, &c.source_id, c.name.as_str(), c.tvg_id.as_deref()));
        let vod = new.vod.iter().map(|v| (&v.id, &v.source_id, v.title.as_str(), None));
        let series = new.series.iter().map(|s| (&s.id, &s.source_id, s.title.as_str(), None));
        for (id, from, name, tvg) in live.chain(vod).chain(series) {
            if from != source { continue; }
            let external = if provider { Some(id.as_str()) } else { tvg };
            match external.map(str::trim).filter(|p| !p.is_empty()) {
                Some(external) => if !ids.contains(external) { continue },
                None => {
                    iptv_core::epg::fold_into(name, &mut folded);
                    if !names.contains(folded.as_str()) { continue; }
                }
            }
            if let Some(key) = Self::favorite_key_for(new, id, &provider_sources) {
                if wanted.contains(&key) {
                    candidates.entry(key).and_modify(|value| if value.as_ref() != Some(id) { *value = None }).or_insert_with(|| Some(id.clone()));
                }
            }
        }
        let mut map: HashMap<String, String> = gone.into_iter()
            .filter_map(|(id, key)| candidates.get(&key).cloned().flatten().map(|next| (id, next)))
            .collect();
        let mut apply = |favorites: &mut Vec<String>, keys: &mut HashMap<String, FavoriteKey>, folders: &mut iptv_core::favorites::FavoriteFolders| {
            for id in favorites.iter_mut() {
                let Some(key) = keys.get(id) else { continue };
                if key.source_id != source || new.by_id.contains_key(id) { continue; }
                if let Some(Some(next)) = candidates.get(key) {
                    let previous = std::mem::replace(id, next.clone());
                    folders.rebind(&previous, next);
                    map.insert(previous.clone(), next.clone());
                    if let Some(key) = keys.remove(&previous) { keys.insert(next.clone(), key); }
                }
            }
            let mut seen = HashSet::new();
            favorites.retain(|id| seen.insert(id.clone()));
        };
        apply(&mut self.user.favorites, &mut self.user.favorite_keys, &mut self.user.favorite_folders);
        for data in self.user.profile_data.values_mut() { apply(&mut data.favorites, &mut data.favorite_keys, &mut data.favorite_folders); }
        self.apply_rebound(map);
    }

    /// Resumo compacto de um item (usado em páginas, busca, favoritos e "continuar").
    fn summary(&self, kind: Kind, pos: u32) -> Value {
        self.summary_from(&self.store, kind, pos)
    }

    fn summary_from(&self, store: &Store, kind: Kind, pos: u32) -> Value {
        let p = pos as usize;
        let (id, mut v) = match kind {
            Kind::Live => {
                let c = &store.live[p];
                (
                    c.id.clone(),
                    json!({
                        "id": c.id, "kind": "live", "name": c.name, "n": c.number,
                        "logo": c.logo, "cat": c.category_id, "tvg": c.tvg_id,
                        "catchup": c.catchup.as_ref().map_or(0, |x| x.days),
                    }),
                )
            }
            Kind::Vod => {
                let c = &store.vod[p];
                (
                    c.id.clone(),
                    json!({
                        "id": c.id, "kind": "vod", "name": c.title, "cover": c.cover,
                        "year": c.year, "rating": c.rating, "cat": c.category_id,
                        "plot": c.plot, "dur": c.duration_secs,
                    }),
                )
            }
            Kind::Series => {
                let c = &store.series[p];
                (
                    c.id.clone(),
                    json!({
                        "id": c.id, "kind": "series", "name": c.title, "cover": c.cover,
                        "rating": c.rating, "cat": c.category_id, "plot": c.plot,
                    }),
                )
            }
        };
        v["fav"] = json!(self.is_fav(&id));
        if kind != Kind::Live {
            if let Some(r) = self.ratings.lookup(kind, store, pos) {
                v["imdb"] = json!({"r": f64::from(r.rating10) / 10.0, "v": r.votes, "id": r.id});
            } else if self.ratings.pending(kind, store, pos) {
                v["imdb_pending"] = json!(true);
            }
        }
        if let Some(pr) = self.user.progress.get(&id) {
            v["pos"] = json!(pr.pos);
            if kind != Kind::Live && pr.dur > 0 {
                v["dur"] = json!(pr.dur);
            }
        }
        if kind != Kind::Live {
            let now = (self.metadata_last_now > 0).then_some(self.metadata_last_now);
            if let Some(meta) = self.metadata_cache.peek(&id, now) {
                if !meta.genres.is_empty() {
                    v["genres"] = json!(meta.genres);
                }
                if v["dur"].is_null() {
                    if let Some(d) = meta.duration_secs {
                        v["dur"] = json!(d);
                    }
                }
                if v["year"].is_null() {
                    if let Some(y) = meta.year {
                        v["year"] = json!(y);
                    }
                }
                if v["plot"].is_null() {
                    if let Some(p) = &meta.plot {
                        v["plot"] = json!(p);
                    }
                }
            }
        }
        v
    }

    pub fn counts(&self) -> Value {
        if let Some(store) = self.preview_store() {
            if !self.active_child() && self.user.hidden_categories.is_empty() && self.user.source_selection.disabled.is_empty() && (self.unlocked || self.user.locked_categories.is_empty()) {
                return json!({"live":store.live.len(), "vod":store.vod.len(), "series":store.series.len(), "epg_channels":0, "epg_matched":0});
            }
            let access = self.preview_access(self.loading.as_ref().expect("prévia em carga"));
            return json!({"live":access.allowed[0].len(), "vod":access.allowed[1].len(), "series":access.allowed[2].len(), "epg_channels":0, "epg_matched":0});
        }
        if self.active_child() || !self.user.hidden_categories.is_empty() || !self.user.source_selection.disabled.is_empty() {
            if let Some((epoch, rev, value)) = self.child_counts_cache.borrow().as_ref() {
                if *epoch == self.store.epoch && *rev == self.access_revision { return value.clone(); }
            }
            let count = |kind| (0..self.store.len(kind) as u32).filter(|p| !self.locked(kind, *p)).count();
            let value = json!({"live":count(Kind::Live), "vod":count(Kind::Vod), "series":count(Kind::Series), "epg_channels":0, "epg_matched":0});
            *self.child_counts_cache.borrow_mut() = Some((self.store.epoch, self.access_revision, value.clone()));
            return value;
        }
        json!({
            "live": self.store.live.len(),
            "vod": self.store.vod.len(),
            "series": self.store.series.len(),
            "epg_channels": self.guide.total_epg_channels(),
            "epg_matched": self.guide.bindings.len(),
        })
    }

    pub fn categories(&self, kind: &str) -> Result<Value, String> {
        let k = Kind::parse(kind).ok_or("tipo desconhecido")?;
        if let Some(store) = self.preview_store() {
                let access = self.preview_access(self.loading.as_ref().expect("prévia em carga"));
                let counts = &access.category_counts[k as usize];
                let out: Vec<Value> = store.cats[k as usize].iter().filter(|c| !c.hidden).filter_map(|c| {
                    let count = counts.get(c.id.as_str()).copied().unwrap_or(0);
                    (count > 0).then(|| json!({"id": c.id, "name": c.name, "count": count, "locked": self.user.locked_categories.iter().any(|id| id == &c.id)}))
                }).collect();
                return Ok(Value::Array(out));
        }
        let unrestricted = !self.active_child() && self.user.hidden_categories.is_empty()
            && self.user.source_selection.disabled.is_empty();
        let mut out: Vec<Value> = self.store.cats[k as usize]
            .iter()
            .filter(|c| !c.hidden)
            .filter(|c| self.store.by_cat[k as usize].get(&c.id).is_some_and(|items| unrestricted || items.iter().any(|p| if self.active_child() { !self.locked(k, *p) } else { !self.hidden(k, *p) })))
            .map(|c| {
                let count = self.store.by_cat[k as usize].get(&c.id).map_or(0, |items| {
                    if unrestricted { items.len() } else { items.iter().filter(|p| if self.active_child() { !self.locked(k, **p) } else { !self.hidden(k, **p) }).count() }
                });
                json!({
                    "id": c.id, "name": c.name, "count": count,
                    "locked": self.user.locked_categories.iter().any(|l| l == &c.id),
                })
            })
            .collect();
        if !self.user.category_order.is_empty() { out.sort_by_cached_key(|c| {
            let id = c["id"].as_str().unwrap_or("");
            self.store.by_cat[k as usize].get(id).into_iter().flatten().filter_map(|p| {
                let source = self.source_of(k, *p)?;
                if self.hidden(k, *p) { return None; }
                let key = serde_json::to_string(&(source, kind)).ok()?;
                self.user.category_order.get(&key)?.iter().position(|v| v == id)
            }).min().unwrap_or(usize::MAX)
        }); }
        Ok(Value::Array(out))
    }

    fn source_of(&self, kind: Kind, pos: u32) -> Option<&str> {
        match kind {
            Kind::Live => self.store.live.get(pos as usize).map(|x| x.source_id.as_str()),
            Kind::Vod => self.store.vod.get(pos as usize).map(|x| x.source_id.as_str()),
            Kind::Series => self.store.series.get(pos as usize).map(|x| x.source_id.as_str()),
        }
    }

    pub fn organize_categories(&self, source: &str, kind: &str, include_hidden: bool) -> Result<Value, String> {
        if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
        let k = Kind::parse(kind).ok_or("tipo desconhecido")?;
        let key = serde_json::to_string(&(source, kind)).map_err(|e| e.to_string())?;
        let order = self.user.category_order.get(&key);
        let mut result: Vec<(&Category, bool)> = self.store.cats[k as usize].iter().filter_map(|c| {
            let positions = self.store.by_cat[k as usize].get(&c.id)?;
            if !positions.iter().any(|p| self.source_of(k, *p) == Some(source)) { return None; }
            let hidden = self.user.hidden_categories.iter().any(|g| g.source_id == source && g.kind == k.category_kind() && g.category_id == c.id);
            (include_hidden || !hidden).then_some((c, hidden))
        }).collect();
        result.sort_by_key(|(c, _)| order.and_then(|o| o.iter().position(|id| id == &c.id)).unwrap_or(usize::MAX));
        Ok(Value::Array(result.into_iter().map(|(c, hidden)| json!({"id": c.id, "name": c.name, "hidden": hidden})).collect()))
    }

    pub fn organize_categories_batch(&mut self, source: &str, kind: &str, ids: &[String], action: &str) -> Result<(), String> {
        let all = self.organize_categories(source, kind, true)?;
        let mut order: Vec<String> = all.as_array().ok_or("categorias inválidas")?.iter().filter_map(|c| c["id"].as_str().map(str::to_owned)).collect();
        if ids.iter().any(|id| !order.contains(id)) { return Err("categoria desconhecida".into()); }
        let k = Kind::parse(kind).ok_or("tipo desconhecido")?;
        match action {
            "hide" | "show" => {
                self.user.hidden_categories.retain(|g| !(g.source_id == source && g.kind == k.category_kind() && ids.contains(&g.category_id)));
                if action == "hide" { self.user.hidden_categories.extend(ids.iter().map(|id| iptv_core::access::CategoryGrant { source_id: source.into(), kind: k.category_kind(), category_id: id.clone() })); }
                self.access_revision += 1;
            }
            "up" | "down" | "top" => {
                let movement = match action { "up" => iptv_core::categories::CategoryMove::Up, "down" => iptv_core::categories::CategoryMove::Down, _ => iptv_core::categories::CategoryMove::Top };
                iptv_core::categories::reorder(&mut order, ids, movement);
                let key = serde_json::to_string(&(source, kind)).map_err(|e| e.to_string())?;
                self.user.category_order.insert(key, order);
            }
            _ => return Err("ação desconhecida".into()),
        }
        self.recommendation_revision += 1;
        Ok(())
    }

    /// Página de itens. `category`: "" = todos, `__fav` = favoritos, ou id da categoria.
    pub fn items_page(
        &self,
        kind: &str,
        category: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        self.items_page_sorted(kind, category, offset, limit, "", 0)
    }

    /// Como `items_page`, com ordem (`""` = do provedor, `"rating"` = maior nota do IMDb
    /// primeiro, sem nota por último) e nota mínima x10 (0 = sem filtro).
    pub fn items_page_sorted(
        &self,
        kind: &str,
        category: &str,
        offset: usize,
        limit: usize,
        sort: &str,
        min_rating10: u32,
    ) -> Result<Value, String> {
        let k = Kind::parse(kind).ok_or("tipo desconhecido")?;
        if let Some(store) = self.preview_store() {
                if !self.unlocked && !category.is_empty() && self.user.locked_categories.iter().any(|id| id == category) {
                    return Ok(json!({"total": 0, "items": [], "locked": true}));
                }
                if min_rating10 == 0 && (sort != "rating" || k == Kind::Live) && category != FAVORITES && !(category.is_empty() && !self.active_child() && self.user.hidden_categories.is_empty() && self.user.source_selection.disabled.is_empty() && (self.unlocked || self.user.locked_categories.is_empty())) {
                    let access = self.preview_access(self.loading.as_ref().expect("prévia em carga"));
                    let positions: &[u32] = if category.is_empty() { &access.allowed[k as usize] } else { access.categories[k as usize].get(category).map_or(&[], Vec::as_slice) };
                    let items: Vec<_> = positions.iter().skip(offset).take(limit.min(500)).map(|p| self.summary_from(store, k, *p)).collect();
                    return Ok(json!({"total": positions.len(), "items": items}));
                }
                if category.is_empty() && min_rating10 == 0 && (sort != "rating" || k == Kind::Live) && !self.active_child() && self.user.hidden_categories.is_empty() && self.user.source_selection.disabled.is_empty() && (self.unlocked || self.user.locked_categories.is_empty()) {
                    let total = store.len(k);
                    let items: Vec<_> = (offset..total).take(limit.min(500)).map(|p| self.summary_from(store, k, p as u32)).collect();
                    return Ok(json!({"total": total, "items": items}));
                }
                let mut positions: Vec<u32> = (0..store.len(k) as u32)
                    .filter(|p| {
                        let id = match k { Kind::Live => &store.live[*p as usize].id, Kind::Vod => &store.vod[*p as usize].id, Kind::Series => &store.series[*p as usize].id };
                        let cat = store.category_of(k, *p);
                        let visible = !locked_in_store(store, &self.user, self.unlocked, k, *p);
                        let matches = category.is_empty() || (category == FAVORITES && self.is_fav(id)) || cat == Some(category);
                        visible && matches && (k == Kind::Live || min_rating10 == 0 || self.ratings.lookup(k, store, *p).is_some_and(|r| u32::from(r.rating10) >= min_rating10.min(100)))
                    }).collect();
                if sort == "rating" && k != Kind::Live {
                    positions.sort_by_key(|p| std::cmp::Reverse(self.ratings.lookup(k, store, *p).map_or((0, 0), |r| (r.rating10, r.votes))));
                }
                let total = positions.len();
                let items: Vec<_> = positions.into_iter().skip(offset).take(limit.min(500)).map(|p| self.summary_from(store, k, p)).collect();
                return Ok(json!({"total": total, "items": items}));
        }
        let by_rating = sort == "rating" && k != Kind::Live;
        let min10 = if k == Kind::Live {
            0
        } else {
            min_rating10.min(100) as u16
        };
        let limit = limit.min(500);
        let locked_cat = !self.active_child() && !self.unlocked
            && !category.is_empty()
            && self.user.locked_categories.iter().any(|l| l == category);
        if locked_cat {
            return Ok(json!({"total": 0, "items": [], "locked": true}));
        }
        let fav_positions: Vec<u32>;
        let slice: Option<&[u32]> = if category == FAVORITES {
            fav_positions = self
                .user
                .favorites
                .iter()
                .filter_map(|id| self.store.by_id.get(id))
                .filter(|(kk, _)| *kk == k)
                .map(|(_, p)| *p)
                .collect();
            Some(&fav_positions)
        } else if category.is_empty() {
            None
        } else {
            Some(
                self.store.by_cat[k as usize]
                    .get(category)
                    .map_or(&[][..], Vec::as_slice),
            )
        };
        let all_len = self.store.len(k) as u32;
        let it: Box<dyn Iterator<Item = u32> + '_> = match slice {
            None => Box::new(0..all_len),
            Some(l) => Box::new(l.iter().copied()),
        };
        let ordered: Vec<u32>;
        let it: Box<dyn Iterator<Item = u32> + '_> = if by_rating || min10 > 0 {
            let ranks = self.ratings.ranks(k, &self.store);
            let mut v: Vec<u32> = it
                .filter(|p| min10 == 0 || ranks.get(*p as usize).is_some_and(|r| r.0 >= min10))
                .collect();
            if by_rating {
                // maior nota primeiro, depois mais votos, sem nota por último; estável na ordem original
                v.sort_by(|a, b| {
                    let (ra, rb) = (ranks[*a as usize], ranks[*b as usize]);
                    rb.0.cmp(&ra.0).then(rb.1.cmp(&ra.1))
                });
            }
            ordered = v;
            Box::new(ordered.iter().copied())
        } else {
            it
        };
        // Não bloqueia a grade esperando o índice inteiro: se ainda não terminou, devolve a página sem agrupar.
        let ready = self.version_index_ready(k);
        let mut total = 0usize;
        let mut picked = Vec::with_capacity(limit);
        {
            let indexes = self.version_indexes.borrow();
            let versions = ready.then(|| indexes[k as usize].as_ref()).flatten();
            let mut seen_versions = HashSet::new();
            let pos_id = |pos: u32| match k {
                Kind::Live => self.store.live.get(pos as usize).map(|x| x.id.as_str()),
                Kind::Vod => self.store.vod.get(pos as usize).map(|x| x.id.as_str()),
                Kind::Series => self.store.series.get(pos as usize).map(|x| x.id.as_str()),
            };
            for mut p in it.filter(|p| !self.locked(k, *p)) {
                if let Some(versions) = versions {
                    let group = versions.groups[p as usize];
                    if group != u32::MAX {
                        if !seen_versions.insert(group) { continue; }
                        let key = &versions.keys[group as usize];
                        if let Some((chosen_kind, chosen_pos)) = self.user.version_choices.get(key).and_then(|id| self.store.by_id.get(id)).copied() {
                            let favorite_ok = category != FAVORITES
                                || (!self.user.profile_auth_pending
                                    && versions.members[group as usize]
                                        .iter()
                                        .any(|&mp| pos_id(mp).is_some_and(|sid| self.user.favorites.iter().any(|f| f == sid))));
                            if chosen_kind == k && favorite_ok && !self.locked(k, chosen_pos) && versions.groups[chosen_pos as usize] == group && (category.is_empty() || category == FAVORITES || self.store.category_of(k, chosen_pos) == Some(category)) { p = chosen_pos; }
                        }
                    }
                }
                if total >= offset && picked.len() < limit {
                    picked.push(p);
                }
                total += 1;
            }
        }
        let items: Vec<Value> = picked.into_iter().map(|p| self.summary(k, p)).collect();
        Ok(json!({"total": total, "items": items}))
    }

    // ------------------------------------------------------------ notas do IMDb

    /// Trabalho de notas (passagem completa) só para a **fila**: itens do catálogo que ainda não
    /// foram casados nem estão no cache negativo.
    pub fn imdb_job(&self, current_year: i32) -> iptv_ratings::RatingsJob {
        iptv_ratings::RatingsJob::new(self.imdb_queue(), current_year)
    }

    /// Trabalho diferencial: só `title.ratings` para os ids já casados.
    pub fn imdb_ratings_job(&self) -> iptv_ratings::RatingsOnlyJob {
        let ids = self.ratings.known_ids();
        iptv_ratings::RatingsOnlyJob::new(ids.iter().map(String::as_str))
    }

    fn imdb_needed(&self) -> iptv_ratings::NeededSet {
        use iptv_ratings::Kind as RK;
        let mut set = iptv_ratings::NeededSet::new();
        for (kind, rk) in [(Kind::Vod, RK::Movie), (Kind::Series, RK::Series)] {
            let names: HashMap<&str, &str> = self.store.cats[kind as usize]
                .iter()
                .map(|c| (c.id.as_str(), c.name.as_str()))
                .collect();
            let group_of =
                |cat: Option<&str>| cat.and_then(|c| names.get(c).copied()).unwrap_or("");
            match kind {
                Kind::Vod => {
                    for v in &self.store.vod {
                        set.add(rk, &v.title, v.year, group_of(v.category_id.as_deref()));
                    }
                }
                _ => {
                    for s in &self.store.series {
                        set.add(rk, &s.title, None, group_of(s.category_id.as_deref()));
                    }
                }
            }
        }
        set
    }

    fn imdb_queue(&self) -> iptv_ratings::NeededSet {
        let mut n = self.imdb_needed();
        n.retain(|k, key| !self.ratings.is_seen(k.as_char(), key));
        n
    }

    /// Itens à espera de casamento ("sem nota ainda").
    pub fn imdb_queue_count(&self) -> usize {
        self.imdb_queue().len()
    }

    /// Prepara a contagem da fila em lotes sem bloquear a interface.
    pub fn imdb_queue_begin(&mut self) {
        let names = [Kind::Vod, Kind::Series].map(|kind| {
            self.store.cats[kind as usize].iter().map(|c| (c.id.clone(), c.name.clone())).collect()
        });
        self.imdb_queue_job = Some(ImdbQueueJob { epoch: self.store.epoch, revision: self.recommendation_revision,
            pos: 0, series: false, dataset_at: None, all: false, names, needed: iptv_ratings::NeededSet::with_capacity(self.store.vod.len() + self.store.series.len()) });
    }

    /// Reconta todos os itens sem apagar as notas ainda publicadas.
    pub fn imdb_queue_begin_all(&mut self) {
        self.imdb_queue_begin();
        if let Some(job) = self.imdb_queue_job.as_mut() { job.all = true; }
    }

    /// Compatibilidade: mantém o cache negativo enquanto não houver data por título.
    pub fn imdb_queue_begin_unrated(&mut self, dataset_at: i64) {
        self.imdb_queue_begin();
        if let Some(job) = self.imdb_queue_job.as_mut() { job.dataset_at = Some(dataset_at); }
    }

    /// Devolve verdadeiro enquanto restam itens; erro se o catálogo ou notas mudaram.
    pub fn imdb_queue_step(&mut self, limit: usize) -> Result<bool, String> {
        let job = self.imdb_queue_job.as_mut().ok_or("fila não iniciada")?;
        if job.epoch != self.store.epoch || job.revision != self.recommendation_revision {
            return Err("catálogo ou notas alterados durante a contagem".into());
        }
        let mut remaining = limit.max(1);
        while remaining > 0 {
            if !job.series && job.pos == self.store.vod.len() { job.series = true; job.pos = 0; }
            if job.series && job.pos == self.store.series.len() { return Ok(false); }
            let (kind, title, year, cat) = if job.series {
                let item = &self.store.series[job.pos];
                (iptv_ratings::Kind::Series, item.title.as_str(), None, item.category_id.as_deref())
            } else {
                let item = &self.store.vod[job.pos];
                (iptv_ratings::Kind::Movie, item.title.as_str(), item.year, item.category_id.as_deref())
            };
            let names = &job.names[usize::from(job.series)];
            let group = cat.and_then(|id| names.get(id)).map_or("", String::as_str);
            job.needed.add_if(kind, title, year, group, |k, key| {
                job.all || job.dataset_at.map_or_else(|| !self.ratings.is_seen(k.as_char(), key), |at| self.ratings.needs_dataset(k.as_char(), key, at))
            });
            job.pos += 1;
            remaining -= 1;
        }
        Ok(true)
    }

    pub fn imdb_queue_result(&self) -> Result<usize, String> {
        let job = self.imdb_queue_job.as_ref().ok_or("fila não iniciada")?;
        if job.epoch != self.store.epoch || job.revision != self.recommendation_revision {
            return Err("catálogo ou notas alterados durante a contagem".into());
        }
        if !job.series || job.pos < self.store.series.len() { return Err("fila incompleta".into()); }
        Ok(job.needed.len())
    }

    pub fn imdb_job_prepare_begin(&mut self, year: i32) -> Result<(), String> {
        self.imdb_queue_result()?;
        let job = self.imdb_queue_job.take().ok_or("fila não iniciada")?;
        self.imdb_job_builder = Some((job.epoch, job.revision, iptv_ratings::RatingsJobBuilder::new(job.needed, year), false));
        Ok(())
    }

    pub fn imdb_job_prepare_step(&mut self, limit: usize) -> Result<bool, String> {
        let (epoch, revision, builder, finished) = self.imdb_job_builder.as_mut().ok_or("preparação não iniciada")?;
        if *epoch != self.store.epoch || *revision != self.recommendation_revision {
            return Err("catálogo ou notas alterados durante a preparação".into());
        }
        let more = builder.step(limit);
        *finished = !more;
        Ok(more)
    }

    pub fn imdb_job_prepare_finish(&mut self) -> Result<iptv_ratings::RatingsJob, String> {
        let (epoch, revision, _, finished) = self.imdb_job_builder.as_ref().ok_or("preparação não iniciada")?;
        if *epoch != self.store.epoch || *revision != self.recommendation_revision || !finished {
            return Err("preparação incompleta ou catálogo alterado".into());
        }
        Ok(self.imdb_job_builder.take().unwrap().2.finish())
    }

    /// Instala o estado guardado (notas + cache negativo).
    pub fn imdb_set_state(&mut self, json: &str) -> Result<usize, String> {
        self.recommendation_revision += 1;
        self.ratings.set_json(json)
    }

    pub fn imdb_state_json(&self) -> String {
        self.ratings.state_json()
    }

    pub fn imdb_state_counts(&self) -> String {
        let (seen, tmdb) = self.ratings.state_counts();
        json!({"seen":seen,"tmdb":tmdb,"revision":self.recommendation_revision}).to_string()
    }

    pub fn imdb_state_page(&self, offset: usize, limit: usize, revision: u64) -> Result<String, String> {
        if revision != self.recommendation_revision { return Err("notas alteradas durante exportação".into()); }
        Ok(self.ratings.state_page(offset, limit))
    }

    pub fn imdb_import_clear_step(&mut self, limit: usize) -> bool {
        self.recommendation_revision += 1; self.ratings.import_clear_step(limit)
    }

    pub fn imdb_import_begin(&mut self, seen: usize, tmdb: usize) {
        self.recommendation_revision += 1; self.ratings.import_begin(seen, tmdb);
    }

    pub fn imdb_import_page(&mut self, json: &str) -> Result<(), String> {
        self.recommendation_revision += 1; self.ratings.import_page(json)
    }

    pub fn imdb_apply_records(&mut self, json: &str) -> Result<usize, String> {
        #[derive(Deserialize)] struct Page { records: Vec<iptv_ratings::RatingRecord>, #[serde(default)] seen: Vec<crate::ratings::SeenState> }
        let page: Page = serde_json::from_str(json).map_err(|e| format!("notas inválidas: {e}"))?;
        let changed = self.ratings.apply_records(page.records, page.seen);
        if changed > 0 { self.recommendation_revision += 1; }
        Ok(changed)
    }

    pub fn imdb_reserve_seen(&mut self, additional: usize) { self.ratings.reserve_seen(additional); }

    /// Funde o resultado (JSON de `ImdbJob.finish`) no cache; devolve quantas notas novas.
    pub fn imdb_merge(&mut self, result_json: &str) -> Result<usize, String> {
        self.imdb_merge_at(result_json, 0)
    }

    pub fn imdb_merge_at(&mut self, result_json: &str, now: i64) -> Result<usize, String> {
        let res: iptv_ratings::RatingsResult =
            serde_json::from_str(result_json).map_err(|e| format!("resultado inválido: {e}"))?;
        self.recommendation_revision += 1;
        Ok(self.ratings.merge(res, now))
    }

    /// Aplica a atualização diferencial (JSON `[{imdb_id,rating10,votes}]`); devolve os mudados.
    pub fn imdb_apply_updates(&mut self, json: &str) -> Result<usize, String> {
        let ups: Vec<iptv_ratings::RatingUpdate> =
            serde_json::from_str(json).map_err(|e| format!("atualização inválida: {e}"))?;
        self.recommendation_revision += 1;
        Ok(self.ratings.apply_updates(&ups))
    }

    /// "Refazer casamento": esquece notas e cache negativo.
    pub fn imdb_clear(&mut self) {
        self.recommendation_revision += 1;
        self.ratings.clear_matches();
    }

    // ------------------------------------------------- confirmação pela capa (TMDb)

    /// Itens com capa do TMDb a conferir (JSON `[{k,key,title,year,poster}]`): sem nota, `dica` e
    /// `popular` (com `all`, também `ano`/`único`), ainda não conferidos com esta capa.
    pub fn tmdb_queue_json(&self, all: bool) -> String {
        use iptv_ratings::tmdb::{make_lookup_item, needs_check, poster_hash, CONFIDENCE_POSTER};
        use iptv_ratings::{is_skipped_category, Kind as RK, TmdbItem};
        let now = pin_time();
        let mut seen: HashSet<(char, String)> = HashSet::new();
        let mut out: Vec<iptv_ratings::tmdb::TmdbItemJson> = Vec::new();
        let mut consider = |rk: RK, item: Option<TmdbItem>, ratings: &Ratings| {
            let Some(it) = item else { return };
            let c = rk.as_char();
            let ph = poster_hash(&it.poster);
            let done = ratings.tmdb_done_at(c, &it.key, ph, now);
            if done == Some(true) {
                return;
            }
            let conf = ratings.confidence(c, &it.key);
            if it.poster.is_empty() && conf.is_some() && !all && done.is_none() { return; }
            let orphan = conf == Some(CONFIDENCE_POSTER);
            if done.is_none() && !orphan && !needs_check(conf, all) {
                return;
            }
            if seen.insert((c, it.key.clone())) {
                out.push((&it).into());
            }
        };
        for (kind, rk) in [(Kind::Vod, RK::Movie), (Kind::Series, RK::Series)] {
            let names: HashMap<&str, &str> = self.store.cats[kind as usize]
                .iter()
                .map(|c| (c.id.as_str(), c.name.as_str()))
                .collect();
            let group_of =
                |cat: Option<&str>| cat.and_then(|c| names.get(c).copied()).unwrap_or("");
            match kind {
                Kind::Vod => {
                    for v in &self.store.vod {
                        if is_skipped_category(group_of(v.category_id.as_deref())) {
                            continue;
                        }
                        let it = make_lookup_item(rk, &v.title, v.year, v.cover.as_deref());
                        consider(rk, it, &self.ratings);
                    }
                }
                _ => {
                    for s in &self.store.series {
                        if is_skipped_category(group_of(s.category_id.as_deref())) {
                            continue;
                        }
                        let it = make_lookup_item(rk, &s.title, None, s.cover.as_deref());
                        consider(rk, it, &self.ratings);
                    }
                }
            }
        }
        serde_json::to_string(&out).unwrap_or_else(|_| "[]".into())
    }

    pub fn tmdb_queue_begin(&mut self, all: bool) {
        let names = [Kind::Vod, Kind::Series].map(|kind| {
            self.store.cats[kind as usize].iter().map(|c| (c.id.clone(), c.name.clone())).collect()
        });
        self.tmdb_queue_job = Some(TmdbQueueJob { epoch: self.store.epoch, revision: self.recommendation_revision,
            pos: 0, series: false, all, names, seen: HashSet::with_capacity(self.store.vod.len() + self.store.series.len()), cleanup: None });
    }

    /// Cada lote contém no máximo `limit` itens de entrada e é serializado separadamente.
    pub fn tmdb_queue_step(&mut self, limit: usize) -> Result<String, String> {
        use iptv_ratings::tmdb::{make_lookup_item, needs_check, poster_hash, CONFIDENCE_POSTER};
        let job = self.tmdb_queue_job.as_mut().ok_or("fila TMDb não iniciada")?;
        if job.epoch != self.store.epoch || job.revision != self.recommendation_revision {
            return Err("catálogo ou notas alterados durante a contagem TMDb".into());
        }
        let now = pin_time();
        let mut out: Vec<iptv_ratings::tmdb::TmdbItemJson> = Vec::new();
        let mut remaining = limit.max(1);
        while remaining > 0 {
            if !job.series && job.pos == self.store.vod.len() { job.series = true; job.pos = 0; }
            if job.series && job.pos == self.store.series.len() {
                if job.cleanup.is_none() { job.cleanup = Some(std::mem::take(&mut job.seen).into_iter()); }
                if job.cleanup.as_mut().is_some_and(|it| it.next().is_some()) { remaining -= 1; continue; }
                return Ok(json!({"more": false, "items": out}).to_string());
            }
            let (kind, title, year, cat, cover) = if job.series {
                let item = &self.store.series[job.pos];
                (iptv_ratings::Kind::Series, item.title.as_str(), None, item.category_id.as_deref(), item.cover.as_deref())
            } else {
                let item = &self.store.vod[job.pos];
                (iptv_ratings::Kind::Movie, item.title.as_str(), item.year, item.category_id.as_deref(), item.cover.as_deref())
            };
            let group = cat.and_then(|id| job.names[usize::from(job.series)].get(id)).map_or("", String::as_str);
            if !iptv_ratings::is_skipped_category(group) {
                if let Some(item) = make_lookup_item(kind, title, year, cover) {
                    let k = kind.as_char();
                    let done = self.ratings.tmdb_done_at(k, &item.key, poster_hash(&item.poster), now);
                    let conf = self.ratings.confidence(k, &item.key);
                    if !(item.poster.is_empty() && conf.is_some() && !job.all && done.is_none()) && done != Some(true) && (done.is_some() || conf == Some(CONFIDENCE_POSTER) || needs_check(conf, job.all))
                        && job.seen.insert((k, item.key.clone())) {
                        out.push((&item).into());
                    }
                }
            }
            job.pos += 1; remaining -= 1;
        }
        Ok(json!({"more": true, "items": out}).to_string())
    }

    /// Guarda conferências (JSON `[TmdbRecord]`); devolve quantas.
    pub fn tmdb_merge(&mut self, json: &str) -> Result<usize, String> {
        let recs: Vec<iptv_ratings::TmdbRecord> =
            serde_json::from_str(json).map_err(|e| format!("conferências inválidas: {e}"))?;
        self.recommendation_revision += 1;
        Ok(self.ratings.tmdb_merge(recs))
    }

    pub fn tmdb_apply_known(&mut self, now: i64) -> usize {
        let n = self.ratings.tmdb_apply_known(now);
        if n > 0 { self.recommendation_revision += 1; }
        n
    }

    /// `imdb_id` confirmados cuja nota é preciso buscar (JSON `["tt..."]`).
    pub fn tmdb_ids_without_rating_json(&self) -> String {
        serde_json::to_string(&self.ratings.tmdb_ids_without_rating())
            .unwrap_or_else(|_| "[]".into())
    }

    /// Aplica as confirmações (`updates` = JSON `[{imdb_id,rating10,votes}]`); devolve o resumo
    /// JSON `{overridden,added,removed,confirmed}`.
    pub fn tmdb_apply(&mut self, updates_json: &str, now: i64) -> Result<String, String> {
        let ups: Vec<iptv_ratings::RatingUpdate> =
            serde_json::from_str(updates_json).map_err(|e| format!("atualização inválida: {e}"))?;
        self.recommendation_revision += 1;
        let (o, a, r, c) = self.ratings.tmdb_apply(&ups, now);
        Ok(json!({"overridden": o, "added": a, "removed": r, "confirmed": c}).to_string())
    }

    /// `{confirmed, checked, unapplied}`.
    pub fn tmdb_counts_json(&self) -> String {
        json!({
            "confirmed": self.ratings.tmdb_confirmed(),
            "checked": self.ratings.tmdb_checked(),
            "unapplied": self.ratings.tmdb_unapplied(),
        })
        .to_string()
    }

    pub fn tmdb_clear(&mut self) {
        self.recommendation_revision += 1;
        self.ratings.tmdb_clear();
    }

    // -------------------------------------------------------- metadados ricos

    fn base_metadata(&self, id: &str, now: i64) -> Option<MediaMetadata> {
        let &(kind, pos) = self.store.by_id.get(id)?;
        let mk = match kind {
            Kind::Vod => MetadataKind::Vod,
            Kind::Series => MetadataKind::Series,
            Kind::Live => return None,
        };
        let mut m = MediaMetadata::empty(mk, now);
        m.tmdb_id = self.ratings.tmdb_id_for_at(kind, &self.store, pos, now);
        match kind {
            Kind::Vod => {
                let v = &self.store.vod[pos as usize];
                m.title = Some(v.title.clone());
                m.plot = v.plot.clone();
                m.year = v.year;
                m.duration_secs = v.duration_secs;
                m.provider_rating = v.rating;
                m.poster = v.cover.clone();
            }
            Kind::Series => {
                let s = &self.store.series[pos as usize];
                m.title = Some(s.title.clone());
                m.plot = s.plot.clone();
                m.provider_rating = s.rating;
                m.poster = s.cover.clone();
                if let Some(eps) = self.store.episodes_of(id) {
                    let mut seasons: Vec<SeasonMeta> = Vec::new();
                    for e in eps {
                        let sm = match seasons.last_mut().filter(|x| x.season == e.season) {
                            Some(x) => x,
                            None => {
                                seasons.push(SeasonMeta {
                                    season: e.season,
                                    name: None,
                                    overview: None,
                                    air_date: None,
                                    poster: None,
                                    tmdb_loaded: false,
                                    episodes: Vec::new(),
                                });
                                seasons.last_mut().expect("inserido acima")
                            }
                        };
                        sm.episodes.push(iptv_core::metadata::EpisodeMeta {
                            season: e.season,
                            number: e.number,
                            name: Some(e.title),
                            overview: None,
                            rating: None,
                            still: None,
                            duration_secs: e.duration_secs,
                            air_date: None,
                        });
                    }
                    m.seasons = seasons;
                }
            }
            Kind::Live => return None,
        }
        Some(m)
    }

    pub fn metadata_get(&mut self, id: &str, now: i64) -> Option<Value> {
        self.metadata_last_now = self.metadata_last_now.max(now);
        let &(kind, pos) = self.store.by_id.get(id)?;
        if kind == Kind::Live || self.locked(kind, pos) {
            return None;
        }
        let confirmed_tid = self.ratings.tmdb_id_for_at(kind, &self.store, pos, now);
        if let Some(mut cached) = self.metadata_cache.get(id, now).cloned() {
            let mut changed = false;
            if cached.fetched_at == 0 && now > 0 {
                cached.fetched_at = now;
                changed = true;
            }
            if cached.tmdb_id.is_none() && confirmed_tid.is_some() {
                cached.tmdb_id = confirmed_tid;
                changed = true;
            }
            if changed {
                self.put_metadata(id.to_string(), cached.clone(), now);
            }
            return serde_json::to_value(cached).ok();
        }
        self.taste_credits.get_mut().remove(id);
        self.base_metadata(id, now)
            .and_then(|m| serde_json::to_value(m).ok())
    }

    pub fn metadata_tmdb_plan(
        &mut self,
        id: &str,
        lang: &str,
        now: i64,
    ) -> Result<Value, String> {
        self.metadata_last_now = self.metadata_last_now.max(now);
        let &(kind, pos) = self
            .store
            .by_id
            .get(id)
            .filter(|(k, p)| *k != Kind::Live && !self.locked(*k, *p))
            .ok_or("item inválido para metadados")?;
        let mk = if kind == Kind::Vod {
            MetadataKind::Vod
        } else {
            MetadataKind::Series
        };
        let cached_entry = self.metadata_cache.get(id, now);
        if let Some(m) = cached_entry {
            if m.has_rich_tmdb() && m.is_fresh(now) && (m.cast.is_empty() || m.cast.iter().any(|c| c.tmdb_id.is_some())) {
                return Ok(json!({ "needed": false }));
            }
        } else {
            self.taste_credits.get_mut().remove(id);
        }
        let cached_tid = self
            .metadata_cache
            .peek(id, Some(now))
            .and_then(|m| m.tmdb_id);
        let cached_year = self.metadata_cache.peek(id, Some(now)).and_then(|m| m.year);
        let tmdb_id = cached_tid.or_else(|| self.ratings.tmdb_id_for_at(kind, &self.store, pos, now));
        if tmdb_id.is_none()
            && self
                .metadata_cache
                .peek(id, Some(now))
                .is_some_and(|m| m.has_negative_search(now))
        {
            return Ok(json!({ "needed": false }));
        }
        let (raw_title, explicit_year, cover) = match kind {
            Kind::Vod => {
                let v = &self.store.vod[pos as usize];
                (v.title.as_str(), v.year, v.cover.as_deref())
            }
            Kind::Series => {
                let s = &self.store.series[pos as usize];
                (s.title.as_str(), None, s.cover.as_deref())
            }
            Kind::Live => unreachable!(),
        };
        let cleaned = iptv_ratings::clean_title(raw_title);
        let title = iptv_ratings::tmdb::search_title(raw_title);
        let year = cleaned.year.or(explicit_year).or(cached_year);
        let poster_file = cover.and_then(iptv_ratings::tmdb::poster_path);
        let details_path = tmdb_id.map(|tid| tmdb_details_path(mk, tid, lang));
        let search_path = tmdb_search_path(mk, &title, year, lang);
        Ok(json!({
            "needed": true,
            "kind": mk.tmdb_media(),
            "tmdb_id": tmdb_id,
            "details_path": details_path,
            "search_path": search_path,
            "title": title,
            "year": year,
            "poster_file": poster_file,
        }))
    }

    fn ensure_actor_index(&self) {
        if self.actor_index.borrow().as_ref().is_some_and(|i| i.epoch == self.store.epoch && i.revision == self.actor_revision && i.ratings_version == self.ratings.version()) { return; }
        let mut index = ActorIndex { epoch: self.store.epoch, revision: self.actor_revision, ratings_version: self.ratings.version(), titles: HashMap::new(), tmdb: HashMap::new(), imdb: HashMap::new() };
        for kind in [Kind::Vod, Kind::Series] {
            for pos in 0..self.store.len(kind) as u32 {
                let (id, title, year) = match kind {
                    Kind::Vod => { let v = &self.store.vod[pos as usize]; (&v.id, &v.title, v.year) },
                    Kind::Series => { let v = &self.store.series[pos as usize]; (&v.id, &v.title, None) },
                    Kind::Live => unreachable!(),
                };
                let meta = self.metadata_cache.peek(id, None);
                let tmdb = meta.and_then(|m| m.tmdb_id).or_else(|| self.ratings.tmdb_id_for_at(kind, &self.store, pos, self.metadata_last_now));
                let imdb = meta.and_then(|m| m.imdb_id.clone()).or_else(|| self.ratings.lookup(kind, &self.store, pos).map(|r| r.id));
                let clean = iptv_ratings::clean_title(title);
                let year = clean.year.or(year).or_else(|| meta.and_then(|m| m.year));
                if let Some(y) = year { index.titles.entry((kind as u8, clean.key, y)).or_default().push((kind, pos)); }
                if let Some(id) = tmdb { index.tmdb.entry((kind as u8, id)).or_default().push((kind, pos)); }
                if let Some(id) = imdb { index.imdb.entry((kind as u8, id)).or_default().push((kind, pos)); }
            }
        }
        *self.actor_index.borrow_mut() = Some(index);
        #[cfg(test)]
        self.actor_index_builds.set(self.actor_index_builds.get() + 1);
    }

    fn update_actor_index_item(&self, id: &str) {
        let Some(&(kind, pos)) = self.store.by_id.get(id) else { return };
        if kind == Kind::Live { return; }
        let mut borrowed = self.actor_index.borrow_mut();
        let Some(index) = borrowed.as_mut().filter(|i| i.epoch == self.store.epoch && i.revision == self.actor_revision && i.ratings_version == self.ratings.version()) else { return };
        let (title, year) = match kind {
            Kind::Vod => { let v = &self.store.vod[pos as usize]; (&v.title, v.year) },
            Kind::Series => (&self.store.series[pos as usize].title, None),
            Kind::Live => unreachable!(),
        };
        let meta = self.metadata_cache.peek(id, None);
        let clean = iptv_ratings::clean_title(title);
        if let Some(y) = clean.year.or(year).or_else(|| meta.and_then(|m| m.year)) {
            index.titles.entry((kind as u8, clean.key, y)).or_default().push((kind, pos));
        }
        if let Some(tid) = meta.and_then(|m| m.tmdb_id) { index.tmdb.entry((kind as u8, tid)).or_default().push((kind, pos)); }
        if let Some(imdb) = meta.and_then(|m| m.imdb_id.as_ref()) { index.imdb.entry((kind as u8, imdb.clone())).or_default().push((kind, pos)); }
    }

    /// Cruza créditos de uma pessoa com o catálogo autorizado, sem consultas de rede.
    pub fn actor_credits_match(&self, credits_json: &str, now: i64) -> Result<Value, String> {
        let credits: Value = serde_json::from_str(credits_json).map_err(|e| e.to_string())?;
        let cast = credits.get("cast").and_then(Value::as_array).ok_or("créditos inválidos")?;
        let mut ids = HashSet::new();
        let mut imdb_ids = HashSet::new();
        let mut titles = HashSet::new();
        for c in cast {
            let kind = match c["media_type"].as_str() { Some("movie") => Kind::Vod, Some("tv") => Kind::Series, _ => continue };
            if let Some(id) = c["id"].as_u64() { ids.insert((kind as u8, id)); }
            if let Some(id) = c["imdb_id"].as_str().filter(|s| !s.is_empty()) { imdb_ids.insert((kind as u8, id.to_owned())); }
            let date = c["release_date"].as_str().or_else(|| c["first_air_date"].as_str()).unwrap_or("");
            let year = date.get(..4).and_then(|v| v.parse::<i32>().ok());
            if let Some(year) = year {
                for key in ["title", "name", "original_title", "original_name"] {
                    if let Some(title) = c[key].as_str() {
                        let clean = iptv_ratings::clean_title(title);
                        if !clean.key.is_empty() { titles.insert((kind as u8, clean.key, year)); }
                    }
                }
            }
        }
        self.ensure_actor_index();
        let index = self.actor_index.borrow();
        let index = index.as_ref().expect("índice criado");
        let mut candidates = HashSet::new();
        for key in &ids { if let Some(v) = index.tmdb.get(key) { candidates.extend(v.iter().copied()); } }
        for key in &imdb_ids { if let Some(v) = index.imdb.get(key) { candidates.extend(v.iter().copied()); } }
        for key in &titles { if let Some(v) = index.titles.get(key) { candidates.extend(v.iter().copied()); } }
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_by_key(|(kind, pos)| (*kind as u8, *pos));
        let mut items = Vec::new();
        for (kind, pos) in candidates {
            if self.locked(kind, pos) { continue; }
            let (id, title, year) = match kind {
                Kind::Vod => { let v = &self.store.vod[pos as usize]; (&v.id, &v.title, v.year) },
                Kind::Series => { let v = &self.store.series[pos as usize]; (&v.id, &v.title, None) },
                Kind::Live => unreachable!(),
            };
            let meta = self.metadata_cache.peek(id, Some(now));
            let tmdb = meta.and_then(|m| m.tmdb_id).or_else(|| self.ratings.tmdb_id_for_at(kind, &self.store, pos, now));
            let imdb = meta.and_then(|m| m.imdb_id.clone()).or_else(|| self.ratings.lookup(kind, &self.store, pos).map(|r| r.id));
            let clean = iptv_ratings::clean_title(title);
            let year = clean.year.or(year).or_else(|| meta.and_then(|m| m.year));
            let matches = if let Some(tid) = tmdb { ids.contains(&(kind as u8, tid)) }
                else if imdb.as_ref().is_some_and(|v| imdb_ids.contains(&(kind as u8, v.clone()))) { true }
                else { year.is_some_and(|y| titles.contains(&(kind as u8, clean.key, y))) };
            if matches { items.push(self.summary(kind, pos)); }
        }
        Ok(Value::Array(items))
    }

    pub fn metadata_pick_search_hit(
        kind: &str,
        search_json: &str,
        title: &str,
        year: Option<i32>,
        poster_file: Option<&str>,
        lang: &str,
    ) -> Value {
        let Some(mk) = MetadataKind::from_str_kind(kind) else {
            return json!({ "tmdb_id": null, "details_path": null });
        };
        let hit = pick_tmdb_search_hit(search_json, title, year, poster_file);
        json!({
            "tmdb_id": hit,
            "details_path": hit.map(|tid| tmdb_details_path(mk, tid, lang)),
        })
    }

    pub fn metadata_apply_tmdb(
        &mut self,
        id: &str,
        details_json: &str,
        now: i64,
    ) -> Result<Value, String> {
        self.metadata_last_now = self.metadata_last_now.max(now);
        let &(kind, pos) = self
            .store
            .by_id
            .get(id)
            .filter(|(k, p)| *k != Kind::Live && !self.locked(*k, *p))
            .ok_or("item desconhecido")?;
        let mk = if kind == Kind::Vod {
            MetadataKind::Vod
        } else {
            MetadataKind::Series
        };
        let incoming = parse_tmdb_details(mk, details_json, now)?;
        let prev = self
            .metadata_cache
            .get(id, now)
            .cloned()
            .or_else(|| self.base_metadata(id, now));
        let merged = merge_metadata(prev, incoming);
        match kind {
            Kind::Vod => {
                let v = &mut self.store.vod[pos as usize];
                if v.plot.is_none() {
                    v.plot = merged.plot.clone();
                }
                if v.year.is_none() {
                    v.year = merged.year;
                }
                if v.duration_secs.is_none() {
                    v.duration_secs = merged.duration_secs;
                }
            }
            Kind::Series => {
                let s = &mut self.store.series[pos as usize];
                if s.plot.is_none() {
                    s.plot = merged.plot.clone();
                }
            }
            Kind::Live => {}
        }
        self.put_metadata(id.to_string(), merged.clone(), now);
        self.update_actor_index_item(id);
        self.recommendation_revision += 1;
        serde_json::to_value(merged).map_err(|e| e.to_string())
    }

    pub fn metadata_season_plan(
        &mut self,
        id: &str,
        season: u32,
        lang: &str,
        now: i64,
    ) -> Option<String> {
        self.metadata_last_now = self.metadata_last_now.max(now);
        let &(kind, pos) = self.store.by_id.get(id)?;
        if kind != Kind::Series || self.locked(kind, pos) {
            return None;
        }
        let cached = self.metadata_cache.get(id, now);
        if let Some(m) = cached {
            if m.is_fresh(now)
                && m.seasons
                    .iter()
                    .any(|s| s.season == season && s.tmdb_loaded)
            {
                return None;
            }
        }
        let tid = cached
            .and_then(|m| m.tmdb_id)
            .or_else(|| self.ratings.tmdb_id_for_at(kind, &self.store, pos, now))?;
        Some(tmdb_season_path(tid, season, lang))
    }

    pub fn metadata_apply_tmdb_season(
        &mut self,
        id: &str,
        season_json: &str,
        now: i64,
    ) -> Result<Value, String> {
        self.metadata_last_now = self.metadata_last_now.max(now);
        let &(kind, _) = self
            .store
            .by_id
            .get(id)
            .filter(|(k, p)| *k == Kind::Series && !self.locked(*k, *p))
            .ok_or("série desconhecida")?;
        let _ = kind;
        let sm = parse_tmdb_season(season_json)?;
        let mut meta = self
            .metadata_cache
            .get(id, now)
            .cloned()
            .or_else(|| self.base_metadata(id, now))
            .ok_or("série desconhecida")?;
        apply_season_metadata(&mut meta, sm, now);
        self.put_metadata(id.to_string(), meta.clone(), now);
        serde_json::to_value(meta).map_err(|e| e.to_string())
    }

    pub fn metadata_mark_search_missed(&mut self, id: &str, now: i64) {
        self.metadata_last_now = self.metadata_last_now.max(now);
        if !self.allowed_id(id) {
            return;
        }
        let Some(mut m) = self
            .metadata_cache
            .get(id, now)
            .cloned()
            .or_else(|| self.base_metadata(id, now))
        else {
            return;
        };
        m.tmdb_search_missed_at = Some(now);
        self.put_metadata(id.to_string(), m, now);
    }

    pub fn metadata_cache_json(&self) -> String {
        // Detalhes abertos no anônimo não são gravados: depois de reiniciar não haveria como distingui-los.
        self.metadata_cache.export_json_except(&self.anonymous_metadata)
    }

    pub fn metadata_load_cache(&mut self, json: &str, now: i64) -> Result<usize, String> {
        self.metadata_last_now = self.metadata_last_now.max(now);
        let n = self.metadata_cache.import_json(json, now)?;
        self.taste_credits.get_mut().clear();
        self.actor_revision += 1;
        self.recommendation_revision += 1;
        Ok(n)
    }

    pub fn metadata_clear(&mut self) {
        self.metadata_cache.clear();
        self.taste_credits.get_mut().clear();
        self.anonymous_metadata.clear();
        self.actor_revision += 1;
        self.recommendation_revision += 1;
    }

    pub fn imdb_rating_count(&self) -> usize {
        self.ratings.len()
    }

    /// Resumo de um item pelo id (qualquer tipo, inclusive episódio).
    pub fn item(&self, id: &str) -> Option<Value> {
        if let (Some(store), Some((kind, pos))) = (self.preview_store(), self.preview_pos(id)) {
            return Some(self.summary_from(store, kind, pos));
        }
        if self.preview_store().is_some() && self.loading.as_ref().is_some_and(|st| preview_lookup(st, id).is_some()) { return None; }
        if let Some((k, p)) = self.store.by_id.get(id) {
            if self.locked(*k, *p) { return None; }
            let summary = self.summary(*k, *p);
            return Some(if *k == Kind::Vod { self.with_object_vod_progress(id, summary) } else { summary });
        }
        if let Some((kind, pos)) = self.home_pos(id) {
            return Some(self.summary_from(&self.home_preview, kind, pos));
        }
        self.find_episode(id).filter(|e| self.allowed_id(&e.series_id)).map(|e| {
            json!({"id": e.id, "kind": "episode", "name": e.title, "season": e.season,
                   "number": e.number, "dur": e.duration_secs, "series": e.series_id})
        })
    }

    fn find_episode(&self, id: &str) -> Option<iptv_core::model::Episode> {
        self.preview_store().and_then(|store| store.find_episode(id)).or_else(|| self.store.find_episode(id))
    }

    fn allowed_id(&self, id: &str) -> bool {
        if self.preview_store().is_some() && self.loading.as_ref().is_some_and(|st| preview_lookup(st, id).is_some()) { return self.preview_pos(id).is_some(); }
        match self.store.by_id.get(id) {
            Some((kind, pos)) => !self.locked(*kind, *pos),
            None => self.home_pos(id).is_some(),
        }
    }

    pub fn can_access_resume(&self, id: &str, series_id: &str) -> bool {
        let staged = self.loading.as_ref().filter(|_| self.preview_store().is_some());
        if self.store.by_id.contains_key(id) || self.home_preview.by_id.contains_key(id) || staged.is_some_and(|s| preview_lookup(s, id).is_some()) { return self.allowed_id(id); }
        if let Some(episode) = self.find_episode(id) { return self.allowed_id(&episode.series_id); }
        if !series_id.is_empty() && (self.store.by_id.contains_key(series_id) || self.home_preview.by_id.contains_key(series_id) || staged.is_some_and(|s| preview_lookup(s, series_id).is_some())) { return self.allowed_id(series_id); }
        !self.active_child()
    }

    /// Constrói o índice de busca agora (a casca chama ao fim das cargas de cache/Xtream).
    pub fn prepare_search(&mut self) {
        self.store.prepare_search();
    }

    pub fn search(&mut self, q: &str, limit: usize) -> Value {
        if let Some(store) = self.preview_store() {
            use iptv_core::search::{SearchIndex, SearchItem};
            let live = store.live.iter().take(64).map(|item| SearchItem {
                id: item.id.clone(), name: item.name.clone(), number: item.number,
            });
            let vod = store.vod.iter().take(64).map(|item| SearchItem {
                id: item.id.clone(), name: item.title.clone(), number: None,
            });
            let series = store.series.iter().take(64).map(|item| SearchItem {
                id: item.id.clone(), name: item.title.clone(), number: None,
            });
            let index = SearchIndex::build(live.chain(vod).chain(series));
            let items: Vec<Value> = index.search(q, limit.min(200) * 2).into_iter().filter_map(|hit| {
                let (kind, pos) = self.preview_pos(&hit.item.id)?;
                if !self.unlocked && store.category_of(kind, pos).is_some_and(|id| self.user.locked_categories.iter().any(|locked| locked == id)) { return None; }
                Some(self.summary_from(store, kind, pos))
            }).take(limit).collect();
            return Value::Array(items);
        }
        let hits: Vec<String> = self
            .store
            .search_index()
            .search(q, limit.min(200) * 2)
            .into_iter()
            .map(|h| h.item.id.clone())
            .collect();
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for id in hits {
            if let Some((k, mut p)) = self.store.by_id.get(&id).copied() {
                if self.locked(k, p) {
                    continue;
                }
                if let Some(key) = self.version_key(k, p) {
                    if !seen.insert(key.clone()) { continue; }
                    if let Some((chosen_kind, chosen_pos)) = self.user.version_choices.get(&key).and_then(|id| self.store.by_id.get(id)).copied() {
                        if chosen_kind == k && !self.locked(k, chosen_pos) && self.version_key(k, chosen_pos).as_ref() == Some(&key) { p = chosen_pos; }
                    }
                }
                out.push(self.summary(k, p));
                if out.len() >= limit {
                    break;
                }
            }
        }
        Value::Array(out)
    }

    pub fn channel_by_number(&self, n: u32) -> Option<Value> {
        if let Some(store) = self.preview_store() {
            let pos = store.live.iter().enumerate().find(|(i, item)| item.number == Some(n) && !locked_in_store(store, &self.user, self.unlocked, Kind::Live, *i as u32))?.0;
            return Some(self.summary_from(store, Kind::Live, pos as u32));
        }
        let p = *self.store.by_number.get(&n)?;
        if !self.locked(Kind::Live, p) { return Some(self.summary(Kind::Live, p)); }
        let candidate = self.store.live.iter().enumerate().filter(|(i, c)| c.number == Some(n) && !self.locked(Kind::Live, *i as u32))
            .min_by_key(|(_, c)| self.store.is_auto_numbered(&c.id))?;
        Some(self.summary(Kind::Live, candidate.0 as u32))
    }

    pub fn vod_info(&self, id: &str) -> Option<Value> {
        if let (Some(store), Some(pos)) = (self.preview_store(), self.preview_vod_pos(id)) {
            let mut result = self.summary_from(store, Kind::Vod, pos);
            result["container"] = json!(store.vod[pos as usize].container);
            return Some(result);
        }
        let (k, p) = *self.store.by_id.get(id)?;
        (k == Kind::Vod && !self.locked(k, p)).then(|| {
            let v = &self.store.vod[p as usize];
            let mut s = self.with_object_vod_progress(id, self.summary(Kind::Vod, p));
            s["container"] = json!(v.container);
            s
        })
    }

    pub fn series_info(&self, id: &str) -> Option<Value> {
        let is_preview = self.preview_store().is_some();
        let (store, mut out) = if let (Some(store), Some((Kind::Series, pos))) = (self.preview_store(), self.preview_pos(id)) {
            (store, self.summary_from(store, Kind::Series, pos))
        } else {
            let (k, p) = *self.store.by_id.get(id)?;
            if k != Kind::Series || self.locked(k, p) { return None; }
            (&self.store, self.summary(Kind::Series, p))
        };
        let mut coord_best: HashMap<(u32, u32), (&Progress, String)> = HashMap::new();
        let mut coord_done: HashMap<(u32, u32), i64> = HashMap::new();
        if !is_preview {
            let sibs = self.version_siblings_of(id);
            for sib in std::iter::once(id).chain(sibs.iter().map(String::as_str)) {
                if let Some(seps) = store.episodes_of(sib) {
                    for se in seps {
                        if se.season == 0 || se.number == 0 {
                            continue;
                        }
                        if let Some(d) = self.episode_done_entry(&se.id) {
                            coord_done
                                .entry((se.season, se.number))
                                .and_modify(|cur| *cur = (*cur).max(d.at))
                                .or_insert(d.at);
                        }
                        if let Some(p) = self.user.progress.get(&se.id).filter(|p| p.pos > 0) {
                            coord_best
                                .entry((se.season, se.number))
                                .and_modify(|cur| {
                                    if p.at > cur.0.at || (p.at == cur.0.at && sib == id) {
                                        *cur = (p, se.id.clone());
                                    }
                                })
                                .or_insert_with(|| (p, se.id));
                        }
                    }
                }
            }
        }
        match store.episodes_of(id) {
            None => out["loaded"] = json!(false),
            Some(eps) => {
                out["loaded"] = json!(true);
                let mut seasons: Vec<(u32, Vec<Value>)> = Vec::new();
                for e in &eps {
                    let pos = if e.season > 0 && e.number > 0 {
                        let done_at = coord_done.get(&(e.season, e.number)).copied();
                        coord_best
                            .get(&(e.season, e.number))
                            .map(|(p, eid)| (*p, eid.as_str()))
                            .or_else(|| self.user.progress.get(&e.id).filter(|p| p.pos > 0).map(|p| (p, e.id.as_str())))
                            .filter(|(p, _)| done_at.is_none_or(|d| p.at >= d))
                    } else {
                        self.user.progress.get(&e.id).filter(|p| p.pos > 0).map(|p| (p, e.id.as_str()))
                    }
                    .map(|(p, eid)| {
                        if eid != e.id && iptv_core::resume::finished(p.pos, p.dur) {
                            e.duration_secs.filter(|&d| d > 0).unwrap_or(p.pos)
                        } else {
                            p.pos
                        }
                    });
                    let ev = json!({
                        "id": e.id, "kind": "episode", "name": e.title, "number": e.number,
                        "season": e.season, "dur": e.duration_secs,
                        "pos": pos,
                    });
                    match seasons.last_mut().filter(|(s, _)| *s == e.season) {
                        Some((_, l)) => l.push(ev),
                        None => seasons.push((e.season, vec![ev])),
                    }
                }
                out["seasons"] = Value::Array(
                    seasons
                        .into_iter()
                        .map(|(s, l)| json!({"season": s, "episodes": l}))
                        .collect(),
                );
            }
        }
        Some(out)
    }

    // --------------------------------------------------------------------- EPG

    pub fn import_xmltv(
        &mut self,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
    ) -> Result<Value, String> {
        // aceita o blob como guardado (`TNZ` + gzip): o importador detecta o gzip sozinho
        let bytes = if crate::blob::is_packed(bytes) {
            &bytes[4..]
        } else {
            bytes
        };
        let st = self
            .guide
            .import(bytes, &self.store.live, keep_from, keep_to)?;
        Ok(json!({
            "epg_channels": st.epg_channels, "programmes": st.programmes, "kept": st.kept,
            "matched": st.matched, "skipped_invalid": st.skipped_invalid,
        }))
    }

    pub fn epg_import_begin(&mut self, bytes: &[u8], from: i64, to: i64) -> Result<(), String> {
        self.guide_job = Some(GuideJob::new(bytes, from, to)?);
        self.guide_job_epoch = self.store.epoch;
        Ok(())
    }
    pub fn epg_import_step(&mut self, limit: usize) -> Result<bool, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        self.guide_job
            .as_mut()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?
            .step(limit, &self.store.live)
    }
    pub fn epg_import_finish(&mut self) -> Result<Value, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let job = self
            .guide_job
            .take()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?;
        let (guide, st) = job.finish()?;
        self.guide = guide;
        self.guide.apply_panels(&self.user.epg_sources);
        Ok(
            json!({"epg_channels": st.epg_channels, "programmes": st.programmes, "kept": st.kept, "matched": st.matched, "skipped_invalid": st.skipped_invalid}),
        )
    }

    pub fn epg_sources_json(&self) -> String {
        serde_json::to_string(&self.user.epg_sources).unwrap_or_else(|_| "[]".into())
    }

    /// Origem provável de cada guia derivado (guia -> lista), pelo painel (host, porta e usuário).
    /// Só entra quem casa com exatamente uma lista; ambíguo ou sem painel fica de fora.
    pub fn epg_infer_origins(&self, sources_json: &str) -> String {
        #[derive(Deserialize)]
        struct Fonte { id: String, kind: iptv_core::model::SourceKind, url: String, #[serde(default)] username: Option<String> }
        let fontes: Vec<Fonte> = serde_json::from_str(sources_json).unwrap_or_default();
        let paineis: Vec<(String, Option<String>)> = fontes.iter()
            .map(|f| (f.id.clone(), iptv_core::m3u::source_panel_key(f.kind, &f.url, f.username.as_deref()))).collect();
        let mut out = serde_json::Map::new();
        for guia in &self.user.epg_sources {
            let Some(painel) = guia.panel.as_deref() else { continue };
            if let Some(origem) = iptv_core::m3u::infer_epg_origin(painel, &paineis) { out.insert(guia.id.clone(), Value::String(origem)); }
        }
        Value::Object(out).to_string()
    }

    /// URLs de guia automático que a pessoa removeu (não voltam a ser sondadas nem registradas).
    pub fn epg_dismissed_json(&self) -> String {
        serde_json::to_string(&self.user.epg_dismissed_auto).unwrap_or_else(|_| "[]".into())
    }

    /// Troca URLs em claro pelas referências do cofre (fontes e lista de dispensadas). `map` = {antiga: nova}.
    pub fn epg_rewrite_urls(&mut self, map_json: &str) -> Result<String, String> {
        let map: HashMap<String, String> = serde_json::from_str(map_json).map_err(|_| epg_err::INVALID_URL.to_string())?;
        for source in &mut self.user.epg_sources {
            if let Some(next) = map.get(&source.url) { source.url = next.clone(); }
        }
        for url in &mut self.user.epg_dismissed_auto {
            if let Some(next) = map.get(url.as_str()) { *url = next.clone(); }
        }
        Ok(self.epg_sources_json())
    }

    pub fn epg_pruned_sources_json(&self) -> String {        serde_json::to_string(&self.guide.pruned_source_ids()).unwrap_or_else(|_| "[]".into())
    }

    pub fn epg_register_auto_sources(&mut self, urls: &[String]) -> String {
        for raw in urls {
            let url = raw.trim();
            if url.is_empty()
                || self.user.epg_dismissed_auto.iter().any(|u| u == url)
                || self.user.epg_sources.iter().any(|s| s.url == url)
            {
                continue;
            }
            let host = Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| "EPG".to_string());
            self.user.epg_sources.push(EpgSourceConfig {
                id: format!("epg:{}", stable_id(url)),
                name: format!("Auto ({host})"),
                url: url.to_string(),
                origin: EpgSourceOrigin::AutoPlaylist,
                enabled: true,
                offset_minutes: 0,
                last_loaded_at: None,
                channel_count: 0,
                programme_count: 0,
                last_error: None,
                panel: None,
            });
        }
        self.epg_sources_json()
    }

    /// `panel_url` é a URL legível do mesmo painel (nunca guardada): só dela sai o identificador do painel.
    pub fn epg_register_provider_source(&mut self, url: &str, panel_url: Option<&str>) -> String {
        let existed = self.user.epg_sources.iter().any(|s| s.url == url.trim());
        self.epg_register_auto_sources(&[url.to_string()]);
        let panel = panel_url.and_then(iptv_core::m3u::panel_key);
        if let Some(source) = self.user.epg_sources.iter_mut().find(|s| s.url == url.trim()) {
            if !existed { source.name = "Automático do provedor".to_string(); }
            if panel.is_some() { source.panel = panel; }
        }
        self.guide.apply_panels(&self.user.epg_sources);
        self.epg_sources_json()
    }

    pub fn epg_add_source(&mut self, name: &str, url: &str) -> Result<String, String> {
        let url = url.trim();
        let host = if url.starts_with("epg-secret://") { "EPG".to_string() } else {
            let parsed = Url::parse(url).map_err(|_| epg_err::INVALID_URL.to_string())?;
            if !matches!(parsed.scheme(), "http" | "https") { return Err(epg_err::INVALID_URL.into()); }
            parsed.host_str().unwrap_or("EPG").to_string()
        };
        self.user.epg_dismissed_auto.retain(|u| u != url);
        let id = format!("epg:{}", stable_id(url));
        let display = if name.trim().is_empty() {
            host
        } else {
            name.trim().to_string()
        };
        if let Some(existing) = self
            .user
            .epg_sources
            .iter_mut()
            .find(|s| s.id == id || s.url == url)
        {
            existing.name = display;
            existing.enabled = true;
            existing.origin = EpgSourceOrigin::Manual;
            existing.last_error = None;
        } else {
            self.user.epg_sources.push(EpgSourceConfig {
                id,
                name: display,
                url: url.to_string(),
                origin: EpgSourceOrigin::Manual,
                enabled: true,
                offset_minutes: 0,
                last_loaded_at: None,
                channel_count: 0,
                programme_count: 0,
                last_error: None,
                panel: None,
            });
        }
        Ok(self.epg_sources_json())
    }

    pub fn epg_set_source_enabled(&mut self, id: &str, enabled: bool) -> Result<String, String> {
        let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        src.enabled = enabled;
        Ok(self.epg_sources_json())
    }

    pub fn epg_move_source(&mut self, id: &str, delta: i32) -> Result<String, String> {
        let Some(idx) = self.user.epg_sources.iter().position(|s| s.id == id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        let target = if delta < 0 {
            idx.saturating_sub((-delta) as usize)
        } else {
            (idx + delta as usize).min(self.user.epg_sources.len().saturating_sub(1))
        };
        if target != idx {
            let item = self.user.epg_sources.remove(idx);
            self.user.epg_sources.insert(target, item);
        }
        Ok(self.epg_sources_json())
    }

    pub fn epg_set_source_offset(
        &mut self,
        id: &str,
        offset_minutes: i32,
    ) -> Result<String, String> {
        let clamped = offset_minutes.clamp(-24 * 60, 24 * 60);
        let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        src.offset_minutes = clamped;
        Ok(self.epg_sources_json())
    }

    pub fn epg_remove_source(&mut self, id: &str) -> String {
        if let Some(pos) = self.user.epg_sources.iter().position(|s| s.id == id) {
            let removed = self.user.epg_sources.remove(pos);
            if removed.origin == EpgSourceOrigin::AutoPlaylist
                && !self.user.epg_dismissed_auto.iter().any(|u| u == &removed.url)
            {
                self.user.epg_dismissed_auto.push(removed.url);
            }
        }
        self.guide.clear_source(id);
        self.epg_sources_json()
    }

    pub fn epg_clear_source_cache(&mut self, id: &str) -> String {
        if let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) {
            src.last_loaded_at = None;
            src.channel_count = 0;
            src.programme_count = 0;
            src.last_error = None;
        }
        self.guide.clear_source(id);
        self.epg_sources_json()
    }

    pub fn epg_set_source_error(&mut self, id: &str, error: Option<&str>) -> String {
        if let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == id) {
            src.last_error = error
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        self.epg_sources_json()
    }

    pub fn epg_import_source_begin(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
        now: i64,
    ) -> Result<(), String> {
        let Some(src) = self.user.epg_sources.iter().find(|s| s.id == source_id) else {
            return Err(epg_err::UNKNOWN_SOURCE.into());
        };
        let job = GuideSourceJob::new(
            source_id.to_string(),
            bytes,
            keep_from,
            keep_to,
            src.offset_minutes,
            now,
        )?;
        self.guide_source_job = Some(job);
        self.guide_job_epoch = self.store.epoch;
        Ok(())
    }

    pub fn epg_import_source_step(&mut self, limit: usize) -> Result<bool, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_source_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        self.guide_source_job
            .as_mut()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?
            .step(limit)
    }

    pub fn epg_stream_begin(&mut self, source_id: &str, keep_from: i64, keep_to: i64, now: i64) -> Result<(), String> {
        let src = self.user.epg_sources.iter().find(|s| s.id == source_id).ok_or(epg_err::UNKNOWN_SOURCE)?;
        self.guide_source_job = Some(GuideSourceJob::new_stream(source_id.to_string(), keep_from, keep_to, src.offset_minutes, now)?);
        self.guide_job_epoch = self.store.epoch;
        Ok(())
    }

    pub fn epg_stream_push(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.guide_job_epoch != self.store.epoch { self.guide_source_job = None; return Err(epg_err::CATALOG_CHANGED.into()); }
        self.guide_source_job.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.push(bytes)
    }

    pub fn epg_stream_end(&mut self) -> Result<(), String> {
        if self.guide_job_epoch != self.store.epoch { self.guide_source_job = None; return Err(epg_err::CATALOG_CHANGED.into()); }
        self.guide_source_job.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.end_stream()
    }

    pub fn epg_source_page(&self, source_id: &str, offset: usize, limit: usize) -> Result<String, String> {
        let source = self.guide.sources.get(source_id).ok_or(epg_err::UNKNOWN_SOURCE)?;
        let end = offset.saturating_add(limit.clamp(1, 64)).min(source.channels.len());
        let mut items = Vec::with_capacity(end.saturating_sub(offset));
        for channel in source.channels.get(offset..end).unwrap_or_default() {
            items.push(crate::guide::GuidePageItem { channel: channel.clone(), programmes: source.programmes.get(&channel.id).cloned().unwrap_or_default() });
        }
        serde_json::to_string(&items).map_err(|_| epg_err::IO_ERROR.into())
    }

    pub fn epg_adopt_page(&mut self, json: &str) -> Result<(), String> {
        if self.guide_job_epoch != self.store.epoch { self.guide_source_job = None; return Err(epg_err::CATALOG_CHANGED.into()); }
        self.guide_source_job.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.adopt_page(json)
    }

    pub fn epg_adopt_end(&mut self) -> Result<(), String> {
        self.guide_source_job.as_mut().ok_or(epg_err::IMPORT_NOT_STARTED)?.end_adopt();
        Ok(())
    }

    pub fn epg_binding_page(&self, offset: usize, limit: usize) -> Result<String, String> {
        let end = offset.saturating_add(limit.clamp(1, 512)).min(self.store.live.len());
        let rows: Vec<_> = self.store.live.get(offset..end).unwrap_or_default().iter().filter_map(|ch| self.guide.cached_binding(ch)).collect();
        serde_json::to_string(&json!({"rows": rows, "next": end, "more": end < self.store.live.len()})).map_err(|_| epg_err::IO_ERROR.into())
    }

    pub fn epg_restore_binding_page(&mut self, json: &str) -> Result<(), String> {
        let rows: Vec<crate::guide::CachedBinding> = serde_json::from_str(json).map_err(|_| epg_err::INVALID_XML.to_string())?;
        for row in rows {
            // Só restaura se o canal ainda é o mesmo (nome, ids, grupo e painel iguais); senão será recasado.
            let same = self.store.by_id.get(&row.channel_id).copied()
                .filter(|(kind, _)| *kind == Kind::Live)
                .and_then(|(_, pos)| self.store.live.get(pos as usize))
                .is_some_and(|ch| crate::guide::channel_fingerprint(ch) == row.fp);
            if same { self.guide.restore_binding(row)?; }
        }
        Ok(())
    }

    pub fn epg_clear_bindings(&mut self) { self.guide.clear_bindings(); }

    pub fn epg_channels_for_match(&self, offset: usize, limit: usize, incremental: bool) -> Result<String, String> {
        let end = offset.saturating_add(limit.clamp(1, 256)).min(self.store.live.len());
        let channels: Vec<_> = self.store.live.get(offset..end).unwrap_or_default().iter()
            .filter(|ch| !incremental || !self.guide.is_matched(&ch.id))
            .map(|ch| {
                let mut item = ch.clone();
                // Sem credenciais: só o painel (hash) e o id numérico do stream seguem para o worker.
                item.url = iptv_core::m3u::xtream_ref_url(&ch.url).unwrap_or_default();
                item.logo = None;
                item.catchup = None;
                item.options = Default::default();
                item
            }).collect();
        serde_json::to_string(&json!({"channels": channels, "next": end, "more": end < self.store.live.len()})).map_err(|_| epg_err::IO_ERROR.into())
    }

    pub fn epg_match_channel_batch(&self, json: &str) -> Result<String, String> {
        let channels: Vec<Channel> = serde_json::from_str(json).map_err(|_| epg_err::INVALID_XML.to_string())?;
        serde_json::to_string(&self.guide.match_batch(&channels, &self.user.epg_sources, &self.user.epg_overrides)).map_err(|_| epg_err::IO_ERROR.into())
    }

    pub fn epg_import_source_abort(&mut self) {
        self.guide_source_job = None;
    }

    pub fn epg_import_source_finish(&mut self, now: i64) -> Result<Value, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_source_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let job = self
            .guide_source_job
            .take()
            .ok_or(epg_err::IMPORT_NOT_STARTED)?;
        let (sid, sg, stats) = job.finish();
        if let Some(src) = self.user.epg_sources.iter_mut().find(|s| s.id == sid) {
            src.last_loaded_at = Some(now);
            src.channel_count = stats.epg_channels as u64;
            src.programme_count = stats.kept;
            src.last_error = stats.incomplete.then(|| "epg_incomplete".to_string());
        }
        self.guide.set_source_data(sid, sg);
        self.guide.apply_panels(&self.user.epg_sources);
        Ok(json!({
            "epg_channels": stats.epg_channels,
            "programmes": stats.programmes,
            "kept": stats.kept,
            "matched": self.guide.bindings.len(),
            "skipped_invalid": stats.skipped_invalid,
            "incomplete": stats.incomplete,
            "horizon_secs": stats.horizon_secs,
        }))
    }

    pub fn epg_rematch_begin(&mut self, prune_shadowed: bool) -> bool {
        self.guide.apply_panels(&self.user.epg_sources);
        let job = RematchJob::new(
            &self.guide,
            &self.user.epg_sources,
            &self.user.epg_overrides,
            prune_shadowed,
        );
        self.guide_rematch_job = Some(job);
        self.guide_job_epoch = self.store.epoch;
        !self.store.live.is_empty()
    }

    pub fn epg_rematch_incremental_begin(&mut self, prune_shadowed: bool) -> bool {
        self.guide.apply_panels(&self.user.epg_sources);
        let job = RematchJob::new(&self.guide, &self.user.epg_sources, &self.user.epg_overrides, prune_shadowed).incremental();
        self.guide_rematch_job = Some(job);
        self.guide_job_epoch = self.store.epoch;
        !self.store.live.is_empty()
    }

    pub fn epg_rematch_step(&mut self, limit: usize) -> Result<bool, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_rematch_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let Some(job) = self.guide_rematch_job.as_mut() else {
            return Ok(false);
        };
        Ok(job.step(limit, &self.guide, &self.store.live))
    }

    pub fn epg_rematch_finish(&mut self) -> Result<Value, String> {
        if self.guide_job_epoch != self.store.epoch {
            self.guide_rematch_job = None;
            return Err(epg_err::CATALOG_CHANGED.into());
        }
        let matched = if let Some(job) = self.guide_rematch_job.take() {
            job.finish(&mut self.guide, &self.user.epg_sources)
        } else {
            self.guide.bindings.len()
        };
        Ok(json!({
            "matched": matched,
            "pruned_sources": self.guide.pruned_source_ids(),
        }))
    }

    pub fn epg_rematch(&mut self) -> usize {
        self.epg_rematch_begin(true);
        while matches!(self.epg_rematch_step(512), Ok(true)) {}
        if let Some(job) = self.guide_rematch_job.take() {
            job.finish(&mut self.guide, &self.user.epg_sources)
        } else {
            0
        }
    }

    pub fn import_xmltv_source(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        keep_from: i64,
        keep_to: i64,
        now: i64,
    ) -> Result<Value, String> {
        self.epg_import_source_begin(source_id, bytes, keep_from, keep_to, now)?;
        while self.epg_import_source_step(10_000)? {}
        let mut v = self.epg_import_source_finish(now)?;
        let matched = self.epg_rematch();
        v["matched"] = json!(matched);
        Ok(v)
    }

    pub fn epg_channel_binding(&self, channel_id: &str) -> Value {
        let manual = self.user.epg_overrides.get(channel_id);
        match self.guide.bindings.get(channel_id) {
            Some(b) => json!({
                "source_id": b.source_id,
                "source_name": b.source_name,
                "epg_id": b.epg_id,
                "epg_display_name": b.epg_display_name,
                "method": b.method,
                "rule": b.method,
                "timeshift_secs": b.timeshift_secs,
                "is_manual": manual.is_some(),
                "manual": manual.is_some(),
            }),
            None => json!(null),
        }
    }

    pub fn epg_channel_candidates(
        &self,
        channel_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Value, String> {
        let Some((Kind::Live, pos)) = self.store.by_id.get(channel_id) else {
            return Err(epg_err::UNKNOWN_CHANNEL.into());
        };
        let ch = &self.store.live[*pos as usize];
        let cands = self
            .guide
            .channel_candidates(ch, &self.user.epg_sources, query, limit.clamp(1, 200));
        serde_json::to_value(cands).map_err(|e| e.to_string())
    }

    pub fn set_channel_epg_override(
        &mut self,
        channel_id: &str,
        epg_id: &str,
        epg_source_id: Option<&str>,
    ) -> Result<(), String> {
        let Some((Kind::Live, pos)) = self.store.by_id.get(channel_id).copied() else {
            return Err(epg_err::UNKNOWN_CHANNEL.into());
        };
        let eid = epg_id.trim();
        if eid.is_empty() {
            return Err(epg_err::EMPTY_CHANNEL_ID.into());
        }
        self.user.epg_overrides.insert(
            channel_id.to_string(),
            ManualEpgBinding {
                epg_id: eid.to_string(),
                source_id: epg_source_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            },
        );
        let ch = &self.store.live[pos as usize];
        self.guide
            .rebind_single_channel(ch, &self.user.epg_sources, &self.user.epg_overrides);
        Ok(())
    }

    pub fn clear_channel_epg_override(&mut self, channel_id: &str) {
        self.user.epg_overrides.remove(channel_id);
        if let Some((Kind::Live, pos)) = self.store.by_id.get(channel_id).copied() {
            let ch = &self.store.live[pos as usize];
            self.guide
                .rebind_single_channel(ch, &self.user.epg_sources, &self.user.epg_overrides);
        }
    }

    pub fn epg_topic_index_begin(&mut self, now: i64) -> usize {
        self.guide.topic_index_begin(&self.store.live, now)
    }

    pub fn epg_topic_index_step(&mut self, budget: usize) -> bool {
        let g = self.core.snapshot().settings.epg_shift_hours;
        self.guide.topic_index_step(
            budget,
            &self.store.live,
            &self.store.by_id,
            &self.user.epg_sources,
            g,
        )
    }

    pub fn epg_is_topic_index_ready(&self) -> bool {
        self.guide.is_topic_ready()
    }

    pub fn epg_topic_now(
        &self,
        topic: &str,
        modality: Option<&str>,
        now: i64,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let top = Topic::parse(topic).ok_or_else(|| epg_err::UNKNOWN_TOPIC.to_string())?;
        let mod_parsed = match modality.map(str::trim).filter(|s| !s.is_empty()) {
            Some(m) => Some(
                SportModality::parse(m).ok_or_else(|| epg_err::UNKNOWN_MODALITY.to_string())?,
            ),
            None => None,
        };
        let res = self
            .guide
            .topic_now(top, mod_parsed, now, offset, limit.clamp(1, 200), |id| self.allowed_id(id));
        serde_json::to_value(res).map_err(|e| e.to_string())
    }

    pub fn epg_wishlist_json(&self) -> String {
        serde_json::to_string(&self.user.epg_wishlist).unwrap_or_else(|_| "[]".into())
    }

    pub fn epg_add_wishlist(&mut self, keyword: &str) -> Result<String, String> {
        let trimmed = keyword.trim();
        let kf = epg_topics::normalize_wishlist_keyword(trimmed);
        if kf.is_empty() {
            return Err(epg_err::EMPTY_KEYWORD.into());
        }
        if !self
            .user
            .epg_wishlist
            .iter()
            .any(|k| epg_topics::normalize_wishlist_keyword(k) == kf)
        {
            self.user.epg_wishlist.push(trimmed.to_string());
        }
        Ok(self.epg_wishlist_json())
    }

    pub fn epg_remove_wishlist(&mut self, keyword: &str) -> String {
        let kf = epg_topics::normalize_wishlist_keyword(keyword);
        self.user
            .epg_wishlist
            .retain(|k| epg_topics::normalize_wishlist_keyword(k) != kf);
        self.epg_wishlist_json()
    }

    pub fn epg_mark_wishlist_seen(&mut self, alert_key: &str, seen_at: i64) {
        let cutoff = seen_at.saturating_sub(14 * 86_400);
        self.user.epg_wishlist_seen.retain(|_, ts| *ts >= cutoff);
        if !alert_key.trim().is_empty() {
            self.user
                .epg_wishlist_seen
                .insert(alert_key.to_string(), seen_at);
        }
    }

    pub fn epg_wishlist_matches(&self, now: i64) -> Value {
        let cutoff = now.saturating_sub(14 * 86_400);
        let seen: HashSet<String> = self
            .user
            .epg_wishlist_seen
            .iter()
            .filter(|(_, ts)| **ts >= cutoff)
            .map(|(k, _)| k.clone())
            .collect();
        let g = self.core.snapshot().settings.epg_shift_hours;
        let mut matches = self.guide.wishlist_matches(
            &self.store.live,
            &self.user.epg_sources,
            &self.user.epg_wishlist,
            &seen,
            now,
            g,
        );
        matches.retain_mut(|item| {
            item.channels.retain(|channel| self.allowed_id(&channel.channel_id));
            if let Some(first) = item.channels.first() {
                item.channel_id = first.channel_id.clone();
                item.channel_name = first.channel_name.clone();
                item.channel_number = first.channel_number;
                true
            } else { false }
        });
        serde_json::to_value(matches).unwrap_or_else(|_| json!([]))
    }

    pub fn clear_epg(&mut self) {
        if !self.sensitive_allowed() { return; }
        self.guide.clear();
        self.guide_job = None;
        self.guide_source_job = None;
        self.guide_rematch_job = None;
    }

    fn shift_secs(&self, ch: &Channel) -> i64 {
        let g = self.core.snapshot().settings.epg_shift_hours;
        ((ch.tvg_shift.unwrap_or(0.0) + g) * 3600.0).round() as i64
    }

    fn prog_json(p: &Programme, now: i64) -> Value {
        json!({"t": p.title, "s": p.start, "e": p.stop, "d": p.desc, "cat": p.category,
               "p": iptv_core::epg::progress(p, now)})
    }

    pub fn now_next(&self, ids: &[String], now: i64) -> Value {
        let mut out = serde_json::Map::new();
        for id in ids {
            let Some((Kind::Live, pos)) = self.store.by_id.get(id) else {
                continue;
            };
            if self.locked(Kind::Live, *pos) { continue; }
            let ch = &self.store.live[*pos as usize];
            let (cur, next) =
                self.guide
                    .now_next(id, now, self.shift_secs(ch), &self.user.epg_sources);
            if cur.is_none() && next.is_none() {
                continue;
            }
            out.insert(
                id.clone(),
                json!({
                    "now": cur.as_ref().map(|p| Self::prog_json(p, now)),
                    "next": next.as_ref().map(|p| Self::prog_json(p, now)),
                }),
            );
        }
        Value::Object(out)
    }

    pub fn epg_window(&self, ids: &[String], from: i64, to: i64) -> Value {
        let mut out = serde_json::Map::new();
        for id in ids {
            let Some((Kind::Live, pos)) = self.store.by_id.get(id) else {
                continue;
            };
            if self.locked(Kind::Live, *pos) { continue; }
            let ch = &self.store.live[*pos as usize];
            let list = self
                .guide
                .window(id, from, to, self.shift_secs(ch), &self.user.epg_sources);
            out.insert(
                id.clone(),
                Value::Array(
                    list.iter()
                        .map(|p| json!({"t": p.title, "s": p.start, "e": p.stop, "d": p.desc, "cat": p.category}))
                        .collect(),
                ),
            );
        }
        Value::Object(out)
    }

    // -------------------------------------------------------------- reprodução

    /// Converte qualquer item reproduzível em `Channel` (formato que o núcleo de estado entende).
    fn as_channel(&self, id: &str) -> Option<Channel> {
        if self.preview_store().is_some() && self.loading.as_ref().is_some_and(|st| preview_lookup(st, id).is_some()) && self.preview_pos(id).is_none() { return None; }
        if let Some((kind, pos)) = self.store.by_id.get(id) {
            if self.locked(*kind, *pos) { return None; }
        } else if self.preview_pos(id).is_none() && self.home_pos(id).is_none() && !self.find_episode(id).is_some_and(|e| self.allowed_id(&e.series_id)) {
            return None;
        }
        let plain = |id: &str, source: &str, name: &str, url: &str, logo: Option<String>| Channel {
            id: id.to_string(),
            source_id: source.to_string(),
            name: name.to_string(),
            number: None,
            logo,
            group: None,
            category_id: None,
            tvg_id: None,
            tvg_name: None,
            tvg_shift: None,
            url: url.to_string(),
            catchup: None,
            options: StreamOptions::default(),
        };
        if let (Some(store), Some((kind, pos))) = (self.preview_store(), self.preview_pos(id)) {
            match kind {
                Kind::Live => return Some(store.live[pos as usize].clone()),
                Kind::Vod => {
                    let v = &store.vod[pos as usize];
                    return Some(plain(&v.id, &v.source_id, &v.title, &v.url, v.cover.clone()));
                }
                Kind::Series => return None,
            }
        }
        if !self.store.by_id.contains_key(id) {
            if let Some((kind, pos)) = self.home_pos(id) {
                match kind {
                    Kind::Live => return Some(self.home_preview.live[pos as usize].clone()),
                    Kind::Vod => { let v = &self.home_preview.vod[pos as usize]; return Some(plain(&v.id, &v.source_id, &v.title, &v.url, v.cover.clone())); }
                    Kind::Series => return None,
                }
            }
        }
        match self.store.by_id.get(id) {
            Some((Kind::Live, p)) => Some(self.store.live[*p as usize].clone()),
            Some((Kind::Vod, p)) => {
                let v = &self.store.vod[*p as usize];
                Some(plain(
                    &v.id,
                    &v.source_id,
                    &v.title,
                    &v.url,
                    v.cover.clone(),
                ))
            }
            Some((Kind::Series, _)) => None,
            None => {
                let e = self.find_episode(id)?;
                let source = self
                    .store
                    .by_id
                    .get(&e.series_id)
                    .map(|(_, p)| self.store.series[*p as usize].source_id.clone())
                    .or_else(|| self.preview_store().and_then(|store| match self.preview_pos(&e.series_id) { Some((Kind::Series, p)) => store.series.get(p as usize).map(|s| s.source_id.clone()), _ => None }))
                    .unwrap_or_default();
                Some(plain(&e.id, &source, &e.title, &e.url, None))
            }
        }
    }

    fn request_for(&self, ch: &Channel) -> PlaybackRequest {
        let mut req = PlaybackRequest::for_channel(ch);
        if !req.headers.contains_key("User-Agent") {
            let snap = self.core.snapshot();
            if let Some(ua) = snap
                .sources
                .iter()
                .find(|s| s.id == ch.source_id)
                .and_then(|s| s.user_agent.clone())
            {
                req.headers.insert("User-Agent".into(), ua);
            }
        }
        req
    }

    pub fn playback_request(&self, id: &str) -> Result<Value, String> {
        let ch = self.as_channel(id).ok_or("item não reproduzível")?;
        let req = self.request_for(&ch);
        Ok(
            json!({"url": req.url, "headers": req.headers, "name": ch.name,
                  "live": matches!(self.store.by_id.get(id), Some((Kind::Live, _))) || matches!(self.preview_pos(id), Some((Kind::Live, _))) || matches!(self.home_pos(id), Some((Kind::Live, _))), "access_ticket": self.access_revision}),
        )
    }

    pub fn access_revision(&self) -> u64 { self.access_revision }

    pub fn confirm_playback(&self, id: &str, ticket: u64) -> bool {
        ticket == self.access_revision && self.as_channel(id).is_some()
    }

    pub fn catchup_url(
        &self,
        channel_id: &str,
        start: i64,
        stop: i64,
        now: i64,
    ) -> Result<String, String> {
        let Some((Kind::Live, p)) = self.store.by_id.get(channel_id) else {
            return Err("canal desconhecido".into());
        };
        if self.locked(Kind::Live, *p) { return Err("canal bloqueado".into()); }
        let ch = &self.store.live[*p as usize];
        let cfg = ch.catchup.as_ref().ok_or("canal sem catch-up")?;
        let prog = Programme {
            channel_id: String::new(),
            start,
            stop,
            title: String::new(),
            desc: None,
            category: None,
        };
        build_catchup_url(ch, &prog, now, cfg)
            .map(|u| u.to_string())
            .map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ dados do usuário

    /// Voto do item ou, sem ele, o de outra versão do mesmo título.
    fn vote_of(&self, id: &str) -> Option<iptv_core::votes::Vote> {
        let votes = &self.user.votes;
        votes.vote(id).or_else(|| {
            if votes.is_empty() { return None; }
            self.version_siblings(id).iter().find_map(|s| votes.vote(s))
        })
    }

    pub fn vote(&self, id: &str) -> i8 {
        if self.user.profile_auth_pending { return 0; }
        self.vote_of(id).map_or(0, |v| v.value)
    }

    /// `now` (segundos Unix) data o voto para que ele envelheça no recomendador.
    /// No modo anônimo nada é gravado nem aprendido.
    pub fn toggle_vote(&mut self, id: &str, vote: i8, now: i64) -> i8 {
        if self.user.profile_auth_pending || self.anonymous { return 0; }
        if !matches!(vote, -1 | 1)
            || (self.preview_pos(id).is_none() && !self
                .store
                .by_id
                .get(id)
                .is_some_and(|(k, _)| *k != Kind::Live))
        {
            return 0;
        }
        self.recommendation_revision += 1;
        // Votos do formato antigo (sem data) ganham a data do primeiro voto novo.
        self.user.votes.stamp_undated(now);
        let same = self.vote(id) == vote;
        if !self.user.votes.is_empty() {
            let siblings = self.user_version_siblings(id, self.user.votes.ids().cloned());
            for sibling in siblings {
                self.user.votes.remove(&sibling);
            }
        }
        if same {
            self.user.votes.remove(id);
            0
        } else {
            self.user.votes.remove(id);
            self.user.votes.toggle(id, vote, now)
        }
    }

    /// Migração: datas para as curtidas do formato antigo, de todos os perfis. Devolve quantas
    /// foram datadas (a casca grava o estado quando é maior que zero).
    pub fn stamp_undated_votes(&mut self, now: i64) -> usize {
        let mut changed = self.user.votes.stamp_undated(now);
        for data in self.user.profile_data.values_mut() { changed += data.votes.stamp_undated(now); }
        changed
    }

    pub fn clear_recommendation_history(&mut self, now: i64) {
        if self.user.profile_auth_pending { return; }
        self.user.votes.clear();
        self.recommendation_revision += 1;
        self.user.recommendation_cleared_at = now;
        self.recommendation_ranker = None;
    }

    fn metadata_genres(&self, id: &str) -> Vec<u32> {
        let now = (self.metadata_last_now > 0).then_some(self.metadata_last_now);
        self.metadata_cache
            .peek(id, now)
            .map(|m| m.genre_ids.clone())
            .unwrap_or_default()
    }

    /// Grava no cache de metadados mantendo o que deriva dele: o gosto por elenco e direção do
    /// título é refeito só quando a entrada muda, e o que foi aberto no anônimo não vira gosto.
    fn put_metadata(&mut self, id: String, meta: MediaMetadata, now: i64) {
        self.taste_credits.get_mut().remove(&id);
        if self.anonymous {
            self.anonymous_metadata.insert(id.clone());
        } else {
            self.anonymous_metadata.remove(&id);
        }
        // o título que a poda LRU expulsou também perde os créditos guardados
        let evicted = self.metadata_cache.put_evicting(id, meta, now);
        let credits = self.taste_credits.get_mut();
        for gone in &evicted { credits.remove(gone); }
    }

    /// Elenco e direção do título, vindos do que o TMDb/provedor já entregou (nenhuma consulta).
    /// `candidate` ignora o que foi aberto no modo anônimo.
    fn credits_of(&self, id: &str, candidate: bool) -> iptv_core::recommendations::Credits {
        use iptv_core::recommendations::Credits;
        if candidate && self.anonymous_metadata.contains(id) { return Credits::default(); }
        if let Some(c) = self.taste_credits.borrow().get(id) { return c.clone(); }
        let Some(meta) = self.metadata_cache.peek(id, (self.metadata_last_now > 0).then_some(self.metadata_last_now)) else { return Credits::default() };
        let credits = Credits::from_metadata(meta);
        if !credits.is_empty() { self.taste_credits.borrow_mut().insert(id.to_string(), credits.clone()); }
        credits
    }

    /// Série de um id de episódio (`ep:<série>:<resto>`, o id da série pode ter `:`).
    fn series_of_episode(&self, id: &str) -> Option<String> {
        let rest = id.strip_prefix("ep:")?;
        rest.match_indices(':').find_map(|(i, _)| {
            let sid = &rest[..i];
            self.store.by_id.get(sid).filter(|(k, _)| *k == Kind::Series).map(|_| sid.to_string())
        })
    }

    /// Episódios da série: os carregados ou, sem eles, os contados nos detalhes guardados.
    fn series_episode_total(&self, series_id: &str) -> Option<usize> {
        self.store.episode_total(series_id).filter(|n| *n > 0).or_else(|| {
            let total: usize = self.metadata_cache.peek(series_id, None)?.seasons.iter().map(|s| s.episodes.len()).sum();
            (total > 0).then_some(total)
        })
    }

    /// Progresso de cada série somando seus episódios (como o núcleo nativo): concluídos mais a
    /// fração dos parciais, sobre o total de episódios.
    fn series_episode_progress(&self, watched: &HashSet<&String>, watched_at: &HashMap<String, i64>) -> HashMap<String, (f64, i64)> {
        #[derive(Default)]
        struct Acc { done: f64, partial: f64, touched: f64, at: i64 }
        let cleared = self.user.recommendation_cleared_at;
        let mut acc: HashMap<String, Acc> = HashMap::new();
        let mut counted: HashSet<&String> = HashSet::new();
        let mut add = |id: &String, done: bool, fraction: f64, at: i64| {
            if self.store.by_id.contains_key(id) { return; }
            let Some(series) = self.series_of_episode(id) else { return };
            let a = acc.entry(series).or_default();
            if done { a.done += 1.0; } else { a.partial += fraction.clamp(0.0, 1.0); }
            a.touched += 1.0;
            a.at = a.at.max(at);
        };
        for (id, p) in self
            .user
            .episode_history
            .iter()
            .chain(self.user.recommendation_history.iter())
        {
            if p.at <= cleared || !counted.insert(id) { continue; }
            add(id, true, 1.0, p.at);
        }
        for (id, p) in &self.user.progress {
            if p.at <= cleared || !counted.insert(id) { continue; }
            if iptv_core::resume::finished(p.pos, p.dur) {
                add(id, true, 1.0, p.at);
            } else {
                add(id, false, if p.dur > 0 { p.pos as f64 / p.dur as f64 } else { 0.0 }, p.at);
            }
        }
        for id in watched {
            if counted.insert(id) { add(id, true, 1.0, watched_at.get(*id).copied().unwrap_or(0)); }
        }
        acc.into_iter()
            .map(|(series, a)| {
                let sum = a.done + a.partial;
                // Sem a lista de episódios (ainda não carregada), o total é desconhecido: o
                // progresso cresce com os episódios vistos sem nunca marcar a série como vista.
                let fraction = match self.series_episode_total(&series) {
                    Some(total) => (sum / total as f64).min(1.0),
                    None => sum / (a.touched + 3.0),
                };
                (series, (fraction, a.at))
            })
            .collect()
    }

    fn recommendation_attributes(
        &self,
        kind: Kind,
        pos: u32,
        candidate: bool,
    ) -> Option<iptv_core::recommendations::Attributes> {
        use iptv_core::recommendations::Attributes;
        let rating = self
            .ratings
            .lookup(kind, &self.store, pos)
            .map(|r| f64::from(r.rating10) / 10.0);
        let (id, category, year, series) = match kind {
            Kind::Vod => {
                let v = self.store.vod.get(pos as usize)?;
                (&v.id, &v.category_id, v.year, false)
            }
            Kind::Series => {
                let v = self.store.series.get(pos as usize)?;
                (&v.id, &v.category_id, None, true)
            }
            Kind::Live => return None,
        };
        let hidden = candidate && self.anonymous_metadata.contains(id);
        Some(Attributes {
            // Nome exibido: a comparação ignora o prefixo comum como a interface.
            category: category.as_deref().map(|c| self.store.display_category(kind, c)).unwrap_or_default(),
            year,
            series,
            rating,
            genres: if hidden { Vec::new() } else { self.metadata_genres(id) },
        })
    }

    pub fn recommendations_begin(&mut self, now: i64, watched: &[String]) -> bool {
        self.recommendations_begin_dated(now, watched, &HashMap::new())
    }

    /// Como `recommendations_begin`, com a data em que cada assistido foi concluído ou marcado
    /// (`watched_at`; sem data o item vale "agora").
    pub fn recommendations_begin_dated(&mut self, now: i64, watched: &[String], watched_at: &HashMap<String, i64>) -> bool {
        if self.user.profile_auth_pending { return false; }
        use iptv_core::recommendations::{Ranker, Signal};
        self.recommendation_ranker = None;
        self.recommendation_candidates.clear();
        let cleared = self.user.recommendation_cleared_at;
        let watched_set: HashSet<&String> = if cleared == 0 {
            watched.iter().collect()
        } else {
            HashSet::new()
        };
        let episodes = self.series_episode_progress(&watched_set, watched_at);
        let ids: HashSet<&String> = self
            .user
            .recommendation_history
            .keys()
            .chain(self.user.progress.keys())
            .chain(self.user.votes.ids())
            .chain(self.user.favorites.iter())
            .chain(watched_set.iter().copied())
            .chain(episodes.keys())
            .collect();
        let signals = ids
            .into_iter()
            .filter_map(|id| {
                let &(kind, pos) = self.store.by_id.get(id)?;
                if self.locked(kind, pos) {
                    return None;
                }
                // O perfil não usa nota do item sinalizado; evite serializar o resumo e consultar IMDb.
                let title = match kind {
                    Kind::Vod => self.store.vod.get(pos as usize)?.title.clone(),
                    Kind::Series => self.store.series.get(pos as usize)?.title.clone(),
                    Kind::Live => return None,
                };
                let mut attrs = self.recommendation_attributes(kind, pos, false)?;
                attrs.rating = None;
                let p = self
                    .user
                    .recommendation_history
                    .get(id)
                    .filter(|p| p.at > cleared)
                    .or_else(|| self.user.progress.get(id).filter(|p| p.at > cleared));
                let mut fraction = if watched_set.contains(id) {
                    1.0
                } else {
                    p.filter(|p| p.dur > 0)
                        .map_or(0.0, |p| p.pos as f64 / p.dur as f64)
                };
                let vote = self.vote_of(id);
                let mut at = p.map_or(0, |p| p.at).max(vote.map_or(0, |v| v.at));
                if watched_set.contains(id) { at = at.max(watched_at.get(id).copied().unwrap_or(0)); }
                if let Some(&(f, episode_at)) = episodes.get(id) {
                    fraction = fraction.max(f);
                    at = at.max(episode_at);
                }
                Some(Signal {
                    id: id.clone(),
                    title,
                    attributes: attrs,
                    fraction,
                    // Curtida e progresso envelhecem pela data em que ocorreram; sem data, vale agora.
                    at: if at > 0 { at } else { now },
                    favorite: self.is_fav(id),
                    vote: vote.map_or(0, |v| v.value),
                })
            })
            .collect();
        let mut ranker = Ranker::with_normalizer(
            signals,
            now,
            240,
            Some(self.store.recommendation_normalizer.clone()),
        );
        // Assistidos, concluídos e 👎 nunca voltam, mesmo fora dos 64 sinais que moldam o gosto.
        for id in watched
            .iter()
            .chain(self.user.recommendation_history.keys())
        {
            ranker.exclude(id.clone());
        }
        // 👎 numa versão vale para o título: as outras versões (outras listas) também ficam fora
        let disliked: Vec<String> = self.user.votes.iter().filter(|(_, v)| v.value < 0).map(|(id, _)| id.clone()).collect();
        for id in &disliked {
            for sibling in self.version_siblings(id) { ranker.exclude(sibling); }
        }
        for (id, p) in &self.user.progress {
            if p.dur > 0 && p.pos as f64 / p.dur as f64 >= 0.9 {
                ranker.exclude(id.clone());
            }
        }
        ranker.attach_credits(|id| Some(self.credits_of(id, false)));
        let genres: HashSet<u32> = ranker.positive_genres().into_iter().collect();
        let people: HashSet<u32> = ranker.positive_people().into_iter().collect();
        let mut candidates: Vec<(Kind, u32)> = Vec::new();
        let mut seen: HashSet<(Kind, u32)> = HashSet::new();
        // Os detalhes já guardados apontam, sem varrer o catálogo, quem divide gênero, elenco ou
        // direção com o que o perfil gosta.
        if !genres.is_empty() || !people.is_empty() {
            let mut related: Vec<(Kind, u32)> = self
                .metadata_cache
                .iter()
                .filter_map(|(id, meta)| {
                    let &(kind, pos) = self.store.by_id.get(id)?;
                    if kind == Kind::Live || self.anonymous_metadata.contains(id) { return None; }
                    let shared = meta.genre_ids.iter().any(|g| genres.contains(g))
                        || (!people.is_empty() && {
                            let c = self.credits_of(id, true);
                            c.cast.iter().chain(&c.directors).any(|p| people.contains(p))
                        });
                    shared.then_some((kind, pos))
                })
                .collect();
            related.sort_unstable_by_key(|(kind, pos)| (*kind as usize, *pos));
            for item in related.into_iter().take(3000) {
                if seen.insert(item) { candidates.push(item); }
            }
        }
        let categories = ranker.top_categories(5);
        let weight_sum: f64 = categories.iter().map(|(_, w)| w).sum();
        for (category, weight) in categories {
            if candidates.len() >= 3000 { break; }
            let groups: Vec<(Kind, &Vec<u32>)> = self
                .store
                .recommendation_categories
                .get(&category)
                .into_iter()
                .flatten()
                .filter_map(|(kind, id)| {
                    self.store.by_cat[*kind as usize]
                        .get(id)
                        .map(|positions| (*kind, positions))
                })
                .collect();
            let count: usize = groups.iter().map(|(_, positions)| positions.len()).sum();
            if count == 0 {
                continue;
            }
            let budget = ((3000.0 * weight / weight_sum).ceil() as usize)
                .min(count)
                .min(3000 - candidates.len());
            // Amostragem uniforme de cada conjunto concatenado, sem materializar seus itens.
            let mut group_idx = 0;
            let mut group_start = 0;
            for sample in 0..budget {
                let index = sample * count / budget;
                while index >= group_start + groups[group_idx].1.len() {
                    group_start += groups[group_idx].1.len();
                    group_idx += 1;
                }
                let item = (groups[group_idx].0, groups[group_idx].1[index - group_start]);
                if seen.insert(item) { candidates.push(item); }
            }
        }
        self.recommendation_candidates = candidates;
        let has_signals = ranker.has_signals() && !self.recommendation_candidates.is_empty();
        self.recommendation_ranker = Some(ranker);
        has_signals
    }

    /// Processa uma janela limitada do catálogo; retorna o próximo deslocamento.
    pub fn recommendations_total(&self) -> usize {
        if self.user.profile_auth_pending { return 0; }
        self.recommendation_candidates.len()
    }

    pub fn recommendations_step(&mut self, offset: usize, limit: usize) -> usize {
        if self.user.profile_auth_pending { return 0; }
        let end = offset
            .saturating_add(limit.min(2000))
            .min(self.recommendation_candidates.len());
        for i in offset..end {
            let (kind, pos) = self.recommendation_candidates[i];
            if self.locked(kind, pos) {
                continue;
            }
            let Some(attributes) = self.recommendation_attributes(kind, pos, true) else {
                continue;
            };
            let id = match kind {
                Kind::Vod => &self.store.vod[pos as usize].id,
                Kind::Series => &self.store.series[pos as usize].id,
                Kind::Live => unreachable!(),
            };
            let credits = self.credits_of(id, true);
            if let Some(ranker) = &mut self.recommendation_ranker {
                ranker.push_with_credits(
                    iptv_core::recommendations::Candidate { id: id.clone(), attributes },
                    &credits,
                );
            }
        }
        end
    }

    pub fn recommendations_finish(&mut self) -> Value {
        if self.user.profile_auth_pending { return json!([]); }
        let Some(ranker) = self.recommendation_ranker.take() else {
            return json!([]);
        };
        let mut seen = HashSet::new();
        Value::Array(
            ranker
                .finish(4)
                .into_iter()
                .filter_map(|r| {
                    let (kind, pos) = *self.store.by_id.get(&r.id)?;
                    let mut chosen = r.id.clone();
                    if let Some(key) = self.version_key(kind, pos) {
                        if !seen.insert(key.clone()) { return None; }
                        if let Some(id) = self.user.version_choices.get(&key) {
                            if self.allowed_id(id) { chosen = id.clone(); }
                        }
                    }
                    let mut item = self.item(&chosen)?;
                    item["because"] = json!(r.because);
                    Some(item)
                })
                .collect(),
        )
    }
    pub fn recommendation_revision(&self) -> String {
        format!("{}:{}", self.store.epoch, self.recommendation_revision)
    }

    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        if self.user.profile_auth_pending { return false; }
        self.recommendation_revision += 1;
        if self.is_fav(id) {
            // desfavoritar vale para o objeto: tira o id e as outras fontes do mesmo título
            let siblings = self.user_version_siblings(id, self.user.favorites.iter().cloned());
            for target in std::iter::once(id.to_string()).chain(siblings) {
                if let Some(i) = self.user.favorites.iter().position(|f| *f == target) {
                    self.user.favorites.remove(i);
                    self.user.favorite_folders.remove_everywhere(&target);
                    self.user.favorite_keys.remove(&target);
                }
            }
            false
        } else {
            self.user.favorites.push(id.to_string());
            let providers = self.core.snapshot().sources.iter().filter(|s| s.kind == iptv_core::model::SourceKind::Xtream).map(|s| s.id.clone()).collect();
            if let Some(key) = Self::favorite_key_for(&self.store, id, &providers) { self.user.favorite_keys.insert(id.into(), key); }
            true
        }
    }

    pub fn set_recommendation_watched(&mut self, id: &str, on: bool, now: i64) {
        if self.user.profile_auth_pending || self.anonymous { return; }
        let ep_coords = self.store.find_episode(id).map(|ep| (ep.series_id.clone(), ep.season, ep.number));
        if ep_coords.is_none()
            && self.preview_pos(id).is_none()
            && !self
                .store
                .by_id
                .get(id)
                .is_some_and(|(kind, _)| *kind != Kind::Live)
        {
            return;
        }
        self.recommendation_revision += 1;
        if on {
            let at = now.max(self.user.recommendation_cleared_at.saturating_add(1));
            let entry = Progress {
                pos: 100,
                dur: 100,
                at,
            };
            if let Some((series_id, season, number)) = ep_coords {
                self.user.episode_history.insert(id.to_string(), entry);
                self.user.progress.remove(id);
                if season > 0 && number > 0 {
                    for sib in self.version_siblings_of(&series_id) {
                        if let Some(seps) = self.store.episodes_of(&sib) {
                            for se in seps {
                                if se.season == season
                                    && se.number == number
                                    && self.user.progress.get(&se.id).is_some_and(|p| p.at <= at)
                                {
                                    self.user.progress.remove(&se.id);
                                }
                            }
                        }
                    }
                }
                self.trim_episode_history();
            } else {
                self.user.recommendation_history.insert(id.to_string(), entry);
                self.trim_recommendation_history();
            }
        } else if let Some((series_id, season, number)) = ep_coords {
            self.user.episode_history.remove(id);
            self.user.recommendation_history.remove(id);
            if season > 0 && number > 0 {
                for sib in self.version_siblings_of(&series_id) {
                    if let Some(seps) = self.store.episodes_of(&sib) {
                        for se in seps {
                            if se.season == season && se.number == number {
                                self.user.episode_history.remove(&se.id);
                                self.user.recommendation_history.remove(&se.id);
                            }
                        }
                    }
                }
            }
        } else {
            self.user.recommendation_history.remove(id);
        }
    }

    pub fn set_progress(&mut self, id: &str, pos: i64, dur: i64, now: i64) {
        if self.anonymous || self.user.profile_auth_pending { return; }
        self.recommendation_revision += 1;
        // concluído (>95%): limpa para não ficar em "continuar assistindo"
        if iptv_core::resume::finished(pos, dur) {
            self.user.progress.remove(id);
            if let Some(ep) = self.store.find_episode(id) {
                if ep.season > 0 && ep.number > 0 {
                    for sib in self.version_siblings_of(&ep.series_id) {
                        if let Some(seps) = self.store.episodes_of(&sib) {
                            for se in seps {
                                if se.season == ep.season
                                    && se.number == ep.number
                                    && self.user.progress.get(&se.id).is_some_and(|p| p.at <= now)
                                {
                                    self.user.progress.remove(&se.id);
                                }
                            }
                        }
                    }
                }
                self.user
                    .episode_history
                    .insert(id.to_string(), Progress { pos, dur, at: now });
                self.trim_episode_history();
            } else if self
                .store
                .by_id
                .get(id)
                .is_some_and(|(kind, _)| *kind != Kind::Live)
            {
                self.user
                    .recommendation_history
                    .insert(id.to_string(), Progress { pos, dur, at: now });
                self.trim_recommendation_history();
            }
        } else if pos > 0 {
            self.user
                .progress
                .insert(id.to_string(), Progress { pos, dur, at: now });
        }
    }

    pub fn remove_progress(&mut self, id: &str) {
        if self.user.profile_auth_pending { return; }
        if self.user.progress.remove(id).is_some() { self.recommendation_revision += 1; }
    }

    pub fn restore_progress(&mut self, id: &str, pos: i64, dur: i64, at: i64) {
        if self.user.profile_auth_pending || self.user.progress.contains_key(id) { return; }
        self.user.progress.insert(id.to_string(), Progress { pos, dur, at });
        self.recommendation_revision += 1;
    }

    pub fn restore_recommendation_history(&mut self, id: &str, pos: i64, dur: i64, at: i64) {
        if self.user.profile_auth_pending || self.user.recommendation_history.contains_key(id) { return; }
        self.user.recommendation_history.insert(id.to_string(), Progress { pos, dur, at });
        self.recommendation_revision += 1;
    }

    pub fn clear_history(&mut self) {
        if self.user.profile_auth_pending { return; }
        self.core.take_last_channel("", "");
        self.user.progress.clear();
        self.user.recommendation_history.clear();
        self.user.episode_history.clear();
        self.user.cache_uses.clear();
        self.user.cache_recommendations.clear();
        self.user.cache_history_migrated = true;
        self.recommendation_revision += 1;
    }

    pub fn take_last_channel(&mut self, id: &str) -> String {
        if self.user.profile_auth_pending { return String::new(); }
        self.core.take_last_channel("", id)
            .and_then(|channel| serde_json::to_string(&(self.user.active_profile.clone(), channel)).ok())
            .unwrap_or_default()
    }

    pub fn restore_last_channel(&mut self, data: &str) {
        if self.user.profile_auth_pending { return; }
        if let Ok((profile, channel)) = serde_json::from_str::<(String, iptv_core::model::Channel)>(data) {
            if profile == self.user.active_profile && self.allowed_id(&channel.id) { self.core.restore_last_channel(channel); }
        }
    }

    fn object_vod_progress(&self, id: &str) -> Option<&Progress> {
        let mut best_prog: Option<&Progress> = None;
        let mut best_done_at: Option<i64> = None;
        for s in std::iter::once(id.to_string()).chain(self.version_siblings_of(id)) {
            if let Some(p) = self.user.progress.get(&s).filter(|p| p.pos > 0) {
                if best_prog.is_none_or(|b| p.at >= b.at) {
                    best_prog = Some(p);
                }
            }
            if let Some(d) = self.user.recommendation_history.get(&s) {
                if best_done_at.is_none_or(|b| d.at >= b) {
                    best_done_at = Some(d.at);
                }
            }
        }
        best_prog.filter(|p| best_done_at.is_none_or(|d| p.at >= d))
    }

    fn with_object_vod_progress(&self, id: &str, mut v: Value) -> Value {
        // Enquanto o índice de versões ainda está sendo montado, devolve só o progresso próprio (não trava item/detalhe).
        if !self.version_index_ready(Kind::Vod) {
            return v;
        }
        if let Some(pr) = self.object_vod_progress(id) {
            v["pos"] = json!(pr.pos);
            if pr.dur > 0 {
                v["dur"] = json!(pr.dur);
            }
        } else if let Some(obj) = v.as_object_mut() {
            obj.remove("pos");
        }
        v
    }

    /// Época do catálogo, fontes ativas e estado de prontidão das versões, sem oscilar com contagens parciais.
    pub fn catalog_epoch(&self) -> String {
        let mut disabled: Vec<&str> = self.user.source_selection.disabled.iter().map(String::as_str).collect();
        disabled.sort_unstable();
        format!("{}:{}:{}", self.store.epoch, disabled.join(","), if self.versions_ready() { 1 } else { 0 })
    }

    pub fn continue_watching(&self, limit: usize) -> Value {
        if self.user.profile_auth_pending { return json!([]); }
        let mut list: Vec<(&String, &Progress)> = self.user.progress.iter().collect();
        list.sort_by(|a, b| b.1.at.cmp(&a.1.at).then_with(|| a.0.cmp(b.0)));
        // um objeto por título (versões em listas diferentes): vale a versão mais recente; filme concluído depois em outra
        // versão tira o título da lista. Episódio agrupa pela série e pelo número (S1E3 da versão A = S1E3 da B).
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for (id, progress) in list.into_iter().filter(|(_, progress)| iptv_core::resume::show_continue(progress.pos, Some(progress.dur))) {
            if out.len() >= limit { break; }
            let Some(item) = self.item(id) else { continue };
            if item["kind"] == "live" { continue; }
            if let Some(group) = self.progress_group(&item) {
                if !seen.insert(group) { continue; }
                if item["kind"] == "vod" && self.version_siblings_of(id).iter().any(|s| self.user.recommendation_history.get(s).is_some_and(|done| done.at > progress.at)) { continue; }
                if item["kind"] == "episode" && self.episode_done_later(id, progress.at) { continue; }
            }
            out.push(item);
        }
        Value::Array(out)
    }

    /// Conclusão de episódio (novo mapa próprio e legado em `recommendation_history`).
    fn episode_done_entry(&self, id: &str) -> Option<&Progress> {
        match (self.user.episode_history.get(id), self.user.recommendation_history.get(id)) {
            (Some(a), Some(b)) => Some(if a.at >= b.at { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    fn episode_done_later(&self, ep_id: &str, at: i64) -> bool {
        if self.episode_done_entry(ep_id).is_some_and(|done| done.at > at) {
            return true;
        }
        let Some(ep) = self.store.find_episode(ep_id) else {
            return false;
        };
        if ep.season == 0 || ep.number == 0 {
            return false;
        }
        for sib in self.version_siblings_of(&ep.series_id) {
            if let Some(seps) = self.store.episodes_of(&sib) {
                for se in seps {
                    if se.season == ep.season
                        && se.number == ep.number
                        && self.episode_done_entry(&se.id).is_some_and(|done| done.at > at)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Chave do objeto de um item de "continuar assistindo": filme pelo título, episódio pela série e número.
    fn progress_group(&self, item: &Value) -> Option<String> {
        let id = item["id"].as_str()?;
        match item["kind"].as_str()? {
            "vod" => {
                let (kind, pos) = *self.store.by_id.get(id)?;
                Some(format!("v{}", self.version_key(kind, pos)?))
            }
            "episode" => {
                let (kind, pos) = *self.store.by_id.get(item["series"].as_str()?)?;
                Some(format!("e{}|{}|{}", self.version_key(kind, pos)?, item["season"], item["number"]))
            }
            _ => None,
        }
    }

    /// Ids das outras versões (fontes) visíveis do mesmo título, sem o próprio id. A página usa para unificar
    /// progresso de retomada e "assistido" pelo objeto. Só consulta se o índice já estiver pronto (não trava cartão).
    pub fn version_siblings_of(&self, id: &str) -> Vec<String> {
        if self.user.profile_auth_pending || !self.allowed_id(id) { return Vec::new(); }
        let Some(&(kind, _)) = self.store.by_id.get(id) else { return Vec::new(); };
        if !self.version_index_ready(kind) { return Vec::new(); }
        self.version_siblings(id).into_iter().filter(|s| self.allowed_id(s)).collect()
    }

    pub fn favorites(&self, limit: usize) -> Value {
        if self.user.profile_auth_pending { return json!([]); }
        Value::Array(
            self.user
                .favorites
                .iter()
                .filter_map(|id| self.item(id))
                .take(limit)
                .collect(),
        )
    }

    pub fn favorite_folders(&self) -> Value {
        if self.user.profile_auth_pending { return json!([]); }
        Value::Array(self.user.favorite_folders.list().iter().map(|f| {
            let count = f.items.iter().filter(|id| self.item(id).is_some()).count();
            json!({"id":f.id, "name":f.name, "count":count})
        }).collect())
    }

    pub fn favorite_folder_items(&self, id: &str) -> Result<Value, String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        let folder = self.user.favorite_folders.list().iter().find(|f| f.id == id).ok_or("pasta inexistente")?;
        Ok(Value::Array(folder.items.iter().filter_map(|id| self.item(id)).collect()))
    }

    pub fn favorite_folder_create(&mut self, id: &str, name: &str) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        self.user.favorite_folders.create(id, name).map_err(str::to_string)
    }

    pub fn favorite_folder_rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        self.user.favorite_folders.rename(id, name).map_err(str::to_string)
    }

    pub fn favorite_folder_delete(&mut self, id: &str) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        self.user.favorite_folders.delete(id).map_err(str::to_string)
    }

    pub fn favorite_folder_transfer(&mut self, origin: Option<&str>, destination: &str, ids: &[String], moving: bool) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if ids.iter().any(|id| !self.is_fav(id) || self.item(id).is_none()) { return Err("favorito indisponível".into()); }
        self.user.favorite_folders.transfer(origin, destination, ids, moving).map_err(str::to_string)
    }

    pub fn favorite_folder_remove(&mut self, folder: &str, ids: &[String]) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if ids.iter().any(|id| self.item(id).is_none()) { return Err("favorito indisponível".into()); }
        self.user.favorite_folders.remove(folder, ids).map_err(str::to_string)
    }

    pub fn set_favorites_batch(&mut self, ids: &[String], on: bool) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if ids.iter().any(|id| self.item(id).is_none()) { return Err("item indisponível".into()); }
        for id in ids {
            if self.is_fav(id) != on { self.toggle_favorite(id); }
        }
        Ok(())
    }

    fn trim_history_map(map: &mut HashMap<String, Progress>, limit: usize) {
        if map.len() > limit {
            let mut entries: Vec<_> = map.iter().map(|(id, p)| (id.clone(), p.at)).collect();
            entries.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (id, _) in entries.into_iter().skip(limit) {
                map.remove(&id);
            }
        }
    }

    fn trim_recommendation_history(&mut self) {
        Self::trim_history_map(&mut self.user.recommendation_history, 500);
    }

    fn trim_episode_history(&mut self) {
        Self::trim_history_map(&mut self.user.episode_history, 2000);
    }

    pub fn user_json(&self) -> String {
        serde_json::to_string(&self.user).expect("UserData serializável")
    }

    pub fn load_user_json(&mut self, json: &str) -> Result<(), String> {
        let mut u: UserData = serde_json::from_str(json).map_err(|e| e.to_string())?;
        u.version = 1;
        self.user = u;
        self.guide.apply_panels(&self.user.epg_sources);
        self.history_seeded.clear();
        self.recommendation_ranker = None;
        self.recommendation_candidates.clear();
        self.access_revision += 1;
        self.ensure_profiles();
        let active = self.user.active_profile.clone();
        self.user.profile_auth_pending = self.user.profile_pins.contains_key(&active);
        let name = self.user.profiles.iter().find(|p| p.id == active).unwrap().name.clone();
        self.core.dispatch(Action::SelectProfile { id: active, name });
        self.trim_recommendation_history();
        self.trim_episode_history();
        self.recommendation_revision += 1;
        Ok(())
    }

    fn ensure_profiles(&mut self) {
        if self.user.profiles.is_empty() {
            self.user.profiles.push(Profile { id: "default".into(), gid: None, name: t(self.core.snapshot().settings.language, "profile.default").into(), child: false, allowed: Vec::new(), avatar: Some(iptv_core::avatar::Avatar::default_profile()), audio: None, recording: None });
        }
        for profile in &mut self.user.profiles {
            if profile.gid.is_none() { profile.gid = Some(account::generate_drawer_id()); }
            if profile.avatar.is_none() { profile.avatar = Some(iptv_core::avatar::Avatar::default_profile()); }
        }
        if !self.user.profiles.iter().any(|p| p.id == self.user.active_profile) {
            self.user.active_profile = self.user.profiles[0].id.clone();
        }
    }

    pub fn profiles(&mut self) -> Value {
        self.ensure_profiles();
        let profiles: Vec<Value> = self.user.profiles.iter().map(|p| json!({
            "id": p.id, "name": p.name, "child": p.child, "avatar": p.avatar,
            "has_pin": self.user.profile_pins.contains_key(&p.id),
            "ask_pin_on_open": self.user.profile_pins.get(&p.id).is_some_and(|pin| pin.ask_on_open),
        })).collect();
        json!({"profiles": profiles, "active": self.user.active_profile, "auth_pending": self.user.profile_auth_pending})
    }

    pub fn add_profile(&mut self, id: &str, name: &str) -> Result<(), String> {
        if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
        self.ensure_profiles();
        let name = name.trim();
        if id.is_empty() || name.is_empty() || self.user.profiles.iter().any(|p| p.id == id || p.name.eq_ignore_ascii_case(name)) {
            return Err("perfil inválido ou duplicado".into());
        }
        let used: Vec<u8> = self.user.profiles.iter().filter_map(|p| p.avatar.as_ref().map(|a| a.gallery)).collect();
        let gallery = (0..iptv_core::avatar::Avatar::GALLERY_SIZE).find(|n| !used.contains(n)).unwrap_or(0);
        self.user.profiles.push(Profile { id: id.into(), gid: Some(account::generate_drawer_id()), name: name.into(), child: false, allowed: Vec::new(), avatar: Some(iptv_core::avatar::Avatar { gallery, tmdb_path: None }), audio: None, recording: None });
        Ok(())
    }

    pub fn set_profile_avatar(&mut self, id: &str, avatar: iptv_core::avatar::Avatar) -> Result<(), String> {
        if !self.sensitive_allowed() || (id != self.user.active_profile && self.user.profile_pins.contains_key(id)) { return Err("PIN necessário".into()); }
        if !avatar.valid() { return Err("avatar inválido".into()); }
        let profile = self.user.profiles.iter_mut().find(|p| p.id == id).ok_or("perfil inexistente")?;
        profile.avatar = Some(avatar);
        Ok(())
    }

    // ------------------------------------------------------------ áudio por perfil

    /// Escrita permitida: sessão liberada (perfil infantil só depois do PIN) e, em outro perfil protegido por
    /// PIN, só o ativo — as mesmas regras do avatar. Vale no modo anônimo (só o histórico não é salvo).
    fn audio_write_allowed(&self, id: &str) -> bool {
        self.sensitive_allowed() && (id == self.user.active_profile || !self.user.profile_pins.contains_key(id))
    }

    /// Áudio do perfil como JSON (`normalization`, `equalizer`, `gainDb`); sem registro = padrão desligado.
    pub fn audio_prefs(&self, id: &str) -> Result<Value, String> {
        match self.user.profiles.iter().find(|p| p.id == id) {
            Some(p) => Ok(p.audio.unwrap_or_default().to_value()),
            None if self.user.profiles.is_empty() && id == "default" => Ok(iptv_core::audio::AudioPrefs::default().to_value()),
            None => Err("perfil inexistente".into()),
        }
    }

    /// Guarda o áudio do perfil; valor desconhecido volta ao padrão e o neutro apaga o registro.
    pub fn set_audio_prefs(&mut self, id: &str, json: &str) -> Result<(), String> {
        self.ensure_profiles();
        let prefs = iptv_core::audio::AudioPrefs::parse_json(json)?;
        if !self.audio_write_allowed(id) { return Err("PIN necessário".into()); }
        let profile = self.user.profiles.iter_mut().find(|p| p.id == id).ok_or("perfil inexistente")?;
        profile.audio = (!prefs.is_neutral()).then_some(prefs);
        Ok(())
    }

    /// Indica se a migração única da preferência de áudio do localStorage já foi concluída.
    pub fn audio_migrated(&self) -> bool { self.user.audio_migrated }

    /// Migração única do mapa antigo `Prefs.audioByProfile` (id do perfil -> valores) do localStorage:
    /// se `audio_migrated` já estiver marcado, não faz nada; caso contrário só preenche perfil que existe e
    /// ainda não tem registro (nunca sobrescreve) e grava a marca. Devolve quantos perfis receberam.
    pub fn migrate_audio_prefs(&mut self, json: &str) -> Result<u32, String> {
        let map: Value = serde_json::from_str(json).map_err(|e| format!("áudio inválido: {e}"))?;
        self.ensure_profiles();
        if self.user.audio_migrated { return Ok(0); }
        let mut done = 0;
        for (id, prefs) in iptv_core::audio::AudioPrefs::legacy_map(&map) {
            if let Some(p) = self.user.profiles.iter_mut().find(|p| p.id == id && p.audio.is_none()) {
                p.audio = Some(prefs);
                done += 1;
            }
        }
        self.user.audio_migrated = true;
        Ok(done)
    }

    // ------------------------------------------------------------ gravação por perfil

    fn total_recording_bytes(&self) -> u64 {
        let active_sum: u64 = self.user.recordings.iter().map(|r| r.size_bytes).sum();
        let other_sum: u64 = self
            .user
            .profile_data
            .values()
            .flat_map(|pd| pd.recordings.iter())
            .map(|r| r.size_bytes)
            .sum();
        active_sum.saturating_add(other_sum)
    }

    fn active_recording_count(&self) -> usize {
        self.user
            .recordings
            .iter()
            .filter(|r| r.status == iptv_core::recording::RecordingStatus::Recording)
            .count()
            + self
                .user
                .profile_data
                .values()
                .flat_map(|pd| pd.recordings.iter())
                .filter(|r| r.status == iptv_core::recording::RecordingStatus::Recording)
                .count()
    }

    pub fn recording_prefs(&self, id: &str) -> Result<Value, String> {
        if self.user.profile_auth_pending {
            return Err("PIN necessário".into());
        }
        let p = self
            .user
            .profiles
            .iter()
            .find(|p| p.id == id)
            .ok_or("perfil inexistente")?;
        if p.child {
            return Ok(iptv_core::recording::RecordingPrefs::default().to_value());
        }
        Ok(p.recording.clone().unwrap_or_default().sanitize().to_value())
    }

    pub fn set_recording_prefs(&mut self, id: &str, json: &str) -> Result<(), String> {
        self.ensure_profiles();
        if !self.sensitive_allowed() || id != self.user.active_profile {
            return Err("PIN necessário".into());
        }
        let mut prefs = iptv_core::recording::RecordingPrefs::parse_json(json)?;
        let profile = self
            .user
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("perfil inexistente")?;
        if profile.child {
            return Err("perfil infantil não pode gravar".into());
        }
        let current = profile.recording.clone().unwrap_or_default().sanitize();
        prefs.notice_accepted = current.notice_accepted;
        if prefs.enabled && !prefs.notice_accepted {
            return Err("aviso de gravação não aceito".into());
        }
        let prefs = prefs.sanitize();
        profile.recording = (!prefs.is_default()).then_some(prefs);
        Ok(())
    }

    pub fn accept_recording_notice(&mut self, id: &str) -> Result<Value, String> {
        self.ensure_profiles();
        if !self.sensitive_allowed() || id != self.user.active_profile {
            return Err("PIN necessário".into());
        }
        let profile = self
            .user
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("perfil inexistente")?;
        if profile.child {
            return Err("perfil infantil não pode gravar".into());
        }
        let mut next = profile.recording.clone().unwrap_or_default().sanitize();
        next.notice_accepted = true;
        let next = next.sanitize();
        let val = next.to_value();
        profile.recording = Some(next);
        Ok(val)
    }

    pub fn recordings(&self) -> Result<Value, String> {
        if self.user.profile_auth_pending {
            return Err("PIN necessário".into());
        }
        if self.active_child() {
            return Ok(Value::Array(Vec::new()));
        }
        let mut list = self.user.recordings.clone();
        list.sort_by(|a, b| {
            b.started_at
                .cmp(&a.started_at)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        serde_json::to_value(list).map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn recording_can_start(
        &self,
        _source_id: &str,
        reusing_player_conn: bool,
        conn_json: &str,
        player_busy_other: bool,
        free_bytes: u64,
        now_sec: i64,
        freed_player_conn: Option<bool>,
    ) -> Value {
        if self.user.profile_auth_pending {
            return json!({"ok": false, "reason": "pending_profile"});
        }
        let is_child = self.active_child();
        let prefs = self
            .user
            .profiles
            .iter()
            .find(|p| p.id == self.user.active_profile)
            .and_then(|p| p.recording.clone())
            .unwrap_or_default()
            .sanitize();
        if let Err(detail) = iptv_core::recording::validate_recording_ready(&prefs, is_child, false)
        {
            let code = if is_child {
                "child_forbidden"
            } else if !prefs.notice_accepted {
                "notice_required"
            } else {
                "disabled"
            };
            return json!({"ok": false, "reason": code, "detail": detail});
        }
        let conn_val: Option<Value> = (!conn_json.trim().is_empty())
            .then(|| serde_json::from_str(conn_json).ok())
            .flatten();
        let max_conn = conn_val
            .as_ref()
            .and_then(|v| v.get("max"))
            .and_then(Value::as_u64)
            .map(|x| x as u32);
        let active_conn = conn_val
            .as_ref()
            .and_then(|v| v.get("active"))
            .and_then(Value::as_u64)
            .map(|x| x as u32);
        let checked_at = conn_val
            .as_ref()
            .and_then(|v| v.get("checkedAt"))
            .and_then(Value::as_i64);
        if let Err(code) = iptv_core::recording::check_connection_allowance_with_freed(
            reusing_player_conn,
            self.active_recording_count(),
            max_conn,
            active_conn,
            checked_at,
            now_sec,
            player_busy_other,
            freed_player_conn.unwrap_or(false),
        ) {
            return json!({"ok": false, "reason": code});
        }
        let used_bytes = self.total_recording_bytes();
        let budget = iptv_core::recording::storage_budget(free_bytes, used_bytes, prefs.limit_mb);
        if !budget.can_start {
            return json!({"ok": false, "reason": budget.reason.unwrap_or("insufficient_storage")});
        }
        json!({
            "ok": true,
            "max_write_bytes": budget.max_write_bytes,
            "limit_mb": prefs.limit_mb,
            "used_bytes": used_bytes,
        })
    }

    pub fn recording_create(&mut self, json_str: &str) -> Result<Value, String> {
        self.ensure_profiles();
        if !self.sensitive_allowed() {
            return Err("PIN necessário".into());
        }
        let is_child = self.active_child();
        let prefs = self
            .user
            .profiles
            .iter()
            .find(|p| p.id == self.user.active_profile)
            .and_then(|p| p.recording.clone())
            .unwrap_or_default()
            .sanitize();
        iptv_core::recording::validate_recording_ready(&prefs, is_child, self.user.profile_auth_pending)
            .map_err(|e| e.to_string())?;
        let entry: iptv_core::recording::RecordingEntry =
            serde_json::from_str(json_str).map_err(|e| format!("gravação inválida: {e}"))?;
        if entry.id.trim().is_empty()
            || entry.source_id.trim().is_empty()
            || entry.channel_id.trim().is_empty()
            || entry.channel_name.trim().is_empty()
        {
            return Err("metadados de gravação incompletos".into());
        }
        if entry.status == iptv_core::recording::RecordingStatus::Recording
            && self.active_recording_count() > 0
        {
            return Err("já existe uma gravação em andamento".into());
        }
        if self.user.recordings.iter().any(|r| r.id == entry.id) {
            return Err("gravação duplicada".into());
        }
        let val = serde_json::to_value(&entry).map_err(|e| e.to_string())?;
        self.user.recordings.insert(0, entry);
        // Remove apenas entradas antigas já encerradas e sem arquivo em disco ao passar de 500, preservando todas com arquivo.
        while self.user.recordings.len() > iptv_core::recording::MAX_RECORDING_ENTRIES {
            let drop_idx = self.user.recordings.iter().rposition(|r| {
                r.file_path.trim().is_empty()
                    && r.status != iptv_core::recording::RecordingStatus::Recording
                    && r.status != iptv_core::recording::RecordingStatus::Scheduled
            });
            if let Some(idx) = drop_idx {
                self.user.recordings.remove(idx);
            } else {
                break;
            }
        }
        Ok(val)
    }

    pub fn recording_update(&mut self, id: &str, patch_json: &str) -> Result<Value, String> {
        if self.user.profile_auth_pending {
            return Err("PIN necessário".into());
        }
        let patch: iptv_core::recording::RecordingUpdate =
            serde_json::from_str(patch_json).map_err(|e| format!("atualização inválida: {e}"))?;
        let starting = patch.status == Some(iptv_core::recording::RecordingStatus::Recording);
        if starting {
            if self.active_child() {
                return Err("perfil infantil não pode gravar".into());
            }
            if !self.sensitive_allowed() {
                return Err("PIN necessário".into());
            }
            if self
                .user
                .recordings
                .iter()
                .find(|r| r.id == id)
                .is_some_and(|r| r.status != iptv_core::recording::RecordingStatus::Recording)
                && self.active_recording_count() > 0
            {
                return Err("já existe uma gravação em andamento".into());
            }
        }
        let child_ids: Vec<String> = self
            .user
            .profiles
            .iter()
            .filter(|p| p.child)
            .map(|p| p.id.clone())
            .collect();
        let active_id = self.user.active_profile.clone();
        let rec = if let Some(r) = self.user.recordings.iter_mut().find(|r| r.id == id) {
            if child_ids.iter().any(|c| c == &active_id) {
                return Err("perfil infantil não pode gravar".into());
            }
            r
        } else if !starting {
            let mut found = None;
            for (pid, pd) in &mut self.user.profile_data {
                if child_ids.iter().any(|c| c == pid) {
                    continue;
                }
                if let Some(r) = pd.recordings.iter_mut().find(|r| r.id == id) {
                    found = Some(r);
                    break;
                }
            }
            found.ok_or("gravação inexistente")?
        } else {
            return Err("gravação inexistente".into());
        };
        if let Some(d) = patch.duration_secs {
            rec.duration_secs = d.max(0);
        }
        if let Some(p) = patch.file_path {
            rec.file_path = p;
        }
        if let Some(sz) = patch.size_bytes {
            rec.size_bytes = sz;
        }
        if let Some(st) = patch.status {
            rec.status = st;
        }
        if let Some(fmt) = patch.format {
            rec.format = fmt;
        }
        if let Some(err) = patch.error {
            rec.error = (!err.trim().is_empty()).then_some(err);
        }
        if let Some(u) = patch.updated_at {
            rec.updated_at = u;
        }
        serde_json::to_value(rec).map_err(|e| e.to_string())
    }

    pub fn recording_delete(&mut self, id: &str) -> Result<bool, String> {
        if !self.sensitive_allowed() {
            return Err("PIN necessário".into());
        }
        if self.active_child() {
            return Err("perfil infantil não pode gravar".into());
        }
        let before = self.user.recordings.len();
        self.user.recordings.retain(|r| r.id != id);
        Ok(self.user.recordings.len() != before)
    }

    pub fn recording_paths_for_profile(&mut self, id: &str) -> Result<Value, String> {
        self.ensure_profiles();
        if !self.sensitive_allowed() || self.user.profile_pins.contains_key(id) {
            return Err("PIN necessário".into());
        }
        if self.user.profiles.len() <= 1 || !self.user.profiles.iter().any(|p| p.id == id) {
            return Err("perfil inexistente ou último perfil".into());
        }
        let slice: &[iptv_core::recording::RecordingEntry] = if self.user.active_profile == id {
            &self.user.recordings
        } else {
            self.user
                .profile_data
                .get(id)
                .map(|pd| pd.recordings.as_slice())
                .unwrap_or(&[])
        };
        let paths: Vec<String> = slice
            .iter()
            .filter(|r| !r.file_path.trim().is_empty())
            .map(|r| r.file_path.clone())
            .collect();
        serde_json::to_value(paths).map_err(|e| e.to_string())
    }

    pub fn recording_has_drm(&self, text: &str) -> bool {
        iptv_core::recording::detect_protected_manifest(text).is_some()
    }

    pub fn recording_reconcile_interrupted(&mut self, now_sec: i64) -> u32 {
        if self.user.profile_auth_pending {
            return 0;
        }
        let mut count = 0u32;
        let fix = |list: &mut Vec<iptv_core::recording::RecordingEntry>, count: &mut u32| {
            for r in list {
                if r.status == iptv_core::recording::RecordingStatus::Recording {
                    if r.size_bytes > 0 && !r.file_path.is_empty() {
                        r.status = iptv_core::recording::RecordingStatus::Stopped;
                    } else {
                        r.status = iptv_core::recording::RecordingStatus::Failed;
                        if r.error.is_none() {
                            r.error = Some("interrupted".into());
                        }
                    }
                    r.updated_at = now_sec;
                    *count += 1;
                }
            }
        };
        fix(&mut self.user.recordings, &mut count);
        for pd in self.user.profile_data.values_mut() {
            fix(&mut pd.recordings, &mut count);
        }
        count
    }

    pub fn recording_storage_summary(&self, free_bytes: u64) -> Result<Value, String> {
        if self.user.profile_auth_pending {
            return Err("PIN necessário".into());
        }
        let prefs = if self.active_child() {
            iptv_core::recording::RecordingPrefs::default()
        } else {
            self.user
                .profiles
                .iter()
                .find(|p| p.id == self.user.active_profile)
                .and_then(|p| p.recording.clone())
                .unwrap_or_default()
                .sanitize()
        };
        let used_bytes = self.total_recording_bytes();
        let budget = iptv_core::recording::storage_budget(free_bytes, used_bytes, prefs.limit_mb);
        Ok(json!({
            "used_bytes": used_bytes,
            "limit_mb": prefs.limit_mb,
            "free_bytes": free_bytes,
            "can_start": budget.can_start,
            "max_write_bytes": budget.max_write_bytes,
            "reason": budget.reason,
        }))
    }

    pub fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), String> {
        if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
        self.ensure_profiles();
        let name = name.trim();
        if name.is_empty() || self.user.profiles.iter().any(|p| p.id != id && p.name.eq_ignore_ascii_case(name)) {
            return Err("nome inválido ou duplicado".into());
        }
        let p = self.user.profiles.iter_mut().find(|p| p.id == id).ok_or("perfil inexistente")?;
        p.name = name.into();
        Ok(())
    }

    pub fn select_profile(&mut self, id: &str) -> Result<(), String> {
        self.select_profile_with_pin(id, "")
    }

    pub fn select_profile_with_pin(&mut self, id: &str, pin: &str) -> Result<(), String> {
        self.ensure_profiles();
        if !self.user.profiles.iter().any(|p| p.id == id) { return Err("perfil inexistente".into()); }
        if self.user.active_profile == id && !self.user.profile_auth_pending { return Ok(()); }
        let leaving_child = self.user.active_profile != id && self.active_child() && self.has_pin();
        let target_locked = self.user.profile_pins.contains_key(id);
        if leaving_child || target_locked {
            if pin.is_empty() { return Err("PIN necessário".into()); }
            let own = !leaving_child && target_locked && self.verify_profile_pin(id, pin);
            let parental = !own && self.has_pin() && if target_locked { self.verify_parental_for_profile(id, pin) } else { self.verify_pin(pin) };
            if !own && !parental { return Err("PIN inválido".into()); }
        }
        self.user.profile_auth_pending = false;
        self.access_revision += 1;
        if self.user.active_profile == id { return Ok(()); }
        for r in &mut self.user.recordings {
            if r.status == iptv_core::recording::RecordingStatus::Recording {
                r.status = if r.size_bytes > 0 && !r.file_path.is_empty() {
                    iptv_core::recording::RecordingStatus::Stopped
                } else {
                    iptv_core::recording::RecordingStatus::Failed
                };
            }
        }
        let old = PersonalData {
            favorites: std::mem::take(&mut self.user.favorites),
            progress: std::mem::take(&mut self.user.progress),
            recommendation_history: std::mem::take(&mut self.user.recommendation_history),
            episode_history: std::mem::take(&mut self.user.episode_history),
            cache_uses: std::mem::take(&mut self.user.cache_uses),
            cache_history_migrated: self.user.cache_history_migrated,
            cache_recommendations: std::mem::take(&mut self.user.cache_recommendations),
            votes: std::mem::take(&mut self.user.votes),
            recommendation_cleared_at: self.user.recommendation_cleared_at,
            favorite_folders: std::mem::take(&mut self.user.favorite_folders),
            favorite_keys: std::mem::take(&mut self.user.favorite_keys),
            version_choices: std::mem::take(&mut self.user.version_choices),
            recordings: std::mem::take(&mut self.user.recordings),
        };
        self.user.profile_data.insert(self.user.active_profile.clone(), old);
        let next = self.user.profile_data.remove(id).unwrap_or_default();
        self.user.favorites = next.favorites;
        self.user.progress = next.progress;
        self.user.recommendation_history = next.recommendation_history;
        self.user.episode_history = next.episode_history;
        self.user.cache_uses = next.cache_uses;
        self.user.cache_history_migrated = next.cache_history_migrated;
        self.user.cache_recommendations = next.cache_recommendations;
        self.user.votes = next.votes;
        self.user.recommendation_cleared_at = next.recommendation_cleared_at;
        self.user.favorite_folders = next.favorite_folders;
        self.user.favorite_keys = next.favorite_keys;
        self.user.version_choices = next.version_choices;
        self.user.recordings = next.recordings;
        self.user.active_profile = id.into();
        self.cache_seed_history();
        self.access_revision += 1;
        let name = self.user.profiles.iter().find(|p| p.id == id).unwrap().name.clone();
        self.core.dispatch(Action::SelectProfile { id: id.into(), name });
        self.unlocked = false;
        if self.active_child() && self.core.snapshot().screen == Screen::Settings {
            self.core.dispatch(Action::Navigate(Screen::Home));
        }
        self.recommendation_ranker = None;
        self.recommendation_revision += 1;
        Ok(())
    }

    pub fn profile_pin_wait_seconds(&self, id: &str) -> u32 {
        let profile = self.user.profile_pins.get(id).map_or(0, |p| p.throttle.blocked_until.max(p.parental_throttle.blocked_until));
        profile.max(self.user.pin_throttle.blocked_until).saturating_sub(pin_time()).clamp(0, u32::MAX as i64) as u32
    }

    fn verify_profile_pin(&mut self, id: &str, pin: &str) -> bool {
        let Some(credential) = self.user.profile_pins.get_mut(id) else { return false };
        let now = pin_time();
        if !credential.throttle.allowed(now) { return false; }
        let ok = same_profile_pin(&derive_profile_pin(pin, &credential.salt), &credential.hash);
        credential.throttle.record(now, ok);
        ok
    }

    pub fn set_profile_pin(&mut self, id: &str, auth: &str, new_pin: &str, ask_on_open: bool) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if !self.user.profiles.iter().any(|p| p.id == id) { return Err("perfil inexistente".into()); }
        if !new_pin.is_empty() && (!(4..=8).contains(&new_pin.len()) || !new_pin.bytes().all(|b| b.is_ascii_digit())) { return Err("PIN inválido".into()); }
        let exists = self.user.profile_pins.contains_key(id);
        if !exists && !new_pin.is_empty() && !self.has_pin() { return Err("Defina antes o PIN parental".into()); }
        let own = id == self.user.active_profile && exists && self.verify_profile_pin(id, auth);
        let parental = !own && self.has_pin() && if exists { self.verify_parental_for_profile(id, auth) } else { self.verify_pin(auth) };
        if !own && !parental { return Err("PIN inválido".into()); }
        if new_pin.is_empty() { self.user.profile_pins.remove(id); }
        else {
            let mut salt = [0; 16];
            rand::rng().fill_bytes(&mut salt);
            self.user.profile_pins.insert(id.into(), ProfilePin { salt, hash: derive_profile_pin(new_pin, &salt), ask_on_open, throttle: Default::default(), parental_throttle: Default::default() });
        }
        Ok(())
    }

    fn valid_child_pin(&mut self, pin: &str) -> bool {
        !self.has_pin() || self.verify_pin(pin)
    }

    fn matches_parental_pin(&mut self, pin: &str) -> bool {
        if let Some(credential) = &self.user.parental_credential {
            return same_profile_pin(&derive_profile_pin(pin, &credential.salt), &credential.hash);
        }
        let candidate = Self::pin_hash(&self.user.pin_salt, pin);
        let expected = self.user.pin_hash.as_bytes();
        let bytes = candidate.as_bytes();
        let ok = !expected.is_empty() && expected.len() == bytes.len() && expected.iter().zip(bytes).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
        if ok {
            let mut salt = [0; 16]; rand::rng().fill_bytes(&mut salt);
            self.user.parental_credential = Some(ParentCredential { salt, hash: derive_profile_pin(pin, &salt) });
            self.user.pin_salt.clear(); self.user.pin_hash.clear();
        }
        ok
    }

    fn verify_parental_for_profile(&mut self, id: &str, pin: &str) -> bool {
        let now = pin_time();
        if self.user.profile_pins.get(id).is_some_and(|p| !p.parental_throttle.allowed(now)) { return false; }
        let ok = self.matches_parental_pin(pin);
        if let Some(p) = self.user.profile_pins.get_mut(id) { p.parental_throttle.record(now, ok); }
        ok
    }

    fn verify_pin(&mut self, pin: &str) -> bool {
        let now = pin_time();
        if !self.user.pin_throttle.allowed(now) { return false; }
        let ok = self.matches_parental_pin(pin);
        self.user.pin_throttle.record(now, ok);
        ok
    }

    fn active_child(&self) -> bool {
        self.user.profiles.iter().any(|p| p.id == self.user.active_profile && p.child)
    }

    pub fn sensitive_allowed(&self) -> bool { !self.user.profile_auth_pending && (!self.active_child() || self.unlocked) }

    pub fn configure_child(&mut self, id: &str, child: bool, pin: &str) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if !self.valid_child_pin(pin) { return Err("PIN inválido".into()); }
        let profile = self.user.profiles.iter_mut().find(|p| p.id == id).ok_or("perfil inexistente")?;
        profile.child = child;
        self.access_revision += 1;
        self.recommendation_ranker = None;
        self.recommendation_revision += 1;
        Ok(())
    }

    pub fn set_child_grant(&mut self, id: &str, source: &str, kind: &str, category: &str, allow: bool, pin: &str) -> Result<(), String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if !self.valid_child_pin(pin) { return Err("PIN inválido".into()); }
        let kind = Kind::parse(kind).ok_or("tipo desconhecido")?.category_kind();
        if source.is_empty() || category.is_empty() { return Err("categoria inválida".into()); }
        let p = self.user.profiles.iter_mut().find(|p| p.id == id).ok_or("perfil inexistente")?;
        p.allowed.retain(|g| !(g.source_id == source && g.kind == kind && g.category_id == category));
        if allow { p.allowed.push(iptv_core::access::CategoryGrant { source_id: source.into(), kind, category_id: category.into() }); }
        self.access_revision += 1;
        self.recommendation_ranker = None;
        self.recommendation_revision += 1;
        Ok(())
    }

    pub fn child_categories(&mut self, id: &str, pin: &str) -> Result<Value, String> {
        if self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if !self.valid_child_pin(pin) { return Err("PIN inválido".into()); }
        let profile = self.user.profiles.iter().find(|p| p.id == id).ok_or("perfil inexistente")?;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for kind in [Kind::Live, Kind::Vod, Kind::Series] {
            for pos in 0..self.store.len(kind) as u32 {
                let source = match kind {
                    Kind::Live => &self.store.live[pos as usize].source_id,
                    Kind::Vod => &self.store.vod[pos as usize].source_id,
                    Kind::Series => &self.store.series[pos as usize].source_id,
                };
                let Some(category) = self.store.category_of(kind, pos) else { continue };
                if !seen.insert((source.clone(), kind, category.to_owned())) { continue; }
                let name = self.store.category_name(kind, category).unwrap_or(category);
                let allowed = profile.allowed.iter().any(|g| g.source_id == *source && g.kind == kind.category_kind() && g.category_id == category);
                out.push(json!({"source":source,"kind":kind.name(),"id":category,"name":name,"allowed":allowed}));
            }
        }
        Ok(Value::Array(out))
    }

    pub fn remove_profile(&mut self, id: &str) -> Result<(), String> {
        self.ensure_profiles();
        if !self.sensitive_allowed() || self.user.profile_pins.contains_key(id) { return Err("PIN necessário".into()); }
        if self.user.profiles.len() <= 1 || !self.user.profiles.iter().any(|p| p.id == id) { return Err("perfil inexistente ou último perfil".into()); }
        if self.user.active_profile == id {
            let next = self.user.profiles.iter().find(|p| p.id != id).unwrap().id.clone();
            let protected = self.user.profile_pins.remove(&next);
            let selection = self.select_profile(&next);
            if let Some(pin) = protected {
                self.user.profile_pins.insert(next, pin);
                self.user.profile_auth_pending = true;
                self.access_revision += 1;
            }
            selection?;
        }
        self.purge_profile(id);
        Ok(())
    }

    fn purge_profile(&mut self, id: &str) {
        if let Some(p) = self.user.profiles.iter().find(|p| p.id == id) {
            self.user.account_deletions.record(account::DeletionKind::Profile, id, p.gid.as_deref(), &p.name, pin_time());
        }
        self.user.profiles.retain(|p| p.id != id);
        self.user.profile_data.remove(id);
        self.user.profile_pins.remove(id);
    }

    fn record_source_deletion(&mut self, id: &str) {
        if let Some(source) = self.core.snapshot().sources.iter().find(|s| s.id == id) {
            self.user.account_deletions.record(account::DeletionKind::Source, id, None, &source.name, pin_time());
        }
    }

    /// Liga o registro de exclusões ao aparelho da conta (vazio: sem conta).
    pub fn account_deletions_bind(&mut self, owner: &str) {
        self.user.account_deletions.bind(owner);
    }

    /// Perfil apagado pela conta: os arquivos gravados continuam no aparelho e passam para a lista do principal.
    fn keep_recordings(&mut self, from: &str, main: &str) {
        let Some(data) = self.user.profile_data.get_mut(from) else { return };
        let files: Vec<_> = data.recordings.drain(..).filter(|r| !r.file_path.trim().is_empty()).collect();
        if main == self.user.active_profile {
            self.user.recordings.extend(files);
        } else {
            self.user.profile_data.entry(main.to_string()).or_default().recordings.extend(files);
        }
    }

    pub fn has_pin(&self) -> bool {
        !self.user.pin_hash.is_empty() || self.user.parental_credential.is_some()
    }

    fn pin_hash(salt: &str, pin: &str) -> String {
        stable_id(&format!("{PIN_NAMESPACE}|{salt}|{pin}"))
    }

    /// Define o primeiro PIN parental. Alterações posteriores exigem o PIN atual.
    pub fn set_pin(&mut self, pin: &str, salt: &str) -> Result<(), String> {
        if self.has_pin() || self.active_child() || self.user.profile_auth_pending { return Err("PIN necessário".into()); }
        if !self.user.profile_pins.is_empty() { return Err("informe o PIN de todos os perfis protegidos".into()); }
        self.store_parental_pin(pin, salt)
    }

    pub fn set_pin_with_profiles(&mut self, pin: &str, proofs: &HashMap<String, String>) -> Result<(), String> {
        if self.has_pin() { return Err("PIN necessário".into()); }
        let ids: Vec<String> = self.user.profile_pins.keys().cloned().collect();
        if ids.len() != proofs.len() || ids.iter().any(|id| !proofs.contains_key(id)) { return Err("PIN inválido".into()); }
        for id in ids { if !self.verify_profile_pin(&id, &proofs[&id]) { return Err("PIN inválido".into()); } }
        self.store_parental_pin(pin, "")
    }

    pub fn change_pin(&mut self, current: &str, pin: &str, salt: &str) -> Result<(), String> {
        if self.active_child() || self.user.profile_auth_pending || !self.verify_pin(current) { return Err("PIN necessário".into()); }
        self.store_parental_pin(pin, salt)
    }

    fn store_parental_pin(&mut self, pin: &str, salt: &str) -> Result<(), String> {
        self.recommendation_revision += 1;
        if pin.is_empty() {
            self.access_revision += 1;
            self.user.pin_hash.clear();
            self.user.pin_salt.clear();
            self.user.parental_credential = None;
            self.user.locked_categories.clear();
            self.unlocked = false;
            return Ok(());
        }
        if !(4..=8).contains(&pin.len()) || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return Err("o PIN deve ter de 4 a 8 dígitos".into());
        }
        self.access_revision += 1;
        let _ = salt;
        let mut salt = [0; 16]; rand::rng().fill_bytes(&mut salt);
        self.user.parental_credential = Some(ParentCredential { salt, hash: derive_profile_pin(pin, &salt) });
        self.user.pin_salt.clear(); self.user.pin_hash.clear();
        self.user.pin_throttle = Default::default();
        Ok(())
    }

    /// Verifica o PIN pessoal (ou recuperação parental) do perfil atual sem trocar perfil nem encerrar sessões.
    pub fn verify_current_profile_access(&mut self, id: &str, pin: &str) -> bool {
        if self.user.profile_auth_pending || self.user.active_profile != id { return false; }
        if !self.user.profile_pins.contains_key(id) { return false; }
        self.verify_profile_pin(id, pin) || (self.has_pin() && self.verify_parental_for_profile(id, pin))
    }

    /// Verifica o PIN do perfil principal (ou recuperação parental), se o perfil principal tiver PIN.
    pub fn verify_main_profile_pin(&mut self, pin: &str) -> bool {
        self.ensure_profiles();
        if self.user.profile_auth_pending { return false; }
        let main_id = self
            .user
            .profiles
            .iter()
            .find(|p| p.id == "default")
            .or_else(|| self.user.profiles.first())
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "default".to_string());
        if !self.user.profile_pins.contains_key(&main_id) {
            return true;
        }
        self.verify_profile_pin(&main_id, pin) || (self.has_pin() && self.verify_parental_for_profile(&main_id, pin))
    }

    /// Libera o conteúdo bloqueado até `lock_now`.
    pub fn unlock(&mut self, pin: &str) -> bool {
        self.recommendation_revision += 1;
        self.access_revision += 1;
        let ok = self.verify_pin(pin);
        self.unlocked = ok;
        ok
    }

    pub fn lock_now(&mut self) {
        self.recommendation_revision += 1;
        self.access_revision += 1;
        self.unlocked = false;
        if self.active_child() && self.core.snapshot().screen == Screen::Settings {
            self.core.dispatch(Action::Navigate(Screen::Home));
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlocked || !self.has_pin()
    }

    pub fn set_category_locked(&mut self, id: &str, locked: bool) {
        self.recommendation_revision += 1;
        self.access_revision += 1;
        let prev_epoch = self.store.epoch;
        self.store.epoch += 1;
        // Índice de versões não guarda estado de PIN: reaproveita na nova época sem revarrer.
        for idx in self.version_indexes.borrow_mut().iter_mut().flatten() {
            if idx.epoch == prev_epoch {
                idx.epoch = self.store.epoch;
            }
        }
        if let Some((ep, _)) = &mut self.version_build {
            if *ep == prev_epoch {
                *ep = self.store.epoch;
            }
        }
        self.user.locked_categories.retain(|c| c != id);
        if locked {
            self.user.locked_categories.push(id.to_string());
        }
        for cats in &mut self.store.cats {
            for c in cats.iter_mut().filter(|c| c.id == id) {
                c.locked = locked;
            }
        }
    }

    pub fn set_live_context(&mut self, category: &str) {
        self.live_context = (!category.is_empty()).then(|| category.to_string());
    }

    // --------------------------------------------------------------- estado/ações

    pub fn translate(&self, key: &str) -> String {
        t(self.core.snapshot().settings.language, key).to_string()
    }

    pub fn settings_json(&self) -> String {
        serde_json::to_string(&self.core.snapshot().settings).expect("Settings serializável")
    }

    pub fn sources_json(&self) -> String {
        serde_json::to_string(&self.core.snapshot().sources).expect("Source serializável")
    }

    pub fn export_config(&self) -> String {
        let snap = self.core.snapshot();
        let audio = self
            .user
            .profiles
            .iter()
            .filter_map(|p| p.audio.filter(|a| !a.is_neutral()).map(|a| (p.name.clone(), a)));
        export_json(&ConfigExport::new(
            &snap.sources,
            snap.settings.to_preferences(),
        ).with_audio(audio))
    }

    fn authorize_main_profile_pin(&mut self, pin: &str) -> Result<(), String> {
        if !self.sensitive_allowed() || !self.verify_main_profile_pin(pin) {
            return Err("PIN necessário".into());
        }
        Ok(())
    }

    pub fn cloud_backup_generate(&self) -> String {
        cloud_backup::generate_backup_code()
    }

    pub fn cloud_backup_parse(&self, code: &str) -> Result<String, String> {
        cloud_backup::parse_backup_code_json(code).map_err(|e| e.to_string())
    }

    pub fn cloud_backup_token(&mut self, code: &str, pin: &str) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        cloud_backup::backup_token_json(code).map_err(|e| e.to_string())
    }

    pub fn cloud_backup_seal(&mut self, code: &str, player_prefs_json: &str, secrets_json: &str, pin: &str) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let secrets: HashMap<String, String> = if secrets_json.trim().is_empty() {
            HashMap::new()
        } else {
            serde_json::from_str(secrets_json).map_err(|e| format!("segredos inválidos: {e}"))?
        };
        let player_prefs: Option<Value> = if player_prefs_json.trim().is_empty() {
            None
        } else {
            Some(serde_json::from_str(player_prefs_json).map_err(|e| format!("preferências inválidas: {e}"))?)
        };
        let snap = self.core.snapshot();
        let audio = self
            .user
            .profiles
            .iter()
            .filter_map(|p| p.audio.filter(|a| !a.is_neutral()).map(|a| (p.name.clone(), a)));
        let cfg = ConfigExport::new_with_secrets(&snap.sources, snap.settings.to_preferences(), |s| {
            s.secret_ref
                .as_deref()
                .and_then(|k| secrets.get(k).cloned())
                .or_else(|| secrets.get(&format!("src:{}", s.id)).cloned())
        })
        .with_audio(audio)
        .with_player_prefs(player_prefs);
        let json = export_json(&cfg);
        cloud_backup::seal_backup_json(code, json.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn cloud_backup_open(&mut self, code: &str, blob_b64: &str, pin: &str) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let bytes = cloud_backup::open_backup_base64(code, blob_b64).map_err(|e| e.to_string())?;
        let text = std::str::from_utf8(&bytes).map_err(|_| "backup inválido (UTF-8)".to_string())?;
        let cfg = import_json(text).map_err(|e| e.to_string())?;
        let applied = self.apply_imported_config(cfg, true)?;
        Ok(json!({
            "effects": applied.effects,
            "secrets": applied.secrets,
            "player_prefs": applied.player_prefs,
        })
        .to_string())
    }

    fn apply_imported_config(
        &mut self,
        cfg: ConfigExport,
        cloud: bool,
    ) -> Result<ImportedConfigResult, String> {
        if !self.sensitive_allowed() {
            return Err("PIN necessário".into());
        }
        // áudio por perfil, casado pelo nome do perfil (os ids mudam entre aparelhos)
        self.ensure_profiles();
        let audio = cfg.audio_for_profiles(self.user.profiles.iter().map(|p| (p.name.as_str(), p.id.clone())));
        for (id, prefs) in audio {
            if !self.audio_write_allowed(&id) { continue; }
            if let Some(p) = self.user.profiles.iter_mut().find(|p| p.id == id) {
                p.audio = (!prefs.is_neutral()).then_some(prefs);
            }
        }
        let snap = self.core.snapshot();
        let mut sources = snap.sources.clone();
        let mut ids = Vec::new();
        let mut secrets = HashMap::new();
        for mut ex in cfg.sources {
            let secret = ex.secret.take().filter(|s| !s.is_empty());
            let mut secret_required = ex.secret_required;
            let mut src = ex.into_source();
            if cloud && src.kind == SourceKind::M3uFile {
                continue; // arquivos locais não são portáveis entre aparelhos
            }
            if cloud && src.kind == SourceKind::Xtream {
                if let Some(pass) = secret {
                    let key = format!("src:{}", src.id);
                    src.secret_ref = Some(key.clone());
                    secrets.insert(key, pass);
                    secret_required = false;
                }
            }
            ids.push(json!({"id": src.id, "secret_required": secret_required}));
            match sources.iter_mut().find(|s| s.id == src.id) {
                Some(slot) => *slot = src,
                None => sources.push(src),
            }
        }
        let mut settings = snap.settings.clone();
        settings.apply_preferences(&cfg.preferences);
        let mut out = Vec::new();
        out.extend(self.run(Action::SettingsLoaded(Box::new(settings.clone()))));
        out.push(json!({"type": "persist_settings", "settings": settings}));
        out.extend(self.run(Action::SourcesLoaded(sources.clone())));
        out.push(json!({"type": "persist_sources", "sources": sources}));
        out.push(json!({"type": "config_imported", "sources": ids}));
        Ok(ImportedConfigResult {
            effects: out,
            secrets,
            player_prefs: cfg.player_prefs,
        })
    }

    pub fn snapshot(&self) -> Value {
        let s = self.core.snapshot();
        let screen = |sc: Screen| match sc {
            Screen::Onboarding => "onboarding",
            Screen::Home => "home",
            Screen::Live => "live",
            Screen::Guide => "guide",
            Screen::Movies => "movies",
            Screen::Series => "series",
            Screen::Search => "search",
            Screen::Player => "player",
            Screen::Settings => "settings",
        };
        let step = format!("{:?}", s.onboarding.step).to_lowercase();
        let (tk, bk) = s.onboarding.step.text_keys();
        let lang = s.settings.language;
        let sources: Vec<Value> = s
            .sources
            .iter()
            .map(|x| {
                json!({
                    "id": x.id, "name": x.name, "kind": x.kind, "url": redact_url(&x.url).0,
                    "username": x.username, "user_agent": x.user_agent,
                    "refresh_hours": x.refresh_hours,
                })
            })
            .collect();
        let session = selectors::active_session(&s).filter(|se| self.can_access_resume(&se.channel.id, "")).map(|se| {
            json!({"id": se.id.0, "channel": {
                "id": se.channel.id, "name": se.channel.name, "logo": se.channel.logo,
                "number": se.channel.number,
                "live": matches!(self.store.by_id.get(&se.channel.id), Some((Kind::Live, _))),
                "catchup_days": se.channel.catchup.as_ref().map_or(0, |c| c.days),
            }})
        });
        let notice = s.notice.as_ref().map(|n| {
            let mut v = json!({"key": n.key(), "text": t(lang, n.key())});
            match n {
                Notice::FetchFailed { source_id } => v["source_id"] = json!(source_id),
                Notice::ChannelNotFound { number } => v["number"] = json!(number),
                Notice::ConfigImported { sources } => v["sources"] = json!(sources),
                _ => {}
            }
            v
        });
        let st = &s.settings;
        json!({
            "screen": screen(s.screen),
            "return_screen": screen(s.return_screen),
            "onboarding": {"step": step, "title": t(lang, tk), "body": t(lang, bk),
                           "last": s.onboarding.is_last()},
            "sources": sources,
            "settings": {
                "language": lang.tag(), "light_mode": st.light_mode,
                "show_logos": st.show_logos, "show_preview": st.show_preview,
                "epg_shift_hours": st.epg_shift_hours,
                "buffer_ms": st.playback.effective_buffer_ms(),
                "audio_passthrough": st.playback.audio_passthrough,
                "sw_audio_decoder": st.playback.sw_audio_decoder,
                "onboarding_completed": st.onboarding_completed,
                "logos": st.logos_enabled(), "preview": st.preview_enabled(),
                "animations": st.animations_enabled(),
                "allowed_cleartext_hosts": st.allowed_cleartext_hosts,
            },
            "notice": notice,
            "entry": selectors::channel_entry_text(&s),
            "session": session,
            "sessions": s.sessions.len(),
            "last_channel": s.last_channel.as_ref().filter(|c| self.allowed_id(&c.id)).map(|c| c.id.clone()),
            "now_ms": s.now_ms,
            "counts": self.counts(),
            "has_pin": self.has_pin(),
            "unlocked": self.is_unlocked(),
            "versions_ready": self.versions_ready(),
        })
    }

    fn effect_json(&self, e: &Effect) -> Option<Value> {
        Some(match e {
            Effect::FetchSource { source } => json!({"type": "fetch_source", "source": source}),
            Effect::PersistSettings(s) => json!({"type": "persist_settings", "settings": s}),
            Effect::PersistSources(s) => json!({"type": "persist_sources", "sources": s}),
            Effect::PersistActiveProfile { profile_id } => {
                json!({"type": "persist_profile", "profile_id": profile_id})
            }
            Effect::Play { session, request } => json!({
                "type": "play", "session": session.0,
                "url": request.url, "headers": request.headers,
                "item_id": self.core.snapshot().sessions.items().iter().find(|s| s.id == *session).map(|s| s.channel.id.clone()),
                "access_ticket": self.access_revision,
            }),
            Effect::Stop { session } => json!({"type": "stop", "session": session.0}),
            // sem equivalente na web: pareamento por servidor local e parse já tratados aqui
            _ => return None,
        })
    }

    fn page_for_query(&self, query: &str, page: usize, size: usize) -> (usize, Vec<Channel>) {
        if query.trim().is_empty() && !self.active_child() && self.user.hidden_categories.is_empty() && self.user.source_selection.disabled.is_empty() && (self.unlocked || self.user.locked_categories.is_empty()) {
            let total = self.store.live.len();
            let a = page.saturating_mul(size).min(total);
            let b = a.saturating_add(size).min(total);
            return (total, self.store.live[a..b].to_vec());
        }
        let q = iptv_core::epg::fold(query);
        let all: Vec<&Channel> = self
            .store
            .live
            .iter()
            .enumerate()
            .filter(|(pos, c)| !self.locked(Kind::Live, *pos as u32) && (q.is_empty() || iptv_core::epg::fold(&c.name).contains(&q)))
            .map(|(_, c)| c)
            .collect();
        let a = (page * size).min(all.len());
        let b = (a + size).min(all.len());
        (all.len(), all[a..b].iter().map(|c| (*c).clone()).collect())
    }

    /// Aplica a ação ao núcleo e resolve internamente os efeitos que dependem do catálogo.
    fn run(&mut self, action: Action) -> Vec<Value> {
        let mut queue = vec![action];
        let mut out = Vec::new();
        let mut guard = 0;
        while let Some(a) = queue.pop() {
            guard += 1;
            if guard > 64 {
                break;
            }
            for e in self.core.dispatch(a) {
                match &e {
                    Effect::Play { session, .. } if !self.core.snapshot().sessions.items().iter()
                        .find(|s| s.id == *session)
                        .is_some_and(|s| self.can_access_resume(&s.channel.id, "")) => {
                        queue.push(Action::CloseSession(*session));
                    }
                    Effect::LoadPage {
                        seq,
                        query,
                        page,
                        page_size,
                        ..
                    } => {
                        let (total, channels) = self.page_for_query(query, *page, *page_size);
                        queue.push(Action::PageLoaded {
                            seq: *seq,
                            page: *page,
                            total,
                            channels,
                        });
                    }
                    Effect::ResolveChannel { number } => {
                        let channel = self
                            .store
                            .by_number
                            .get(number)
                            .filter(|p| !self.locked(Kind::Live, **p))
                            .map(|p| self.store.live[*p as usize].clone());
                        queue.push(Action::ChannelResolved {
                            number: *number,
                            channel,
                        });
                    }
                    other => {
                        if let Some(v) = self.effect_json(other) {
                            out.push(v);
                        }
                    }
                }
            }
        }
        out
    }

    fn step_channel(&mut self, delta: i64) -> Vec<Value> {
        let snap = self.core.snapshot();
        let Some(cur) = snap.sessions.active().map(|s| s.channel.id.clone()) else {
            return Vec::new();
        };
        let mut list: Vec<u32> = match &self.live_context {
            Some(c) => self.store.by_cat[0].get(c).cloned().unwrap_or_default(),
            None => (0..self.store.live.len() as u32).collect(),
        };
        list.retain(|p| !self.locked(Kind::Live, *p));
        let pos = list
            .iter()
            .position(|p| self.store.live[*p as usize].id == cur);
        let Some(i) = pos else { return Vec::new() };
        let n = list.len() as i64;
        let next = list[(i as i64 + delta).rem_euclid(n) as usize];
        let ch = self.store.live[next as usize].clone();
        self.run(Action::PlayChannel(ch))
    }

    fn parse_key(s: &str) -> Option<Key> {
        Some(match s {
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "ok" => Key::Ok,
            "back" => Key::Back,
            "ch_up" => Key::ChUp,
            "ch_down" => Key::ChDown,
            "last" => Key::LastChannel,
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                Key::Digit(d.as_bytes()[0] - b'0')
            }
            _ => return None,
        })
    }

    fn parse_screen(s: &str) -> Option<Screen> {
        Some(match s {
            "home" => Screen::Home,
            "live" => Screen::Live,
            "guide" => Screen::Guide,
            "movies" => Screen::Movies,
            "series" => Screen::Series,
            "search" => Screen::Search,
            "player" => Screen::Player,
            "settings" => Screen::Settings,
            _ => return None,
        })
    }

    /// Ponto de entrada de `dispatch(action_json) -> effects_json`.
    pub fn dispatch(&mut self, action_json: &str) -> Result<String, String> {
        let v: Value = serde_json::from_str(action_json).map_err(|e| format!("JSON: {e}"))?;
        let previous_screen = self.core.snapshot().screen;
        let ty = v["type"].as_str().ok_or("ação sem `type`")?.to_string();
        let need = |k: &str| {
            v[k].as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("campo `{k}` ausente em `{ty}`"))
        };
        let session_id = || -> Result<SessionId, String> {
            Ok(SessionId(
                v["session"].as_u64().ok_or("session ausente")? as u32
            ))
        };
        let mut extra: Vec<Value> = Vec::new();

        let action: Option<Action> = match ty.as_str() {
            "key" => {
                let name = need("key")?;
                let key = Self::parse_key(&name).ok_or("tecla desconhecida")?;
                if matches!(key, Key::LastChannel) && self.core.snapshot().last_channel.as_ref().is_some_and(|c| !self.allowed_id(&c.id)) {
                    return Ok("[]".into());
                }
                if matches!(key, Key::Ok) && selectors::channel_entry_text(&self.core.snapshot()).is_none() && selectors::focused_channel(&self.core.snapshot()).is_some_and(|c| !self.allowed_id(&c.id)) {
                    return Ok("[]".into());
                }
                let on_player = self.core.snapshot().screen == Screen::Player;
                if on_player && matches!(key, Key::ChUp | Key::ChDown) {
                    let d = if key == Key::ChUp { 1 } else { -1 };
                    extra = self.step_channel(d);
                    None
                } else {
                    Some(Action::Key(key))
                }
            }
            "navigate" => {
                let screen = Self::parse_screen(&need("screen")?).ok_or("tela desconhecida")?;
                if screen == Screen::Settings && !self.sensitive_allowed() { return Err("PIN necessário".into()); }
                Some(Action::Navigate(screen))
            }
            "add_source" => {
                if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
                let src: Source = serde_json::from_value(v["source"].clone())
                    .map_err(|e| format!("fonte inválida: {e}"))?;
                self.user.account_deletions.restored(account::DeletionKind::Source, &src.id);
                Some(Action::AddSource(src))
            }
            "remove_source" => {
                if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
                let id = need("id")?;
                self.record_source_deletion(&id);
                self.remove_source_items(&id);
                Some(Action::RemoveSource(id))
            }
            "refresh_source" => Some(Action::RefreshSource(need("id")?)),
            "set_search_query" => Some(Action::SetSearchQuery(need("query")?)),
            "next_page" => Some(Action::NextPage),
            "prev_page" => Some(Action::PrevPage),
            "play" | "play_item" => {
                let id = need("id")?;
                let ch = self.as_channel(&id).ok_or("item não reproduzível")?;
                Some(Action::PlayChannel(ch))
            }
            "close_session" => Some(Action::CloseSession(session_id()?)),
            "playback_failed" => Some(Action::PlaybackFailed {
                session: session_id()?,
            }),
            "set_light_mode" => Some(Action::SetLightMode(v["on"].as_bool().unwrap_or(false))),
            "set_language" => {
                let l = Lang::parse(&need("lang")?).ok_or("idioma desconhecido")?;
                Some(Action::SetLanguage(l))
            }
            "onboarding_next" => Some(Action::OnboardingNext),
            "onboarding_back" => Some(Action::OnboardingBack),
            "onboarding_skip" => Some(Action::OnboardingSkip),
            "tick" => Some(Action::Tick {
                now_ms: v["now_ms"].as_i64().unwrap_or(0),
            }),
            "settings_loaded" => {
                let s: Settings = serde_json::from_value(v["settings"].clone())
                    .map_err(|e| format!("configurações inválidas: {e}"))?;
                Some(Action::SettingsLoaded(Box::new(s)))
            }
            "sources_loaded" => {
                if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
                let s: Vec<Source> = serde_json::from_value(v["sources"].clone())
                    .map_err(|e| format!("fontes inválidas: {e}"))?;
                Some(Action::SourcesLoaded(s))
            }
            "source_fetch_failed" => Some(Action::SourceFetchFailed {
                source_id: need("source_id")?,
            }),
            "playlist_parsed" => Some(Action::PlaylistParsed {
                source_id: need("source_id")?,
                channels: v["channels"].as_u64().unwrap_or(0) as usize,
                warnings: v["warnings"].as_u64().unwrap_or(0) as usize,
            }),
            "set_settings" => {
                let mut cur = serde_json::to_value(&self.core.snapshot().settings)
                    .map_err(|e| e.to_string())?;
                if let Some(patch) = v["patch"].as_object() {
                    for (k, val) in patch {
                        match (k.as_str(), val.as_object()) {
                            ("playback", Some(p)) => {
                                for (pk, pv) in p {
                                    cur["playback"][pk] = pv.clone();
                                }
                            }
                            _ => cur[k] = val.clone(),
                        }
                    }
                }
                let s: Settings = serde_json::from_value(cur)
                    .map_err(|e| format!("configurações inválidas: {e}"))?;
                // liberar um servidor sem HTTPS mexe na proteção: os ajustes comuns seguem livres
                if s.allowed_cleartext_hosts != self.core.snapshot().settings.allowed_cleartext_hosts && !self.sensitive_allowed() {
                    return Err("PIN necessário".into());
                }
                extra.push(json!({"type": "persist_settings", "settings": s}));
                Some(Action::SettingsLoaded(Box::new(s)))
            }
            "import_config" => {
                if !self.sensitive_allowed() { return Err("PIN necessário".into()); }
                let cfg = import_json(&need("json")?).map_err(|e| e.to_string())?;
                for source in &cfg.sources {
                    self.user.account_deletions.restored(account::DeletionKind::Source, &source.id);
                }
                let applied = self.apply_imported_config(cfg, false)?;
                extra.extend(applied.effects);
                None
            }
            other => return Err(format!("ação desconhecida: {other}")),
        };
        let mut effects = match action {
            Some(a) => self.run(a),
            None => Vec::new(),
        };
        if self.core.snapshot().screen == Screen::Settings && !self.sensitive_allowed() {
            self.run(Action::Navigate(previous_screen));
            return Err("PIN necessário".into());
        }
        effects.extend(extra);
        serde_json::to_string(&effects).map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ Conta Tarsio (conhecimento zero)

    fn cat_kind_label(kind: iptv_core::model::CategoryKind) -> &'static str {
        match kind {
            iptv_core::model::CategoryKind::Live => "live",
            iptv_core::model::CategoryKind::Vod => "vod",
            iptv_core::model::CategoryKind::Series => "series",
        }
    }

    fn export_profile_favorites(&self, favs: &[String], keys: &HashMap<String, iptv_core::favorites::FavoriteKey>) -> Vec<account::DrawerProfileFavorite> {
        favs.iter()
            .map(|id| {
                if let Some(&(kind, pos)) = self.store.by_id.get(id) {
                    let (source_id, name) = match kind {
                        Kind::Live => self.store.live.get(pos as usize).map(|c| (c.source_id.clone(), Some(c.name.clone()))).unwrap_or_default(),
                        Kind::Vod => self.store.vod.get(pos as usize).map(|v| (v.source_id.clone(), Some(v.title.clone()))).unwrap_or_default(),
                        Kind::Series => self.store.series.get(pos as usize).map(|s| (s.source_id.clone(), Some(s.title.clone()))).unwrap_or_default(),
                    };
                    account::DrawerProfileFavorite {
                        source_id,
                        kind: kind.name().to_string(),
                        id: id.clone(),
                        name,
                    }
                } else if let Some(k) = keys.get(id) {
                    let name = match &k.identity {
                        iptv_core::favorites::FavoriteIdentity::NameGroup { name, .. } => Some(name.clone()),
                        iptv_core::favorites::FavoriteIdentity::Provider(_) => None,
                    };
                    account::DrawerProfileFavorite {
                        source_id: k.source_id.clone(),
                        kind: Self::cat_kind_label(k.kind).to_string(),
                        id: id.clone(),
                        name,
                    }
                } else {
                    account::DrawerProfileFavorite {
                        source_id: String::new(),
                        kind: String::new(),
                        id: id.clone(),
                        name: None,
                    }
                }
            })
            .collect()
    }

    pub(crate) fn export_drawer_profiles(&self) -> Vec<account::DrawerProfile> {
        let mut out = Vec::with_capacity(self.user.profiles.len());
        for p in &self.user.profiles {
            let is_active = p.id == self.user.active_profile;
            let (favs, keys): (&[String], &HashMap<String, iptv_core::favorites::FavoriteKey>) = if is_active {
                (&self.user.favorites, &self.user.favorite_keys)
            } else if let Some(pd) = self.user.profile_data.get(&p.id) {
                (&pd.favorites, &pd.favorite_keys)
            } else {
                continue_empty_favs_pair();
                (&[], &self.user.favorite_keys)
            };
            let _ = is_active;
            let ask_pin_on_open = self.user.profile_pins.get(&p.id).is_some_and(|pin| pin.ask_on_open);
            let favorites = if p.id == self.user.active_profile {
                self.export_profile_favorites(&self.user.favorites, &self.user.favorite_keys)
            } else if let Some(pd) = self.user.profile_data.get(&p.id) {
                self.export_profile_favorites(&pd.favorites, &pd.favorite_keys)
            } else {
                Vec::new()
            };
            let _ = (favs, keys);
            out.push(account::DrawerProfile {
                id: p.id.clone(),
                gid: p.gid.clone(),
                name: p.name.clone(),
                child: p.child,
                ask_pin_on_open,
                avatar: p.avatar.clone(),
                audio: p.audio,
                favorites,
                favorites_cleared: false,
            });
        }
        out
    }

    fn find_drawer_profile_index(&self, dp: &account::DrawerProfile) -> Option<usize> {
        let name = dp.name.trim();
        if let Some(gid) = dp.gid.as_deref() {
            let alias = self.user.account_deletions.alias_of(gid);
            if let Some(found) = self.user.profiles.iter().position(|p| p.gid.as_deref() == Some(gid) || alias == Some(&p.id)) {
                return Some(found);
            }
        }
        if !name.is_empty() {
            if let Some(found) = self.user.profiles.iter().position(|p| p.name.eq_ignore_ascii_case(name)) {
                return Some(found);
            }
        }
        // O id sozinho não casa: "default" é o principal de toda TV e números se repetem entre aparelhos.
        self.user.profiles.iter().position(|p| p.id == "default" && account::same_untouched_main(dp, &p.name))
    }

    fn deletion_views(&self) -> (Vec<(String, String)>, Vec<account::LocalProfileView>, String) {
        let sources = self.core.snapshot().sources.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        let profiles = self
            .user
            .profiles
            .iter()
            .map(|p| {
                let recordings = if p.id == self.user.active_profile {
                    Some(&self.user.recordings)
                } else {
                    self.user.profile_data.get(&p.id).map(|d| &d.recordings)
                };
                account::LocalProfileView {
                    id: p.id.clone(),
                    gid: p.gid.clone().unwrap_or_default(),
                    name: p.name.clone(),
                    child: p.child,
                    has_pin: self.user.profile_pins.contains_key(&p.id),
                    has_recordings: recordings.is_some_and(|r| r.iter().any(|x| !x.file_path.trim().is_empty())),
                }
            })
            .collect();
        let main = self
            .user
            .profiles
            .iter()
            .find(|p| p.id == "default")
            .or_else(|| self.user.profiles.first())
            .map_or_else(|| "default".to_string(), |p| p.id.clone());
        (sources, profiles, main)
    }

    /// Tira do que chegou o que foi apagado aqui (ou já está marcado e não existe aqui). Devolve se algo que
    /// a conta não sabe que foi apagado ficou de fora.
    fn drop_deleted_items(&self, ledger: &mut account::DeletionLedger, payload: &mut account::DrawerPayload) -> bool {
        ledger.reconcile(payload);
        let (sources, profiles, _) = self.deletion_views();
        let marks = payload.deletions.clone();
        let mut unknown = false;
        payload.config.sources.retain(|s| {
            let local = ledger.blocks_source(&s.id);
            unknown |= local;
            !local && (!marks.iter().any(|m| m.matches_source(&s.id)) || sources.iter().any(|(id, _)| *id == s.id))
        });
        payload.profiles.retain(|p| {
            let local = ledger.blocks_profile(p);
            unknown |= local;
            let here = profiles.iter().any(|v| ledger.is_local_profile(v, p));
            !local && (!marks.iter().any(|m| m.matches_profile(p)) || here)
        });
        unknown
    }

    pub fn account_deletions_published(&mut self) {
        self.user.account_deletions.mark_published();
    }

    fn apply_drawer_profiles(&mut self, incoming: &[account::DrawerProfile]) {
        if incoming.is_empty() {
            return;
        }
        self.ensure_profiles();
        let providers: HashSet<String> = self
            .core
            .snapshot()
            .sources
            .iter()
            .filter(|s| s.kind == SourceKind::Xtream)
            .map(|s| s.id.clone())
            .collect();

        for dp in incoming {
            let name = dp.name.trim();
            if name.is_empty() {
                continue;
            }
            let target_id = self
                .find_drawer_profile_index(dp)
                .map(|i| self.user.profiles[i].id.clone());

            let pid = if let Some(id) = target_id {
                if let Some(p) = self.user.profiles.iter_mut().find(|p| p.id == id) {
                    if let Some(incoming) = dp.gid.as_deref() {
                        let local = p.gid.clone().unwrap_or_else(|| incoming.to_string());
                        p.gid = Some(self.user.account_deletions.unify_gid(&id, &local, incoming));
                    }
                    // Sincronização é monotônica: só restringe (adulto -> infantil), nunca libera.
                    if dp.child {
                        p.child = true;
                    }
                    if let Some(av) = &dp.avatar {
                        if av.valid() {
                            p.avatar = Some(av.clone());
                        }
                    }
                    if !self.user.profile_pins.contains_key(&id) || id == self.user.active_profile {
                        // ausente (o painel não envia) mantém o áudio do aparelho
                        if let Some(audio) = dp.audio {
                            p.audio = (!audio.is_neutral()).then_some(audio);
                        }
                    }
                }
                self.user.account_deletions.alias(dp.id.trim(), &id);
                id
            } else {
                let mut new_id = if dp.id.trim().is_empty() {
                    format!("p_{}", self.user.profiles.len() + 1)
                } else {
                    dp.id.trim().to_string()
                };
                if self.user.profiles.iter().any(|p| p.id == new_id) {
                    new_id = format!("p_{}_{}", new_id, self.user.profiles.len() + 1);
                }
                let avatar = dp
                    .avatar
                    .as_ref()
                    .filter(|a| a.valid())
                    .cloned()
                    .unwrap_or_else(iptv_core::avatar::Avatar::default_profile);
                self.user.profiles.push(Profile {
                    id: new_id.clone(),
                    gid: Some(dp.gid.clone().unwrap_or_else(account::generate_drawer_id)),
                    name: name.to_string(),
                    child: dp.child,
                    allowed: Vec::new(),
                    avatar: Some(avatar),
                    audio: dp.audio.filter(|a| !a.is_neutral()),
                    // Perfil vindo de gaveta nasce sem aceite do aviso de gravação.
                    recording: None,
                });
                self.user.account_deletions.alias(dp.id.trim(), &new_id);
                new_id
            };

            // vazio sem a marca é "sem informação": os favoritos do aparelho ficam
            if dp.favorites.is_empty() && !dp.favorites_cleared {
                continue;
            }
            let next_favs: Vec<String> = dp
                .favorites
                .iter()
                .map(|f| f.id.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let mut next_keys = HashMap::new();
            for fav_id in &next_favs {
                if let Some(k) = Self::favorite_key_for(&self.store, fav_id, &providers) {
                    next_keys.insert(fav_id.clone(), k);
                }
            }
            if pid == self.user.active_profile {
                self.user.favorites = next_favs;
                self.user.favorite_keys = next_keys;
            } else {
                let pd = self.user.profile_data.entry(pid).or_default();
                pd.favorites = next_favs;
                pd.favorite_keys = next_keys;
            }
        }
        self.recommendation_revision += 1;
    }

    pub fn account_password_strength(&self, password: &str, username: &str) -> String {
        let u = (!username.trim().is_empty()).then_some(username);
        serde_json::to_string(&account::evaluate_password(password, u)).unwrap_or_default()
    }

    pub fn account_normalize_username(&self, username: &str) -> Result<String, String> {
        account::normalize_username(username).map_err(|e| e.to_string())
    }

    pub fn account_derive_auth(&self, username: &str, password: &str) -> Result<String, String> {
        let auth = account::derive_account_keys(username, password).map_err(|e| e.to_string())?;
        Ok(json!({
            "account_id": auth.account_id,
            "write_token": &*auth.write_token,
        })
        .to_string())
    }

    pub fn account_derive_recovery(&self, code: &str) -> Result<String, String> {
        let rec = account::derive_recovery_keys(code).map_err(|e| e.to_string())?;
        Ok(json!({
            "recovery_id": rec.recovery_id,
            "recovery_token": &*rec.write_token,
            "formatted_code": rec.formatted_code,
        })
        .to_string())
    }

    pub fn account_generate_drawer_id(&self) -> String {
        account::generate_drawer_id()
    }

    pub fn account_create_bundle(
        &self,
        username: &str,
        password: &str,
        device_id: &str,
        device_name: &str,
        now_secs: i64,
    ) -> Result<String, String> {
        account::require_strong_password(password, Some(username)).map_err(|e| e.to_string())?;
        let auth = account::derive_account_keys(username, password).map_err(|e| e.to_string())?;
        let recovery_code = account::generate_recovery_code();
        let rec = account::derive_recovery_keys(&recovery_code).map_err(|e| e.to_string())?;
        let dek = account::generate_dek();

        let did = if device_id.trim().is_empty() {
            String::new()
        } else {
            device_id.trim().to_string()
        };
        let dname = device_name.trim().to_string();
        let devices = if !did.is_empty() && !dname.is_empty() {
            vec![account::AccountDevice {
                id: did.clone(),
                name: dname.clone(),
                created_at: now_secs,
                last_sync_at: now_secs,
            }]
        } else {
            Vec::new()
        };
        let index = account::AccountIndex { v: 1, devices };
        let envelope = account::create_account_envelope(&auth, &rec, &dek, &index).map_err(|e| e.to_string())?;
        let dek_b64 = account::encode_dek_b64(&dek);
        Ok(json!({
            "account_id": auth.account_id,
            "write_token": &*auth.write_token,
            "recovery_code": recovery_code,
            "recovery_id": rec.recovery_id,
            "recovery_token": &*rec.write_token,
            "envelope": envelope,
            "index": index,
            "dek_b64": &*dek_b64,
        })
        .to_string())
    }

    pub fn account_unlock_password(
        &self,
        username: &str,
        password: &str,
        envelope_json: &str,
    ) -> Result<String, String> {
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| format!("envelope inválido: {e}"))?;
        let auth = account::derive_account_keys(username, password).map_err(|e| e.to_string())?;
        let (dek, index) = account::open_envelope_with_password(&auth, &env).map_err(|e| e.to_string())?;
        let dek_b64 = account::encode_dek_b64(&dek);
        Ok(json!({
            "account_id": auth.account_id,
            "write_token": &*auth.write_token,
            "dek_b64": &*dek_b64,
            "index": index,
            "envelope": env,
        })
        .to_string())
    }

    pub fn account_unlock_recovery(&self, code: &str, envelope_json: &str) -> Result<String, String> {
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| format!("envelope inválido: {e}"))?;
        let rec = account::derive_recovery_keys(code).map_err(|e| e.to_string())?;
        let (dek, index) = account::open_envelope_with_recovery(&rec, &env).map_err(|e| e.to_string())?;
        let dek_b64 = account::encode_dek_b64(&dek);
        Ok(json!({
            "recovery_id": rec.recovery_id,
            "recovery_token": &*rec.write_token,
            "formatted_code": rec.formatted_code,
            "dek_b64": &*dek_b64,
            "index": index,
            "envelope": env,
        })
        .to_string())
    }

    pub fn account_rewrap_password(
        &self,
        envelope_json: &str,
        dek_b64: &str,
        new_username: &str,
        new_password: &str,
    ) -> Result<String, String> {
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| format!("envelope inválido: {e}"))?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        account::require_strong_password(new_password, Some(new_username)).map_err(|e| e.to_string())?;
        let new_auth = account::derive_account_keys(new_username, new_password).map_err(|e| e.to_string())?;
        let next_env = account::rewrap_envelope_password(&env, &dek, &new_auth).map_err(|e| e.to_string())?;
        Ok(json!({
            "new_account_id": new_auth.account_id,
            "new_write_token": &*new_auth.write_token,
            "envelope": next_env,
        })
        .to_string())
    }

    pub fn account_seal_index(&self, envelope_json: &str, dek_b64: &str, index_json: &str) -> Result<String, String> {
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| format!("envelope inválido: {e}"))?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let index: account::AccountIndex = serde_json::from_str(index_json).map_err(|e| format!("índice inválido: {e}"))?;
        let next_env = account::update_envelope_index(&env, &dek, &index).map_err(|e| e.to_string())?;
        serde_json::to_string(&next_env).map_err(|e| e.to_string())
    }

    pub fn account_rotate_recovery(&self, envelope_json: &str, dek_b64: &str) -> Result<String, String> {
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| format!("envelope inválido: {e}"))?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let recovery_code = account::generate_recovery_code();
        let rec = account::derive_recovery_keys(&recovery_code).map_err(|e| e.to_string())?;
        let next_env = account::rewrap_envelope_recovery(&env, &dek, &rec).map_err(|e| e.to_string())?;
        Ok(json!({
            "recovery_code": recovery_code,
            "new_recovery_id": rec.recovery_id,
            "new_recovery_token": &*rec.write_token,
            "envelope": next_env,
        })
        .to_string())
    }

    pub fn account_seal_drawer(&self, dek_b64: &str, drawer_id: &str, payload_json: &str) -> Result<String, String> {
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let payload: account::DrawerPayload = serde_json::from_str(payload_json).map_err(|e| format!("gaveta inválida: {e}"))?;
        account::seal_drawer_base64(&dek, drawer_id, &payload).map_err(|e| e.to_string())
    }

    pub fn account_open_drawer(&self, dek_b64: &str, drawer_id: &str, blob_b64: &str) -> Result<String, String> {
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let payload = account::open_drawer_base64(&dek, drawer_id, blob_b64).map_err(|e| e.to_string())?;
        serde_json::to_string(&payload).map_err(|e| e.to_string())
    }

    pub fn account_transfer_drawer(
        &self,
        target_json: &str,
        source_json: &str,
        scope_json: &str,
        now_secs: i64,
    ) -> Result<String, String> {
        let target: account::DrawerPayload = serde_json::from_str(target_json).map_err(|e| format!("destino inválido: {e}"))?;
        let source: account::DrawerPayload = serde_json::from_str(source_json).map_err(|e| format!("origem inválida: {e}"))?;
        let scope: account::TransferScope = serde_json::from_str(scope_json).map_err(|e| format!("escopo inválido: {e}"))?;
        let next = account::transfer_drawer(&target, &source, &scope, now_secs);
        serde_json::to_string(&next).map_err(|e| e.to_string())
    }

    pub fn account_send_source_to_drawer(
        &self,
        target_json: &str,
        source_export_json: &str,
        now_secs: i64,
    ) -> Result<String, String> {
        let target: account::DrawerPayload = serde_json::from_str(target_json).map_err(|e| format!("destino inválido: {e}"))?;
        let src: iptv_core::config_export::ExportedSource = serde_json::from_str(source_export_json).map_err(|e| format!("fonte inválida: {e}"))?;
        let next = account::send_source_to_drawer(&target, src, now_secs);
        serde_json::to_string(&next).map_err(|e| e.to_string())
    }

    pub fn account_resolve_conflict(
        &self,
        local_clock: u64,
        local_dirty: bool,
        remote_version: u64,
        remote_clock: u64,
        last_synced_version: u64,
    ) -> String {
        match account::resolve_drawer_conflict(local_clock, local_dirty, remote_version, remote_clock, last_synced_version) {
            account::ConflictResolution::InSync => "in_sync",
            account::ConflictResolution::PushLocal => "push_local",
            account::ConflictResolution::RemoteChangedNeedsConfirmation => "remote_changed_needs_confirmation",
            account::ConflictResolution::RemoteWinsLocalDiscarded => "remote_wins_local_discarded",
        }
        .to_string()
    }

    fn export_tv_drawer_payload(
        &mut self,
        device_id: &str,
        device_name: &str,
        logical_clock: u64,
        updated_at: i64,
        player_prefs_json: &str,
        secrets_json: &str,
    ) -> Result<account::DrawerPayload, String> {
        let secrets: HashMap<String, String> = if secrets_json.trim().is_empty() {
            HashMap::new()
        } else {
            serde_json::from_str(secrets_json).map_err(|e| format!("segredos inválidos: {e}"))?
        };
        let player_prefs: Option<Value> = if player_prefs_json.trim().is_empty() {
            None
        } else {
            Some(serde_json::from_str(player_prefs_json).map_err(|e| format!("preferências inválidas: {e}"))?)
        };
        self.ensure_profiles();
        let snap = self.core.snapshot();
        let audio = self
            .user
            .profiles
            .iter()
            .filter_map(|p| p.audio.filter(|a| !a.is_neutral()).map(|a| (p.name.clone(), a)));
        let config = ConfigExport::new_with_secrets(&snap.sources, snap.settings.to_preferences(), |s| {
            s.secret_ref
                .as_deref()
                .and_then(|k| secrets.get(k).cloned())
                .or_else(|| secrets.get(&format!("src:{}", s.id)).cloned())
        })
        .with_audio(audio)
        .with_player_prefs(player_prefs);
        let profiles = self.export_drawer_profiles();
        let (sources, views, main) = self.deletion_views();
        let deletions = self.user.account_deletions.export(
            &account::DeletionContext { sources: &sources, profiles: &views, active_profile: &self.user.active_profile, main_profile: &main },
            updated_at,
        );
        Ok(account::DrawerPayload {
            v: 1,
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            logical_clock,
            updated_at,
            config,
            profiles,
            deletions,
        })
    }

    pub fn account_tv_create(
        &mut self,
        username: &str,
        password: &str,
        device_name: &str,
        now_secs: i64,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let clean_name = device_name.trim();
        if clean_name.is_empty() {
            return Err("nome do aparelho obrigatório".into());
        }
        let device_id = account::generate_drawer_id();
        self.account_create_bundle(username, password, &device_id, clean_name, now_secs)
            .map(|raw| {
                let mut v: Value = serde_json::from_str(&raw).unwrap_or_default();
                v["device_id"] = Value::String(device_id);
                v["device_name"] = Value::String(clean_name.to_string());
                v.to_string()
            })
    }

    pub fn account_tv_unlock(
        &mut self,
        username: &str,
        password: &str,
        envelope_json: &str,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        self.account_unlock_password(username, password, envelope_json)
    }

    pub fn account_tv_unlock_recovery(
        &mut self,
        code: &str,
        envelope_json: &str,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        self.account_unlock_recovery(code, envelope_json)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn account_tv_seal_drawer(
        &mut self,
        dek_b64: &str,
        drawer_id: &str,
        device_name: &str,
        logical_clock: u64,
        updated_at: i64,
        player_prefs_json: &str,
        secrets_json: &str,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let payload = self.export_tv_drawer_payload(drawer_id, device_name, logical_clock, updated_at, player_prefs_json, secrets_json)?;
        let blob_b64 = account::seal_drawer_base64(&dek, drawer_id, &payload).map_err(|e| e.to_string())?;
        Ok(json!({
            "blob_b64": blob_b64,
            "payload": payload,
        })
        .to_string())
    }

    pub fn account_tv_preview_drawer(
        &mut self,
        dek_b64: &str,
        drawer_id: &str,
        blob_b64: &str,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let mut payload = account::open_drawer_base64(&dek, drawer_id, blob_b64).map_err(|e| e.to_string())?;
        self.ensure_profiles();
        let mut ledger = self.user.account_deletions.clone();
        self.drop_deleted_items(&mut ledger, &mut payload);
        let (sources, views, main) = self.deletion_views();
        let deletions = ledger.plan(
            &payload.deletions,
            payload.updated_at,
            &account::DeletionContext { sources: &sources, profiles: &views, active_profile: &self.user.active_profile, main_profile: &main },
        );
        let cur_sources: HashSet<String> = self.core.snapshot().sources.iter().map(|s| s.id.clone()).collect();
        let added = payload.config.sources.iter().filter(|s| s.kind != SourceKind::M3uFile && !cur_sources.contains(&s.id)).count();
        let updated = payload.config.sources.iter().filter(|s| s.kind != SourceKind::M3uFile && cur_sources.contains(&s.id)).count();
        let fav_count: usize = payload.profiles.iter().map(|p| p.favorites.len()).sum();
        let mut child_restrictions_added: Vec<String> = Vec::new();
        let mut child_unlock_ignored: Vec<String> = Vec::new();
        let mut pin_profiles_unchanged: Vec<String> = Vec::new();
        for dp in &payload.profiles {
            let name = dp.name.trim();
            if name.is_empty() {
                continue;
            }
            if let Some(existing) = self.find_drawer_profile_index(dp).map(|i| &self.user.profiles[i]) {
                if dp.child && !existing.child {
                    child_restrictions_added.push(existing.name.clone());
                } else if !dp.child && existing.child {
                    child_unlock_ignored.push(existing.name.clone());
                }
                if self.user.profile_pins.contains_key(&existing.id) {
                    pin_profiles_unchanged.push(existing.name.clone());
                }
            } else if dp.child {
                child_restrictions_added.push(name.to_string());
            }
        }
        Ok(json!({
            "payload": payload,
            "summary": {
                "device_id": payload.device_id,
                "device_name": payload.device_name,
                "logical_clock": payload.logical_clock,
                "updated_at": payload.updated_at,
                "sources_count": payload.config.sources.iter().filter(|s| s.kind != SourceKind::M3uFile).count(),
                "sources_added": added,
                "sources_updated": updated,
                "profiles_count": payload.profiles.len(),
                "favorites_count": fav_count,
                "child_restrictions_added": child_restrictions_added,
                "child_unlock_ignored": child_unlock_ignored,
                "pin_profiles_unchanged": pin_profiles_unchanged,
                "deletions": deletions,
            }
        })
        .to_string())
    }

    pub fn account_tv_apply_drawer(
        &mut self,
        dek_b64: &str,
        drawer_id: &str,
        blob_b64: &str,
        pin: &str,
        decision: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let mut payload = account::open_drawer_base64(&dek, drawer_id, blob_b64).map_err(|e| e.to_string())?;
        self.ensure_profiles();
        let mut ledger = self.user.account_deletions.clone();
        let mut publish = self.drop_deleted_items(&mut ledger, &mut payload);
        // O plano é o da tela (antes de importar) e só o que foi mostrado é apagado.
        let (sources, views, main) = self.deletion_views();
        let active = self.user.active_profile.clone();
        let (delete, settled) = ledger.settle(
            &payload.deletions,
            payload.updated_at,
            &account::DeletionContext { sources: &sources, profiles: &views, active_profile: &active, main_profile: &main },
            &account::DeletionRequest::parse(decision),
            pin_time(),
        );
        publish |= settled;
        for item in &delete {
            match item.kind {
                account::DeletionKind::Source => payload.config.sources.retain(|s| s.id != item.id),
                account::DeletionKind::Profile => {
                    let gone = views.iter().find(|v| v.id == item.id);
                    payload.profiles.retain(|p| !gone.is_some_and(|v| ledger.is_local_profile(v, p)));
                }
            }
        }
        let applied = self.apply_imported_config(payload.config, true)?;
        // só agora a resposta vale: se a importação falhar, a pergunta volta
        self.user.account_deletions = ledger;
        self.apply_drawer_profiles(&payload.profiles);
        let mut effects = applied.effects;
        let (mut deleted_sources, mut deleted_profiles) = (Vec::new(), Vec::new());
        for item in delete {
            match item.kind {
                account::DeletionKind::Source => {
                    self.record_source_deletion(&item.id);
                    self.remove_source_items(&item.id);
                    effects.extend(self.run(Action::RemoveSource(item.id.clone())));
                    deleted_sources.push(item.id);
                }
                account::DeletionKind::Profile => {
                    self.keep_recordings(&item.id, &main);
                    self.purge_profile(&item.id);
                    deleted_profiles.push(item.id);
                }
            }
        }
        Ok(json!({
            "effects": effects,
            "publish": publish,
            "deleted_sources": deleted_sources,
            "deleted_profiles": deleted_profiles,
            "secrets": applied.secrets,
            "player_prefs": applied.player_prefs,
            "logical_clock": payload.logical_clock,
            "updated_at": payload.updated_at,
            "device_name": payload.device_name,
        })
        .to_string())
    }

    pub fn account_tv_rewrap_password(
        &mut self,
        envelope_json: &str,
        dek_b64: &str,
        new_username: &str,
        new_password: &str,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        self.account_rewrap_password(envelope_json, dek_b64, new_username, new_password)
    }

    pub fn account_tv_rotate_recovery(
        &mut self,
        envelope_json: &str,
        dek_b64: &str,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        self.account_rotate_recovery(envelope_json, dek_b64)
    }

    pub fn account_tv_bind_device(
        &mut self,
        envelope_json: &str,
        dek_b64: &str,
        device_id: &str,
        device_name: &str,
        now_secs: i64,
        pin: &str,
    ) -> Result<String, String> {
        self.authorize_main_profile_pin(pin)?;
        let env: account::AccountEnvelope = serde_json::from_str(envelope_json).map_err(|e| format!("envelope inválido: {e}"))?;
        let dek = account::decode_dek_b64(dek_b64).map_err(|e| e.to_string())?;
        let mut index = account::open_index(&dek, &env.index).map_err(|e| e.to_string())?;
        let clean_name = device_name.trim();
        if clean_name.is_empty() {
            return Err("nome do aparelho obrigatório".into());
        }
        let effective_id = if device_id.trim().is_empty() {
            account::generate_drawer_id()
        } else {
            device_id.trim().to_string()
        };
        if let Some(d) = index.devices.iter_mut().find(|d| d.id == effective_id) {
            d.name = clean_name.to_string();
            // zero: só escolhendo o aparelho, a TV ainda não aplicou o conteúdo dele
            if now_secs > 0 {
                d.last_sync_at = now_secs;
            }
        } else {
            index.devices.push(account::AccountDevice {
                id: effective_id.clone(),
                name: clean_name.to_string(),
                created_at: now_secs,
                last_sync_at: now_secs,
            });
        }
        let next_env = account::update_envelope_index(&env, &dek, &index).map_err(|e| e.to_string())?;
        Ok(json!({
            "envelope": next_env,
            "index": index,
            "device_id": effective_id,
            "device_name": clean_name,
        })
        .to_string())
    }
}

#[inline]
fn continue_empty_favs_pair() {}
