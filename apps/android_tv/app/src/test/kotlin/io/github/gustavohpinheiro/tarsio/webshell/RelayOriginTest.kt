// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * O casco web fino abre o app em [WebAssets.ORIGIN]; o WebSocket do pareamento com o celular sai com essa
 * origem no cabeçalho `Origin`. O retransmissor (apps/relay) só a aceita se estiver na sua lista de origens da TV.
 */
class RelayOriginTest {
    @Test
    fun `o retransmissor aceita a origem do casco web fino para o papel da TV`() {
        val relay = File("../../relay/src/index.js")
        assertTrue("fonte do retransmissor ausente", relay.isFile)
        val source = relay.readText()
        assertTrue("origem do casco ausente em TV_ORIGINS", source.contains("'${WebAssets.ORIGIN}'"))
        assertTrue(source.contains("TV_ORIGINS.includes(origin)"))
    }
}
