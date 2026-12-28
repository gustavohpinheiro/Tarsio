// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.webkit.WebView
import android.widget.Toast
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import io.github.gustavohpinheiro.tarsio.R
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
import java.util.Locale
import kotlinx.coroutines.launch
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
    private val pendingHomeUri = PendingHomeLink()
    private var homeEngine: Engine? = null
    private var playlistPicker = PlaylistPicker()
    private val playlistImporter get() = (application as TarsioApp).playlistImporter
    private var catalogPageReady = false
    private val playlistDocument = registerForActivityResult(PlaylistDocument()) { uri ->
        val profile = playlistPicker.complete(uri != null)
        if (uri != null && profile != null && playlistImporter.start(uri, profile)) {
            showPlaylistMessage(R.string.playlist_importing)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        playlistPicker = PlaylistPicker(savedInstanceState?.getLong(PLAYLIST_PROFILE, -1)?.takeIf { it >= 0 })
        if (savedInstanceState == null) captureHomeUri(intent)
        super.onCreate(savedInstanceState)
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                playlistImporter.status.collect { deliverPlaylistResult() }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        playlistPicker.pendingProfile?.let { outState.putLong(PLAYLIST_PROFILE, it) }
        super.onSaveInstanceState(outState)
    }

    private fun openPlaylist(engine: Engine) {
        if (!isTrusted() || isFinishing || isDestroyed) return
        deliverPlaylistResult()
        val message = playlistPicker.open(playlistImporter.status.value, { activePlaylistProfile(engine) }) {
            playlistDocument.launch(Unit)
        }
        if (message != null) showPlaylistMessage(message)
    }

    private fun deliverPlaylistResult() {
        if (!isTrusted() || isFinishing || !lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) return
        if (playlistImporter.status.value == PlaylistImportStatus.IMPORTED && !catalogPageReady) return
        val result = playlistImporter.takeResult() ?: return
        if (result == PlaylistImportStatus.TOO_LARGE) showPlaylistMessage(R.string.playlist_file_too_large, MAX_PLAYLIST_MIB)
        else result.message?.let { showPlaylistMessage(it) }
        if (result == PlaylistImportStatus.IMPORTED) {
            runInPage("window.__tnThinChanged&&window.__tnThinChanged()")
            HomePublisher.refreshAsync(application as TarsioApp, explicit = true)
        }
    }

    private fun showPlaylistMessage(message: Int, vararg args: Any) {
        val language = homeEngine?.snapshot()?.language
        val localized = if (language.isNullOrBlank()) this else createConfigurationContext(
            Configuration(resources.configuration).apply { setLocale(Locale.forLanguageTag(language)) },
        )
        val duration = if (message == R.string.playlist_importing) Toast.LENGTH_SHORT else Toast.LENGTH_LONG
        Toast.makeText(applicationContext, localized.getString(message, *args), duration).show()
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
        pendingHomeUri.capture(raw, homeEngine?.let(::homeProfile))
        return true
    }

    private fun homeProfile(engine: Engine): Long = engine.pendingProfileId() ?: engine.snapshot().profileId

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

    override fun holdNativeBackground() {
        homeEngine?.webCall("epg_hold", "[]")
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
        homeEngine = engine
        web.addJavascriptInterface(PlaylistDocumentBridge(::isTrusted) { runOnUiThread { openPlaylist(engine) } }, "TarsioPlaylist")
        pendingHomeUri.profileChanged(homeProfile(engine))
        web.addJavascriptInterface(
            ThinCoreBridge(
                engine = engine,
                trusted = ::isTrusted,
                deviceProfile = { DeviceProfile.descriptor(this) },
                onMark = { mark -> runOnUiThread {
                    scheduleIdleTrim()
                    if (mark == """["catalog_ready"]""") {
                        catalogPageReady = true
                        deliverPlaylistResult()
                    }
                } },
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
                    if (changed) {
                        val profile = homeProfile(engine)
                        pendingHomeUri.profileChanged(profile)
                        main.post { runInPage("window.__tnThinAccessChanged&&window.__tnThinAccessChanged('$profile')") }
                    }
                }
            },
        )
        if (ThinDebugHooks.attachFullCore(this, web, engine)) return
        val listeners = app.engineListeners
        mux = listeners
        listeners.set(LISTENER_KEY, object : uniffi.iptv_ffi.StateListener {
            override fun onState(state: uniffi.iptv_ffi.AppSnapshot) {}

            override fun onEvent(event: EngineEvent) {
                if (event is EngineEvent.SourceRefreshStarted || event is EngineEvent.SourceRefreshed || event is EngineEvent.SourceRefreshFailed || event is EngineEvent.SourceRefreshEnded) {
                    Log.i(TAG, "evento do núcleo: ${event.javaClass.simpleName}" + if (event is EngineEvent.SourceRefreshFailed) " (${event.code})" else "")
                    engine.webCall("invalidate", "[]")
                    if (event is EngineEvent.SourceRefreshed) HomePublisher.refreshAsync(app, explicit = false)
                    val statusScript = thinSourceStatusScript(event)
                    main.post {
                        if (statusScript != null) web.evaluateJavascript(statusScript, null)
                        web.evaluateJavascript("window.__tnThinChanged&&window.__tnThinChanged()", null)
                    }
                }
                thinEpgScript(event)?.let { script ->
                    engine.webCall("invalidate", "[]")
                    main.post { web.evaluateJavascript(script, null) }
                }
            }
        })
    }

    private fun handleHomeBridge(engine: Engine, method: String, argsJson: String): String {
        if (method == "discard_home_link") {
            pendingHomeUri.discard()
            return "b1"
        }
        if (method == "take_home_link") {
            // Na partida a frio ou troca pendente de PIN, guarda o link até a autenticação concluir.
            if (engine.pendingProfileId() != null) return "s"
            return "s" + pendingHomeUri.take(engine.snapshot().profileId).orEmpty()
        }
        val args = runCatching { JSONArray(argsJson) }.getOrNull() ?: return "s{\"status\":\"unavailable\"}"
        val rawUri = args.optString(0, "")
        val pin = args.optString(1, "").ifEmpty { null }
        val expectedProfile = args.optString(2).toLongOrNull()
        if (engine.pendingProfileId() != null || engine.snapshot().profileId != expectedProfile) {
            return "s{\"status\":\"unavailable\"}"
        }
        val uri = runCatching { Uri.parse(rawUri) }.getOrNull() ?: return "s{\"status\":\"unavailable\"}"
        return when (val res = HomePublisher.resolveOutcome(uri, pin)) {
            HomeResolveResult.PinRequired -> "s{\"status\":\"pin_required\"}"
            is HomeResolveResult.PinWrong -> "s{\"status\":\"pin_wrong\",\"wait\":${res.waitSeconds}}"
            HomeResolveResult.Unavailable -> "s{\"status\":\"unavailable\"}"
            is HomeResolveResult.Found -> {
                val reply = runCatching {
                    engine.webCall("home_item", JSONArray(listOf(res.item.kind.name, res.item.sourceId, res.item.id)).toString())
                }.getOrDefault("snull")
                if (!reply.startsWith("s") || reply == "snull" || engine.snapshot().profileId != expectedProfile) {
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
        const val PLAYLIST_PROFILE = "playlist_profile"
        const val LISTENER_KEY = "web-fino"
        const val CAST_ACCESS_KEY = "web-fino-cast"
        const val THIN_ACCESS_KEY = "web-fino-access"
    }
}

/** Vincula o intent ao perfil ativo ou ao que aguarda PIN na partida a frio. */
internal class PendingHomeLink {
    private var uri: String? = null
    private var profile: Long? = null

    @Synchronized fun capture(uri: String, profile: Long?) {
        this.uri = uri
        this.profile = profile
    }

    @Synchronized fun profileChanged(active: Long) {
        if (uri == null) return
        if (profile == null) profile = active
        else if (profile != active) discard()
    }

    @Synchronized fun take(active: Long): String? {
        val result = uri.takeIf { profile == active }
        discard()
        return result
    }

    @Synchronized fun discard() {
        uri = null
        profile = null
    }
}

/** O que a página ouve sobre o guia: canais novos casados, ou o motivo de não ter chegado. */
internal fun thinEpgScript(event: EngineEvent): String? = when (event) {
    is EngineEvent.EpgImported -> "window.__tnThinChanged&&window.__tnThinChanged()"
    is EngineEvent.EpgFailed -> "window.__tnThinEpgFailed&&window.__tnThinEpgFailed(${org.json.JSONObject.quote(event.message)})"
    else -> null
}

/** Estado da carga das listas para a página fina (inclui boas-vindas e lista em edição). */
internal fun thinSourceStatusScript(event: EngineEvent): String? = when (event) {
    is EngineEvent.SourceRefreshStarted ->
        "window.__tnThinSourceStatus&&window.__tnThinSourceStatus('download',${JSONObject.quote(event.sourceId)},'','')"
    is EngineEvent.SourceRefreshed ->
        "window.__tnThinSourceStatus&&window.__tnThinSourceStatus('done',${JSONObject.quote(event.sourceId)},'','')"
    is EngineEvent.SourceRefreshFailed ->
        "window.__tnThinSourceStatus&&window.__tnThinSourceStatus('error',${JSONObject.quote(event.sourceId)},${JSONObject.quote(event.message)},${JSONObject.quote(event.code)})"
    is EngineEvent.SourceRefreshEnded ->
        "window.__tnThinSourceStatus&&window.__tnThinSourceStatus('idle',${JSONObject.quote(event.sourceId)},'','')"
    else -> null
}
