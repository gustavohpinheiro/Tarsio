// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes do objeto `Engine` (lado Rust da ponte) com servidor local e cofre em memória.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use iptv_ffi::{
    AppSnapshot, ChildCategoryGrant, ChildProfilePolicy, Engine, EngineEvent, FavoriteRef, FfiError, ItemSort, KeyAction, MediaKind, OnboardingStep,
    ScreenId, SecretStore, StateListener, UiAction,
};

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

#[derive(Default)]
struct Listener {
    states: Mutex<Vec<AppSnapshot>>,
    events: Mutex<Vec<EngineEvent>>,
}

impl StateListener for Listener {
    fn on_state(&self, state: AppSnapshot) {
        self.states.lock().unwrap().push(state);
    }
    fn on_event(&self, event: EngineEvent) {
        self.events.lock().unwrap().push(event);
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

const M3U: &str = "#EXTM3U\n\
#EXTINF:-1 tvg-id=\"a.br\" tvg-chno=\"5\" tvg-logo=\"http://l/a.png\" group-title=\"Notícias\",Canal Um\n#EXTVLCOPT:http-user-agent=Agente/1\nhttp://127.0.0.1:9/um.ts\n\
#EXTINF:-1 tvg-chno=\"6\" group-title=\"Esportes\",Canal Dois\nhttp://127.0.0.1:9/dois.ts\n\
#EXTINF:-1 group-title=\"Esportes\",Canal Três\nhttp://127.0.0.1:9/tres.ts\n";

fn engine(dir: &std::path::Path) -> Arc<Engine> {
    Engine::new(
        dir.to_string_lossy().into_owned(),
        Arc::new(Vault::default()),
        "Tarsio/test".into(),
    )
    .unwrap()
}

#[test]
fn local_playlist_path_import_keeps_an_owned_copy_and_rejects_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let staged = dir.path().join("selected.m3u");
    let path = staged.to_string_lossy().into_owned();
    std::fs::write(&staged, "#EXTM3U\n#EXTINF:-1,Missing stream\n").unwrap();
    assert!(e.add_source_m3u_path("Selected playlist".into(), path.clone()).is_err());
    assert!(e.snapshot().sources.is_empty());
    assert_eq!(std::fs::read_dir(dir.path().join("lists")).unwrap().count(), 0);

    let content = "#EXTM3U\n#EXTINF:-1,Sample\nhttps://example.invalid/sample.ts\n";
    std::fs::write(&staged, content).unwrap();
    let id = e.add_source_m3u_path("Selected playlist".into(), path).unwrap();
    std::fs::remove_file(staged).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("lists").join(format!("{id}.m3u"))).unwrap(), content);
    assert!(e.snapshot().sources.iter().any(|source| source.id == id));
}

#[test]
fn sessao_anonima_nao_grava_progresso_e_reinicia_desligada() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    e.save_progress(MediaKind::Movie, "s".into(), "f".into(), 40, Some(100)).unwrap();
    let at = e.progress_updated_at(MediaKind::Movie, "s".into(), "f".into()).unwrap();
    let undo = e.take_progress(MediaKind::Movie, "s".into(), "f".into(), 1).unwrap();
    assert_eq!(e.progress_updated_at(MediaKind::Movie, "s".into(), "f".into()).unwrap(), None);
    e.restore_watched(undo).unwrap();
    assert_eq!(e.progress_updated_at(MediaKind::Movie, "s".into(), "f".into()).unwrap(), at);
    e.pref_set("last_live".into(), Some("antigo".into())).unwrap();
    e.set_preference(MediaKind::Movie, "s".into(), "f".into(), 1).unwrap();
    e.set_anonymous(true);
    e.save_progress(MediaKind::Movie, "s".into(), "f".into(), 80, Some(100)).unwrap();
    e.save_progress(MediaKind::Movie, "s".into(), "novo".into(), 50, Some(100)).unwrap();
    e.pref_set("last_live".into(), Some("novo".into())).unwrap();
    e.pref_set("theme_pref".into(), Some("light".into())).unwrap();
    e.set_explicit_channel_formats("s".into(), "explicit".into()).unwrap();
    e.favorite_folder_create("pasta".into(), "Pasta".into()).unwrap();
    assert!(e.favorite_folders().unwrap().iter().any(|f| f.id == "pasta"));
    assert_eq!(e.pref_get("last_live".into()).as_deref(), Some("antigo"));
    assert_eq!(e.pref_get("theme_pref".into()).as_deref(), Some("light"));
    assert_eq!(e.pref_get("live.formats.s".into()).as_deref(), Some("explicit"));
    assert_eq!(e.progress_updated_at(MediaKind::Movie, "s".into(), "f".into()).unwrap(), at);
    assert_eq!(e.progress_updated_at(MediaKind::Movie, "s".into(), "novo".into()).unwrap(), None);
    e.set_watched(MediaKind::Movie, "s".into(), "outro".into(), true, Some(100)).unwrap();
    e.set_preference(MediaKind::Movie, "s".into(), "f".into(), -1).unwrap();
    assert_eq!(e.preference(MediaKind::Movie, "s".into(), "f".into()).unwrap(), -1);
    assert!(e.progress_updated_at(MediaKind::Movie, "s".into(), "outro".into()).unwrap().is_some());
    e.clear_progress(MediaKind::Movie, "s".into(), "f".into()).unwrap();
    assert_eq!(e.progress_updated_at(MediaKind::Movie, "s".into(), "f".into()).unwrap(), None);
    drop(e);
    let restored = engine(dir.path());
    assert!(!restored.anonymous());
    restored.save_progress(MediaKind::Movie, "s".into(), "novo".into(), 50, Some(100)).unwrap();
    assert!(restored.progress_updated_at(MediaKind::Movie, "s".into(), "novo".into()).unwrap().is_some());
}

#[test]
fn canais_recentes_sao_isolados_por_perfil() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    e.pref_set("last_live".into(), Some("A".into())).unwrap();
    e.pref_set("recent_live".into(), Some("A".into())).unwrap();
    let recent_undo = e.take_recent_live("A".into(), 1).unwrap();
    assert_eq!(e.pref_get("recent_live".into()), None);
    assert_eq!(e.pref_get("last_live".into()), None);
    e.restore_recent_live(recent_undo).unwrap();
    assert_eq!(e.pref_get("recent_live".into()).as_deref(), Some("A"));
    assert_eq!(e.pref_get("last_live".into()).as_deref(), Some("A"));
    e.save_progress(MediaKind::Movie, "s".into(), "filme A".into(), 30, Some(100)).unwrap();
    let other = e.add_profile("Ana".into()).unwrap();
    e.select_profile_with_pin(other, "".into()).unwrap();
    assert!(e.take_recent_live("A".into(), 1).is_err());
    assert_eq!(e.pref_get("last_live".into()), None);
    assert_eq!(e.pref_get("recent_live".into()), None);
    e.pref_set("last_live".into(), Some("canal B".into())).unwrap();
    e.save_progress(MediaKind::Movie, "s".into(), "filme B".into(), 40, Some(100)).unwrap();
    e.clear_history(other).unwrap();
    assert_eq!(e.pref_get("last_live".into()), None);
    assert_eq!(e.progress_updated_at(MediaKind::Movie, "s".into(), "filme B".into()).unwrap(), None);
    e.select_profile_with_pin(1, "".into()).unwrap();
    assert_eq!(e.pref_get("last_live".into()).as_deref(), Some("A"));
    assert_eq!(e.pref_get("recent_live".into()).as_deref(), Some("A"));
    assert!(e.progress_updated_at(MediaKind::Movie, "s".into(), "filme A".into()).unwrap().is_some());
}

#[test]
fn plano_e_limitador_reportam_erros_explicitamente() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let plan: serde_json::Value = serde_json::from_str(&e.ratings_user_plan(false, 1, 0).unwrap()).unwrap();
    assert_eq!(plan["full"], true);
    assert!(e.tmdb_rate_step(0.0, 0.0, 0.0, 0.0).is_err());
    assert!(e.tmdb_rate_step(20.0, f64::NAN, 0.0, 0.0).is_err());
    let step: serde_json::Value = serde_json::from_str(&e.tmdb_rate_step(20.0, 0.0, 0.0, 0.0).unwrap()).unwrap();
    assert_eq!(step["wait_ms"], 50.0);
}

#[test]
fn avatar_exige_perfil_autenticado_e_adulto() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    assert_eq!(e.profiles().unwrap()[0].avatar_gallery, Some(0));
    e.set_pin("1234".into()).unwrap();
    let other = e.add_profile("Ana".into()).unwrap();
    e.set_profile_pin(other, "1234".into(), "4321".into(), true).unwrap();
    assert!(e.set_profile_avatar(other, 1, None).is_err());
    e.select_profile_with_pin(other, "4321".into()).unwrap();
    e.set_profile_avatar(other, 1, None).unwrap();
    e.set_child_policy(other, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    assert!(e.set_profile_avatar(other, 2, None).is_err());
    assert_eq!(e.search_profile_avatars("teste".into()).unwrap(), "[]");
}

#[test]
fn parse_quality_expoe_mesmos_selos_do_nucleo() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let info = e.parse_quality("Viagem (2023) [4K] [HDR10]".into(), Some("Filmes [LEG]".into()));
    assert_eq!(info.title, "Viagem (2023)");
    assert_eq!(info.badges.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["4K", "HDR", "LEG"]);
    assert!(e.parse_quality("Leg (2020)".into(), None).badges.is_empty());
}

#[test]
fn recomendacoes_usam_sinais_excluem_concluidos_e_limitam_categoria() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let mut list = String::from("#EXTM3U\n");
    for name in ["Origem", "Negativo", "B", "C", "D", "E", "F", "G"] {
        list.push_str(&format!("#EXTINF:-1 group-title=\"Ação\",{name}\nhttp://h/movie/{name}.mp4\n"));
    }
    list.push_str("#EXTINF:-1 group-title=\"Comédia\",Outro\nhttp://h/movie/outro.mp4\n");
    let source = e.add_source_m3u_bytes("Recomendações".into(), list.into_bytes()).unwrap();
    let items = e.items_page(MediaKind::Movie, None, None, 100).unwrap().items;
    let id = |title: &str| items.iter().find(|i| i.title == title).unwrap().id.clone();
    let origin = id("Origem");
    e.save_progress(MediaKind::Movie, source.clone(), origin.clone(), 100, Some(100)).unwrap();
    e.set_preference(MediaKind::Movie, source.clone(), origin.clone(), 1).unwrap();
    e.set_favorite(MediaKind::Movie, source.clone(), origin.clone(), true).unwrap();
    e.set_preference(MediaKind::Movie, source.clone(), id("Negativo"), -1).unwrap();
    let rows = e.recommendations(0, 20).unwrap();
    assert_eq!(rows.len(), 4, "diversidade limita cada categoria a quatro");
    assert!(rows.iter().all(|r| r.item.title != "Origem" && r.item.title != "Negativo" && r.item.title != "Outro"));
    assert!(rows.iter().all(|r| r.because.as_deref() == Some("Origem")));
    // Origem: 3 (concluído) + 3 (voto) + 1 (favorito); afinidade 3,5.
    // O voto negativo subtrai 4 x 3,5 dos candidatos da mesma categoria.
    assert!(rows.iter().all(|r| (r.score - 10.5).abs() < 1e-9));
    assert_eq!(e.recommendations(0, 2).unwrap().len(), 2);
    let other = e.add_profile("Outro".into()).unwrap();
    e.select_profile(other).unwrap();
    assert!(e.recommendations(0, 20).unwrap().is_empty(), "sinais não atravessam perfis");
    e.select_profile(1).unwrap();
    assert_eq!(e.recommendations(0, 20).unwrap().len(), 4);
}

#[test]
fn recomendacoes_respeitam_perfil_infantil_ocultas_bloqueadas_e_fontes_desligadas() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let list = b"#EXTM3U\n#EXTINF:-1 group-title=\"Acao\",Origem\nhttp://h/movie/a.mp4\n#EXTINF:-1 group-title=\"Acao\",Permitido\nhttp://h/movie/b.mp4\n#EXTINF:-1 group-title=\"Especiais | Acao\",Oculto\nhttp://h/movie/c.mp4\n#EXTINF:-1 group-title=\"Bloqueados | Acao\",Bloqueado\nhttp://h/movie/d.mp4\n#EXTINF:-1 group-title=\"Outros | Acao\",Nao autorizado\nhttp://h/movie/e.mp4\n";
    let source = e.add_source_m3u_bytes("Principal".into(), list.to_vec()).unwrap();
    let other = e.add_source_m3u_bytes("Desligada".into(), b"#EXTM3U\n#EXTINF:-1 group-title=\"Acao\",Outra fonte\nhttp://h/movie/f.mp4\n".to_vec()).unwrap();
    e.set_active_source(source.clone());
    let items = e.items_page(MediaKind::Movie, None, None, 100).unwrap().items;
    let get = |title: &str| items.iter().find(|i| i.title == title).unwrap().clone();
    let origin = get("Origem");
    let hidden = get("Oculto");
    let locked = get("Bloqueado");
    let child = e.add_profile("Infantil".into()).unwrap();
    e.set_pin("1234".into()).unwrap();
    e.hide_categories(source.clone(), MediaKind::Movie, vec![hidden.category_id.clone().unwrap()], true).unwrap();
    e.lock_category(MediaKind::Movie, locked.category_id.clone().unwrap()).unwrap();
    e.set_source_enabled(other.clone(), false).unwrap();
    let grant = |source_id: String, category_id: String| ChildCategoryGrant { source_id, kind: MediaKind::Movie, category_id };
    e.set_child_policy(child, ChildProfilePolicy { child: true, allowed: vec![
        grant(source.clone(), origin.category_id.clone().unwrap()),
        grant(source.clone(), hidden.category_id.clone().unwrap()),
        grant(source.clone(), locked.category_id.clone().unwrap()),
        grant(other.clone(), "Acao".into()),
    ] }, "1234".into()).unwrap();
    e.select_profile(child).unwrap();
    e.save_progress(MediaKind::Movie, source.clone(), hidden.id, 100, Some(100)).unwrap();
    assert!(e.recommendations(0, 20).unwrap().is_empty(), "sinal oculto não pode influenciar o perfil");
    e.save_progress(MediaKind::Movie, source.clone(), origin.id, 100, Some(100)).unwrap();
    let rows = e.recommendations(0, 20).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item.title, "Permitido");
    assert_eq!(rows[0].because.as_deref(), Some("Origem"));
}

fn with_m3u(dir: &std::path::Path) -> (Arc<Engine>, String) {
    let base = serve(|_| M3U.to_string());
    let e = engine(dir);
    let id = e
        .add_source_m3u("Minha lista".into(), format!("{base}/l.m3u"), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    (e, id)
}

#[test]
fn fontes_e_categorias_sao_configuraveis_na_ponte_nativa() {
    let dir = tempfile::tempdir().unwrap();
    let (e, source) = with_m3u(dir.path());
    let cats = e.categories_for_source(source.clone(), MediaKind::Live, true).unwrap();
    assert_eq!(cats.len(), 2);
    let items = e.items_page(MediaKind::Live, Some(cats[0].id.clone()), None, 10).unwrap().items;
    e.hide_categories(source.clone(), MediaKind::Live, vec![cats[0].id.clone()], true).unwrap();
    assert!(e.channel(source.clone(), items[0].id.clone()).unwrap().is_none());
    assert_eq!(e.categories(MediaKind::Live).unwrap().len(), 1);
    assert_eq!(e.categories_for_source(source.clone(), MediaKind::Live, true).unwrap().len(), 2);
    e.reorder_categories(source.clone(), MediaKind::Live, vec![cats[1].id.clone()], "top".into()).unwrap();
    assert_eq!(e.categories_for_source(source.clone(), MediaKind::Live, true).unwrap()[0].id, cats[1].id);
    e.set_source_enabled(source.clone(), false).unwrap();
    assert!(!e.source_enabled(source.clone()).unwrap());
    e.enable_all_sources().unwrap();
    assert!(e.source_enabled(source).unwrap());
}

#[test]
fn perfil_infantil_nao_altera_fontes_ou_outros_perfis_sem_sair() {
    let dir = tempfile::tempdir().unwrap();
    let (e, source) = with_m3u(dir.path());
    e.set_pin("1234".into()).unwrap();
    let kid = e.add_profile("Criança".into()).unwrap();
    let adult = e.profiles().unwrap().into_iter().find(|p| p.id != kid).unwrap().id;
    e.set_child_policy(kid, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    e.dispatch(UiAction::Navigate { screen: ScreenId::Settings });
    assert_eq!(e.snapshot().screen, ScreenId::Settings);
    e.select_profile(kid).unwrap();
    assert_ne!(e.snapshot().screen, ScreenId::Settings);
    assert!(e.rename_profile(adult, "Alterado".into()).is_err());
    assert!(e.remove_profile(adult).is_err());
    assert!(e.add_source_m3u("Outra".into(), "http://example.org/list".into(), None, None).is_err());
    assert!(e.add_source_m3u_bytes("Outra".into(), M3U.as_bytes().to_vec()).is_err());
    let _ = e.remove_source(source.clone());
    assert!(e.snapshot().sources.iter().any(|s| s.id == source));
    e.dispatch(UiAction::RemoveSource { source_id: source.clone() });
    assert!(e.snapshot().sources.iter().any(|s| s.id == source));
    e.dispatch(UiAction::Navigate { screen: ScreenId::Settings });
    assert_ne!(e.snapshot().screen, ScreenId::Settings);
    e.select_profile_with_pin(adult, "1234".into()).unwrap();
    assert!(e.rename_profile(adult, "Alterado".into()).is_ok());
}

#[test]
fn versoes_nativas_respeitam_ano_e_lembram_escolha() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let list = "#EXTM3U\n#EXTINF:-1 group-title=\"Filmes\",Filme (2020) HD\nhttp://x/movie/a.mp4\n#EXTINF:-1 group-title=\"Filmes\",Filme (2020) DUB\nhttp://x/movie/b.mp4\n#EXTINF:-1 group-title=\"Filmes\",Filme (2021) HD\nhttp://x/movie/c.mp4\n";
    let source = e.add_source_m3u_bytes("Lista".into(), list.as_bytes().to_vec()).unwrap();
    assert!(e.wait_idle(20_000));
    let items = e.items_page(MediaKind::Movie, None, None, 10).unwrap().items;
    let base = FavoriteRef { source_id: source.clone(), kind: MediaKind::Movie, item_id: items[0].id.clone() };
    let versions = e.versions(base.clone()).unwrap();
    assert_eq!(versions.len(), 2);
    let chosen = FavoriteRef { source_id: source, kind: MediaKind::Movie, item_id: versions[1].id.clone() };
    e.choose_version(chosen.clone()).unwrap();
    assert_eq!(e.preferred_version(base).unwrap().unwrap().id, chosen.item_id);
}

#[test]
fn pastas_favoritos_lote_e_isolamento_por_perfil() {
    let dir = tempfile::tempdir().unwrap();
    let (e, source) = with_m3u(dir.path());
    let a = e.channel_by_number(5).unwrap().unwrap();
    let b = e.channel_by_number(6).unwrap().unwrap();
    let refs: Vec<_> = [a.id.clone(), b.id.clone()].into_iter().map(|item_id| FavoriteRef { source_id: source.clone(), kind: MediaKind::Live, item_id }).collect();
    e.set_favorites_batch(refs.clone(), true).unwrap();
    e.favorite_folder_create("a".into(), "Casa".into()).unwrap();
    e.favorite_folder_create("b".into(), "Viagem".into()).unwrap();
    e.favorite_folder_transfer(None, "a".into(), refs.clone(), false).unwrap();
    e.favorite_folder_transfer(Some("a".into()), "b".into(), vec![refs[0].clone()], true).unwrap();
    assert_eq!(e.favorite_folder_items("a".into()).unwrap()[0].id, b.id);
    assert_eq!(e.favorite_folder_items("b".into()).unwrap()[0].id, a.id);
    e.set_favorites_batch(vec![refs[0].clone()], false).unwrap();
    assert!(e.favorite_folder_items("b".into()).unwrap().is_empty());
    let other = e.add_profile("Outro".into()).unwrap();
    e.select_profile(other).unwrap();
    assert!(e.favorite_folders().unwrap().is_empty());
    e.select_profile(1).unwrap();
    assert_eq!(e.favorite_folders().unwrap().len(), 2);
}

#[test]
fn perfil_infantil_nativo_filtra_acessos_diretos_e_exige_pin_para_sair() {
    let dir = tempfile::tempdir().unwrap();
    let (e, source) = with_m3u(dir.path());
    let child = e.add_profile("Criança".into()).unwrap();
    e.set_pin("1234".into()).unwrap();
    let allowed = e.channel_by_number(6).unwrap().unwrap();
    let blocked = e.channel_by_number(5).unwrap().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let fmt = |t: i64| { let c = iptv_core::timeutil::to_civil(t); format!("{:04}{:02}{:02}{:02}{:02}{:02} +0000", c.year, c.month, c.day, c.hour, c.minute, 0) };
    let epg = format!("<tv><channel id=\"a.br\"><display-name>Um</display-name></channel><programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Bloqueado</title></programme></tv>", fmt(now - 1800), fmt(now + 1800));
    e.import_epg_bytes(epg.into_bytes()).unwrap();
    e.set_child_policy(child, ChildProfilePolicy { child: true, allowed: vec![ChildCategoryGrant {
        source_id: source.clone(), kind: MediaKind::Live, category_id: allowed.category_id.clone().unwrap(),
    }] }, "1234".into()).unwrap();
    e.select_profile(child).unwrap();
    let page = e.items_page(MediaKind::Live, None, None, 1).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items[0].id, allowed.id);
    let next = e.items_page(MediaKind::Live, None, page.next_cursor, 1).unwrap();
    assert_eq!(next.total, 2);
    assert_ne!(next.items[0].id, blocked.id);
    let search = e.search("Canal".into(), 1).unwrap();
    assert_eq!(search.channels.len(), 1);
    assert_eq!(search.channels[0].id, allowed.id);
    assert!(e.channel_by_number(6).unwrap().is_some());
    assert!(e.channel_by_number(5).unwrap().is_none());
    assert!(e.channel(source.clone(), blocked.id.clone()).unwrap().is_none());
    assert!(e.now_next(vec![blocked.id.clone()]).unwrap().is_empty());
    assert!(e.epg_window(vec![blocked.id.clone()], now - 3600, now + 3600).unwrap().is_empty());
    assert!(e.playback_request(MediaKind::Live, source, blocked.id).is_err());
    assert!(e.select_profile(1).is_err());
    assert!(e.select_profile_with_pin(1, "0000".into()).is_err());
    e.select_profile_with_pin(1, "1234".into()).unwrap();
}

#[test]
fn onboarding_estado_inicial_e_avanco() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let s = e.snapshot();
    assert_eq!(s.screen, ScreenId::Onboarding);
    assert_eq!(s.onboarding_step, OnboardingStep::Welcome);
    assert!(s.sources.is_empty());
    e.dispatch(UiAction::OnboardingNext);
    assert_eq!(e.snapshot().onboarding_step, OnboardingStep::Language);
    e.dispatch(UiAction::OnboardingSkip);
    assert_eq!(e.snapshot().screen, ScreenId::Home);
    assert!(e.wait_idle(5_000));
    assert!(e.text("nav.live".into()).contains("vivo"));
    e.set_language("en".into());
    assert_eq!(e.text("nav.live".into()), "Live");
    // sem fonte, consultas de catálogo informam claramente
    assert!(matches!(
        e.categories(MediaKind::Live),
        Err(FfiError::NotFound { .. })
    ));
}

#[test]
fn ffi_publica_codigo_de_falha_no_evento_e_no_snapshot() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/lista?password=SEGREDO", server.local_addr().unwrap());
    let worker = thread::spawn(move || {
        for attempt in 0..2 {
            let (mut socket, _) = server.accept().unwrap();
            let _ = socket.read(&mut [0; 2048]);
            let (status, body) = if attempt == 0 { (200, M3U) } else { (503, "erro") };
            write!(socket, "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path()); e.dispatch(UiAction::OnboardingSkip);
    let listener = Arc::new(Listener::default()); e.set_listener(Some(listener.clone()));
    let id = e.add_source_m3u("Lista".into(), url, None, None).unwrap();
    assert!(e.wait_idle(20_000));
    e.refresh_source(id.clone()); assert!(e.wait_idle(20_000));
    let source = e.snapshot().sources.into_iter().find(|source| source.id == id).unwrap();
    assert_eq!(source.error_code.as_deref(), Some("provider_down"));
    assert!(!source.error.unwrap().contains("SEGREDO"));
    assert!(listener.events.lock().unwrap().iter().any(|event| matches!(event,
        EngineEvent::SourceRefreshFailed { code, message, .. } if code == "provider_down" && !message.contains("SEGREDO"))));
    assert_eq!(e.source_stats(id).unwrap().channels, 3);
    worker.join().unwrap();
}

#[test]
fn catalogo_paginas_busca_numero_e_listener() {
    let dir = tempfile::tempdir().unwrap();
    let base = serve(|_| M3U.to_string());
    let e = engine(dir.path());
    e.dispatch(UiAction::OnboardingSkip);
    let l = Arc::new(Listener::default());
    e.set_listener(Some(l.clone()));
    let id = e
        .add_source_m3u("Lista".into(), format!("{base}/l.m3u"), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert!(l
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|ev| matches!(ev, EngineEvent::SourceRefreshed { channels: 3, .. })));
    assert!(!l.states.lock().unwrap().is_empty());

    let snap = e.snapshot();
    assert_eq!(snap.screen, ScreenId::Home); // a fonte adicionada tira do assistente
    assert_eq!(snap.sources.len(), 1);
    assert!(!snap.sources[0].busy);
    assert_eq!(snap.active_source_id.as_deref(), Some(id.as_str()));

    let cats = e.categories(MediaKind::Live).unwrap();
    assert_eq!(cats.len(), 2);
    let all = e.items_page(MediaKind::Live, None, None, 2).unwrap();
    assert_eq!((all.items.len(), all.total), (2, 3));
    let esp = e
        .items_page(MediaKind::Live, Some("Esportes".into()), None, 10)
        .unwrap();
    assert_eq!(esp.total, 2);

    let r = e.search("tres".into(), 10).unwrap();
    assert_eq!(r.channels.len(), 1);
    assert_eq!(r.channels[0].title, "Canal Três");
    let ch5 = e.channel_by_number(5).unwrap().unwrap();
    assert_eq!(ch5.title, "Canal Um");
    assert_eq!(ch5.tvg_id.as_deref(), Some("a.br"));
    assert!(e.channel_by_number(99).unwrap().is_none());

    let stats = e.source_stats(id).unwrap();
    assert_eq!(stats.channels, 3);
    assert!(stats.last_refresh.is_some());
    e.shutdown();
}

#[test]
fn reproducao_favoritos_e_cabecalhos() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    let ch = e.channel_by_number(5).unwrap().unwrap();
    let p = e
        .playback_request(MediaKind::Live, id.clone(), ch.id.clone())
        .unwrap();
    assert_eq!(p.url, "http://127.0.0.1:9/um.ts");
    assert!(p.is_live);
    assert!(p
        .headers
        .iter()
        .any(|h| h.name == "User-Agent" && h.value == "Agente/1"));

    assert!(!ch.favorite);
    e.set_favorite(MediaKind::Live, id.clone(), ch.id.clone(), true)
        .unwrap();
    assert_eq!(e.favorites(MediaKind::Live).unwrap().len(), 1);
    assert!(e.channel_by_number(5).unwrap().unwrap().favorite);
    e.set_favorite(MediaKind::Live, id, ch.id, false).unwrap();
    assert!(e.favorites(MediaKind::Live).unwrap().is_empty());
}

#[test]
fn perfis_pin_e_categoria_bloqueada() {
    let dir = tempfile::tempdir().unwrap();
    let (e, _) = with_m3u(dir.path());
    assert!(!e.has_pin().unwrap());
    assert!(matches!(
        e.lock_category(MediaKind::Live, "Esportes".into()),
        Err(FfiError::NoPin)
    ));
    assert!(matches!(
        e.set_pin("12".into()),
        Err(FfiError::Invalid { .. })
    ));
    e.set_pin("1234".into()).unwrap();
    assert!(e.verify_pin("1234".into()).unwrap());
    assert!(!e.verify_pin("0000".into()).unwrap());
    e.lock_category(MediaKind::Live, "Esportes".into()).unwrap();
    // bloqueada: as consultas normais recusam e os itens somem da lista geral
    assert!(matches!(
        e.items_page(MediaKind::Live, Some("Esportes".into()), None, 10),
        Err(FfiError::Locked)
    ));
    assert_eq!(
        e.items_page(MediaKind::Live, None, None, 10).unwrap().total,
        1
    );
    assert!(matches!(
        e.live_page_unlocked("Esportes".into(), 0, 10, "9999".into()),
        Err(FfiError::WrongPin)
    ));
    assert_eq!(
        e.live_page_unlocked("Esportes".into(), 0, 10, "1234".into())
            .unwrap()
            .items
            .len(),
        2
    );
    e.unlock_category(MediaKind::Live, "Esportes".into(), "1234".into())
        .unwrap();

    // perfis
    let p2 = e.add_profile("Crianças".into()).unwrap();
    assert_eq!(e.profiles().unwrap().len(), 2);
    e.select_profile(p2).unwrap();
    assert_eq!(e.snapshot().profile_id, p2);
    e.remove_profile(p2).unwrap();
    assert_eq!(e.snapshot().profile_id, 1);
}

#[test]
fn configuracoes_exportar_importar_e_teclas() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    e.set_buffer_ms(90_000);
    e.set_audio_passthrough(true);
    e.set_sw_audio_decoder(true);
    e.set_light_mode(true);
    assert!(e.wait_idle(5_000));
    let s = e.snapshot();
    assert_eq!(s.buffer_ms, 50_000);
    assert!(s.audio_passthrough && s.sw_audio_decoder && s.light_mode && !s.show_logos);

    assert_eq!(e.map_key(19), Some(KeyAction::Up));
    assert_eq!(e.map_key(10), Some(KeyAction::Digit { value: 3 }));
    e.remap_key(183, KeyAction::Ok);
    assert_eq!(e.map_key(183), Some(KeyAction::Ok));
    e.reset_keys();
    assert_eq!(e.map_key(183), None);

    let json = e.export_config().unwrap();
    assert!(!json.contains("password"));
    // importa em outra instalação
    let dir2 = tempfile::tempdir().unwrap();
    let e2 = engine(dir2.path());
    let rep = e2.import_config(json).unwrap();
    assert_eq!(rep.sources, 1);
    assert!(e2.wait_idle(20_000));
    assert!(e2.snapshot().audio_passthrough);
    assert!(e2.snapshot().sw_audio_decoder);
    assert_eq!(e2.snapshot().buffer_ms, 50_000);
    assert_eq!(e2.snapshot().sources[0].id, id);
    assert!(matches!(
        e2.import_config("{}".into()),
        Err(FfiError::Invalid { .. })
    ));
}

#[test]
fn xtream_series_filmes_e_progresso() {
    let base = serve(|url| {
        let q = url.split('?').nth(1).unwrap_or("");
        let has = |k: &str| q.contains(k);
        if !has("password=pw") {
            return r#"{"user_info":{"auth":0}}"#.into();
        }
        if has("action=get_live_categories") {
            r#"[{"category_id":"1","category_name":"Abertos"}]"#.into()
        } else if has("action=get_live_streams") {
            r#"[{"num":1,"name":"Canal","stream_id":10,"category_id":"1"}]"#.into()
        } else if has("action=get_vod_categories") {
            r#"[{"category_id":"2","category_name":"Cinema"}]"#.into()
        } else if has("action=get_vod_streams") {
            r#"[{"name":"Filme Bom","stream_id":50,"category_id":"2","container_extension":"mp4"}]"#
                .into()
        } else if has("action=get_series_categories") {
            r#"[{"category_id":"3","category_name":"Séries"}]"#.into()
        } else if has("action=get_series_info") {
            r#"{"info":{"plot":"Enredo"},"episodes":{"1":[{"id":"501","episode_num":1,"title":"Um","container_extension":"mkv","info":{"duration_secs":1200}}],"2":[{"id":"601","episode_num":1,"title":"Dois","container_extension":"mkv"}]}}"#.into()
        } else if has("action=get_series") {
            r#"[{"series_id":9,"name":"Minha Série","category_id":"3"}]"#.into()
        } else if has("action=get_vod_info") {
            r#"{"info":{"plot":"Sinopse do filme","releasedate":"2021-02-03"}}"#.into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let id = e
        .add_source_xtream("Painel".into(), base, "ana".into(), "pw".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert!(e.snapshot().sources[0].error.is_none());

    let movies = e.items_page(MediaKind::Movie, None, None, 10).unwrap();
    assert_eq!(movies.total, 1);
    let m = e
        .vod_info(id.clone(), movies.items[0].id.clone())
        .unwrap()
        .unwrap();
    assert_eq!(m.plot.as_deref(), Some("Sinopse do filme"));
    assert_eq!(m.year, Some(2021));
    let pb = e
        .playback_request(MediaKind::Movie, id.clone(), m.id.clone())
        .unwrap();
    assert!(pb.url.contains("/movie/ana/pw/50.mp4"), "{}", pb.url);
    assert_eq!(pb.resume_secs, 0);

    let series = e.items_page(MediaKind::Series, None, None, 10).unwrap();
    let det = e
        .series_info(id.clone(), series.items[0].id.clone())
        .unwrap()
        .unwrap();
    assert_eq!(det.seasons.len(), 2);
    assert_eq!(det.item.plot.as_deref(), Some("Enredo"));
    let ep = det.seasons[0].episodes[0].clone();
    assert_eq!(ep.title, "Um");

    // progresso -> retomar e "continuar assistindo"
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        300,
        Some(1200),
    )
    .unwrap();
    let pe = e
        .playback_request(MediaKind::Episode, id.clone(), ep.id.clone())
        .unwrap();
    assert_eq!(pe.resume_secs, 300);
    assert!(pe.url.contains("/series/ana/pw/501.mkv"), "{}", pe.url);
    let cw = e.continue_watching(10).unwrap();
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].subtitle.as_deref(), Some("Minha Série"));
    // menos de 30 s assistidos não conta como "em andamento"
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        10,
        Some(1200),
    )
    .unwrap();
    assert!(e.continue_watching(10).unwrap().is_empty());
    // marcar como assistido manualmente: aparece em watched_ids, some de continuar e desmarca
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        300,
        Some(1200),
    )
    .unwrap();
    assert!(e.watched_ids(MediaKind::Episode).unwrap().is_empty());
    e.set_watched(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        true,
        Some(1200),
    )
    .unwrap();
    assert_eq!(
        e.watched_ids(MediaKind::Episode).unwrap(),
        vec![ep.id.clone()]
    );
    assert!(e.continue_watching(10).unwrap().is_empty());
    let w = e.series_watch_counts().unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].watched, w[0].total), (1, 2));
    e.set_watched(MediaKind::Episode, id.clone(), ep.id.clone(), false, None)
        .unwrap();
    assert!(e.watched_ids(MediaKind::Episode).unwrap().is_empty());
    assert!(e.series_watch_counts().unwrap().is_empty());
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        300,
        Some(1200),
    )
    .unwrap();
    // concluído (acima de 95%) sai da lista e retoma do início
    e.save_progress(
        MediaKind::Episode,
        id.clone(),
        ep.id.clone(),
        1190,
        Some(1200),
    )
    .unwrap();
    assert!(e.continue_watching(10).unwrap().is_empty());
    assert_eq!(
        e.playback_request(MediaKind::Episode, id, ep.id)
            .unwrap()
            .resume_secs,
        0
    );
}

#[test]
fn epg_agora_proximo_e_janela() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let fmt = |t: i64| {
        let c = iptv_core::timeutil::to_civil(t);
        format!(
            "{:04}{:02}{:02}{:02}{:02}{:02} +0000",
            c.year, c.month, c.day, c.hour, c.minute, 0
        )
    };
    let xml = format!(
        "<tv><channel id=\"a.br\"><display-name>Um</display-name></channel>\
<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Jornal</title></programme>\
<programme start=\"{}\" stop=\"{}\" channel=\"a.br\"><title>Novela</title></programme></tv>",
        fmt(now - 1800),
        fmt(now + 1800),
        fmt(now + 1800),
        fmt(now + 5400)
    );
    assert_eq!(e.import_epg_bytes(xml.into_bytes()).unwrap(), 2);
    let ch = e.channel_by_number(5).unwrap().unwrap();
    let nn = e.now_next(vec![ch.id.clone()]).unwrap();
    assert_eq!(nn[0].now.as_ref().unwrap().title, "Jornal");
    assert_eq!(nn[0].next.as_ref().unwrap().title, "Novela");
    assert!(nn[0].progress > 0.4 && nn[0].progress < 0.6);
    let w = e.epg_window(vec![ch.id], now - 3600, now + 7200).unwrap();
    assert_eq!(w.len(), 2);
    // canal sem tvg-id: sem programação, mas sem erro
    let sem = e.channel_by_number(6).unwrap().unwrap();
    assert!(e.now_next(vec![sem.id]).unwrap()[0].now.is_none());
    let _ = id;
}

#[test]
fn m3u_por_bytes_funciona_offline() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let id = e
        .add_source_m3u_bytes("Arquivo".into(), M3U.as_bytes().to_vec())
        .unwrap();
    assert_eq!(e.snapshot().sources.len(), 1);
    assert_eq!(
        e.items_page(MediaKind::Live, None, None, 10).unwrap().total,
        3
    );
    // atualizar relê o arquivo guardado
    e.refresh_source(id);
    assert!(e.wait_idle(10_000));
    assert!(e.snapshot().sources[0].error.is_none());
    assert!(matches!(
        e.add_source_m3u("x".into(), "ftp://x".into(), None, None),
        Err(FfiError::Invalid { .. })
    ));
}

#[test]
fn busca_dentro_da_categoria() {
    let dir = tempfile::tempdir().unwrap();
    let (e, _id) = with_m3u(dir.path());
    // "canal" casa com os três; restrito a Esportes, só dois
    let todos = e
        .search_in(MediaKind::Live, None, "canal".into(), 50)
        .unwrap();
    assert_eq!(todos.len(), 3);
    let esp = e
        .search_in(MediaKind::Live, Some("Esportes".into()), "canal".into(), 50)
        .unwrap();
    assert_eq!(esp.len(), 2);
    let um = e
        .search_in(MediaKind::Live, Some("Esportes".into()), "dois".into(), 50)
        .unwrap();
    assert_eq!(um.len(), 1);
    assert_eq!(um[0].title, "Canal Dois");
    assert!(e
        .search_in(MediaKind::Live, Some("Notícias".into()), "dois".into(), 50)
        .unwrap()
        .is_empty());
    assert!(e
        .search_in(MediaKind::Movie, None, "x".into(), 5)
        .unwrap()
        .is_empty());
    assert!(matches!(
        e.search_in(MediaKind::Episode, None, "x".into(), 5),
        Err(FfiError::Invalid { .. })
    ));
}

#[test]
fn dns_e_servidor_alternativo_persistem() {
    let dir = tempfile::tempdir().unwrap();
    let (e, id) = with_m3u(dir.path());
    assert_eq!(e.dns_settings().mode, "system");
    e.set_dns("custom".into(), "9.9.9.9".into()).unwrap();
    assert_eq!(e.dns_settings().mode, "custom");
    assert_eq!(e.dns_settings().custom, "9.9.9.9");
    e.set_dns("google".into(), "ignorado".into()).unwrap();
    assert_eq!(e.dns_settings().custom, "");

    assert!(e.alt_server(id.clone()).is_none());
    assert!(e.set_alt_server(id.clone(), Some("a b".into())).is_err());
    e.set_alt_server(id.clone(), Some("10.1.1.1:8080".into()))
        .unwrap();
    let pb = e
        .playback_request(MediaKind::Live, id.clone(), "x".into())
        .err();
    assert!(pb.is_some()); // canal inexistente, mas o servidor alternativo não quebra nada
    e.pref_set("ultimo".into(), Some("canal-1".into())).unwrap();
    assert_eq!(e.pref_get("ultimo".into()).as_deref(), Some("canal-1"));
    e.pref_set("ultimo".into(), None).unwrap();
    assert_eq!(e.pref_get("ultimo".into()), None);
    e.shutdown();
    drop(e);

    // reabrir mantém DNS e servidor alternativo
    let e2 = engine(dir.path());
    assert_eq!(e2.dns_settings().mode, "google");
    assert_eq!(e2.alt_server(id).as_deref(), Some("10.1.1.1:8080"));
}

/// Bases do IMDb sintéticas (gzip) servidas localmente.
fn serve_imdb() -> String {
    use std::io::Write;
    let gz = |t: &str| {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(t.as_bytes()).unwrap();
        e.finish().unwrap()
    };
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    thread::spawn(move || {
        for req in server.incoming_requests() {
            let body = match req.url() {
                "/title.akas.tsv.gz" => gz(
                    "titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n",
                ),
                "/title.basics.tsv.gz" => gz(concat!(
                    "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n",
                    "tt7\tmovie\tFilme Bom\tFilme Bom\t0\t2020\t\\N\t100\tDrama\n",
                    "tt8\ttvSeries\tMinha Serie\tMinha Serie\t0\t2015\t\\N\t40\tDrama\n"
                )),
                "/title.ratings.tsv.gz" => {
                    gz("tconst\taverageRating\tnumVotes\ntt7\t7.8\t151000\ntt8\t8.4\t90000\n")
                }
                _ => Vec::new(),
            };
            if req.method() == &tiny_http::Method::Head {
                let _ = req.respond(tiny_http::Response::empty(200));
            } else {
                let _ = req.respond(tiny_http::Response::from_data(body));
            }
        }
    });
    base
}

#[test]
fn notas_do_imdb_aparecem_nos_itens_e_ordenam() {
    let base = serve(|url| {
        let q = url.split('?').nth(1).unwrap_or("");
        let has = |k: &str| q.contains(k);
        if has("action=get_live_categories") {
            "[]".into()
        } else if has("action=get_vod_categories") {
            r#"[{"category_id":"2","category_name":"FILMES | DRAMA"}]"#.into()
        } else if has("action=get_vod_streams") {
            r#"[{"name":"Filme Bom (2020)","stream_id":50,"category_id":"2"},{"name":"Outro Filme","stream_id":51,"category_id":"2"}]"#.into()
        } else if has("action=get_series_categories") {
            r#"[{"category_id":"3","category_name":"SÉRIES | DRAMA"}]"#.into()
        } else if has("action=get_series") {
            r#"[{"series_id":9,"name":"Minha Série","category_id":"3"}]"#.into()
        } else {
            r#"{"user_info":{"auth":1}}"#.into()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    e.add_source_xtream("Painel".into(), base, "ana".into(), "pw".into(), None, None)
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert_eq!(e.imdb_status().ratings, 0);
    e.imdb_set_mirror(serve_imdb()).unwrap();
    assert!(e.imdb_auto_check(), "a primeira importação é automática");
    assert!(e.wait_idle(30_000));
    let st = e.imdb_status();
    assert_eq!((st.error, st.ratings), (None, 2));

    let page = e
        .items_page_sorted(MediaKind::Movie, None, None, 10, ItemSort::Rating, 0)
        .unwrap();
    assert_eq!(page.items[0].title, "Filme Bom (2020)");
    assert_eq!(page.items[0].imdb_rating, Some(7.8));
    assert_eq!(page.items[0].imdb_votes, Some(151_000));
    assert_eq!(page.items[1].imdb_rating, None);
    let only = e
        .items_page_sorted(MediaKind::Movie, None, None, 10, ItemSort::Default, 70)
        .unwrap();
    assert_eq!((only.total, only.items.len()), (1, 1));
    let s = e.items_page(MediaKind::Series, None, None, 10).unwrap();
    assert_eq!(s.items[0].imdb_rating, Some(8.4));
    assert!(e.imdb_attribution().contains("IMDb"));
}

#[test]
fn m3u_classificada_filmes_series_episodios_progresso_e_cursor() {
    const LISTA: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Abertos\",Canal Um\nhttp://127.0.0.1:9/live/u/p/1.ts\n\
#EXTINF:-1 group-title=\"Ação\",Filme A\nhttp://127.0.0.1:9/movie/u/p/10.mp4\n\
#EXTINF:-1 group-title=\"Ação\",Filme B\nhttp://127.0.0.1:9/movie/u/p/11.mp4\n\
#EXTINF:-1 group-title=\"Ação\",Filme C\nhttp://127.0.0.1:9/movie/u/p/12.mp4\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E02 - Plano\nhttp://127.0.0.1:9/series/u/p/21.mkv\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S01E01\nhttp://127.0.0.1:9/series/u/p/20.mkv\n\
#EXTINF:-1 group-title=\"Séries\",Casa de Papel S02E01\nhttp://127.0.0.1:9/series/u/p/22.mkv\n";
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let src = e
        .add_source_m3u_bytes("Lista".into(), LISTA.as_bytes().to_vec())
        .unwrap();
    assert!(e.wait_idle(20_000));
    assert_eq!(
        e.items_page(MediaKind::Live, None, None, 10).unwrap().total,
        1
    );
    // filmes por cursor: 2 + 1, sem repetir
    let p1 = e.items_page(MediaKind::Movie, None, None, 2).unwrap();
    assert_eq!((p1.total, p1.items.len()), (3, 2));
    let cur = p1.next_cursor.clone().expect("há mais filmes");
    let p2 = e.items_page(MediaKind::Movie, None, Some(cur), 2).unwrap();
    assert_eq!(p2.items.len(), 1);
    assert!(p2.next_cursor.is_none());
    assert_eq!(p2.items[0].title, "Filme C");
    assert_eq!(e.categories(MediaKind::Movie).unwrap()[0].id, "Ação");
    // série com temporadas e episódios
    let series = e.items_page(MediaKind::Series, None, None, 10).unwrap();
    assert_eq!(series.items.len(), 1);
    let det = e
        .series_info(src.clone(), series.items[0].id.clone())
        .unwrap()
        .unwrap();
    assert_eq!(det.seasons.len(), 2);
    assert_eq!(det.seasons[0].episodes.len(), 2);
    let ep1 = det.seasons[0].episodes[0].clone();
    assert_eq!(ep1.episode, Some(1));
    // reproduz o episódio, grava progresso, marca assistido e aparece em "continuar"
    let info = e
        .playback_request(MediaKind::Episode, src.clone(), ep1.id.clone())
        .unwrap();
    assert!(info.url.ends_with("/series/u/p/20.mkv"));
    e.save_progress(
        MediaKind::Episode,
        src.clone(),
        ep1.id.clone(),
        120,
        Some(2400),
    )
    .unwrap();
    let cont = e.continue_watching(5).unwrap();
    assert_eq!(cont.len(), 1);
    assert_eq!(cont[0].subtitle.as_deref(), Some("Casa de Papel"));
    e.set_watched(
        MediaKind::Episode,
        src.clone(),
        ep1.id.clone(),
        true,
        Some(2400),
    )
    .unwrap();
    assert_eq!(
        e.watched_ids(MediaKind::Episode).unwrap(),
        vec![ep1.id.clone()]
    );
    let w = e.series_watch_counts().unwrap();
    assert_eq!((w[0].watched, w[0].total), (1, 3));
    // filme: busca por categoria com FTS (sem acento) e reprodução
    let achados = e
        .search_in(MediaKind::Movie, Some("Ação".into()), "filme b".into(), 10)
        .unwrap();
    assert_eq!(achados.len(), 1);
    let busca = e.search("casa pap".into(), 10).unwrap();
    assert_eq!(busca.series.len(), 1);
    let pb = e
        .playback_request(MediaKind::Movie, src, achados[0].id.clone())
        .unwrap();
    assert!(pb.url.ends_with("/movie/u/p/11.mp4"));
}

#[test]
fn watched_summary_orders_by_real_timestamp_and_filters_by_profile() {
    const LISTA: &str = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Ação\",Filme Antigo 2020\nhttp://127.0.0.1:9/movie/u/p/1.mp4\n\
#EXTINF:-1 group-title=\"Infantil\",Desenho Novo S01E01\nhttp://127.0.0.1:9/series/u/p/2.mkv\n\
#EXTINF:-1 group-title=\"Infantil\",Desenho Novo S01E02\nhttp://127.0.0.1:9/series/u/p/3.mkv\n\
#EXTINF:-1 group-title=\"Ação\",Filme Recente 2022\nhttp://127.0.0.1:9/movie/u/p/4.mp4\n";
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let src = e
        .add_source_m3u_bytes("Lista".into(), LISTA.as_bytes().to_vec())
        .unwrap();
    assert!(e.wait_idle(20_000));

    let movies = e.items_page(MediaKind::Movie, None, None, 10).unwrap().items;
    let m_old = movies.iter().find(|m| m.title.contains("Antigo")).unwrap().clone();
    let m_new = movies.iter().find(|m| m.title.contains("Recente")).unwrap().clone();
    let ser = e.items_page(MediaKind::Series, None, None, 10).unwrap().items[0].clone();
    let ser_det = e.series_info(src.clone(), ser.id.clone()).unwrap().unwrap();
    let ep1 = ser_det.seasons[0].episodes[0].clone();

    e.set_watched(MediaKind::Movie, src.clone(), m_old.id.clone(), true, Some(100))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    e.set_watched(MediaKind::Episode, src.clone(), ep1.id.clone(), true, Some(100))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    e.set_watched(MediaKind::Movie, src.clone(), m_new.id.clone(), true, Some(100))
        .unwrap();

    let sum = e.watched_summary().unwrap();
    assert_eq!(
        sum.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        vec![m_new.id.as_str(), ser.id.as_str(), m_old.id.as_str()]
    );
    assert_eq!(sum.episode_ids, vec![ep1.id.clone()]);
    assert_eq!(sum.series_counts.len(), 1);
    assert_eq!((sum.series_counts[0].watched, sum.series_counts[0].total), (1, 2));

    let before = e.progress_updated_at(MediaKind::Episode, src.clone(), ep1.id.clone()).unwrap();
    let undo = e.take_watched(MediaKind::Series, src.clone(), ser.id.clone(), 1).unwrap();
    assert_eq!(e.progress_updated_at(MediaKind::Episode, src.clone(), ep1.id.clone()).unwrap(), None);
    assert_eq!(e.watched_summary().unwrap().items.len(), 2);
    e.restore_watched(undo).unwrap();
    assert_eq!(e.progress_updated_at(MediaKind::Episode, src.clone(), ep1.id.clone()).unwrap(), before);
    assert_eq!(e.watched_summary().unwrap().items.len(), 3);

    // Perfil infantil vê apenas categorias permitidas no resumo de assistidos
    e.set_pin("1234".into()).unwrap();
    let kid = e.add_profile("Crianças".into()).unwrap();
    e.set_child_policy(
        kid,
        ChildProfilePolicy {
            child: true,
            allowed: vec![ChildCategoryGrant {
                source_id: src.clone(),
                kind: MediaKind::Series,
                category_id: ser.category_id.clone().unwrap(),
            }],
        },
        "1234".into(),
    )
    .unwrap();
    let adult_stats = e.source_stats(src.clone()).unwrap();
    assert_eq!((adult_stats.channels, adult_stats.movies, adult_stats.series), (0, 2, 1));

    e.select_profile(kid).unwrap();
    let kid_stats = e.source_stats(src.clone()).unwrap();
    assert_eq!((kid_stats.channels, kid_stats.movies, kid_stats.series), (0, 0, 1));
    assert!(e.watched_summary().unwrap().items.is_empty());

    // Episódio marcado como assistido no perfil infantil aparece só nele
    e.set_watched(MediaKind::Episode, src, ep1.id, true, Some(100)).unwrap();
    let kid_sum = e.watched_summary().unwrap();
    assert_eq!(kid_sum.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec![ser.id.as_str()]);
    assert!(kid_sum.movie_ids.is_empty());
}

#[derive(Default)]
struct AccessProbe { events: Mutex<Vec<String>>, reject: std::sync::atomic::AtomicBool }
impl iptv_ffi::AccessListener for AccessProbe {
    fn before_access_change(&self) -> bool { self.events.lock().unwrap().push("before".into()); !self.reject.load(std::sync::atomic::Ordering::SeqCst) }
    fn after_access_change(&self, revision: u64, changed: bool) { self.events.lock().unwrap().push(format!("after:{revision}:{changed}")); }
}
#[test]
fn revisao_de_acesso_e_limpeza_antecedem_mudancas_e_falham_fechadas() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    let source = e.add_source_m3u_bytes("Teste".into(), b"#EXTM3U\n#EXTINF:-1 group-title=\"A\",Filme\nhttp://h/movie/a.mp4\n".to_vec()).unwrap();
    e.set_active_source(source.clone()); e.set_pin("1234".into()).unwrap();
    let profile = e.snapshot().profile_id;
    let probe = Arc::new(AccessProbe::default()); e.set_access_listener(Some(probe.clone()));
    let category = e.items_page(MediaKind::Movie, None, None, 10).unwrap().items[0].category_id.clone().unwrap();
    e.hide_categories(source.clone(), MediaKind::Movie, vec![category], true).unwrap();
    e.set_source_enabled(source, false).unwrap();
    e.set_child_policy(profile, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    e.set_child_policy(profile, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    assert_eq!(e.access_revision(), 5);
    assert_eq!(*probe.events.lock().unwrap(), vec!["before", "after:2:true", "before", "after:3:true", "before", "after:4:true", "before", "after:5:true"]);
    probe.reject.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(e.enable_all_sources().is_err()); assert_eq!(e.access_revision(), 5);
    e.set_child_policy(profile, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    assert_eq!(e.access_revision(), 6);
}

#[test]
fn tentativas_de_acesso_que_falham_ou_nao_mudam_nada_preservam_o_ticket() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let src = e.add_source_m3u_bytes("Lista".into(), M3U.as_bytes().to_vec()).unwrap();
    let items = e.items_page(MediaKind::Live, None, None, 10).unwrap().items;
    e.set_pin("1234".into()).unwrap();
    let other = e.add_profile("Ana".into()).unwrap();
    e.set_profile_pin(other, "1234".into(), "4321".into(), true).unwrap();
    let a = e.playback_request(MediaKind::Live, src.clone(), items[0].id.clone()).unwrap();
    let valido = |e: &Engine| e.confirm_playback(MediaKind::Live, src.clone(), items[0].id.clone(), a.access_ticket);
    assert!(valido(&e));
    // PIN errado, perfil inexistente, mesmo perfil e remoção recusada não invalidam.
    assert!(e.select_profile_with_pin(other, "0000".into()).is_err());
    assert!(valido(&e));
    assert!(e.select_profile(other).is_err());
    assert!(valido(&e));
    assert!(e.select_profile(9999).is_err());
    assert!(valido(&e));
    e.select_profile(1).unwrap();
    assert!(valido(&e));
    assert!(e.remove_profile(other).is_err());
    assert!(valido(&e));
    // Troca real invalida.
    e.select_profile_with_pin(other, "4321".into()).unwrap();
    assert!(!valido(&e));
}

#[test]
fn remover_perfil_inexistente_ou_inativo_nao_abre_mudanca_de_acesso() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    let other = e.add_profile("Ana".into()).unwrap();
    let before = e.access_revision();
    assert!(e.remove_profile(9999).is_err());
    assert_eq!(e.access_revision(), before);
    e.remove_profile(other).unwrap();
    assert_eq!(e.access_revision(), before);
}

struct ProfileProbe { engine: std::sync::Weak<Engine>, events: Mutex<Vec<i64>> }

#[test]
fn ticket_de_reproducao_expira_na_troca_de_perfil() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let src = e.add_source_m3u_bytes("Lista".into(), M3U.as_bytes().to_vec()).unwrap();
    let items = e.items_page(MediaKind::Live, None, None, 10).unwrap().items;
    e.set_pin("1234".into()).unwrap();
    let kid = e.add_profile("Criança".into()).unwrap();
    e.set_child_policy(kid, ChildProfilePolicy { child: true, allowed: vec![ChildCategoryGrant { source_id: src.clone(), kind: MediaKind::Live, category_id: items[0].category_id.clone().unwrap() }] }, "1234".into()).unwrap();
    let a = e.playback_request(MediaKind::Live, src.clone(), items[0].id.clone()).unwrap();
    let b = e.playback_request(MediaKind::Live, src.clone(), items[1].id.clone()).unwrap();
    assert!(e.confirm_playback(MediaKind::Live, src.clone(), items[0].id.clone(), a.access_ticket));
    e.select_profile(kid).unwrap();
    assert!(!e.confirm_playback(MediaKind::Live, src.clone(), items[0].id.clone(), a.access_ticket));
    assert!(!e.confirm_playback(MediaKind::Live, src.clone(), items[1].id.clone(), b.access_ticket));
    let novo = e.playback_request(MediaKind::Live, src.clone(), items[0].id.clone()).unwrap();
    assert!(e.confirm_playback(MediaKind::Live, src, items[0].id.clone(), novo.access_ticket));
}
impl iptv_ffi::AccessListener for ProfileProbe {
    fn before_access_change(&self) -> bool { self.events.lock().unwrap().push(self.engine.upgrade().unwrap().snapshot().profile_id); true }
    fn after_access_change(&self, _: u64, _: bool) {}
}
#[test]
fn remover_perfil_limpa_antes_de_ativar_perfil_infantil() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    let adult = e.snapshot().profile_id; e.set_pin("1234".into()).unwrap();
    let child = e.add_profile("Crianca".into()).unwrap();
    e.set_child_policy(child, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    let listener = Arc::new(ProfileProbe { engine: Arc::downgrade(&e), events: Mutex::new(Vec::new()) });
    e.set_access_listener(Some(listener.clone())); e.remove_profile(adult).unwrap();
    assert_eq!(*listener.events.lock().unwrap(), vec![adult]); assert_eq!(e.snapshot().profile_id, child);
}

#[test]
fn continuar_exclui_categoria_bloqueada_por_pin() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    let src = e.add_source_m3u_bytes("Teste".into(), b"#EXTM3U\n#EXTINF:-1 group-title=\"A\",Filme\nhttp://h/movie/a.mp4\n".to_vec()).unwrap();
    e.set_active_source(src.clone()); e.set_pin("1234".into()).unwrap();
    let item = e.items_page(MediaKind::Movie, None, None, 10).unwrap().items.remove(0);
    e.save_progress(MediaKind::Movie, src.clone(), item.id.clone(), 60, Some(300)).unwrap();
    assert!(e.progress_updated_at(MediaKind::Movie, src, item.id.clone()).unwrap().unwrap() > 0);
    assert_eq!(e.continue_watching(10).unwrap().len(), 1);
    e.lock_category(MediaKind::Movie, item.category_id.unwrap()).unwrap();
    assert!(e.continue_watching(10).unwrap().is_empty());
}

#[test]
fn importar_bloquear_e_remover_fonte_invalidam_tela_inicial() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    let src = e.add_source_m3u_bytes("Teste".into(), b"#EXTM3U\n#EXTINF:-1 group-title=\"A\",Filme\nhttp://h/movie/a.mp4\n".to_vec()).unwrap();
    e.set_active_source(src.clone()); e.set_pin("1234".into()).unwrap();
    let cat = e.items_page(MediaKind::Movie, None, None, 10).unwrap().items[0].category_id.clone().unwrap();
    let listener = Arc::new(AccessProbe::default()); e.set_access_listener(Some(listener.clone()));
    e.lock_category(MediaKind::Movie, cat).unwrap();
    e.import_config(e.export_config().unwrap()).unwrap(); e.remove_source(src).unwrap();
    assert_eq!(e.access_revision(), 4);
    assert_eq!(*listener.events.lock().unwrap(), vec!["before", "after:2:true", "before", "after:3:true", "before", "after:4:true"]);
}

#[test]
fn provedor_indisponivel_nao_impede_restringir_perfil_adulto() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    e.set_pin("1234".into()).unwrap();
    let probe = Arc::new(AccessProbe::default());
    probe.reject.store(true, std::sync::atomic::Ordering::SeqCst);
    e.set_access_listener(Some(probe));
    e.set_child_policy(e.snapshot().profile_id, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    assert_eq!(e.access_revision(), 2);
}

#[test]
fn pin_de_perfil_passa_pela_limpeza_e_permite_recuperacao_parental() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    e.set_pin("123456".into()).unwrap();
    let id = e.add_profile("Ana".into()).unwrap();
    let probe = Arc::new(AccessProbe::default());
    e.set_access_listener(Some(probe.clone()));
    e.set_profile_pin(id, "123456".into(), "4321".into(), true).unwrap();
    assert!(e.profiles().unwrap().iter().find(|p| p.id == id).unwrap().has_pin);
    assert!(e.select_profile(id).is_err());
    assert!(e.select_profile_with_pin(id, "0000".into()).is_err());
    e.select_profile_with_pin(id, "123456".into()).unwrap();
    assert_eq!(e.snapshot().profile_id, id);
    assert!(probe.events.lock().unwrap().iter().any(|v| v == "before"));
}

#[test]
fn remover_perfil_ativo_abre_escolha_se_proximo_tem_pin() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    e.set_pin("1234".into()).unwrap();
    let other = e.add_profile("Ana".into()).unwrap();
    e.set_profile_pin(other, "1234".into(), "4321".into(), true).unwrap();
    e.remove_profile(1).unwrap();
    assert_eq!(e.snapshot().profile_id, 0);
    assert!(e.select_profile(other).is_err());
    e.select_profile_with_pin(other, "4321".into()).unwrap();
    assert_eq!(e.snapshot().profile_id, other);
}

#[test]
fn recupera_parental_legado_so_com_todos_os_pins() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    e.set_pin("1234".into()).unwrap(); let id = e.add_profile("Ana".into()).unwrap();
    e.set_profile_pin(1, "1234".into(), "1111".into(), true).unwrap();
    e.set_profile_pin(id, "1234".into(), "2222".into(), true).unwrap();
    e.clear_pin("1234".into()).unwrap();
    assert!(e.set_pin("9999".into()).is_err());
    assert!(e.set_pin_with_profiles("9999".into(), "[[1,\"1111\"]]".into()).is_err());
    let proofs = format!("[[1,\"1111\"],[{id},\"2222\"]]");
    e.set_pin_with_profiles("9999".into(), proofs).unwrap();
    assert!(e.verify_pin("9999".into()).unwrap());
    assert!(!e.verify_current_profile_access(1, "0000".into()).unwrap());
    assert!(e.verify_current_profile_access(1, "1111".into()).unwrap());
}

#[test]
fn perfil_padrao_e_traduzido_uma_vez_conforme_o_idioma() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    assert!(e.localize_default_profile("en-US".into()).unwrap());
    assert_eq!(e.profiles().unwrap()[0].name, "Default");
    // Já aplicado: não repete nem sobrescreve.
    assert!(!e.localize_default_profile("es-AR".into()).unwrap());
    assert_eq!(e.profiles().unwrap()[0].name, "Default");
}

#[test]
fn perfil_padrao_renomeado_pelo_usuario_nao_e_tocado() {
    let dir = tempfile::tempdir().unwrap(); let e = engine(dir.path());
    e.rename_profile(1, "Ana".into()).unwrap();
    assert!(!e.localize_default_profile("en-US".into()).unwrap());
    assert_eq!(e.profiles().unwrap()[0].name, "Ana");
}

struct CorridaProbe {
    engine: std::sync::Weak<Engine>,
    src: String,
    item: String,
    antigo: Mutex<Option<u64>>,
    resultado: Mutex<Vec<(&'static str, bool)>>,
    reentrou: std::sync::atomic::AtomicBool,
}
impl iptv_ffi::AccessListener for CorridaProbe {
    fn before_access_change(&self) -> bool {
        let e = self.engine.upgrade().unwrap();
        // Mudança já iniciada: o ticket antigo morreu e um pedido novo feito agora também não confirma.
        let antigo = self.antigo.lock().unwrap().unwrap();
        let novo = e.playback_request(MediaKind::Live, self.src.clone(), self.item.clone()).unwrap().access_ticket;
        let mut r = self.resultado.lock().unwrap();
        r.push(("antigo_no_inicio", e.confirm_playback(MediaKind::Live, self.src.clone(), self.item.clone(), antigo)));
        r.push(("novo_no_meio", e.confirm_playback(MediaKind::Live, self.src.clone(), self.item.clone(), novo)));
        true
    }
    fn after_access_change(&self, _: u64, _: bool) {
        // A parada é anunciada fora de access_gate: uma nova operação de acesso não pode travar.
        if !self.reentrou.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.engine.upgrade().unwrap().enable_all_sources().unwrap();
        }
    }
}

#[test]
fn mudanca_de_acesso_invalida_no_inicio_e_avisa_fora_da_trava() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let src = e.add_source_m3u_bytes("Lista".into(), M3U.as_bytes().to_vec()).unwrap();
    let item = e.items_page(MediaKind::Live, None, None, 10).unwrap().items[0].id.clone();
    let info = e.playback_request(MediaKind::Live, src.clone(), item.clone()).unwrap();
    assert!(e.confirm_playback(MediaKind::Live, src.clone(), item.clone(), info.access_ticket));
    let probe = Arc::new(CorridaProbe { engine: Arc::downgrade(&e), src: src.clone(), item: item.clone(),
        antigo: Mutex::new(Some(info.access_ticket)), resultado: Mutex::new(Vec::new()), reentrou: Default::default() });
    e.set_access_listener(Some(probe.clone()));
    e.enable_all_sources().unwrap();
    assert!(probe.reentrou.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(probe.resultado.lock().unwrap()[0..2], [("antigo_no_inicio", false), ("novo_no_meio", false)]);
    // Concluída a mudança, o ticket antigo continua morto e um pedido novo confirma.
    assert!(!e.confirm_playback(MediaKind::Live, src.clone(), item.clone(), info.access_ticket));
    e.set_access_listener(None);
    let novo = e.playback_request(MediaKind::Live, src.clone(), item.clone()).unwrap();
    assert!(e.confirm_playback(MediaKind::Live, src, item, novo.access_ticket));
}

// ------------------------------------------------------------------ áudio por perfil

#[test]
fn audio_por_perfil_no_nucleo_nativo_com_exportacao_remocao_e_regras_de_perfil() {
    use iptv_ffi::AudioPrefsInfo;
    let night = || AudioPrefsInfo { normalization: "night".into(), equalizer: "voice".into(), gain_db: 4 };
    let dir = tempfile::tempdir().unwrap();
    let e = engine(dir.path());
    let adult = e.snapshot().profile_id;
    let off = AudioPrefsInfo { normalization: "off".into(), equalizer: "flat".into(), gain_db: 0 };
    assert_eq!(e.audio_prefs(adult).unwrap(), off);
    let ana = e.add_profile("Ana".into()).unwrap();
    e.set_audio_prefs(ana, night()).unwrap();
    e.set_audio_prefs(adult, AudioPrefsInfo { normalization: "turbo".into(), equalizer: "flat".into(), gain_db: 99 }).unwrap();
    assert_eq!(e.audio_prefs(ana).unwrap(), night());
    assert_eq!(e.audio_prefs(adult).unwrap().gain_db, 12, "ganho fora da faixa é limitado e valor desconhecido volta ao padrão");
    assert_eq!(e.audio_prefs(adult).unwrap().normalization, "off");
    assert!(matches!(e.audio_prefs(999), Err(FfiError::NotFound { .. })));
    assert!(e.set_audio_prefs(999, night()).is_err());

    // exportação leva apenas perfis não neutros (pelo nome) e a importação o restaura em outra instalação
    let neutra = e.add_profile("Neutro".into()).unwrap();
    let json = e.export_config().unwrap();
    assert!(json.contains("audio_profiles") && json.contains("Ana"));
    assert!(!json.contains("Neutro"), "perfil neutro não deve ir na exportação");
    let _ = neutra;
    let dir2 = tempfile::tempdir().unwrap();
    let e2 = engine(dir2.path());
    let ana2 = e2.add_profile("ana".into()).unwrap();
    e2.import_config(json).unwrap();
    assert_eq!(e2.audio_prefs(ana2).unwrap(), night());
    assert_eq!(e2.audio_prefs(e2.snapshot().profile_id).unwrap().gain_db, 12);

    // remover o perfil apaga o áudio dele
    e.remove_profile(ana).unwrap();
    assert!(e.audio_prefs(ana).is_err());

    // perfil com PIN só é editado quando é o ativo
    e.set_pin("1234".into()).unwrap();
    let kid = e.add_profile("Criança".into()).unwrap();
    e.set_profile_pin(kid, "1234".into(), "4321".into(), true).unwrap();
    assert!(e.set_audio_prefs(kid, night()).is_err());
    assert_eq!(e.audio_prefs(kid).unwrap(), off);
    // perfil infantil ativo não edita
    let kid2 = e.add_profile("Pequeno".into()).unwrap();
    e.set_child_policy(kid2, ChildProfilePolicy { child: true, allowed: vec![] }, "1234".into()).unwrap();
    e.select_profile(kid2).unwrap();
    assert!(e.set_audio_prefs(kid2, night()).is_err());
    assert_eq!(e.audio_prefs(kid2).unwrap(), off);
    // com o PIN liberado (mesma regra única da fachada), perfil infantil também pode editar áudio
    assert!(call_web_unlock(&e, "1234"));
    e.set_audio_prefs(kid2, night()).unwrap();
    assert_eq!(e.audio_prefs(kid2).unwrap(), night());
}

fn call_web_unlock(e: &Engine, pin: &str) -> bool {
    e.web_call("unlock".into(), format!(r#"["{pin}"]"#)) == "b1"
}

#[test]
fn importacao_sem_o_campo_mantem_os_ajustes_do_aparelho() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    eng.set_allowed_cleartext_hosts(vec!["exemplo.invalid".into()]);
    eng.set_epg_shift_hours(2.0);
    // gaveta preparada pelo painel: só o idioma vazio
    eng.import_config(r#"{"version":1,"sources":[],"preferences":{"ui_language":""}}"#.into()).unwrap();
    let out: serde_json::Value = serde_json::from_str(&eng.export_config().unwrap()).unwrap();
    assert_eq!(out["preferences"]["epg_shift_hours"], 2.0);
    assert_eq!(out["preferences"]["allowed_cleartext_hosts"], serde_json::json!(["exemplo.invalid"]));
}
