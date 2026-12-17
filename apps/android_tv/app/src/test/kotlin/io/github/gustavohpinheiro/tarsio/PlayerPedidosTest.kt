package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.player.PercentThrottle
import io.github.gustavohpinheiro.tarsio.player.bufferPercent
import io.github.gustavohpinheiro.tarsio.vm.EpisodeStep
import io.github.gustavohpinheiro.tarsio.vm.orderedEpisodes
import io.github.gustavohpinheiro.tarsio.vm.stepEpisode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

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
