// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.ui.screens.actorCatalogItems
import io.github.gustavohpinheiro.tarsio.ui.screens.castSaver
import io.github.gustavohpinheiro.tarsio.nav.NavState
import io.github.gustavohpinheiro.tarsio.nav.Route
import androidx.compose.runtime.saveable.SaverScope
import uniffi.iptv_ffi.CastMemberInfo
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.iptv_ffi.MediaKind

class ActorCatalogTest {
    @Test fun preservaTiposEOrdem() {
        val filme = item("42", MediaKind.MOVIE, "Filme")
        val serie = item("42", MediaKind.SERIES, "Série")
        assertEquals(listOf(filme, serie), actorCatalogItems(listOf(filme, serie, filme, serie)))
    }

    @Test fun voltarAoDetalheRestauraAtorSelecionado() {
        val nav = NavState(Route.Home)
        val origem = Route.MovieDetail("s", "1")
        nav.push(origem)
        val actor = CastMemberInfo(42uL, "Pessoa", "Papel", "/foto")
        val scope = object : SaverScope { override fun canBeSaved(value: Any) = true }
        val saved = with(castSaver) { with(scope) { save(actor) } }
        nav.push(Route.SeriesDetail("s", "2"))
        nav.pop()
        assertEquals(origem, nav.current)
        assertEquals(actor, castSaver.restore(saved!!))
    }
}
