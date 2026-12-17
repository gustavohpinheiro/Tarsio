package io.github.gustavohpinheiro.tarsio.webshell

import android.util.Log
import android.webkit.JavascriptInterface
import uniffi.iptv_ffi.Engine

/**
 * Ponte síncrona `window.TarsioCore` do casco web FINO.
 *
 * A página não carrega o wasm nem o catálogo: cada chamada da superfície `EngineApi` vem para cá
 * e é respondida pelo núcleo Rust nativo (SQLite em disco), o mesmo do app Compose. O formato do
 * retorno (tipo + valor) está descrito em `iptv_ffi/src/web.rs`.
 *
 * Só atende enquanto a página carregada é a do app ([trusted]); erros do núcleo (resposta `e...`)
 * vão para o logcat e a página recebe `u` (indefinido).
 */
class ThinCoreBridge(
    private val engine: Engine,
    private val trusted: () -> Boolean,
    /** Perfil de aparelho (`economy`, RAM) para a página escolher o orçamento de memória. */
    private val deviceProfile: () -> String,
    /** Marco da página (ex.: catálogo pronto): o casco aproveita para devolver memória quando ela ficar parada. */
    private val onMark: (String) -> Unit = {},
) {
    @JavascriptInterface
    fun call(method: String, argsJson: String): String {
        if (!trusted()) return "u"
        if (method == "device_profile") return "s" + deviceProfile()
        if (method == "mark") {
            Log.i("TarsioMark", argsJson.take(80))
            onMark(argsJson)
            return "u"
        }
        val reply = try {
            engine.webCall(method, argsJson)
        } catch (e: Exception) {
            Log.w(TAG, "$method: ${e.javaClass.simpleName}")
            return "u"
        }
        if (reply.startsWith("e")) {
            Log.w(TAG, reply.take(300))
            return "u"
        }
        return reply
    }

    private companion object {
        const val TAG = "TarsioCore"
    }
}
