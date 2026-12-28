// Copyright (C) 2026 gustavohpinheiro
// SPDX-License-Identifier: GPL-3.0-or-later

package io.github.gustavohpinheiro.tarsio

import android.app.ActivityManager
import android.app.Application
import android.graphics.Bitmap
import coil.ImageLoader
import coil.ImageLoaderFactory
import coil.disk.DiskCache
import coil.memory.MemoryCache
import io.github.gustavohpinheiro.tarsio.core.EngineCore
import io.github.gustavohpinheiro.tarsio.core.KeystoreSecretStore
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.net.HttpClients
import io.github.gustavohpinheiro.tarsio.player.PlaybackController
import io.github.gustavohpinheiro.tarsio.webshell.PlaylistImporter
import io.github.gustavohpinheiro.tarsio.webshell.importPlaylistDocument
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import uniffi.iptv_ffi.Engine

/** Application: cria o núcleo Rust, o cliente HTTP e o reprodutor uma única vez. */
class TarsioApp : Application(), ImageLoaderFactory {
    /** Cliente HTTP único (player e imagens), com o DNS escolhido pelo usuário. */
    val http: HttpClients by lazy { HttpClients() }

    private val secretStore: KeystoreSecretStore by lazy { KeystoreSecretStore(this) }

    /**
     * Núcleo nativo cru, um só por processo (SQLite em disco). O casco web fino (`webshell/ThinCoreBridge`) usa
     * só ele: não monta o `EngineCore` (estado Kotlin do app Compose) nem o cliente de reprodução, que só existem
     * se o app Compose for aberto. A publicação da tela inicial (`HomePublisher`) liga-se direto aqui.
     */
    private val nativeEngine: Engine by lazy {
        Engine(
            filesDir.resolve("nucleo").absolutePath,
            secretStore,
            "Tarsio/${BuildConfig.VERSION_NAME} (Android TV)",
        )
    }
    fun engine(): Engine = nativeEngine

    internal val playlistImporter by lazy {
        PlaylistImporter(CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)) { uri, profile ->
            importPlaylistDocument(this, nativeEngine, uri, profile)
        }
    }

    /**
     * O núcleo só tem UM ouvinte. O multiplexador deixa o app Compose (`EngineCore`) e o casco web fino coexistirem:
     * cada um registra o seu por chave, e o ouvinte do núcleo só fica ligado enquanto houver alguém (sem ouvinte o
     * núcleo não converte o estado em objetos Kotlin a cada mudança).
     */
    val engineListeners: ListenerMux by lazy { ListenerMux { active -> nativeEngine.setListener(if (active) engineListeners else null) } }
    /** Multiplexador de mudanças de acesso: `HomePublisher` e Cast do casco fino coexistem. */
    val accessListeners: AccessListenerMux by lazy { AccessListenerMux { active -> nativeEngine.setAccessListener(if (active) accessListeners else null) } }

    /** Liga o `HomePublisher` (Watch Next e recomendações do launcher) direto ao núcleo nativo, sem montar `EngineCore`. */
    fun ensureHomePublisher() {
        val engine = nativeEngine
        val accessMuxed = object : uniffi.iptv_ffi.EngineInterface by engine {
            override fun setAccessListener(listener: uniffi.iptv_ffi.AccessListener?) = accessListeners.set("home", listener)
        }
        io.github.gustavohpinheiro.tarsio.home.HomePublisher.initialize(this, accessMuxed) { failed ->
            if (playbackDelegate.isInitialized()) {
                if (failed) playback.stop() else playback.revalidateAccess()
            }
        }
    }

    val core: TvCore by lazy {
        val secrets = secretStore
        val engine = nativeEngine
        ensureHomePublisher()
        // o `EngineCore` registra o ouvinte dele pelo multiplexador (não toma o lugar do casco web)
        val muxed = object : uniffi.iptv_ffi.EngineInterface by engine {
            override fun setListener(listener: uniffi.iptv_ffi.StateListener?) = engineListeners.set("core", listener)
        }
        EngineCore(muxed, onDnsChanged = http::applyDns, secrets = secrets, onHistoryChanged = {
            runCatching { io.github.gustavohpinheiro.tarsio.home.HomePublisher.refresh(this, explicit = true) }
                .onFailure { android.util.Log.w("TarsioHome", "Falha ao atualizar histórico", it) }
        }).also {
            applyAutoLightMode(it)
            val relay = BuildConfig.RELAY_URL.trim().trimEnd('/')
            val parsed = runCatching { java.net.URI(relay) }.getOrNull()
            val valid = parsed != null && parsed.scheme == "https" && parsed.host != null && parsed.userInfo == null && (parsed.path.isNullOrEmpty() || parsed.path == "/") && parsed.query == null && parsed.fragment == null
            it.tmdbSetEmbeddedKey(if (valid) "relay:$relay/tmdb" else "")
            // A chave pessoal tem prioridade sobre o servidor.
            runCatching { it.tmdbLoadStoredKey() }
        }
    }

    private val playbackDelegate = lazy { PlaybackController(this, http.okHttp, core::prefGet, core::prefSet, core) }
    val playback: PlaybackController by playbackDelegate

    /** Aparelho com pouca memória (≈1 GB ou marcado como "low RAM" pelo sistema). */
    val isLowEnd: Boolean by lazy {
        val am = getSystemService(ACTIVITY_SERVICE) as ActivityManager
        am.isLowRamDevice || am.memoryClass <= LOW_MEMORY_CLASS_MB
    }

    /** Na primeira execução liga o "Modo leve" sozinho em aparelhos fracos (o usuário pode desligar). */
    private fun applyAutoLightMode(core: TvCore) {
        if (core.prefGet(PrefKeys.LIGHT_AUTO_DONE) != null) return
        runCatching {
            if (isLowEnd) core.setLightMode(true)
            core.prefSet(PrefKeys.LIGHT_AUTO_DONE, "1")
        }
    }

    /** Imagens: cache pequeno e decodificação enxuta; em aparelho fraco, RGB565 e cache menor. */
    override fun newImageLoader(): ImageLoader {
        val low = isLowEnd
        return ImageLoader.Builder(this)
            .okHttpClient(http.okHttp)
            .memoryCache {
                MemoryCache.Builder(this).maxSizePercent(if (low) 0.08 else 0.2).build()
            }
            .diskCache {
                DiskCache.Builder()
                    .directory(cacheDir.resolve("imagens"))
                    .maxSizeBytes(if (low) 32L * 1024 * 1024 else 96L * 1024 * 1024)
                    .build()
            }
            .allowRgb565(low)
            .bitmapConfig(if (low) Bitmap.Config.RGB_565 else Bitmap.Config.ARGB_8888)
            .crossfade(false)
            .respectCacheHeaders(false)
            .build()
    }

    private companion object {
        const val LOW_MEMORY_CLASS_MB = 96
    }
}

/** Ouvinte único do núcleo repartido por chave; `onActiveChanged(true/false)` liga e desliga o ouvinte do núcleo. */
class ListenerMux(private val onActiveChanged: (Boolean) -> Unit) : uniffi.iptv_ffi.StateListener {
    private val slots = java.util.concurrent.ConcurrentHashMap<String, uniffi.iptv_ffi.StateListener>()

    @Synchronized
    fun set(key: String, listener: uniffi.iptv_ffi.StateListener?) {
        val was = slots.isNotEmpty()
        if (listener == null) slots.remove(key) else slots[key] = listener
        val now = slots.isNotEmpty()
        if (was != now) onActiveChanged(now)
    }

    override fun onState(state: uniffi.iptv_ffi.AppSnapshot) {
        for (l in slots.values) l.onState(state)
    }

    override fun onEvent(event: uniffi.iptv_ffi.EngineEvent) {
        for (l in slots.values) l.onEvent(event)
    }
}

class AccessListenerMux(private val onActiveChanged: (Boolean) -> Unit) : uniffi.iptv_ffi.AccessListener {
    private val slots = java.util.concurrent.ConcurrentHashMap<String, uniffi.iptv_ffi.AccessListener>()

    @Synchronized
    fun set(key: String, listener: uniffi.iptv_ffi.AccessListener?) {
        val was = slots.isNotEmpty()
        if (listener == null) slots.remove(key) else slots[key] = listener
        val now = slots.isNotEmpty()
        if (was != now) onActiveChanged(now)
    }

    override fun beforeAccessChange(): Boolean {
        var ok = true
        for (l in slots.values) if (!l.beforeAccessChange()) ok = false
        return ok
    }

    override fun afterAccessChange(revision: ULong, changed: Boolean) {
        for (l in slots.values) l.afterAccessChange(revision, changed)
    }
}
