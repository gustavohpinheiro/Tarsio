// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.formatBytesMb
import io.github.gustavohpinheiro.tarsio.core.imdbRatingText
import io.github.gustavohpinheiro.tarsio.core.imdbVotesText
import io.github.gustavohpinheiro.tarsio.vm.MoviesViewModel
import io.github.gustavohpinheiro.tarsio.vm.RatingSort
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.iptv_ffi.ImdbStatus
import uniffi.iptv_ffi.ItemSort
import uniffi.iptv_ffi.ItemsPage
import uniffi.iptv_ffi.MediaKind

class ImdbFormatTest {
    @Test fun notaEVotos() {
        assertEquals("7.8", imdbRatingText(7.8))
        assertEquals("8.0", imdbRatingText(8.0))
        assertEquals("151 mil votos", imdbVotesText(151_000))
        assertEquals("1,2 mi de votos", imdbVotesText(1_200_000))
        assertEquals("1 voto", imdbVotesText(1))
        assertEquals("2M votes", imdbVotesText(2_000_000, "en"))
        assertEquals("151 mil votos", imdbVotesText(151_000, "es"))
    }

    @Test fun tamanhoDoIndice() {
        assertEquals("6,1 MB", formatBytesMb(6_400_000))
    }

    @Test fun ordemCicla() {
        assertEquals(RatingSort.RATING, RatingSort.DEFAULT.next())
        assertEquals(RatingSort.RATING_7, RatingSort.RATING.next())
        assertEquals(RatingSort.DEFAULT, RatingSort.RATING_7.next())
        assertEquals(70, RatingSort.RATING_7.min10)
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class ImdbViewModelTest : VmTest() {
    private fun movie(id: String, rating: Double? = null, pending: Boolean = false) =
        item(id, MediaKind.MOVIE, "Filme $id").copy(imdbRating = rating, imdbVotes = rating?.let { 1000u }, imdbPending = pending)

    @Test fun ordemPorNotaUsaAConsultaOrdenada() = runTest(dispatcher) {
        val c = StubCore().apply {
            live = listOf(movie("a"), movie("b"))
            sortedImpl = { _, _ -> ItemsPage(listOf(movie("b", 9.1), movie("a")), 2u, null) }
        }
        val vm = MoviesViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        assertTrue(c.calls.none { it.startsWith("sorted") })
        vm.cycleSort(); advanceUntilIdle()
        assertEquals(RatingSort.RATING, vm.state.value.ratingSort)
        assertTrue(c.calls.contains("sorted:RATING:0"))
        assertEquals(listOf("b", "a"), vm.state.value.items.map { it.id })
        vm.cycleSort(); advanceUntilIdle()
        assertTrue(c.calls.contains("sorted:${ItemSort.RATING}:70"))
        vm.cycleSort(); advanceUntilIdle()
        assertEquals(RatingSort.DEFAULT, vm.state.value.ratingSort)
    }

    @Test fun itensNaFilaSaoCasadosComOIndiceLocal() = runTest(dispatcher) {
        val c = StubCore().apply {
            live = listOf(movie("a", pending = true), movie("b", 7.0))
            matchVisibleResult = 1
        }
        val vm = MoviesViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        // só o item sem nota e na fila é enviado ao casamento imediato
        assertTrue(c.calls.contains("match:a"))
        assertEquals(1, c.calls.count { it.startsWith("match:") })
    }

    @Test fun semFilaNaoChamaOCasamento() = runTest(dispatcher) {
        val c = StubCore().apply { live = listOf(movie("a", 8.0), movie("b")) }
        val vm = MoviesViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        assertTrue(c.calls.none { it.startsWith("match:") })
    }

    @Test fun configuracoesIniciamCancelamEMostramEstimativa() = runTest(dispatcher) {
        val c = StubCore().apply {
            imdbEstimate = 770
            imdb = ImdbStatus(false, 0u, 0.0, 0u, null, false, 12u, 1_700_000_000L, true, 3u, 6_000_000uL, true, false, false, null)
        }
        val vm = SettingsViewModel(c, dispatcher)
        vm.load(); advanceUntilIdle()
        assertEquals(770, vm.ui.value.imdbEstimateMb)
        assertEquals(3u, vm.ui.value.imdb?.queue)
        vm.imdbStart(false); advanceUntilIdle()
        vm.imdbCancel(); advanceUntilIdle()
        vm.imdbSchedule(false); advanceUntilIdle()
        vm.imdbStart(true); advanceUntilIdle()
        vm.imdbSetIndexEnabled(false); advanceUntilIdle()
        vm.imdbSetAuto(false); advanceUntilIdle()
        assertEquals(
            listOf("imdbStart:false", "imdbCancel", "imdbSchedule:false", "imdbStart:true", "imdbIndex:false", "imdbAuto:false"),
            c.calls.filter { it.startsWith("imdb") },
        )
        assertNotNull(vm.ui.value.imdb)
        assertNull(vm.ui.value.imdb?.error)
    }
}
