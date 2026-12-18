package io.github.gustavohpinheiro.tarsio.webshell

import android.util.Log
import android.webkit.WebView
import io.github.gustavohpinheiro.tarsio.TarsioApp
import uniffi.iptv_ffi.EngineEvent

/**
 * Casco web FINO ("Tarsio Web"): a interface web com o núcleo NATIVO. A página só pede o que exibe
 * pela ponte `window.TarsioCore`; não há wasm, Workers nem catálogo no renderizador do WebView.
 *
 * Os parâmetros de teste (`--es m3u`, `--ez semAuto`) só existem no build debug ([ThinDebugHooks]).
 */
class ThinWebShellActivity : WebShellActivity() {
    private var mux: io.github.gustavohpinheiro.tarsio.ListenerMux? = null

    override fun onDestroy() {
        // solta só o ouvinte desta Activity (o do app Compose continua; a Activity pode ser recriada)
        mux?.set(LISTENER_KEY, null)
        super.onDestroy()
    }

    override fun onWebReady(web: WebView) {
        val app = application as TarsioApp
        val engine = try {
            app.engine()
        } catch (e: Throwable) {
            // sem núcleo nativo a página cai no wasm (mais pesado, mas abre)
            if (e is OutOfMemoryError) throw e
            Log.e(TAG, "núcleo nativo indisponível: ${e.javaClass.simpleName}")
            return
        }
        ThinDebugHooks.apply(this, engine, intent)
        web.addJavascriptInterface(ThinCoreBridge(engine, ::isTrusted, { DeviceProfile.descriptor(this) }) { runOnUiThread { scheduleIdleTrim() } }, "TarsioCore")

        // A página redesenha quando a importação termina. Ouvinte mínimo: não converte o estado do núcleo em
        // objetos Kotlin a cada tecla (o `EngineCore` do app Compose faz isso; aqui a página pede o que exibe).
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        if (ThinDebugHooks.attachFullCore(this, web, engine)) return
        val listeners = app.engineListeners
        mux = listeners
        listeners.set(LISTENER_KEY, object : uniffi.iptv_ffi.StateListener {
            override fun onState(state: uniffi.iptv_ffi.AppSnapshot) {}

            override fun onEvent(event: EngineEvent) {
                if (event is EngineEvent.SourceRefreshed || event is EngineEvent.SourceRefreshFailed) {
                    Log.i(TAG, "evento do núcleo: ${event.javaClass.simpleName}" + if (event is EngineEvent.SourceRefreshFailed) " (${event.code})" else "")
                    engine.webCall("invalidate", "[]")
                    main.post { web.evaluateJavascript("window.__tnThinChanged&&window.__tnThinChanged()", null) }
                }
            }
        })
    }

    private companion object {
        const val LISTENER_KEY = "web-fino"
    }
}
