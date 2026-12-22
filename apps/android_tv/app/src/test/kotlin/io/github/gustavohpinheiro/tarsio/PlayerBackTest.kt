// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.ui.screens.PlayerBack
import io.github.gustavohpinheiro.tarsio.ui.screens.playerBackAction
import org.junit.Assert.assertEquals
import org.junit.Test

class PlayerBackTest {
    @Test fun voltarFechaOpcoesDepoisControlesDepoisSai() {
        assertEquals(PlayerBack.CloseOptions, playerBackAction(optionsOpen = true, osdVisible = true))
        assertEquals(PlayerBack.CloseOptions, playerBackAction(optionsOpen = true, osdVisible = false))
        assertEquals(PlayerBack.HideOsd, playerBackAction(optionsOpen = false, osdVisible = true))
        assertEquals(PlayerBack.Exit, playerBackAction(optionsOpen = false, osdVisible = false))
    }
}
