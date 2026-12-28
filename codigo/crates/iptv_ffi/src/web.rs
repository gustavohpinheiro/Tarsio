// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Fachada JSON do "WebView fino".
//!
//! A interface web do app Samsung conversa com o núcleo pela superfície de strings/JSON do
//! `EngineApi` (wasm). No casco Android fino ela não carrega o wasm nem o catálogo: cada chamada
//! chega aqui por uma ponte síncrona (`window.TarsioCore`) e é respondida pelo mesmo núcleo
//! nativo do app Compose (SQLite em disco), no formato JSON que o `Engine` wasm devolveria.
//!
//! Contrato de `web_call(método, argumentos JSON)`: o resultado traz um caractere de tipo na
//! frente (`s` texto, `n` número, `b` booleano `0`/`1`, `u` indefinido) seguido do valor, para a
//! página reconstruir exatamente o tipo que o wasm devolveria. Método desconhecido = `u`
//! (o "neutro" desta medição: a página já trata `undefined` nos métodos opcionais).
//!
//! Escopo: caminho de navegação real (estado da tela, categorias, páginas, detalhes, busca, EPG,
//! reprodução). O resto devolve neutro. A fonte é a ativa; os ids dos itens são os do SQLite.

use std::sync::atomic::Ordering;

use serde_json::{json, Map, Value};

use super::*;

mod epg;
mod library;
pub(crate) mod versions;
use iptv_core::model::SourceKind;
use versions::{decode_source_id, encode_source_id, raw_cat_for_source, web_cat_id};

fn cursor_tag(qkey: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in qkey.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn encode_multi_cursor(qkey: &str, source_idx: usize, cur: &iptv_store::Cursor) -> String {
    format!("m{:016x}:{source_idx}:{}", cursor_tag(qkey), cur.encode())
}

fn decode_multi_cursor(s: &str) -> Option<(u64, usize, iptv_store::Cursor)> {
    let rest = s.strip_prefix('m')?;
    let (tag_s, rest) = rest.split_once(':')?;
    let (idx_s, cur_s) = rest.split_once(':')?;
    let tag = u64::from_str_radix(tag_s, 16).ok()?;
    Some((tag, idx_s.parse().ok()?, iptv_store::Cursor::decode(cur_s)?))
}

/// Resposta com tipo (ver o contrato no cabeçalho do módulo).
fn s(v: impl Into<String>) -> String {
    format!("s{}", v.into())
}
fn n(v: f64) -> String {
    // `{v}` do Rust escreve `inf`/`NaN`; o `Number()` da página só entende `Infinity`/`NaN`
    if v.is_nan() {
        "nNaN".into()
    } else if v.is_infinite() {
        if v > 0.0 { "nInfinity".into() } else { "n-Infinity".into() }
    } else {
        format!("n{v}")
    }
}
fn b(v: bool) -> String {
    format!("b{}", u8::from(v))
}
fn undef() -> String {
    "u".into()
}

/// Métodos de perfil, PIN e parental: um erro (ou método sem implementação) NUNCA vira `undefined`, que a página
/// leria como sucesso. A resposta `x<motivo>` faz a página lançar a exceção, como o `Engine` wasm.
const GUARDED_METHODS: &[&str] = &[
    // a página mostra o motivo (endereço inválido, palavra vazia)
    "epg_add_source",
    "epg_add_wishlist",
    "epg_set_source_enabled",
    "epg_move_source",
    "epg_set_source_offset",
    "epg_remove_source",
    "epg_clear_source_cache",
    "select_profile",
    "select_profile_with_pin",
    "add_profile",
    "rename_profile",
    "remove_profile",
    "set_profile_avatar",
    "set_anonymous",
    "set_source_enabled",
    "use_only_source",
    "enable_all_sources",
    "verify_current_profile_access",
    "verify_main_profile_pin",
    "cloud_backup_generate",
    "cloud_backup_parse",
    "cloud_backup_token",
    "cloud_backup_seal",
    "cloud_backup_open",
    "cloud_backup_has_code",
    "cloud_backup_saved_code",
    "cloud_backup_forget_code",
    "account_password_strength",
    "account_normalize_username",
    "account_derive_auth",
    "account_derive_recovery",
    "account_generate_drawer_id",
    "account_resolve_conflict",
    "account_has_session",
    "account_session_info",
    "account_session_auth",
    "account_session_update",
    "account_session_commit",
    "account_session_mark_dirty",
    "account_session_clear",
    "account_tv_create",
    "account_tv_unlock",
    "account_tv_unlock_recovery",
    "account_tv_bind_device",
    "account_seal_index",
    "account_tv_seal_drawer",
    "account_tv_preview_drawer",
    "account_tv_apply_drawer",
    "account_deletions_published",
    "account_deletions_bind",
    "account_tv_rewrap_password",
    "account_tv_rotate_recovery",
    "audio_prefs",
    "set_audio_prefs",
    "migrate_audio_prefs",
    "audio_migrated",
    "set_profile_pin",
    "set_pin",
    "set_pin_with_profiles",
    "change_pin",
    "configure_child",
    "set_child_grant",
    "child_categories",
    "set_category_locked",
    "set_favorites_batch",
    "favorite_folder_items",
    "favorite_folder_create",
    "favorite_folder_rename",
    "favorite_folder_delete",
    "favorite_folder_transfer",
    "favorite_folder_remove",
    "catchup_url",
    "organize_categories",
    "organize_categories_batch",
    "recording_prefs",
    "set_recording_prefs",
    "accept_recording_notice",
    "recordings",
    "recording_can_start",
    "recording_create",
    "recording_update",
    "recording_delete",
    "recording_paths_for_profile",
    "recording_has_drm",
    "recording_reconcile_interrupted",
    "recording_storage_summary",
    "lock",
    "lock_now",
];

/// Final do erro de método sem implementação no casco fino.
const NOT_IMPLEMENTED: &str = "não implementado no casco fino";

fn is_guarded(method: &str) -> bool {
    GUARDED_METHODS.contains(&method)
}

/// Só para método que o casco não conhece: nome de perfil, PIN ou parental lança em vez de virar `undefined`.
fn looks_guarded(method: &str) -> bool {
    ["pin", "profile", "child", "parental", "lock", "grant", "recording", "account"]
        .iter()
        .any(|k| method.contains(k))
}

fn web_err(e: FfiError) -> String {
    match e {
        FfiError::Locked | FfiError::WrongPin => "PIN necessário".into(),
        other => other.to_string(),
    }
}

fn store_err(e: iptv_store::StoreError) -> String {
    web_err(e.into())
}

fn arg_str(a: &[Value], i: usize) -> String {
    a.get(i).and_then(Value::as_str).unwrap_or_default().to_string()
}
fn arg_pid(a: &[Value], i: usize) -> Result<i64, String> {
    arg_str(a, i).parse().map_err(|_| "perfil inexistente".to_string())
}
fn arg_f64(a: &[Value], i: usize) -> f64 {
    a.get(i).and_then(Value::as_f64).unwrap_or(0.0)
}
fn arg_bool(a: &[Value], i: usize) -> bool {
    a.get(i).and_then(Value::as_bool).unwrap_or(false)
}
fn arg_u32(a: &[Value], i: usize) -> u32 {
    arg_f64(a, i).max(0.0) as u32
}
fn arg_opt_f64(a: &[Value], i: usize) -> Option<f64> {
    a.get(i).and_then(Value::as_f64)
}

fn media_kind(s: &str) -> Option<MediaKind> {
    Some(match s {
        "live" => MediaKind::Live,
        "vod" => MediaKind::Movie,
        "series" => MediaKind::Series,
        _ => return None,
    })
}

/// `MediaItem` no formato resumido (`Item` de `types.ts`) com id e categoria já mapeados para a página.
fn item_json_web(m: &MediaItem, web_id: &str, web_cat: Option<&str>) -> Value {
    let mut v = match m.kind {
        MediaKind::Live => json!({
            "id": web_id, "kind": "live", "name": m.title, "n": m.number,
            "logo": m.image, "cat": web_cat, "tvg": m.tvg_id, "catchup": m.catchup_days,
        }),
        MediaKind::Movie => json!({
            "id": web_id, "kind": "vod", "name": m.title, "cover": m.image, "year": m.year,
            "rating": m.rating, "cat": web_cat, "plot": m.plot, "dur": m.duration_secs,
        }),
        MediaKind::Series => json!({
            "id": web_id, "kind": "series", "name": m.title, "cover": m.image,
            "rating": m.rating, "cat": web_cat, "plot": m.plot,
        }),
        MediaKind::Episode => json!({
            "id": web_id, "kind": "episode", "name": m.title, "number": m.episode, "season": m.season,
            "dur": m.duration_secs, "series": m.parent_id, "cover": m.image,
        }),
    };
    v["fav"] = json!(m.favorite);
    if m.progress_secs > 0 {
        v["pos"] = json!(m.progress_secs);
    }
    if let Some(r) = m.imdb_rating {
        v["imdb"] = json!({"r": r, "v": m.imdb_votes.unwrap_or(0), "id": m.imdb_id});
    } else if m.imdb_pending {
        v["imdb_pending"] = json!(true);
    }
    v
}

fn item_json_for(m: &MediaItem, kinds: &HashMap<String, SourceKind>, web_id: Option<&str>) -> Value {
    let sk = kinds.get(&m.source_id).copied().unwrap_or(SourceKind::M3uUrl);
    let web_cat = m.category_id.as_deref().map(|c| web_cat_id(&m.source_id, sk, c));
    item_json_web(m, web_id.unwrap_or(&m.id), web_cat.as_deref())
}

/// Resumo para o `HomePublisher` do Android TV (exclusivo do casco fino, sem espelho no wasm).
fn home_candidate_json(m: &MediaItem, updated_at: Option<i64>) -> Value {
    let kind = match m.kind {
        MediaKind::Live => "LIVE",
        MediaKind::Movie => "MOVIE",
        MediaKind::Series => "SERIES",
        MediaKind::Episode => "EPISODE",
    };
    json!({
        "kind": kind,
        "source_id": m.source_id,
        "id": m.id,
        "title": m.title,
        "subtitle": m.subtitle,
        "image": m.image,
        "progress_secs": m.progress_secs,
        "duration_secs": m.duration_secs,
        "updated_at": updated_at,
    })
}

fn programme_json(p: &ProgrammeItem, progress: Option<f32>) -> Value {
    let mut v = json!({"t": p.title, "s": p.start, "e": p.stop, "d": p.desc, "cat": p.category});
    if let Some(x) = progress {
        v["p"] = json!(x);
    }
    v
}

fn screen_name(s: Screen) -> &'static str {
    match s {
        Screen::Onboarding => "onboarding",
        Screen::Home => "home",
        Screen::Live => "live",
        Screen::Guide => "guide",
        Screen::Movies => "movies",
        Screen::Series => "series",
        Screen::Search => "search",
        Screen::Player => "player",
        Screen::Settings => "settings",
    }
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

fn parse_key(s: &str) -> Option<iptv_app::keys::Key> {
    use iptv_app::keys::Key;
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
        d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => Key::Digit(d.as_bytes()[0] - b'0'),
        _ => return None,
    })
}

#[uniffi::export]
impl Engine {
    /// Ponto de entrada único da ponte `window.TarsioCore.call(método, argsJson)` do casco fino.
    /// Nunca lança: erro vira `e<motivo>`; a ponte Kotlin registra o motivo no logcat e entrega `u`
    /// (indefinido) à página.
    pub fn web_call(&self, method: String, args_json: String) -> String {
        let args: Vec<Value> = serde_json::from_str(&args_json).unwrap_or_default();
        match self.web_dispatch(&method, &args) {
            Ok(r) => r,
            Err(e) if is_guarded(method.as_str()) || e.ends_with(NOT_IMPLEMENTED) => format!("x{e}"),
            Err(e) => format!("e{method}: {e}"),
        }
    }
}

impl Engine {
    /// Fonte do item: se `id` for qualificado (`vsrc:...`), busca na fonte indicada; senão, na ativa e nas ligadas.
    /// Pares `(fonte, id)` em que a marca de "visto" vale: o próprio item e as outras versões visíveis do
    /// título (filme ou série) ou, no episódio, o episódio de mesma temporada e número nas versões da série.
    fn web_recommendation_targets(&self, id: &str, m: &MediaItem, rec_kind: &str) -> Vec<(String, String)> {
        let mut out = vec![(m.source_id.clone(), m.id.clone())];
        if rec_kind == "episode" {
            let (Some(series_id), Some(season), Some(number)) = (m.parent_id.clone(), m.season, m.episode) else {
                return out;
            };
            let reference = FavoriteRef { source_id: m.source_id.clone(), kind: MediaKind::Series, item_id: series_id };
            let versions = self.versions_ex(reference, self.web_session_unlocked()).unwrap_or_default();
            for version in versions.into_iter().filter(|v| self.web_item_visible(v)) {
                let episodes = self.rt.read(|st| st.episodes(&version.source_id, &version.id)).unwrap_or_default();
                for ep in episodes.into_iter().filter(|ep| ep.season == season && ep.number == number) {
                    let pair = (version.source_id.clone(), ep.id);
                    if !out.contains(&pair) {
                        out.push(pair);
                    }
                }
            }
        } else {
            for sibling in self.web_version_siblings(id) {
                if let Some(v) = self.web_lookup(&sibling).filter(|v| self.web_item_visible(v)) {
                    let pair = (v.source_id, v.id);
                    if !out.contains(&pair) {
                        out.push(pair);
                    }
                }
            }
        }
        out
    }

    fn web_lookup(&self, id: &str) -> Option<MediaItem> {
        let _guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let (target_src, raw_id) = decode_source_id(id);
        let sources: Vec<String> = match target_src {
            Some(s) => self.web_sources().into_iter().filter(|x| x == s).collect(),
            None => self.web_sources(),
        };
        self.rt.read(|st| {
            for src in &sources {
                let fav = |k| st.is_favorite(pid, src, k, raw_id).unwrap_or(false);
                if let Ok(Some(c)) = st.channel(src, raw_id) {
                    return Some(MediaItem::from_channel(c, fav(CategoryKind::Live)));
                }
                if let Ok(Some(v)) = st.vod(src, raw_id) {
                    let p = st.get_progress(pid, src, CategoryKind::Vod, raw_id).ok().flatten().map_or(0, |p| p.position_secs);
                    return Some(with_imdb(st, MediaItem::from_vod(v, fav(CategoryKind::Vod), p)));
                }
                if let Ok(Some(s)) = st.series(src, raw_id) {
                    return Some(with_imdb(st, MediaItem::from_series(s, fav(CategoryKind::Series))));
                }
                if let Ok(Some(e)) = st.episode(src, raw_id) {
                    let p = st.get_progress(pid, src, CategoryKind::Series, raw_id).ok().flatten().map_or(0, |p| p.position_secs);
                    return Some(MediaItem::from_episode(e, src, p));
                }
            }
            None
        })
    }

    /// Perfil ativo é infantil (sem política = trata como infantil, como `profiles()`).
    fn web_active_child(&self) -> bool {
        let pid = self.profile_id();
        self.rt.read(|st| st.child_policy(pid)).map(|p| p.child).unwrap_or(true)
    }

    fn web_is_unlocked(&self) -> bool {
        self.web_unlocked.load(Ordering::SeqCst) == self.profile_id() as u64 + 1
    }

    /// Sem PIN a sessão está sempre liberada; com PIN, só depois de `unlock`.
    fn web_session_unlocked(&self) -> bool {
        !self.rt.read(|st| st.has_pin()).unwrap_or(false) || self.web_is_unlocked()
    }

    fn web_recommendation_revision(&self) -> String {
        let sources = self.web_sources();
        format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.profile_id(),
            self.rt.pending_profile_id().is_some() as u8,
            self.anonymous() as u8,
            self.web_session_unlocked() as u8,
            self.access_revision(),
            self.recommendation_revision.load(Ordering::SeqCst),
            self.web_signature(&sources),
        )
    }

    /// Mesma regra do wasm e do UniFFI (`require_sensitive`): sem troca de perfil pendente e (perfil adulto ou sessão desbloqueada).
    fn web_sensitive_allowed(&self) -> bool {
        self.require_sensitive().is_ok()
    }

    /// O item pode aparecer para o perfil (fonte ligada, categoria não oculta, perfil infantil e bloqueio por PIN)?
    fn web_item_visible(&self, m: &MediaItem) -> bool {
        self.web_item_visible_for(m, self.web_session_unlocked())
    }

    fn web_item_visible_for(&self, m: &MediaItem, unlocked: bool) -> bool {
        let pid = self.profile_id();
        let allowed = self.rt.read(|st| match m.kind {
            MediaKind::Episode => match m.parent_id.as_deref() {
                Some(sid) => match st.series(&m.source_id, sid) {
                    Ok(Some(s)) => Self::category_allowed(st, pid, &m.source_id, CategoryKind::Series, s.category_id.as_deref()),
                    Ok(None) => st.source_selection().is_ok_and(|p| p.enabled(&m.source_id)) && st.child_policy(pid).is_ok_and(|p| !p.child),
                    Err(_) => false,
                },
                None => false,
            },
            kind => Self::category_allowed(st, pid, &m.source_id, kind.store_kind(), m.category_id.as_deref()),
        });
        allowed && self.web_category_open_for(m, unlocked)
    }

    /// Guia só dos canais abertos: com a sessão travada, canal de categoria bloqueada por PIN fica de fora.
    fn web_open_channel_ids(&self, ids: Vec<String>) -> Vec<String> {
        if self.web_session_unlocked() {
            return ids;
        }
        ids.into_iter().filter(|id| self.web_lookup(id).is_none_or(|m| self.web_category_open(&m))).collect()
    }

    /// Categoria bloqueada por PIN (em qualquer lista ligada do mesmo id) só abre com a sessão liberada.
    /// Episódio vale pela categoria da série.
    fn web_category_open(&self, m: &MediaItem) -> bool {
        self.web_category_open_for(m, self.web_session_unlocked())
    }

    fn web_category_open_for(&self, m: &MediaItem, unlocked: bool) -> bool {
        if unlocked {
            return true;
        }
        let sources_kind = self.web_sources_with_kind();
        let sk = sources_kind.iter().find(|(s, _)| *s == m.source_id).map(|(_, k)| *k).unwrap_or(SourceKind::M3uUrl);
        let (kind, category) = self.rt.read(|st| match m.kind {
            MediaKind::Episode => {
                let Some(series_id) = m.parent_id.as_deref() else { return (CategoryKind::Series, None) };
                (CategoryKind::Series, st.series(&m.source_id, series_id).ok().flatten().and_then(|s| s.category_id))
            }
            kind => (kind.store_kind(), m.category_id.clone()),
        });
        let Some(cat) = category else { return true };
        let locked_direct = self.rt.read(|st| st.is_locked(&m.source_id, kind, &cat)).unwrap_or(false);
        if locked_direct {
            return false;
        }
        let web_id = web_cat_id(&m.source_id, sk, &cat);
        !self.web_locked_set(kind).contains(&web_id)
    }

    /// O item da retomada pode ser aberto pelo perfil? (episódio vale pela série; desconhecido só para adulto)
    fn web_can_access_resume(&self, id: &str, series_id: &str) -> bool {
        let known = |item: &str| -> Option<bool> {
            let m = self.web_lookup(item)?;
            Some(match m.kind {
                MediaKind::Episode => self.playback_allowed(MediaKind::Episode, &m.source_id, item),
                MediaKind::Series => {
                    let pid = self.profile_id();
                    self.rt.read(|st| st.series(&m.source_id, item).ok().flatten().is_some_and(|s| Self::category_allowed(st, pid, &m.source_id, CategoryKind::Series, s.category_id.as_deref())))
                }
                k => self.playback_allowed(k, &m.source_id, item),
            })
        };
        if let Some(ok) = known(id) {
            return ok;
        }
        if !series_id.is_empty() {
            if let Some(ok) = known(series_id) {
                return ok;
            }
        }
        !self.web_active_child()
    }

    fn web_snapshot(&self) -> Value {
        let s = self.rt.snapshot();
        let lang = s.settings.language;
        let step = format!("{:?}", s.onboarding.step).to_lowercase();
        let (tk, bk) = s.onboarding.step.text_keys();
        let sources: Vec<Value> = s
            .sources
            .iter()
            .map(|x| json!({"id": x.id, "name": x.name, "kind": x.kind, "url": iptv_core::config_export::redact_url(&x.url).0, "username": x.username,
                            "user_agent": x.user_agent, "refresh_hours": x.refresh_hours,
                            "url_redacted": iptv_core::config_export::redact_url(&x.url).1}))
            .collect();
        let session = iptv_app::selectors::active_session(&s).map(|se| {
            let live = self.web_lookup(&se.channel.id).is_none_or(|m| m.kind == MediaKind::Live);
            json!({"id": se.id.0, "channel": {
                "id": se.channel.id, "name": se.channel.name, "logo": se.channel.logo,
                "number": se.channel.number, "live": live,
                "catchup_days": se.channel.catchup.as_ref().map_or(0, |c| c.days),
            }})
        });
        let notice = s.notice.as_ref().map(|nt| json!({"key": nt.key(), "text": i18n::t(lang, nt.key())}));
        let st = &s.settings;
        let pid = self.profile_id();
        self.ensure_versions_bg();
        let versions_ready = self.web_versions_ready();
        let epg = self.web_epg_counts();
        let counts = {
            let sources_kind = self.web_sources_with_kind();
            if sources_kind.is_empty() {
                (0, 0, 0)
            } else {
                // a assinatura traz a geração de cada fonte: atualizar uma lista invalida a contagem sozinha
                let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
                let signature = self.web_signature(&sources);
                let key = format!("{signature}|{pid}|{}", self.access_revision());
                if let Some(cached) = self.web_counts_get(&key) {
                    cached
                } else {
                    let extra_live = self.web_extra_locked_raw(CategoryKind::Live);
                    let extra_vod = self.web_extra_locked_raw(CategoryKind::Vod);
                    let extra_series = self.web_extra_locked_raw(CategoryKind::Series);
                    let c = self.rt.read(|d| {
                        let sum = |k, extra: &[String]| {
                            sources_kind
                                .iter()
                                .map(|(src, sk)| {
                                    let extra_src: &[String] = if *sk == SourceKind::Xtream { &[] } else { extra };
                                    let scope = iptv_store::MultiSourceScope {
                                        extra_locked_categories: extra_src,
                                        ..Default::default()
                                    };
                                    d.count_items_multi(Some(pid), k, src, None, PageOpts::default(), false, &scope).unwrap_or(0)
                                })
                                .sum::<usize>()
                        };
                        (sum(CategoryKind::Live, &extra_live), sum(CategoryKind::Vod, &extra_vod), sum(CategoryKind::Series, &extra_series))
                    });
                    // contagem zerada = importação ainda em curso: não guarda
                    if c != (0, 0, 0) {
                        self.web_counts_set(key, c);
                    }
                    c
                }
            }
        };
        let has_pin = self.rt.read(|st| st.has_pin()).unwrap_or(false);
        json!({
            "screen": screen_name(s.screen),
            "return_screen": screen_name(s.return_screen),
            "onboarding": {"step": step, "title": i18n::t(lang, tk), "body": i18n::t(lang, bk), "last": s.onboarding.is_last()},
            "sources": sources,
            "settings": {
                "language": lang.tag(), "light_mode": st.light_mode, "show_logos": st.show_logos,
                "show_preview": st.show_preview, "epg_shift_hours": st.epg_shift_hours,
                "buffer_ms": st.playback.effective_buffer_ms(), "audio_passthrough": st.playback.audio_passthrough,
                "sw_audio_decoder": st.playback.sw_audio_decoder,
                "onboarding_completed": st.onboarding_completed, "logos": st.logos_enabled(),
                "preview": st.preview_enabled(), "animations": st.animations_enabled(),
                "allowed_cleartext_hosts": st.allowed_cleartext_hosts,
            },
            "notice": notice,
            "entry": iptv_app::selectors::channel_entry_text(&s),
            "session": session,
            "sessions": s.sessions.len(),
            "last_channel": s.last_channel.as_ref().map(|c| c.id.clone()),
            "now_ms": s.now_ms,
            "counts": {"live": counts.0, "vod": counts.1, "series": counts.2, "epg_channels": epg.0, "epg_matched": epg.1},
            "has_pin": has_pin,
            "unlocked": self.web_session_unlocked(),
            "versions_ready": versions_ready,
        })
    }

    /// Canal anterior ou seguinte ao que toca, na mesma ordem e com os mesmos filtros da lista da página
    /// (categoria aberta, ocultos e bloqueados de fora), com volta nas pontas.
    fn web_channel_step(&self, delta: i64) -> Option<String> {
        let current = iptv_app::selectors::active_session(&self.rt.snapshot()).map(|x| x.channel.clone())?;
        let ids = self.web_zap_order(&lock(&self.web_live_context).clone())?;
        let position = ids.iter().position(|id| {
            let (source, raw) = decode_source_id(id);
            raw == current.id && source.is_none_or(|x| x == current.source_id)
        })?;
        let next = (position as i64 + delta).rem_euclid(ids.len() as i64) as usize;
        Some(ids[next].clone())
    }

    /// Ids da categoria na ordem da lista. Relidos só quando a lista, o perfil, os ocultos ou o bloqueio mudam:
    /// com dezenas de milhares de canais, ler tudo a cada toque é visível.
    fn web_zap_order(&self, category: &str) -> Option<Arc<Vec<String>>> {
        let signature = self.web_signature(&self.web_sources());
        let ratings_rev = self.rt.read(|st| st.ratings_revision());
        let key = format!(
            "{signature}|{}|{}|{}|{}|{category}",
            self.profile_id(),
            self.access_revision(),
            self.web_session_unlocked(),
            self.web_ready_for(&signature, ratings_rev).is_some(),
        );
        if let Some((_, ids)) = lock(&self.web_versions).zap.as_ref().filter(|(k, _)| *k == key) {
            return Some(ids.clone());
        }
        let mut ids: Vec<String> = Vec::new();
        let mut cursor = Value::Null;
        loop {
            let args = [json!("live"), json!(category), json!(ids.len()), json!(500), cursor];
            let page: Value = serde_json::from_str(&self.web_page(&args, false).ok()?).ok()?;
            let items = page["items"].as_array()?;
            ids.extend(items.iter().filter_map(|i| i["id"].as_str().map(str::to_string)));
            cursor = page["next"].clone();
            if items.is_empty() || ids.len() >= page["total"].as_u64().unwrap_or(0) as usize {
                break;
            }
        }
        let ids = Arc::new(ids);
        lock(&self.web_versions).zap = Some((key, ids.clone()));
        Some(ids)
    }

    /// Cadastro ou edição de lista vindos da página: a senha vai para o cofre e o arquivo para o disco do app.
    fn web_add_source(&self, v: &Value) -> Result<(), String> {
        if !self.web_sensitive_allowed() || self.require_adult().is_err() {
            return Err("PIN necessário".into());
        }
        let mut source: iptv_core::model::Source =
            serde_json::from_value(v["source"].clone()).map_err(|e| format!("fonte inválida: {e}"))?;
        if source.id.is_empty() || !source.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err("fonte inválida: id".into());
        }
        let existing = self.source_of(&source.id);
        if let Some(old) = &existing {
            // a página só conhece o endereço sem segredos: devolvido igual, vale o guardado
            if source.url == iptv_core::config_export::redact_url(&old.url).0 || source.kind == SourceKind::M3uFile {
                source.url.clone_from(&old.url);
            }
        }
        if matches!(source.kind, SourceKind::M3uUrl | SourceKind::Xtream) && !url::is_http(&source.url) {
            return Err("informe uma URL http(s)".into());
        }
        // A chave do cofre é sempre a da própria lista: a página não escolhe qual segredo vai ao provedor.
        let key = iptv_core::secrets::secret_key_for_source(&source.id);
        source.secret_ref = (source.kind == SourceKind::Xtream).then(|| key.clone());
        if let Some(password) = v["password"].as_str().filter(|p| !p.is_empty() && source.kind == SourceKind::Xtream) {
            self.rt.secrets().set(&key, password).map_err(|e| e.to_string())?;
        }
        self.forget_web_caches();
        if let Some(content) = v["content"].as_str().filter(|_| source.kind == SourceKind::M3uFile) {
            return self.import_m3u_file(source, content.as_bytes()).map_err(web_err);
        }
        self.register_source(source);
        Ok(())
    }

    /// `dispatch(ação JSON) -> efeitos JSON`. Ação que o nativo não conhece é erro: nada é ignorado em silêncio.
    fn web_action(&self, action: &str) -> Result<String, String> {
        let v: Value = serde_json::from_str(action).map_err(|e| format!("JSON: {e}"))?;
        let ty = v["type"].as_str().ok_or("ação sem `type`")?;
        let text = |k: &str| v[k].as_str().unwrap_or_default();
        let mut effects: Vec<Value> = Vec::new();
        let act = match ty {
            "key" => {
                let key = parse_key(text("key")).ok_or("tecla desconhecida")?;
                let delta = match key {
                    iptv_app::keys::Key::ChUp => 1,
                    iptv_app::keys::Key::ChDown => -1,
                    _ => 0,
                };
                if delta != 0 && self.rt.snapshot().screen == Screen::Player {
                    return match self.web_channel_step(delta) {
                        Some(id) => self.web_action(&json!({"type": "play_item", "id": id}).to_string()),
                        None => Ok("[]".into()),
                    };
                }
                Some(Action::Key(key))
            }
            "add_source" => {
                self.web_add_source(&v)?;
                None
            }
            // só o intervalo de atualização é editado assim pela página
            "sources_loaded" => {
                if !self.web_sensitive_allowed() { return Err("PIN necessário".into()); }
                let mut sources = self.rt.snapshot().sources.clone();
                for given in v["sources"].as_array().map_or(&[][..], Vec::as_slice) {
                    if let Some(source) = sources.iter_mut().find(|x| given["id"] == x.id.as_str()) {
                        source.refresh_hours = given["refresh_hours"].as_u64().map(|h| h as u32);
                    }
                }
                self.rt.save_sources(sources);
                None
            }
            "set_settings" => {
                let mut current = serde_json::to_value(&self.rt.snapshot().settings).map_err(|e| e.to_string())?;
                if let Some(patch) = v["patch"].as_object() {
                    for (name, value) in patch {
                        match (name.as_str(), value.as_object()) {
                            ("playback", Some(playback)) => {
                                for (key, inner) in playback {
                                    current["playback"][key] = inner.clone();
                                }
                            }
                            _ => current[name] = value.clone(),
                        }
                    }
                }
                let next: iptv_app::settings::Settings =
                    serde_json::from_value(current).map_err(|e| format!("configurações inválidas: {e}"))?;
                // liberar um servidor sem HTTPS mexe na proteção: os ajustes comuns seguem livres
                if next.allowed_cleartext_hosts != self.rt.snapshot().settings.allowed_cleartext_hosts && !self.web_sensitive_allowed() {
                    return Err("PIN necessário".into());
                }
                self.rt.update_settings(|settings| *settings = next.clone());
                effects.push(json!({"type": "persist_settings", "settings": next}));
                None
            }
            // o nativo é o dono das configurações e da carga das listas: nada a fazer com o aviso da página
            "settings_loaded" | "source_fetch_failed" | "playlist_parsed" => None,
            "set_search_query" => Some(Action::SetSearchQuery(text("query").to_string())),
            "next_page" => Some(Action::NextPage),
            "prev_page" => Some(Action::PrevPage),
            "playback_failed" => Some(Action::PlaybackFailed { session: iptv_app::sessions::SessionId(v["session"].as_u64().unwrap_or(0) as u32) }),
            "navigate" => Some(Action::Navigate(parse_screen(text("screen")).ok_or("tela desconhecida")?)),
            "onboarding_next" => Some(Action::OnboardingNext),
            "onboarding_back" => Some(Action::OnboardingBack),
            "onboarding_skip" => Some(Action::OnboardingSkip),
            "set_light_mode" => Some(Action::SetLightMode(v["on"].as_bool().unwrap_or(false))),
            "set_language" => Lang::parse(text("lang")).map(Action::SetLanguage),
            // a página manda `id`, como no núcleo wasm
            "refresh_source" => {
                self.forget_web_caches();
                Some(Action::RefreshSource(v["id"].as_str().unwrap_or_else(|| text("source_id")).to_string()))
            }
            "remove_source" => {
                if !self.web_sensitive_allowed() { return Err("PIN necessário".into()); }
                let id = v["id"].as_str().unwrap_or_else(|| text("source_id")).to_string();
                self.record_source_deletion(&id).map_err(web_err)?;
                self.forget_web_source(&id);
                Some(Action::RemoveSource(id))
            }
            "tick" => Some(Action::Tick { now_ms: v["now_ms"].as_i64().unwrap_or(0) }),
            // importação de configuração (fontes sem senha, preferências e áudio por perfil)
            "import_config" => {
                let (_report, imported) = self.import_config_with_sources(text("json").to_string()).map_err(web_err)?;
                self.forget_web_caches();
                effects.push(json!({"type": "config_imported", "sources": imported}));
                None
            }
            "close_session" => Some(Action::CloseSession(iptv_app::sessions::SessionId(v["session"].as_u64().unwrap_or(0) as u32))),
            "play" | "play_item" => {
                let id = text("id").to_string();
                let m = self.web_lookup(&id).filter(|m| self.web_item_visible(m)).ok_or("item não reproduzível")?;
                let kind = m.kind;
                let info = self.playback_request(kind, m.source_id.clone(), m.id.clone()).map_err(|e| e.to_string())?;
                let channel = iptv_core::model::Channel {
                    id: m.id.clone(),
                    source_id: m.source_id.clone(),
                    name: m.title.clone(),
                    number: m.number,
                    logo: m.image.clone(),
                    group: None,
                    category_id: m.category_id.clone(),
                    tvg_id: m.tvg_id.clone(),
                    tvg_name: None,
                    tvg_shift: None,
                    url: info.url.clone(),
                    catchup: None,
                    options: StreamOptions::default(),
                };
                self.rt.dispatch(Action::PlayChannel(channel));
                let session = iptv_app::selectors::active_session(&self.rt.snapshot()).map(|s| s.id.0);
                if let Some(session) = session {
                    let headers: Map<String, Value> = info.headers.iter().map(|h| (h.name.clone(), json!(h.value))).collect();
                    effects.push(json!({"type": "play", "session": session, "url": info.url, "headers": headers,
                                        "item_id": id, "access_ticket": info.access_ticket}));
                }
                None
            }
            other => return Err(format!("ação desconhecida: {other}")),
        };
        if let Some(a) = act {
            let playing = iptv_app::selectors::active_session(&self.rt.snapshot()).map(|s| s.id.0);
            self.rt.dispatch(a);
            // o player é da página: sessão fechada pelo núcleo precisa parar lá, senão segue tocando
            if let Some(session) = playing {
                if iptv_app::selectors::active_session(&self.rt.snapshot()).is_none() {
                    effects.push(json!({"type": "stop", "session": session}));
                }
            }
        }
        serde_json::to_string(&effects).map_err(|e| e.to_string())
    }

    fn web_categories(&self, kind: &str) -> Result<String, String> {
        let mk = media_kind(kind).ok_or("tipo desconhecido")?;
        let ck = mk.store_kind();
        let sources_kind = self.web_sources_with_kind();
        if sources_kind.is_empty() {
            return Ok("[]".into());
        }
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let locked_set = self.web_locked_set(ck);
        let ck_name = match ck {
            CategoryKind::Live => "live",
            CategoryKind::Vod => "vod",
            CategoryKind::Series => "series",
        };
        // categorias M3U de mesmo id viram uma só; categorias Xtream usam `{fonte}:{id}` para não colidir
        let mut order: Vec<String> = Vec::new();
        let mut merged: HashMap<String, (String, usize, bool, usize)> = HashMap::new();
        let mut any_ordered = false;
        for (src, sk) in &sources_kind {
            let (counts, list, ordered) = self
                .rt
                .read(|st| -> Result<_, iptv_store::StoreError> {
                    let counts = st.category_item_counts(src, ck)?;
                    let list: Vec<_> = st.categories(src, ck, false)?.into_iter().filter(|c| Self::category_allowed(st, pid, src, ck, Some(&c.id))).collect();
                    let ordered = st.get_setting(&format!("category_order:{src}:{ck_name}"))?.as_deref() == Some("1");
                    Ok((counts, list, ordered))
                })
                .map_err(|e| e.to_string())?;
            any_ordered |= ordered;
            for c in list.into_iter().filter(|c| !c.hidden) {
                let count = counts.get(&c.id).copied().unwrap_or(0);
                if count == 0 {
                    continue;
                }
                let rank = if ordered { c.order as usize } else { usize::MAX };
                let web_id = web_cat_id(src, *sk, &c.id);
                let entry = merged.entry(web_id.clone()).or_insert_with(|| {
                    order.push(web_id.clone());
                    (c.name.clone(), 0, false, usize::MAX)
                });
                entry.1 += count;
                entry.2 |= c.locked || locked_set.contains(&web_id);
                entry.3 = entry.3.min(rank);
            }
        }
        if any_ordered {
            order.sort_by_key(|id| merged[id].3);
        }
        let out: Vec<Value> = order.into_iter().filter_map(|id| merged.remove(&id).map(|(name, count, locked, _)| json!({"id": id, "name": name, "count": count, "locked": locked}))).collect();
        Ok(Value::Array(out).to_string())
    }

    /// Página por cursor (ou deslocamento), como a web pede. Sem esperar o agrupamento em segundo plano.
    fn web_page(&self, a: &[Value], is_sorted: bool) -> Result<String, String> {
        let kind = arg_str(a, 0);
        let mk = media_kind(&kind).ok_or("tipo desconhecido")?;
        let category = Some(arg_str(a, 1)).filter(|c| !c.is_empty());
        let offset = arg_f64(a, 2).max(0.0) as usize;
        let limit = (arg_f64(a, 3).max(1.0) as usize).min(500);
        let by_rating = is_sorted && arg_str(a, 4) == "rating";
        let min10 = if is_sorted { arg_u32(a, 5).min(100) as u16 } else { 0 };
        let explicit_cursor = a
            .get(if is_sorted { 6 } else { 4 })
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .and_then(decode_multi_cursor);
        let opts = PageOpts { by_rating, min_rating10: min10 };
        let sources_kind = self.web_sources_with_kind();
        if sources_kind.is_empty() {
            return Ok(json!({"total": 0, "items": []}).to_string());
        }
        let sources: Vec<String> = sources_kind.iter().map(|(s, _)| s.clone()).collect();
        let pid = self.profile_id();
        let rev = self.access_revision();
        let cat = category.as_deref();
        let ck = mk.store_kind();
        let signature = self.web_signature(&sources);
        let _guard = self.rt.profile_guard();
        let unlocked = self.web_session_unlocked();
        let locked_set = self.web_locked_set(ck);
        // categoria bloqueada por PIN (em qualquer lista, mesmo desligada): sem desbloqueio a página recebe `locked`
        let cat_locked = cat.is_some_and(|wc| locked_set.contains(wc));
        if cat_locked && !unlocked {
            return Ok(json!({"total": 0, "items": [], "locked": true}).to_string());
        }
        let lk = cat_locked || (cat.is_none() && unlocked);
        let extra_locked = if lk { Vec::new() } else { self.web_extra_locked_raw(ck) };
        let ready = self.web_ready_for(&signature, self.rt.read(|st| st.ratings_revision()));
        if ready.is_none() {
            self.ensure_versions_bg();
        }
        let ready_flag = ready.is_some();
        let ratings_rev = if opts.joined() { ready.as_ref().map_or_else(|| self.rt.read(|st| st.ratings_revision()), |r| r.ratings_rev) } else { 0 };
        let kc = match mk { MediaKind::Live => 'l', MediaKind::Movie => 'v', _ => 's' };
        let mut counts: Vec<usize> = Vec::with_capacity(sources_kind.len());
        let extra_key = extra_locked.join(",");
        self.rt
            .read(|st| -> Result<(), iptv_store::StoreError> {
                for (src, sk) in &sources_kind {
                    let raw_cat = match cat {
                        Some(wc) => match raw_cat_for_source(&sources_kind, src, *sk, wc) {
                            Some(r) => Some(r),
                            None => {
                                counts.push(0);
                                continue;
                            }
                        },
                        None => None,
                    };
                    let extra_src: &[String] = if *sk == SourceKind::Xtream { &[] } else { &extra_locked };
                    let extra_src_key = if *sk == SourceKind::Xtream { "" } else { extra_key.as_str() };
                    let scope_raw = iptv_store::MultiSourceScope {
                        extra_locked_categories: extra_src,
                        ..Default::default()
                    };
                    let raw_qkey = format!(
                        "raw|{signature}|{src}|{pid}|{rev}|{lk}|{kc}|{}|{min10}|false|{}|{extra_src_key}",
                        raw_cat.unwrap_or_default(),
                        if min10 > 0 { ratings_rev } else { 0 }
                    );
                    let raw_cnt = if raw_cat.is_none() && min10 > 0 && min10 <= 100 {
                        let hkey = format!(
                            "hist|{signature}|{src}|{pid}|{rev}|{lk}|{kc}|{ratings_rev}|{extra_src_key}"
                        );
                        let hit = lock(&self.web_versions).rating_hists.get(&hkey).map(|h| h[min10 as usize]);
                        if let Some(cnt) = hit {
                            cnt
                        } else {
                            self.web_cached_total(raw_qkey, || {
                                st.count_items_multi(Some(pid), ck, src, raw_cat, opts, lk, &scope_raw)
                            })?
                        }
                    } else {
                        self.web_cached_total(raw_qkey, || {
                            st.count_items_multi(Some(pid), ck, src, raw_cat, opts, lk, &scope_raw)
                        })?
                    };
                    let dup_cnt = match &ready {
                        Some(r) if min10 == 0 => r.dup_count(ck, src, cat),
                        Some(r) => match r.dup_scope.as_deref().filter(|_| r.dup_sources[versions::kix(ck)].contains(src)) {
                            Some(ds) => {
                                let dkey = format!(
                                    "dup|{ds}|{src}|{kc}|{}|{min10}|{ratings_rev}",
                                    raw_cat.unwrap_or_default()
                                );
                                self.web_cached_total(dkey, || {
                                    st.count_web_dups_min_rating(ds, ck, src, raw_cat, cat.is_some(), min10)
                                })?
                            }
                            None => 0,
                        },
                        None => 0,
                    };
                    counts.push(raw_cnt.saturating_sub(dup_cnt));
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        let total: usize = counts.iter().sum();

        let qkey = format!("{signature}|{pid}|{rev}|{lk}|{kc}|{}|{min10}|{by_rating}|{ratings_rev}|{ready_flag}|{extra_key}", cat.unwrap_or_default());
        let expected_tag = cursor_tag(&qkey);
        let explicit = explicit_cursor.filter(|(tag, s_idx, _)| *tag == expected_tag && *s_idx < sources_kind.len());
        let active_sources_count = counts.iter().filter(|&&c| c > 0).count();
        let has_ratings = by_rating && mk != MediaKind::Live && active_sources_count > 1
            && self.rt.read(|st| st.has_ratings_of(ck).unwrap_or(false));

        let mut raw_items: Vec<MediaItem> = Vec::new();
        let mut last_pos: Option<(usize, iptv_store::Cursor)> = None;
        if has_ratings {
            let start_cur = explicit
                .map(|(_, s_idx, c)| (s_idx, c))
                .or_else(|| self.web_cursor_get(&qkey, offset));
            (raw_items, last_pos) = self
                .web_page_global_rating(
                    mk,
                    cat,
                    offset,
                    limit,
                    min10,
                    pid,
                    rev,
                    lk,
                    ratings_rev,
                    &signature,
                    &extra_locked,
                    &extra_key,
                    &sources_kind,
                    &counts,
                    ready.as_ref(),
                    start_cur,
                )
                .map_err(|e| e.to_string())?;
        } else {
            let (mut si, mut cur_opt, mut skip) = if let Some((_, s_idx, c)) = explicit {
                (s_idx, Some(c), 0)
            } else if let Some((s_idx, c)) = self.web_cursor_get(&qkey, offset) {
                (s_idx, Some(c), 0)
            } else {
                let mut rem = offset;
                let mut i = 0;
                while i < counts.len() && rem >= counts[i] {
                    rem -= counts[i];
                    i += 1;
                }
                (i, None, rem)
            };

            self.rt
                .read(|st| -> Result<(), iptv_store::StoreError> {
                    while raw_items.len() < limit && si < sources_kind.len() {
                        let (src, sk) = &sources_kind[si];
                        if counts[si] == 0 {
                            si += 1;
                            cur_opt = None;
                            skip = 0;
                            continue;
                        }
                        let raw_cat = match cat {
                            Some(wc) => match raw_cat_for_source(&sources_kind, src, *sk, wc) {
                                Some(r) => Some(r),
                                None => {
                                    si += 1;
                                    cur_opt = None;
                                    skip = 0;
                                    continue;
                                }
                            },
                            None => None,
                        };
                        let extra_src: &[String] = if *sk == SourceKind::Xtream { &[] } else { &extra_locked };
                        let extra_src_key = if *sk == SourceKind::Xtream { "" } else { extra_key.as_str() };
                        let mut scope = match &ready {
                            Some(r) => r.scope_for(ck, src, cat, extra_src, min10),
                            None => iptv_store::MultiSourceScope {
                                extra_locked_categories: extra_src,
                                ..Default::default()
                            },
                        };
                        if raw_cat.is_none() && by_rating && mk != MediaKind::Live {
                            let hkey = format!(
                                "hist|{signature}|{src}|{pid}|{rev}|{lk}|{kc}|{ratings_rev}|{extra_src_key}"
                            );
                            if let Some(hist) = lock(&self.web_versions).rating_hists.get(&hkey).copied() {
                                if min10 == 0 {
                                    let dup_rated = ready
                                        .as_ref()
                                        .and_then(|r| r.dup_rated_counts[versions::kix(ck)].get(src).copied())
                                        .unwrap_or(0);
                                    scope.rated_count_hint = Some(hist[0].saturating_sub(dup_rated));
                                }
                                scope.rated_max_r10 = hist.iter().rposition(|&c| c > 0).map(|x| x as u16);
                            }
                        }
                        let left = limit - raw_items.len();
                        let (fetched, end_cur) = self.web_fetch_multi(st, mk, src, raw_cat, pid, opts, lk, cur_opt.as_ref(), skip, left, &scope)?;
                        let got = fetched.len();
                        raw_items.extend(fetched);
                        if let Some(c) = end_cur {
                            last_pos = Some((si, c));
                        }
                        if got < left {
                            si += 1;
                            cur_opt = None;
                            skip = 0;
                        } else {
                            break;
                        }
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
        }

        let next_cursor = if let Some((lsi, lc)) = last_pos {
            if !raw_items.is_empty() && offset + raw_items.len() < total {
                let encoded = encode_multi_cursor(&qkey, lsi, &lc);
                self.web_cursor_put(qkey, offset + raw_items.len(), lsi, lc);
                Some(encoded)
            } else {
                None
            }
        } else {
            None
        };
        let has_dups = ready.as_ref().is_some_and(|r| r.has_dups[versions::kix(ck)]);
        let items = self.web_prefer(raw_items, mk, cat, &sources_kind, has_dups);
        let kinds = self.web_source_kinds();
        let out: Vec<Value> = self.rt.read(|st| {
            items
                .iter()
                .map(|m| {
                    let wid = self.web_disambiguated_id(st, m);
                    item_json_for(m, &kinds, Some(&wid))
                })
                .collect()
        });
        let mut resp = json!({"total": total, "items": out});
        if let Some(nc) = next_cursor {
            resp["next"] = json!(nc);
        }
        Ok(resp.to_string())
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn web_page_global_rating(
        &self,
        mk: MediaKind,
        cat: Option<&str>,
        offset: usize,
        limit: usize,
        min10: u16,
        pid: i64,
        rev: u64,
        lk: bool,
        ratings_rev: u64,
        signature: &str,
        extra_locked: &[String],
        extra_key: &str,
        sources_kind: &[(String, SourceKind)],
        counts: &[usize],
        ready: Option<&versions::ReadyVersions>,
        start_cur: Option<(usize, iptv_store::Cursor)>,
    ) -> Result<(Vec<MediaItem>, Option<(usize, iptv_store::Cursor)>), iptv_store::StoreError> {
        use iptv_store::Cursor;
        let ck = mk.store_kind();
        let kc = match mk { MediaKind::Movie => 'v', _ => 's' };
        let opts = PageOpts { by_rating: true, min_rating10: min10 };

        let raw_cats: Vec<Option<&str>> = sources_kind
            .iter()
            .enumerate()
            .map(|(si, (src, sk))| {
                if counts[si] == 0 {
                    return None;
                }
                match cat {
                    Some(wc) => raw_cat_for_source(sources_kind, src, *sk, wc),
                    None => Some(""),
                }
            })
            .collect();
        let mut hists: Vec<Option<[usize; 101]>> = vec![None; sources_kind.len()];
        let mut dup_hists: Vec<[usize; 101]> = vec![[0usize; 101]; sources_kind.len()];
        let mut rated_net: Vec<Option<usize>> = vec![None; sources_kind.len()];
        let mut rated_max: Vec<Option<u16>> = vec![None; sources_kind.len()];
        if cat.is_none() {
            let cache = lock(&self.web_versions);
            for (si, (src, sk)) in sources_kind.iter().enumerate() {
                if counts[si] == 0 {
                    continue;
                }
                let extra_src_key = if *sk == SourceKind::Xtream { "" } else { extra_key };
                let hkey = format!("hist|{signature}|{src}|{pid}|{rev}|{lk}|{kc}|{ratings_rev}|{extra_src_key}");
                if let Some(hist) = cache.rating_hists.get(&hkey).copied() {
                    let dup_h = ready
                        .map(|r| r.dup_rated_hist_for(ck, src, min10))
                        .unwrap_or([0usize; 101]);
                    let m_idx = usize::from(min10.min(100));
                    rated_net[si] = Some(hist[m_idx].saturating_sub(dup_h[m_idx]));
                    rated_max[si] = hist.iter().rposition(|&c| c > 0).map(|x| x as u16);
                    dup_hists[si] = dup_h;
                    hists[si] = Some(hist);
                }
            }
        }

        let scope_for_si = |si: usize, rated_only: bool| -> iptv_store::MultiSourceScope<'_> {
            let (src, sk) = &sources_kind[si];
            let extra_src: &[String] = if *sk == SourceKind::Xtream { &[] } else { extra_locked };
            let mut scope = match ready {
                Some(r) => r.scope_for(ck, src, cat, extra_src, min10),
                None => iptv_store::MultiSourceScope {
                    extra_locked_categories: extra_src,
                    ..Default::default()
                },
            };
            scope.rated_count_hint = rated_net[si];
            scope.rated_max_r10 = rated_max[si];
            scope.rated_only = rated_only;
            scope
        };

        let rating_sort_key = |si: usize, c: &Cursor| -> (i64, i64, i64, usize, i64) {
            match *c {
                Cursor::Rating { nulls, neg_rating, neg_votes, pos } => (nulls, neg_rating, neg_votes, si, pos),
                Cursor::Pos(pos) => (1, 0, 0, si, pos),
            }
        };

        let per_source_from = |last_si: usize, c: Cursor| -> Vec<Option<Cursor>> {
            let Cursor::Rating { nulls, neg_rating, neg_votes, pos } = c else {
                return vec![None; sources_kind.len()];
            };
            (0..sources_kind.len())
                .map(|si| {
                    let adj_pos = if si < last_si { i64::MAX } else if si == last_si { pos } else { -1 };
                    Some(Cursor::Rating { nulls, neg_rating, neg_votes, pos: adj_pos })
                })
                .collect()
        };

        let mut raw_items: Vec<MediaItem> = Vec::with_capacity(limit);
        let mut last_pos: Option<(usize, Cursor)> = None;

        self.rt.read(|st| -> Result<(), iptv_store::StoreError> {
            let merge_rated = |per_source_after: &[Option<Cursor>], step_limit: usize| -> Result<Vec<(usize, MediaItem, Cursor)>, iptv_store::StoreError> {
                let mut merged: Vec<(usize, MediaItem, Cursor)> = Vec::new();
                for (si, (src, _)) in sources_kind.iter().enumerate() {
                    let Some(rc_opt) = raw_cats[si] else { continue };
                    let raw_cat = cat.map(|_| rc_opt);
                    if rated_net[si] == Some(0) {
                        continue;
                    }
                    if let Some(rmax) = rated_max[si] {
                        if rmax < min10 {
                            continue;
                        }
                        if merged.len() >= step_limit {
                            merged.sort_unstable_by_key(|(s, _, c)| rating_sort_key(*s, c));
                            if let Some((_, _, Cursor::Rating { neg_rating, .. })) = merged.get(step_limit - 1) {
                                if -(*neg_rating) > i64::from(rmax) {
                                    continue;
                                }
                            }
                        }
                    }
                    let scope = scope_for_si(si, true);
                    let rows = self.web_fetch_multi_cursors(st, mk, src, raw_cat, pid, opts, lk, per_source_after[si].as_ref(), 0, step_limit, &scope)?;
                    for (it, cur) in rows {
                        merged.push((si, it, cur));
                    }
                }
                merged.sort_unstable_by_key(|(si, _, c)| rating_sort_key(*si, c));
                merged.truncate(step_limit);
                Ok(merged)
            };

            let fill_unrated_tail = |start_si: usize, start_cur: Option<Cursor>, raw_items: &mut Vec<MediaItem>, last_pos: &mut Option<(usize, Cursor)>| -> Result<(), iptv_store::StoreError> {
                if min10 > 0 {
                    return Ok(());
                }
                let mut si = start_si;
                let mut cur_opt = start_cur;
                while raw_items.len() < limit && si < sources_kind.len() {
                    let Some(rc_opt) = raw_cats[si] else {
                        si += 1;
                        cur_opt = Some(Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: -1 });
                        continue;
                    };
                    let raw_cat = cat.map(|_| rc_opt);
                    let left = limit - raw_items.len();
                    let scope = scope_for_si(si, false);
                    let rows = self.web_fetch_multi_cursors(st, mk, &sources_kind[si].0, raw_cat, pid, opts, lk, cur_opt.as_ref(), 0, left, &scope)?;
                    let got = rows.len();
                    for (it, cur) in rows {
                        raw_items.push(it);
                        *last_pos = Some((si, cur));
                    }
                    if got < left {
                        si += 1;
                        cur_opt = Some(Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: -1 });
                    } else {
                        break;
                    }
                }
                Ok(())
            };

            // 1. Cursor explícito ou em cache
            if let Some((lsi, lc)) = start_cur {
                if let Cursor::Rating { nulls: 1, .. } = lc {
                    fill_unrated_tail(lsi, Some(lc), &mut raw_items, &mut last_pos)?;
                    return Ok(());
                }
                let per_source = per_source_from(lsi, lc);
                for (si, it, cur) in merge_rated(&per_source, limit)? {
                    raw_items.push(it);
                    last_pos = Some((si, cur));
                }
                if raw_items.len() < limit && min10 == 0 {
                    let unrated_start = Some(Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: -1 });
                    fill_unrated_tail(0, unrated_start, &mut raw_items, &mut last_pos)?;
                }
                return Ok(());
            }

            // 2. Offset == 0 (página inicial)
            if offset == 0 {
                let per_source = vec![None; sources_kind.len()];
                for (si, it, cur) in merge_rated(&per_source, limit)? {
                    raw_items.push(it);
                    last_pos = Some((si, cur));
                }
                if raw_items.len() < limit && min10 == 0 {
                    let unrated_start = Some(Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: -1 });
                    fill_unrated_tail(0, unrated_start, &mut raw_items, &mut last_pos)?;
                }
                return Ok(());
            }

            // 3. Salto direto na parte sem nota (`offset >= total_rated`) quando os histogramas estão prontos
            if cat.is_none() && min10 == 0 && rated_net.iter().enumerate().all(|(si, rn)| counts[si] == 0 || rn.is_some()) {
                let total_rated: usize = rated_net.iter().flatten().sum();
                if offset >= total_rated {
                    let mut rem_unrated = offset - total_rated;
                    let mut si = 0usize;
                    while raw_items.len() < limit && si < sources_kind.len() {
                        let rn = rated_net[si].unwrap_or(0);
                        let unrated_si = counts[si].saturating_sub(rn);
                        if rem_unrated >= unrated_si {
                            rem_unrated -= unrated_si;
                            si += 1;
                            continue;
                        }
                        let left = limit - raw_items.len();
                        let scope = scope_for_si(si, false);
                        let rows = self.web_fetch_multi_cursors(st, mk, &sources_kind[si].0, None, pid, opts, lk, None, rn + rem_unrated, left, &scope)?;
                        let got = rows.len();
                        for (it, cur) in rows {
                            raw_items.push(it);
                            last_pos = Some((si, cur));
                        }
                        rem_unrated = 0;
                        if got < left {
                            si += 1;
                        } else {
                            break;
                        }
                    }
                    return Ok(());
                }
            }

            // 4. Salto por offset dentro dos itens com nota (via histograma líquido quando disponível, ou em lotes)
            let mut to_skip = offset;
            let mut per_source = vec![None; sources_kind.len()];
            if cat.is_none()
                && hists.iter().enumerate().all(|(si, h)| counts[si] == 0 || h.is_some())
                && (ready.is_some() || counts.iter().filter(|&&c| c > 0).count() <= 1)
            {
                let mut net_hist = [0usize; 101];
                for (si, _) in sources_kind.iter().enumerate() {
                    let Some(h) = hists[si] else { continue };
                    let dup_h = dup_hists[si];
                    for r in (min10 as usize)..=100 {
                        net_hist[r] += h[r].saturating_sub(dup_h[r]);
                    }
                }
                if let Some(target_r10) = ((min10 as usize)..=100).rev().find(|&r| net_hist[r] > offset) {
                    let above = if target_r10 == 100 { 0 } else { net_hist[target_r10 + 1] };
                    to_skip = offset - above;
                    let start = Cursor::Rating {
                        nulls: 0,
                        neg_rating: -(target_r10 as i64 + 1),
                        neg_votes: 0,
                        pos: i64::MAX,
                    };
                    per_source = vec![Some(start); sources_kind.len()];
                }
            }

            while raw_items.len() < limit {
                let batch = (to_skip + (limit - raw_items.len())).clamp(limit, 500);
                let merged = merge_rated(&per_source, batch)?;
                if merged.is_empty() {
                    break;
                }
                let mlen = merged.len();
                let last_entry = merged.last().map(|(si, _, cur)| (*si, *cur));
                if mlen <= to_skip {
                    to_skip -= mlen;
                } else {
                    for (si, it, cur) in merged.into_iter().skip(to_skip) {
                        raw_items.push(it);
                        last_pos = Some((si, cur));
                        if raw_items.len() >= limit {
                            break;
                        }
                    }
                    to_skip = 0;
                }
                if mlen < batch {
                    break;
                }
                if let Some((lsi, lc)) = last_entry {
                    per_source = per_source_from(lsi, lc);
                } else {
                    break;
                }
            }
            if raw_items.len() < limit && min10 == 0 {
                // Caso raro: offset caiu perto da transição entre com nota e sem nota.
                let mut si = 0usize;
                let mut cur_opt = Some(Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: -1 });
                while raw_items.len() < limit && si < sources_kind.len() {
                    let Some(rc_opt) = raw_cats[si] else {
                        si += 1;
                        continue;
                    };
                    let raw_cat = cat.map(|_| rc_opt);
                    let left = to_skip + (limit - raw_items.len());
                    let scope = scope_for_si(si, false);
                    let rows = self.web_fetch_multi_cursors(st, mk, &sources_kind[si].0, raw_cat, pid, opts, lk, cur_opt.as_ref(), 0, left, &scope)?;
                    let got = rows.len();
                    let last_cur = rows.last().map(|(_, c)| *c);
                    if got <= to_skip {
                        to_skip -= got;
                    } else {
                        for (it, cur) in rows.into_iter().skip(to_skip) {
                            raw_items.push(it);
                            last_pos = Some((si, cur));
                            if raw_items.len() >= limit {
                                break;
                            }
                        }
                        to_skip = 0;
                    }
                    if got < left {
                        si += 1;
                        cur_opt = Some(Cursor::Rating { nulls: 1, neg_rating: 0, neg_votes: 0, pos: -1 });
                    } else if to_skip > 0 {
                        cur_opt = last_cur;
                    } else {
                        break;
                    }
                }
            }
            Ok(())
        })?;

        Ok((raw_items, last_pos))
    }

    #[allow(clippy::too_many_arguments)]
    fn web_fetch_multi_cursors(
        &self,
        st: &Store,
        kind: MediaKind,
        src: &str,
        cat: Option<&str>,
        pid: i64,
        opts: PageOpts,
        lk: bool,
        after: Option<&iptv_store::Cursor>,
        offset: usize,
        limit: usize,
        scope: &iptv_store::MultiSourceScope<'_>,
    ) -> Result<Vec<(MediaItem, iptv_store::Cursor)>, iptv_store::StoreError> {
        Ok(match kind {
            MediaKind::Movie => {
                let favs = self.fav_set(st, src, CategoryKind::Vod);
                st.vod_page_multi_with_cursors(pid, src, cat, after, offset, limit, opts, lk, scope)?
                    .into_iter()
                    .map(|(v, cur)| {
                        let f = favs.contains(&v.id);
                        (with_imdb(st, MediaItem::from_vod(v, f, 0)), cur)
                    })
                    .collect()
            }
            _ => {
                let favs = self.fav_set(st, src, CategoryKind::Series);
                st.series_page_multi_with_cursors(pid, src, cat, after, offset, limit, opts, lk, scope)?
                    .into_iter()
                    .map(|(s, cur)| {
                        let f = favs.contains(&s.id);
                        (with_imdb(st, MediaItem::from_series(s, f)), cur)
                    })
                    .collect()
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn web_fetch_multi(
        &self,
        st: &Store,
        kind: MediaKind,
        src: &str,
        cat: Option<&str>,
        pid: i64,
        opts: PageOpts,
        lk: bool,
        after: Option<&iptv_store::Cursor>,
        offset: usize,
        limit: usize,
        scope: &iptv_store::MultiSourceScope<'_>,
    ) -> Result<(Vec<MediaItem>, Option<iptv_store::Cursor>), iptv_store::StoreError> {
        Ok(match kind {
            MediaKind::Live => {
                let favs = self.fav_set(st, src, CategoryKind::Live);
                let (rows, cur) = st.channels_page_multi(pid, src, cat, after, offset, limit, lk, scope)?;
                (rows.into_iter().map(|c| { let f = favs.contains(&c.id); MediaItem::from_channel(c, f) }).collect(), cur)
            }
            MediaKind::Movie => {
                let favs = self.fav_set(st, src, CategoryKind::Vod);
                let (rows, cur) = st.vod_page_multi(pid, src, cat, after, offset, limit, opts, lk, scope)?;
                (rows.into_iter().map(|v| { let f = favs.contains(&v.id); with_imdb(st, MediaItem::from_vod(v, f, 0)) }).collect(), cur)
            }
            _ => {
                let favs = self.fav_set(st, src, CategoryKind::Series);
                let (rows, cur) = st.series_page_multi(pid, src, cat, after, offset, limit, opts, lk, scope)?;
                (rows.into_iter().map(|s| { let f = favs.contains(&s.id); with_imdb(st, MediaItem::from_series(s, f)) }).collect(), cur)
            }
        })
    }

    fn web_series_info(&self, id: &str) -> Result<String, String> {
        let m = self.web_lookup(id).filter(|m| m.kind == MediaKind::Series && self.web_item_visible(m));
        let Some(m) = m else { return Ok(s("null")) };
        let det = self.series_info_ex(m.source_id.clone(), m.id.clone(), self.web_session_unlocked()).map_err(|e| e.to_string())?;
        let Some(det) = det else { return Ok(s("null")) };
        let kinds = self.web_source_kinds();
        let mut v = item_json_for(&det.item, &kinds, Some(id));
        v["loaded"] = json!(true);
        v["seasons"] = json!(det
            .seasons
            .iter()
            .map(|se| json!({"season": se.number, "episodes": se.episodes.iter().map(|ep| item_json_for(ep, &kinds, None)).collect::<Vec<_>>()}))
            .collect::<Vec<_>>());
        Ok(s(v.to_string()))
    }

    fn web_dispatch(&self, method: &str, a: &[Value]) -> Result<String, String> {
        let nullable = |v: Option<Value>| s(v.map_or_else(|| "null".to_string(), |v| v.to_string()));
        if let Some(reply) = self.web_epg(method, a) {
            return reply;
        }
        Ok(match method {
            // ---- estado reativo
            "snapshot_json" => s(self.web_snapshot().to_string()),
            "dispatch" => s(self.web_action(&arg_str(a, 0))?),
            "set_live_context" => {
                *lock(&self.web_live_context) = arg_str(a, 0);
                undef()
            }
            "t" => s(i18n::t(self.rt.snapshot().settings.language, &arg_str(a, 0))),
            "profiles" => {
                let active = self.rt.snapshot().profile.id.clone();
                let list: Vec<Value> = self
                    .profiles()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|p| json!({"id": p.id.to_string(), "name": p.name, "child": p.child, "has_pin": p.has_pin, "ask_pin_on_open": p.ask_pin_on_open}))
                    .collect();
                s(json!({"profiles": list, "active": active, "auth_pending": self.rt.pending_profile_id().is_some()}).to_string())
            }
            "anonymous" => b(self.anonymous()),
            "set_anonymous" => {
                if self.rt.pending_profile_id().is_some() {
                    return Err("perfil pendente".into());
                }
                self.set_anonymous(arg_bool(a, 0));
                self.bump_recommendation_revision();
                undef()
            }
            "stamp_undated_votes" => b(false),
            "has_pin" => b(self.rt.read(|st| st.has_pin()).map_err(|e| e.to_string())?),
            "source_enabled" => b(self.source_enabled(arg_str(a, 0)).map_err(|e| e.to_string())?),
            // Ajustes › Listas lê isto como JSON: sem resposta a seção inteira não abre
            "source_counts" => {
                let c = self.source_stats(arg_str(a, 0)).map_err(|e| e.to_string())?;
                s(json!({"live": c.channels, "vod": c.movies, "series": c.series}).to_string())
            }
            "source_catalog_count" => {
                let id = arg_str(a, 0);
                let total = self
                    .rt
                    .read(|st| {
                        if st.source(&id).ok().flatten().is_none() {
                            Ok(0)
                        } else {
                            st.source_catalog_count(&id)
                        }
                    })
                    .map_err(store_err)?;
                n(total as f64)
            }
            "busy_sources" => s(json!(self.rt.busy_sources()).to_string()),
            "set_source_enabled" => {
                self.set_source_enabled(arg_str(a, 0), arg_bool(a, 1)).map_err(|e| e.to_string())?;
                self.forget_web_caches();
                undef()
            }
            "use_only_source" => {
                self.use_only_source(arg_str(a, 0)).map_err(|e| e.to_string())?;
                self.forget_web_caches();
                undef()
            }
            "enable_all_sources" => {
                self.enable_all_sources().map_err(|e| e.to_string())?;
                self.forget_web_caches();
                undef()
            }
            "verify_current_profile_access" => {
                if self.rt.pending_profile_id().is_some() {
                    return Ok(b(false));
                }
                b(self.verify_current_profile_access(arg_pid(a, 0)?, arg_str(a, 1)).unwrap_or(false))
            }
            "verify_main_profile_pin" => {
                b(self.verify_main_profile_pin_inner(&arg_str(a, 0)).unwrap_or(false))
            }
            "sensitive_allowed" => b(self.web_sensitive_allowed()),
            "unlock" => {
                let ok = self.verify_pin(arg_str(a, 0)).unwrap_or(false);
                self.web_unlocked.store(if ok { self.profile_id() as u64 + 1 } else { 0 }, Ordering::SeqCst);
                // PIN errado também fecha a sessão: o que estiver tocando precisa ser conferido de novo (como o wasm)
                self.web_access_changed();
                self.on_web_access_flipped();
                b(ok)
            }
            "lock" | "lock_now" => {
                self.web_unlocked.store(0, Ordering::SeqCst);
                self.web_access_changed();
                self.on_web_access_flipped();
                if self.web_active_child() && self.rt.snapshot().screen == Screen::Settings {
                    self.rt.dispatch(Action::Navigate(Screen::Home));
                }
                undef()
            }
            "select_profile" | "select_profile_with_pin" => {
                let id = arg_pid(a, 0)?;
                let prev = self.profile_id();
                let r = if method == "select_profile" { self.select_profile(id) } else { self.select_profile_with_pin(id, arg_str(a, 1)) };
                r.map_err(|e| e.to_string())?;
                if prev != id {
                    let _ = self.rt.write(|st| st.reconcile_interrupted_recordings(unix_now()));
                }
                // trocar de perfil sempre volta a bloquear (como o wasm): adulto -> criança -> adulto volta travado
                self.web_unlocked.store(0, Ordering::SeqCst);
                self.web_access_changed();
                self.forget_web_caches();
                undef()
            }
            "profile_pin_wait_seconds" => n(self.profile_pin_wait_seconds(arg_pid(a, 0)?).map_err(|e| e.to_string())? as f64),
            "add_profile" => {
                self.add_profile(arg_str(a, 1)).map_err(|e| e.to_string())?;
                undef()
            }
            "rename_profile" => {
                self.rename_profile(arg_pid(a, 0)?, arg_str(a, 1)).map_err(|e| e.to_string())?;
                undef()
            }
            "remove_profile" => {
                self.remove_profile(arg_pid(a, 0)?).map_err(|e| e.to_string())?;
                self.web_unlocked.store(0, Ordering::SeqCst);
                self.web_access_changed();
                self.forget_web_caches();
                undef()
            }
            "set_profile_avatar" => {
                let path = a.get(2).and_then(Value::as_str).map(str::to_string);
                self.set_profile_avatar(arg_pid(a, 0)?, arg_u32(a, 1).min(255) as u8, path).map_err(|e| e.to_string())?;
                undef()
            }
            // ---- áudio por perfil: mesma semântica e mesmos erros do `Engine` wasm
            "audio_prefs" => {
                let id = arg_pid(a, 0)?;
                s(self.rt.read(|st| st.audio_prefs(id)).map_err(|e| e.to_string())?.to_json())
            }
            "set_audio_prefs" => {
                let id = arg_pid(a, 0)?;
                let prefs = iptv_core::audio::AudioPrefs::parse_json(&arg_str(a, 1))?;
                self.set_audio_prefs(id, prefs.into()).map_err(web_err)?;
                undef()
            }
            "audio_migrated" => b(self.rt.read(|st| st.audio_migrated()).map_err(|e| e.to_string())?),
            // migração única do mapa antigo da página; não depende de PIN (só preenche perfil sem registro)
            "migrate_audio_prefs" => {
                let map: Value = serde_json::from_str(&arg_str(a, 0)).map_err(|e| format!("áudio inválido: {e}"))?;
                let legacy = iptv_core::audio::AudioPrefs::legacy_map(&map);
                n(f64::from(self.rt.write(|st| st.migrate_audio_prefs(&legacy)).map_err(|e| e.to_string())?))
            }
            "export_config" => s(self.export_config().map_err(|e| e.to_string())?),
            "cloud_backup_generate" => s(iptv_core::cloud_backup::generate_backup_code()),
            "cloud_backup_parse" => s(iptv_core::cloud_backup::parse_backup_code_json(&arg_str(a, 0)).map_err(|e| e.to_string())?),
            "cloud_backup_token" => s(self.cloud_backup_token_json(&arg_str(a, 0), &arg_str(a, 1)).map_err(web_err)?),
            "cloud_backup_seal" => s(self.cloud_backup_seal_json(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 3)).map_err(web_err)?),
            "cloud_backup_open" => s(self.cloud_backup_open_json(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2)).map_err(web_err)?),
            "cloud_backup_has_code" => b(self.web_sensitive_allowed() && self.cloud_backup_has_code()),
            "cloud_backup_saved_code" => s(self.cloud_backup_saved_code(&arg_str(a, 0)).map_err(web_err)?),
            "cloud_backup_forget_code" => b(self.cloud_backup_forget_code(&arg_str(a, 0), &arg_str(a, 1)).map_err(web_err)?),
            "account_password_strength" => {
                let u = arg_str(a, 1);
                let res = iptv_core::account::evaluate_password(&arg_str(a, 0), (!u.trim().is_empty()).then_some(u.as_str()));
                s(serde_json::to_string(&res).map_err(|e| e.to_string())?)
            }
            "account_normalize_username" => s(iptv_core::account::normalize_username(&arg_str(a, 0)).map_err(|e| e.to_string())?),
            "account_derive_auth" => {
                let k = iptv_core::account::derive_account_keys(&arg_str(a, 0), &arg_str(a, 1)).map_err(|e| e.to_string())?;
                s(serde_json::json!({ "account_id": k.account_id, "write_token": &*k.write_token }).to_string())
            }
            "account_derive_recovery" => {
                let r = iptv_core::account::derive_recovery_keys(&arg_str(a, 0)).map_err(|e| e.to_string())?;
                s(serde_json::json!({ "recovery_id": r.recovery_id, "recovery_token": &*r.write_token, "formatted_code": r.formatted_code }).to_string())
            }
            "account_generate_drawer_id" => s(iptv_core::account::generate_drawer_id()),
            "account_resolve_conflict" => {
                let res = iptv_core::account::resolve_drawer_conflict(
                    arg_f64(a, 0) as u64,
                    arg_bool(a, 1),
                    arg_f64(a, 2) as u64,
                    arg_f64(a, 3) as u64,
                    arg_f64(a, 4) as u64,
                );
                let label = match res {
                    iptv_core::account::ConflictResolution::InSync => "in_sync",
                    iptv_core::account::ConflictResolution::PushLocal => "push_local",
                    iptv_core::account::ConflictResolution::RemoteChangedNeedsConfirmation => "remote_changed_needs_confirmation",
                    iptv_core::account::ConflictResolution::RemoteWinsLocalDiscarded => "remote_wins_local_discarded",
                };
                s(label)
            }
            "account_has_session" => b(self.web_sensitive_allowed() && self.account_has_session()),
            "account_session_info" => {
                if !self.web_sensitive_allowed() {
                    s(serde_json::json!({"connected": false}).to_string())
                } else {
                    s(self.account_session_info_json().map_err(web_err)?)
                }
            }
            "account_session_auth" => s(self.account_session_auth_json(&arg_str(a, 0)).map_err(web_err)?),
            "account_session_update" => {
                self.account_session_update_json(&arg_str(a, 0), &arg_str(a, 1)).map_err(web_err)?;
                undef()
            }
            "account_session_commit" => {
                self.account_session_commit(&arg_str(a, 0)).map_err(web_err)?;
                undef()
            }
            "account_session_mark_dirty" => {
                self.account_session_mark_dirty(arg_bool(a, 0)).map_err(web_err)?;
                undef()
            }
            "account_session_clear" => b(self.account_session_clear(&arg_str(a, 0)).map_err(web_err)?),
            "account_tv_create" => s(self.account_tv_create_json(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2), arg_f64(a, 3) as i64, &arg_str(a, 4)).map_err(web_err)?),
            "account_tv_unlock" => s(self.account_tv_unlock_json(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2), &arg_str(a, 3)).map_err(web_err)?),
            "account_tv_unlock_recovery" => s(self.account_tv_unlock_recovery_json(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2)).map_err(web_err)?),
            "account_tv_bind_device" => s(self.account_tv_bind_device_json(&arg_str(a, 0), &arg_str(a, 2), &arg_str(a, 3), arg_f64(a, 4) as i64, &arg_str(a, 5)).map_err(web_err)?),
            "account_seal_index" => s(self.account_seal_index_json(&arg_str(a, 0), &arg_str(a, 2), &arg_str(a, 3)).map_err(web_err)?),
            "account_tv_seal_drawer" => s(self.account_tv_seal_drawer_json(&arg_str(a, 5), arg_f64(a, 3) as u64, arg_f64(a, 4) as i64, &arg_str(a, 7)).map_err(web_err)?),
            "account_tv_preview_drawer" => s(self.account_tv_preview_drawer_json(&arg_str(a, 1), &arg_str(a, 2), &arg_str(a, 3)).map_err(web_err)?),
            "account_tv_apply_drawer" => s(self.account_tv_apply_drawer_json(&arg_str(a, 1), &arg_str(a, 2), &arg_str(a, 3), &arg_str(a, 4)).map_err(web_err)?),
            // o registro nativo se liga sozinho ao aparelho guardado no cofre
            "account_deletions_bind" => undef(),
            "account_deletions_published" => {
                self.account_deletions_published().map_err(web_err)?;
                undef()
            }
            "account_tv_rewrap_password" => s(self.account_tv_rewrap_password_json(&arg_str(a, 0), &arg_str(a, 2), &arg_str(a, 3), &arg_str(a, 4)).map_err(web_err)?),
            "account_tv_rotate_recovery" => s(self.account_tv_rotate_recovery_json(&arg_str(a, 0), &arg_str(a, 2)).map_err(web_err)?),
            "set_profile_pin" => {
                self.set_profile_pin(arg_pid(a, 0)?, arg_str(a, 1), arg_str(a, 2), arg_bool(a, 3)).map_err(|e| e.to_string())?;
                undef()
            }
            "set_pin" => {
                self.set_pin(arg_str(a, 0)).map_err(|e| e.to_string())?;
                undef()
            }
            "set_pin_with_profiles" => {
                let map: Map<String, Value> = serde_json::from_str(&arg_str(a, 1)).map_err(|e| format!("provas invalidas: {e}"))?;
                let proofs: Vec<(i64, String)> = map.iter().map(|(k, v)| (k.parse().unwrap_or(-1), v.as_str().unwrap_or_default().to_string())).collect();
                self.set_pin_with_profiles(arg_str(a, 0), serde_json::to_string(&proofs).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                undef()
            }
            "change_pin" => {
                // PIN novo vazio = remover o PIN (como o wasm)
                if arg_str(a, 1).is_empty() {
                    self.clear_pin(arg_str(a, 0)).map_err(|e| e.to_string())?;
                } else {
                    self.change_pin(arg_str(a, 0), arg_str(a, 1)).map_err(|e| e.to_string())?;
                }
                self.web_unlocked.store(0, Ordering::SeqCst);
                self.web_access_changed();
                self.on_web_access_flipped();
                undef()
            }
            "configure_child" => {
                let (id, pin) = (arg_pid(a, 0)?, arg_str(a, 2));
                let mut policy = self.child_policy(id, pin.clone()).map_err(|e| e.to_string())?;
                policy.child = arg_bool(a, 1);
                self.set_child_policy(id, policy, pin).map_err(|e| e.to_string())?;
                self.forget_web_caches();
                undef()
            }
            "set_child_grant" => {
                let (id, pin) = (arg_pid(a, 0)?, arg_str(a, 5));
                let kind = media_kind(&arg_str(a, 2)).ok_or("tipo desconhecido")?;
                let (source, category) = (arg_str(a, 1), arg_str(a, 3));
                if source.is_empty() || category.is_empty() {
                    return Err("categoria invalida".into());
                }
                let mut policy = self.child_policy(id, pin.clone()).map_err(|e| e.to_string())?;
                policy.allowed.retain(|g| !(g.source_id == source && g.kind == kind && g.category_id == category));
                if arg_bool(a, 4) {
                    policy.allowed.push(ChildCategoryGrant { source_id: source, kind, category_id: category });
                }
                self.set_child_policy(id, policy, pin).map_err(|e| e.to_string())?;
                self.forget_web_caches();
                undef()
            }
            "child_categories" => {
                let (id, pin) = (arg_pid(a, 0)?, arg_str(a, 1));
                let mut out: Vec<Value> = Vec::new();
                for src in self.rt.snapshot().sources.iter().map(|x| x.id.clone()) {
                    for (k, name) in [(MediaKind::Live, "live"), (MediaKind::Movie, "vod"), (MediaKind::Series, "series")] {
                        for o in self.child_categories(id, src.clone(), k, pin.clone()).map_err(|e| e.to_string())? {
                            out.push(json!({"source": src, "kind": name, "id": o.id, "name": o.name, "allowed": o.allowed}));
                        }
                    }
                }
                s(Value::Array(out).to_string())
            }
            "set_category_locked" => {
                let id = arg_str(a, 0);
                let lock_it = arg_bool(a, 1);
                // desbloquear exige a sessão liberada pelo PIN (sem PIN cadastrado a sessão já está liberada)
                if !lock_it && !self.web_session_unlocked() {
                    return Err("desbloquear categoria exige o PIN".into());
                }
                // aplica em TODAS as fontes cadastradas, inclusive desligadas (B1)
                let all_sources = self.web_all_sources_with_kind();
                let mut targets: Vec<(String, CategoryKind, String)> = Vec::new();
                self.rt
                    .read(|st| -> Result<(), iptv_store::StoreError> {
                        for k in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
                            let ck = k.store_kind();
                            for (src, sk) in &all_sources {
                                let Some(raw) = raw_cat_for_source(&all_sources, src, *sk, &id) else { continue };
                                if st.categories(src, ck, false)?.iter().any(|c| c.id == raw) {
                                    targets.push((src.clone(), ck, raw.to_string()));
                                }
                            }
                        }
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?;
                if targets.is_empty() {
                    return Err("categoria inexistente".into());
                }
                self.web_set_category_locked_targets(&targets, lock_it).map_err(|e| e.to_string())?;
                self.on_web_category_lock_changed(&targets);
                undef()
            }
            "can_access_resume" => b(self.web_can_access_resume(&arg_str(a, 0), &arg_str(a, 1))),
            // chamado pelo casco quando uma importação termina (zera os totais e caches de agrupamento)
            "invalidate" => {
                self.forget_web_caches();
                undef()
            }
            "catalog_epoch" => s(format!("{}|{}", self.web_signature(&self.web_sources()), if self.web_versions_ready() { 1 } else { 0 })),
            // inicia/verifica montagem em segundo plano do agrupamento sem travar a UI
            "prepare_access_step" => {
                self.ensure_versions_bg();
                b(self.web_versions_ready())
            }
            "retired_cleanup_step" => b(true),
            "access_revision" => n(self.access_revision() as f64),
            "recommendation_revision" => s(self.web_recommendation_revision()),
            // como o wasm: ticket inteiro, ainda válido, e o item ainda visível para a sessão (PIN, categoria, perfil)
            "confirm_playback" => {
                let ticket = arg_f64(a, 1);
                if !(ticket.is_finite() && ticket >= 0.0 && ticket.fract() == 0.0) {
                    return Ok(b(false));
                }
                let ticket = ticket as u64;
                let ok = self.web_lookup(&arg_str(a, 0)).is_some_and(|m| {
                    self.confirm_playback(m.kind, m.source_id.clone(), m.id.clone(), ticket) && self.web_item_visible(&m)
                }) && self.rt.access_ticket_valid(ticket);
                b(ok)
            }

            // ---- catálogo
            "categories" => s(self.web_categories(&arg_str(a, 0))?),
            "organize_categories" => {
                if !self.web_sensitive_allowed() {
                    return Err("PIN necessário".into());
                }
                let src = arg_str(a, 0);
                let mk = media_kind(&arg_str(a, 1)).ok_or("tipo desconhecido")?;
                let include_hidden = arg_bool(a, 2);
                let list = self.categories_for_source(src, mk, include_hidden).map_err(|e| e.to_string())?;
                s(Value::Array(list.into_iter().map(|c| json!({"id": c.id, "name": c.name, "hidden": c.hidden})).collect()).to_string())
            }
            "organize_categories_batch" => {
                if !self.web_sensitive_allowed() {
                    return Err("PIN necessário".into());
                }
                let src = arg_str(a, 0);
                let mk = media_kind(&arg_str(a, 1)).ok_or("tipo desconhecido")?;
                let ids: Vec<String> = serde_json::from_str(&arg_str(a, 2)).map_err(|e| format!("ids inválidos: {e}"))?;
                let action = arg_str(a, 3);
                match action.as_str() {
                    "hide" | "show" => {
                        self.hide_categories(src, mk, ids, action == "hide").map_err(|e| e.to_string())?;
                        self.bump_recommendation_revision();
                    }
                    "up" | "down" | "top" => {
                        self.reorder_categories(src, mk, ids, action).map_err(|e| e.to_string())?;
                        self.forget_web_caches();
                    }
                    _ => return Err("ação desconhecida".into()),
                }
                undef()
            }
            "items_page" => s(self.web_page(a, false)?),
            "items_page_sorted" => s(self.web_page(a, true)?),
            "item" | "vod_info" => {
                let id = arg_str(a, 0);
                let kinds = self.web_source_kinds();
                nullable(self.web_lookup(&id).filter(|m| self.web_item_visible(m)).map(|mut m| {
                    // o progresso vale para o objeto: o da versão mais recente, de qualquer fonte do mesmo título
                    m.progress_secs = self.web_object_progress(&m);
                    item_json_for(&m, &kinds, Some(&id))
                }))
            }
            // todas as versões (fontes) do mesmo título, com a fonte de cada uma; sem chave (sem ano), só o próprio item
            "versions" => {
                let list = self.web_versions_of(&arg_str(a, 0))?;
                let kinds = self.web_source_kinds();
                s(Value::Array(list.iter().map(|(wid, m)| { let mut v = item_json_for(m, &kinds, Some(wid)); v["source"] = json!(m.source_id); v }).collect()).to_string())
            }
            "version_siblings" => s(json!(self.web_version_siblings(&arg_str(a, 0))).to_string()),
            // medição e teste: quantas varreduras de títulos de uma fonte já rodaram (o cache por geração não conta)
            "version_scans" => n(lock(&self.web_versions).scans as f64),
            "version_bg_attempts" => n(lock(&self.web_versions).bg_attempts as f64),
            "version_stats" => s(lock(&self.web_versions).stats.to_json().to_string()),
            "choose_version" => {
                self.web_choose_version(&arg_str(a, 0))?;
                undef()
            }
            "series_info" => self.web_series_info(&arg_str(a, 0))?,
            "channel_by_number" => {
                let num = arg_u32(a, 0);
                let _guard = self.rt.profile_guard();
                let pid = self.profile_id();
                let unlocked = self.web_session_unlocked();
                let mut found: Option<MediaItem> = None;
                for src in self.web_sources() {
                    if let Some(m) = self.rt.read(|st| {
                        st.channel_by_number_ex(&src, num, unlocked).ok().flatten().map(|c| {
                            let f = st.is_favorite(pid, &src, CategoryKind::Live, &c.id).unwrap_or(false);
                            MediaItem::from_channel(c, f)
                        })
                    }) {
                        if self.web_item_visible(&m) {
                            found = Some(m);
                            break;
                        }
                    }
                }
                let kinds = self.web_source_kinds();
                nullable(found.map(|m| item_json_for(&m, &kinds, None)))
            }
            "search" => {
                let all = self.web_search(&arg_str(a, 0), arg_u32(a, 1))?;
                let kinds = self.web_source_kinds();
                s(Value::Array(all.iter().map(|(wid, m)| item_json_for(m, &kinds, Some(wid))).collect()).to_string())
            }
            "continue_watching" => {
                let list = self.web_continue(arg_u32(a, 0), self.web_session_unlocked())?;
                let kinds = self.web_source_kinds();
                s(Value::Array(list.iter().map(|(wid, m)| item_json_for(m, &kinds, Some(wid))).collect()).to_string())
            }
            "set_progress" => {
                let raw_pos = arg_f64(a, 1);
                if self.rt.pending_profile_id().is_some() || !raw_pos.is_finite() || raw_pos <= 0.0 {
                    return Ok(undef());
                }
                let id = arg_str(a, 0);
                let pos = raw_pos as i64;
                let raw_dur = arg_f64(a, 2);
                let dur = (raw_dur.is_finite() && raw_dur > 0.0).then_some(raw_dur as i64);
                if let Some(m) = self.web_lookup(&id).filter(|m| self.web_item_visible(m)) {
                    self.save_progress(m.kind, m.source_id, m.id, pos, dur)
                        .map_err(|e| e.to_string())?;
                }
                undef()
            }
            "set_recommendation_watched" => {
                let ticket = self.rt.access_ticket();
                if self.rt.pending_profile_id().is_some() || self.anonymous() {
                    return Ok(undef());
                }
                let id = arg_str(a, 0);
                let on = arg_bool(a, 1);
                let raw_now = arg_f64(a, 2);
                let now = if raw_now.is_finite() { raw_now as i64 } else { 0 };
                let Some(m) = self.web_lookup(&id).filter(|m| self.web_item_visible(m)) else {
                    return Ok(undef());
                };
                let rec_kind = match m.kind {
                    MediaKind::Movie => "vod",
                    MediaKind::Series => "series",
                    MediaKind::Episode => "episode",
                    MediaKind::Live => return Ok(undef()),
                };
                // A marca vale para todas as versões do título (e do episódio), como na interface.
                let targets = self.web_recommendation_targets(&id, &m, rec_kind);
                let _guard = self.rt.profile_guard();
                if !self.rt.access_ticket_valid(ticket) || self.anonymous() {
                    return Ok(undef());
                }
                let pid = self.profile_id();
                self.rt
                    .write(|st| -> Result<(), iptv_store::StoreError> {
                        for (source_id, target_id) in &targets {
                            st.set_recommendation_watched(pid, source_id, rec_kind, target_id, on, now)?;
                        }
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?;
                self.bump_recommendation_revision();
                undef()
            }
            "clear_history" => {
                let pid = self.profile_id();
                if pid > 0 && self.rt.pending_profile_id().is_none() {
                    self.clear_history(pid).map_err(|e| e.to_string())?;
                    self.bump_recommendation_revision();
                }
                undef()
            }
            "vote" => {
                if self.rt.pending_profile_id().is_some() {
                    return Ok(n(0.0));
                }
                let id = arg_str(a, 0);
                let v = self
                    .web_lookup(&id)
                    .filter(|m| self.web_item_visible(m))
                    .and_then(|m| self.preference(m.kind, m.source_id, m.id).ok())
                    .unwrap_or(0);
                n(f64::from(v))
            }
            "toggle_vote" => {
                let id = arg_str(a, 0);
                let raw_want = arg_f64(a, 1);
                if self.rt.pending_profile_id().is_some() || self.anonymous() || (raw_want != -1.0 && raw_want != 1.0) {
                    return Ok(n(0.0));
                }
                let want = raw_want as i8;
                let Some(m) = self.web_lookup(&id).filter(|m| self.web_item_visible(m)) else {
                    return Ok(n(0.0));
                };
                if matches!(m.kind, MediaKind::Live | MediaKind::Episode) {
                    return Ok(n(0.0));
                }
                let cur = self.preference(m.kind, m.source_id.clone(), m.id.clone()).unwrap_or(0);
                let next = if cur == want { 0 } else { want };
                self.set_preference(m.kind, m.source_id, m.id, next).map_err(|e| e.to_string())?;
                n(f64::from(next))
            }
            "clear_recommendation_history" => {
                if self.rt.pending_profile_id().is_none() && !self.anonymous() {
                    let raw_now = arg_f64(a, 0);
                    let pid = self.profile_id();
                    if raw_now.is_finite() && raw_now > 0.0 {
                        let now = raw_now as i64;
                        self.rt.write(|st| st.clear_preferences_at(pid, now)).map_err(|e| e.to_string())?;
                    } else {
                        self.clear_preferences().map_err(|e| e.to_string())?;
                    }
                    self.bump_recommendation_revision();
                }
                undef()
            }
            "toggle_favorite" => {
                if self.rt.pending_profile_id().is_some() {
                    return Ok(b(false));
                }
                let id = arg_str(a, 0);
                let Some(m) = self.web_lookup(&id).filter(|m| self.web_item_visible(m)) else {
                    return Ok(b(false));
                };
                let pid = self.profile_id();
                let cur = self
                    .rt
                    .read(|st| st.is_favorite(pid, &m.source_id, m.kind.store_kind(), &m.id))
                    .unwrap_or(false);
                let next = !cur;
                self.set_favorite(m.kind, m.source_id, m.id, next).map_err(|e| e.to_string())?;
                b(next)
            }
            "set_favorites_batch" => {
                let ticket = self.rt.access_ticket();
                if self.rt.pending_profile_id().is_some() {
                    return Err("PIN necessário".into());
                }
                let ids: Vec<String> = serde_json::from_str(&arg_str(a, 0)).map_err(|e| format!("ids inválidos: {e}"))?;
                let on = arg_bool(a, 1);
                let refs = ids
                    .into_iter()
                    .map(|id| {
                        self.web_lookup(&id)
                            .filter(|m| self.web_item_visible(m))
                            .map(|m| FavoriteRef { source_id: m.source_id, kind: m.kind, item_id: m.id })
                            .ok_or("item indisponível")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if !refs.is_empty() {
                    self.set_favorites_batch_with_access(refs, on, Some(ticket)).map_err(|e| e.to_string())?;
                }
                undef()
            }
            // Exclusivo do casco fino Android (HomePublisher), de propósito sem espelho no wasm.
            "home_candidates" => {
                if self.rt.pending_profile_id().is_some() {
                    return Ok(s(r#"{"continue":[],"recommendations":[]}"#.to_string()));
                }
                let now_secs = arg_f64(a, 0) as i64;
                let limit = (arg_u32(a, 1) as usize).clamp(1, 50);
                // Não segure `profile_guard` ao chamar `web_continue`/`progress_updated_at` (o mutex não é reentrante).
                let cw = self.web_continue((limit.saturating_mul(2)) as u32, false)?;
                let mut continue_list = Vec::with_capacity(limit);
                for (_, m) in cw {
                    if !self.web_item_visible_for(&m, false) {
                        continue;
                    }
                    let updated = self.progress_updated_at(m.kind, m.source_id.clone(), m.id.clone()).ok().flatten();
                    continue_list.push(home_candidate_json(&m, updated));
                    if continue_list.len() >= limit {
                        break;
                    }
                }
                let rec_rows = {
                    let _guard = self.rt.profile_guard();
                    let pid = self.profile_id();
                    self.rt
                        .read(|st| -> Result<Vec<MediaItem>, iptv_store::StoreError> {
                            let rows = st.recommendations(pid, now_secs, (limit * 4).max(80))?;
                            Ok(rows
                                .into_iter()
                                .map(|row| {
                                    let item = match row.item {
                                        iptv_store::RecommendedCatalogItem::Movie(v) => MediaItem::from_vod(v, row.favorite, row.progress_secs),
                                        iptv_store::RecommendedCatalogItem::Series(s) => MediaItem::from_series(s, row.favorite),
                                    };
                                    with_imdb(st, item)
                                })
                                .collect())
                        })
                        .map_err(|e| e.to_string())?
                };
                let mut rec_list = Vec::with_capacity(limit);
                for m in rec_rows {
                    if !self.web_item_visible_for(&m, false) {
                        continue;
                    }
                    rec_list.push(home_candidate_json(&m, None));
                    if rec_list.len() >= limit {
                        break;
                    }
                }
                s(json!({"continue": continue_list, "recommendations": rec_list}).to_string())
            }
            // Exclusivo do casco fino Android (deep link da tela inicial), de propósito sem espelho no wasm.
            "home_item" => {
                let mk = match arg_str(a, 0).as_str() {
                    "LIVE" | "live" => MediaKind::Live,
                    "MOVIE" | "vod" => MediaKind::Movie,
                    "SERIES" | "series" => MediaKind::Series,
                    "EPISODE" | "episode" => MediaKind::Episode,
                    _ => return Ok(s("null")),
                };
                let src = arg_str(a, 1);
                let raw_id = arg_str(a, 2);
                let wid = encode_source_id(&src, &raw_id);
                let kinds = self.web_source_kinds();
                let found = self.web_lookup(&wid).filter(|m| m.kind == mk && self.web_item_visible_for(m, false));
                nullable(found.map(|mut m| {
                    let web_id = self.rt.read(|st| self.web_disambiguated_id(st, &m));
                    m.progress_secs = self.web_object_progress(&m);
                    item_json_for(&m, &kinds, Some(&web_id))
                }))
            }
            "remove_progress" => {
                let id = arg_str(a, 0);
                if let Some(m) = self.web_lookup(&id) {
                    self.clear_progress(m.kind, m.source_id, m.id).map_err(|e| e.to_string())?;
                }
                undef()
            }
            "restore_progress" => {
                let id = arg_str(a, 0);
                let pos = arg_f64(a, 1) as i64;
                let dur = arg_f64(a, 2) as i64;
                let at = arg_f64(a, 3) as i64;
                if let Some(m) = self.web_lookup(&id).filter(|m| self.web_item_visible(m)) {
                    let pid = self.profile_id();
                    if pid > 0 {
                        let d = (dur > 0).then_some(dur);
                        self.rt.write(|st| st.restore_history_rows(pid, &m.source_id, m.kind.store_kind(), &[(m.id, pos, d, at)])).map_err(|e| e.to_string())?;
                        self.progress_revision.fetch_add(1, Ordering::SeqCst);
                    }
                }
                undef()
            }
            "favorites" => {
                let limit = arg_u32(a, 0) as usize;
                let mut all = Vec::new();
                // sem nenhuma lista (primeiro uso pulado) a resposta é vazia: a página lê sempre um JSON
                if self.active_source().is_ok() {
                    for k in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
                        all.extend(self.favorites(k).map_err(|e| e.to_string())?);
                    }
                }
                // favorito de categoria oculta/bloqueada por PIN some com a sessão travada (como o wasm)
                all.retain(|m| self.web_item_visible(m));
                all.truncate(limit);
                let kinds = self.web_source_kinds();
                s(Value::Array(all.iter().map(|m| item_json_for(m, &kinds, None)).collect()).to_string())
            }

            // ---- reprodução
            "playback_request" => {
                let id = arg_str(a, 0);
                let m = self.web_lookup(&id).filter(|m| self.web_item_visible(m)).ok_or("item não reproduzível")?;
                let info = self.playback_request(m.kind, m.source_id.clone(), m.id.clone()).map_err(|e| e.to_string())?;
                let raw_url = self.rt.read(|st| match m.kind {
                    MediaKind::Live => st.channel(&m.source_id, &m.id).ok().flatten().map(|c| c.url),
                    MediaKind::Movie => st.vod(&m.source_id, &m.id).ok().flatten().map(|v| v.url),
                    MediaKind::Episode => st.episode(&m.source_id, &m.id).ok().flatten().map(|e| e.url),
                    MediaKind::Series => None,
                });
                let mut urls = vec![info.url.clone()];
                if let Some(raw) = raw_url {
                    if let Ok(extra) = self.rt.allowed_urls(&m.source_id, &raw) {
                        for u in extra {
                            if !urls.contains(&u) {
                                urls.push(u);
                            }
                        }
                    }
                }
                if info.is_live {
                    let hls: Vec<String> = urls
                        .iter()
                        .filter_map(|u| iptv_core::xtream::with_live_format(u, "hls"))
                        .collect();
                    for u in hls {
                        if !urls.contains(&u) {
                            urls.push(u);
                        }
                    }
                }
                let headers: Map<String, Value> = info.headers.iter().map(|h| (h.name.clone(), json!(h.value))).collect();
                s(json!({"url": info.url, "urls": urls, "headers": headers, "name": info.title, "live": info.is_live,
                         "access_ticket": info.access_ticket}).to_string())
            }
            "xtream_live_format" => {
                let url = arg_str(a, 0);
                let fmt = arg_str(a, 1);
                match iptv_core::xtream::with_live_format(&url, &fmt) {
                    Some(u) => s(u),
                    None => undef(),
                }
            }
            "set_alt_server" => {
                let src = arg_str(a, 0);
                let val = arg_str(a, 1);
                let opt = (!val.trim().is_empty()).then_some(val);
                self.set_alt_server(src, opt).map_err(|e| e.to_string())?;
                undef()
            }

            "set_tracked_ids" => {
                let tracked: Vec<(String, String, u32, u32)> = serde_json::from_str(&arg_str(a, 0)).map_err(|e| e.to_string())?;
                let ids: Vec<String> = tracked.into_iter().map(|item| item.0).collect();
                self.rt.write(|st| st.set_tracked_ids(&ids)).map_err(|e| e.to_string())?;
                undef()
            }
            "take_rebound_ids" => s(self.rt.read(|st| st.pending_rebound_ids()).map_err(|e| e.to_string())?),
            "ack_rebound_ids" => {
                self.rt.write(|st| st.ack_rebound_ids(&arg_str(a, 0))).map_err(|e| e.to_string())?;
                undef()
            }

            // ---- EPG
            "now_next" => {
                let ids = self.web_open_channel_ids(serde_json::from_str(&arg_str(a, 0)).unwrap_or_default());
                let list = Engine::now_next(self, ids).map_err(|e| e.to_string())?;
                let mut out = Map::new();
                for nn in list {
                    out.insert(
                        nn.channel_id.clone(),
                        json!({"now": nn.now.as_ref().map(|p| programme_json(p, Some(nn.progress))),
                               "next": nn.next.as_ref().map(|p| programme_json(p, None))}),
                    );
                }
                s(Value::Object(out).to_string())
            }
            "epg_window" => {
                let ids = self.web_open_channel_ids(serde_json::from_str(&arg_str(a, 0)).unwrap_or_default());
                let list = Engine::epg_window(self, ids, arg_f64(a, 1) as i64, arg_f64(a, 2) as i64).map_err(|e| e.to_string())?;
                let mut out: Map<String, Value> = Map::new();
                for p in list {
                    if let Some(l) = out.entry(p.channel_id.clone()).or_insert_with(|| json!([])).as_array_mut() {
                        l.push(programme_json(&p, None));
                    }
                }
                s(Value::Object(out).to_string())
            }

            // ---- funções puras que o player e as teclas usam
            "seek_step_ms" => n(f64::from(self.seek_step_ms(arg_u32(a, 0)))),
            "video_resolution" => s(self.video_resolution(arg_f64(a, 0), arg_f64(a, 1))),
            "video_codec" => s(self.video_codec(arg_str(a, 0))),
            "video_hdr" => b(self.video_hdr(arg_str(a, 0))),
            "video_layout" => s(self.video_layout(arg_str(a, 0), arg_str(a, 1), arg_f64(a, 2), arg_f64(a, 3), arg_opt_f64(a, 4), arg_bool(a, 5)).map_err(|e| e.to_string())?),
            "playback_retry_delay" => self.playback_retry_delay(arg_u32(a, 0)).map_or_else(undef, |d| n(f64::from(d))),
            "playback_retry_count" => n(f64::from(self.playback_retry_count())),
            "player_error_kind" => s(self.player_error_kind(arg_str(a, 0), arg_bool(a, 1))),
            "retryable_player_error" => b(self.retryable_player_error(arg_str(a, 0))),
            "playback_error_class" => s(self.playback_error_class(arg_str(a, 0), arg_str(a, 1))),
            "playback_recovery_delay" => self.playback_recovery_delay(arg_str(a, 0), arg_bool(a, 1), arg_u32(a, 2), arg_f64(a, 3)).map_or_else(undef, |d| n(f64::from(d))),
            "other_connections" => n(self.other_connections(arg_f64(a, 0), arg_bool(a, 1))),
            "fresh_connection_info" => b(self.fresh_connection_info(arg_f64(a, 0), arg_f64(a, 1))),
            "connection_warning" => b(self.connection_warning(arg_bool(a, 0), arg_f64(a, 1), arg_f64(a, 2), arg_f64(a, 3), arg_f64(a, 4))),
            "key_profile" => s(self.key_profile(arg_str(a, 0), arg_bool(a, 1), arg_bool(a, 2))),
            "resolve_logical_key" => s(self.resolve_logical_key(arg_str(a, 0), arg_str(a, 1))),
            "allow_key_remap" => b(self.allow_key_remap(arg_bool(a, 0), arg_bool(a, 1), arg_str(a, 2), arg_str(a, 3))),

            // ---- regras puras de TMDb/IMDb, sono, próximo episódio e legendas (a página só pergunta)
            "tmdb_default_limits" => s(self.tmdb_default_limits()),
            "tmdb_estimate_secs" => n(self.tmdb_estimate_secs(arg_f64(a, 0))),
            "tmdb_response" => s(self.tmdb_response(arg_u32(a, 0), arg_bool(a, 1), arg_u32(a, 2), arg_u32(a, 3))),
            "tmdb_worker_count" => n(f64::from(self.tmdb_worker_count(arg_u32(a, 0), arg_u32(a, 1)))),
            "tmdb_stop_failures" => b(self.tmdb_stop_failures(arg_u32(a, 0), arg_u32(a, 1))),
            "tmdb_retry_secs" => n(self.tmdb_retry_secs(arg_opt_f64(a, 0), arg_u32(a, 1), arg_bool(a, 2))),
            "ratings_user_plan" => s(self.ratings_user_plan(arg_bool(a, 0), arg_u32(a, 1), arg_u32(a, 2)).map_err(|e| e.to_string())?),
            "ratings_plan_is_empty" => b(self.ratings_plan_is_empty(arg_bool(a, 0), arg_bool(a, 1), arg_bool(a, 2))),
            "ratings_estimated_mb" => n(f64::from(self.ratings_estimated_mb(arg_bool(a, 0), arg_bool(a, 1)))),
            "sleep_due" => b(self.sleep_due(arg_f64(a, 0), arg_f64(a, 1), arg_bool(a, 2), arg_bool(a, 3))),
            "sleep_warning" => b(self.sleep_warning(arg_f64(a, 0), arg_f64(a, 1), arg_bool(a, 2), arg_f64(a, 3), arg_f64(a, 4), arg_bool(a, 5))),
            "sleep_deadline" => n(self.sleep_deadline(arg_f64(a, 0), arg_f64(a, 1))),
            "sleep_extend" => n(self.sleep_extend(arg_f64(a, 0), arg_f64(a, 1), arg_bool(a, 2))),
            "next_offer" => b(self.next_offer(arg_bool(a, 0), arg_bool(a, 1), arg_bool(a, 2), arg_bool(a, 3))),
            "next_deadline" => n(self.next_deadline(arg_f64(a, 0), arg_bool(a, 1))),
            "next_seconds" => n(self.next_seconds(arg_f64(a, 0), arg_f64(a, 1))),
            "next_episode_due" => b(self.next_episode_due(arg_f64(a, 0), arg_f64(a, 1), arg_opt_f64(a, 2))),
            "intro_skip_target" => self.intro_skip_target(arg_f64(a, 0), arg_f64(a, 1), arg_f64(a, 2)).map_or_else(undef, n),
            "buffer_timeout_seconds" => n(f64::from(iptv_core::playback::buffer_timeout_seconds(arg_u32(a, 0)))),
            "diagnostic_key" => {
                let evidence = serde_json::from_str(&arg_str(a, 0)).map_err(|e| format!("evidências inválidas: {e}"))?;
                s(iptv_core::diagnostics::diagnostic_key(&evidence))
            }
            "connection_limit_explains" => b(iptv_core::diagnostics::connection_limit_explains(
                &arg_str(a, 0),
                arg_u32(a, 1),
                arg_u32(a, 2),
                arg_f64(a, 3) as i64,
                arg_f64(a, 4) as i64,
                arg_bool(a, 5),
            )),
            "xtream_account_info" => {
                let snap = self.rt.snapshot();
                let mut out = Map::new();
                self.rt.read(|st| {
                    for src in snap.sources.iter().filter(|x| x.kind == SourceKind::Xtream) {
                        if let Ok(Some(raw_json)) = st.get_setting(&format!("xtream_conn:{}", src.id)) {
                            if let Ok(val) = serde_json::from_str::<Value>(&raw_json) {
                                if !val.is_null() {
                                    out.insert(src.id.clone(), val);
                                }
                            }
                        }
                    }
                });
                s(Value::Object(out).to_string())
            }
            "subtitle_delay" => n(self.subtitle_delay(arg_f64(a, 0), arg_bool(a, 1))),
            "alternate_live_format" => s(self.alternate_live_format(arg_bool(a, 0), arg_str(a, 1), arg_bool(a, 2), arg_bool(a, 3), arg_bool(a, 4), arg_str(a, 5), arg_bool(a, 6))),
            "remember_live_format" => s(self.remember_live_format(arg_str(a, 0), arg_str(a, 1), arg_str(a, 2), arg_str(a, 3)).map_err(|e| e.to_string())?),

            // ---- gravação por perfil
            "recording_prefs" => {
                if self.rt.pending_profile_id().is_some() {
                    return Err("PIN necessário".into());
                }
                let id = arg_pid(a, 0)?;
                s(self.rt.read(|st| st.recording_prefs(id)).map_err(store_err)?.to_json())
            }
            "set_recording_prefs" => {
                self.require_sensitive().map_err(web_err)?;
                let id = arg_pid(a, 0)?;
                if id != self.profile_id() {
                    return Err("PIN necessário".into());
                }
                let prefs = iptv_core::recording::RecordingPrefs::parse_json(&arg_str(a, 1))?;
                self.rt.write(|st| st.set_recording_prefs(id, &prefs)).map_err(store_err)?;
                undef()
            }
            "accept_recording_notice" => {
                self.require_sensitive().map_err(web_err)?;
                let id = arg_pid(a, 0)?;
                if id != self.profile_id() {
                    return Err("PIN necessário".into());
                }
                let updated = self.rt.write(|st| st.accept_recording_notice(id)).map_err(store_err)?;
                s(updated.to_json())
            }
            "recordings" => {
                if self.rt.pending_profile_id().is_some() {
                    return Err("PIN necessário".into());
                }
                let pid = self.profile_id();
                let list = self.rt.read(|st| st.recordings(pid)).map_err(store_err)?;
                s(serde_json::to_string(&list).map_err(|e| e.to_string())?)
            }
            "recording_can_start" => {
                if self.rt.pending_profile_id().is_some() {
                    return Ok(s(json!({"ok": false, "reason": "pending_profile"}).to_string()));
                }
                let pid = self.profile_id();
                let source_id = arg_str(a, 0);
                let reusing_player_conn = arg_bool(a, 1);
                let conn_json = arg_str(a, 2);
                let player_busy_other = arg_bool(a, 3);
                let free_bytes = arg_f64(a, 4).max(0.0) as u64;
                let now_sec = {
                    let v = arg_f64(a, 5);
                    if v.is_finite() && v > 0.0 { v as i64 } else { unix_now() }
                };
                let freed_player_conn = arg_bool(a, 6);
                let (is_child, prefs, active_recs, used_bytes, db_conn) = self
                    .rt
                    .read(|st| -> Result<_, iptv_store::StoreError> {
                        let child = st.child_policy(pid)?.child;
                        let prefs = st.recording_prefs(pid)?;
                        let active = st.active_recording_count()?;
                        let used = st.total_recording_bytes()?;
                        let raw_conn = if source_id.is_empty() {
                            None
                        } else {
                            st.get_setting(&format!("xtream_conn:{source_id}"))?
                        };
                        Ok((child, prefs, active, used, raw_conn))
                    })
                    .map_err(store_err)?;
                if let Err(reason) = iptv_core::recording::validate_recording_ready(&prefs, is_child, false) {
                    let code = if is_child {
                        "child_forbidden"
                    } else if !prefs.notice_accepted {
                        "notice_required"
                    } else {
                        "disabled"
                    };
                    return Ok(s(json!({"ok": false, "reason": code, "detail": reason}).to_string()));
                }
                let conn_val: Option<Value> = db_conn
                    .as_deref()
                    .and_then(|raw| serde_json::from_str(raw).ok())
                    .or_else(|| (!conn_json.trim().is_empty()).then(|| serde_json::from_str(&conn_json).ok()).flatten());
                let max_conn = conn_val.as_ref().and_then(|v| v.get("max")).and_then(Value::as_u64).map(|x| x as u32);
                let active_conn = conn_val.as_ref().and_then(|v| v.get("active")).and_then(Value::as_u64).map(|x| x as u32);
                let checked_at = conn_val.as_ref().and_then(|v| v.get("checkedAt")).and_then(Value::as_i64);
                if let Err(code) = iptv_core::recording::check_connection_allowance_with_freed(
                    reusing_player_conn,
                    active_recs,
                    max_conn,
                    active_conn,
                    checked_at,
                    now_sec,
                    player_busy_other,
                    freed_player_conn,
                ) {
                    return Ok(s(json!({"ok": false, "reason": code}).to_string()));
                }
                let budget = iptv_core::recording::storage_budget(free_bytes, used_bytes, prefs.limit_mb);
                if !budget.can_start {
                    return Ok(s(json!({"ok": false, "reason": budget.reason.unwrap_or("insufficient_storage")}).to_string()));
                }
                s(json!({
                    "ok": true,
                    "max_write_bytes": budget.max_write_bytes,
                    "limit_mb": prefs.limit_mb,
                    "used_bytes": used_bytes,
                }).to_string())
            }
            "recording_create" => {
                self.require_sensitive().map_err(web_err)?;
                let pid = self.profile_id();
                let entry: iptv_core::recording::RecordingEntry =
                    serde_json::from_str(&arg_str(a, 0)).map_err(|e| format!("gravação inválida: {e}"))?;
                self.rt.write(|st| st.create_recording(pid, &entry)).map_err(store_err)?;
                let created = self.rt.read(|st| st.recording_by_id(pid, &entry.id)).map_err(store_err)?;
                s(serde_json::to_string(&created).map_err(|e| e.to_string())?)
            }
            "recording_update" => {
                if self.rt.pending_profile_id().is_some() {
                    return Err("PIN necessário".into());
                }
                let pid = self.profile_id();
                let id = arg_str(a, 0);
                let patch: iptv_core::recording::RecordingUpdate =
                    serde_json::from_str(&arg_str(a, 1)).map_err(|e| format!("atualização inválida: {e}"))?;
                if patch.status == Some(iptv_core::recording::RecordingStatus::Recording) {
                    self.require_sensitive().map_err(web_err)?;
                }
                let updated = self.rt.write(|st| st.update_recording(pid, &id, &patch)).map_err(store_err)?;
                s(serde_json::to_string(&updated).map_err(|e| e.to_string())?)
            }
            "recording_delete" => {
                self.require_sensitive().map_err(web_err)?;
                let pid = self.profile_id();
                let id = arg_str(a, 0);
                b(self.rt.write(|st| st.delete_recording(pid, &id)).map_err(store_err)?)
            }
            "recording_paths_for_profile" => {
                self.require_sensitive().map_err(web_err)?;
                let id = arg_pid(a, 0)?;
                let paths = self
                    .rt
                    .read(|st| -> Result<Vec<String>, iptv_store::StoreError> {
                        if st.has_profile_pin(id)? {
                            return Err(iptv_store::StoreError::WrongPin);
                        }
                        if st.profiles()?.len() <= 1 {
                            return Err(iptv_store::StoreError::Invalid("não é possível remover o último perfil".into()));
                        }
                        st.recording_paths_for_profile(id)
                    })
                    .map_err(store_err)?;
                s(serde_json::to_string(&paths).map_err(|e| e.to_string())?)
            }
            "recording_has_drm" => b(iptv_core::recording::detect_protected_manifest(&arg_str(a, 0)).is_some()),
            "recording_reconcile_interrupted" => {
                if self.rt.pending_profile_id().is_some() {
                    return Ok(n(0.0));
                }
                let now_sec = {
                    let v = arg_f64(a, 0);
                    if v.is_finite() && v > 0.0 { v as i64 } else { unix_now() }
                };
                let count = self.rt.write(|st| st.reconcile_interrupted_recordings(now_sec)).map_err(store_err)?;
                n(count as f64)
            }
            "recording_storage_summary" => {
                if self.rt.pending_profile_id().is_some() {
                    return Err("PIN necessário".into());
                }
                let pid = self.profile_id();
                let free_bytes = arg_f64(a, 0).max(0.0) as u64;
                let (prefs, used_bytes) = self
                    .rt
                    .read(|st| Ok::<_, iptv_store::StoreError>((st.recording_prefs(pid)?, st.total_recording_bytes()?)))
                    .map_err(store_err)?;
                let budget = iptv_core::recording::storage_budget(free_bytes, used_bytes, prefs.limit_mb);
                s(json!({
                    "used_bytes": used_bytes,
                    "limit_mb": prefs.limit_mb,
                    "free_bytes": free_bytes,
                    "can_start": budget.can_start,
                    "max_write_bytes": budget.max_write_bytes,
                    "reason": budget.reason,
                }).to_string())
            }

            m => match self.web_library(m, a) {
                Some(reply) => reply?,
                None if looks_guarded(m) => return Err(format!("{m}: {NOT_IMPLEMENTED}")),
                None => undef(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::n;

    #[test]
    fn numero_infinito_e_nan_voltam_como_a_pagina_entende() {
        assert_eq!(n(f64::INFINITY), "nInfinity");
        assert_eq!(n(f64::NEG_INFINITY), "n-Infinity");
        assert_eq!(n(f64::NAN), "nNaN");
        assert_eq!(n(1.5), "n1.5");
    }
}
