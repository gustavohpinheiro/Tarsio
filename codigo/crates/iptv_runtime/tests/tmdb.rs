// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Confirmação pela capa de ponta a ponta: TMDb falso (busca, detalhes, 401, 429), bases do IMDb
//! falsas só com `title.ratings`, catálogo no SQLite e a troca da nota errada pela certa.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use iptv_core::model::{Category, CategoryKind, Source, SourceKind, Vod};
use iptv_core::secrets::MemorySecretStore;
use iptv_net::NetConfig;
use iptv_ratings::{Kind, RatingRecord};
use iptv_runtime::ratings::SETTING_BASE;
use iptv_runtime::tmdb::SETTING_API_BASE;
use iptv_runtime::Runtime;
use iptv_store::Catalog;

fn gz(text: &str) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

const RATINGS: &str =
    "tconst\taverageRating\tnumVotes\ntt0000002\t5.0\t100\ntt9843402\t7.1\t900\ntt5035240\t6.4\t120\n";

struct Fake {
    base: String,
    tmdb_hits: Arc<AtomicUsize>,
}

/// Um servidor que faz de TMDb (`/3/...`) e de espelho do IMDb (`/title.ratings.tsv.gz`).
fn serve(first_429: bool) -> Fake {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let url = req.url().to_string();
            if url.starts_with("/title.ratings") {
                let _ = req.respond(tiny_http::Response::from_data(gz(RATINGS)));
                continue;
            }
            let n = h.fetch_add(1, Ordering::SeqCst);
            if !url.contains("api_key=boa") {
                let _ = req.respond(tiny_http::Response::from_string("{}").with_status_code(401));
                continue;
            }
            if first_429 && n == 0 {
                let r = tiny_http::Response::from_string("{}")
                    .with_status_code(429)
                    .with_header(tiny_http::Header::from_bytes("Retry-After", "1").unwrap());
                let _ = req.respond(r);
                continue;
            }
            let body = if url.starts_with("/3/search/multi?") {
                r#"{"results":[{"media_type":"person","name":"Ana","profile_path":"/ana.jpg"},{"title":"Inválido","poster_path":"//evil/x"}]}"#.to_string()
            } else if url.starts_with("/3/configuration") {
                "{}".to_string()
            } else if url.starts_with("/3/search/movie?query=Ch%C3%A3o") {
                r#"{"results":[{"id":1,"poster_path":"/outro.jpg"},{"id":2,"poster_path":"/chao.jpg"}]}"#
                    .to_string()
            } else if url.starts_with("/3/search/movie?query=O%20Espelho") {
                r#"{"results":[{"id":3,"poster_path":"/a.jpg"},{"id":4,"poster_path":"/b.jpg"}]}"#
                    .to_string()
            } else if url.starts_with("/3/movie/2?") {
                r#"{"id":2,"title":"Chão","imdb_id":"tt9843402"}"#.to_string()
            } else if url.starts_with("/3/movie/3?") {
                r#"{"id":3,"images":{"posters":[{"file_path":"/a.jpg"}]},"imdb_id":"tt0000009"}"#
                    .to_string()
            } else if url.starts_with("/3/movie/4?") {
                r#"{"id":4,"images":{"posters":[{"file_path":"/b.jpg"},{"file_path":"/espelho.jpg"}]},
                    "external_ids":{"imdb_id":"tt5035240"}}"#
                    .to_string()
            } else {
                "{}".to_string()
            };
            let _ = req.respond(tiny_http::Response::from_string(body));
        }
    });
    Fake {
        base,
        tmdb_hits: hits,
    }
}

fn vod(id: &str, title: &str, cover: &str) -> Vod {
    Vod {
        id: id.into(),
        source_id: "s".into(),
        title: title.into(),
        cover: Some(cover.into()),
        plot: None,
        year: None,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: Some("d".into()),
        url: format!("http://exemplo.invalid/{id}.mp4"),
    }
}

fn open(dir: &std::path::Path, f: &Fake) -> Runtime {
    let rt = Runtime::open(
        &Runtime::db_path_in(dir),
        Arc::new(MemorySecretStore::new()),
        NetConfig::default(),
    )
    .unwrap();
    rt.write(|st| {
        st.add_source(&Source {
            id: "s".into(),
            name: "S".into(),
            kind: SourceKind::Xtream,
            url: "http://exemplo.invalid".into(),
            username: None,
            secret_ref: None,
            user_agent: None,
            refresh_hours: None,
        })
        .unwrap();
        st.refresh_source(
            "s",
            &Catalog {
                categories: vec![Category {
                    id: "d".into(),
                    name: "FILMES | DRAMA".into(),
                    kind: CategoryKind::Vod,
                    order: 0,
                    hidden: false,
                    locked: false,
                }],
                vod: vec![
                    vod("1", "Chão", "https://image.tmdb.org/t/p/w500/chao.jpg"),
                    vod(
                        "2",
                        "O Espelho",
                        "https://image.tmdb.org/t/p/w500/espelho.jpg",
                    ),
                    vod("3", "Sem capa do TMDb", "https://exemplo.invalid/x.jpg"),
                ],
                ..Catalog::default()
            },
        )
        .unwrap();
        // casamento por título errado ("popular") para "Chão"; "O Espelho" ficou sem nota
        st.merge_imdb_matches(
            &[RatingRecord {
                k: "m".into(),
                key: "chao|0".into(),
                imdb_id: "tt0000002".into(),
                rating10: 50,
                votes: 100,
                confidence: 4,
                matched_at: 1,
            }],
            &[],
            1,
        )
        .unwrap();
        st.set_setting(SETTING_BASE, &f.base).unwrap();
        st.set_setting(SETTING_API_BASE, &format!("{}/3", f.base))
            .unwrap();
    });
    rt
}

#[test]
fn parar_adia_sem_apagar_pendencia_e_pausa_nao_adia() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    rt.tmdb_set_key(Some("boa"));
    rt.write(|s| { s.set_setting("tmdb.resume_pending", "1").unwrap(); });
    rt.tmdb_pause();
    assert!(rt.read(|s| s.get_setting("tmdb.cancel_until").unwrap()).is_none());
    rt.tmdb_cancel();
    assert_eq!(rt.read(|s| s.get_setting("tmdb.resume_pending").unwrap()).as_deref(), Some("1"));
    assert!(!rt.tmdb_auto_check());
    assert!(rt.tmdb_status().auto_enabled);
    rt.write(|s| { s.set_setting("tmdb.cancel_until", "0").unwrap(); });
    let future = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 900;
    rt.write(|s| { s.set_setting("tmdb.retry_until", &future.to_string()).unwrap(); });
    assert!(!rt.tmdb_auto_check());
    rt.write(|s| { s.set_setting("tmdb.retry_until", "0").unwrap(); });
    assert!(rt.tmdb_auto_check());
    assert!(rt.wait_idle(Duration::from_secs(30)));
}

#[test]
fn pausa_do_player_retoma_conferencia_pendente() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    rt.tmdb_set_key(Some("boa"));
    rt.tmdb_start(false);
    rt.tmdb_pause();
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rt.read(|s| s.get_setting("tmdb.resume_pending").unwrap()).as_deref(), Some("1"));
    assert!(rt.tmdb_auto_check());
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rt.read(|s| s.get_setting("tmdb.resume_pending").unwrap()).as_deref(), Some("0"));
    assert!(rt.tmdb_status().checked > 0);
}

fn rating_of(rt: &Runtime, title: &str) -> Option<(String, u16, u8)> {
    rt.read(|s| s.imdb_for(Kind::Movie, title, None))
        .unwrap()
        .map(|r| (r.imdb_id, r.rating10, r.confidence))
}

#[test]
fn sem_chave_nada_acontece() {
    let f = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    assert!(!rt.tmdb_has_key());
    assert!(rt.search_profile_avatars("Ana").unwrap().is_empty());
    rt.tmdb_start(false);
    assert!(rt.wait_idle(Duration::from_secs(10)));
    assert_eq!(f.tmdb_hits.load(Ordering::SeqCst), 0);
    assert!(rt.tmdb_status().state.error.is_some());
    assert_eq!(rating_of(&rt, "Chão").unwrap().0, "tt0000002");
}

#[test]
fn busca_de_avatar_usa_cliente_e_filtra_caminhos() {
    let f = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    assert!(rt.search_profile_avatars("Ana").unwrap().is_empty());
    assert_eq!(f.tmdb_hits.load(Ordering::SeqCst), 0);
    rt.tmdb_set_key(Some("boa"));
    assert_eq!(rt.search_profile_avatars("Ana").unwrap(), vec![("Ana".into(), "/ana.jpg".into())]);
    assert_eq!(f.tmdb_hits.load(Ordering::SeqCst), 1);
    rt.tmdb_set_key(Some("ruim"));
    assert!(rt.search_profile_avatars("Ana").is_err());
    assert!(rt.search_profile_avatars("Ana").is_err());
    assert_eq!(f.tmdb_hits.load(Ordering::SeqCst), 2);
}

#[test]
fn chave_boa_e_ruim() {
    let f = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    assert!(rt.tmdb_test_key("boa").is_ok());
    let e = rt.tmdb_test_key("ruim").unwrap_err().to_string();
    assert!(e.contains("recusada"), "{e}");
    assert!(!e.contains("ruim"), "a chave não aparece em mensagens");
}

#[test]
fn confirma_pela_capa_troca_a_nota_errada_e_nao_repete() {
    let f = serve(true); // a primeira requisição leva 429
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    rt.tmdb_set_key(Some("boa"));
    let st = rt.tmdb_status();
    assert_eq!((st.queue, st.confirmed), (3, 0));
    assert!(st.estimate_secs <= 1);

    rt.tmdb_start(false);
    assert!(rt.wait_idle(Duration::from_secs(60)));
    let s = rt.tmdb_status();
    assert_eq!(s.state.error, None);
    assert_eq!((s.confirmed, s.checked, s.queue), (2, 3, 0));

    // sobreposto: era tt0000002 (popular, 5.0); a capa diz tt9843402 (7.1)
    assert_eq!(
        rating_of(&rt, "Chão"),
        Some(("tt9843402".into(), 71, 5)),
        "capa vence o casamento por título"
    );
    // acrescentado: não tinha nota
    assert_eq!(
        rating_of(&rt, "O Espelho"),
        Some(("tt5035240".into(), 64, 5))
    );
    assert!(rating_of(&rt, "Sem capa do TMDb").is_none());

    // segunda vez: nada na fila, nenhuma requisição ao TMDb
    let hits = f.tmdb_hits.load(Ordering::SeqCst);
    rt.tmdb_start(false);
    assert!(rt.wait_idle(Duration::from_secs(10)));
    assert_eq!(
        f.tmdb_hits.load(Ordering::SeqCst),
        hits,
        "cache: sem repetir"
    );

    // "Conferir de novo" refaz tudo
    rt.tmdb_start(true);
    assert!(rt.wait_idle(Duration::from_secs(60)));
    assert!(f.tmdb_hits.load(Ordering::SeqCst) > hits);
    assert_eq!(rating_of(&rt, "Chão").unwrap().0, "tt9843402");
}

#[test]
fn chave_recusada_vira_mensagem_e_nao_grava() {
    let f = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    rt.tmdb_set_key(Some("ruim"));
    rt.tmdb_start(false);
    assert!(rt.wait_idle(Duration::from_secs(10)));
    let s = rt.tmdb_status();
    assert!(s.state.error.unwrap().contains("recusada"));
    assert_eq!(s.checked, 0);
    assert_eq!(rating_of(&rt, "Chão").unwrap().0, "tt0000002");
}

#[test]
fn automatico_so_depois_da_primeira_passagem_do_imdb() {
    let f = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    rt.tmdb_set_key(Some("boa"));
    // `merge_imdb_matches` já gravou a data da última atualização
    assert!(rt.tmdb_auto_check());
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rating_of(&rt, "Chão").unwrap().0, "tt9843402");
    assert!(!rt.tmdb_auto_check(), "sem nada novo não faz nada");
    rt.tmdb_set_auto(false);
    assert!(!rt.tmdb_auto_check());
}

#[test]
fn chave_embutida_nao_varre_catalogo_e_detalhes_fazem_fallback_de_401() {
    let f = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &f);
    rt.tmdb_set_embedded_key(Some("boa"));

    // Chave embutida não habilita varredura automática nem manual em massa
    assert!(!rt.tmdb_has_key());
    assert!(!rt.tmdb_status().has_key);
    assert!(!rt.tmdb_auto_check());
    rt.tmdb_start(false);
    assert!(rt.wait_idle(Duration::from_secs(5)));
    assert_eq!(f.tmdb_hits.load(Ordering::SeqCst), 0);

    // Chave do usuário inválida (401) cai automaticamente para a chave embutida nos detalhes sob demanda
    rt.tmdb_set_key(Some("ruim"));
    let meta = rt
        .fetch_media_metadata_blocking(
            iptv_core::metadata::MetadataKind::Vod,
            "s",
            "1",
            "pt-BR",
        )
        .unwrap()
        .expect("metadados obtidos via fallback da chave embutida");
    assert_eq!(meta.tmdb_id, Some(2));
    assert!(meta.origin.uses_tmdb());
    assert!(f.tmdb_hits.load(Ordering::SeqCst) >= 2);
}

#[test]
fn servidor_automatico_e_chave_pessoal_tem_prioridade() {
    let dir = tempfile::tempdir().unwrap();
    let fake = serve(false);
    let rt = open(dir.path(), &fake);
    let relay = "relay:https://relay.invalid/tmdb";
    rt.tmdb_set_embedded_key(Some(relay));
    assert!(rt.tmdb_has_key());
    assert_eq!(rt.effective_tmdb_key().as_deref(), Some(relay));
    rt.tmdb_set_key(Some("chave-de-teste"));
    assert_eq!(rt.effective_tmdb_key().as_deref(), Some("chave-de-teste"));
    rt.tmdb_set_key(None);
    assert_eq!(rt.effective_tmdb_key().as_deref(), Some(relay));
}

#[test]
fn servidor_identifica_sem_capa_antes_da_primeira_importacao() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
    let hits = Arc::new(AtomicUsize::new(0));
    let scan_hits = Arc::clone(&hits);
    std::thread::spawn(move || for req in server.incoming_requests() {
        let path = req.url().to_string();
        if path.starts_with("/title.ratings") { let _ = req.respond(tiny_http::Response::from_data(gz(RATINGS))); continue; }
        if path.contains("tarsio_class=scan") { scan_hits.fetch_add(1, Ordering::SeqCst); }
        let body = if path.starts_with("/3/search/movie") {
            r#"{"results":[{"id":42,"title":"Novo Filme","release_date":"2020-01-01"}]}"#
        } else { r#"{"id":42,"external_ids":{"imdb_id":"tt9843402"}}"# };
        let _ = req.respond(tiny_http::Response::from_string(body));
    });
    let fake = Fake { base: base.clone(), tmdb_hits: hits.clone() };
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    rt.write(|st| {
        st.refresh_source("s", &Catalog {
            categories: vec![Category { id: "d".into(), name: "FILMES | DRAMA".into(), kind: CategoryKind::Vod, order: 0, hidden: false, locked: false }],
            vod: vec![vod("novo", "Novo Filme (2020)", "https://exemplo.invalid/capa.jpg")], ..Catalog::default()
        }).unwrap();
    });
    rt.tmdb_set_embedded_key(Some(&format!("relay:{base}/3")));
    assert!(rt.tmdb_auto_check());
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rt.tmdb_status().state.error, None);
    assert_eq!(rating_of(&rt, "Novo Filme (2020)"), Some(("tt9843402".into(), 71, 2)));
    assert!(hits.load(Ordering::SeqCst) >= 2);
}

#[test]
fn refazer_usa_tmdb_e_notas_sem_bases_grandes() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    rt.write(|st| {
        st.refresh_source("s", &Catalog {
            categories: vec![Category { id: "d".into(), name: "FILMES | DRAMA".into(), kind: CategoryKind::Vod, order: 0, hidden: false, locked: false }],
            vod: vec![vod("1", "Chão", "https://image.tmdb.org/t/p/w500/chao.jpg"), vod("2", "Sem correspondência", "https://exemplo.invalid/capa.jpg")], ..Catalog::default()
        }).unwrap();
    });
    rt.tmdb_set_key(Some("boa"));
    rt.imdb_start(true);
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rt.imdb_status().state.error, None);
    assert_eq!(rating_of(&rt, "Chão").unwrap().0, "tt9843402");
}

#[test]
fn atualizacao_diaria_recupera_nota_para_id_antes_sem_nota() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    // data atual: a limpeza diária dos 180 dias, em segundo plano, não pode levar o registro
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    rt.write(|st| {
        st.tmdb_save(&[iptv_ratings::TmdbRecord { k: "m".into(), key: "o espelho|0".into(), tmdb_id: 4, imdb_id: "tt5035240".into(), ph: 0, at: now, by: 2 }]).unwrap();
        st.tmdb_apply(&[], 1).unwrap();
    });
    assert!(rating_of(&rt, "O Espelho").is_none());
    rt.imdb_run(iptv_runtime::ratings::ImdbPlan { ratings: true, ..Default::default() });
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rt.imdb_status().state.error, None);
    assert_eq!(rating_of(&rt, "O Espelho").unwrap().0, "tt5035240");
}

#[test]
fn falha_no_arquivo_diario_nao_inicia_bases_grandes() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
    let big = Arc::new(AtomicUsize::new(0)); let count = Arc::clone(&big);
    std::thread::spawn(move || for req in server.incoming_requests() {
        let url = req.url().to_string();
        let body = if url.starts_with("/title.ratings") { "invalid" }
          else if url.starts_with("/title.") { count.fetch_add(1, Ordering::SeqCst); "invalid" }
          else if url.starts_with("/3/search/movie") { r#"{"results":[{"id":2,"poster_path":"/chao.jpg"}]}"# }
          else { r#"{"id":2,"external_ids":{"imdb_id":"tt9843402"}}"# };
        let _ = req.respond(tiny_http::Response::from_string(body));
    });
    let fake = Fake { base, tmdb_hits: Arc::new(AtomicUsize::new(0)) };
    let dir = tempfile::tempdir().unwrap(); let rt = open(dir.path(), &fake);
    rt.tmdb_set_key(Some("boa")); rt.imdb_start(true);
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert!(rt.imdb_status().state.error.is_some());
    assert_eq!(big.load(Ordering::SeqCst), 0);
}

#[test]
fn refazer_falhou_preserva_nota_anterior() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    let before = rating_of(&rt, "Chão");
    rt.tmdb_set_key(Some("ruim"));
    rt.imdb_start(true);
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert!(rt.imdb_status().state.error.is_some());
    assert_eq!(rating_of(&rt, "Chão"), before);
    assert_eq!(rt.read(|s| s.get_setting("tmdb.last_failure_kind").unwrap()).as_deref(), Some("auth"));
    assert!(matches!(rt.read(|s| s.get_setting("tmdb.outage_since").unwrap()).as_deref(), None | Some("0")));
    assert!(!rt.imdb_auto_check());
}

#[test]
fn reserva_so_e_tentada_apos_tres_dias_de_indisponibilidade() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    rt.tmdb_set_key(Some("ruim"));
    rt.write(|s| {
        s.set_setting("tmdb.outage_since", &(now - 3 * 86400 - 1).to_string()).unwrap();
        s.set_setting("tmdb.outage_count", "2").unwrap();
        s.set_setting("tmdb.outage_last", &now.to_string()).unwrap();
        s.set_setting("tmdb.retry_until", &(now + 900).to_string()).unwrap();
    });
    rt.imdb_start(true);
    assert!(rt.wait_idle(Duration::from_secs(30)));
    let error = rt.imdb_status().state.error.unwrap();
    assert!(!error.contains("Chave do TMDb recusada"));
    assert!(fake.tmdb_hits.load(Ordering::SeqCst) > 0);
}

#[test]
fn desligar_tmdb_automatico_preserva_plano_imdb_original() {
    let fake = serve(false);
    let dir = tempfile::tempdir().unwrap();
    let rt = open(dir.path(), &fake);
    rt.tmdb_set_key(Some("boa"));
    rt.tmdb_set_auto(false);
    rt.write(|s| s.set_setting("imdb.updated_at", "").unwrap());
    assert!(rt.imdb_auto_plan().full);
}
