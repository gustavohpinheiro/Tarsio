//! Ponte `wasm-bindgen` do núcleo Tarsio para a casca web (Samsung Tizen).
//!
//! Todo o catálogo vive em memória do Rust; a casca recebe apenas páginas pequenas em JSON.
//! A lógica fica em [`engine::Engine`] (testável nativamente); este arquivo só adapta tipos.

pub mod engine;
pub mod episode;
pub mod guide;
pub mod store;

use wasm_bindgen::prelude::*;

fn js(e: String) -> JsError {
    JsError::new(&e)
}

fn ids(json: &str) -> Result<Vec<String>, JsError> {
    serde_json::from_str(json).map_err(|e| js(e.to_string()))
}

/// Motor exposto ao JavaScript.
#[wasm_bindgen]
pub struct Engine {
    inner: engine::Engine,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl Engine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Engine {
        Engine {
            inner: engine::Engine::new(),
        }
    }

    // ---- fontes e catálogo

    /// Carrega uma playlist M3U direto de bytes (sem passar por JSON).
    pub fn load_m3u(
        &mut self,
        source_id: &str,
        bytes: &[u8],
        base_url: Option<String>,
    ) -> Result<String, JsError> {
        self.inner
            .load_m3u(source_id, bytes, base_url.as_deref())
            .map(|v| v.to_string())
            .map_err(js)
    }

    /// Carrega categorias + itens Xtream (`kind`: live | vod | series).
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
    ) -> Result<String, JsError> {
        self.inner
            .load_xtream(
                source_id,
                base,
                username,
                password,
                kind,
                categories_json,
                items_json,
            )
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn load_series_info(&mut self, series_id: &str, info_json: &str) -> Result<u32, JsError> {
        self.inner
            .load_series_info(series_id, info_json)
            .map(|n| n as u32)
            .map_err(js)
    }

    /// Monta a URL do `player_api.php` (extra: objeto JSON de parâmetros adicionais).
    pub fn xtream_api_url(
        base: &str,
        username: &str,
        password: &str,
        action: Option<String>,
        extra_json: &str,
    ) -> Result<String, JsError> {
        let extra: std::collections::BTreeMap<String, String> = if extra_json.is_empty() {
            Default::default()
        } else {
            serde_json::from_str(extra_json).map_err(|e| js(e.to_string()))?
        };
        let extra: Vec<(String, String)> = extra.into_iter().collect();
        engine::Engine::xtream_api_url(base, username, password, action.as_deref(), &extra)
            .map_err(js)
    }

    pub fn remove_source_items(&mut self, source_id: &str) {
        self.inner.remove_source_items(source_id);
    }

    pub fn counts(&self) -> String {
        self.inner.counts().to_string()
    }

    pub fn categories(&self, kind: &str) -> Result<String, JsError> {
        self.inner
            .categories(kind)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn items_page(
        &self,
        kind: &str,
        category: &str,
        offset: u32,
        limit: u32,
    ) -> Result<String, JsError> {
        self.inner
            .items_page(kind, category, offset as usize, limit as usize)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn item(&self, id: &str) -> Option<String> {
        self.inner.item(id).map(|v| v.to_string())
    }

    /// Pré-computa o índice de busca (evita pagar o custo na primeira consulta).
    pub fn prepare_search(&mut self) {
        self.inner.prepare_search();
    }

    pub fn search(&mut self, q: &str, limit: u32) -> String {
        self.inner.search(q, limit as usize).to_string()
    }

    pub fn channel_by_number(&self, n: u32) -> Option<String> {
        self.inner.channel_by_number(n).map(|v| v.to_string())
    }

    pub fn vod_info(&self, id: &str) -> Option<String> {
        self.inner.vod_info(id).map(|v| v.to_string())
    }

    pub fn series_info(&self, id: &str) -> Option<String> {
        self.inner.series_info(id).map(|v| v.to_string())
    }

    pub fn set_live_context(&mut self, category: &str) {
        self.inner.set_live_context(category);
    }

    // ---- EPG

    /// Importa XMLTV (aceita gzip). `keep_from`/`keep_to` (Unix, 0 = sem limite) podam o EPG.
    pub fn import_xmltv(
        &mut self,
        bytes: &[u8],
        keep_from: f64,
        keep_to: f64,
    ) -> Result<String, JsError> {
        self.inner
            .import_xmltv(bytes, keep_from as i64, keep_to as i64)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn clear_epg(&mut self) {
        self.inner.clear_epg();
    }

    pub fn now_next(&self, ids_json: &str, now: f64) -> Result<String, JsError> {
        Ok(self.inner.now_next(&ids(ids_json)?, now as i64).to_string())
    }

    pub fn epg_window(&self, ids_json: &str, from: f64, to: f64) -> Result<String, JsError> {
        Ok(self
            .inner
            .epg_window(&ids(ids_json)?, from as i64, to as i64)
            .to_string())
    }

    // ---- reprodução

    pub fn playback_request(&self, id: &str) -> Result<String, JsError> {
        self.inner
            .playback_request(id)
            .map(|v| v.to_string())
            .map_err(js)
    }

    pub fn catchup_url(
        &self,
        channel_id: &str,
        start: f64,
        stop: f64,
        now: f64,
    ) -> Result<String, JsError> {
        self.inner
            .catchup_url(channel_id, start as i64, stop as i64, now as i64)
            .map_err(js)
    }

    // ---- usuário

    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        self.inner.toggle_favorite(id)
    }

    pub fn set_progress(&mut self, id: &str, pos: f64, dur: f64, now: f64) {
        self.inner
            .set_progress(id, pos as i64, dur as i64, now as i64);
    }

    pub fn continue_watching(&self, limit: u32) -> String {
        self.inner.continue_watching(limit as usize).to_string()
    }

    pub fn favorites(&self, limit: u32) -> String {
        self.inner.favorites(limit as usize).to_string()
    }

    pub fn user_json(&self) -> String {
        self.inner.user_json()
    }

    pub fn load_user_json(&mut self, json: &str) -> Result<(), JsError> {
        self.inner.load_user_json(json).map_err(js)
    }

    pub fn has_pin(&self) -> bool {
        self.inner.has_pin()
    }

    pub fn set_pin(&mut self, pin: &str, salt: &str) -> Result<(), JsError> {
        self.inner.set_pin(pin, salt).map_err(js)
    }

    pub fn unlock(&mut self, pin: &str) -> bool {
        self.inner.unlock(pin)
    }

    pub fn lock_now(&mut self) {
        self.inner.lock_now();
    }

    pub fn set_category_locked(&mut self, id: &str, locked: bool) {
        self.inner.set_category_locked(id, locked);
    }

    // ---- estado reativo

    /// Aplica uma ação (JSON) e devolve os efeitos (JSON) para o executor da casca.
    pub fn dispatch(&mut self, action_json: &str) -> Result<String, JsError> {
        self.inner.dispatch(action_json).map_err(js)
    }

    pub fn snapshot_json(&self) -> String {
        self.inner.snapshot().to_string()
    }

    pub fn settings_json(&self) -> String {
        self.inner.settings_json()
    }

    pub fn sources_json(&self) -> String {
        self.inner.sources_json()
    }

    pub fn export_config(&self) -> String {
        self.inner.export_config()
    }

    /// Texto i18n do núcleo no idioma atual.
    pub fn t(&self, key: &str) -> String {
        self.inner.translate(key)
    }
}
