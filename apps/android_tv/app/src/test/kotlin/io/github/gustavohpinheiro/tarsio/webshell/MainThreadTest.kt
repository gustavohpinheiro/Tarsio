// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import org.junit.Assert.assertEquals
import org.junit.Test

class MainThreadTest {
    @Test
    fun fora_da_principal_o_evento_espera_a_fila() {
        val queue = ArrayList<Runnable>()
        var runs = 0
        deliverOnMain(isMain = false, post = { queue.add(it) }) { runs++ }
        assertEquals(0, runs)
        queue.single().run()
        assertEquals(1, runs)
    }

    @Test
    fun na_principal_o_evento_sai_na_hora() {
        var runs = 0
        deliverOnMain(isMain = true, post = { throw AssertionError("não deveria enfileirar") }) { runs++ }
        assertEquals(1, runs)
    }
}
