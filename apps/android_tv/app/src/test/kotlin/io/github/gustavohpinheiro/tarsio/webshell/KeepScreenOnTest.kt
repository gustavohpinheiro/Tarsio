// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.Application
import android.view.SurfaceView
import androidx.media3.common.Player
import java.net.ServerSocket
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class KeepScreenOnTest {
    /** Aceita e nunca responde: o ExoPlayer fica enchendo o buffer. */
    private val server = ServerSocket(0)
    private val url get() = "http://127.0.0.1:${server.localPort}/a.ts"
    private val surface = SurfaceView(RuntimeEnvironment.getApplication())
    private val events = mutableListOf<String>()
    private val player = NativePlayer(
        context = RuntimeEnvironment.getApplication(),
        surface = surface,
        http = OkHttpClient(),
        emit = { events += it },
        moveSurface = { _, _, _, _ -> },
        viewWidth = { 1920 },
        exit = {},
    )

    @After
    fun tearDown() {
        player.releaseAll()
        ShadowLooper.idleMainLooper()
        server.close()
    }

    private fun run(action: NativePlayer.() -> Unit) {
        player.action()
        ShadowLooper.idleMainLooper()
    }

    @Test
    fun `tocando ou enchendo o buffer mantem a tela`() {
        assertTrue(keepsScreenOn(true, Player.STATE_READY))
        assertTrue(keepsScreenOn(true, Player.STATE_BUFFERING))
        assertFalse(keepsScreenOn(false, Player.STATE_READY))
        assertFalse(keepsScreenOn(true, Player.STATE_IDLE))
        run { playerOpen(1, url, "{}") }
        assertTrue(surface.keepScreenOn)
    }

    @Test
    fun `pausado e solto deixam a tela apagar`() {
        run { playerOpen(1, url, "{}") }
        run { playerPause() }
        assertFalse(surface.keepScreenOn)
        run { playerPlay() }
        assertTrue(surface.keepScreenOn)
        run { playerStop() }
        assertFalse(surface.keepScreenOn)
    }

    @Test
    fun `aberto pausado nao segura a tela`() {
        run { playerOpen(1, url, """{"startPaused":true}""") }
        assertFalse(surface.keepScreenOn)
    }

    @Test
    fun `espera de reconexao mantem a tela ate a pagina soltar ou o prazo acabar`() {
        run { playerOpen(1, url, "{}") }
        run { playerStop(); playerKeepAwake(true) }
        assertTrue(surface.keepScreenOn)
        run { playerKeepAwake(false) }
        assertFalse(surface.keepScreenOn)

        run { playerKeepAwake(true) }
        ShadowLooper.idleMainLooper(PAGE_HOLD_MAX_MS - 60_000, java.util.concurrent.TimeUnit.MILLISECONDS)
        // um novo pedido no meio da queda não estica o prazo
        run { playerKeepAwake(true) }
        assertTrue(surface.keepScreenOn)
        ShadowLooper.idleMainLooper(2, java.util.concurrent.TimeUnit.MINUTES)
        assertFalse(surface.keepScreenOn)
    }

    @Test
    fun `entre um episodio e outro a tela espera um pouco`() {
        run { screenFollows(true, Player.STATE_ENDED) }
        run { playerStop() }
        assertTrue(surface.keepScreenOn)
        ShadowLooper.idleMainLooper(BETWEEN_ITEMS_MS + 1, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertFalse(surface.keepScreenOn)
    }

    @Test
    fun `ao abrir o stream mantem loading em vez de emitir buffering antes do primeiro quadro`() {
        run { playerOpen(1, url, "{}") }
        val states = events.mapNotNull { Regex("\"t\":\"state\".*\"v\":\"([^\"]+)\"").find(it)?.groupValues?.get(1) }
        org.junit.Assert.assertEquals(listOf("loading"), states)
    }
}
