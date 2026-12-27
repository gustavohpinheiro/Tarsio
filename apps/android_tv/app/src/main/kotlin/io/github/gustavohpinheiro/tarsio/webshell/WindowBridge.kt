// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.view.View
import android.view.Window
import android.webkit.JavascriptInterface
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

/**
 * Barras do sistema em celular e tablet: somem no player (voltam com o gesto da borda e ao sair) e o conteúdo nunca
 * fica embaixo delas, do recorte da câmera ou do teclado, também no Android 15, que desenha de borda a borda.
 */
class WindowBridge(
    private val window: Window,
    private val root: View,
    private val trusted: () -> Boolean,
) {
    private var immersive = false

    fun fitInsets() {
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val types = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
            val safe = insets.getInsets(types)
            view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            WindowInsetsCompat.CONSUMED
        }
    }

    @JavascriptInterface
    fun immersive(on: Boolean) {
        if (!trusted()) return
        root.post {
            immersive = on
            apply()
        }
    }

    /** Recarregamento de página sai do modo imersivo para devolver as barras fora do player. */
    fun resetImmersive() {
        root.post {
            immersive = false
            apply()
        }
    }

    internal fun isImmersive(): Boolean = immersive

    /** O sistema devolve as barras ao voltar de um diálogo ou de outro app. */
    fun onWindowFocus() {
        if (immersive) apply()
    }

    private fun apply() {
        val controller = WindowCompat.getInsetsController(window, root)
        if (immersive) {
            controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
    }
}
