// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.shadows.ShadowLog

/**
 * Respostas de erro do núcleo pela ponte fina: a ação recusada (`dispatch`) chega à página, que mostra o
 * motivo; nas demais a página recebe o neutro. O motivo nunca vai para o logcat.
 */
@RunWith(RobolectricTestRunner::class)
class ThinCoreBridgeTest {
    private fun bridge(reply: String) = ThinCoreBridge(
        webCall = { _, _ -> reply },
        trusted = { true },
        deviceProfile = { "normal" },
    )

    private fun logged() = ShadowLog.getLogs().joinToString("\n") { it.msg }

    @Test
    fun `acao recusada chega a pagina com o motivo`() {
        val reply = bridge("edispatch: motivo-secreto\nsegunda linha").call("dispatch", "[\"{}\"]")
        assertEquals("edispatch: motivo-secreto segunda linha", reply)
        assertFalse(logged().contains("motivo-secreto"))
        assertTrue(logged().contains("dispatch"))
    }

    @Test
    fun `erro de outro metodo continua neutro e sem o motivo no log`() {
        assertEquals("u", bridge("eitems_page: motivo-secreto").call("items_page", "[]"))
        assertFalse(logged().contains("motivo-secreto"))
        assertTrue(logged().contains("items_page"))
    }
}
