// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.vm.LiveViewModel
import io.github.gustavohpinheiro.tarsio.vm.PlayerPort
import io.github.gustavohpinheiro.tarsio.vm.PlayerViewModel
import io.github.gustavohpinheiro.tarsio.vm.SearchViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.PlaybackInfo
import uniffi.iptv_ffi.SearchResults

class FakePlayer : PlayerPort {
    val played = mutableListOf<PlaybackInfo>()
    var acceptsPlay = true
    var stopped = false
    var paused = 0
    var seeked = 0L
    var position = 0L
    var duration = 0L
    override fun play(info: PlaybackInfo): Boolean { if (!acceptsPlay) return false; played += info; return true }
    override fun stop() { stopped = true }
    override fun togglePause() { paused++ }
    override fun seekBy(deltaMs: Long) { seeked += deltaMs }
    var seekedTo = -1L
    override fun seekTo(positionMs: Long) { seekedTo = positionMs }
    override fun positionMs() = position
    override fun durationMs() = duration
}

@OptIn(ExperimentalCoroutinesApi::class)
abstract class VmTest {
    protected val dispatcher = StandardTestDispatcher()

    @Before fun setUp() = Dispatchers.setMain(dispatcher)

    @After fun tearDown() = Dispatchers.resetMain()
}

@OptIn(ExperimentalCoroutinesApi::class)
class LiveViewModelTest : VmTest() {
    private fun core(n: Int) = StubCore().apply {
        live = (1..n).map { item("c$it", number = it.toUInt()).copy(categoryId = if (it % 2 == 0) "par" else "impar") }
        categories = listOf(CategoryInfo("par", "Pares", locked = false, hidden = false), CategoryInfo("impar", "Ímpares", false, false))
    }

    @Test fun carregaCategoriasEPrimeiraPagina() = runTest(dispatcher) {
        val vm = LiveViewModel(core(250), dispatcher)
        vm.start(); advanceUntilIdle()
        val s = vm.state.value
        assertEquals(2, s.categories.size)
        assertEquals(100, s.items.size)
        assertEquals(250, s.total)
        assertTrue(s.loaded)
        assertEquals(100, vm.nowNext.value.size) // agora/a seguir dos canais carregados
    }

    @Test fun paginaSobDemandaSemDuplicar() = runTest(dispatcher) {
        val vm = LiveViewModel(core(250), dispatcher)
        vm.start(); advanceUntilIdle()
        vm.loadMore(); advanceUntilIdle()
        vm.loadMore(); advanceUntilIdle()
        vm.loadMore(); advanceUntilIdle() // já completo: não pede mais
        assertEquals(250, vm.state.value.items.size)
        assertEquals(250, vm.state.value.items.map { it.id }.toSet().size)
    }

    @Test fun paginacaoUsaCursorEPararSemProximo() = runTest(dispatcher) {
        val c = core(250)
        val vm = LiveViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        assertEquals("o100", vm.state.value.nextCursor)
        vm.loadMore(); advanceUntilIdle()
        assertEquals("o200", vm.state.value.nextCursor)
        vm.loadMore(); advanceUntilIdle()
        assertEquals(null, vm.state.value.nextCursor)
        val antes = c.calls.count { it.startsWith("page:") }
        vm.loadMore(); advanceUntilIdle() // sem cursor: não consulta o núcleo
        assertEquals(antes, c.calls.count { it.startsWith("page:") })
        // a 2ª e a 3ª páginas pediram o cursor devolvido pela anterior, nunca um deslocamento
        assertTrue(c.calls.containsAll(listOf("page:null:-", "page:null:o100", "page:null:o200")))
    }

    @Test fun trocarCategoriaReiniciaALista() = runTest(dispatcher) {
        val vm = LiveViewModel(core(10), dispatcher)
        vm.start(); advanceUntilIdle()
        vm.selectCategory("par"); advanceUntilIdle()
        assertEquals(5, vm.state.value.items.size)
        assertTrue(vm.state.value.items.all { it.categoryId == "par" })
        vm.selectCategory(null); advanceUntilIdle()
        assertEquals(10, vm.state.value.items.size)
    }

    @Test fun favoritoAtualizaAListaLocal() = runTest(dispatcher) {
        val c = core(3)
        val vm = LiveViewModel(c, dispatcher)
        vm.start(); advanceUntilIdle()
        vm.toggleFavorite(vm.state.value.items[0]); advanceUntilIdle()
        assertTrue(vm.state.value.items[0].favorite)
        assertTrue(c.calls.contains("fav:c1:true"))
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class SearchViewModelTest : VmTest() {
    @Test fun debounceEUltimaConsultaVence() = runTest(dispatcher) {
        val core = StubCore().apply {
            searchImpl = { q -> SearchResults(listOf(item("r-$q")), emptyList(), emptyList()) }
        }
        val vm = SearchViewModel(core, dispatcher, debounceMs = 250)
        vm.type("a"); vm.type("b"); vm.type("c")
        advanceTimeBy(100)
        assertNull(vm.state.value.results)
        advanceUntilIdle()
        assertEquals("abc", vm.state.value.query)
        assertEquals(listOf("search:abc"), core.calls) // só uma busca, a da última tecla
        assertEquals("r-abc", vm.state.value.results!!.channels.single().id)
        assertFalse(vm.state.value.searching)
    }

    @Test fun apagarELimpar() = runTest(dispatcher) {
        val vm = SearchViewModel(StubCore(), dispatcher)
        vm.type("ab"); vm.backspace()
        assertEquals("a", vm.state.value.query)
        vm.clear(); advanceUntilIdle()
        assertEquals("", vm.state.value.query)
        assertNull(vm.state.value.results)
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class PlayerViewModelTest : VmTest() {
    private fun setup(): Triple<StubCore, FakePlayer, PlayerViewModel> {
        val core = StubCore().apply { live = (1..5).map { item("c$it", number = (it * 10).toUInt()) } }
        val port = FakePlayer()
        var t = 0L
        return Triple(core, port, PlayerViewModel(core, port, dispatcher) { t += 100; t })
    }

    @Test fun confirmacaoRecusadaNaoInicia() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        core.playbackAllowed = false
        vm.open(core.live[0]); advanceUntilIdle()
        assertTrue(port.played.isEmpty())
        assertTrue(port.stopped)
        assertTrue(vm.state.value.accessDenied)
    }

    @Test fun mudancaDeAcessoBloqueadoParaPlayer() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0]); advanceUntilIdle()
        assertEquals(1, port.played.size)
        core.playbackAllowed = false
        vm.onAccessChanged()
        assertTrue(port.stopped)
        assertTrue(vm.state.value.accessDenied)
    }

    @Test fun recusaNaUltimaValidacaoDoPlayerVoltaSemIniciar() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        port.acceptsPlay = false
        vm.open(core.live[0]); advanceUntilIdle()
        assertTrue(port.played.isEmpty())
        assertTrue(port.stopped)
        assertTrue(vm.state.value.accessDenied)
    }

    @Test fun falhaNaLimpezaParaMesmoAntesDaNovaPermissao() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0]); advanceUntilIdle()
        vm.onAccessChanged(failed = true)
        assertTrue(port.stopped)
        assertTrue(vm.state.value.accessDenied)
    }

    @Test fun confirmacaoValidaIniciaNormalmente() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0]); advanceUntilIdle()
        assertEquals(1, port.played.size)
        assertFalse(port.stopped)
        assertFalse(vm.state.value.accessDenied)
    }

    @Test fun abreEZapeiaComCircularidade() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        assertEquals("http://x/c1", port.played.last().url)
        vm.next(); advanceUntilIdle()
        assertEquals("http://x/c2", port.played.last().url)
        vm.previous(); vm.previous(); advanceUntilIdle()
        assertEquals("http://x/c5", port.played.last().url) // volta circular
    }

    @Test fun canalAnterior() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.next(); advanceUntilIdle()
        vm.lastChannel(); advanceUntilIdle()
        assertEquals("http://x/c1", port.played.last().url)
    }

    @Test fun canalAnteriorNaoMudaDuranteSessaoAnonima() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.next(); advanceUntilIdle()
        val last = core.prefGet("last_live")
        core.setAnonymous(true)
        vm.next(); advanceUntilIdle()
        assertEquals(last, core.prefGet("last_live"))
        vm.lastChannel(); advanceUntilIdle()
        assertEquals("http://x/c2", port.played.last().url)
        vm.lastChannel(); advanceUntilIdle()
        assertEquals("http://x/c3", port.played.last().url)
        core.setAnonymous(false)
        vm.lastChannel(); advanceUntilIdle()
        assertEquals("http://x/c1", port.played.last().url)
    }

    @Test fun removerCanalAnteriorPermiteDesfazer() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.next(); advanceUntilIdle()
        assertNotNull(vm.takePrevious(core.live[0]))
        vm.lastChannel(); advanceUntilIdle()
        assertEquals("http://x/c2", port.played.last().url)
        vm.restoreTakenPrevious()
        vm.lastChannel(); advanceUntilIdle()
        assertEquals("http://x/c1", port.played.last().url)
    }

    @Test fun digitosConfirmamPorTempo() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.onDigit(3); vm.onDigit(0)
        assertEquals("30", vm.state.value.entryText)
        vm.tick(); advanceUntilIdle()
        assertEquals("30", vm.state.value.entryText) // relógio ainda não passou do limite
        repeat(30) { vm.tick() }
        advanceUntilIdle()
        assertEquals("", vm.state.value.entryText)
        assertEquals("http://x/c3", port.played.last().url) // canal número 30
    }

    @Test fun canalInexistenteMostraAviso() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.onDigit(9); vm.onDigit(9); vm.commitEntry(); advanceUntilIdle()
        assertEquals("#99", vm.state.value.message)
        assertEquals(1, port.played.size)
    }

    @Test fun progressoSoParaFilmesEEpisodios() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        port.position = 90_000; port.duration = 600_000
        val movie = item("m1", MediaKind.MOVIE)
        vm.open(movie); advanceUntilIdle()
        vm.saveProgress(); advanceUntilIdle()
        assertTrue(core.calls.contains("progress:m1:90"))
        core.calls.clear()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.saveProgress(); advanceUntilIdle()
        assertTrue(core.calls.none { it.startsWith("progress:c1") })
    }

    @Test fun fluxoDoPlayerAnonimoNaoGravaHistorico() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        val before = core.prefs.toMap()
        core.calls.clear()
        core.setAnonymous(true)
        port.position = 90_000; port.duration = 600_000
        vm.open(item("m1", MediaKind.MOVIE)); advanceUntilIdle()
        vm.saveProgress(); advanceUntilIdle()
        vm.open(core.live[1], core.live); advanceUntilIdle()
        assertTrue(core.calls.none { it.startsWith("progress:") })
        assertEquals(before, core.prefs)
        core.setAnonymous(false)
        vm.open(item("m1", MediaKind.MOVIE)); advanceUntilIdle()
        vm.saveProgress(); advanceUntilIdle()
        assertTrue(core.calls.contains("progress:m1:90"))
    }

    @Test fun proximoEpisodioAutomaticoPodeSerDesligadoEPersistido() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        val episodes = listOf(item("e1", MediaKind.EPISODE), item("e2", MediaKind.EPISODE))
        vm.open(episodes[0], episodes); advanceUntilIdle()
        assertTrue(vm.state.value.autoNextEpisode)
        vm.setAutoNextEpisode(false)
        vm.onEnded(); advanceUntilIdle()
        assertEquals(1, port.played.size)
        assertEquals("e2", vm.state.value.nextEpisode?.id)
        vm.tick(false)
        assertEquals("e2", vm.state.value.nextEpisode?.id)
        vm.close(); vm.open(episodes[0], episodes); advanceUntilIdle()
        assertFalse(vm.state.value.autoNextEpisode)
        assertEquals("0", core.prefGet("player.auto_next_episode"))
    }

    @Test fun temporizadorNaoSobreviveAoFecharOuAbrirOutroItem() = runTest(dispatcher) {
        var now = 1000L
        val core = object : StubCore() {
            override fun sleepDeadline(now: Double, minutes: Double) = now + minutes * 60000
            override fun sleepDue(deadline: Double, now: Double, loading: Boolean, ended: Boolean) = deadline > 0 && now >= deadline
        }
        val port = FakePlayer()
        val vm = PlayerViewModel(core, port, dispatcher) { now }
        vm.open(item("c1")); advanceUntilIdle(); vm.setSleep(1)
        vm.open(item("c2")); advanceUntilIdle(); now += 61000; vm.tick()
        assertFalse(port.stopped)
        vm.setSleep(1); vm.close(); port.stopped = false
        vm.open(item("c3")); advanceUntilIdle(); now += 61000; vm.tick()
        assertFalse(port.stopped)
        assertEquals(0, vm.state.value.sleepMinutes)
    }

    @Test fun marcasSaoLidasUmaVezPorEpisodio() = runTest(dispatcher) {
        var reads = 0
        val core = object : StubCore() {
            override fun prefGet(key: String): String? { if (key.startsWith("intro.") || key.startsWith("credits.")) reads++; return super.prefGet(key) }
        }
        val vm = PlayerViewModel(core, FakePlayer(), dispatcher)
        val episodes = listOf(item("e1", MediaKind.EPISODE).copy(parentId = "serie"), item("e2", MediaKind.EPISODE).copy(parentId = "serie"))
        vm.open(episodes[0], episodes); advanceUntilIdle()
        assertEquals(3, reads)
        repeat(20) { vm.tick() }
        assertEquals(3, reads)
        vm.onEnded(); advanceUntilIdle()
        assertEquals(6, reads)
    }

    @Test fun conexaoPropriaNaoAcionaLimiteDeUmaConexao() = runTest(dispatcher) {
        var now = 100000L
        val source = uniffi.iptv_ffi.SourceInfo("s1", "conta", uniffi.iptv_ffi.SourceType.XTREAM, "http://example.test", null, null, null, false, null, null)
        val core = object : StubCore() {
            override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(sources = listOf(source)))
            override fun xtreamConnections(sourceId: String) = 1L to 1L
            override fun connectionWarning(shown: Boolean, max: Double, active: Double, checkedAt: Double, now: Double) = active >= max
        }
        val vm = PlayerViewModel(core, FakePlayer(), dispatcher) { now }
        val channels = listOf(item("c1"), item("c2"))
        vm.open(channels[0], channels); advanceUntilIdle(); vm.onPlaying()
        now += 61000; vm.next(); advanceUntilIdle()
        assertFalse(vm.state.value.connectionWarning)
    }

    @Test fun proximoEpisodioAoTerminar() = runTest(dispatcher) {
        val (_, port, vm) = setup()
        val eps = (1..3).map { item("e$it", MediaKind.EPISODE) }
        vm.open(eps[0], eps); advanceUntilIdle()
        vm.onEnded(); advanceUntilIdle()
        assertEquals("http://x/e2", port.played.last().url)
    }

    @Test fun erroDoNucleoAoAbrirPermaneceVisivel() = runTest(dispatcher) {
        val core = object : StubCore() {
            override fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String): PlaybackInfo = throw IllegalStateException("Categoria bloqueada")
        }
        val vm = PlayerViewModel(core, FakePlayer(), dispatcher)
        vm.open(item("c1")); advanceUntilIdle()
        assertEquals("Categoria bloqueada", vm.state.value.message)
        assertNull(vm.state.value.fault)
    }

    @Test fun seloDeCatalogoUsaNomeEGrupoNoNucleo() = runTest(dispatcher) {
        val core = object : StubCore() {
            override fun parseQuality(name: String, group: String?) = io.github.gustavohpinheiro.tarsio.core.QualityInfo(name, listOf(io.github.gustavohpinheiro.tarsio.core.QualityBadge("$name|$group", io.github.gustavohpinheiro.tarsio.core.BadgeKind.RES_HD)))
        }
        val vm = PlayerViewModel(core, FakePlayer(), dispatcher)
        vm.open(item("c1", title = "Canal HD").copy(group = "Esportes")); advanceUntilIdle()
        assertEquals("Canal HD|Esportes", vm.state.value.catalogQuality)
    }

    @Test fun trocaDeFormatoEmAndamentoNaoReabreAposFecharOuTrocarCanal() = runTest(dispatcher) {
        for (close in listOf(true, false)) {
            val entered = java.util.concurrent.CountDownLatch(1)
            val proceed = java.util.concurrent.CountDownLatch(1)
            val finished = java.util.concurrent.CountDownLatch(1)
            val io = java.util.concurrent.Executors.newSingleThreadExecutor().let { it.asCoroutineDispatcher() }
            try {
                val source = uniffi.iptv_ffi.SourceInfo("s1", "conta", uniffi.iptv_ffi.SourceType.XTREAM, "http://example.test", null, null, null, false, null, null)
                val core = object : StubCore() {
                    override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(sources = listOf(source)))
                    override fun playbackLiveFormat(sourceId: String, itemId: String, format: String): PlaybackInfo {
                        if (format == "hls") { entered.countDown(); check(proceed.await(5, java.util.concurrent.TimeUnit.SECONDS)); finished.countDown() }
                        return playbackRequest(MediaKind.LIVE, sourceId, itemId)
                    }
                }
                val port = FakePlayer()
                val vm = PlayerViewModel(core, port, io)
                vm.open(item("c1")); runCurrent()
                // Aguarda a primeira abertura no executor real antes de iniciar a troca.
                repeat(100) { if (port.played.isEmpty()) { Thread.sleep(10); runCurrent() } }
                assertEquals(1, port.played.size)
                vm.switchLiveFormat(); runCurrent()
                assertTrue(entered.await(5, java.util.concurrent.TimeUnit.SECONDS))
                if (close) vm.close() else vm.open(item("c2"))
                proceed.countDown(); assertTrue(finished.await(5, java.util.concurrent.TimeUnit.SECONDS))
                repeat(100) { Thread.sleep(10); runCurrent() }
                assertEquals(1, port.played.count { it.url.endsWith("/c1") })
                if (close) assertTrue(port.stopped) else assertEquals("c2", vm.state.value.item?.id)
            } finally { proceed.countDown(); io.close() }
        }
    }

    @Test fun falhaConsultaNucleoEAlternaFormatoUmaVez() = runTest(dispatcher) {
        val requests = mutableListOf<String>()
        val source = uniffi.iptv_ffi.SourceInfo("s1", "conta", uniffi.iptv_ffi.SourceType.XTREAM, "http://example.test", null, null, null, false, null, null)
        val core = object : StubCore() {
            override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(sources = listOf(source)))
            override fun playbackLiveFormat(sourceId: String, itemId: String, format: String): PlaybackInfo {
                requests += format
                return playbackRequest(MediaKind.LIVE, sourceId, itemId)
            }
            override fun alternateLiveFormat(live: Boolean, current: String, tried: Boolean, hasOpen: Boolean, played: Boolean, error: String, online: Boolean): String =
                if (live && current == "ts" && !tried && hasOpen && error == "decode" && online) "hls" else ""
        }
        val port = FakePlayer()
        val vm = PlayerViewModel(core, port, dispatcher)
        vm.open(item("c1")); advanceUntilIdle()
        vm.onFault(io.github.gustavohpinheiro.tarsio.player.PlayerFault.Codec); advanceUntilIdle()
        assertEquals(listOf("ts", "hls"), requests)
        vm.onFault(io.github.gustavohpinheiro.tarsio.player.PlayerFault.Codec); advanceUntilIdle()
        assertEquals(2, requests.size)
        assertEquals("unsupported", vm.state.value.diagnosticKind)
    }

    @Test fun falhaAoTrocarFormatoUsaDiagnosticoDoNucleo() = runTest(dispatcher) {
        val source = uniffi.iptv_ffi.SourceInfo("s1", "conta", uniffi.iptv_ffi.SourceType.XTREAM, "http://example.test", null, null, null, false, null, null)
        val core = object : StubCore() {
            override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(sources = listOf(source)))
            override fun playbackLiveFormat(sourceId: String, itemId: String, format: String): PlaybackInfo {
                if (format == "hls") throw IllegalStateException("falha de rede")
                return playbackRequest(MediaKind.LIVE, sourceId, itemId)
            }
            override fun playbackDiagnostic(message: String, online: Boolean, played: Boolean, http: Int?) = if (message.contains("rede")) "network" else "unknown"
        }
        val vm = PlayerViewModel(core, FakePlayer(), dispatcher)
        vm.open(item("c1")); advanceUntilIdle()
        vm.switchLiveFormat(); advanceUntilIdle()
        assertEquals("network", vm.state.value.diagnosticKind)
    }

    @Test fun avisoDeConexoesAcompanhaZappingSemNovaAutenticacao() = runTest(dispatcher) {
        var calls = 0
        var now = 100_000L
        val source = uniffi.iptv_ffi.SourceInfo("s1", "conta", uniffi.iptv_ffi.SourceType.XTREAM, "http://example.test", null, null, null, false, null, null)
        val core = object : StubCore() {
            override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(sources = listOf(source)))
            override fun xtreamConnections(sourceId: String): Pair<Long, Long> { calls++; return 1L to 1L }
            override fun connectionWarning(shown: Boolean, max: Double, active: Double, checkedAt: Double, now: Double) = active >= max
        }
        val vm = PlayerViewModel(core, FakePlayer(), dispatcher) { now }
        val channels = listOf(item("c1"), item("c2"))
        vm.open(channels[0], channels); advanceUntilIdle()
        assertTrue(vm.state.value.connectionWarning)
        vm.dismissConnectionWarning(); vm.next(); advanceUntilIdle()
        assertTrue(vm.state.value.connectionWarning)
        assertEquals(1, calls)
        now += 61_000; vm.previous(); advanceUntilIdle()
        assertEquals(2, calls)
    }

    @Test fun formatoEAlertaSaoDelegadosAoNucleoSemBloquear() = runTest(dispatcher) {
        val calls = mutableListOf<String>()
        val source = uniffi.iptv_ffi.SourceInfo("s1", "conta", uniffi.iptv_ffi.SourceType.XTREAM, "http://example.test", null, null, null, false, null, null)
        val core = object : StubCore() {
            override val state = kotlinx.coroutines.flow.MutableStateFlow(snapshot().copy(sources = listOf(source)))
            override fun playbackLiveFormat(sourceId: String, itemId: String, format: String): PlaybackInfo {
                calls += format
                return playbackRequest(MediaKind.LIVE, sourceId, itemId)
            }
            override fun xtreamConnections(sourceId: String) = 1L to 1L
            override fun connectionWarning(shown: Boolean, max: Double, active: Double, checkedAt: Double, now: Double): Boolean {
                calls += "aviso:$active/$max"
                return true
            }
            override fun rememberLiveFormat(formats: String, id: String, format: String, account: String): String {
                calls += "salvar:$id:$format:$account"
                return "[]"
            }
        }
        val port = FakePlayer()
        val vm = PlayerViewModel(core, port, dispatcher)
        vm.open(item("c1")); advanceUntilIdle()
        assertTrue(calls.contains("ts"))
        assertTrue(vm.state.value.connectionWarning)
        vm.switchLiveFormat(); advanceUntilIdle()
        assertEquals("hls", vm.state.value.liveFormat)
        vm.onPlaying()
        assertTrue(calls.contains("salvar:c1:hls:ts"))
        assertEquals(2, port.played.size)
    }

    @Test fun errosHttpDoClienteNaoRetentamMasServidorERedeSim() = runTest(dispatcher) {
        for ((fault, expected) in listOf(
            io.github.gustavohpinheiro.tarsio.player.PlayerFault.Http(404) to 1,
            io.github.gustavohpinheiro.tarsio.player.PlayerFault.Http(403) to 1,
            io.github.gustavohpinheiro.tarsio.player.PlayerFault.Other to 1,
            io.github.gustavohpinheiro.tarsio.player.PlayerFault.Http(503) to 2,
            io.github.gustavohpinheiro.tarsio.player.PlayerFault.Network to 2,
        )) {
            val (_, port, vm) = setup()
            vm.open(item("m", kind = MediaKind.MOVIE)); advanceUntilIdle()
            vm.onFault(fault); advanceUntilIdle()
            assertEquals(expected, port.played.size)
            vm.close()
        }
    }

    @Test fun temporizadorUsaPrazoEDecisaoDoNucleo() = runTest(dispatcher) {
        var now = 1000L
        val core = object : StubCore() {
            override fun sleepDeadline(now: Double, minutes: Double) = now + minutes * 60000
            override fun sleepDue(deadline: Double, now: Double, atEnd: Boolean, ended: Boolean) = deadline > 0 && now >= deadline
        }
        val port = FakePlayer()
        val vm = PlayerViewModel(core, port, dispatcher) { now }
        vm.open(item("c1")); advanceUntilIdle()
        vm.setSleep(15)
        now += 899999; vm.tick(); assertFalse(port.stopped)
        now++; vm.tick(); assertTrue(port.stopped)
        assertTrue(vm.state.value.sleepFinished)
    }

    @Test fun avancosRepetidosUsamNucleoEUmaUnicaBusca() = runTest(dispatcher) {
        val calls = mutableListOf<Int>()
        val core = object : StubCore() {
            override fun seekStepMs(repetitions: Int): Int { calls += repetitions; return (repetitions + 1) * 1000 }
        }
        val port = FakePlayer().apply { position = 5000; duration = 30000 }
        val vm = PlayerViewModel(core, port, dispatcher)
        vm.open(item("movie", kind = MediaKind.MOVIE), resume = io.github.gustavohpinheiro.tarsio.vm.ResumeChoice.Restart)
        advanceUntilIdle()
        vm.acceleratedSeek(1); vm.acceleratedSeek(1); vm.acceleratedSeek(1)
        assertEquals(-1L, port.seekedTo)
        advanceTimeBy(501); advanceUntilIdle()
        assertEquals(listOf(0, 1, 2), calls)
        assertEquals(11000L, port.seekedTo)
    }

    @Test fun trocaDeItemCancelaBuscaPendente() = runTest(dispatcher) {
        val (_, port, vm) = setup()
        val movies = listOf(item("m1", kind = MediaKind.MOVIE), item("m2", kind = MediaKind.MOVIE))
        vm.open(movies[0], movies, io.github.gustavohpinheiro.tarsio.vm.ResumeChoice.Restart); advanceUntilIdle()
        vm.acceleratedSeek(1)
        vm.open(movies[1], movies, io.github.gustavohpinheiro.tarsio.vm.ResumeChoice.Restart); advanceUntilIdle()
        assertEquals(-1L, port.seekedTo)
    }

    @Test fun seekSoEmConteudoSobDemandaECloseParaOPlayer() = runTest(dispatcher) {
        val (core, port, vm) = setup()
        vm.open(core.live[0], core.live); advanceUntilIdle()
        vm.seek(10_000)
        assertEquals(0L, port.seeked) // ao vivo: ignora
        vm.open(item("m1", MediaKind.MOVIE)); advanceUntilIdle()
        vm.seek(10_000)
        assertEquals(10_000L, port.seeked)
        vm.close()
        assertTrue(port.stopped)
        assertNull(vm.state.value.item)
        assertNotNull(vm.state.value)
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class GuideToolsTest : VmTest() {
    @Test fun acoesDoGuiaDelegamAoNucleo() = runTest(dispatcher) {
        val calls = mutableListOf<String>()
        val core = object : StubCore() {
            override fun addEpgSource(name: String, url: String) { calls += "$name:$url" }
            override fun moveEpgSource(id: String, delta: Int) { calls += "$id:$delta" }
            override fun setEpgSourceOffset(id: String, minutes: Int) { calls += "$id:$minutes" }
            override fun addEpgWishlist(keyword: String) { calls += keyword }
            override fun setEpgBinding(channel: String, source: String?, epgChannel: String) { calls += "$channel:$source:$epgChannel" }
        }
        val vm = io.github.gustavohpinheiro.tarsio.vm.GuideViewModel(core, dispatcher)
        vm.addSource("TV", "https://example.test/guide.xml"); advanceUntilIdle()
        vm.moveSource("epg", -1); advanceUntilIdle()
        vm.offsetSource("epg", 60); advanceUntilIdle()
        vm.addWish("futebol"); advanceUntilIdle()
        assertEquals(listOf("TV:https://example.test/guide.xml", "epg:-1", "epg:60", "futebol"), calls)
    }
}
