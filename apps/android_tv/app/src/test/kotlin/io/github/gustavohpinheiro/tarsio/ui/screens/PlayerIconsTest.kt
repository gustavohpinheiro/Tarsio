package io.github.gustavohpinheiro.tarsio.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Test

class PlayerIconsTest {
    @Test fun controlsHaveDistinctDrawings() {
        assertEquals(PlayerIcons.all.size, PlayerIcons.all.toSet().size)
    }
}
