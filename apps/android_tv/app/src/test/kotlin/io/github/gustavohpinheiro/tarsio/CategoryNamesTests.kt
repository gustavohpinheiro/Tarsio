package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.CategoryNames
import org.junit.Assert.assertEquals
import org.junit.Test

class CategoryNamesTests {
    @Test fun tiraPrefixoRepetidoESuavizaMaiusculas() {
        val out = CategoryNames.display(listOf("FILMES | DRAMA E ROMANCE", "FILMES | AÇÃO", "FILMES | 4K", "FILMES | NACIONAIS", "LANÇAMENTOS"))
        assertEquals(listOf("Drama e Romance", "Ação", "4K", "Nacionais", "Lançamentos"), out)
    }

    @Test fun naoMexeEmPrefixoRaroNemEmNomesComMinusculas() {
        val names = listOf("Esportes: Futebol", "Notícias", "Filmes HD")
        assertEquals(names, CategoryNames.display(names))
    }

    @Test fun mantemSiglas() {
        assertEquals("Canais MMA e ZETA 24H", CategoryNames.softCase("CANAIS MMA E ZETA 24H"))
    }
}
