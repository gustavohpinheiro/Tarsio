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
            Log.w(TAG, clean(reply))
            return "u"
        }
        // `x`: erro de perfil/PIN; vai à página (que lança), sem argumentos nem segredos no log
        if (reply.startsWith("x")) Log.w(TAG, "$method: " + clean(reply))
        return if (reply.startsWith("x")) "x" + clean(reply.drop(1)) else reply
    }

    /** Texto de log: sem quebras de linha nem caracteres de controle e curto (a resposta pode ecoar dados do usuário). */
    private fun clean(t: String): String = t.take(120).map { if (it.isISOControl()) ' ' else it }.joinToString("")

    private companion object {
        const val TAG = "TarsioCore"
    }
}
