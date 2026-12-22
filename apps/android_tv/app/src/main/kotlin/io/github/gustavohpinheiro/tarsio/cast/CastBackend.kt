// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

/** Mídia entregue ao receptor. O [url] tem credenciais: nunca vai a log (`toString` escondido). */
class CastMedia(
    val url: String,
    val mime: String,
    val title: String,
    val image: String,
    val startMs: Long,
    val live: Boolean,
) {
    override fun toString(): String = "CastMedia(***)"
}

/** O lado do Play Services/Media3 Cast, isolado para a lógica poder ser testada sem Android. Tudo na thread principal. */
interface CastBackend {
    interface Listener {
        /** Conclusão da inicialização assíncrona (`CastContext.getSharedInstance`). */
        fun onReady(ok: Boolean) {}

        /** Aparelhos, sessão ou aparelho mudaram. */
        fun onChanged()

        /** O receptor falhou ao tocar. */
        fun onError()

        /** O receptor terminou o conteúdo. */
        fun onEnded()
    }

    /** Inicia o framework. `true` se já está pronto agora; `false` se indisponível ou aguardando `onReady`. */
    fun init(): Boolean

    fun hasDevices(): Boolean

    fun session(): CastSession

    /** Há mídia carregada na sessão atual (ex.: sessão retomada após morte do processo)? */
    fun hasMedia(): Boolean = false

    fun deviceName(): String

    /** Abre a escolha de aparelho do sistema. */
    fun openRoutes(): Boolean

    /** Carrega e toca a mídia na sessão atual. `false` se não há sessão. */
    fun load(media: CastMedia): Boolean

    /** Para a mídia no receptor. */
    fun stopMedia()

    /** Encerra a sessão (e o aplicativo receptor), liberando o Chromecast. */
    fun endSession()

    fun setListener(listener: CastBackend.Listener?)

    fun release()
}
