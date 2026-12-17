package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Intent
import android.util.Log
import uniffi.iptv_ffi.Engine
import uniffi.iptv_ffi.ScreenId
import uniffi.iptv_ffi.UiAction

/**
 * SÓ DEBUG: parâmetros de teste do casco fino, para medir sem rede externa.
 *  - `--es m3u <url>`: na primeira abertura importa a lista pelo núcleo nativo (mesmo caminho do Compose).
 *  - `--ez semAuto true`: desliga os trabalhos automáticos de notas (IMDb/TMDb).
 */
object ThinDebugHooks {
    fun apply(activity: android.app.Activity, engine: Engine, intent: Intent) {
        try {
            if (intent.getBooleanExtra("semAuto", false)) {
                engine.imdbCancel(); engine.tmdbCancel()
                engine.imdbSetAuto(false); engine.tmdbSetAuto(false)
            }
            val m3u = intent.getStringExtra("m3u")
            if (!m3u.isNullOrBlank() && engine.snapshot().sources.isEmpty()) {
                val id = engine.addSourceM3u("Lista de teste", m3u, null, null)
                engine.setActiveSource(id)
                engine.dispatch(UiAction.Navigate(ScreenId.HOME))
            }
        } catch (e: Exception) {
            Log.w(WebShellActivity.TAG, "parâmetro de teste falhou: ${e.javaClass.simpleName}")
        }
    }
}
