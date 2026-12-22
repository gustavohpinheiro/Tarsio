// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.webkit.JavascriptInterface

/** O que o casco faz pela voz (a Activity implementa; os testes usam um falso). */
interface VoiceHost {
    /** Há reconhecedor neste aparelho? Chamado fora da thread principal. */
    fun isAvailable(): Boolean

    /** Inicia o ditado `id` (thread principal). O resultado volta por `window.__tnVoice.onResult`. */
    fun start(id: Int, lang: String)

    fun cancel()

    /** Mostra o teclado do sistema para o campo de texto em foco na página. */
    fun showKeyboard()
}

/**
 * Ponte `window.TarsioVoice` do casco web: ditado (voz -> texto) e teclado do sistema. A página nunca recebe áudio,
 * só o texto reconhecido. Só atende enquanto a página carregada é a do app ([trusted]).
 */
class VoiceBridge(
    private val trusted: () -> Boolean,
    private val host: VoiceHost,
    /** Executa na thread principal (as chamadas JS chegam em outra thread). */
    private val onMain: (() -> Unit) -> Unit,
) {
    @JavascriptInterface
    fun available(): Boolean = trusted() && try { host.isAvailable() } catch (_: Exception) { false }

    @JavascriptInterface
    fun start(id: Int, lang: String) {
        if (!trusted()) return
        val clean = VoicePlan.cleanLang(lang)
        onMain { host.start(id, clean) }
    }

    @JavascriptInterface
    fun cancel() {
        if (trusted()) onMain { host.cancel() }
    }

    @JavascriptInterface
    fun showKeyboard() {
        if (trusted()) onMain { host.showKeyboard() }
    }
}
