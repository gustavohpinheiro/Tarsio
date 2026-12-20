package io.github.gustavohpinheiro.tarsio.webshell

import android.util.Log
import android.webkit.WebView
import io.github.gustavohpinheiro.tarsio.TarsioApp
import io.github.gustavohpinheiro.tarsio.cast.CastBridge
import io.github.gustavohpinheiro.tarsio.cast.CastController
import io.github.gustavohpinheiro.tarsio.cast.CastGateway
import io.github.gustavohpinheiro.tarsio.cast.CastPlan
import io.github.gustavohpinheiro.tarsio.cast.EngineCastCore
import io.github.gustavohpinheiro.tarsio.cast.PlayServicesCastBackend
import uniffi.iptv_ffi.EngineEvent

/**
 * Casco web FINO ("Tarsio Web"): a interface web com o núcleo NATIVO. A página só pede o que exibe
 * pela ponte `window.TarsioCore`; não há wasm, Workers nem catálogo no renderizador do WebView.
 *
 * Os parâmetros de teste (`--es m3u`, `--ez semAuto`) só existem no build debug ([ThinDebugHooks]).
 */
class ThinWebShellActivity : WebShellActivity() {
    private var mux: io.github.gustavohpinheiro.tarsio.ListenerMux? = null
    private var cast: CastGateway? = null

    override fun onDestroy() {
        // a transmissão não sobrevive à tela: o controle de acesso (trava, troca de perfil) vive aqui
        cast?.release()
        cast = null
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
        installCast(web, engine)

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

    /**
     * Chromecast: ponte `window.TarsioCast`. Só aqui, no casco com o núcleo nativo, porque quem autoriza o que
     * pode ser transmitido é o núcleo (categoria bloqueada, perfil infantil, sessão travada). O framework só é iniciado
     * quando a página pergunta (preguicoso) e a falta de Play Services só desliga o botão.
     */
    private fun installCast(web: WebView, engine: uniffi.iptv_ffi.Engine) {
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        val gateway = CastController(
            core = EngineCastCore { method, args -> try { engine.webCall(method, args) } catch (e: Exception) { "e" } },
            backend = PlayServicesCastBackend(this),
            stopLocalPlayer = ::stopLocalVideo,
            publish = { s -> runInPage("window.__tnCast&&window.__tnCast.onState&&window.__tnCast.onState(${CastPlan.stateJson(s)})") },
            onMain = { run -> if (android.os.Looper.myLooper() == main.looper) run() else main.post(run) },
            postDelayed = { ms, r -> main.postDelayed(r, ms) },
            removeCallbacks = { r -> main.removeCallbacks(r) },
            log = { Log.i(TAG, it) },
        )
        cast = gateway
        // abrir vídeo local (inclusive prévia) encerra a transmissão: nunca duas conexões ao provedor
        beforeLocalPlay = { gateway.stopForLocalPlayer() }
        web.addJavascriptInterface(CastBridge(::isTrusted, gateway), "TarsioCast")
    }

    private companion object {
        const val LISTENER_KEY = "web-fino"
    }
}
