package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.webkit.WebView
import io.github.gustavohpinheiro.tarsio.TarsioApp
import io.github.gustavohpinheiro.tarsio.cast.CastBridge
import io.github.gustavohpinheiro.tarsio.cast.CastGateway
import io.github.gustavohpinheiro.tarsio.cast.CastGatewayFactory
import io.github.gustavohpinheiro.tarsio.cast.CastPlan
import io.github.gustavohpinheiro.tarsio.cast.EngineCastCore
import io.github.gustavohpinheiro.tarsio.cast.UnavailableCastGateway
import io.github.gustavohpinheiro.tarsio.home.HomePublisher
import io.github.gustavohpinheiro.tarsio.home.HomeResolveResult
import io.github.gustavohpinheiro.tarsio.home.parseHomeUrl
import org.json.JSONArray
import org.json.JSONObject
import uniffi.iptv_ffi.AccessListener
import uniffi.iptv_ffi.Engine
import uniffi.iptv_ffi.EngineEvent

/**
 * Casco web FINO ("Tarsio Web"): a interface web com o núcleo NATIVO. A página só pede o que exibe
 * pela ponte `window.TarsioCore`; não há wasm, Workers nem catálogo no renderizador do WebView.
 *
 * Os parâmetros de teste (`--es m3u`, `--ez semAuto`) só existem no build debug ([ThinDebugHooks]).
 */
class ThinWebShellActivity : WebShellActivity() {
    private var mux: io.github.gustavohpinheiro.tarsio.ListenerMux? = null
    private var accessMux: io.github.gustavohpinheiro.tarsio.AccessListenerMux? = null
    private var cast: CastGateway? = null
    @Volatile private var pendingHomeUri: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        if (savedInstanceState == null) captureHomeUri(intent)
        super.onCreate(savedInstanceState)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (captureHomeUri(intent)) {
            runInPage("window.__tnHomeLink&&window.__tnHomeLink()")
        }
    }

    private fun captureHomeUri(intent: Intent?): Boolean {
        val data = intent?.data ?: return false
        val raw = data.toString()
        if (parseHomeUrl(raw) == null) return false
        pendingHomeUri = raw
        return true
    }

    override fun onDestroy() {
        // a transmissão não sobrevive à tela: o controle de acesso (trava, troca de perfil) vive aqui
        accessMux?.set(CAST_ACCESS_KEY, null)
        accessMux?.set(THIN_ACCESS_KEY, null)
        accessMux = null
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
        app.ensureHomePublisher()
        ThinDebugHooks.apply(this, engine, intent)
        web.addJavascriptInterface(
            ThinCoreBridge(
                engine = engine,
                trusted = ::isTrusted,
                deviceProfile = { DeviceProfile.descriptor(this) },
                onMark = { runOnUiThread { scheduleIdleTrim() } },
                onHomeDirty = { HomePublisher.refreshAsync(app, explicit = true) },
                homeHandler = { method, argsJson -> handleHomeBridge(engine, method, argsJson) },
            ),
            "TarsioCore",
        )
        installCast(web, engine, app)

        // A página redesenha quando a importação termina. Ouvinte mínimo: não converte o estado do núcleo em
        // objetos Kotlin a cada tecla (o `EngineCore` do app Compose faz isso; aqui a página pede o que exibe).
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        accessMux = app.accessListeners
        app.accessListeners.set(
            THIN_ACCESS_KEY,
            object : AccessListener {
                override fun beforeAccessChange(): Boolean = true
                override fun afterAccessChange(revision: ULong, changed: Boolean) {
                    if (changed) main.post { runInPage("window.__tnThinAccessChanged&&window.__tnThinAccessChanged()") }
                }
            },
        )
        if (ThinDebugHooks.attachFullCore(this, web, engine)) return
        val listeners = app.engineListeners
        mux = listeners
        listeners.set(LISTENER_KEY, object : uniffi.iptv_ffi.StateListener {
            override fun onState(state: uniffi.iptv_ffi.AppSnapshot) {}

            override fun onEvent(event: EngineEvent) {
                if (event is EngineEvent.SourceRefreshed || event is EngineEvent.SourceRefreshFailed) {
                    Log.i(TAG, "evento do núcleo: ${event.javaClass.simpleName}" + if (event is EngineEvent.SourceRefreshFailed) " (${event.code})" else "")
                    engine.webCall("invalidate", "[]")
                    if (event is EngineEvent.SourceRefreshed) HomePublisher.refreshAsync(app, explicit = false)
                    main.post { web.evaluateJavascript("window.__tnThinChanged&&window.__tnThinChanged()", null) }
                }
            }
        })
    }

    private fun handleHomeBridge(engine: Engine, method: String, argsJson: String): String {
        if (method == "take_home_link") {
            // Na partida a frio ou troca pendente de PIN, guarda o link até a autenticação concluir.
            if (engine.pendingProfileId() != null) return "s"
            val raw = pendingHomeUri.orEmpty()
            pendingHomeUri = null
            return "s$raw"
        }
        val args = runCatching { JSONArray(argsJson) }.getOrNull() ?: return "s{\"status\":\"unavailable\"}"
        val rawUri = args.optString(0, "")
        val pin = args.optString(1, "").ifEmpty { null }
        val uri = runCatching { Uri.parse(rawUri) }.getOrNull() ?: return "s{\"status\":\"unavailable\"}"
        return when (val res = HomePublisher.resolveOutcome(uri, pin)) {
            HomeResolveResult.PinRequired -> "s{\"status\":\"pin_required\"}"
            is HomeResolveResult.PinWrong -> "s{\"status\":\"pin_wrong\",\"wait\":${res.waitSeconds}}"
            HomeResolveResult.Unavailable -> "s{\"status\":\"unavailable\"}"
            is HomeResolveResult.Found -> {
                val reply = runCatching {
                    engine.webCall("home_item", JSONArray(listOf(res.item.kind.name, res.item.sourceId, res.item.id)).toString())
                }.getOrDefault("snull")
                if (!reply.startsWith("s") || reply == "snull") {
                    "s{\"status\":\"unavailable\"}"
                } else {
                    val out = JSONObject()
                    out.put("status", "ok")
                    out.put("action", res.action)
                    out.put("item", JSONObject(reply.drop(1)))
                    "s" + out.toString()
                }
            }
        }
    }

    /**
     * Chromecast: ponte `window.TarsioCast`. Só aqui, no casco com o núcleo nativo, porque quem autoriza o que
     * pode ser transmitido é o núcleo (categoria bloqueada, perfil infantil, sessão travada). O framework só é iniciado
     * quando a página pergunta (preguicoso) e a falta de Play Services só desliga o botão.
     */
    private fun installCast(web: WebView, engine: Engine, app: TarsioApp) {
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        val gateway = CastGatewayFactory.create(
            activity = this,
            core = EngineCastCore { method, args -> try { engine.webCall(method, args) } catch (_: Exception) { "e" } },
            stopLocalPlayer = ::stopLocalVideo,
            publish = { s -> runInPage("window.__tnCast&&window.__tnCast.onState&&window.__tnCast.onState(${CastPlan.stateJson(s)})") },
            onMain = { run -> if (android.os.Looper.myLooper() == main.looper) run() else main.post(run) },
            postDelayed = { ms, r -> main.postDelayed(r, ms) },
            removeCallbacks = { r -> main.removeCallbacks(r) },
            log = { Log.i(TAG, it) },
        )
        cast = gateway
        if (gateway === UnavailableCastGateway) return
        // abrir vídeo local (inclusive prévia) encerra a transmissão e espera a sessão soltar o stream
        beforeLocalPlay = { proceed -> gateway.stopForLocalPlayer(proceed) }
        // mudança de acesso no núcleo encerra a transmissão na hora, sem esperar a sondagem de 2 s
        accessMux = app.accessListeners
        app.accessListeners.set(
            CAST_ACCESS_KEY,
            object : AccessListener {
                override fun beforeAccessChange(): Boolean = true
                override fun afterAccessChange(revision: ULong, changed: Boolean) {
                    if (changed) gateway.revalidate()
                }
            },
        )
        web.addJavascriptInterface(CastBridge(::isTrusted, gateway), "TarsioCast")
    }

    private companion object {
        const val LISTENER_KEY = "web-fino"
        const val CAST_ACCESS_KEY = "web-fino-cast"
        const val THIN_ACCESS_KEY = "web-fino-access"
    }
}
