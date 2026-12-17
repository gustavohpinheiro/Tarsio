package io.github.gustavohpinheiro.tarsio.webshell

import android.util.Log
import android.webkit.WebView
import androidx.lifecycle.lifecycleScope
import io.github.gustavohpinheiro.tarsio.TarsioApp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import uniffi.iptv_ffi.EngineEvent

/**
 * Casco web FINO ("Tarsio Web"): a interface web com o núcleo NATIVO. A página só pede o que exibe
 * pela ponte `window.TarsioCore`; não há wasm, Workers nem catálogo no renderizador do WebView.
 *
 * Os parâmetros de teste (`--es m3u`, `--ez semAuto`) só existem no build debug ([ThinDebugHooks]).
 */
class ThinWebShellActivity : WebShellActivity() {
    override fun onWebReady(web: WebView) {
        val app = application as TarsioApp
        val engine = try {
            app.engine()
        } catch (e: Exception) {
            // sem núcleo nativo a página cai no wasm (mais pesado, mas abre)
            Log.e(TAG, "núcleo nativo indisponível: ${e.javaClass.simpleName}")
            return
        }
        web.addJavascriptInterface(ThinCoreBridge(engine, ::isTrusted) { DeviceProfile.of(this) }, "TarsioCore")
        ThinDebugHooks.apply(this, engine, intent)

        // A página redesenha quando a importação termina ou o estado do núcleo muda.
        lifecycleScope.launch(Dispatchers.Main) {
            app.core.events.collect { ev ->
                if (ev is EngineEvent.SourceRefreshed || ev is EngineEvent.SourceRefreshFailed) {
                    Log.i(TAG, "evento do núcleo: ${ev.javaClass.simpleName}" + if (ev is EngineEvent.SourceRefreshFailed) " (${ev.code})" else "")
                    engine.webCall("invalidate", "[]")
                    web.evaluateJavascript("window.__tnThinChanged&&window.__tnThinChanged()", null)
                }
            }
        }
    }
}
