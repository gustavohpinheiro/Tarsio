package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.ui.screens.actorCatalogItems
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.iptv_ffi.MediaKind

class ActorCatalogTest {
    @Test fun preservaTiposEOrdem() {
        val filme = item("42", MediaKind.MOVIE, "Filme")
        val serie = item("42", MediaKind.SERIES, "Série")
        assertEquals(listOf(filme, serie), actorCatalogItems(listOf(filme, serie, filme, serie)))
    }
}
