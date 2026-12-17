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
    private var engineRef: uniffi.iptv_ffi.Engine? = null

    override fun onDestroy() {
        // solta o ouvinte que guarda a página (um núcleo por processo, a Activity pode ser recriada)
        engineRef?.setListener(null)
        super.onDestroy()
    }

    override fun onWebReady(web: WebView) {
        val app = application as TarsioApp
        val engine = try {
            app.engine()
        } catch (e: Exception) {
            // sem núcleo nativo a página cai no wasm (mais pesado, mas abre)
            Log.e(TAG, "núcleo nativo indisponível: ${e.javaClass.simpleName}")
            return
        }
        engineRef = engine
        ThinDebugHooks.apply(this, engine, intent)
        web.addJavascriptInterface(ThinCoreBridge(engine, ::isTrusted, { DeviceProfile.descriptor(this) }) { runOnUiThread { scheduleIdleTrim() } }, "TarsioCore")

        // A página redesenha quando a importação termina. Ouvinte mínimo: não converte o estado do núcleo em
        // objetos Kotlin a cada tecla (o `EngineCore` do app Compose faz isso; aqui a página pede o que exibe).
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        if (ThinDebugHooks.attachFullCore(this, web, engine)) return
        engine.setListener(object : uniffi.iptv_ffi.StateListener {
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
}
