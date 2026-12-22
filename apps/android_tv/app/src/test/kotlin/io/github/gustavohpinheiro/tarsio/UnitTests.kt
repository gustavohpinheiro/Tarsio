// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.ChannelEntry
import io.github.gustavohpinheiro.tarsio.core.KeyMapper
import io.github.gustavohpinheiro.tarsio.core.TvKey
import io.github.gustavohpinheiro.tarsio.core.formatClock
import io.github.gustavohpinheiro.tarsio.core.formatDuration
import io.github.gustavohpinheiro.tarsio.core.progressFraction
import io.github.gustavohpinheiro.tarsio.nav.NavState
import io.github.gustavohpinheiro.tarsio.nav.Route
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class KeyMapperTest {
    private val m = KeyMapper()

    @Test fun dpadEOk() {
        assertEquals(TvKey.Up, m.map(19))
        assertEquals(TvKey.Down, m.map(20))
        assertEquals(TvKey.Left, m.map(21))
        assertEquals(TvKey.Right, m.map(22))
        assertEquals(TvKey.Ok, m.map(23))
        assertEquals(TvKey.Ok, m.map(66))
        assertEquals(TvKey.Back, m.map(4))
    }

    @Test fun canaisEDigitos() {
        assertEquals(TvKey.ChannelUp, m.map(166))
        assertEquals(TvKey.ChannelDown, m.map(167))
        assertEquals(TvKey.Digit(0), m.map(7))
        assertEquals(TvKey.Digit(9), m.map(16))
        assertEquals(TvKey.Digit(5), m.map(149)) // NUMPAD_5
        assertEquals(TvKey.LastChannel, m.map(229))
    }

    @Test fun midiaEMenu() {
        assertEquals(TvKey.PlayPause, m.map(85))
        assertEquals(TvKey.Rewind, m.map(89))
        assertEquals(TvKey.FastForward, m.map(90))
        assertEquals(TvKey.Menu, m.map(82))
        assertNull(m.map(9999))
    }

    @Test fun remapeamentoDoNucleoTemPrioridade() {
        val custom = KeyMapper { if (it == 183) TvKey.Ok else if (it == 19) TvKey.Down else null }
        assertEquals(TvKey.Ok, custom.map(183))
        assertEquals(TvKey.Down, custom.map(19))
        assertEquals(TvKey.Left, custom.map(21))
    }
}

class ChannelEntryTest {
    @Test fun acumulaConfirmaEExpira() {
        val e = ChannelEntry(maxDigits = 3, timeoutMs = 2000)
        assertTrue(e.isEmpty)
        e.push(1, 0); e.push(2, 500)
        assertEquals("12", e.text)
        assertFalse(e.expired(1500))
        assertTrue(e.expired(2600))
        assertEquals(12, e.take())
        assertTrue(e.isEmpty)
        assertNull(e.take())
    }

    @Test fun excederDigitosRecomecaECancelar() {
        val e = ChannelEntry(maxDigits = 2)
        e.push(1, 0); e.push(2, 0); e.push(3, 0)
        assertEquals("3", e.text)
        e.cancel()
        assertTrue(e.isEmpty)
    }
}

class NavStateTest {
    @Test fun pilhaEVoltar() {
        val n = NavState()
        n.goRoot(Route.Movies)
        n.push(Route.MovieDetail("s", "1"))
        n.push(Route.Player)
        assertEquals(3, n.depth)
        assertTrue(n.pop()); assertTrue(n.pop())
        assertEquals(Route.Movies, n.current)
        assertFalse(n.pop())
        n.goRoot(Route.Live)
        assertEquals(1, n.depth)
    }

    @Test(expected = IllegalArgumentException::class)
    fun raizExigeTelaRaiz() = NavState().goRoot(Route.Player)
}

class FormattingTest {
    @Test fun duracaoEHora() {
        assertEquals("1:05", formatDuration(65))
        assertEquals("1:01:01", formatDuration(3661))
        assertEquals("0:00", formatDuration(-5))
        assertEquals("21:30", formatClock(86_400L * 3 + 12 * 3600 + 30 * 60, 9 * 3600))
        assertEquals("21:00", formatClock(0, -3 * 3600))
        assertEquals(0.5f, progressFraction(100, 200, 150), 0.001f)
        assertEquals(0f, progressFraction(100, 100, 150), 0f)
        assertEquals(1f, progressFraction(100, 200, 500), 0f)
    }
}
