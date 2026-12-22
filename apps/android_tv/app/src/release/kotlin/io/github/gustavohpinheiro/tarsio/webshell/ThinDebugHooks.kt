// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Intent
import uniffi.iptv_ffi.Engine

/** Release: nenhum parâmetro de teste é lido do `Intent` (veja a versão de debug). */
object ThinDebugHooks {
    @Suppress("UNUSED_PARAMETER")
    fun apply(activity: android.app.Activity, engine: Engine, intent: Intent) {}

    /** Sinalizador de medição: nunca ligado no release. */
    @Suppress("UNUSED_PARAMETER")
    fun flag(name: String): Boolean = false

    /** Medição: caminho antigo (núcleo completo do app Compose). Nunca no release. */
    @Suppress("UNUSED_PARAMETER")
    fun attachFullCore(activity: android.app.Activity, web: android.webkit.WebView, engine: Engine): Boolean = false
}
