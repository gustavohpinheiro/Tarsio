// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.nav

/** Destinos do app. As telas "raiz" mostram o menu lateral; as demais ocupam a tela toda. */
sealed interface Route {
    val isRoot: Boolean get() = false

    data object Home : Route { override val isRoot = true }
    data object Continue : Route { override val isRoot = true }
    data object Watched : Route { override val isRoot = true }
    data object Live : Route { override val isRoot = true }
    data object Guide : Route { override val isRoot = true }
    data object Movies : Route { override val isRoot = true }
    data object Series : Route { override val isRoot = true }
    data object Favorites : Route { override val isRoot = true }
    data object Search : Route { override val isRoot = true }
    data object Settings : Route { override val isRoot = true }
    data class MovieDetail(val sourceId: String, val id: String) : Route
    data class SeriesDetail(val sourceId: String, val id: String) : Route
    data object Player : Route
}

/** Pilha de navegação pura (testável): a base é sempre uma tela raiz. */
class NavState(start: Route = Route.Home) {
    private val stack = ArrayDeque<Route>().apply { addLast(start) }

    val current: Route get() = stack.last()
    val depth: Int get() = stack.size

    /** Vai para uma tela raiz, descartando o que estava empilhado. */
    fun goRoot(route: Route) {
        require(route.isRoot) { "$route não é uma tela raiz" }
        stack.clear()
        stack.addLast(route)
    }

    fun push(route: Route) {
        if (stack.last() != route) stack.addLast(route)
    }

    /** Volta uma tela. Devolve `false` se já está na base (o chamador decide sair do app). */
    fun pop(): Boolean {
        if (stack.size <= 1) return false
        stack.removeLast()
        return true
    }
}
