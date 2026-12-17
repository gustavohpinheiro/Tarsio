package io.github.gustavohpinheiro.tarsio.webshell

import android.webkit.JavascriptInterface
import uniffi.iptv_ffi.Engine

/**
 * Ponte síncrona `window.TarsioCore` do casco web FINO (medição, ).
 *
 * A página não carrega o wasm nem o catálogo: cada chamada da superfície `EngineApi` vem para cá
 * e é respondida pelo núcleo Rust nativo (SQLite em disco), o mesmo do app Compose. O formato do
 * retorno (tipo + valor) está descrito em `iptv_ffi/src/web.rs`.
 */
class ThinCoreBridge(private val engine: Engine) {
    @JavascriptInterface
    fun call(method: String, argsJson: String): String = engine.webCall(method, argsJson)
}
