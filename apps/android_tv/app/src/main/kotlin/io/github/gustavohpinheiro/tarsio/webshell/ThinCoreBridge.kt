// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.util.Log
import android.webkit.JavascriptInterface
import uniffi.iptv_ffi.Engine

/**
 * Ponte síncrona `window.TarsioCore` do casco web fino.
 *
 * A página não carrega o wasm nem o catálogo: cada chamada da superfície `EngineApi` vem para cá
 * e é respondida pelo núcleo Rust nativo (SQLite em disco), o mesmo do app Compose. O formato do
 * retorno (tipo + valor) está descrito em `iptv_ffi/src/web.rs`.
 *
 * Só atende enquanto a página carregada é a do app ([trusted]); nos erros do núcleo (resposta `e...`)
 * o logcat registra o método, e a página recebe `u` (indefinido) ou, em `dispatch`, o próprio erro.
 */
class ThinCoreBridge(
    private val webCall: (String, String) -> String,
    private val trusted: () -> Boolean,
    /** Perfil de aparelho (`economy`, RAM) para a página escolher o orçamento de memória. */
    private val deviceProfile: () -> String,
    /** Marco da página (ex.: catálogo pronto): o casco aproveita para devolver memória quando ela ficar parada. */
    private val onMark: (String) -> Unit = {},
    /** Mudança de progresso/voto/favorito/histórico: atualiza o Watch Next e o canal da tela inicial em segundo plano. */
    private val onHomeDirty: () -> Unit = {},
    /** Manipulador de deep link da tela inicial. */
    private val homeHandler: ((String, String) -> String?)? = null,
) {
    constructor(
        engine: Engine,
        trusted: () -> Boolean,
        deviceProfile: () -> String,
        onMark: (String) -> Unit = {},
        onHomeDirty: () -> Unit = {},
        homeHandler: ((String, String) -> String?)? = null,
    ) : this(engine::webCall, trusted, deviceProfile, onMark, onHomeDirty, homeHandler)

    @JavascriptInterface
    fun call(method: String, argsJson: String): String {
        if (!trusted()) return "u"
        if (method == "device_profile") return "s" + deviceProfile()
        if (method == "mark") {
            Log.i("TarsioMark", argsJson.take(80))
            onMark(argsJson)
            return "u"
        }
        if (method == "home_refresh") {
            onHomeDirty()
            return "u"
        }
        if (method == "discard_home_link") {
            return homeHandler?.invoke(method, argsJson) ?: "b0"
        }
        if (method == "take_home_link" || method == "resolve_home_link") {
            return homeHandler?.invoke(method, argsJson) ?: if (method == "take_home_link") "s" else "s{\"status\":\"unavailable\"}"
        }
        val reply = try {
            webCall(method, argsJson)
        } catch (e: Exception) {
            Log.w(TAG, "$method: ${e.javaClass.simpleName}")
            return "u"
        }
        if (reply.startsWith("e")) {
            // só o método: o motivo pode citar um endereço com usuário e senha
            Log.w(TAG, "$method: erro do núcleo")
            // `dispatch`: a página lança e mostra o motivo; sem isto a ação recusada parecia ter dado certo
            return if (method == "dispatch") "e" + clean(reply.drop(1)) else "u"
        }
        if (method in HOME_DIRTY_METHODS && !reply.startsWith("x")) {
            onHomeDirty()
        }
        // `x`: erro de perfil/PIN; vai à página (que lança), sem argumentos nem segredos no log
        if (reply.startsWith("x")) Log.w(TAG, "$method: " + clean(reply))
        return if (reply.startsWith("x")) "x" + clean(reply.drop(1)) else reply
    }

    /** Texto de log: sem quebras de linha nem caracteres de controle e curto (a resposta pode ecoar dados do usuário). */
    private fun clean(t: String): String = t.take(120).map { if (it.isISOControl()) ' ' else it }.joinToString("")

    private companion object {
        const val TAG = "TarsioCore"
        val HOME_DIRTY_METHODS = setOf(
            "set_progress",
            "remove_progress",
            "restore_progress",
            "clear_history",
            "set_recommendation_watched",
            "toggle_vote",
            "toggle_favorite",
            "set_favorites_batch",
            "clear_recommendation_history",
            "set_anonymous",
        )
    }
}
