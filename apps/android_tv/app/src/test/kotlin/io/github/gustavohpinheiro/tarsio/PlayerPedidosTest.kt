// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.player.PercentThrottle
import io.github.gustavohpinheiro.tarsio.player.bufferPercent
import io.github.gustavohpinheiro.tarsio.vm.EpisodeStep
import io.github.gustavohpinheiro.tarsio.vm.orderedEpisodes
import io.github.gustavohpinheiro.tarsio.vm.stepEpisode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import io.github.gustavohpinheiro.tarsio.vm.EpisodeNote
import io.github.gustavohpinheiro.tarsio.vm.PlayerViewModel
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.SeasonInfo
import uniffi.iptv_ffi.SeriesDetails

class PlayerPedidosTest {
    @Test fun temporadasEmOrdemEPassoAtravessaTemporada() {
        val fila = orderedEpisodes(listOf(2 to listOf("b1", "b2"), 1 to listOf("a1", "a2")))
        assertEquals(listOf("a1", "a2", "b1", "b2"), fila)
        assertEquals(EpisodeStep.To(2), stepEpisode(fila.size, fila.indexOf("a2"), 1))
        assertEquals(EpisodeStep.To(1), stepEpisode(fila.size, fila.indexOf("b1"), -1))
    }

    @Test fun bordasNaoDaoAVolta() {
        assertEquals(EpisodeStep.Last, stepEpisode(4, 3, 1))
        assertEquals(EpisodeStep.First, stepEpisode(4, 0, -1))
    }

    @Test fun porcentagemEstimadaPeloAlvo() {
        assertEquals(50, bufferPercent(1_500, 3_000))
        assertEquals(100, bufferPercent(9_000, 3_000))
        assertEquals(0, bufferPercent(-5, 3_000))
        assertEquals(0, bufferPercent(1, 0))
    }

    @Test fun limiteDeFrequenciaDaPorcentagem() {
        val t = PercentThrottle(500)
        assertEquals(10, t.next(10, 0))
        assertEquals(10, t.next(20, 100))
        assertEquals(20, t.next(20, 600))
        assertEquals(100, t.next(100, 650))
        assertNull(t.next(null, 700))
        assertEquals(5, t.next(5, 701))
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class PlayerSerieTest : VmTest() {
    private fun ep(id: String, season: UInt) = item(id, MediaKind.EPISODE, id).copy(parentId = "ser", season = season, episode = 1u)
    private val e1 = ep("e1", 1u)
    private val e2 = ep("e2", 1u)
    private val e3 = ep("e3", 2u)

    private fun rig(lista: Boolean = true): Pair<StubCore, PlayerViewModel> {
        val core = StubCore().apply {
            seriesInfoImpl = { _, _ -> if (lista) SeriesDetails(item("ser", MediaKind.SERIES), listOf(SeasonInfo(2u, listOf(e3)), SeasonInfo(1u, listOf(e1, e2)))) else null }
        }
        return core to PlayerViewModel(core, FakePlayer(), dispatcher) { 0L }
    }

    @Test fun episodioSolto_buscaListaAntesDeTocar() = runTest(dispatcher) {
        val (_, vm) = rig()
        vm.open(e1)
        advanceUntilIdle()
        assertEquals(3, vm.state.value.queueSize)
        assertEquals("e1", vm.state.value.item?.id)
    }

    @Test fun episodioSolto_semListaAbreSozinhoEAvisa() = runTest(dispatcher) {
        val (_, vm) = rig(lista = false)
        vm.open(e1)
        advanceUntilIdle()
        assertEquals(1, vm.state.value.queueSize)
        vm.stepSeries(true)
        assertEquals(EpisodeNote.Unavailable, vm.state.value.episodeNote)
    }

    @Test fun toquesRapidosViramUmSoEpisodioEBordaAvisa() = runTest(dispatcher) {
        val (_, vm) = rig()
        vm.open(e1); advanceUntilIdle()
        vm.stepSeries(true); vm.stepSeries(true)
        advanceTimeBy(100)
        assertEquals("e1", vm.state.value.item?.id)
        advanceUntilIdle()
        assertEquals("e3", vm.state.value.item?.id)
        vm.stepSeries(true)
        assertEquals(EpisodeNote.Last, vm.state.value.episodeNote)
        assertEquals("e3", vm.state.value.item?.id)
    }
}
