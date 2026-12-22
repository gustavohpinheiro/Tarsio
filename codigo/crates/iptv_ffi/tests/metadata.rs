// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use iptv_ffi::{Engine, MediaKind, SecretStore, UiAction};

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);

impl SecretStore for Vault {
    fn set(&self, key: String, secret: String) -> bool {
        self.0.lock().unwrap().insert(key, secret);
        true
    }
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn delete(&self, key: String) -> bool {
        self.0.lock().unwrap().remove(&key);
        true
    }
}

fn serve(handler: impl Fn(&str) -> String + Send + 'static) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    thread::spawn(move || {
        for req in server.incoming_requests() {
            let body = handler(req.url());
            let _ = req.respond(tiny_http::Response::from_string(body));
        }
    });
    base
}

#[test]
fn chave_embutida_prioridade_e_metadados_xtream_via_uniffi() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(
        dir.path().to_string_lossy().into_owned(),
        Arc::new(Vault::default()),
        "Tarsio/test".into(),
    )
    .unwrap();
    e.dispatch(UiAction::OnboardingSkip);

    // A chave embutida NAO libera a varredura em massa pela capa (`has_key` reflete somente a chave do usuario)
    assert!(!e.tmdb_status().has_key);
    e.tmdb_set_embedded_key("embedded-key-only".into());
    assert!(!e.tmdb_status().has_key);
    e.tmdb_set_key("user-override-key".into());
    assert!(e.tmdb_status().has_key);
    e.tmdb_set_key("".into());
    assert!(!e.tmdb_status().has_key);
    e.tmdb_set_embedded_key("".into());
    assert!(!e.tmdb_status().has_key);

    // Sem chave TMDb: Xtream get_vod_info ainda preenche metadados ricos completos e fica em cache
    let base = serve(|url| {
        if url.contains("action=get_vod_categories") {
            serde_json::json!([{ "category_id": "1", "category_name": "Geral" }]).to_string()
        } else if url.contains("action=get_vod_streams") {
            serde_json::json!([
                { "stream_id": 42, "name": "Filme FFI (2024)", "category_id": "1", "stream_icon": "http://127.0.0.1:9/p.jpg" }
            ])
            .to_string()
        } else if url.contains("action=get_vod_info") {
            serde_json::json!({
                "info": {
                    "movie_image": "http://127.0.0.1:9/p_big.jpg",
                    "plot": "Sinopse rica do Xtream via FFI",
                    "genre": "Drama, Suspense",
                    "director": "Sofia Diretora",
                    "cast": "Pedro Ator, Clara Atriz",
                    "duration_secs": 5400,
                    "releasedate": "2024-08-15",
                    "rating": "8.2",
                    "youtube_trailer": "xvFZjo5PgG0"
                }
            })
            .to_string()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });

    let src = e
        .add_source_xtream(
            "Provedor".into(),
            base,
            "user".into(),
            "pass".into(),
            None,
            None,
        )
        .unwrap();
    assert!(e.wait_idle(20_000));

    let page = e.items_page(MediaKind::Movie, None, None, 10).unwrap();
    assert_eq!(page.total, 1);
    let vod_id = page.items[0].id.clone();

    let vod = e.vod_info(src.clone(), vod_id.clone()).unwrap().unwrap();
    assert_eq!(vod.year, Some(2024));

    let det = e
        .media_details(MediaKind::Movie, src.clone(), vod_id.clone(), "pt-BR".into())
        .unwrap()
        .expect("metadados persistidos no SQLite pelo Xtream");
    assert_eq!(det.genres, vec!["Drama", "Suspense"]);
    assert_eq!(det.directors, vec!["Sofia Diretora"]);
    assert_eq!(det.cast.len(), 2);
    assert_eq!(det.trailer_youtube_key.as_deref(), Some("xvFZjo5PgG0"));

    // Item inexistente retorna None sem falha
    assert!(e
        .media_details(MediaKind::Movie, src.clone(), "9999".into(), "pt-BR".into())
        .unwrap()
        .is_none());
    assert!(e
        .season_details(src.clone(), "9999".into(), 1, "pt-BR".into())
        .unwrap()
        .is_none());

    let actor_credits = serde_json::json!({"cast": [{"media_type":"movie", "id":99, "title":"Filme FFI", "release_date":"2024-08-15"}]}).to_string();
    assert_eq!(e.actor_credits_match(actor_credits.clone()).unwrap().len(), 1);

    // Perfil infantil: sinaliza child em snapshot/profiles, omite trailerYoutubeKey e bloqueia itens fora da lista branca
    e.set_pin("1234".into()).unwrap();
    let kid = e.add_profile("Criança".into()).unwrap();
    e.set_child_policy(
        kid,
        iptv_ffi::ChildProfilePolicy {
            child: true,
            allowed: vec![iptv_ffi::ChildCategoryGrant {
                source_id: src.clone(),
                kind: MediaKind::Movie,
                category_id: "1".into(),
            }],
        },
        "1234".into(),
    )
    .unwrap();
    let profiles = e.profiles().unwrap();
    assert!(!profiles.iter().find(|p| p.id == 1).unwrap().child);
    assert!(profiles.iter().find(|p| p.id == kid).unwrap().child);

    e.select_profile(kid).unwrap();
    assert!(e.snapshot().child);
    assert_eq!(e.actor_credits_match(actor_credits.clone()).unwrap().len(), 1);
    let kid_det = e
        .media_details(MediaKind::Movie, src.clone(), vod_id.clone(), "pt-BR".into())
        .unwrap()
        .expect("categoria liberada deve retornar detalhes");
    assert_eq!(kid_det.trailer_youtube_key, None);

    // Removendo da lista branca: media_details passa a retornar None
    e.set_child_policy(
        kid,
        iptv_ffi::ChildProfilePolicy {
            child: true,
            allowed: vec![],
        },
        "1234".into(),
    )
    .unwrap();
    assert!(e.actor_credits_match(actor_credits).unwrap().is_empty());
    assert!(e
        .media_details(MediaKind::Movie, src, vod_id, "pt-BR".into())
        .unwrap()
        .is_none());
}

#[test]
fn formato_e_conexoes_xtream_pela_ffi() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    e.dispatch(UiAction::OnboardingSkip);
    let base = serve(|url| {
        if url.contains("action=get_live_streams") {
            r#"[{"stream_id":42,"name":"Canal Teste"}]"#.into()
        } else if url.contains("action=") {
            "[]".into()
        } else {
            r#"{"user_info":{"auth":1,"active_cons":"1","max_connections":"2"}}"#.into()
        }
    });
    let src = e.add_source_xtream("Provedor".into(), base, "usuario".into(), "p@ss".into(), None, None).unwrap();
    assert!(e.wait_idle(20_000));
    let channel = e.items_page(MediaKind::Live, None, None, 10).unwrap().items.remove(0);
    let info = e.playback_live_format(src.clone(), channel.id, "hls".into()).unwrap();
    assert!(info.url.ends_with(".m3u8"));
    assert!(info.url.contains("p%40ss"));
    let counts = e.xtream_connections(src).unwrap().unwrap();
    assert_eq!((counts.active, counts.maximum), (1, 2));
    assert_eq!(e.preferred_live_format(Some("hls".into()), Some("ts".into())), "ts");
    assert_eq!(e.playback_diagnostic("http 403".into(), true, false, Some(403)), "forbidden");
    assert_eq!(e.playback_diagnostic("network".into(), false, true, None), "offline");
}
