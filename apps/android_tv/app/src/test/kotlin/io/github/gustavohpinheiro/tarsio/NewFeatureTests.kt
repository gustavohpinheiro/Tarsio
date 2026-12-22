// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.CoreError
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceType
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.parseRecents
import io.github.gustavohpinheiro.tarsio.core.pushRecent
import io.github.gustavohpinheiro.tarsio.core.splitItemKey
import io.github.gustavohpinheiro.tarsio.core.sourceFailureResource
import io.github.gustavohpinheiro.tarsio.net.CachingDns
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import io.github.gustavohpinheiro.tarsio.net.DnsFactory
import io.github.gustavohpinheiro.tarsio.net.DnsPacket
import io.github.gustavohpinheiro.tarsio.net.FallbackDns
import io.github.gustavohpinheiro.tarsio.net.SwitchableDns
import io.github.gustavohpinheiro.tarsio.net.UdpDns
import io.github.gustavohpinheiro.tarsio.player.PlayerFault
import io.github.gustavohpinheiro.tarsio.player.PlayerFaults
import io.github.gustavohpinheiro.tarsio.player.classifyMedia3Error
import io.github.gustavohpinheiro.tarsio.player.messageRes
import androidx.media3.common.PlaybackException
import androidx.media3.datasource.HttpDataSource
import io.github.gustavohpinheiro.tarsio.vm.ContinueViewModel
import io.github.gustavohpinheiro.tarsio.vm.HomeViewModel
import io.github.gustavohpinheiro.tarsio.vm.LiveViewModel
import io.github.gustavohpinheiro.tarsio.vm.MoviesViewModel
import io.github.gustavohpinheiro.tarsio.vm.PlayerViewModel
import io.github.gustavohpinheiro.tarsio.vm.ResumeChoice
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import okhttp3.Dns
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.MediaKind

// ----------------------------------------------------------------------------- DNS

class SourceFailureResourceTest {
    @Test fun atualizacaoTraduzCodigosDoNucleo() {
        val expected = mapOf("dns" to R.string.fault_dns, "timeout" to R.string.fault_timeout,
            "network" to R.string.fault_network, "auth" to R.string.source_access_denied,
            "forbidden" to R.string.source_access_denied, "removed" to R.string.source_removed,
            "provider_down" to R.string.source_provider_down, "rate_limited" to R.string.fault_rate_limited,
            "playlist_invalid" to R.string.fault_playlist_invalid, "server_closed" to R.string.fault_server_closed, "unknown" to R.string.err_generic)
        expected.forEach { (code, resource) -> assertEquals(resource, sourceFailureResource(code)) }
        assertNull(sourceFailureResource(null))
        assertNull(sourceFailureResource("desconhecido"))
    }

    @Test fun eventoDaAtualizacaoMantemCodigoEstruturado() {
        val event = uniffi.iptv_ffi.EngineEvent.SourceRefreshFailed("fonte", "mensagem segura", "timeout")
        assertEquals("timeout", event.code)
        assertEquals(R.string.fault_timeout, sourceFailureResource(event.code))
    }
}

private fun dnsOf(f: (String) -> List<InetAddress>) = object : Dns {
    override fun lookup(hostname: String) = f(hostname)
}

class DnsTests {
    private fun response(query: ByteArray, ip: ByteArray): ByteArray {
        val r = query.copyOf(query.size + 16)
        r[2] = 0x81.toByte(); r[3] = 0x80.toByte(); r[7] = 1
        val rr = byteArrayOf(0xC0.toByte(), 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, ip[0], ip[1], ip[2], ip[3])
        rr.copyInto(r, query.size)
        return r
    }

    @Test fun consultaEResposta() {
        val q = DnsPacket.buildQuery(0xBEEF, "tv.exemplo.com")
        assertEquals(0xBE, q[0].toInt() and 0xFF)
        assertEquals(2, q[12].toInt()) // comprimento do rótulo "tv"
        val addrs = DnsPacket.parseResponse(response(q, byteArrayOf(192.toByte(), 0, 2, 33)), 0xBEEF)
        assertEquals("192.0.2.33", addrs.single().hostAddress)
        // id errado, rcode de erro e pacote truncado são recusados
        try { DnsPacket.parseResponse(response(q, byteArrayOf(1, 2, 3, 4)), 1); fail() } catch (_: UnknownHostException) {}
        val nx = response(q, byteArrayOf(1, 2, 3, 4)).also { it[3] = 0x83.toByte() }
        try { DnsPacket.parseResponse(nx, 0xBEEF); fail() } catch (_: UnknownHostException) {}
        try { DnsPacket.parseResponse(q.copyOf(8), 0xBEEF); fail() } catch (_: UnknownHostException) {}
        try { DnsPacket.buildQuery(1, "a..b"); fail() } catch (_: IllegalArgumentException) {}
    }

    @Test fun resolvedorUdpContraServidorLocal() {
        val server = DatagramSocket(0, InetAddress.getByName("127.0.0.1"))
        val t = Thread {
            val buf = ByteArray(512)
            val p = DatagramPacket(buf, buf.size)
            server.receive(p)
            val resp = response(buf.copyOf(p.length), byteArrayOf(203.toByte(), 0, 113, 9))
            server.send(DatagramPacket(resp, resp.size, p.socketAddress))
        }.also { it.start() }
        val dns = UdpDns(InetSocketAddress("127.0.0.1", server.localPort), timeoutMs = 1500)
        assertEquals("203.0.113.9", dns.lookup("provedor.exemplo").single().hostAddress)
        t.join(2000); server.close()
    }

    @Test fun udpSemRespostaFalhaComUnknownHost() {
        val silent = DatagramSocket(0, InetAddress.getByName("127.0.0.1"))
        try {
            UdpDns(InetSocketAddress("127.0.0.1", silent.localPort), timeoutMs = 150).lookup("x.exemplo")
            fail()
        } catch (_: UnknownHostException) {
        } finally { silent.close() }
    }

    @Test fun fabricaInterpretaOResolvedorPersonalizado() {
        assertTrue(DnsFactory.custom("9.9.9.9") is UdpDns)
        assertTrue(DnsFactory.custom("9.9.9.9:5353") is UdpDns)
        assertNull(DnsFactory.custom("999.1.1.1"))
        assertNull(DnsFactory.custom("nao-e-ip"))
        assertNull(DnsFactory.custom("1.1.1.1:99999"))
        assertNotNull(DnsFactory.custom("https://dns.exemplo/dns-query")) // DoH
        assertSame(Dns.SYSTEM, DnsFactory.create(DnsChoice("system")))
        assertSame(Dns.SYSTEM, DnsFactory.create(DnsChoice("custom", "lixo")))
        assertTrue(DnsFactory.create(DnsChoice("google")) is CachingDns)
        assertTrue(DnsFactory.create(DnsChoice("cloudflare")) is CachingDns)
    }

    private fun assertSame(a: Any, b: Any) = assertTrue(a === b)

    @Test fun fallbackCaiParaOSistemaEOCacheEvitaConsultas() {
        var primaryCalls = 0
        val bad = dnsOf { primaryCalls++; throw UnknownHostException("inacessivel") }
        val ok = dnsOf { listOf(InetAddress.getByAddress(byteArrayOf(10, 0, 0, 1))) }
        assertEquals("10.0.0.1", FallbackDns(bad, ok).lookup("a").single().hostAddress)
        assertEquals(1, primaryCalls)

        var n = 0
        var now = 0L
        val counting = dnsOf { n++; listOf(InetAddress.getByAddress(byteArrayOf(10, 0, 0, 2))) }
        val cache = CachingDns(counting, ttlMs = 1000, now = { now })
        cache.lookup("Host"); cache.lookup("host")
        assertEquals(1, n)
        now = 2000
        cache.lookup("host")
        assertEquals(2, n)
    }

    @Test fun dnsTrocavelValeNaHora() {
        val sw = SwitchableDns()
        val a = dnsOf { listOf(InetAddress.getByAddress(byteArrayOf(1, 1, 1, 1))) }
        sw.delegate = a
        assertEquals("1.1.1.1", sw.lookup("x").single().hostAddress)
    }
}

// ------------------------------------------------------------------ falhas do player

class PlayerFaultTest {
    @Test fun excecoesMedia3ReaisSaoMapeadas() {
        // O DataSpec não é lido pelo classificador; a reflexão evita exigir Uri do Android na JVM.
        val httpCtor = HttpDataSource.InvalidResponseCodeException::class.java.constructors.single()
        for (code in listOf(401, 403, 404, 429, 500, 503)) {
            val http = httpCtor.newInstance(code, null, null, emptyMap<String, List<String>>(), null, byteArrayOf()) as Throwable
            val error = PlaybackException("falha", http, PlayerFaults.BAD_HTTP_STATUS)
            assertEquals(PlayerFault.Http(code), classifyMedia3Error(error))
        }
        val httpTimeout = HttpDataSource.HttpDataSourceException::class.java.getConstructor(
            java.io.IOException::class.java, androidx.media3.datasource.DataSpec::class.java, Int::class.javaPrimitiveType, Int::class.javaPrimitiveType,
        ).newInstance(SocketTimeoutException(), null, PlayerFaults.NETWORK_CONNECTION_FAILED, HttpDataSource.HttpDataSourceException.TYPE_READ) as Throwable
        val error = PlaybackException("falha", httpTimeout, PlayerFaults.NETWORK_CONNECTION_FAILED)
        assertEquals(PlayerFault.Timeout, classifyMedia3Error(error))
    }

    @Test fun codigosHttpERetentabilidadeNaReproducao() {
        for ((code, retry) in listOf(401 to false, 403 to false, 404 to false, 429 to true, 500 to true, 503 to true)) {
            val fault = PlayerFaults.classify(PlayerFaults.BAD_HTTP_STATUS, code, emptyList())
            assertEquals(PlayerFault.Http(code), fault)
            assertEquals(retry, fault.retryable)
        }
        assertEquals(PlayerFault.Http(404), PlayerFaults.classify(PlayerFaults.FILE_NOT_FOUND, null, emptyList()))
        assertEquals(PlayerFault.Timeout, PlayerFaults.classify(PlayerFaults.NETWORK_CONNECTION_FAILED, null, listOf(SocketTimeoutException("segredo"))))
        assertEquals(PlayerFault.Network, PlayerFaults.classify(PlayerFaults.NETWORK_CONNECTION_FAILED, null, listOf(java.net.ConnectException())))
    }

    @Test fun classificaCausas() {
        val dns = PlayerFaults.classify(2001, null, listOf(RuntimeException(), UnknownHostException("x")))
        assertEquals(PlayerFault.Dns, dns)
        assertEquals(PlayerFault.Http(404), PlayerFaults.classify(2004, 404, emptyList()))
        assertEquals(PlayerFault.Timeout, PlayerFaults.classify(2002, null, emptyList()))
        assertEquals(PlayerFault.Timeout, PlayerFaults.classify(2001, null, listOf(SocketTimeoutException())))
        assertEquals(PlayerFault.Network, PlayerFaults.classify(2001, null, emptyList()))
        assertEquals(PlayerFault.Codec, PlayerFaults.classify(4001, null, emptyList()))
        assertEquals(PlayerFault.Codec, PlayerFaults.classify(4005, null, emptyList()))
        assertEquals(PlayerFault.Codec, PlayerFaults.classify(3003, null, emptyList()))
        assertEquals(PlayerFault.Other, PlayerFaults.classify(1000, null, emptyList()))
    }

    @Test fun soFalhaDeRedeEDeServidorTentaDeNovo() {
        assertTrue(PlayerFault.Network.retryable)
        assertTrue(PlayerFault.Timeout.retryable)
        assertTrue(PlayerFault.Http(503).retryable)
        assertTrue(PlayerFault.Http(429).retryable)
        assertFalse(PlayerFault.Http(404).retryable)
        assertFalse(PlayerFault.Http(403).retryable)
        assertFalse(PlayerFault.Dns.retryable)
        assertFalse(PlayerFault.Codec.retryable)
    }

    @Test fun mensagensAmigaveis() {
        assertEquals(R.string.fault_dns, PlayerFault.Dns.messageRes())
        assertEquals(R.string.fault_http_auth, PlayerFault.Http(401).messageRes())
        assertEquals(R.string.fault_http_4xx, PlayerFault.Http(404).messageRes())
        assertEquals(R.string.fault_http_5xx, PlayerFault.Http(502).messageRes())
        assertEquals(R.string.fault_codec, PlayerFault.Codec.messageRes())
    }


}

class RecentsTest {
    @Test fun recentesSemRepetirELimitados() {
        var s: String? = null
        for (i in 1..5) s = pushRecent(s, "s|c$i", max = 3)
        assertEquals(listOf("s" to "c5", "s" to "c4", "s" to "c3"), parseRecents(s))
        s = pushRecent(s, "s|c3", max = 3)
        assertEquals(listOf("s" to "c3", "s" to "c5", "s" to "c4"), parseRecents(s))
        assertNull(splitItemKey("sem-barra"))
        assertEquals(listOf<Pair<String, String>>(), parseRecents(null))
    }
}

// ------------------------------------------------------------- busca em categorias

@OptIn(ExperimentalCoroutinesApi::class)
class CatalogSearchTest : VmTest() {
    private fun core() = StubCore().apply {
        live = (1..10).map { item("c$it", number = it.toUInt()).copy(categoryId = if (it % 2 == 0) "par" else "impar") }
        categories = listOf(CategoryInfo("par", "Pares", false, false), CategoryInfo("impar", "Ímpares", false, false))
        searchInImpl = { _, cat, q -> live.filter { it.title.contains(q) && (cat == null || it.categoryId == cat) } }
    }

    @Test fun buscaFicaNaCategoriaSelecionadaComDebounce() = runTest(dispatcher) {
        val c = core()
        val vm = LiveViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        vm.selectCategory("par"); advanceUntilIdle()
        vm.setQuery("Canal c"); vm.setQuery("Canal c2")
        advanceTimeBy(100)
        assertTrue(c.calls.none { it.startsWith("searchIn") }) // ainda no atraso
        advanceUntilIdle()
        assertEquals(listOf("searchIn:LIVE:par:Canal c2"), c.calls.filter { it.startsWith("searchIn") })
        assertEquals(listOf("c2"), vm.state.value.items.map { it.id })
        assertTrue(vm.state.value.searching)
    }

    @Test fun todasAsCategoriasIgnoraAFiltragem() = runTest(dispatcher) {
        val c = core()
        val vm = MoviesViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        vm.selectCategory("par"); advanceUntilIdle()
        vm.setQuery("Canal"); advanceUntilIdle()
        assertEquals(5, vm.state.value.items.size) // só os pares
        vm.toggleSearchAll(); advanceUntilIdle()
        assertTrue(vm.state.value.searchAll)
        assertEquals(10, vm.state.value.items.size)
        assertTrue(c.calls.contains("searchIn:MOVIE:null:Canal"))
    }

    @Test fun limparABuscaVoltaALista() = runTest(dispatcher) {
        val c = core()
        val vm = LiveViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        vm.setQuery("c3"); advanceUntilIdle()
        assertEquals(1, vm.state.value.items.size)
        vm.setQuery(""); advanceUntilIdle()
        assertFalse(vm.state.value.searching)
        assertEquals(10, vm.state.value.items.size)
        vm.loadMore(); advanceUntilIdle() // nada a carregar
    }

    @Test fun buscaSemResultadoFicaVazia() = runTest(dispatcher) {
        val vm = LiveViewModel(core(), dispatcher)
        vm.start(); advanceUntilIdle()
        vm.setQuery("zzz"); advanceUntilIdle()
        assertTrue(vm.state.value.items.isEmpty() && vm.state.value.loaded)
    }

    @Test fun modoLevePedePaginasMenores() = runTest(dispatcher) {
        val c = object : StubCore() {
            override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(lightMode = true))
        }
        c.live = (1..100).map { item("c$it") }
        val vm = LiveViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        assertEquals(30, vm.state.value.items.size)
        assertEquals("o30", vm.state.value.nextCursor) // a próxima página parte do cursor
    }
}

// ----------------------------------------------------- player: retomar e reconectar

@OptIn(ExperimentalCoroutinesApi::class)
class PlayerResumeTest : VmTest() {
    private class Rig(val core: StubCore, val port: FakePlayer, val vm: PlayerViewModel)

    private fun rig(): Rig {
        val core = StubCore().apply { live = (1..3).map { item("c$it", number = it.toUInt()) } }
        val port = FakePlayer()
        var t = 0L
        return Rig(core, port, PlayerViewModel(core, port, dispatcher) { t += 100; t })
    }

    private val movie = item("m1", MediaKind.MOVIE)

    @Test fun perguntaEContinuaDeOndeParou() = runTest(dispatcher) {
        val r = rig(); r.core.resumeSecs = 754
        r.vm.open(movie); advanceUntilIdle()
        assertNotNull(r.vm.state.value.resumePrompt)
        assertTrue(r.port.played.isEmpty())
        r.vm.chooseResume(fromStart = false)
        assertEquals(754L, r.port.played.single().resumeSecs)
        assertNull(r.vm.state.value.resumePrompt)
    }

    @Test fun escolherDoInicioZeraAPosicao() = runTest(dispatcher) {
        val r = rig(); r.core.resumeSecs = 754
        r.vm.open(movie); advanceUntilIdle()
        r.vm.chooseResume(fromStart = true)
        assertEquals(0L, r.port.played.single().resumeSecs)
    }

    @Test fun retomarDiretoEPoucoProgressoNaoPerguntam() = runTest(dispatcher) {
        val r = rig(); r.core.resumeSecs = 300
        r.vm.open(movie, resume = ResumeChoice.Resume); advanceUntilIdle()
        assertEquals(300L, r.port.played.last().resumeSecs)
        assertNull(r.vm.state.value.resumePrompt)
        r.vm.open(movie, resume = ResumeChoice.Restart); advanceUntilIdle()
        assertEquals(0L, r.port.played.last().resumeSecs)
        r.core.resumeSecs = 5
        r.vm.open(movie); advanceUntilIdle()
        assertNull(r.vm.state.value.resumePrompt) // menos de 10 s: toca direto
        assertEquals(3, r.port.played.size)
    }

    @Test fun progressoNaoEGravadoEnquantoOAvisoEstaAberto() = runTest(dispatcher) {
        val r = rig(); r.core.resumeSecs = 600
        r.port.position = 3_000
        r.vm.open(movie); advanceUntilIdle()
        r.vm.saveProgress(); advanceUntilIdle()
        assertTrue(r.core.calls.none { it.startsWith("progress:m1") })
    }

    @Test fun reconectaTresVezesComEsperaERetomaDaUltimaPosicao() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(movie); advanceUntilIdle()
        r.port.position = 95_000; r.port.duration = 600_000
        r.vm.onFault(PlayerFault.Network)
        advanceUntilIdle()
        // a posição foi gravada ao falhar e o aviso "Reconectando…" apareceu
        assertTrue(r.core.calls.contains("progress:m1:95"))
        assertEquals(2, r.port.played.size)
        assertEquals(95L, r.port.played.last().resumeSecs)

        r.vm.onFault(PlayerFault.Timeout); advanceUntilIdle()
        r.vm.onFault(PlayerFault.Http(503)); advanceUntilIdle()
        assertEquals(4, r.port.played.size)
        assertEquals(3, r.vm.state.value.reconnecting)
        // quarta falha seguida: desiste e mostra a mensagem
        r.vm.onFault(PlayerFault.Network); advanceUntilIdle()
        assertEquals(PlayerFault.Network, r.vm.state.value.fault)
        assertEquals(0, r.vm.state.value.reconnecting)
        assertEquals(4, r.port.played.size)
    }

    @Test fun esperaAntesDeCadaTentativa() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(movie); advanceUntilIdle()
        r.vm.onFault(PlayerFault.Network)
        assertEquals(1, r.vm.state.value.reconnecting)
        assertEquals(3, r.vm.state.value.reconnectMax)
        advanceTimeBy(900); runCurrent()
        assertEquals(1, r.port.played.size)
        advanceTimeBy(200); runCurrent()
        assertEquals(2, r.port.played.size)
        r.vm.onFault(PlayerFault.Network)
        advanceTimeBy(2_900); runCurrent()
        assertEquals(2, r.port.played.size) // segunda espera é de 3 s
        advanceTimeBy(200); runCurrent()
        assertEquals(3, r.port.played.size)
    }

    @Test fun falhaDeDnsOuCodecNaoReconecta() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(movie); advanceUntilIdle()
        r.vm.onFault(PlayerFault.Dns); advanceUntilIdle()
        assertEquals(PlayerFault.Dns, r.vm.state.value.fault)
        assertEquals(1, r.port.played.size)
        r.vm.retry(); advanceUntilIdle()
        assertEquals(2, r.port.played.size)
        assertNull(r.vm.state.value.fault)
        r.vm.onFault(PlayerFault.Codec)
        assertEquals(PlayerFault.Codec, r.vm.state.value.fault)
    }

    @Test fun aoVivoReconectaSemPosicao() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(r.core.live[0], r.core.live); advanceUntilIdle()
        r.port.position = 50_000
        r.vm.onFault(PlayerFault.Network); advanceUntilIdle()
        assertEquals(0L, r.port.played.last().resumeSecs)
        assertTrue(r.core.calls.none { it.startsWith("progress:c1") })
    }

    @Test fun ofereceProximoEpisodioNoPontoDoNucleo() = runTest(dispatcher) {
        val r = rig()
        val eps = (1..3).map { item("e$it", MediaKind.EPISODE) }
        r.vm.open(eps[0], eps); advanceUntilIdle()
        r.port.position = 300_000; r.port.duration = 600_000
        r.vm.saveProgress(); advanceUntilIdle()
        assertNull(r.vm.state.value.nextEpisode)
        r.port.position = 580_000
        r.vm.tick(); advanceUntilIdle()
        assertEquals("e2", r.vm.state.value.nextEpisode?.id)
        r.vm.playNextEpisode(); advanceUntilIdle()
        assertEquals("http://x/e2", r.port.played.last().url)
        assertNull(r.vm.state.value.nextEpisode)
    }

    @Test fun proximoEpisodioPulaOsAssistidos() = runTest(dispatcher) {
        val r = rig(); r.core.watched += "e2"
        val eps = (1..3).map { item("e$it", MediaKind.EPISODE) }
        r.vm.open(eps[0], eps); advanceUntilIdle()
        r.vm.onEnded(); advanceUntilIdle()
        assertEquals("http://x/e3", r.port.played.last().url)
    }

    @Test fun terminarMarcaComoConcluidoGravandoADuracao() = runTest(dispatcher) {
        val r = rig()
        val eps = (1..2).map { item("e$it", MediaKind.EPISODE) }
        r.vm.open(eps[0], eps); advanceUntilIdle()
        r.port.position = 599_000; r.port.duration = 600_000
        r.vm.onEnded(); advanceUntilIdle()
        assertTrue(r.core.calls.contains("progress:e1:600"))
    }

    @Test fun pausarEFecharGravamAPosicao() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(movie); advanceUntilIdle()
        r.port.position = 42_000; r.port.duration = 600_000
        r.vm.togglePause(); advanceUntilIdle()
        assertEquals(1, r.core.calls.count { it == "progress:m1:42" })
        r.port.position = 60_000
        r.vm.close()
        assertTrue(r.core.calls.contains("progress:m1:60")) // fechar grava na hora (sem esperar)
        assertTrue(r.port.stopped)
    }

    @Test fun lembraUltimoCanalECanaisRecentes() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(r.core.live[0], r.core.live); advanceUntilIdle()
        r.vm.next(); advanceUntilIdle()
        assertEquals("s1|c2", r.core.prefs[PrefKeys.LAST_LIVE])
        assertEquals(listOf("s1" to "c2", "s1" to "c1"), parseRecents(r.core.prefs[PrefKeys.RECENT_LIVE]))
    }

    @Test fun clicarNaBarraVaiParaAPosicao() = runTest(dispatcher) {
        val r = rig()
        r.vm.open(movie); advanceUntilIdle()
        r.vm.seekTo(123_000)
        assertEquals(123_000L, r.port.seekedTo)
    }
}

// ------------------------------------------------- início, continuar e configurações

@OptIn(ExperimentalCoroutinesApi::class)
class HomeContinueSettingsTest : VmTest() {
    @Test fun homeTemDestaqueCanaisRecentesEUltimoCanal() = runTest(dispatcher) {
        val c = StubCore().apply {
            live = (1..3).map { item("c$it") }
            continueItems = listOf(item("m1", MediaKind.MOVIE).copy(progressSecs = 100, durationSecs = 1000))
            prefs[PrefKeys.RECENT_LIVE] = "s1|c3\ns1|c1"
            prefs[PrefKeys.LAST_LIVE] = "s1|c3"
        }
        val vm = HomeViewModel(c, dispatcher)
        vm.refresh(); advanceUntilIdle()
        val s = vm.state.value
        assertEquals("m1", s.hero?.id)
        assertEquals(listOf("c3", "c1"), s.recentLive.map { it.id })
        assertEquals("c3", s.lastLive?.id)
        assertTrue(s.loaded)
    }

    @Test fun continuarListaERemove() = runTest(dispatcher) {
        val c = StubCore().apply {
            continueItems = listOf(item("m1", MediaKind.MOVIE), item("e1", MediaKind.EPISODE))
        }
        val vm = ContinueViewModel(c, dispatcher)
        vm.refresh(); advanceUntilIdle()
        assertEquals(2, vm.state.value.items.size)
        vm.remove(vm.state.value.items[0]); advanceUntilIdle()
        assertEquals(listOf("e1"), vm.state.value.items.map { it.id })
        assertTrue(c.calls.contains("clear:m1"))
    }

    @Test fun dnsEServidorAlternativoSaoGravadosEFonteAtualizada() = runTest(dispatcher) {
        val c = StubCore()
        val vm = SettingsViewModel(c, dispatcher)
        vm.setDns(DnsChoice("google"), "ok"); advanceUntilIdle()
        assertEquals("google", c.dnsChoice.mode)
        assertEquals("google", vm.ui.value.dns.mode)
        vm.addM3u("n", "http://x/l.m3u", null, "ok", altServer = "10.0.0.5:8080"); advanceUntilIdle()
        assertEquals("10.0.0.5:8080", c.alt["id"])
        vm.updateSource("id", "n", "http://x/l.m3u", null, null, null, "ok", altServer = ""); advanceUntilIdle()
        assertNull(c.alt["id"]) // vazio remove
    }

    @Test fun editarFontePassaOIntervaloEPedeAEdicaoPeloAviso() = runTest(dispatcher) {
        val c = StubCore()
        val vm = SettingsViewModel(c, dispatcher)
        vm.updateSource("id", "n", "http://x/l.m3u", null, null, null, "ok", altServer = "", refreshHours = 24u); advanceUntilIdle()
        assertTrue(c.calls.contains("updateSource:id:24"))
        assertNull(vm.pendingEdit.value)
        vm.requestEdit("id")
        assertEquals("id", vm.pendingEdit.value)
        vm.clearPendingEdit()
        assertNull(vm.pendingEdit.value)
    }

    @Test fun avisoDeServidorAlternativoUmaVezPorFonteAteUmSucesso() {
        val gate = io.github.gustavohpinheiro.tarsio.vm.AltOfferGate()
        assertTrue(gate.failed("a", enabled = true, busy = false, code = "timeout"))
        assertFalse(gate.failed("a", enabled = true, busy = false, code = "timeout"))
        assertTrue(gate.failed("b", enabled = true, busy = false, code = "dns"))
        gate.ok("a") // atualizou (inclusive por servidor alternativo que funciona): nunca avisa
        assertTrue(gate.failed("a", enabled = true, busy = false, code = "forbidden"))
        gate.forget("a") // fonte removida
        assertTrue(gate.failed("a", enabled = true, busy = false, code = "network"))
        assertFalse(gate.failed("c", enabled = false, busy = false, code = "timeout")) // lista desligada
        assertFalse(gate.failed("c", enabled = true, busy = true, code = "timeout")) // player/diálogo: adia sem gastar
        assertTrue(gate.failed("c", enabled = true, busy = false, code = "timeout"))
    }

    @Test fun avisoSoParaFalhaDeAlcanceEComInternet() {
        val g = io.github.gustavohpinheiro.tarsio.vm.AltOfferGate()
        for (code in listOf("dns", "timeout", "network", "forbidden", "provider_down", "server_closed")) assertTrue(code, io.github.gustavohpinheiro.tarsio.vm.isReachabilityFailure(code))
        for (code in listOf("auth", "account_expired", "playlist_invalid", "offline", "unknown", "rate_limited", "removed", null)) {
            assertFalse("$code", io.github.gustavohpinheiro.tarsio.vm.isReachabilityFailure(code))
            assertFalse("$code", g.failed("x", enabled = true, busy = false, code = code))
        }
        assertFalse(g.failed("a", enabled = true, busy = false, code = "timeout", online = false)) // sem internet
        assertTrue(g.failed("a", enabled = true, busy = false, code = "timeout", online = true))
    }

    @Test fun urlMascaraSegredosEMantemAGuardadaSeNaoMudou() {
        val get = "http://l.invalid/get.php?username=ana&password=SEGREDO&type=m3u"
        assertEquals("http://l.invalid/get.php?username=ana&password=***&type=m3u", io.github.gustavohpinheiro.tarsio.vm.maskUrl(get))
        assertEquals("http://ana:***@l.invalid/a.m3u", io.github.gustavohpinheiro.tarsio.vm.maskUrl("http://ana:SEGREDO@l.invalid/a.m3u"))
        assertEquals("http://l.invalid:80/live/ana/***/12.ts", io.github.gustavohpinheiro.tarsio.vm.maskUrl("http://l.invalid:80/live/ana/SEGREDO/12.ts"))
        assertEquals("http://l.invalid/a.m3u", io.github.gustavohpinheiro.tarsio.vm.maskUrl("http://l.invalid/a.m3u"))
        assertEquals(get, io.github.gustavohpinheiro.tarsio.vm.resolveEditedUrl(get, io.github.gustavohpinheiro.tarsio.vm.maskUrl(get)))
        assertNull(io.github.gustavohpinheiro.tarsio.vm.resolveEditedUrl(get, "http://outro.invalid/get.php?password=***"))
        assertEquals("http://outro.invalid/x?password=NOVA", io.github.gustavohpinheiro.tarsio.vm.resolveEditedUrl(get, "http://outro.invalid/x?password=NOVA"))
    }

    @Test fun trocarUsuarioExigeSenhaMasTrocarSoOHostMantem() = runTest(dispatcher) {
        assertTrue(io.github.gustavohpinheiro.tarsio.vm.passwordRequired("ana", "bia", null))
        assertFalse(io.github.gustavohpinheiro.tarsio.vm.passwordRequired("ana", "bia", "nova"))
        assertFalse(io.github.gustavohpinheiro.tarsio.vm.passwordRequired("ana", "ana", null))
        val c = StubCore()
        c.state.value = snapshot().copy(sources = listOf(SourceInfo("s", "Painel", SourceType.XTREAM, "https://p.invalid", "ana", null, null, false, null, null)))
        val vm = SettingsViewModel(c, dispatcher)
        vm.updateSource("s", "Painel", "https://p.invalid", "bia", null, null, "ok"); advanceUntilIdle()
        assertEquals(CoreError.SOURCE_PASSWORD_NEEDED, vm.ui.value.message)
        assertFalse(c.calls.any { it.startsWith("updateSource:") })
        vm.updateSource("s", "Painel", "https://novo-dns.invalid", "ana", null, null, "ok"); advanceUntilIdle() // só o host
        assertTrue(c.calls.any { it.startsWith("updateSource:s") })
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class WatchedViewModelTest : VmTest() {
    @Test fun marcarDesmarcarEContagemDeSerie() = runTest(dispatcher) {
        val c = StubCore()
        val vm = io.github.gustavohpinheiro.tarsio.vm.WatchedViewModel(c, dispatcher)
        val m = item("m1", MediaKind.MOVIE)
        vm.toggle(m); advanceUntilIdle()
        assertTrue(vm.state.value.isWatched(m))
        assertTrue(c.calls.contains("watched:m1:true"))
        vm.toggle(m); advanceUntilIdle()
        assertFalse(vm.state.value.isWatched(m))
        assertTrue(c.calls.contains("watched:m1:false"))
        val s = io.github.gustavohpinheiro.tarsio.vm.WatchedState(series = mapOf("s9" to (2 to 2)))
        assertTrue(s.isWatched(item("s9", MediaKind.SERIES)))
        assertEquals(2 to 2, s.seriesCount(item("s9", MediaKind.SERIES)))
        assertFalse(io.github.gustavohpinheiro.tarsio.vm.WatchedState().isWatched(item("c1")))
    }
}
