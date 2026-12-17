package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Intent
import uniffi.iptv_ffi.Engine

/** Release: nenhum parâmetro de teste é lido do `Intent` (veja a versão de debug). */
object ThinDebugHooks {
    @Suppress("UNUSED_PARAMETER")
    fun apply(activity: android.app.Activity, engine: Engine, intent: Intent) {}
}
