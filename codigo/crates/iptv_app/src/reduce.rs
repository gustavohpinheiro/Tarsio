// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Redutor puro: `reduce(&mut AppState, Action) -> Vec<Effect>`.
//!
//! Regras: nenhum I/O, relógio ou aleatoriedade aqui. Efeitos de rede (`FetchSource`) só
//! nascem de ação do usuário ou de `Tick` com atualização agendada vencida.

use iptv_core::model::{Channel, Source, SourceKind};
use iptv_core::playback::PlaybackRequest;

use crate::action::Action;
use crate::effect::Effect;
use crate::focus::{Dir, Move, ZoneId};
use crate::keys::Key;
use crate::pairing::{self, Pairing, PairingError};
use crate::selectors::{
    focus_grid, SETTINGS_LANGUAGE, SETTINGS_LIGHT_MODE, SETTINGS_PAIRING, SETTINGS_RESET_KEYS,
};
use crate::sessions::{SessionError, SessionId};
use crate::state::{AppState, LoadFocus, Notice, Profile, Screen};

type Fx = Vec<Effect>;

pub fn reduce(state: &mut AppState, action: Action) -> Vec<Effect> {
    let mut fx = Vec::new();
    if action.is_user_initiated() {
        state.last_input_ms = state.now_ms;
        state.notice = None;
    }
    match action {
        Action::Key(key) => on_key(state, key, &mut fx),
        Action::ClearSensitiveView => {
            state.catalog.visible.clear();
            state.catalog.total = 0;
            state.last_channel = None;
        }
        Action::KeyCode(code) => {
            if let Some(key) = state.settings.keys.resolve(code) {
                on_key(state, key, &mut fx);
            }
        }
        Action::Navigate(screen) => navigate(state, screen, &mut fx),
        Action::AddSource(source) => add_source(state, source, &mut fx),
        Action::RemoveSource(id) => {
            let before = state.sources.len();
            state.sources.retain(|s| s.id != id);
            if state.sources.len() != before {
                state.last_fetch_ms.remove(&id);
                fx.push(Effect::PersistSources(state.sources.clone()));
                request_page(state, 0, LoadFocus::First, &mut fx);
                clamp_focus(state);
            }
        }
        Action::RefreshSource(id) => {
            if let Some(source) = state.sources.iter().find(|s| s.id == id).cloned() {
                fetch(state, source, &mut fx);
            }
        }
        Action::SetSearchQuery(q) => {
            state.catalog.query = q;
            request_page(state, 0, LoadFocus::First, &mut fx);
        }
        Action::NextPage => next_page(state, &mut fx),
        Action::PrevPage => prev_page(state, &mut fx),
        Action::PlayChannel(ch) => play(state, ch, &mut fx),
        Action::AddSession(ch) => match state.sessions.open(ch.clone()) {
            Ok(id) => start_session(state, id, &ch, &mut fx),
            Err(SessionError::LimitReached) => state.notice = Some(Notice::SessionLimit),
        },
        Action::CloseSession(id) => close_session(state, id, &mut fx),
        Action::SetActiveSession(id) => {
            state.sessions.set_active(id);
        }
        Action::SetLightMode(on) => {
            if state.settings.light_mode != on {
                state.settings.light_mode = on;
                persist_settings(state, &mut fx);
                // o tamanho de página mudou: recomeça da primeira página
                request_page(state, 0, LoadFocus::First, &mut fx);
            }
        }
        Action::SetLanguage(lang) => {
            state.settings.language = lang;
            persist_settings(state, &mut fx);
        }
        Action::RemapKey { code, key } => {
            state.settings.keys.remap(code, key);
            persist_settings(state, &mut fx);
        }
        Action::ResetKeys => {
            state.settings.keys.reset();
            persist_settings(state, &mut fx);
        }
        Action::SelectProfile { id, name } => {
            if state.profile.id != id {
                state.profile = Profile {
                    id: id.clone(),
                    name,
                };
                fx.push(Effect::PersistActiveProfile { profile_id: id });
                request_page(state, 0, LoadFocus::First, &mut fx);
            }
        }
        Action::OnboardingNext => onboarding_next(state, &mut fx),
        Action::OnboardingBack => {
            state.onboarding.back();
        }
        Action::OnboardingSkip => finish_onboarding(state, &mut fx),
        Action::StartPairing => {
            if state.pairing.take().is_some() {
                fx.push(Effect::StopPairingServer);
            }
            fx.push(Effect::GeneratePairingToken);
        }
        Action::StopPairing => stop_pairing(state, &mut fx),

        Action::Tick { now_ms } => tick(state, now_ms, &mut fx),

        Action::SettingsLoaded(settings) => {
            state.settings = *settings;
            if state.settings.onboarding_completed && state.screen == Screen::Onboarding {
                state.screen = Screen::Home;
            }
            reset_focus(state);
        }
        Action::SourcesLoaded(sources) => {
            for s in &sources {
                state
                    .last_fetch_ms
                    .entry(s.id.clone())
                    .or_insert(state.now_ms);
            }
            state.sources = sources;
            if !state.sources.is_empty() && state.screen == Screen::Onboarding {
                // quem já tem fontes não precisa do assistente
                state.settings.onboarding_completed = true;
                state.screen = Screen::Home;
            }
            request_page(state, 0, LoadFocus::First, &mut fx);
            reset_focus(state);
        }
        Action::SourceFetched { source_id, bytes } => {
            let is_m3u = state
                .sources
                .iter()
                .find(|s| s.id == source_id)
                .is_some_and(|s| matches!(s.kind, SourceKind::M3uUrl | SourceKind::M3uFile));
            if is_m3u {
                fx.push(Effect::ParseM3u { source_id, bytes });
            }
        }
        Action::SourceFetchFailed { source_id } => {
            state.notice = Some(Notice::FetchFailed { source_id });
        }
        Action::PlaylistParsed { source_id, .. } => {
            state.last_fetch_ms.insert(source_id, state.now_ms);
            let page = state.catalog.page;
            request_page(state, page, LoadFocus::Keep, &mut fx);
        }
        Action::PageLoaded {
            seq,
            page,
            total,
            channels,
        } => {
            if seq == state.catalog.seq {
                // primeira chegada de itens: o foco estava no menu por falta de conteúdo
                let first_items = state.catalog.visible.is_empty() && !channels.is_empty();
                state.catalog.visible = channels;
                state.catalog.page = page;
                state.catalog.total = total;
                state.catalog.loading = false;
                if first_items && state.screen != Screen::Player {
                    reset_focus(state);
                }
                apply_load_focus(state);
            }
        }
        Action::ChannelResolved { number, channel } => match channel {
            Some(ch) => play(state, ch, &mut fx),
            None => state.notice = Some(Notice::ChannelNotFound { number }),
        },
        Action::PairingTokenReady { token } => match Pairing::new(token, state.now_ms) {
            Ok(p) => {
                fx.push(Effect::StartPairingServer {
                    token: p.token().to_string(),
                    expires_at_ms: p.expires_at_ms(),
                });
                state.pairing = Some(p);
            }
            Err(_) => state.notice = Some(Notice::PairingInvalid),
        },
        Action::PairingPayloadReceived { token, json } => {
            pairing_payload(state, &token, &json, &mut fx)
        }
        Action::PlaybackFailed { session } => {
            if state.sessions.items().iter().any(|s| s.id == session) {
                state.notice = Some(Notice::PlaybackFailed);
            }
        }
    }
    fx
}

// ---------------------------------------------------------------- páginas

fn request_page(state: &mut AppState, page: usize, focus: LoadFocus, fx: &mut Fx) {
    state.catalog.seq += 1;
    state.catalog.loading = true;
    state.catalog.load_focus = focus;
    fx.push(Effect::LoadPage {
        seq: state.catalog.seq,
        query: state.catalog.query.clone(),
        page,
        page_size: state.settings.effective_page_size(),
        profile_id: state.profile.id.clone(),
    });
}

fn next_page(state: &mut AppState, fx: &mut Fx) {
    if crate::selectors::page_info(state).has_next {
        let page = state.catalog.page + 1;
        request_page(state, page, LoadFocus::First, fx);
    }
}

fn prev_page(state: &mut AppState, fx: &mut Fx) {
    if state.catalog.page > 0 {
        let page = state.catalog.page - 1;
        request_page(state, page, LoadFocus::Last, fx);
    }
}

fn apply_load_focus(state: &mut AppState) {
    let grid = focus_grid(state);
    let in_content = grid
        .zones
        .get(state.focus.zone)
        .is_some_and(|z| z.id == ZoneId::Content);
    if in_content {
        let len = grid.zones[state.focus.zone].len;
        match state.catalog.load_focus {
            LoadFocus::First => state.focus.index = 0,
            LoadFocus::Last => state.focus.index = len.saturating_sub(1),
            LoadFocus::Keep => {}
        }
    }
    state.catalog.load_focus = LoadFocus::Keep;
    clamp_focus(state);
}

// ------------------------------------------------------------------ foco

fn reset_focus(state: &mut AppState) {
    state.focus = focus_grid(state).initial().unwrap_or_default();
}

fn clamp_focus(state: &mut AppState) {
    if let Some(p) = focus_grid(state).clamp(state.focus) {
        state.focus = p;
    }
}

fn navigate(state: &mut AppState, screen: Screen, fx: &mut Fx) {
    if screen == Screen::Onboarding {
        return;
    }
    if state.screen == Screen::Settings && screen != Screen::Settings {
        stop_pairing(state, fx);
    }
    state.entry.cancel();
    if screen == Screen::Player {
        // o player só existe com uma sessão ativa
        if state.sessions.is_empty() {
            return;
        }
        if state.screen != Screen::Player {
            state.return_screen = state.screen;
        }
    }
    state.screen = screen;
    reset_focus(state);
}

fn on_key(state: &mut AppState, key: Key, fx: &mut Fx) {
    match key {
        Key::Digit(d) => {
            if state.screen != Screen::Onboarding {
                state.entry.push(d, state.now_ms);
            }
        }
        Key::Ok if !state.entry.is_empty() => commit_entry(state, fx),
        Key::Back if !state.entry.is_empty() => state.entry.cancel(),
        Key::Up => move_focus(state, Dir::Up, fx),
        Key::Down => move_focus(state, Dir::Down, fx),
        Key::Left => move_focus(state, Dir::Left, fx),
        Key::Right => move_focus(state, Dir::Right, fx),
        Key::Ok => activate(state, fx),
        Key::Back => go_back(state, fx),
        Key::ChUp => step_channel(state, 1, fx),
        Key::ChDown => step_channel(state, -1, fx),
        Key::LastChannel => {
            if let Some(ch) = state.last_channel.clone() {
                play(state, ch, fx);
            }
        }
    }
}

fn move_focus(state: &mut AppState, dir: Dir, fx: &mut Fx) {
    let grid = focus_grid(state);
    match grid.navigate(state.focus, dir) {
        Some(Move::To(p)) => state.focus = p,
        Some(Move::Edge(Dir::Down)) if on_zone(state, ZoneId::Content) => next_page(state, fx),
        Some(Move::Edge(Dir::Up)) if on_zone(state, ZoneId::Content) => prev_page(state, fx),
        _ => {}
    }
}

fn on_zone(state: &AppState, id: ZoneId) -> bool {
    focus_grid(state)
        .zones
        .get(state.focus.zone)
        .is_some_and(|z| z.id == id)
}

fn go_back(state: &mut AppState, fx: &mut Fx) {
    match state.screen {
        Screen::Onboarding => {
            state.onboarding.back();
        }
        Screen::Player => {
            if let Some(id) = state.sessions.active_id() {
                close_session(state, id, fx);
            } else {
                leave_player(state);
            }
        }
        Screen::Home => {}
        _ => navigate(state, Screen::Home, fx),
    }
}

fn leave_player(state: &mut AppState) {
    state.screen = if state.return_screen == Screen::Player {
        Screen::Home
    } else {
        state.return_screen
    };
    reset_focus(state);
}

fn activate(state: &mut AppState, fx: &mut Fx) {
    let grid = focus_grid(state);
    let Some(zone) = grid.zones.get(state.focus.zone) else {
        return;
    };
    let idx = state.focus.index;
    match (state.screen, zone.id) {
        (_, ZoneId::Nav) => {
            if let Some(&s) = Screen::NAV.get(idx) {
                navigate(state, s, fx);
            }
        }
        (Screen::Onboarding, ZoneId::Buttons) => {
            if idx == 0 {
                state.onboarding.back();
            } else {
                onboarding_next(state, fx);
            }
        }
        (Screen::Home, ZoneId::Content) => {
            if let Some(src) = state.sources.get(idx).cloned() {
                fetch(state, src, fx);
            }
        }
        (Screen::Settings, ZoneId::Content) => match idx {
            SETTINGS_LIGHT_MODE => {
                let on = !state.settings.light_mode;
                state.settings.light_mode = on;
                persist_settings(state, fx);
                request_page(state, 0, LoadFocus::First, fx);
            }
            SETTINGS_LANGUAGE => {
                state.settings.language = state.settings.language.next();
                persist_settings(state, fx);
            }
            SETTINGS_PAIRING => {
                if state.pairing.take().is_some() {
                    fx.push(Effect::StopPairingServer);
                }
                fx.push(Effect::GeneratePairingToken);
            }
            SETTINGS_RESET_KEYS => {
                state.settings.keys.reset();
                persist_settings(state, fx);
            }
            _ => {}
        },
        (Screen::Player, _) => {} // controles do player são tratados pela plataforma
        (_, ZoneId::Content) => {
            if let Some(ch) = state.catalog.visible.get(idx).cloned() {
                play(state, ch, fx);
            }
        }
        _ => {}
    }
}

fn commit_entry(state: &mut AppState, fx: &mut Fx) {
    if let Some(number) = state.entry.take_number() {
        fx.push(Effect::ResolveChannel { number });
    }
}

// ------------------------------------------------------------- reprodução

fn play(state: &mut AppState, ch: Channel, fx: &mut Fx) {
    if let Some(cur) = state.sessions.active() {
        if cur.channel.id != ch.id {
            state.last_channel = Some(cur.channel.clone());
        }
    }
    // `replace_active` só abre sessão quando não há nenhuma, então nunca estoura o limite.
    if let Ok(id) = state.sessions.replace_active(ch.clone()) {
        start_session(state, id, &ch, fx);
    }
}

fn start_session(state: &mut AppState, id: SessionId, ch: &Channel, fx: &mut Fx) {
    fx.push(Effect::Play {
        session: id,
        request: PlaybackRequest::for_channel(ch),
    });
    if state.screen != Screen::Player {
        state.return_screen = state.screen;
        state.screen = Screen::Player;
    }
    reset_focus(state);
}

fn close_session(state: &mut AppState, id: SessionId, fx: &mut Fx) {
    if state.sessions.close(id) {
        fx.push(Effect::Stop { session: id });
        if state.sessions.is_empty() && state.screen == Screen::Player {
            leave_player(state);
        }
    }
}

/// Troca de canal por ±1 na página visível (com volta circular).
fn step_channel(state: &mut AppState, delta: isize, fx: &mut Fx) {
    let Some(cur) = state.sessions.active() else {
        return;
    };
    let list = &state.catalog.visible;
    let Some(i) = list.iter().position(|c| c.id == cur.channel.id) else {
        return;
    };
    let n = list.len() as isize;
    let next = (i as isize + delta).rem_euclid(n) as usize;
    let ch = list[next].clone();
    play(state, ch, fx);
}

// ------------------------------------------------------------------ fontes

fn fetch(state: &mut AppState, source: Source, fx: &mut Fx) {
    state.last_fetch_ms.insert(source.id.clone(), state.now_ms);
    fx.push(Effect::FetchSource { source });
}

fn add_source(state: &mut AppState, source: Source, fx: &mut Fx) {
    match state.sources.iter_mut().find(|s| s.id == source.id) {
        Some(slot) => *slot = source.clone(),
        None => state.sources.push(source.clone()),
    }
    fx.push(Effect::PersistSources(state.sources.clone()));
    fetch(state, source, fx);
    if state.screen == Screen::Onboarding
        && state.onboarding.step == crate::onboarding::Step::AddSource
    {
        state.onboarding.advance();
    }
}

// --------------------------------------------------------------- onboarding

fn onboarding_next(state: &mut AppState, fx: &mut Fx) {
    if !state.onboarding.advance() {
        finish_onboarding(state, fx);
    }
}

fn finish_onboarding(state: &mut AppState, fx: &mut Fx) {
    state.settings.onboarding_completed = true;
    persist_settings(state, fx);
    if state.screen == Screen::Onboarding {
        state.screen = Screen::Home;
        reset_focus(state);
    }
}

fn persist_settings(state: &AppState, fx: &mut Fx) {
    fx.push(Effect::PersistSettings(Box::new(state.settings.clone())));
}

// ---------------------------------------------------------------- pareamento

fn stop_pairing(state: &mut AppState, fx: &mut Fx) {
    if state.pairing.take().is_some() {
        fx.push(Effect::StopPairingServer);
    }
}

fn pairing_payload(state: &mut AppState, token: &str, json: &str, fx: &mut Fx) {
    let now = state.now_ms;
    let Some(p) = state.pairing.as_mut() else {
        state.notice = Some(Notice::PairingInvalid);
        return;
    };
    let verdict = p
        .verify(token, now)
        .and_then(|()| pairing::parse_payload(json));
    match verdict {
        Ok(cfg) => {
            state.pairing = None;
            let n = cfg.sources.len();
            for exported in cfg.sources {
                let src = exported.into_source();
                match state.sources.iter_mut().find(|s| s.id == src.id) {
                    Some(slot) => *slot = src,
                    None => state.sources.push(src),
                }
            }
            for s in &state.sources {
                state.last_fetch_ms.entry(s.id.clone()).or_insert(now);
            }
            state.settings.apply_preferences(&cfg.preferences);
            fx.push(Effect::StopPairingServer);
            fx.push(Effect::PersistSources(state.sources.clone()));
            persist_settings(state, fx);
            request_page(state, 0, LoadFocus::First, fx);
            state.notice = Some(Notice::ConfigImported { sources: n });
        }
        Err(e) => {
            let (notice, close) = match e {
                PairingError::Expired => (Notice::PairingExpired, true),
                PairingError::Locked => (Notice::PairingLocked, true),
                _ => (Notice::PairingInvalid, false),
            };
            state.notice = Some(notice);
            if close {
                state.pairing = None;
                fx.push(Effect::StopPairingServer);
            }
        }
    }
}

// ------------------------------------------------------------------- tempo

fn tick(state: &mut AppState, now_ms: i64, fx: &mut Fx) {
    state.now_ms = state.now_ms.max(now_ms);
    let now = state.now_ms;

    if state.entry.expired(now) {
        commit_entry(state, fx);
    }
    if state.pairing.as_ref().is_some_and(|p| p.is_expired(now)) {
        state.pairing = None;
        state.notice = Some(Notice::PairingExpired);
        fx.push(Effect::StopPairingServer);
    }
    // atualização agendada das fontes (`refresh_hours`)
    let due: Vec<Source> = state
        .sources
        .iter()
        .filter(|s| {
            // "ao abrir" é decidido pela casca na abertura; o tick periódico não repete
            s.refresh_hours != Some(crate::refresh::REFRESH_ON_OPEN)
                && state.last_fetch_ms.get(&s.id).is_some_and(|last| {
                crate::refresh::refresh_in_window(
                    s.refresh_hours, Some(*last), now,
                    if state.screen == Screen::Player { crate::refresh::RefreshActivity::Live } else { crate::refresh::RefreshActivity::Menu },
                    now.saturating_sub(state.last_input_ms), false, false, true,
                )
            })
        })
        .cloned()
        .collect();
    for s in due {
        fetch(state, s, fx);
    }
}
