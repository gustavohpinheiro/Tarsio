// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Trabalho de notas do IMDb de ponta a ponta: servidor local com bases `.gz` sintéticas,
//! catálogo no SQLite, cache, fila, índice local e atualização diferencial.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use iptv_core::model::{Category, CategoryKind, Source, SourceKind, Vod};
use iptv_core::secrets::MemorySecretStore;
use iptv_net::NetConfig;
use iptv_ratings::Kind;
use iptv_runtime::ratings::{ImdbMode, ImdbPlan, SETTING_BASE};
use iptv_runtime::Runtime;
use iptv_store::Catalog;

fn gz(text: &str) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

const AKAS: &str =
    "titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n\
tt0000001\t1\tO Grande Farol\tBR\tpt\t\\N\t\\N\t0\n";
const BASICS: &str = "tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n\
tt0000001\tmovie\tThe Lighthouse Keeper\tThe Lighthouse Keeper\t0\t1972\t\\N\t175\tCrime,Drama\n\
tt0000002\tmovie\tFrost\tFrost\t0\t1995\t\\N\t170\tCrime\n\
tt0000003\tmovie\tAlien\tAlien\t0\t1979\t\\N\t117\tHorror\n";

fn ratings(v: u32) -> String {
    format!(
        "tconst\taverageRating\tnumVotes\ntt0000001\t9.2\t{}\ntt0000002\t8.3\t700000\ntt0000003\t8.5\t900000\n",
        2_000_000 + v
    )
}

/// Estado do servidor falso: versão do arquivo de notas (muda a ETag) e contadores.
#[derive(Default)]
struct Srv {
    version: Mutex<u32>,
    full_gets: AtomicUsize,
    ratings_gets: AtomicUsize,
    not_modified: AtomicUsize,
    hold_get: Mutex<Option<Arc<(Mutex<(bool, bool)>, Condvar)>>>,
}

fn serve(state: Arc<Srv>) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}",
        server.server_addr().to_ip().unwrap().port()
    );
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let v = *state.version.lock().unwrap();
            let etag = format!("\"v{v}\"");
            let url = req.url().to_string();
            let is_head = req.method() == &tiny_http::Method::Head;
            let inm = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("If-None-Match"))
                .map(|h| h.value.to_string());
            let body = match url.as_str() {
                "/title.akas.tsv.gz" => gz(AKAS),
                "/title.basics.tsv.gz" => gz(BASICS),
                "/title.ratings.tsv.gz" => gz(&ratings(v)),
                _ => {
                    let _ = req.respond(tiny_http::Response::empty(404));
                    continue;
                }
            };
            let h = tiny_http::Header::from_bytes("ETag", etag.as_bytes()).unwrap();
            if is_head {
                let _ = req.respond(tiny_http::Response::empty(200).with_header(h));
            } else if url.contains("ratings") && inm.as_deref() == Some(etag.as_str()) {
                state.not_modified.fetch_add(1, Ordering::SeqCst);
                let _ = req.respond(tiny_http::Response::empty(304).with_header(h));
            } else {
                if url.contains("ratings") {
                    state.ratings_gets.fetch_add(1, Ordering::SeqCst);
                } else {
                    state.full_gets.fetch_add(1, Ordering::SeqCst);
                }
                // its own statement: `if let` would keep `hold_get` locked while waiting for the test
                let gate = state.hold_get.lock().unwrap().clone();
                if let Some(gate) = gate {
                    let (mtx, cv) = &*gate;
                    let mut g = mtx.lock().unwrap();
                    g.0 = true;
                    cv.notify_all();
                    while !g.1 {
                        g = cv.wait(g).unwrap();
                    }
                }
                let _ = req.respond(tiny_http::Response::from_data(body).with_header(h));
            }
        }
    });
    base
}

fn vod(id: &str, t: &str) -> Vod {
    Vod {
        id: id.into(),
        source_id: "s".into(),
        title: t.into(),
        cover: None,
        plot: None,
        year: None,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: Some("d".into()),
        url: format!("http://exemplo.invalid/{id}.mp4"),
    }
}

fn catalog(titles: &[(&str, &str)]) -> Catalog {
    Catalog {
        categories: vec![Category {
            id: "d".into(),
            name: "FILMES | DRAMA".into(),
            kind: CategoryKind::Vod,
            order: 0,
            hidden: false,
            locked: false,
        }],
        vod: titles.iter().map(|(i, t)| vod(i, t)).collect(),
        ..Catalog::default()
    }
}

fn open_with_catalog(dir: &std::path::Path, base: &str) -> Runtime {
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
            &catalog(&[
                ("1", "O Grande Farol (1972)"),
                ("2", "Frost"),
                ("3", "Sem Nada"),
            ]),
        )
        .unwrap();
        st.set_setting(SETTING_BASE, base).unwrap();
    });
    rt
}

fn wait(rt: &Runtime) {
    assert!(rt.wait_idle(Duration::from_secs(30)));
}

fn rating_of(rt: &Runtime, title: &str) -> Option<(u16, u32)> {
    rt.read(|s| s.imdb_for(Kind::Movie, title, None))
        .unwrap()
        .map(|r| (r.rating10, r.votes))
}

#[test]
fn primeira_vez_completa_depois_so_notas_e_novos_pelo_indice() {
    let state = Arc::new(Srv::default());
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    let st = rt.imdb_status();
    assert_eq!((st.ratings, st.queue, st.index_bytes), (0, 3, 0));

    // 1) primeira vez: passagem completa (3 arquivos) e índice local gravado
    assert_eq!(
        rt.imdb_user_plan(false),
        ImdbPlan {
            redo: false,
            full: true,
            local: false,
            ratings: true
        }
    );
    rt.imdb_start(false);
    wait(&rt);
    let st = rt.imdb_status();
    assert_eq!(st.state.error, None);
    assert_eq!(
        (st.ratings, st.queue),
        (2, 0),
        "'Sem Nada' vai ao cache negativo, não à fila"
    );
    assert!(st.index_bytes > 0, "índice local gravado");
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 2, "akas + basics");
    assert_eq!(state.ratings_gets.load(Ordering::SeqCst), 1);
    assert_eq!(
        rating_of(&rt, "O Grande Farol (1972)"),
        Some((92, 2_000_000))
    );
    assert_eq!(rating_of(&rt, "Sem Nada"), None);

    // 2) de novo: nada novo e notas iguais -> só "304", nenhum corpo
    rt.imdb_start(false);
    wait(&rt);
    assert!(rt.imdb_status().state.up_to_date);
    assert_eq!(state.not_modified.load(Ordering::SeqCst), 1);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 2);
    assert_eq!(state.ratings_gets.load(Ordering::SeqCst), 1);

    // 3) item novo no catálogo: fila 1, casado pelo índice local SEM rede
    rt.write(|s| {
        s.refresh_source(
            "s",
            &catalog(&[
                ("1", "O Grande Farol (1972)"),
                ("2", "Frost"),
                ("3", "Sem Nada"),
                ("4", "Alien"),
            ]),
        )
        .unwrap()
    });
    assert_eq!(rt.imdb_status().queue, 1);
    let plan = rt.imdb_user_plan(false);
    assert!(plan.local && !plan.full);
    rt.imdb_start(false);
    wait(&rt);
    assert_eq!(rating_of(&rt, "Alien"), Some((85, 900_000)));
    assert_eq!(rt.imdb_status().queue, 0);
    assert_eq!(
        state.full_gets.load(Ordering::SeqCst),
        2,
        "nenhum download grande"
    );
    // já casado antes: continua igual (nunca re-casa sozinho)
    assert_eq!(rating_of(&rt, "Frost"), Some((83, 700_000)));

    // 4) as notas mudam no IMDb: só title.ratings é baixado e só nota/votos mudam
    *state.version.lock().unwrap() = 7;
    rt.imdb_start(false);
    wait(&rt);
    assert_eq!(state.ratings_gets.load(Ordering::SeqCst), 2);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 2);
    assert_eq!(
        rating_of(&rt, "O Grande Farol (1972)"),
        Some((92, 2_000_007))
    );

    // 5) "Refazer casamento": apaga cache e índice e refaz a passagem completa
    assert!(rt.imdb_user_plan(true).full);
    rt.imdb_start(true);
    wait(&rt);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 4);
    assert_eq!(state.ratings_gets.load(Ordering::SeqCst), 3);
    assert_eq!(rt.imdb_status().ratings, 3);
}

#[test]
fn politica_automatica() {
    let state = Arc::new(Srv::default());
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    assert!(rt.imdb_auto_check(), "a primeira importação é automática");
    wait(&rt);
    assert_eq!(rt.imdb_auto_plan(), ImdbPlan::default(), "recém atualizado");
    assert!(!rt.imdb_auto_check());
    rt.write(|s| s.set_setting("imdb.resume_plan", "full").unwrap());
    assert!(rt.imdb_status().resume_pending);
    assert!(rt.imdb_auto_plan().full, "retoma mesmo antes do prazo de 30 dias");
    rt.write(|s| s.set_setting("imdb.resume_plan", "redo").unwrap());
    assert!(rt.imdb_auto_plan().redo, "retoma também o pedido de refazer");
    rt.write(|s| s.set_setting("imdb.resume_plan", "").unwrap());
    assert!(!rt.imdb_status().resume_pending);

    // passou uma semana: só o diferencial (nunca a passagem completa)
    rt.write(|s| s.set_setting("imdb.checked_at", "1000").unwrap());
    let p = rt.imdb_auto_plan();
    assert!(p.ratings && !p.full && !p.redo);
    *state.version.lock().unwrap() = 3;
    assert!(rt.imdb_auto_check());
    wait(&rt);
    assert_eq!(state.ratings_gets.load(Ordering::SeqCst), 2);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 2);

    // desligado nas configurações
    rt.imdb_set_auto(false);
    rt.write(|s| s.set_setting("imdb.checked_at", "1000").unwrap());
    assert_eq!(rt.imdb_auto_plan(), ImdbPlan::default());
}

#[test]
fn reabrir_preserva_recuo_da_retomada() {
    let state = Arc::new(Srv::default());
    let base = serve(state);
    let dir = tempfile::tempdir().unwrap();
    {
        let rt = open_with_catalog(dir.path(), &base);
        rt.write(|s| {
            s.set_setting("imdb.resume_plan", "full").unwrap();
            s.set_setting("imdb.attempt_failures", "3").unwrap();
        });
    }
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    assert!(rt.imdb_status().resume_pending);
    assert_eq!(rt.read(|s| s.get_setting("imdb.attempt_failures").unwrap()), Some("3".to_owned()));
}

#[test]
fn pausa_preserva_plano_e_cancelamento_adianta_proxima_janela() {
    let state = Arc::new(Srv::default());
    let base = serve(state);
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.write(|s| s.set_setting("imdb.resume_plan", "full").unwrap());
    rt.imdb_pause();
    assert!(rt.imdb_status().resume_pending);
    assert!(rt.imdb_auto_plan().full);
    rt.imdb_cancel();
    assert!(rt.imdb_status().resume_pending);
    assert_eq!(rt.imdb_auto_plan(), ImdbPlan::default());
    drop(rt);
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    assert_eq!(rt.imdb_auto_plan(), ImdbPlan::default());
    rt.write(|s| s.set_setting("imdb.cancel_until", "1").unwrap());
    assert!(rt.imdb_auto_plan().full);
}

#[test]
fn pular_download_reserva_plano_sem_desligar_automatico() {
    let state = Arc::new(Srv::default());
    let base = serve(state);
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.imdb_schedule(true);
    rt.imdb_schedule(false);
    assert!(rt.imdb_status().auto_enabled);
    assert!(rt.imdb_status().resume_pending);
    assert!(rt.imdb_auto_plan().redo);
    drop(rt);
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    assert!(rt.imdb_auto_plan().redo);
}

#[test]
fn falha_com_plano_salvo_respeita_recuo_e_pausa_nao_incrementa() {
    let base = serve(Arc::new(Srv::default()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.dispatch(iptv_app::action::Action::Tick { now_ms: 200_000 });
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    rt.write(|s| {
        s.set_setting("imdb.resume_plan", "full").unwrap();
        s.set_setting("imdb.attempt_at", &now_ms.to_string()).unwrap();
        s.set_setting("imdb.attempt_failures", "1").unwrap();
    });
    assert!(!rt.imdb_maintenance_check());
    let old = now_ms - 901_000;
    rt.write(|s| { s.set_setting("imdb.attempt_at", &old.to_string()).unwrap(); });
    assert!(!rt.imdb_maintenance_check_with_playback(true));
    assert!(rt.imdb_maintenance_check());
    rt.imdb_pause();
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert_eq!(rt.read(|s| s.get_setting("imdb.attempt_failures").unwrap()).as_deref(), Some("1"));
    assert_eq!(rt.read(|s| s.get_setting("imdb.attempt_at").unwrap()).as_deref(), Some(old.to_string().as_str()));
    assert!(rt.imdb_status().state.paused_by_player);
}

#[test]
fn desligar_automatico_interrompe_trabalho_automatico_sem_apagar_plano() {
    let state = Arc::new(Srv::default());
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    *state.hold_get.lock().unwrap() = Some(Arc::clone(&gate));
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    assert!(rt.imdb_auto_check());
    {
        let (mtx, cv) = &*gate;
        let mut g = mtx.lock().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !g.0 {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!left.is_zero(), "Srv nunca recebeu GET do trabalho automatico");
            g = cv.wait_timeout(g, left).unwrap().0;
        }
    }
    rt.imdb_set_auto(false);
    *state.hold_get.lock().unwrap() = None;
    {
        let (mtx, cv) = &*gate;
        let mut g = mtx.lock().unwrap();
        g.1 = true;
        cv.notify_all();
    }
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert!(!rt.imdb_status().auto_enabled);
    assert!(rt.imdb_status().resume_pending);
}

#[test]
fn trabalho_automatico_concluido_antes_de_desligar_limpa_retomada() {
    let base = serve(Arc::new(Srv::default()));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    assert!(rt.imdb_auto_check());
    assert!(rt.wait_idle(Duration::from_secs(30)));
    rt.imdb_set_auto(false);
    assert!(rt.wait_idle(Duration::from_secs(30)));
    assert!(!rt.imdb_status().auto_enabled);
    assert!(!rt.imdb_status().resume_pending);
}

#[test]
fn sem_indice_itens_novos_disparam_passagem_completa() {
    let state = Arc::new(Srv::default());
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.imdb_set_index_enabled(false);
    rt.imdb_start(false);
    wait(&rt);
    assert_eq!(
        rt.imdb_status().index_bytes,
        0,
        "sem índice (como na Samsung)"
    );

    // Itens novos são casados depois da atualização diária das notas.
    let many: Vec<(String, String)> = (0..30)
        .map(|i| (format!("n{i}"), format!("Novo Filme {i}")))
        .collect();
    let refs: Vec<(&str, &str)> = many.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    rt.write(|s| s.refresh_source("s", &catalog(&refs)).unwrap());
    rt.write(|s| s.set_setting("imdb.checked_at", "1000").unwrap());
    assert!(!rt.imdb_auto_plan().full, "passagem recente deve respeitar 30 dias");
    rt.write(|s| s.set_setting("imdb.full_at", "1000").unwrap());
    let p = rt.imdb_auto_plan();
    assert!(p.full);
    assert!(p.ratings && !p.local);
    // Fila pequena espera o mínimo automático.
    rt.write(|s| s.refresh_source("s", &catalog(&refs[..5])).unwrap());
    assert!(!rt.imdb_auto_plan().full);
    // mas o usuário pode pedir quando quiser
    assert!(rt.imdb_user_plan(false).full);
}

#[test]
fn casa_agora_o_que_esta_na_tela_com_o_indice() {
    let state = Arc::new(Srv::default());
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.imdb_start(false);
    wait(&rt);
    let st0 = rt.imdb_status();
    assert_eq!(
        (st0.state.error.clone(), st0.index_bytes > 0),
        (None, true),
        "{st0:?}"
    );
    rt.write(|s| {
        s.refresh_source(
            "s",
            &catalog(&[
                ("1", "O Grande Farol (1972)"),
                ("4", "Alien"),
                ("5", "Outro Novo Filme"),
            ]),
        )
        .unwrap()
    });
    let visible = rt
        .read(|s| s.ratings_needed_for("s", CategoryKind::Vod, &["4".to_string()]))
        .unwrap();
    assert_eq!(rt.imdb_match_now(visible).unwrap(), 1);
    assert_eq!(rating_of(&rt, "Alien"), Some((85, 900_000)));
    // a fila ainda tem o outro (não visto); o visto não volta
    assert_eq!(rt.imdb_status().queue, 1);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 2);
}

#[test]
fn erro_de_rede_vira_mensagem() {
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), "http://127.0.0.1:9");
    rt.imdb_start(false);
    wait(&rt);
    let st = rt.imdb_status();
    assert!(st.state.error.is_some());
    assert_eq!(st.state.mode, ImdbMode::Idle);
    assert_eq!(st.ratings, 0);
    assert!(st.resume_pending);
    assert_eq!(rt.read(|s| s.get_setting("imdb.attempt_failures").unwrap()).as_deref(), Some("1"));
    rt.dispatch(iptv_app::action::Action::Tick { now_ms: 200_000 });
    assert!(!rt.imdb_maintenance_check());
    assert!(!rt.imdb_auto_check());
}

#[test]
fn negativos_anteriores_ao_conjunto_voltam_uma_vez() {
    let state = Arc::new(Srv::default());
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.imdb_set_index_enabled(false);
    rt.imdb_start(false); wait(&rt);
    let many: Vec<(String, String)> = (0..30).map(|i| (format!("n{i}"), format!("Novo Filme {i}"))).collect();
    let refs: Vec<(&str, &str)> = many.iter().map(|(a,b)| (a.as_str(), b.as_str())).collect();
    rt.write(|s| {
        s.refresh_source("s", &catalog(&refs)).unwrap();
        let keys: Vec<_> = s.ratings_needed().unwrap().keys().collect();
        s.merge_imdb_matches(&[], &keys, 500).unwrap();
        s.set_setting("imdb.full_at", "1000").unwrap();
        s.set_setting("imdb.checked_at", "1000").unwrap();
        // Instalação antiga ainda não gravou a versão do conjunto.
        s.set_setting("imdb.dataset_at", "").unwrap();
    });
    assert_eq!(rt.imdb_status().queue, 0);
    assert!(rt.imdb_auto_check()); wait(&rt);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 4);
    rt.write(|s| s.set_setting("imdb.checked_at", "1000").unwrap());
    assert!(rt.imdb_auto_check()); wait(&rt);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 4);
}

#[test]
fn verifica_conjunto_mesmo_se_todas_as_tentativas_forem_negativas() {
    let state = Arc::new(Srv::default());
    let base = serve(Arc::clone(&state));
    let dir = tempfile::tempdir().unwrap();
    let rt = open_with_catalog(dir.path(), &base);
    rt.write(|s| s.refresh_source("s", &catalog(&[("1", "Sem Correspondência")])).unwrap());
    rt.imdb_start(false); wait(&rt);
    assert_eq!(rt.imdb_status().ratings, 0);
    assert!(rt.imdb_status().updated_at.is_some());
    *state.version.lock().unwrap() = 1;
    rt.write(|s| s.set_setting("imdb.checked_at", "1000").unwrap());
    assert!(rt.imdb_auto_check()); wait(&rt);
    assert_eq!(state.ratings_gets.load(Ordering::SeqCst), 2);
    assert_eq!(state.full_gets.load(Ordering::SeqCst), 2);
}
