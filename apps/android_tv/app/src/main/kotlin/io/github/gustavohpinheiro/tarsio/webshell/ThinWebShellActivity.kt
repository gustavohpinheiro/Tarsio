package io.github.gustavohpinheiro.tarsio.webshell

import android.util.Log
import android.webkit.WebView
import androidx.lifecycle.lifecycleScope
import io.github.gustavohpinheiro.tarsio.TarsioApp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import uniffi.iptv_ffi.EngineEvent

/**
 * MEDIÇÃO: o casco web com o núcleo NATIVO. A página só pede o que exibe pela ponte
 * `window.TarsioCore`; não há wasm, Workers nem catálogo no renderizador do WebView.
 *
 * Para a medição, a lista entra por `adb shell am start -n .../.webshell.ThinWebShellActivity --es m3u <url>`:
 * a importação é feita pelo núcleo nativo (mesmo caminho do app Compose) quando ainda não há fonte.
 */
class ThinWebShellActivity : WebShellActivity() {
    override fun onWebReady(web: WebView) {
        val app = application as TarsioApp
        val t0 = android.os.SystemClock.uptimeMillis()
        val engine = app.engine()
        Log.i(TAG, "núcleo nativo aberto em ${android.os.SystemClock.uptimeMillis() - t0} ms")
        web.addJavascriptInterface(ThinCoreBridge(engine), "TarsioCore")

        // medição sem rede externa: desliga os trabalhos automáticos de notas (IMDb/TMDb) do núcleo
        if (intent.getBooleanExtra("semAuto", false)) {
            engine.imdbCancel(); engine.tmdbCancel()
            engine.imdbSetAuto(false); engine.tmdbSetAuto(false)
        }

        val m3u = intent.getStringExtra("m3u")
        if (!m3u.isNullOrBlank() && engine.snapshot().sources.isEmpty()) {
            val id = engine.addSourceM3u("Lista de teste", m3u, null, null)
            engine.setActiveSource(id)
            engine.dispatch(uniffi.iptv_ffi.UiAction.Navigate(uniffi.iptv_ffi.ScreenId.HOME))
        }

        // A página redesenha quando a importação termina ou o estado do núcleo muda.
        lifecycleScope.launch(Dispatchers.Main) {
            app.core.events.collect { ev ->
                if (ev is EngineEvent.SourceRefreshed || ev is EngineEvent.SourceRefreshFailed) {
                    Log.i(TAG, "evento do núcleo: $ev")
                    engine.webCall("invalidate", "[]")
                    web.evaluateJavascript("window.__tnThinChanged&&window.__tnThinChanged()", null)
                }
            }
        }
    }
}
