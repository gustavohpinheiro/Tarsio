package io.github.gustavohpinheiro.tarsio

import android.app.Application
import io.github.gustavohpinheiro.tarsio.core.EngineCore
import io.github.gustavohpinheiro.tarsio.core.KeystoreSecretStore
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.player.PlaybackController
import uniffi.iptv_ffi.Engine

/** Application: cria o núcleo Rust e o reprodutor uma única vez. */
class TarsioApp : Application() {
    val core: TvCore by lazy {
        val engine = Engine(
            filesDir.resolve("nucleo").absolutePath,
            KeystoreSecretStore(this),
            "Tarsio/${BuildConfig.VERSION_NAME} (Android TV)",
        )
        EngineCore(engine)
    }

    val playback: PlaybackController by lazy { PlaybackController(this) }
}
