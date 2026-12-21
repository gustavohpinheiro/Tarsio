//! Fachada JSON do "WebView fino" (medição, ).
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

pub(crate) mod versions;
use iptv_core::model::SourceKind;
use versions::{decode_source_id, raw_cat_for_source, web_cat_id};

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
    "select_profile",
    "select_profile_with_pin",
    "add_profile",
    "rename_profile",
    "remove_profile",
    "set_profile_avatar",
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
    ["pin", "profile", "child", "parental", "lock", "grant"].iter().any(|k| method.contains(k))
}

fn web_err(e: FfiError) -> String {
    match e {
        FfiError::Locked | FfiError::WrongPin => "PIN necessário".into(),
        other => other.to_string(),
    }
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

    /// Mesma regra do wasm e do UniFFI (`require_sensitive`): sem troca de perfil pendente e (perfil adulto ou sessão desbloqueada).
    fn web_sensitive_allowed(&self) -> bool {
        self.require_sensitive().is_ok()
    }

    /// O item pode aparecer para o perfil (fonte ligada, categoria não oculta, perfil infantil e bloqueio por PIN)?
    fn web_item_visible(&self, m: &MediaItem) -> bool {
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
        allowed && self.web_category_open(m)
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
        if self.web_session_unlocked() {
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
                            "user_agent": x.user_agent, "refresh_hours": x.refresh_hours}))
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
            "counts": {"live": counts.0, "vod": counts.1, "series": counts.2, "epg_channels": 0, "epg_matched": 0},
            "has_pin": has_pin,
            "unlocked": self.web_session_unlocked(),
            "versions_ready": versions_ready,
        })
    }

    /// `dispatch(ação JSON) -> efeitos JSON`. Só as ações que a navegação usa; as demais não fazem nada.
    fn web_action(&self, action: &str) -> Result<String, String> {
        let v: Value = serde_json::from_str(action).map_err(|e| format!("JSON: {e}"))?;
        let ty = v["type"].as_str().ok_or("ação sem `type`")?;
        let text = |k: &str| v[k].as_str().unwrap_or_default();
        let mut effects: Vec<Value> = Vec::new();
        let act = match ty {
            "key" => Some(Action::Key(parse_key(text("key")).ok_or("tecla desconhecida")?)),
            "navigate" => Some(Action::Navigate(parse_screen(text("screen")).ok_or("tela desconhecida")?)),
            "onboarding_next" => Some(Action::OnboardingNext),
            "onboarding_back" => Some(Action::OnboardingBack),
            "onboarding_skip" => Some(Action::OnboardingSkip),
            "set_light_mode" => Some(Action::SetLightMode(v["on"].as_bool().unwrap_or(false))),
            "set_language" => Lang::parse(text("lang")).map(Action::SetLanguage),
            "refresh_source" => {
                self.forget_web_caches();
                Some(Action::RefreshSource(text("source_id").to_string()))
            }
            "remove_source" => {
                self.forget_web_source(text("source_id"));
                Some(Action::RemoveSource(text("source_id").to_string()))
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
            _ => None,
        };
        if let Some(a) = act {
            self.rt.dispatch(a);
        }
        serde_json::to_string(&effects).map_err(|e| e.to_string())
    }

    fn web_categories(&self, kind: &str) -> Result<String, String> {
        let mk = media_kind(kind).ok_or("tipo desconhecido")?;
        let ck = mk.store_kind();
        let sources_kind = self.web_sources_with_kind();
        if sources_kind.is_empty() {
            return Err("nenhuma fonte cadastrada".into());
        }
        let _profile_guard = self.rt.profile_guard();
        let pid = self.profile_id();
        let locked_set = self.web_locked_set(ck);
        // categorias M3U de mesmo id viram uma só; categorias Xtream usam `{fonte}:{id}` para não colidir
        let mut order: Vec<String> = Vec::new();
        let mut merged: HashMap<String, (String, usize, bool)> = HashMap::new();
        for (src, sk) in &sources_kind {
            let (counts, list) = self
                .rt
                .read(|st| -> Result<_, iptv_store::StoreError> {
                    let counts = st.category_item_counts(src, ck)?;
                    let list: Vec<_> = st.categories(src, ck, false)?.into_iter().filter(|c| Self::category_allowed(st, pid, src, ck, Some(&c.id))).collect();
                    Ok((counts, list))
                })
                .map_err(|e| e.to_string())?;
            for c in list.into_iter().filter(|c| !c.hidden) {
                let count = counts.get(&c.id).copied().unwrap_or(0);
                if count == 0 {
                    continue;
                }
                let web_id = web_cat_id(src, *sk, &c.id);
                let entry = merged.entry(web_id.clone()).or_insert_with(|| {
                    order.push(web_id.clone());
                    (c.name.clone(), 0, false)
                });
                entry.1 += count;
                entry.2 |= c.locked || locked_set.contains(&web_id);
            }
        }
        let out: Vec<Value> = order.into_iter().filter_map(|id| merged.remove(&id).map(|(name, count, locked)| json!({"id": id, "name": name, "count": count, "locked": locked}))).collect();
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
            return Err("nenhuma fonte cadastrada".into());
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

        let mut raw_items: Vec<MediaItem> = Vec::new();
        let mut last_pos: Option<(usize, iptv_store::Cursor)> = None;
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
        let det = self.series_info(m.source_id.clone(), m.id.clone()).map_err(|e| e.to_string())?;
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
        Ok(match method {
            // ---- estado reativo
            "snapshot_json" => s(self.web_snapshot().to_string()),
            "dispatch" => s(self.web_action(&arg_str(a, 0))?),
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
            "anonymous" | "stamp_undated_votes" => b(false),
            "has_pin" => b(self.rt.read(|st| st.has_pin()).map_err(|e| e.to_string())?),
            "source_enabled" => b(self.source_enabled(arg_str(a, 0)).map_err(|e| e.to_string())?),
            "set_source_enabled" => {
                self.set_source_enabled(arg_str(a, 0), arg_bool(a, 1)).map_err(|e| e.to_string())?;
                self.forget_web_caches();
                undef()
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
                let r = if method == "select_profile" { self.select_profile(id) } else { self.select_profile_with_pin(id, arg_str(a, 1)) };
                r.map_err(|e| e.to_string())?;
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
                for k in [MediaKind::Live, MediaKind::Movie, MediaKind::Series] {
                    all.extend(self.favorites(k).map_err(|e| e.to_string())?);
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
            "can_reconnect" => b(self.can_reconnect(arg_bool(a, 0), arg_bool(a, 1), arg_bool(a, 2), arg_str(a, 3))),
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

            m if looks_guarded(m) => return Err(format!("{m}: {NOT_IMPLEMENTED}")),
            _ => undef(),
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
