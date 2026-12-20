package io.github.gustavohpinheiro.tarsio.cast

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Lógica da transmissão para Chromecast, sem tocar em classes do Android (o Play Services fica atrás de [CastBackend]).
 *
 *  - **Preguiçoso e tolerante**: o framework só é iniciado na primeira consulta de estado e, sem Play Services (ou se a
 *    inicialização falhar de qualquer jeito), o controlador fica `available = false` e todas as operações viram não-faz-nada.
 *  - **O núcleo autoriza**: antes de entregar qualquer URL ao receptor, `playback_request` + `confirm_playback` com o ticket
 *    (a mesma regra do player local: categoria bloqueada, perfil infantil, sessão travada). O URL usado é o do núcleo.
 *  - **Uma conexão só**: o player local é parado ANTES de o Chromecast receber o URL; abrir vídeo local depois encerra a
 *    transmissão ([stopForLocalPlayer]). O provedor nunca vê duas conexões da mesma conta por causa do app.
 *  - **Acesso muda, transmissão cai**: o ticket só vale enquanto o acesso não mudar (troca de perfil, trava com PIN).
 *    A página avisa ([revalidate]) e uma conferência periódica garante o resto; falha na conferência encerra (fecha por padrão).
 *  - Nada de URL em log, estado ou mensagens.
 */
class CastController(
    private val core: CastCore,
    private val backend: CastBackend,
    /** Para o vídeo local (thread principal). Se lançar, a transmissão não começa. */
    private val stopLocalPlayer: () -> Unit,
    /** Entrega o novo estado à página (chamado na thread principal). */
    private val publish: (CastInfo) -> Unit,
    /** Executa na thread principal (direto, se já estiver nela). */
    private val onMain: (() -> Unit) -> Unit,
    private val postDelayed: (Long, Runnable) -> Unit = { _, _ -> },
    private val removeCallbacks: (Runnable) -> Unit = {},
    /** Diagnóstico sem dados sensíveis (só nomes de classe de erro). */
    private val log: (String) -> Unit = {},
) : CastGateway, CastBackend.Listener {

    private class Active(val id: String, val ticket: Long)

    @Volatile private var ready = false
    @Volatile private var info = CastInfo()
    private val started = AtomicBoolean(false)

    // as três abaixo só mudam na thread principal
    private var active: Active? = null
    private var notice = ""
    private var released = false

    private val check = Runnable { checkNow() }

    override val available: Boolean get() = ready

    override fun state(): CastInfo {
        start()
        return info.copy(notice = "")
    }

    private fun start() {
        if (started.compareAndSet(false, true)) onMain { init() }
    }

    private fun init() {
        if (released) return
        ready = try {
            backend.init()
        } catch (t: Throwable) {
            if (t is OutOfMemoryError) throw t
            // sem Play Services / framework (ou aparelho que o recusa): segue sem transmissão, sem derrubar o app
            log("cast: indisponível (${t.javaClass.simpleName})")
            false
        }
        if (ready) backend.setListener(this)
        refresh()
    }

    override fun startSession(): Boolean {
        start()
        if (!ready) return false
        onMain { if (!released) guard("rotas") { backend.openRoutes() } }
        return true
    }

    override fun cast(request: CastRequest): CastResult {
        start()
        if (!ready) return CastResult.UNAVAILABLE
        val id = CastPlan.cleanId(request.itemId) ?: return CastResult.DENIED
        // 1) o núcleo autoriza (mesmo caminho do player local)
        val grant = try { core.playback(id) } catch (e: Exception) { null }
        if (grant == null || !allowed(id, grant.ticket)) {
            onMain { if (active?.id == id) end("access") }
            return CastResult.DENIED
        }
        // 2) precisa de uma sessão com um aparelho
        if (info.session != CastSession.CONNECTED) return CastResult.NO_SESSION
        val url = CastPlan.pickUrl(grant.url, request.pageUrl)
        val media = CastMedia(
            url = url,
            mime = CastPlan.mimeFor(url, grant.live),
            title = CastPlan.cleanTitle(grant.title).ifEmpty { CastPlan.cleanTitle(request.title) },
            image = CastPlan.cleanImage(request.image),
            startMs = if (grant.live) 0L else CastPlan.cleanStart(request.startMs),
            live = grant.live,
        )
        // O carregamento roda na thread principal (onde o CastPlayer e o player local vivem); aguardamos o desfecho para
        // devolver à página o resultado real (`ok`, `denied`, `nosession` ou `error`) sem fechar o player antes da hora.
        var result = CastResult.ERROR
        val done = CountDownLatch(1)
        onMain {
            try { result = loadOnMain(id, grant.ticket, media) }
            finally { done.countDown() }
        }
        return try {
            if (done.count == 0L || done.await(LOAD_WAIT_MS, TimeUnit.MILLISECONDS)) result else CastResult.ERROR
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            CastResult.ERROR
        }
    }

    private fun allowed(id: String, ticket: Long): Boolean = try { core.confirm(id, ticket) } catch (e: Exception) { false }

    private fun loadOnMain(id: String, ticket: Long, media: CastMedia): CastResult {
        if (released || !ready) return CastResult.UNAVAILABLE
        // última conferência, já na thread que entrega o URL ao receptor
        if (!allowed(id, ticket)) {
            if (active?.id == id) end("access")
            return CastResult.DENIED
        }
        if (guard("sessão") { backend.session() } != CastSession.CONNECTED) return CastResult.NO_SESSION
        // o vídeo local para ANTES de o Chromecast conectar ao provedor
        try {
            stopLocalPlayer()
        } catch (e: Exception) {
            log("cast: player local não parou (${e.javaClass.simpleName})")
            return CastResult.ERROR
        }
        val ok = guard("carregar") { backend.load(media) } == true
        if (!ok) {
            active = null
            removeCallbacks(check)
            notice = "error"
            refresh()
            return CastResult.ERROR
        }
        active = Active(id, ticket)
        notice = ""
        removeCallbacks(check)
        postDelayed(CHECK_MS, check)
        refresh()
        return CastResult.OK
    }

    override fun stop() {
        if (!ready) return
        onMain { if (!released && (active != null || info.session != CastSession.NONE)) end("") }
    }

    override fun stopForLocalPlayer() {
        if (!ready) return
        onMain { if (!released && active != null) end("") }
    }

    override fun revalidate() {
        if (!ready) return
        onMain { checkNow(reschedule = false) }
    }

    private fun checkNow(reschedule: Boolean = true) {
        val a = active ?: return
        if (released) return
        if (!allowed(a.id, a.ticket)) {
            end("access")
        } else if (reschedule) {
            removeCallbacks(check)
            postDelayed(CHECK_MS, check)
        }
    }

    /** Encerra a transmissão e a sessão: o Chromecast solta o stream. */
    private fun end(reason: String) {
        active = null
        removeCallbacks(check)
        guard("parar") { backend.stopMedia() }
        guard("encerrar") { backend.endSession() }
        notice = reason
        refresh()
    }

    private fun refresh() {
        val on = ready
        val session = if (on) guard("sessão") { backend.session() } ?: CastSession.NONE else CastSession.NONE
        if (active != null && session != CastSession.CONNECTED) {
            // a sessão caiu (aparelho desligado, rede): não há mais o que transmitir
            active = null
            removeCallbacks(check)
            if (notice.isEmpty()) notice = "ended"
        }
        val next = CastInfo(
            available = on,
            devices = on && guard("aparelhos") { backend.hasDevices() } == true,
            session = session,
            deviceName = if (session == CastSession.CONNECTED) guard("nome") { backend.deviceName() } ?: "" else "",
            castingId = active?.id ?: "",
            notice = notice,
        )
        notice = "" // o aviso vale uma vez só
        if (next != info) {
            info = next
            publish(next)
        }
    }

    override fun onChanged() = onMain { if (!released) refresh() }

    override fun onError() = onMain {
        if (released || active == null) return@onMain
        active = null
        removeCallbacks(check)
        guard("parar") { backend.stopMedia() }
        notice = "error"
        refresh()
    }

    override fun onEnded() = onMain {
        if (released || active == null) return@onMain
        active = null
        removeCallbacks(check)
        refresh()
    }

    override fun release() {
        released = true
        removeCallbacks(check)
        if (!ready) return
        if (active != null || info.session != CastSession.NONE) {
            guard("parar") { backend.stopMedia() }
            guard("encerrar") { backend.endSession() }
        }
        active = null
        guard("soltar") { backend.setListener(null) }
        guard("soltar") { backend.release() }
        ready = false
    }

    /** Qualquer falha do Play Services vira "não deu", nunca uma exceção para a página ou a Activity. */
    private inline fun <T> guard(what: String, block: () -> T): T? = try {
        block()
    } catch (t: Throwable) {
        if (t is OutOfMemoryError) throw t
        log("cast: falha em $what (${t.javaClass.simpleName})")
        null
    }

    companion object {
        /** Intervalo da conferência de acesso durante a transmissão. */
        const val CHECK_MS = 2_000L
        /** Espera máxima pela thread principal ao carregar a mídia na chamada síncrona da ponte. */
        private const val LOAD_WAIT_MS = 5_000L
    }
}
