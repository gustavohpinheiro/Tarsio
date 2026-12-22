// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

/** Teclas lógicas do controle remoto, independentes de códigos da plataforma. */
sealed interface TvKey {
    data object Up : TvKey
    data object Down : TvKey
    data object Left : TvKey
    data object Right : TvKey
    data object Ok : TvKey
    data object Back : TvKey
    data object ChannelUp : TvKey
    data object ChannelDown : TvKey
    data object Menu : TvKey
    data object PlayPause : TvKey
    data object Rewind : TvKey
    data object FastForward : TvKey
    data object LastChannel : TvKey
    data class Digit(val value: Int) : TvKey
}

/**
 * Traduz códigos de `android.view.KeyEvent` em [TvKey].
 *
 * Os códigos são inteiros constantes (sem depender da classe do Android), então o mapeador roda
 * em testes JVM. [override] permite que o núcleo (mapa remapeável do Rust) tenha prioridade.
 */
class KeyMapper(private val override: (Int) -> TvKey? = { null }) {

    fun map(keyCode: Int): TvKey? = override(keyCode) ?: default(keyCode)

    companion object {
        // Valores de android.view.KeyEvent.KEYCODE_*
        const val DPAD_UP = 19
        const val DPAD_DOWN = 20
        const val DPAD_LEFT = 21
        const val DPAD_RIGHT = 22
        const val DPAD_CENTER = 23
        const val ENTER = 66
        const val NUMPAD_ENTER = 160
        const val BACK = 4
        const val ESCAPE = 111
        const val MENU = 82
        const val CHANNEL_UP = 166
        const val CHANNEL_DOWN = 167
        const val PAGE_UP = 92
        const val PAGE_DOWN = 93
        const val MEDIA_PLAY_PAUSE = 85
        const val MEDIA_PLAY = 126
        const val MEDIA_PAUSE = 127
        const val MEDIA_REWIND = 89
        const val MEDIA_FAST_FORWARD = 90
        const val LAST_CHANNEL = 229
        const val KEY_0 = 7
        const val KEY_9 = 16
        const val NUMPAD_0 = 144
        const val NUMPAD_9 = 153

        fun default(code: Int): TvKey? = when (code) {
            DPAD_UP -> TvKey.Up
            DPAD_DOWN -> TvKey.Down
            DPAD_LEFT -> TvKey.Left
            DPAD_RIGHT -> TvKey.Right
            DPAD_CENTER, ENTER, NUMPAD_ENTER -> TvKey.Ok
            BACK, ESCAPE -> TvKey.Back
            MENU -> TvKey.Menu
            CHANNEL_UP, PAGE_UP -> TvKey.ChannelUp
            CHANNEL_DOWN, PAGE_DOWN -> TvKey.ChannelDown
            MEDIA_PLAY_PAUSE, MEDIA_PLAY, MEDIA_PAUSE -> TvKey.PlayPause
            MEDIA_REWIND -> TvKey.Rewind
            MEDIA_FAST_FORWARD -> TvKey.FastForward
            LAST_CHANNEL -> TvKey.LastChannel
            in KEY_0..KEY_9 -> TvKey.Digit(code - KEY_0)
            in NUMPAD_0..NUMPAD_9 -> TvKey.Digit(code - NUMPAD_0)
            else -> null
        }
    }
}
