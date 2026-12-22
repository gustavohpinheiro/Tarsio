// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private const val SECRET_URL = "http://provedor.example:8080/movie/usuario/senha-secreta/10.mp4"

private class FakeCore : CastCore {
    var grant: CastGrant? = CastGrant(SECRET_URL, false, 7L, "Filme de teste")
    var valid = true
    var confirmThrows = false
    val playbackIds = mutableListOf<String>()
    val confirms = mutableListOf<Pair<String, Long>>()

    override fun playback(itemId: String): CastGrant? { playbackIds += itemId; return grant }
    override fun confirm(itemId: String, ticket: Long): Boolean {
        confirms += itemId to ticket
        if (confirmThrows) throw IllegalStateException("núcleo indisponível")
        return valid
    }
}

private class FakeBackend(private val events: MutableList<String>) : CastBackend {
    var initOk = true
    var initThrows: Throwable? = null
    var session = CastSession.CONNECTED
    var mediaLoaded = false
    var devices = true
    var name = "Sala"
    var loadOk = true
    var endSessionSynchronously = true
    val loads = mutableListOf<CastMedia>()
    var currentListener: CastBackend.Listener? = null
    var routesOpened = 0
    var released = false

    override fun init(): Boolean { initThrows?.let { throw it }; return initOk }
    override fun hasDevices() = devices
    override fun session() = session
    override fun hasMedia() = mediaLoaded
    override fun deviceName() = name
    override fun openRoutes(): Boolean { routesOpened++; return true }
    override fun load(media: CastMedia): Boolean { events += "load"; loads += media; return loadOk }
    override fun stopMedia() { events += "stopMedia"; mediaLoaded = false }
    override fun endSession() { events += "endSession"; if (endSessionSynchronously) session = CastSession.NONE }
    override fun setListener(listener: CastBackend.Listener?) { this.currentListener = listener }
    override fun release() { released = true }
}

private class Rig {
    val events = mutableListOf<String>()
    val core = FakeCore()
    val backend = FakeBackend(events)
    val published = mutableListOf<CastInfo>()
    val logs = mutableListOf<String>()
    val scheduled = mutableListOf<Runnable>()
    var localStopThrows = false
    val controller = CastController(
        core = core,
        backend = backend,
        stopLocalPlayer = { events += "localStop"; if (localStopThrows) throw IllegalStateException("x") },
        publish = { published += it },
        onMain = { it() },
        postDelayed = { _, r -> scheduled += r },
        removeCallbacks = { r -> scheduled.remove(r) },
        log = { logs += it },
    )

    fun request(id: String = "src:10", pageUrl: String = "") = CastRequest(id, 90_000L, "Título da página", "https://img.example/c.jpg", pageUrl)
}

class CastControllerTest {
    @Test
    fun `autorizacao negada pelo nucleo nao transmite nem para o player local`() {
        val r = Rig()
        r.controller.state()
        r.core.grant = null // categoria bloqueada / perfil infantil / sessão travada: o núcleo recusa o pedido

        assertEquals(CastResult.DENIED, r.controller.cast(r.request()))

        assertTrue(r.backend.loads.isEmpty())
        assertFalse("localStop" in r.events)
        assertEquals("", r.controller.state().castingId)
    }

    @Test
    fun `ticket recusado na confirmacao nao transmite`() {
        val r = Rig()
        r.controller.state()
        r.core.valid = false // confirm_playback: ticket velho ou item não visível para a sessão

        assertEquals(CastResult.DENIED, r.controller.cast(r.request()))

        assertTrue(r.backend.loads.isEmpty())
        assertFalse("localStop" in r.events)
        assertEquals(listOf("src:10" to 7L), r.core.confirms)
    }

    @Test
    fun `falha ao consultar o nucleo fecha por padrao`() {
        val r = Rig()
        r.controller.state()
        r.core.confirmThrows = true

        assertEquals(CastResult.DENIED, r.controller.cast(r.request()))
        assertTrue(r.backend.loads.isEmpty())
    }

    @Test
    fun `transmite com o URL do nucleo e o player local para antes de o Chromecast receber o stream`() {
        val r = Rig()
        r.controller.state()

        assertEquals(CastResult.OK, r.controller.cast(r.request()))

        assertEquals(listOf("localStop", "load"), r.events) // nunca duas conexões ao provedor
        val media = r.backend.loads.single()
        assertEquals(SECRET_URL, media.url)
        assertEquals("video/mp4", media.mime)
        assertEquals("Filme de teste", media.title) // o título do núcleo vale mais que o da página
        assertEquals(90_000L, media.startMs)
        assertEquals("src:10", r.controller.state().castingId)
        assertEquals("Sala", r.controller.state().deviceName)
        assertTrue(r.scheduled.isNotEmpty()) // conferência periódica agendada
    }

    @Test
    fun `ao vivo comeca do zero e nao informa posicao`() {
        val r = Rig()
        r.core.grant = CastGrant("http://p.example/live/u/p/5.m3u8", true, 7L, "Canal")
        r.controller.state()

        assertEquals(CastResult.OK, r.controller.cast(r.request("src:5")))

        val media = r.backend.loads.single()
        assertEquals(0L, media.startMs)
        assertTrue(media.live)
        assertEquals("application/x-mpegURL", media.mime)
    }

    @Test
    fun `variante da pagina so vale se estiver na lista exata devolvida pelo nucleo`() {
        val r = Rig()
        val alt = "http://espelho.example:9000/movie/usuario/senha-secreta/10.mp4"
        r.core.grant = CastGrant(SECRET_URL, false, 7L, "Filme de teste", false, listOf(SECRET_URL, alt))
        r.controller.state()
        assertEquals(CastResult.OK, r.controller.cast(r.request(pageUrl = alt)))
        assertEquals(alt, r.backend.loads.last().url)

        // outro host com o mesmo caminho e consulta: recusado, vale o URL do núcleo
        assertEquals(CastResult.OK, r.controller.cast(r.request(pageUrl = "http://evil.example/movie/usuario/senha-secreta/10.mp4")))
        assertEquals(SECRET_URL, r.backend.loads.last().url)
    }

    @Test
    fun `item com cabecalhos proprios ou MPEG-TS cru devolve unavailable sem parar o player local`() {
        val r = Rig()
        r.controller.state()
        r.core.grant = CastGrant(SECRET_URL, false, 7L, "Filme", headersRequired = true)
        assertEquals(CastResult.UNAVAILABLE, r.controller.cast(r.request()))
        assertFalse("localStop" in r.events)
        assertTrue(r.backend.loads.isEmpty())

        // canal MPEG-TS cru sem variante HLS
        r.core.grant = CastGrant("http://p.example/live/canal.ts", true, 7L, "Canal")
        assertEquals(CastResult.UNAVAILABLE, r.controller.cast(r.request("src:5")))
        assertFalse("localStop" in r.events)
        assertTrue(r.backend.loads.isEmpty())

        // canal Xtream com variante HLS na lista do núcleo usa o HLS e transmite
        val hls = "http://p.example/live/u/p/5.m3u8"
        r.core.grant = CastGrant("http://p.example/live/u/p/5.ts", true, 7L, "Canal", false, listOf("http://p.example/live/u/p/5.ts", hls))
        assertEquals(CastResult.OK, r.controller.cast(r.request("src:5")))
        assertEquals(hls, r.backend.loads.single().url)
    }

    @Test
    fun `sem sessao com aparelho nao carrega e nao para o player local`() {
        val r = Rig()
        r.controller.state()
        r.backend.session = CastSession.NONE
        r.controller.onChanged()

        assertEquals(CastResult.NO_SESSION, r.controller.cast(r.request()))

        assertTrue(r.backend.loads.isEmpty())
        assertFalse("localStop" in r.events)
    }

    @Test
    fun `player local que nao para impede a transmissao`() {
        val r = Rig()
        r.controller.state()
        r.localStopThrows = true

        assertEquals(CastResult.ERROR, r.controller.cast(r.request()))
        assertTrue(r.backend.loads.isEmpty())
    }

    @Test
    fun `receptor que recusa o carregamento vira erro no estado`() {
        val r = Rig()
        r.controller.state()
        r.backend.loadOk = false

        assertEquals(CastResult.ERROR, r.controller.cast(r.request()))

        assertEquals("", r.controller.state().castingId)
        assertEquals("error", r.published.last().notice)
    }

    @Test
    fun `troca de acesso encerra a transmissao ao avisar a pagina`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.events.clear()

        r.core.valid = false // troca de perfil ou trava com PIN invalida o ticket
        r.controller.revalidate()

        assertEquals(listOf("stopMedia", "endSession"), r.events)
        assertEquals("", r.controller.state().castingId)
        assertEquals("access", r.published.last().notice)
        assertTrue(r.scheduled.isEmpty())
    }

    @Test
    fun `conferencia periodica encerra quando o acesso muda e continua agendando quando nao`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())

        r.scheduled.first().run() // acesso igual: segue
        assertEquals("src:10", r.controller.state().castingId)
        assertEquals(1, r.scheduled.size)

        r.core.valid = false
        r.scheduled.first().run()
        assertEquals("", r.controller.state().castingId)
        assertEquals("access", r.published.last().notice)
        assertTrue("endSession" in r.events)
    }

    @Test
    fun `aviso de acesso vale uma vez so`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.core.valid = false
        r.controller.revalidate()
        assertEquals("access", r.published.last().notice)

        r.controller.onChanged()
        r.backend.devices = false
        r.controller.onChanged()

        assertEquals("", r.published.last().notice)
        assertEquals("", r.controller.state().notice)
    }

    @Test
    fun `item negado que ja estava em transmissao tambem encerra`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.core.grant = null

        assertEquals(CastResult.DENIED, r.controller.cast(r.request()))

        assertEquals("", r.controller.state().castingId)
        assertTrue("endSession" in r.events)
    }

    @Test
    fun `abrir video local encerra a transmissao e sem sessao nao faz nada`() {
        val r = Rig()
        r.backend.session = CastSession.NONE
        r.controller.state()
        r.controller.stopForLocalPlayer()
        assertTrue(r.events.isEmpty())

        r.backend.session = CastSession.CONNECTED
        r.controller.onChanged()
        r.controller.cast(r.request())
        r.events.clear()
        r.controller.stopForLocalPlayer()

        assertEquals(listOf("stopMedia", "endSession"), r.events)
        assertEquals("", r.controller.state().castingId)
    }

    @Test
    fun `parar encerra a sessao`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.events.clear()

        r.controller.stop()

        assertEquals(listOf("stopMedia", "endSession"), r.events)
        assertEquals(CastSession.NONE, r.controller.state().session)
    }

    @Test
    fun `sessao que cai limpa a transmissao`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())

        r.backend.session = CastSession.NONE // aparelho desligou
        r.backend.currentListener?.onChanged()

        assertEquals("", r.controller.state().castingId)
        assertEquals("ended", r.published.last().notice)
    }

    @Test
    fun `erro e fim do receptor limpam a transmissao`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.backend.currentListener?.onError()
        assertEquals("", r.controller.state().castingId)
        assertEquals("error", r.published.last().notice)

        r.controller.cast(r.request())
        r.backend.currentListener?.onEnded()
        assertEquals("", r.controller.state().castingId)
    }

    @Test
    fun `sem Play Services nada quebra`() {
        val r = Rig()
        r.backend.initOk = false

        val s = r.controller.state()

        assertFalse(s.available)
        assertFalse(r.controller.available)
        assertFalse(s.devices)
        assertEquals(CastSession.NONE, s.session)
        assertFalse(r.controller.startSession())
        assertEquals(CastResult.UNAVAILABLE, r.controller.cast(r.request()))
        r.controller.stop()
        r.controller.stopForLocalPlayer()
        r.controller.revalidate()
        r.controller.release()
        assertTrue(r.core.playbackIds.isEmpty()) // nem consulta o núcleo
        assertTrue(r.events.isEmpty())
    }

    @Test
    fun `inicializacao que lanca erro de classe ausente tambem nao quebra`() {
        val r = Rig()
        r.backend.initThrows = NoClassDefFoundError("com/google/android/gms/cast/framework/CastContext")

        val s = r.controller.state()

        assertFalse(s.available)
        assertEquals(CastResult.UNAVAILABLE, r.controller.cast(r.request()))
        assertTrue(r.logs.any { it.contains("NoClassDefFoundError") })
        r.controller.release()
    }

    @Test
    fun `o framework so inicia na primeira consulta e uma vez so`() {
        var inits = 0
        val events = mutableListOf<String>()
        val backend = object : CastBackend by FakeBackend(events) {
            override fun init(): Boolean { inits++; return true }
        }
        val c = CastController(FakeCore(), backend, {}, {}, { it() })
        assertEquals(0, inits)

        c.state(); c.state(); c.startSession()

        assertEquals(1, inits)
    }

    @Test
    fun `abre a escolha de aparelho do sistema`() {
        val r = Rig()
        r.controller.state()
        assertTrue(r.controller.startSession())
        assertEquals(1, r.backend.routesOpened)
    }

    @Test
    fun `liberar encerra sessao e solta o backend`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.events.clear()

        r.controller.release()

        assertEquals(listOf("stopMedia", "endSession"), r.events)
        assertTrue(r.backend.released)
        assertNull(r.backend.currentListener)
        assertEquals(CastResult.UNAVAILABLE, r.controller.cast(r.request()))
    }

    @Test
    fun `sessao retomada com midia no init e encerrada e stopForLocalPlayer encerra qualquer sessao conectada`() {
        val events = mutableListOf<String>()
        val backend = FakeBackend(events).apply { session = CastSession.CONNECTED; mediaLoaded = true }
        val c = CastController(FakeCore(), backend, {}, {}, { it() })
        val s = c.state()
        assertEquals(listOf("stopMedia", "endSession"), events)
        assertEquals(CastSession.NONE, s.session)

        // sessão conectada sem `active` local também deve cair ao abrir vídeo local
        events.clear()
        backend.session = CastSession.CONNECTED
        c.onChanged()
        var settled = false
        c.stopForLocalPlayer { settled = true }
        assertTrue(settled)
        assertEquals(listOf("stopMedia", "endSession"), events)
    }

    @Test
    fun `quando a geracao de acesso sobe mas o item continua autorizado, troca o ticket em silencio`() {
        val r = Rig()
        r.controller.state()
        r.controller.cast(r.request())
        r.events.clear()

        // ticket antigo (7) falha porque a geração subiu para 8, mas o novo pedido segue autorizado
        val core = object : CastCore {
            var ticket = 8L
            var allowNew = true
            override fun playback(itemId: String): CastGrant? = if (allowNew) CastGrant(SECRET_URL, false, ticket, "Filme de teste") else null
            override fun confirm(itemId: String, t: Long): Boolean = t == ticket
        }
        val events = mutableListOf<String>()
        val backend = FakeBackend(events)
        val published = mutableListOf<CastInfo>()
        val c = CastController(core, backend, { events += "localStop" }, { published += it }, { it() })
        c.state()
        // transmite com ticket 7
        core.ticket = 7L
        c.cast(r.request())
        events.clear()

        // geração sobe para 8: item ainda permitido -> renova em silêncio sem encerrar
        core.ticket = 8L
        c.revalidate()
        assertTrue(events.isEmpty())
        assertEquals("src:10", c.state().castingId)

        // agora acesso negado -> encerra com aviso "access"
        core.ticket = 9L
        core.allowNew = false
        c.revalidate()
        assertEquals(listOf("stopMedia", "endSession"), events)
        assertEquals("", c.state().castingId)
        assertEquals("access", published.last().notice)
    }

    @Test
    fun `inicializacao assincrona por Task notifica o estado quando conclui`() {
        val events = mutableListOf<String>()
        val backend = FakeBackend(events).apply { initOk = false }
        val published = mutableListOf<CastInfo>()
        val c = CastController(FakeCore(), backend, {}, { published += it }, { it() })
        assertFalse(c.state().available)

        backend.currentListener?.onReady(true)
        assertTrue(c.available)
        assertTrue(published.last().available)
    }

    @Test
    fun `stopForLocalPlayer aguarda onSessionEnded e respeita prazo curto`() {
        val events = mutableListOf<String>()
        val backend = FakeBackend(events).apply { endSessionSynchronously = false }
        val scheduled = mutableListOf<Runnable>()
        val c = CastController(
            FakeCore(), backend, {}, {}, { it() },
            postDelayed = { _, r -> scheduled += r },
            removeCallbacks = { r -> scheduled.remove(r) },
        )
        c.state()
        c.cast(CastRequest("src:10", 0L, "F", "", ""))
        var settled = false
        c.stopForLocalPlayer { settled = true }
        assertFalse(settled)

        // sessão encerra antes do prazo: libera imediatamente
        backend.session = CastSession.NONE
        backend.currentListener?.onChanged()
        assertTrue(settled)
        assertTrue(scheduled.isEmpty())

        // se o receptor não responder, o prazo curto libera o player local
        backend.session = CastSession.CONNECTED
        c.onChanged()
        var settledByTimeout = false
        c.stopForLocalPlayer { settledByTimeout = true }
        assertFalse(settledByTimeout)
        scheduled.single().run()
        assertTrue(settledByTimeout)
    }

    @Test
    fun `timeout no cast marca desistido e loadOnMain nao para o player local nem carrega`() {
        val events = mutableListOf<String>()
        val backend = FakeBackend(events)
        val pending = mutableListOf<() -> Unit>()
        var initialized = false
        val c = CastController(
            core = FakeCore(),
            backend = backend,
            stopLocalPlayer = { events += "localStop" },
            publish = {},
            onMain = { r ->
                if (!initialized) r() else pending += r
            },
            loadWaitMs = 20L,
        )
        c.state()
        initialized = true

        assertEquals(CastResult.ERROR, c.cast(CastRequest("src:10", 0L, "F", "", "")))
        // quando a thread principal finalmente executa o bloco atrasado, vê `cancelled` e nada acontece
        pending.single().invoke()
        assertFalse("localStop" in events)
        assertTrue(backend.loads.isEmpty())
    }

    @Test
    fun `chamada fora da thread principal aguarda o resultado real do carregamento`() {
        val events = mutableListOf<String>()
        val core = FakeCore()
        val backend = FakeBackend(events).apply { loadOk = false }
        val pool = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val c = CastController(
                core = core,
                backend = backend,
                stopLocalPlayer = { events += "localStop" },
                publish = {},
                onMain = { r -> pool.execute(r) },
            )
            c.state()
            val deadline = System.currentTimeMillis() + 2_000
            while (!c.available && System.currentTimeMillis() < deadline) Thread.sleep(5)

            assertEquals(CastResult.ERROR, c.cast(CastRequest("src:10", 0L, "F", "", "")))
        } finally {
            pool.shutdownNow()
        }
    }

    @Test
    fun `o URL do stream nunca aparece em log nem no estado`() {
        val r = Rig()
        r.core.confirmThrows = false
        r.controller.state()
        r.controller.cast(r.request())
        r.backend.loadOk = false
        r.controller.cast(r.request())
        r.backend.initThrows = null

        val everything = r.logs.joinToString() + r.published.joinToString { CastPlan.stateJson(it) } + r.controller.state() +
            r.core.grant + r.backend.loads.joinToString() + r.request()
        assertFalse(everything.contains("senha-secreta"))
        assertFalse(everything.contains("provedor.example"))
        assertNotNull(r.backend.loads.firstOrNull())
    }
}

class CastPlanTest {
    @Test
    fun `tipo de midia pela extensao`() {
        assertEquals("application/x-mpegURL", CastPlan.mimeFor("http://h/a/b.M3U8?x=1", false))
        assertEquals("application/dash+xml", CastPlan.mimeFor("https://h/a.mpd", false))
        assertEquals("video/mp4", CastPlan.mimeFor("http://h/movie/u/p/1.mp4", false))
        assertEquals("video/x-matroska", CastPlan.mimeFor("http://h/movie/u/p/1.mkv", false))
        assertEquals("video/mp2t", CastPlan.mimeFor("http://h/live/u/p/1.ts", true))
        assertEquals("video/mp2t", CastPlan.mimeFor("http://h/live/u/p/1", true))
        assertEquals("video/mp4", CastPlan.mimeFor("http://h/movie/u/p/1", false))
    }

    @Test
    fun `variante so vale se estiver na lista exata do nucleo`() {
        val core = "http://a.example:80/live/u/p/9.ts?token=1"
        val hls = "http://a.example:80/live/u/p/9.m3u8?token=1"
        val alt = "https://b.example/live/u/p/9.m3u8?token=1"
        val allowed = listOf(core, hls, alt)
        assertEquals(alt, CastPlan.pickUrl(core, allowed, alt, true))
        // host estranho com mesmo caminho e consulta é recusado (proteção de credenciais)
        assertEquals(hls, CastPlan.pickUrl(core, allowed, "https://evil.example/live/u/p/9.m3u8?token=1", true))
        assertEquals(hls, CastPlan.pickUrl(core, allowed, "", true))
        assertEquals(core, CastPlan.pickUrl(core, listOf(core), "http://b.example/live/u/p/10.ts?token=1", false))
        assertEquals(core, CastPlan.pickUrl(core, listOf(core), "javascript:alert(1)", false))
        assertEquals(core, CastPlan.pickUrl(core, listOf(core), "http://b.example/" + "x".repeat(5000), false))
    }

    @Test
    fun `textos da pagina sao limpos`() {
        assertEquals("a b", CastPlan.cleanTitle("a\nb"))
        assertEquals(CastPlan.MAX_TITLE, CastPlan.cleanTitle("x".repeat(1000)).length)
        assertEquals("", CastPlan.cleanImage("javascript:alert(1)"))
        assertEquals("", CastPlan.cleanImage("file:///sdcard/a.jpg"))
        assertEquals("https://i.example/a.jpg", CastPlan.cleanImage(" https://i.example/a.jpg "))
        assertNull(CastPlan.cleanId("  "))
        assertNull(CastPlan.cleanId("a\u0000b"))
        assertNull(CastPlan.cleanId("x".repeat(600)))
        assertEquals("src:1", CastPlan.cleanId(" src:1 "))
        assertEquals(0L, CastPlan.cleanStart(-5))
        assertEquals(CastPlan.MAX_START_MS, CastPlan.cleanStart(Long.MAX_VALUE))
    }

    @Test
    fun `estado em JSON escapa o aparelho e nao leva URL`() {
        val json = CastPlan.stateJson(CastInfo(true, true, CastSession.CONNECTED, "TV \"da sala\"</script>", "src:1", "access"))
        assertEquals(
            "{\"available\":true,\"devices\":true,\"session\":\"connected\",\"name\":\"TV \\\"da sala\\\"\\u003c/script>\",\"castingId\":\"src:1\",\"notice\":\"access\"}",
            json,
        )
        assertEquals("{\"available\":false,\"devices\":false,\"session\":\"none\",\"name\":\"\",\"castingId\":\"\",\"notice\":\"\"}", CastPlan.stateJson(CastInfo()))
    }
}

class EngineCastCoreTest {
    @Test
    fun `le a autorizacao do nucleo`() {
        val calls = mutableListOf<Pair<String, String>>()
        val core = EngineCastCore { m, a ->
            calls += m to a
            "s{\"url\":\"http://h/movie/u/p/3.mp4\",\"urls\":[\"http://alt/movie/u/p/3.mp4\",\"http://h/movie/u/p/3.mp4\"],\"headers\":{},\"name\":\"Filme\",\"live\":false,\"access_ticket\":12}"
        }
        val g = core.playback("src:3")!!
        assertEquals("http://h/movie/u/p/3.mp4", g.url)
        assertEquals(listOf("http://alt/movie/u/p/3.mp4", "http://h/movie/u/p/3.mp4"), g.allowedUrls)
        assertFalse(g.headersRequired)
        assertEquals(12L, g.ticket)
        assertEquals("Filme", g.title)
        assertFalse(g.live)
        assertEquals("playback_request" to "[\"src:3\"]", calls.single())
        assertEquals("CastGrant(***)", g.toString())
    }

    @Test
    fun `recusa do nucleo, ticket invalido ou maior ou igual a Long MAX_VALUE e resposta torta viram nulo`() {
        assertNull(EngineCastCore { _, _ -> "eplayback_request: item não reproduzível" }.playback("x"))
        assertNull(EngineCastCore { _, _ -> "u" }.playback("x"))
        assertNull(EngineCastCore { _, _ -> "s{nao é json" }.playback("x"))
        // u64::MAX (conta mudando de acesso) e >= Long.MAX_VALUE são recusados na leitura em texto
        assertNull(EngineCastCore { _, _ -> "s{\"url\":\"http://h/a.mp4\",\"live\":false,\"access_ticket\":18446744073709551615}" }.playback("x"))
        assertNull(EngineCastCore { _, _ -> "s{\"url\":\"http://h/a.mp4\",\"live\":false,\"access_ticket\":9223372036854775807}" }.playback("x"))
        assertNull(EngineCastCore { _, _ -> "s{\"url\":\"http://h/a.mp4\",\"live\":false,\"access_ticket\":9223372036854775808}" }.playback("x"))
        assertNull(EngineCastCore { _, _ -> "s{\"url\":\"http://h/a.mp4\",\"name\":\"\\\"access_ticket\\\":1\",\"access_ticket\":18446744073709551615}" }.playback("x"))
        assertNull(EngineCastCore { _, _ -> "s{\"url\":\"\",\"access_ticket\":1}" }.playback("x"))
        val withHeaders = EngineCastCore { _, _ -> "s{\"url\":\"http://h/a.mp4\",\"headers\":{\"User-Agent\":\"X\"},\"access_ticket\":5}" }.playback("x")!!
        assertTrue(withHeaders.headersRequired)
    }

    @Test
    fun `confirmacao so com b1`() {
        val calls = mutableListOf<Pair<String, String>>()
        val ok = EngineCastCore { m, a -> calls += m to a; "b1" }
        assertTrue(ok.confirm("src:3", 12L))
        assertEquals("confirm_playback" to "[\"src:3\",12]", calls.single())
        assertFalse(EngineCastCore { _, _ -> "b0" }.confirm("src:3", 12L))
        assertFalse(EngineCastCore { _, _ -> "xperfil" }.confirm("src:3", 12L))
        assertFalse(EngineCastCore { _, _ -> "b1" }.confirm("src:3", -1L))
        assertFalse(EngineCastCore { _, _ -> "b1" }.confirm("src:3", Long.MAX_VALUE))
    }
}

class CastBridgeTest {
    private class Spy : CastGateway {
        val calls = mutableListOf<String>()
        var last: CastRequest? = null
        var throws = false
        var result = CastResult.OK
        override val available get() = true
        override fun state(): CastInfo { calls += "state"; if (throws) error("x"); return CastInfo(available = true, devices = true) }
        override fun startSession(): Boolean { calls += "startSession"; return true }
        override fun cast(request: CastRequest): CastResult { calls += "cast"; last = request; if (throws) error("x"); return result }
        override fun stop() { calls += "stop" }
        override fun stopForLocalPlayer(onSettled: () -> Unit) { calls += "local"; onSettled() }
        override fun revalidate() { calls += "revalidate" }
        override fun release() {}
    }

    @Test
    fun `pagina que nao e a do app nao alcanca o gateway`() {
        val spy = Spy()
        val bridge = CastBridge({ false }, spy)

        assertFalse(bridge.available())
        assertFalse(bridge.startSession())
        assertEquals("denied", bridge.cast("src:1", "{}"))
        bridge.stop()
        bridge.revalidate()
        assertEquals("{\"available\":false,\"devices\":false,\"session\":\"none\",\"name\":\"\",\"castingId\":\"\",\"notice\":\"\"}", bridge.state())

        assertTrue(spy.calls.isEmpty())
    }

    @Test
    fun `pagina confiavel repassa os pedidos com os textos limpos`() {
        val spy = Spy()
        val bridge = CastBridge({ true }, spy)

        assertTrue(bridge.available())
        assertTrue(bridge.state().contains("\"devices\":true"))
        assertTrue(bridge.startSession())
        val json = "{\"startMs\":12000,\"title\":\"T\\n1\",\"image\":\"javascript:x\",\"url\":\"http://h/a.mp4\"}"
        assertEquals("ok", bridge.cast(" src:1 ", json))
        bridge.stop()
        bridge.revalidate()

        val r = spy.last!!
        assertEquals("src:1", r.itemId)
        assertEquals(12_000L, r.startMs)
        assertEquals("T 1", r.title)
        assertEquals("", r.image)
        assertEquals("http://h/a.mp4", r.pageUrl)
        assertEquals(listOf("state", "startSession", "cast", "stop", "revalidate"), spy.calls)
    }

    @Test
    fun `opcoes tortas e id invalido`() {
        val spy = Spy()
        val bridge = CastBridge({ true }, spy)

        assertEquals("denied", bridge.cast("", "{}"))
        assertEquals("ok", bridge.cast("src:1", "nao é json"))
        assertEquals(0L, spy.last!!.startMs)
        spy.result = CastResult.DENIED
        assertEquals("denied", bridge.cast("src:1", "{}"))
        spy.result = CastResult.NO_SESSION
        assertEquals("nosession", bridge.cast("src:1", "{}"))
    }

    @Test
    fun `falha do gateway nunca chega a pagina como excecao`() {
        val spy = Spy().apply { throws = true }
        val bridge = CastBridge({ true }, spy)

        assertEquals("error", bridge.cast("src:1", "{}"))
        assertEquals("{\"available\":false,\"devices\":false,\"session\":\"none\",\"name\":\"\",\"castingId\":\"\",\"notice\":\"\"}", bridge.state())
    }
}
