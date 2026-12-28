// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes do redutor e dos seletores pela API pública.

use std::sync::Arc;

use iptv_app::action::Action;
use iptv_app::effect::Effect;
use iptv_app::focus::ZoneId;
use iptv_app::i18n::{t, Lang};
use iptv_app::keys::Key;
use iptv_app::onboarding::Step;
use iptv_app::reduce::reduce;
use iptv_app::selectors::{self, focus_grid};
use iptv_app::sessions::SessionId;
use iptv_app::state::{AppState, Notice, Screen};
use iptv_core::model::{Channel, Source, SourceKind};

fn canal(n: u32) -> Channel {
    Channel {
        id: format!("c{n}"),
        source_id: "s1".into(),
        name: format!("Canal {n}"),
        number: Some(n),
        logo: None,
        group: None,
        category_id: None,
        tvg_id: None,
        tvg_name: None,
        tvg_shift: None,
        url: format!("http://exemplo.invalid/{n}.m3u8"),
        catchup: None,
        options: Default::default(),
    }
}

fn fonte(id: &str, refresh: Option<u32>) -> Source {
    Source {
        id: id.into(),
        name: format!("Fonte {id}"),
        kind: SourceKind::M3uUrl,
        url: format!("http://exemplo.invalid/{id}.m3u"),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: refresh,
    }
}

/// Estado já pronto: assistente concluído, uma fonte, página com `n` canais na tela Ao vivo.
fn pronto(n: u32, total: usize) -> AppState {
    let mut s = AppState::default();
    reduce(&mut s, Action::AddSource(fonte("s1", None)));
    reduce(&mut s, Action::OnboardingSkip);
    reduce(&mut s, Action::Navigate(Screen::Live));
    carregar(&mut s, 0, total, (1..=n).map(canal).collect());
    s
}

fn carregar(s: &mut AppState, page: usize, total: usize, channels: Vec<Channel>) {
    let seq = s.catalog.seq;
    reduce(
        s,
        Action::PageLoaded {
            seq,
            page,
            total,
            channels,
        },
    );
}

fn key(s: &mut AppState, k: Key) -> Vec<Effect> {
    reduce(s, Action::Key(k))
}

#[test]
fn t_fluxo_onboarding_no_redutor() {
    let mut s = AppState::default();
    assert_eq!(s.screen, Screen::Onboarding);
    assert_eq!(s.onboarding.step, Step::Welcome);
    reduce(&mut s, Action::OnboardingNext); // idioma
    reduce(&mut s, Action::OnboardingNext); // fonte
    assert_eq!(s.onboarding.step, Step::AddSource);
    // adicionar a fonte avança o passo e dispara persistência + busca (ação do usuário)
    let fx = reduce(&mut s, Action::AddSource(fonte("s1", None)));
    assert_eq!(s.onboarding.step, Step::Done);
    assert!(fx.iter().any(|e| matches!(e, Effect::FetchSource { .. })));
    assert!(fx.iter().any(|e| matches!(e, Effect::PersistSources(_))));
    let fx = reduce(&mut s, Action::OnboardingNext); // concluir
    assert_eq!(s.screen, Screen::Home);
    assert!(s.settings.onboarding_completed);
    assert!(fx.iter().any(|e| matches!(e, Effect::PersistSettings(_))));
}

#[test]
fn t_estado_vazio_explica_fontes() {
    let mut s = AppState::default();
    reduce(&mut s, Action::OnboardingSkip);
    assert_eq!(s.screen, Screen::Home);
    let e = selectors::empty_state(&s).expect("sem fontes deve haver estado vazio");
    assert_eq!(e.title_key, "empty.title");
    let frases = [
        (Lang::PtBr, "lista própria e legítima", "Listas"),
        (Lang::En, "own legitimate playlist", "Playlists"),
        (Lang::Es, "propia lista legítima", "Listas"),
    ];
    for (lang, nao_fornece, onde) in frases {
        assert!(
            t(lang, e.body_key.unwrap()).contains(nao_fornece),
            "{lang:?}"
        );
        let hint = t(lang, e.hint_key.unwrap());
        assert!(hint.contains(onde) && hint.contains("M3U"), "{lang:?}");
    }
    // com fonte, o vazio deixa de ser "sem fonte"
    reduce(&mut s, Action::AddSource(fonte("s1", None)));
    assert_eq!(selectors::empty_state(&s), None); // Home com fonte
    reduce(&mut s, Action::Navigate(Screen::Live));
    carregar(&mut s, 0, 0, vec![]);
    assert_eq!(
        selectors::empty_state(&s).map(|e| e.title_key),
        Some("empty.no_results")
    );
}

#[test]
fn navegacao_menu_conteudo_e_reproducao() {
    let mut s = pronto(3, 3);
    assert_eq!(s.screen, Screen::Live);
    assert_eq!(focus_grid(&s).zones[s.focus.zone].id, ZoneId::Content);
    key(&mut s, Key::Down);
    assert_eq!(selectors::focused_channel(&s).unwrap().id, "c2");
    // OK toca o canal focado e abre o player
    let fx = key(&mut s, Key::Ok);
    assert_eq!(s.screen, Screen::Player);
    assert!(
        matches!(&fx[..], [Effect::Play { session: SessionId(0), request }] if request.url.ends_with("/2.m3u8"))
    );
    // Back fecha a sessão e volta à tela anterior
    let fx = key(&mut s, Key::Back);
    assert_eq!(s.screen, Screen::Live);
    assert_eq!(
        fx,
        vec![Effect::Stop {
            session: SessionId(0)
        }]
    );
    // Left leva ao menu; OK em "Busca" navega
    key(&mut s, Key::Left);
    for _ in 0..5 {
        key(&mut s, Key::Down);
    }
    key(&mut s, Key::Ok);
    assert_eq!(s.screen, Screen::Search);
}

#[test]
fn paginacao_pela_borda_da_grade() {
    let mut s = pronto(2, 5); // tamanho de página 50 -> 1 página
    assert!(key(&mut s, Key::Down).is_empty());
    assert!(key(&mut s, Key::Down).is_empty()); // borda, mas sem próxima página

    reduce(&mut s, Action::SetLightMode(true)); // página de 20
    assert_eq!(s.settings.effective_page_size(), 20);
    carregar(&mut s, 0, 45, (1..=2).map(canal).collect());
    assert_eq!(selectors::page_info(&s).pages, 3);
    key(&mut s, Key::Down);
    let fx = key(&mut s, Key::Down); // borda inferior -> próxima página
    assert!(matches!(
        &fx[..],
        [Effect::LoadPage {
            page: 1,
            page_size: 20,
            ..
        }]
    ));
    // resposta velha (seq antigo) é descartada
    let old = s.catalog.seq - 1;
    reduce(
        &mut s,
        Action::PageLoaded {
            seq: old,
            page: 9,
            total: 1,
            channels: vec![],
        },
    );
    assert_eq!(s.catalog.page, 0);
    carregar(&mut s, 1, 45, vec![canal(21), canal(22)]);
    assert_eq!(s.catalog.page, 1);
    assert_eq!(s.focus.index, 0);
    // borda superior -> página anterior, foco no fim
    let fx = key(&mut s, Key::Up);
    assert!(matches!(&fx[..], [Effect::LoadPage { page: 0, .. }]));
    carregar(&mut s, 0, 45, (1..=3).map(canal).collect());
    assert_eq!(s.focus.index, 2);
}

#[test]
fn t_modo_leve_recarrega_com_pagina_menor() {
    let mut s = pronto(3, 3);
    let fx = reduce(&mut s, Action::SetLightMode(true));
    assert!(fx.contains(&Effect::PersistSettings(Box::new(s.settings.clone()))));
    assert!(fx.iter().any(|e| matches!(
        e,
        Effect::LoadPage {
            page: 0,
            page_size: 20,
            ..
        }
    )));
    assert!(!selectors::logos_enabled(&s));
    // repetir o mesmo valor é no-op
    assert!(reduce(&mut s, Action::SetLightMode(true)).is_empty());
}

#[test]
fn t_remapeamento_no_redutor() {
    let mut s = pronto(3, 3);
    // código 183 desconhecido: nada acontece
    let antes = s.clone();
    assert!(reduce(&mut s, Action::KeyCode(183)).is_empty());
    assert_eq!(s, antes);
    reduce(
        &mut s,
        Action::RemapKey {
            code: 183,
            key: Key::Down,
        },
    );
    reduce(&mut s, Action::KeyCode(183));
    assert_eq!(s.focus.index, 1);
    reduce(&mut s, Action::KeyCode(19)); // DPAD_UP padrão
    assert_eq!(s.focus.index, 0);
    reduce(&mut s, Action::ResetKeys);
    assert!(reduce(&mut s, Action::KeyCode(183)).is_empty());
    assert_eq!(s.focus.index, 0);
}

#[test]
fn digitos_numero_de_canal_e_tempo_limite() {
    let mut s = pronto(3, 3);
    reduce(&mut s, Action::Tick { now_ms: 10_000 });
    reduce(&mut s, Action::Key(Key::Digit(1)));
    reduce(&mut s, Action::Key(Key::Digit(2)));
    assert_eq!(selectors::channel_entry_text(&s), Some("12"));
    // antes do prazo nada acontece
    assert!(reduce(&mut s, Action::Tick { now_ms: 11_499 }).is_empty());
    let fx = reduce(
        &mut s,
        Action::Tick {
            now_ms: 11_500,
        },
    );
    assert_eq!(fx, vec![Effect::ResolveChannel { number: 12 }]);
    assert_eq!(selectors::channel_entry_text(&s), None);
    // número inexistente -> aviso; existente -> toca
    reduce(
        &mut s,
        Action::ChannelResolved {
            number: 12,
            channel: None,
        },
    );
    assert_eq!(s.notice, Some(Notice::ChannelNotFound { number: 12 }));
    let fx = reduce(
        &mut s,
        Action::ChannelResolved {
            number: 2,
            channel: Some(canal(2)),
        },
    );
    assert!(matches!(&fx[..], [Effect::Play { .. }]));
    // OK confirma imediatamente; Back cancela
    reduce(&mut s, Action::Key(Key::Digit(3)));
    reduce(&mut s, Action::Key(Key::Back));
    assert_eq!(selectors::channel_entry_text(&s), None);
    reduce(&mut s, Action::Key(Key::Digit(7)));
    let fx = key(&mut s, Key::Ok);
    assert_eq!(fx, vec![Effect::ResolveChannel { number: 7 }]);
}

#[test]
fn ultimo_canal_e_troca_por_chup_chdown() {
    let mut s = pronto(3, 3);
    key(&mut s, Key::Ok); // toca c1
    key(&mut s, Key::ChUp); // c2
    key(&mut s, Key::ChUp); // c3
    assert_eq!(selectors::active_session(&s).unwrap().channel.id, "c3");
    key(&mut s, Key::ChUp); // volta circular a c1
    assert_eq!(selectors::active_session(&s).unwrap().channel.id, "c1");
    key(&mut s, Key::ChDown); // c3
    assert_eq!(s.last_channel.as_ref().unwrap().id, "c1");
    let fx = key(&mut s, Key::LastChannel); // alterna para c1
    assert!(matches!(&fx[..], [Effect::Play { request, .. }] if request.url.ends_with("/1.m3u8")));
    assert_eq!(s.last_channel.as_ref().unwrap().id, "c3");
    assert_eq!(s.sessions.len(), 1);
}

#[test]
fn sessao_anonima_preserva_ultimo_canal_ao_entrar_e_sair() {
    let mut core = iptv_app::Core::new(pronto(3, 3));
    core.dispatch(Action::Key(Key::Ok));
    core.dispatch(Action::Key(Key::ChUp));
    assert_eq!(core.snapshot().last_channel.as_ref().unwrap().id, "c1");
    core.set_anonymous(true);
    core.dispatch(Action::Key(Key::ChUp));
    assert_eq!(core.snapshot().last_channel.as_ref().unwrap().id, "c2");
    core.dispatch(Action::Key(Key::LastChannel));
    assert_eq!(core.snapshot().last_channel.as_ref().unwrap().id, "c3");
    core.set_anonymous(false);
    core.dispatch(Action::Key(Key::ChUp));
    assert_eq!(core.snapshot().last_channel.as_ref().unwrap().id, "c1");
    let removed = core.take_last_channel("s1", "c1").unwrap();
    assert!(core.snapshot().last_channel.is_none());
    core.restore_last_channel(removed);
    assert_eq!(core.snapshot().last_channel.as_ref().unwrap().id, "c1");
}

#[test]
fn t_quinta_sessao_recusada_no_redutor() {
    let mut s = pronto(5, 5);
    for n in 1..=4 {
        let fx = reduce(&mut s, Action::AddSession(canal(n)));
        assert!(matches!(&fx[..], [Effect::Play { .. }]));
    }
    let fx = reduce(&mut s, Action::AddSession(canal(5)));
    assert!(fx.is_empty());
    assert_eq!(s.notice, Some(Notice::SessionLimit));
    assert_eq!(s.sessions.len(), 4);
    assert_eq!(
        selectors::notice_text(&s),
        Some("Limite de 4 reproduções simultâneas atingido.")
    );
    // o aviso some na próxima ação do usuário
    reduce(&mut s, Action::CloseSession(SessionId(0)));
    assert_eq!(s.notice, None);
    assert_eq!(s.sessions.len(), 3);
}

#[test]
fn pareamento_importa_configuracao() {
    let mut s = pronto(1, 1);
    reduce(&mut s, Action::Tick { now_ms: 1_000 });
    let fx = reduce(&mut s, Action::StartPairing);
    assert_eq!(fx, vec![Effect::GeneratePairingToken]);
    let fx = reduce(
        &mut s,
        Action::PairingTokenReady {
            token: "042042".into(),
        },
    );
    assert!(matches!(&fx[..], [Effect::StartPairingServer { token, .. }] if token == "042042"));
    assert_eq!(selectors::pairing_code(&s), Some("042042"));

    let json = r#"{"version":1,"sources":[{"id":"nova","name":"Nova","kind":"m3u_url",
        "url":"http://exemplo.invalid/n.m3u","username":null,"user_agent":null,
        "refresh_hours":null,"secret_required":false}],
        "preferences":{"ui_language":"en","epg_shift_hours":2.0}}"#;
    // token errado não importa nada
    let fx = reduce(
        &mut s,
        Action::PairingPayloadReceived {
            token: "000000".into(),
            json: json.into(),
        },
    );
    assert!(fx.is_empty());
    assert_eq!(s.notice, Some(Notice::PairingInvalid));
    assert_eq!(s.sources.len(), 1);
    // token certo
    let fx = reduce(
        &mut s,
        Action::PairingPayloadReceived {
            token: "042042".into(),
            json: json.into(),
        },
    );
    assert_eq!(s.sources.len(), 2);
    assert_eq!(s.settings.language, Lang::En);
    assert_eq!(s.notice, Some(Notice::ConfigImported { sources: 1 }));
    assert!(s.pairing.is_none());
    assert!(fx.contains(&Effect::StopPairingServer));
    assert!(
        !fx.iter().any(Effect::is_network),
        "import não busca sozinho"
    );
    // token de uso único
    let fx = reduce(
        &mut s,
        Action::PairingPayloadReceived {
            token: "042042".into(),
            json: json.into(),
        },
    );
    assert!(fx.is_empty());
}

#[test]
fn pareamento_expira_no_tick() {
    let mut s = pronto(1, 1);
    reduce(&mut s, Action::Tick { now_ms: 1_000 });
    reduce(
        &mut s,
        Action::PairingTokenReady {
            token: "111111".into(),
        },
    );
    let fx = reduce(
        &mut s,
        Action::Tick {
            now_ms: 1_000 + 5 * 60_000,
        },
    );
    assert_eq!(fx, vec![Effect::StopPairingServer]);
    assert_eq!(s.notice, Some(Notice::PairingExpired));
    assert!(s.pairing.is_none());
}

// ------------------------------------------------- determinismo e rede

fn roteiro() -> Vec<Action> {
    vec![
        Action::Tick { now_ms: 5 },
        Action::OnboardingNext,
        Action::AddSource(fonte("s1", Some(2))),
        Action::SourceFetched {
            source_id: "s1".into(),
            bytes: Arc::from(&b"#EXTM3U\n"[..]),
        },
        Action::PlaylistParsed {
            source_id: "s1".into(),
            channels: 3,
            warnings: 0,
        },
        Action::OnboardingSkip,
        Action::Navigate(Screen::Live),
        Action::PageLoaded {
            seq: 2,
            page: 0,
            total: 3,
            channels: (1..=3).map(canal).collect(),
        },
        Action::Key(Key::Down),
        Action::KeyCode(23),
        Action::Key(Key::ChUp),
        Action::Key(Key::Digit(2)),
        Action::Tick { now_ms: 4_000 },
        Action::AddSession(canal(3)),
        Action::SetLanguage(Lang::Es),
        Action::SetSearchQuery("can".into()),
        Action::Key(Key::Back),
        Action::Tick {
            now_ms: 3_600_000 * 2,
        },
    ]
}

#[test]
fn determinismo_mesma_sequencia_mesmo_estado() {
    let run = || {
        let mut s = AppState::default();
        let mut todos = Vec::new();
        for a in roteiro() {
            todos.push(reduce(&mut s, a));
        }
        (s, todos)
    };
    let (s1, fx1) = run();
    let (s2, fx2) = run();
    assert_eq!(s1, s2);
    assert_eq!(fx1, fx2);
}

#[test]
fn nenhum_efeito_de_rede_sem_usuario_ou_agendamento() {
    // resultados de efeitos e eventos de plataforma jamais geram FetchSource
    let mut base = pronto(3, 3);
    reduce(&mut base, Action::Tick { now_ms: 50 });
    let resultados = vec![
        Action::SettingsLoaded(Box::default()),
        Action::SourcesLoaded(vec![fonte("s1", Some(2)), fonte("s2", Some(2))]),
        Action::SourceFetched {
            source_id: "s1".into(),
            bytes: Arc::from(&b"x"[..]),
        },
        Action::SourceFetchFailed {
            source_id: "s1".into(),
        },
        Action::PlaylistParsed {
            source_id: "s1".into(),
            channels: 1,
            warnings: 0,
        },
        Action::PageLoaded {
            seq: 1,
            page: 0,
            total: 0,
            channels: vec![],
        },
        Action::ChannelResolved {
            number: 1,
            channel: Some(canal(1)),
        },
        Action::PairingTokenReady {
            token: "123456".into(),
        },
        Action::PairingPayloadReceived {
            token: "123456".into(),
            json: "{}".into(),
        },
        Action::PlaybackFailed {
            session: SessionId(0),
        },
    ];
    for a in resultados {
        assert!(!a.is_user_initiated(), "{a:?}");
        let mut s = base.clone();
        let fx = reduce(&mut s, a.clone());
        assert!(!fx.iter().any(Effect::is_network), "{a:?} -> {fx:?}");
    }
    // Tick sem atualização vencida não faz rede; fonte sem `refresh_hours` nunca é agendada
    let mut s = base.clone();
    reduce(
        &mut s,
        Action::SourcesLoaded(vec![fonte("a", None), fonte("b", Some(2))]),
    );
    let t0 = s.now_ms;
    assert!(reduce(
        &mut s,
        Action::Tick {
            now_ms: t0 + 119 * 60_000
        }
    )
    .is_empty());
    let fx = reduce(
        &mut s,
        Action::Tick {
            now_ms: t0 + 120 * 60_000,
        },
    );
    assert!(matches!(&fx[..], [Effect::FetchSource { source }] if source.id == "b"));
    // e só uma vez por vencimento
    assert!(reduce(
        &mut s,
        Action::Tick {
            now_ms: t0 + 120 * 60_000 + 1
        }
    )
    .is_empty());
    // rede só por intenção explícita
    let fx = reduce(&mut s, Action::RefreshSource("a".into()));
    assert!(matches!(&fx[..], [Effect::FetchSource { .. }]));
}

#[test]
fn relogio_logico_nunca_retrocede_e_fonte_xtream_nao_vira_m3u() {
    let mut s = pronto(1, 1);
    reduce(&mut s, Action::Tick { now_ms: 100 });
    reduce(&mut s, Action::Tick { now_ms: 50 });
    assert_eq!(s.now_ms, 100);
    let mut x = fonte("x", None);
    x.kind = SourceKind::Xtream;
    reduce(&mut s, Action::AddSource(x));
    let fx = reduce(
        &mut s,
        Action::SourceFetched {
            source_id: "x".into(),
            bytes: Arc::from(&b"{}"[..]),
        },
    );
    assert!(fx.is_empty());
}

#[test]
fn atualizacao_automatica_aguarda_ociosidade_no_menu() {
    let mut s = pronto(1, 1);
    reduce(&mut s, Action::SourcesLoaded(vec![fonte("auto", Some(6))]));
    reduce(&mut s, Action::Tick { now_ms: 6 * 3_600_000 - 60_000 });
    reduce(&mut s, Action::Key(Key::Down));
    let busy = reduce(&mut s, Action::Tick { now_ms: 6 * 3_600_000 });
    assert!(!busy.iter().any(Effect::is_network));
    let idle = reduce(&mut s, Action::Tick { now_ms: 6 * 3_600_000 + 120_000 });
    assert!(idle.iter().any(Effect::is_network));
}

#[test]
fn agenda_padrao_de_vinte_e_quatro_horas_aguarda_fechar_player() {
    let mut s = pronto(1, 1);
    reduce(
        &mut s,
        Action::SourcesLoaded(vec![fonte("auto", None), fonte("manual", Some(0))]),
    );
    s.screen = Screen::Player;
    assert!(!reduce(
        &mut s,
        Action::Tick {
            now_ms: 24 * 3_600_000
        }
    )
    .iter()
    .any(Effect::is_network));
    s.screen = Screen::Home;
    let effects = reduce(
        &mut s,
        Action::Tick {
            now_ms: 24 * 3_600_000 + 1,
        },
    );
    assert!(matches!(&effects[..], [Effect::FetchSource { source }] if source.id == "auto"));
}

#[test]
fn tick_ignora_atualizacao_ao_abrir() {
    // "ao abrir" (refresh_hours = 1) é decidido pela casca na abertura; o tick nunca a repete
    let mut s = pronto(1, 1);
    reduce(&mut s, Action::SourcesLoaded(vec![fonte("o", Some(iptv_app::refresh::REFRESH_ON_OPEN))]));
    let t0 = s.now_ms;
    for horas in [1_i64, 24, 100] {
        assert!(reduce(&mut s, Action::Tick { now_ms: t0 + horas * 3_600_000 }).is_empty());
    }
}
