// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Intent
import android.util.Log
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import uniffi.iptv_ffi.Engine
import uniffi.iptv_ffi.ScreenId
import uniffi.iptv_ffi.UiAction

/**
 * SÓ DEBUG: parâmetros de teste do casco fino, para medir sem rede externa.
 *  - `--es m3u <url>`: na primeira abertura importa a lista pelo núcleo nativo (mesmo caminho do Compose).
 *  - `--es perfil normal|economy`: força o perfil de memória; `--es flags noproxy,...`: sinalizadores de medição.
 *  - `--ez semAuto true`: desliga os trabalhos automáticos de notas (IMDb/TMDb).
 */
object ThinDebugHooks {
    fun apply(activity: android.app.Activity, engine: Engine, intent: Intent) {
        DeviceProfile.override = intent.getStringExtra("perfil")?.takeIf { it == "normal" || it == "economy" }
        DeviceProfile.flags = intent.getStringExtra("flags").orEmpty()
        if (intent.getBooleanExtra("heap", false)) {
            // Java heap VIVO (depois de GC) em alguns instantes: separa o que é objeto do que é lixo ainda não coletado
            val h = android.os.Handler(android.os.Looper.getMainLooper())
            for (sec in intArrayOf(3, 10, 25)) h.postDelayed({
                Runtime.getRuntime().gc()
                val rt = Runtime.getRuntime()
                Log.i("TarsioHeap", "t=${sec}s java vivo=${(rt.totalMemory() - rt.freeMemory()) / 1048576} MB de ${rt.totalMemory() / 1048576} MB")
            }, sec * 1000L)
        }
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

    fun flag(name: String): Boolean = DeviceProfile.flags.split(',').contains(name)

    /** `--es flags corefull`: monta o `EngineCore` completo (comportamento anterior), para medir o ganho do núcleo cru. */
    fun attachFullCore(activity: android.app.Activity, web: android.webkit.WebView, engine: Engine): Boolean {
        if (!flag("corefull")) return false
        val app = activity.application as io.github.gustavohpinheiro.tarsio.TarsioApp
        (activity as androidx.lifecycle.LifecycleOwner).lifecycleScope.launch(Dispatchers.Main) {
            app.core.events.collect { ev ->
                if (ev is uniffi.iptv_ffi.EngineEvent.SourceRefreshed || ev is uniffi.iptv_ffi.EngineEvent.SourceRefreshFailed) {
                    engine.webCall("invalidate", "[]")
                    web.evaluateJavascript("window.__tnThinChanged&&window.__tnThinChanged()", null)
                }
            }
        }
        return true
    }
}
