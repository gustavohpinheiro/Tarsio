// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

import android.webkit.JavascriptInterface
import org.json.JSONObject

/**
 * Ponte `window.TarsioCast` do casco web: transmissão para Chromecast. A página pergunta se existe (`available`/`state`),
 * abre a escolha de aparelho (`startSession`), pede para transmitir um item (`cast`) e para parar (`stop`). Só atende
 * enquanto a página carregada é a do app ([trusted]); o estado volta por `window.__tnCast.onState(estado)`.
 *
 * Quem decide se um item pode ser transmitido é o NÚCLEO (via [CastGateway]); a página só nomeia o item. Os textos da página
 * (título, imagem, URL variante) são sanitizados antes de chegar ao gateway e nada disso vai a log.
 */
class CastBridge(
    private val trusted: () -> Boolean,
    private val gateway: CastGateway,
) {
    @JavascriptInterface
    fun available(): Boolean = trusted() && try { gateway.available } catch (_: Exception) { false }

    /** JSON do estado ([CastPlan.stateJson]); a primeira chamada inicia o framework (sem bloquear). */
    @JavascriptInterface
    fun state(): String {
        if (!trusted()) return CastPlan.stateJson(CastInfo())
        return try { CastPlan.stateJson(gateway.state()) } catch (_: Exception) { CastPlan.stateJson(CastInfo()) }
    }

    @JavascriptInterface
    fun startSession(): Boolean = trusted() && try { gateway.startSession() } catch (_: Exception) { false }

    /** `optsJson`: `{startMs, title, image, url}`. Devolve `ok`, `denied`, `nosession`, `unavailable` ou `error`. */
    @JavascriptInterface
    fun cast(itemId: String, optsJson: String): String {
        if (!trusted()) return CastResult.DENIED.wire
        val id = CastPlan.cleanId(itemId) ?: return CastResult.DENIED.wire
        val o = try { JSONObject(optsJson.take(MAX_OPTS)) } catch (_: Exception) { JSONObject() }
        val request = CastRequest(
            itemId = id,
            startMs = CastPlan.cleanStart(o.optLong("startMs", 0L)),
            title = CastPlan.cleanTitle(o.optString("title", "")),
            image = CastPlan.cleanImage(o.optString("image", "")),
            pageUrl = o.optString("url", "").take(CastPlan.MAX_URL),
        )
        return try { gateway.cast(request).wire } catch (_: Exception) { CastResult.ERROR.wire }
    }

    @JavascriptInterface
    fun stop() {
        if (trusted()) try { gateway.stop() } catch (_: Exception) { /* já parado */ }
    }

    /** A página avisa que o acesso pode ter mudado (troca de perfil, trava): o núcleo reconfere já. */
    @JavascriptInterface
    fun revalidate() {
        if (trusted()) try { gateway.revalidate() } catch (_: Exception) { /* a conferência periódica cobre */ }
    }

    private companion object {
        const val MAX_OPTS = 16_384
    }
}
