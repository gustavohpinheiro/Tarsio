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
import uniffi.iptv_ffi.Engine

/** Application: cria o núcleo Rust, o cliente HTTP e o reprodutor uma única vez. */
class TarsioApp : Application(), ImageLoaderFactory {
    /** Cliente HTTP único (player e imagens), com o DNS escolhido pelo usuário. */
    val http: HttpClients by lazy { HttpClients() }

    private val secretStore: KeystoreSecretStore by lazy { KeystoreSecretStore(this) }

    /**
     * Núcleo nativo cru, um só por processo (SQLite em disco). O casco web fino (`webshell/ThinCoreBridge`) usa
     * só ele: não monta o `EngineCore` (estado Kotlin do app Compose), a publicação da Home do launcher nem o
     * cliente de reprodução, que só existem se o app Compose for aberto.
     */
    private val nativeEngine: Engine by lazy {
        Engine(
            filesDir.resolve("nucleo").absolutePath,
            secretStore,
            "Tarsio/${BuildConfig.VERSION_NAME} (Android TV)",
        )
    }
    fun engine(): Engine = nativeEngine

    val core: TvCore by lazy {
        val secrets = secretStore
        val engine = nativeEngine
        io.github.gustavohpinheiro.tarsio.home.HomePublisher.initialize(this, engine) { failed ->
            if (playbackDelegate.isInitialized()) {
                if (failed) playback.stop() else playback.revalidateAccess()
            }
        }
        EngineCore(engine, onDnsChanged = http::applyDns, secrets = secrets, onHistoryChanged = {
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
